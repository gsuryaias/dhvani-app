//! The clipboard calls. Every one here runs on the thread that owns the paste window.
//!
//! <https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-operations>

use ::windows::Win32::Foundation::{
    ERROR_SUCCESS, GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, SetLastError,
};
use ::windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HBITMAP, HGDIOBJ};
use ::windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData,
    GetClipboardFormatNameW, GetClipboardOwner, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use ::windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CopyImage, IMAGE_BITMAP, IMAGE_FLAGS, IsHungAppWindow,
};
use ::windows::core::PCWSTR;

use super::formats::{
    self, CF_UNICODETEXT, MAX_KEPT_BYTES, PRIVACY_FORMATS, SaveAs, clipboard_units,
};
use super::sequence::ClipError;
use super::sys::wide;

/// An open clipboard, closed when dropped. Only one program can have it open at a time.
pub struct Open(());

impl Open {
    pub fn new(owner: HWND) -> Result<Open, ClipError> {
        // SAFETY: `owner` is our own window, so that EmptyClipboard makes us the owner. A null window would
        // leave the clipboard ownerless and SetClipboardData would fail.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-openclipboard
        unsafe { OpenClipboard(Some(owner)) }.map_err(|_| ClipError::Busy)?;
        Ok(Open(()))
    }

    /// Empties it and makes the window that opened it the owner. The previous owner gets WM_DESTROYCLIPBOARD
    /// before this returns, ourselves included.
    pub fn empty(&self) -> Result<(), ClipError> {
        // SAFETY: the clipboard is open.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-emptyclipboard
        unsafe { EmptyClipboard() }.map_err(|e| failed("EmptyClipboard", &e))
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this value only exists while we have the clipboard open.
        if let Err(error) = unsafe { CloseClipboard() } {
            tracing::warn!(code = error.code().0, "CloseClipboard failed");
        }
    }
}

/// The code and the call, never a path or a text.
fn failed(call: &str, error: &::windows::core::Error) -> ClipError {
    ClipError::Failed(format!("{call} failed ({:#010x})", error.code().0))
}

/// Whether the window that emptied the clipboard last is `window`.
pub fn owner_is(window: HWND) -> bool {
    // SAFETY: takes nothing and fails when there is no owner.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboardowner
    unsafe { GetClipboardOwner() }.is_ok_and(|owner| owner == window)
}

/// One format of what the user had copied.
enum Data {
    Memory(Vec<u8>),
    /// Our own copy of a bitmap, deleted when dropped.
    Bitmap(HBITMAP),
}

impl Drop for Data {
    fn drop(&mut self) {
        if let Data::Bitmap(bitmap) = self {
            // SAFETY: we own this handle: it came from CopyImage and was never given to the clipboard.
            let _ = unsafe { DeleteObject(HGDIOBJ(bitmap.0)) };
        }
    }
}

/// What the user had copied.
pub struct Copy(Vec<(u32, Data)>);

/// Copies what is on the open clipboard. None when it could not be kept.
pub fn save(_open: &Open, us: HWND) -> Option<Copy> {
    // A program that delays its data is asked for it now. If it hangs, so would we.
    // SAFETY: reads the owner; a stale handle makes IsHungAppWindow answer false.
    if let Ok(owner) = unsafe { GetClipboardOwner() }
        && owner != us
        && unsafe { IsHungAppWindow(owner) }.as_bool()
    {
        return None;
    }
    let present = list();
    let mut saved = Vec::new();
    let mut total = 0;
    for (format, how) in formats::save_plan(&present) {
        // SAFETY: the clipboard is open. The handle stays the clipboard's: we only read from it.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclipboarddata
        let Ok(handle) = (unsafe { GetClipboardData(format) }) else {
            continue;
        };
        let data = match how {
            SaveAs::Memory => read_memory(HGLOBAL(handle.0), MAX_KEPT_BYTES - total),
            SaveAs::Bitmap => copy_bitmap(HBITMAP(handle.0), MAX_KEPT_BYTES - total),
        };
        match data {
            Ok(Some((data, size))) => {
                total += size;
                saved.push((format, data));
            }
            Ok(None) => {}
            // Too big to keep.
            Err(()) => return None,
        }
    }
    formats::is_kept(present.len(), saved.len(), false).then_some(Copy(saved))
}

