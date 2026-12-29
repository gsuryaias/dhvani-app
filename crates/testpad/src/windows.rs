//! The Windows window: one plain `EDIT` box, so that what Windows itself does with Ctrl+V is what is tested.
//! Every `unsafe` block is small and says which rule it relies on.

use std::cell::{Cell, OnceCell};
use std::io::Write as _;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
use ::windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use ::windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CallWindowProcW, CreateWindowExW, DefWindowProcW, DispatchMessageW, EN_CHANGE,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, GWLP_WNDPROC, GetClientRect, GetForegroundWindow,
    GetMessageW, GetWindowTextLengthW, GetWindowTextW, MSG, MoveWindow, PostQuitMessage,
    RegisterClassExW, SW_SHOWNORMAL, SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_DESTROY, WM_PASTE, WM_SETFOCUS,
    WM_SIZE, WM_TIMER, WNDCLASSEXW, WNDPROC, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};
use ::windows::core::{PCWSTR, w};
use anyhow::{Context, Result, ensure};

use crate::options::{Options, write_atomically};

/// The checks find the window by this, so that its title need not be unique.
const CLASS: PCWSTR = w!("DhvaniTestpad");

struct Pad {
    options: Options,
    window: HWND,
    edit: HWND,
    /// The `EDIT` control's own procedure, which ours stands in front of.
    original: WNDPROC,
    started: Instant,
    announced: Cell<bool>,
    warned: Cell<bool>,
}

thread_local! {
    /// Set once, before the first message that needs it. Never borrowed mutably, so that a message arriving
    /// inside another, as `EN_CHANGE` does inside `WM_PASTE`, is no trouble.
    static PAD: OnceCell<Pad> = const { OnceCell::new() };
}

fn with<T>(f: impl FnOnce(&Pad) -> T) -> Option<T> {
    PAD.with(|pad| pad.get().map(f))
}

fn text_of(edit: HWND) -> String {
    // SAFETY: our own control; the length is only a size to start from.
    let length = unsafe { GetWindowTextLengthW(edit) };
    let mut buffer = vec![0u16; usize::try_from(length).unwrap_or(0) + 1];
    // SAFETY: the buffer and its length are passed together.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowtextw
    let copied = unsafe { GetWindowTextW(edit, &mut buffer) };
    buffer.truncate(usize::try_from(copied).unwrap_or(0));
    String::from_utf16_lossy(&buffer)
}

fn write_out(pad: &Pad) {
    let Some(path) = &pad.options.out else {
        return;
    };
    let text = text_of(pad.edit);
    // Windows will not replace a file that a reader has open at this moment, so a few tries.
    for attempt in 1.. {
        match write_atomically(path, &text) {
            Ok(()) => break,
            Err(_) if attempt < 50 => std::thread::sleep(Duration::from_millis(10)),
            Err(error) => {
                eprintln!("testpad: cannot write the output file: {error}");
                break;
            }
        }
    }
}

fn on_tick(pad: &Pad) {
    let elapsed = pad.started.elapsed();
    if pad.options.quit_after.is_some_and(|limit| elapsed >= limit) {
        write_out(pad);
        // SAFETY: ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
        return;
    }
    if pad.announced.get() {
        return;
    }
    // SAFETY: takes nothing.
    if unsafe { GetForegroundWindow() } == pad.window {
        pad.announced.set(true);
        println!("ready pid={}", std::process::id());
        // A test waits for this line, and standard output is buffered when redirected.
        let _ = std::io::stdout().flush();
    } else if elapsed >= Duration::from_secs(5) && !pad.warned.replace(true) {
        eprintln!("testpad: not in front after 5 s, still waiting");
    }
}

