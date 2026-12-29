//! Drives Dhvani's Windows parts by themselves, with made-up text, so that the checks in `scripts/checks/windows`
//! can try them on a machine with no microphone and no person:
//! `cargo run -p dhvani-platform --example drive_windows -- <command>`.
//!
//! ```text
//! probe                         can this machine hear a hook and a hotkey, and ask for delayed clipboard text?
//! send <step>...                press keys and click: down:ctrl tap:v up:ctrl wait:200 type:words click:10,20
//!                               activate:ClassName
//! front                         the class name of the window in front
//! keys --chord <keys> [--for s] [--cancel] [--hands-free] [--rebind <keys> --after ms]
//! hold --chord <keys> [--for s] hold those keys, as another program would
//! paste [--text t]... [--count n] [--together] [--gap ms] [--copy] [--no-restore] [--finish-after ms]
//!       [--stay ms] [--for s]
//! clip-hold --ms n              hold the clipboard open
//! pill <state> [--for s]        show one state of the pill
//! setup [--step languages|first-words|pasting] [--download] [--for s]
//!                               show the setup window on made-up state, which follows its buttons
//! ```
//!
//! `probe`, `send`, `front`, `hold` and `clip-hold` use no code of Dhvani's but its name for keys: they say what
//! the machine can do. The others run Dhvani's own parts and print each event as it comes, one line each.
//!
//! Exit codes: 0 done, 1 what was expected did not happen, 2 wrong arguments, 77 cannot run here.
//!
//! Its own tests are not part of `cargo test --workspace`: `cargo test -p dhvani-platform --example drive_windows`.

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(windows)]
    {
        windows_driver::run(std::env::args().skip(1).collect())
    }
    #[cfg(not(windows))]
    {
        eprintln!("blocked: the Windows driver runs only on Windows");
        ExitCode::from(77)
    }
}

/// What can be said about the arguments without Windows.
#[cfg_attr(not(windows), allow(dead_code))]
mod plain {
    use dhvani_core::{
        Access, Button, KeySpec, Lang, LanguageChoice, SetupDownload, SetupEvent, SetupState,
        SetupStep,
    };

    /// One step of `send`.
    #[derive(Debug, PartialEq)]
    pub enum Step {
        Down(u16),
        Up(u16),
        Tap(u16),
        Wait(u64),
        Type(String),
        Click(i32, i32),
        Activate(String),
    }

    /// The virtual-key code of a key by its name here.
    /// <https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes>
    pub fn key(name: &str) -> Option<u16> {
        Some(match name {
            "ctrl" => 0xA2,
            "rctrl" => 0xA3,
            "alt" => 0xA4,
            "ralt" => 0xA5,
            "shift" => 0xA0,
            "win" => 0x5B,
            "space" => 0x20,
            "esc" => 0x1B,
            "enter" => 0x0D,
            "tab" => 0x09,
            _ => {
                let mut letters = name.chars();
                match (letters.next(), letters.as_str()) {
                    (Some(c @ 'a'..='z'), "") => u16::from(c.to_ascii_uppercase() as u8),
                    (Some(c @ '0'..='9'), "") => u16::from(c as u8),
                    (Some('f'), number) => {
                        let number: u16 = number.parse().ok().filter(|n| (1..=24).contains(n))?;
                        // F1 is 0x70, and the others follow.
                        0x6F + number
                    }
                    _ => return None,
                }
            }
        })
    }

    /// The keys that Windows wants marked as "extended": those a plain keyboard has twice on the right, and the
    /// Windows key. <https://learn.microsoft.com/en-us/windows/win32/inputdev/about-keyboard-input#extended-key-flag>
    pub fn is_extended(key: u16) -> bool {
        matches!(key, 0xA3 | 0xA5 | 0x5B | 0x5C)
    }

    pub fn step(text: &str) -> Result<Step, String> {
        let bad = || format!("not a step: {text}");
        let (what, rest) = text.split_once(':').ok_or_else(bad)?;
        Ok(match what {
            "down" => Step::Down(key(rest).ok_or_else(bad)?),
            "up" => Step::Up(key(rest).ok_or_else(bad)?),
            "tap" => Step::Tap(key(rest).ok_or_else(bad)?),
            "wait" => Step::Wait(rest.parse().map_err(|_| bad())?),
            "type" => Step::Type(rest.to_owned()),
            "click" => {
                let (x, y) = rest.split_once(',').ok_or_else(bad)?;
                Step::Click(x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?)
            }
            "activate" if !rest.is_empty() => Step::Activate(rest.to_owned()),
            _ => return Err(bad()),
        })
    }

