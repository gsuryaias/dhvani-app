//! Small wrappers around Windows calls that several parts need.

use std::panic::{AssertUnwindSafe, catch_unwind};

use ::windows::Win32::Foundation::{
    CloseHandle, ERROR_CLASS_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HINSTANCE, HWND,
    LPARAM, LRESULT, WPARAM,
};
use ::windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::System::Registry::{
    HKEY, REG_ROUTINE_FLAGS, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use ::windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use ::windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
    HWND_MESSAGE, RegisterClassExW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSEXW, WNDPROC,
};
use ::windows::core::PCWSTR;

use super::PlatformError;
use super::front::{Owner, Window};

/// `text` with a NUL at the end, for the `W` functions.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn instance() -> Result<HINSTANCE, PlatformError> {
    // SAFETY: a null name asks for the handle of the program itself, which lives as long as the process.
    // https://learn.microsoft.com/en-us/windows/win32/api/libloaderapi/nf-libloaderapi-getmodulehandlew
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }?;
    Ok(module.into())
}

/// Registers a window class once. A second call with the same name is not an error.
pub fn register_class(
    name: &[u16],
    proc: WNDPROC,
    cursor: Option<::windows::Win32::UI::WindowsAndMessaging::HCURSOR>,
) -> Result<(), PlatformError> {
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: proc,
        hInstance: instance()?,
        hCursor: cursor.unwrap_or_default(),
        lpszClassName: PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `class` and the name it points to live until the call returns, and the system copies both.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerclassexw
    let atom = unsafe { RegisterClassExW(&class) };
    // SAFETY: reads this thread's last error.
    if atom == 0 && unsafe { GetLastError() } != ERROR_CLASS_ALREADY_EXISTS {
        return Err(PlatformError::last("RegisterClassExW"));
    }
    Ok(())
}

/// A window that is never shown and only receives messages.
/// <https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features#message-only-windows>
pub fn message_window(class: &[u16]) -> Result<HWND, PlatformError> {
    let hinstance = instance()?;
    // SAFETY: the class is registered, the name outlives the call, and no creation data is passed.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(hinstance),
            None,
        )
    }?;
    Ok(window)
}

/// Runs a window procedure so that a panic in it cannot cross into Windows, where it would end the program.
pub fn guard(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    handle: impl FnOnce() -> Option<LRESULT>,
) -> LRESULT {
    match catch_unwind(AssertUnwindSafe(handle)) {
        Ok(Some(result)) => result,
        Ok(None) | Err(_) => {
            // SAFETY: passes on the arguments Windows gave this procedure.
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
    }
}

/// A process's token tells whether it runs as administrator.
fn elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    // SAFETY: `process` is a live process handle; `token` receives a handle that is closed below.
    // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openprocesstoken
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: the buffer is a TOKEN_ELEVATION and its size is passed with it.
    // https://learn.microsoft.com/en-us/windows/win32/api/winnt/ns-winnt-token_elevation
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
    };
    // SAFETY: closes the handle opened above, once.
    let _ = unsafe { CloseHandle(token) };
    read.ok()?;
    Some(elevation.TokenIsElevated != 0)
}

/// Whether this program runs as administrator, so that no window is closed to it.
pub fn we_are_elevated() -> bool {
    // SAFETY: the pseudo handle of this process needs no closing.
    elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
}

/// Who owns the window of process `id`, as far as we may know.
fn owner_of(id: u32) -> Owner {
    // SAFETY: asks only for limited rights; the handle is closed below.
    // https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-openprocess
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }) else {
        return Owner::Closed;
    };
    let answer = elevated(process);
    // SAFETY: closes the handle opened above, once.
    let _ = unsafe { CloseHandle(process) };
    match answer {
        Some(true) => Owner::Elevated,
        Some(false) => Owner::Normal,
        // A token we may not read belongs to a more privileged program.
        None => Owner::Closed,
    }
}

/// The window in front and the process behind it.
pub fn foreground() -> Option<(HWND, u32)> {
    // SAFETY: takes nothing; returns null while no window is in front.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getforegroundwindow
    let window = unsafe { GetForegroundWindow() };
    if window.is_invalid() {
        return None;
    }
    let mut id = 0;
    // SAFETY: a stale window handle gives 0, which is handled.
    let thread = unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    (thread != 0 && id != 0).then_some((window, id))
}

/// The window in front, the process behind it, and how privileged that is.
pub fn front_window() -> Option<(HWND, u32, Window)> {
    let (window, id) = foreground()?;
    // SAFETY: takes nothing.
    let ours = id == unsafe { GetCurrentProcessId() };
    let owner = if ours { Owner::Normal } else { owner_of(id) };
    Some((window, id, Window { ours, owner }))
}

/// The class name of a window, empty when Windows does not say.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getclassnamew>
pub fn class_name(window: HWND) -> String {
    let mut name = [0; 64];
    // SAFETY: the buffer and its length are passed together; a longer name is cut off, and a stale handle gives 0.
    let length = unsafe { GetClassNameW(window, &mut name) };
    let length = usize::try_from(length).unwrap_or(0).min(name.len());
    String::from_utf16_lossy(&name[..length])
}

/// A value of this kind from the registry, or None.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-reggetvaluew>
fn registry_value(root: HKEY, key: &str, name: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let key = wide(key);
    let name = wide(name);
    let mut buffer = [0u8; 2048];
    let mut length = buffer.len() as u32;
    // SAFETY: the strings end in NUL; the buffer and its size are passed together, and `length` receives the
    // bytes written. A value larger than the buffer is reported as an error.
    let result = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut length),
        )
    };
    (result == ERROR_SUCCESS).then(|| buffer[..(length as usize).min(buffer.len())].to_vec())
}

pub fn registry_text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let bytes = registry_value(root, key, name, RRF_RT_REG_SZ)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|&unit| unit != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

pub fn registry_bytes(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
    registry_value(root, key, name, RRF_RT_REG_BINARY)
}

pub fn registry_number(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let bytes = registry_value(root, key, name, RRF_RT_REG_DWORD)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// While this lives, coordinates on this thread are physical pixels on every screen. The manifest asks for the
/// same for the whole program; this covers a build without it.
/// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setthreaddpiawarenesscontext>
pub struct DpiAware(DPI_AWARENESS_CONTEXT);

impl DpiAware {
    pub fn new() -> DpiAware {
        // SAFETY: changes only this thread's setting and returns the one before.
        DpiAware(unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        })
    }
}

impl Drop for DpiAware {
    fn drop(&mut self) {
        // A null value means the call above failed and there is nothing to put back.
        if !self.0.0.is_null() {
            // SAFETY: puts back the value this thread had.
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}