/// In front of the text box's own procedure, for `--refuse-paste` and `--slow-paste`. Ctrl+V, Shift+Insert and
/// the right-click menu all reach the box as `WM_PASTE`.
/// <https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-paste>
unsafe extern "system" fn edit_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some((original, refuse, delay)) = with(|pad| {
        (
            pad.original,
            pad.options.refuse_paste,
            pad.options.slow_paste,
        )
    }) else {
        // SAFETY: passes on the arguments Windows gave this procedure.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    if message == WM_PASTE {
        if refuse {
            return LRESULT(0);
        }
        // A slow app is busy when the key arrives and reads the clipboard later. Sleeping here does that.
        if let Some(delay) = delay {
            std::thread::sleep(delay);
        }
    }
    // SAFETY: `original` is the procedure the control had, called with the arguments Windows gave ours.
    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-callwindowprocw
    unsafe { CallWindowProcW(original, window, message, wparam, lparam) }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER => {
            with(on_tick);
        }
        // The notification of a change sits in the high word.
        WM_COMMAND if (wparam.0 >> 16) as u32 == EN_CHANGE => {
            with(write_out);
        }
        WM_SIZE => {
            with(|pad| fill(pad.window, pad.edit));
        }
        WM_SETFOCUS => {
            with(|pad| {
                // SAFETY: our own control.
                let _ = unsafe { SetFocus(Some(pad.edit)) };
            });
        }
        WM_DESTROY => {
            with(write_out);
            // SAFETY: ends this thread's message loop.
            unsafe { PostQuitMessage(0) };
        }
        // SAFETY: passes on the arguments Windows gave this procedure.
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    LRESULT(0)
}

/// Makes the text box as large as the window's inside.
fn fill(window: HWND, edit: HWND) {
    let mut area = RECT::default();
    // SAFETY: our own windows, and a rectangle for the answer.
    unsafe {
        if GetClientRect(window, &mut area).is_ok() {
            let _ = MoveWindow(edit, 0, 0, area.right, area.bottom, true);
        }
    }
}

pub fn run(options: Options) -> Result<()> {
    if let Some(out) = &options.out {
        write_atomically(out, "").context("cannot write the output file")?;
    }
    // SAFETY: a null name asks for the program itself.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }?;
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_procedure),
        hInstance: instance.into(),
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: the structure and the static name live for the call, and Windows copies both.
    let atom = unsafe { RegisterClassExW(&class) };
    ensure!(atom != 0, "the window class could not be registered");
    // SAFETY: the class is registered and no creation data is passed.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("testpad"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            520,
            260,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }?;
    // SAFETY: `EDIT` is a class of the system; the parent is the window just made.
    // https://learn.microsoft.com/en-us/windows/win32/controls/edit-control-styles
    let edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            0,
            0,
            0,
            0,
            Some(window),
            None,
            Some(instance.into()),
            None,
        )
    }?;
    fill(window, edit);
    // SAFETY: replaces the procedure of our own control with one of the same signature, and keeps the old one.
    // https://learn.microsoft.com/en-us/windows/win32/winmsg/about-window-procedures#window-procedure-subclassing
    let before = unsafe {
        SetWindowLongPtrW(
            edit,
            GWLP_WNDPROC,
            edit_procedure as *const () as usize as isize,
        )
    };
    ensure!(before != 0, "the text box could not be watched");
    // SAFETY: what SetWindowLongPtrW gave is the control's window procedure, and not null.
    let original = unsafe { std::mem::transmute::<isize, WNDPROC>(before) };
    PAD.with(|pad| {
        let _ = pad.set(Pad {
            options,
            window,
            edit,
            original,
            started: Instant::now(),
            announced: Cell::new(false),
            warned: Cell::new(false),
        });
    });
    // SAFETY: our own windows. Windows may refuse the foreground; the timer then warns.
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);
        let _ = SetFocus(Some(edit));
    }
    // SAFETY: a timer of this window, delivered as WM_TIMER.
    ensure!(
        unsafe { SetTimer(Some(window), 1, 20, None) } != 0,
        "no timer"
    );
    let mut message = MSG::default();
    // SAFETY: the usual loop of this thread. GetMessageW gives 0 for WM_QUIT and -1 for a failure.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: the message just received. TranslateMessage is what turns Ctrl+V into its character.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    Ok(())
}