    /// The value after `name`, if `name` is there.
    pub fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
        let at = args.iter().position(|arg| arg == name)?;
        args.get(at + 1).map(String::as_str)
    }

    /// Every value given with `name`, in order.
    pub fn values<'a>(args: &'a [String], name: &str) -> Vec<&'a str> {
        args.windows(2)
            .filter(|pair| pair[0] == name)
            .map(|pair| pair[1].as_str())
            .collect()
    }

    pub fn flag(args: &[String], name: &str) -> bool {
        args.iter().any(|arg| arg == name)
    }

    /// The number after `name`, or `or`. A value that is no number is an error, not `or`.
    pub fn number(args: &[String], name: &str, or: u64) -> Result<u64, String> {
        if !flag(args, name) {
            return Ok(or);
        }
        value(args, name)
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| format!("{name} wants a whole number"))
    }

    /// The made-up text of dictation `number`, counted from 1. The checks know it by heart.
    pub fn words(number: u64) -> String {
        format!("Made-up words number {number}.")
    }

    // ---- the setup window's made-up state --------------------------------------------------------------------

    /// A page of the setup window by its name here.
    pub fn page(name: &str) -> Option<SetupStep> {
        Some(match name {
            "languages" => SetupStep::Languages,
            "first-words" => SetupStep::FirstWords,
            "pasting" => SetupStep::Pasting,
            _ => return None,
        })
    }

    /// What the pretend download is said to weigh.
    const DOWNLOAD: u64 = 110_000_000;

    /// The window's state on `step`: three languages, nothing downloaded, Right Ctrl.
    pub fn made_up(step: SetupStep) -> SetupState {
        let choice = |lang, name: &str, letter: &str, bytes| LanguageChoice {
            lang,
            name: name.to_owned(),
            letter: letter.to_owned(),
            bytes,
            ticked: true,
            ready: false,
        };
        SetupState {
            step,
            languages: vec![
                choice(Lang::ENGLISH, "English", "A", 33_000_000),
                choice(Lang::TELUGU, "తెలుగు", "అ", 39_000_000),
                choice(Lang::HINDI, "हिन्दी", "अ", 32_000_000),
            ],
            helper_bytes: 6_000_000,
            download_bytes: DOWNLOAD,
            download: SetupDownload::NotStarted,
            hotkey: KeySpec::Button(Button::RightControl),
            other_hotkeys: [
                "RightControl",
                "Ctrl+Meta",
                "Ctrl+Alt+Space",
                "Ctrl+Shift+Space",
                "Ctrl+Alt+D",
            ]
            .iter()
            .filter_map(|name| name.parse().ok())
            .collect(),
            hotkey_error: None,
            microphone: Access::Allowed,
            paste: Access::Allowed,
            paste_apps: Vec::new(),
            read_clipboard: Access::Allowed,
            restore_clipboard: true,
            practice: None,
            steps: vec![
                SetupStep::Languages,
                SetupStep::FirstWords,
                SetupStep::Pasting,
            ],
            card: false,
            adding: false,
            listed_apps: Vec::new(),
            login: None,
            misplaced: false,
            missed_app: None,
            key_felt: false,
        }
    }

    /// The pretend download with `done` bytes in. The first ticked language is ready half way.
    fn moving(done: u64, languages: &[LanguageChoice]) -> SetupDownload {
        let mut waiting = languages.iter().filter(|l| l.ticked).map(|l| l.lang);
        let ready = if done >= DOWNLOAD / 2 {
            waiting.next().into_iter().collect()
        } else {
            Vec::new()
        };
        SetupDownload::Running {
            done,
            total: DOWNLOAD,
            ready,
            next: waiting.next(),
        }
    }

    /// Changes the made-up state as Dhvani would after a button. Nothing is downloaded, opened or kept.
    /// True: the window is done with.
    pub fn answer(state: &mut SetupState, event: SetupEvent) -> bool {
        match event {
            SetupEvent::Tick(lang, on) => {
                for choice in state.languages.iter_mut().filter(|l| l.lang == lang) {
                    choice.ticked = on;
                }
            }
            SetupEvent::Download | SetupEvent::RetryDownload => {
                state.download = moving(0, &state.languages);
            }
            SetupEvent::CancelDownload => state.download = SetupDownload::NotStarted,
            SetupEvent::StartNow => state.step = SetupStep::FirstWords,
            SetupEvent::Continue => state.step = SetupStep::Pasting,
            SetupEvent::UseHotkey(keys) => state.hotkey = keys,
            SetupEvent::PutBackClipboard(on) => state.restore_clipboard = on,
            SetupEvent::Done | SetupEvent::Closed => return true,
            _ => {}
        }
        false
    }

    /// Moves the pretend download on by a fiftieth, and says how many hundredths are in. None: nothing moves.
    pub fn advance(state: &mut SetupState) -> Option<u64> {
        let SetupDownload::Running { done, .. } = state.download else {
            return None;
        };
        let done = done + DOWNLOAD / 50;
        if done < DOWNLOAD {
            state.download = moving(done, &state.languages);
            return Some(done * 100 / DOWNLOAD);
        }
        for choice in &mut state.languages {
            choice.ready = choice.ticked;
        }
        state.download = SetupDownload::Finished;
        Some(100)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn keys_have_the_numbers_windows_gives_them() {
            assert_eq!(key("a"), Some(0x41));
            assert_eq!(key("z"), Some(0x5A));
            assert_eq!(key("0"), Some(0x30));
            assert_eq!(key("f1"), Some(0x70));
            assert_eq!(key("f13"), Some(0x7C));
            assert_eq!(key("f24"), Some(0x87));
            assert_eq!(key("f"), Some(0x46));
            for wrong in ["", "f0", "f25", "ab", "A"] {
                assert_eq!(key(wrong), None, "{wrong}");
            }
            assert!(is_extended(0xA3) && !is_extended(0xA2));
        }

        #[test]
        fn steps_are_read_or_refused() {
            assert_eq!(step("down:ctrl"), Ok(Step::Down(0xA2)));
            assert_eq!(step("wait:200"), Ok(Step::Wait(200)));
            assert_eq!(step("click:10,-2"), Ok(Step::Click(10, -2)));
            assert_eq!(step("type:a:b"), Ok(Step::Type("a:b".into())));
            for wrong in ["ctrl", "down:none", "wait:x", "click:1", "activate:", "x:1"] {
                assert!(step(wrong).is_err(), "{wrong}");
            }
        }

        #[test]
        fn arguments_are_found() {
            let args: Vec<String> = "--text a --count 3 --together --text b"
                .split(' ')
                .map(str::to_owned)
                .collect();
            assert_eq!(values(&args, "--text"), ["a", "b"]);
            assert_eq!(number(&args, "--count", 1), Ok(3));
            assert_eq!(number(&args, "--gap", 7), Ok(7));
            assert!(number(&args, "--together", 1).is_err());
            assert!(flag(&args, "--together") && !flag(&args, "--copy"));
        }

        #[test]
        fn the_setup_pages_have_something_to_show() {
            assert_eq!(page("first-words"), Some(SetupStep::FirstWords));
            assert_eq!(page("ready"), None);
            let state = made_up(SetupStep::Languages);
            assert!(state.languages.iter().all(|l| l.ticked && !l.ready));
            assert_eq!(state.languages.len(), 3);
            // Every name of a key was read.
            assert_eq!(state.other_hotkeys.len(), 5);
            assert!(state.other_hotkeys.contains(&state.hotkey));
        }

        #[test]
        fn the_setup_state_follows_the_buttons() {
            let mut state = made_up(SetupStep::Languages);
            assert!(!answer(&mut state, SetupEvent::Tick(Lang::ENGLISH, false)));
            assert!(!state.languages[0].ticked && state.languages[1].ticked);
            assert_eq!(advance(&mut state), None);
            answer(&mut state, SetupEvent::Download);
            let mut ready_at = None;
            let mut last = 0;
            while let Some(percent) = advance(&mut state) {
                assert!(percent > last, "{percent}");
                last = percent;
                if let SetupDownload::Running { ready, next, .. } = &state.download
                    && !ready.is_empty()
                    && ready_at.is_none()
                {
                    // Telugu: English is not ticked.
                    assert_eq!(ready.as_slice(), [Lang::TELUGU]);
                    assert_eq!(*next, Some(Lang::HINDI));
                    ready_at = Some(percent);
                }
            }
            assert_eq!((ready_at, last), (Some(50), 100));
            assert_eq!(state.download, SetupDownload::Finished);
            assert!(!state.languages[0].ready && state.languages[1].ready);
            assert!(!answer(&mut state, SetupEvent::StartNow));
            assert_eq!(state.step, SetupStep::FirstWords);
            let other = state.other_hotkeys[1];
            answer(&mut state, SetupEvent::UseHotkey(other));
            assert_eq!(state.hotkey, other);
            assert!(!answer(&mut state, SetupEvent::Continue));
            assert_eq!(state.step, SetupStep::Pasting);
            answer(&mut state, SetupEvent::PutBackClipboard(false));
            assert!(!state.restore_clipboard);
            assert!(answer(&mut state, SetupEvent::Done));
            assert!(answer(&mut state, SetupEvent::Closed));
        }
    }
}