/// The formats on the open clipboard, in order, with the names of registered ones.
fn list() -> Vec<(u32, Option<String>)> {
    let mut formats = Vec::new();
    let mut format = 0;
    loop {
        // SAFETY: the clipboard is open; 0 starts the list and ends it.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enumclipboardformats
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            return formats;
        }
        let mut name = [0; 128];
        // SAFETY: the buffer and its length are passed together. Standard formats have no name and give 0.
        let length = unsafe { GetClipboardFormatNameW(format, &mut name) };
        let name = usize::try_from(length)
            .ok()
            .filter(|&n| n > 0)
            .map(|n| String::from_utf16_lossy(&name[..n.min(name.len())]));
        formats.push((format, name));
    }
}

/// The bytes of a memory handle. `Ok(None)` when there is nothing to read, `Err` when more than `room`.
fn read_memory(memory: HGLOBAL, room: usize) -> Result<Option<(Data, usize)>, ()> {
    // SAFETY: a handle from the clipboard; GlobalSize answers 0 for one that is not memory.
    // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-globalsize
    let size = unsafe { GlobalSize(memory) };
    if size == 0 {
        return Ok(None);
    }
    if size > room {
        return Err(());
    }
    // SAFETY: locks the block so that its address stays put until GlobalUnlock below.
    let pointer = unsafe { GlobalLock(memory) };
    if pointer.is_null() {
        return Ok(None);
    }
    // SAFETY: `pointer` is the locked block, which holds at least `size` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size) }.to_vec();
    // SAFETY: undoes the lock above. It reports "error" when the count reaches zero, which is not one.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(Some((Data::Memory(bytes), size)))
}

fn copy_bitmap(bitmap: HBITMAP, room: usize) -> Result<Option<(Data, usize)>, ()> {
    let mut info = BITMAP::default();
    // SAFETY: the buffer is a BITMAP and its size is passed with it.
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size_of::<BITMAP>() as i32,
            Some((&raw mut info).cast()),
        )
    };
    if read == 0 {
        return Ok(None);
    }
    // Four bytes a pixel is the most a screen bitmap takes.
    let size = (info.bmWidth.unsigned_abs() as usize)
        .saturating_mul(info.bmHeight.unsigned_abs() as usize)
        .saturating_mul(4);
    if size > room {
        return Err(());
    }
    // SAFETY: a bitmap from the clipboard; 0 by 0 keeps its size, and the copy is ours to delete.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-copyimage
    match unsafe { CopyImage(HANDLE(bitmap.0), IMAGE_BITMAP, 0, 0, IMAGE_FLAGS(0)) } {
        Ok(copy) => Ok(Some((Data::Bitmap(HBITMAP(copy.0)), size))),
        Err(_) => Ok(None),
    }
}

/// Puts `bytes` on the clipboard as `format`. The clipboard must be open and ours, or a WM_RENDERFORMAT for us.
pub fn put_bytes(format: u32, bytes: &[u8]) -> Result<(), ClipError> {
    // SAFETY: allocates a movable block of the asked size, as SetClipboardData requires.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setclipboarddata
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }
        .map_err(|e| failed("GlobalAlloc", &e))?;
    // SAFETY: the block was just allocated and is ours.
    let pointer = unsafe { GlobalLock(memory) };
    if pointer.is_null() {
        // SAFETY: the block was never handed over.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(ClipError::Failed("GlobalLock failed".into()));
    }
    // SAFETY: the block holds at least `bytes.len()` bytes and does not overlap our slice.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast::<u8>(), bytes.len()) };
    // SAFETY: undoes the lock above.
    let _ = unsafe { GlobalUnlock(memory) };
    // SAFETY: the system owns the block once this succeeds; only on failure do we free it.
    match unsafe { SetClipboardData(format, Some(HANDLE(memory.0))) } {
        Ok(_) => Ok(()),
        Err(error) => {
            // SAFETY: the call failed, so the block is still ours.
            let _ = unsafe { GlobalFree(Some(memory)) };
            Err(failed("SetClipboardData", &error))
        }
    }
}

/// Puts `text` on the clipboard as ordinary text.
pub fn put_text(text: &str) -> Result<(), ClipError> {
    let bytes: Vec<u8> = clipboard_units(text)
        .iter()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    put_bytes(CF_UNICODETEXT, &bytes)
}

/// Promises `CF_UNICODETEXT`: Windows asks for it with WM_RENDERFORMAT when a program reads it.
pub fn promise_text(_open: &Open) -> Result<(), ClipError> {
    // SAFETY: clears this thread's error so that a success can be told apart from a failure below.
    unsafe { SetLastError(ERROR_SUCCESS) };
    // SAFETY: the clipboard is open and ours. A null handle delays the rendering.
    // https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-operations#delayed-rendering
    match unsafe { SetClipboardData(CF_UNICODETEXT, None) } {
        Ok(_) => Ok(()),
        // For a promise the returned handle is null on success too, which reads as an error.
        // SAFETY: reads the error the call above set.
        Err(_) if unsafe { GetLastError() } == ERROR_SUCCESS => Ok(()),
        Err(error) => Err(failed("SetClipboardData", &error)),
    }
}

/// The number of a registered format.
fn registered(name: &str) -> Option<u32> {
    let name = wide(name);
    // SAFETY: the name ends in NUL and outlives the call.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerclipboardformatw
    let format = unsafe { RegisterClipboardFormatW(PCWSTR(name.as_ptr())) };
    (format != 0).then_some(format)
}

/// Adds the formats that keep the text out of clipboard history and cloud sync, except those in `present`.
pub fn mark_private(_open: &Open, present: &[u32]) {
    for (name, value) in PRIVACY_FORMATS {
        let marked = match registered(name) {
            Some(format) if !present.contains(&format) => put_bytes(format, &value.to_le_bytes()),
            Some(_) => Ok(()),
            None => Err(ClipError::Failed("RegisterClipboardFormatW failed".into())),
        };
        if marked.is_err() {
            tracing::warn!(format = name, "the text could not be marked as private");
        }
    }
}

/// Fills the emptied clipboard with what was saved.
pub fn put_back(open: &Open, copy: &Copy) -> Result<(), ClipError> {
    let present: Vec<u32> = copy.0.iter().map(|&(format, _)| format).collect();
    // Restored content was in the history when the user copied it; do not add it again.
    mark_private(open, &present);
    let mut last_error = None;
    let mut done = 0;
    for (format, data) in &copy.0 {
        let result = match data {
            Data::Memory(bytes) => put_bytes(*format, bytes),
            Data::Bitmap(bitmap) => put_bitmap(*format, *bitmap),
        };
        match result {
            Ok(()) => done += 1,
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) if done == 0 => Err(error),
        _ => Ok(()),
    }
}

/// Gives the clipboard a further copy, so that ours can be put back again after a later paste.
fn put_bitmap(format: u32, bitmap: HBITMAP) -> Result<(), ClipError> {
    // SAFETY: our own bitmap; the copy belongs to the clipboard if the next call succeeds.
    let copy = unsafe { CopyImage(HANDLE(bitmap.0), IMAGE_BITMAP, 0, 0, IMAGE_FLAGS(0)) }
        .map_err(|e| failed("CopyImage", &e))?;
    // SAFETY: the clipboard is open and ours; it takes over the handle on success.
    match unsafe { SetClipboardData(format, Some(copy)) } {
        Ok(_) => Ok(()),
        Err(error) => {
            // SAFETY: the call failed, so the handle is still ours.
            let _ = unsafe { DeleteObject(HGDIOBJ(copy.0)) };
            Err(failed("SetClipboardData", &error))
        }
    }
}