#[cfg(windows)]
mod windows_driver {
    use std::collections::HashSet;
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::mpsc::{self, Receiver};
    use std::time::{Duration, Instant};

    use ::windows::Win32::Foundation::{
        ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, SetLastError, WPARAM,
    };
    use ::windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use ::windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use ::windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS,
        KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC,
        MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEINPUT, MapVirtualKeyW, RegisterHotKey, SendInput,
        UnregisterHotKey, VIRTUAL_KEY,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        FindWindowW, GetClassNameW, GetForegroundWindow, HWND_MESSAGE, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassExW, SetCursorPos, SetForegroundWindow, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_HOTKEY, WM_RENDERALLFORMATS, WM_RENDERFORMAT, WNDCLASSEXW,
    };
    use ::windows::core::{PCWSTR, w};

    use dhvani_core::{
        Event, EventSender, Hotkeys, Inserted, Inserter, KeySpec, Lang, Overlay, OverlayState,
        Problem, SetupEvent, SetupWindow, Spoken,
    };
    use dhvani_platform::windows::hotkey::WindowsHotkeys;
    use dhvani_platform::windows::keys::virtual_key;
    use dhvani_platform::windows::overlay::WindowsOverlay;
    use dhvani_platform::windows::paste::WindowsInserter;
    use dhvani_platform::windows::setup::WindowsSetup;

    use super::plain::{self, Step};

    /// The clipboard's number for Unicode text.
    /// <https://learn.microsoft.com/en-us/windows/win32/dataxchg/standard-clipboard-formats>
    const CF_UNICODETEXT: u32 = 13;

    type Outcome = Result<ExitCode, String>;

    pub fn run(args: Vec<String>) -> ExitCode {
        let Some((command, rest)) = args.split_first() else {
            eprintln!("drive_windows: no command; see the top of the file");
            return ExitCode::from(2);
        };
        // The checks click by the screen's own pixels.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setprocessdpiawarenesscontext
        // SAFETY: passes a constant of Windows. It only fails when this was settled before.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let outcome = match command.as_str() {
            "probe" => probe(),
            "send" => send(rest),
            "front" => front(),
            "keys" => keys(rest),
            "hold" => hold(rest),
            "paste" => paste(rest),
            "clip-hold" => clip_hold(rest),
            "pill" => pill(rest),
            "setup" => setup(rest),
            _ => Err(format!("unknown command {command}")),
        };
        match outcome {
            Ok(code) => code,
            Err(message) => {
                eprintln!("drive_windows: {message}");
                ExitCode::from(2)
            }
        }
    }

    // ---- the message loop ------------------------------------------------------------------------------------

    /// Runs this thread's messages until `done` says so or `limit` passes. `done` sees each message before it is
    /// handed on, and is also asked between messages, with none.
    fn pump(limit: Duration, mut done: impl FnMut(Option<&MSG>) -> bool) {
        let until = Instant::now() + limit;
        let mut message = MSG::default();
        loop {
            // SAFETY: the usual loop of this thread.
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                if done(Some(&message)) {
                    return;
                }
                // SAFETY: the message just received.
                unsafe {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            if done(None) || Instant::now() >= until {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    // ---- keys and the mouse ----------------------------------------------------------------------------------

    fn key_input(key: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn press(key: u16, release: bool) -> INPUT {
        // SAFETY: takes numbers and returns one.
        let scan = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC) };
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if release {
            flags |= KEYEVENTF_KEYUP;
        }
        if plain::is_extended(key) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        key_input(key, scan as u16, flags)
    }

    /// Text as Unicode characters, which no keyboard layout changes.
    fn characters(text: &str) -> Vec<INPUT> {
        text.encode_utf16()
            .flat_map(|unit| {
                [
                    key_input(0, unit, KEYEVENTF_UNICODE),
                    key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
                ]
            })
            .collect()
    }

    fn mouse(flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        }
    }

    /// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput>
    fn put(inputs: &[INPUT]) -> Result<(), String> {
        // SAFETY: whole INPUT structures, and the size of one.
        let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        if sent as usize == inputs.len() {
            Ok(())
        } else {
            Err(format!("Windows took {sent} of {} inputs", inputs.len()))
        }
    }

    fn activate(class: &str) -> Result<(), String> {
        let name: Vec<u16> = class.encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in NUL and outlives the call.
        let window = unsafe { FindWindowW(PCWSTR(name.as_ptr()), PCWSTR::null()) }
            .map_err(|_| format!("there is no window of class {class}"))?;
        // Windows lets a program bring a window forward when the last input was its own. 0xE8 is assigned to no
        // key, so nothing else notices.
        put(&[press(0xE8, false), press(0xE8, true)])?;
        // SAFETY: a stale handle only makes the call fail.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow
        if unsafe { SetForegroundWindow(window) }.as_bool() {
            Ok(())
        } else {
            Err(format!("Windows did not bring {class} to the front"))
        }
    }

    fn send(args: &[String]) -> Outcome {
        let steps = args
            .iter()
            .map(|arg| plain::step(arg))
            .collect::<Result<Vec<_>, _>>()?;
        for step in steps {
            match step {
                Step::Down(key) => put(&[press(key, false)])?,
                Step::Up(key) => put(&[press(key, true)])?,
                Step::Tap(key) => put(&[press(key, false), press(key, true)])?,
                Step::Wait(ms) => std::thread::sleep(Duration::from_millis(ms)),
                Step::Type(text) => put(&characters(&text))?,
                Step::Click(x, y) => {
                    // SAFETY: takes two numbers.
                    unsafe { SetCursorPos(x, y) }.map_err(|_| "the pointer could not be moved")?;
                    put(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)])?;
                }
                Step::Activate(class) => activate(&class)?,
            }
            // A person's keys do not all arrive in the same instant.
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(ExitCode::SUCCESS)
    }

    fn front() -> Outcome {
        // SAFETY: takes nothing; null while no window is in front.
        let window = unsafe { GetForegroundWindow() };
        let mut name = [0u16; 64];
        // SAFETY: the buffer and its length are passed together; a null handle gives 0.
        let length = unsafe { GetClassNameW(window, &mut name) };
        let length = usize::try_from(length).unwrap_or(0).min(name.len());
        println!("front: {}", String::from_utf16_lossy(&name[..length]));
        Ok(ExitCode::SUCCESS)
    }

    // ---- what the machine can do -----------------------------------------------------------------------------

    static HOOK_HEARD: AtomicU32 = AtomicU32::new(0);
    static ASKED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 {
            HOOK_HEARD.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: passes on the arguments Windows gave this procedure.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    /// Puts `text` on the clipboard as `CF_UNICODETEXT`. The clipboard is open and ours, or has just asked.
    fn give(text: &str) -> Result<(), String> {
        let bytes: Vec<u8> = text
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: a movable block of the asked size, as SetClipboardData requires.
        let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }.map_err(|e| e.message())?;
        // SAFETY: locks our block so that it stays put until GlobalUnlock.
        let pointer = unsafe { GlobalLock(memory) };
        if pointer.is_null() {
            return Err("GlobalLock failed".into());
        }
        // SAFETY: the block holds `bytes.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), pointer.cast::<u8>(), bytes.len()) };
        // SAFETY: undoes the lock.
        let _ = unsafe { GlobalUnlock(memory) };
        // SAFETY: the system owns the block once this succeeds. A block lost on failure ends with the program.
        unsafe { SetClipboardData(CF_UNICODETEXT, Some(HANDLE(memory.0))) }
            .map(|_| ())
            .map_err(|e| e.message())
    }

    const PROBE_TEXT: &str = "probe pasted";

    /// Renders what was promised. <https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-renderformat>
    unsafe extern "system" fn probe_procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_RENDERFORMAT && wparam.0 as u32 == CF_UNICODETEXT {
            ASKED.store(true, Ordering::SeqCst);
            if let Err(error) = give(PROBE_TEXT) {
                println!("clipboard: asked, but the text could not be given: {error}");
            }
            return LRESULT(0);
        }
        if message == WM_RENDERALLFORMATS {
            // Nothing is left behind for later: the promise ends with the program.
            return LRESULT(0);
        }
        // SAFETY: passes on the arguments Windows gave this procedure.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn probe_window() -> Result<HWND, String> {
        // SAFETY: a null name asks for the program itself.
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|e| e.message())?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(probe_procedure),
            hInstance: instance.into(),
            lpszClassName: w!("DhvaniProbe"),
            ..Default::default()
        };
        // SAFETY: the structure and the static name live for the call.
        if unsafe { RegisterClassExW(&class) } == 0 {
            return Err("the window class could not be registered".into());
        }
        // SAFETY: a registered class; a window for messages only.
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("DhvaniProbe"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            )
        }
        .map_err(|e| e.message())
    }

    fn promise(window: HWND) -> Result<(), String> {
        // SAFETY: our own window becomes the owner when the clipboard is emptied.
        unsafe { OpenClipboard(Some(window)) }.map_err(|e| e.message())?;
        // SAFETY: the clipboard is open.
        let emptied = unsafe { EmptyClipboard() }.map_err(|e| e.message());
        // SAFETY: clears this thread's error, to tell a success from a failure below.
        unsafe { SetLastError(ERROR_SUCCESS) };
        // SAFETY: the clipboard is open and ours. A null handle delays the rendering, and then the handle
        // returned is null on success too.
        // https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-operations#delayed-rendering
        let promised = match unsafe { SetClipboardData(CF_UNICODETEXT, None) } {
            Ok(_) => Ok(()),
            // SAFETY: reads the error the call above set.
            Err(_) if unsafe { GetLastError() } == ERROR_SUCCESS => Ok(()),
            Err(error) => Err(error.message()),
        };
        // SAFETY: closes what was opened above.
        let _ = unsafe { CloseClipboard() };
        emptied.and(promised)
    }

    /// Types made-up text into the window in front, then pastes a promised one there. The check reads both from
    /// testpad's file.
    fn probe() -> Outcome {
        const ID: i32 = 1;
        const F13: u32 = 0x7C;
        // SAFETY: a null name asks for the program itself.
        let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }.map_err(|e| e.message())?;
        // SAFETY: the procedure has the signature a low-level hook needs and stays for as long as the program.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowshookexw
        let installed =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(instance.into()), 0) };
        // SAFETY: a hotkey of this thread, released below.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey
        let registered =
            unsafe { RegisterHotKey(None, ID, MOD_CONTROL | MOD_ALT | MOD_SHIFT, F13) };
        let chord = [0xA2, 0xA4, 0xA0, F13 as u16];
        let mut keys: Vec<INPUT> = chord.iter().map(|&k| press(k, false)).collect();
        keys.extend(chord.iter().rev().map(|&k| press(k, true)));
        put(&keys)?;
        let mut hotkey = false;
        pump(Duration::from_secs(1), |message| {
            hotkey |= message.is_some_and(|m| m.message == WM_HOTKEY);
            hotkey && HOOK_HEARD.load(Ordering::SeqCst) > 0
        });
        match &registered {
            Err(error) => println!("hotkey: not registered ({})", error.message()),
            Ok(()) => {
                // SAFETY: the one registered above.
                let _ = unsafe { UnregisterHotKey(None, ID) };
                println!("hotkey: {}", if hotkey { "heard" } else { "nothing" });
            }
        }
        let heard = HOOK_HEARD.load(Ordering::SeqCst);
        match installed {
            Err(error) => println!("hook: not installed ({})", error.message()),
            Ok(installed) => {
                if heard > 0 {
                    println!("hook: heard {heard} keys");
                } else {
                    println!("hook: nothing");
                }
                // SAFETY: the hook installed above.
                let _ = unsafe { UnhookWindowsHookEx(installed) };
            }
        }

        put(&characters("probe typed "))?;
        pump(Duration::from_millis(500), |_| false);
        println!("typed: sent");

        let window = probe_window()?;
        promise(window)?;
        put(&[
            press(0xA2, false),
            press(0x56, false),
            press(0x56, true),
            press(0xA2, true),
        ])?;
        pump(Duration::from_secs(2), |_| false);
        let asked = ASKED.load(Ordering::SeqCst);
        println!(
            "clipboard: {}",
            if asked { "asked for" } else { "not asked for" }
        );
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(window) };

        let all = registered.is_ok() && hotkey && heard > 0 && asked;
        Ok(if all {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        })
    }

    // ---- Dhvani's hotkey -------------------------------------------------------------------------------------

    /// Events arrive here from wherever Dhvani's parts send them, and are read on this thread.
    fn events() -> (EventSender, Receiver<Event>) {
        let (into, from) = mpsc::channel();
        let sender: EventSender = Arc::new(move |event| {
            // The receiver outlives every sender's use.
            let _ = into.send(event);
        });
        (sender, from)
    }

    fn keys_of(text: &str) -> Result<KeySpec, String> {
        text.parse().map_err(|_| format!("not a hotkey: {text}"))
    }

    fn keys(args: &[String]) -> Outcome {
        let first = keys_of(plain::value(args, "--chord").ok_or("--chord is missing")?)?;
        let limit = Duration::from_secs(plain::number(args, "--for", 10)?);
        let cancel = plain::flag(args, "--cancel");
        let hands_free = plain::flag(args, "--hands-free");
        let mut rebind = match plain::value(args, "--rebind") {
            Some(text) => Some((
                keys_of(text)?,
                Duration::from_millis(plain::number(args, "--after", 1000)?),
            )),
            None => None,
        };
        let (sender, heard) = events();
        let mut hotkeys = WindowsHotkeys::new(sender).map_err(|e| e.to_string())?;
        if let Err(error) = hotkeys.bind(&first) {
            println!("bind failed: {error}");
            return Ok(ExitCode::FAILURE);
        }
        println!("bound: {first}");
        if hands_free {
            hotkeys.listen_for_cancel(true);
        }
        println!("ready");
        let started = Instant::now();
        let mut failed = false;
        pump(limit, |_| {
            while let Ok(event) = heard.try_recv() {
                println!("event: {event:?} at {}", started.elapsed().as_millis());
                // As the app does: Esc is taken only while a dictation is on.
                match event {
                    Event::KeyDown { .. } if cancel => hotkeys.listen_for_cancel(true),
                    Event::KeyUp if cancel && !hands_free => hotkeys.listen_for_cancel(false),
                    _ => {}
                }
            }
            if let Some((next, after)) = rebind
                && started.elapsed() >= after
            {
                rebind = None;
                match hotkeys.bind(&next) {
                    Ok(()) => println!("bound: {next}"),
                    Err(error) => {
                        println!("bind failed: {error}");
                        failed = true;
                    }
                }
            }
            false
        });
        Ok(if failed {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        })
    }

    /// Holds a chord the way any other program would.
    fn hold(args: &[String]) -> Outcome {
        const ID: i32 = 1;
        let text = plain::value(args, "--chord").ok_or("--chord is missing")?;
        let KeySpec::Chord(chord) = keys_of(text)? else {
            return Err("only a chord can be held".into());
        };
        let mut mods = HOT_KEY_MODIFIERS(0);
        for (held, flag) in [
            (chord.mods.ctrl, MOD_CONTROL),
            (chord.mods.alt, MOD_ALT),
            (chord.mods.shift, MOD_SHIFT),
            (chord.mods.meta, MOD_WIN),
        ] {
            if held {
                mods |= flag;
            }
        }
        let key = virtual_key(chord.key).ok_or("Windows has no such key")?;
        // SAFETY: a hotkey of this thread, which Windows releases when the program ends.
        unsafe { RegisterHotKey(None, ID, mods, u32::from(key)) }.map_err(|e| e.message())?;
        println!("held: {text}");
        pump(
            Duration::from_secs(plain::number(args, "--for", 10)?),
            |_| false,
        );
        // SAFETY: the one registered above.
        let _ = unsafe { UnregisterHotKey(None, ID) };
        Ok(ExitCode::SUCCESS)
    }

    // ---- Dhvani's paste --------------------------------------------------------------------------------------

    /// A dictation is over with one of these. `Read` and `Waiting` are followed by more.
    fn is_final(result: &Inserted) -> bool {
        matches!(
            result,
            Inserted::Pasted(_) | Inserted::OnClipboard(_) | Inserted::Failed(_)
        )
    }

    fn paste(args: &[String]) -> Outcome {
        let given = plain::values(args, "--text");
        let count = plain::number(args, "--count", given.len().max(1) as u64)?;
        let together = plain::flag(args, "--together");
        let gap = Duration::from_millis(plain::number(args, "--gap", 300)?);
        let stay = Duration::from_millis(plain::number(args, "--stay", 0)?);
        let limit = Duration::from_secs(plain::number(args, "--for", 30)?);
        let finish_after = match plain::number(args, "--finish-after", 0)? {
            0 => None,
            ms => Some(Duration::from_millis(ms)),
        };
        let text = |number: u64| {
            let at = (number - 1) as usize;
            Spoken::new(match given.get(at % given.len().max(1)) {
                Some(given) => (*given).to_owned(),
                None => plain::words(number),
            })
        };
        let (sender, heard) = events();
        let mut inserter = WindowsInserter::new(sender).map_err(|e| e.to_string())?;
        inserter.restore_clipboard(!plain::flag(args, "--no-restore"));
        println!("ready");
        if plain::flag(args, "--copy") {
            inserter.copy(&text(1));
            println!("copied");
            pump(stay, |_| false);
            inserter.finish();
            return Ok(ExitCode::SUCCESS);
        }

        let started = Instant::now();
        let mut sent = 0;
        let mut next_at = started;
        let mut over: HashSet<u64> = HashSet::new();
        let mut pasted: HashSet<u64> = HashSet::new();
        let mut finished = false;
        pump(limit, |_| {
            while let Ok(event) = heard.try_recv() {
                println!("event: {event:?} at {}", started.elapsed().as_millis());
                if let Event::Inserted(id, result) = &event {
                    if matches!(result, Inserted::Pasted(_)) {
                        pasted.insert(*id);
                    }
                    if is_final(result) && over.insert(*id) {
                        next_at = Instant::now() + gap;
                    }
                }
            }
            if sent < count && Instant::now() >= next_at && (together || over.len() as u64 == sent)
            {
                sent += 1;
                inserter.insert(sent, &text(sent));
                next_at = Instant::now() + gap;
            }
            // As the app quits: whatever is still promised is rendered, and the loop ends.
            finished = finish_after.is_some_and(|after| started.elapsed() >= after);
            finished || (over.len() as u64 == count && finish_after.is_none())
        });
        if !finished {
            pump(stay, |_| false);
        }
        inserter.finish();
        while let Ok(event) = heard.try_recv() {
            println!("event: {event:?} at {}", started.elapsed().as_millis());
            if let Event::Inserted(id, result) = &event
                && is_final(result)
            {
                if matches!(result, Inserted::Pasted(_)) {
                    pasted.insert(*id);
                }
                over.insert(*id);
            }
        }
        println!("pasted: {} of {count}", pasted.len());
        println!("over: {} of {count}", over.len());
        Ok(if finished || over.len() as u64 == count {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        })
    }

    fn clip_hold(args: &[String]) -> Outcome {
        let time = Duration::from_millis(plain::number(args, "--ms", 1000)?);
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: no owner: the clipboard is only held, not changed.
        while unsafe { OpenClipboard(None) }.is_err() {
            if Instant::now() > until {
                return Err("another program kept the clipboard".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("holding");
        std::thread::sleep(time);
        // SAFETY: closes what was opened above.
        let _ = unsafe { CloseClipboard() };
        println!("released");
        Ok(ExitCode::SUCCESS)
    }

    // ---- Dhvani's pill ---------------------------------------------------------------------------------------

    fn state(name: &str, elapsed: Duration) -> Option<OverlayState> {
        let level = 0.6;
        Some(match name {
            "hidden" => OverlayState::Hidden,
            "starting" => OverlayState::Starting,
            "listening" => OverlayState::Listening { level, elapsed },
            "hands-free" => OverlayState::HandsFree {
                level,
                elapsed,
                keys: KeySpec::default(),
            },
            "ending-soon" => OverlayState::EndingSoon {
                level,
                left: Duration::from_secs(9),
            },
            "writing" => OverlayState::Writing { elapsed },
            "done" => OverlayState::Done {
                languages: vec![Lang::TELUGU, Lang::HINDI],
            },
            "cancelled" => OverlayState::Cancelled,
            "nothing-heard" => OverlayState::NothingHeard,
            "press-to-paste" => OverlayState::PressToPaste,
            "earlier-replaced" => OverlayState::EarlierCopyReplaced,
            "downloading" => OverlayState::Downloading {
                lang: Lang::TELUGU,
                percent: 62,
            },
            "mic-denied" => OverlayState::MicDenied,
            "mic-lost" => OverlayState::MicLost,
            "problem" => OverlayState::Problem(Problem::NoMicrophone),
            _ => return None,
        })
    }

    fn pill(args: &[String]) -> Outcome {
        let name = args.first().ok_or("which state?")?.clone();
        state(&name, Duration::ZERO).ok_or_else(|| format!("no state called {name}"))?;
        let limit = Duration::from_secs(plain::number(args, "--for", 3)?);
        let mut overlay = WindowsOverlay::new().map_err(|e| e.to_string())?;
        let started = Instant::now();
        let mut drawn: Option<Instant> = None;
        pump(limit, |_| {
            // As often as the app shows a new level.
            if drawn.is_none_or(|at| at.elapsed() >= Duration::from_millis(33)) {
                if let Some(state) = state(&name, started.elapsed()) {
                    overlay.show(state);
                }
                if drawn.is_none() {
                    println!("shown: {name}");
                }
                drawn = Some(Instant::now());
            }
            false
        });
        overlay.show(OverlayState::Hidden);
        Ok(ExitCode::SUCCESS)
    }

    // ---- the setup window ------------------------------------------------------------------------------------

    fn setup(args: &[String]) -> Outcome {
        let name = plain::value(args, "--step").unwrap_or("languages");
        let step = plain::page(name).ok_or_else(|| format!("no page called {name}"))?;
        let limit = Duration::from_secs(plain::number(args, "--for", 60)?);
        let mut state = plain::made_up(step);
        if plain::flag(args, "--download") {
            plain::answer(&mut state, SetupEvent::Download);
        }
        let (sender, received) = events();
        let mut window = WindowsSetup::new(sender).map_err(|e| e.to_string())?;
        window.open(&state);
        println!("shown: setup {name}");
        let started = Instant::now();
        let mut moved = started;
        pump(limit, |_| {
            let mut changed = false;
            let mut over = false;
            for event in received.try_iter() {
                println!("event: {event:?} at {}", started.elapsed().as_millis());
                if let Event::Setup(event) = event {
                    over |= plain::answer(&mut state, event);
                    changed = true;
                }
            }
            if moved.elapsed() >= Duration::from_millis(200) {
                moved = Instant::now();
                if let Some(percent) = plain::advance(&mut state) {
                    println!("download: {percent}");
                    changed = true;
                }
            }
            if changed && !over {
                window.update(&state);
            }
            over
        });
        window.close();
        Ok(ExitCode::SUCCESS)
    }
}
