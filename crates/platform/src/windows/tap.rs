//! The low-level keyboard hook, for a single button or Ctrl+Win.
//!
//! <https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc>: the hook is called on the thread
//! that installed it, which needs a message loop, and Windows removes a hook that takes too long, without saying
//! so. Hence a thread of its own, a callback that only notes the key and posts a message to its own loop, and a
//! fresh hook after sleep, after unlock and once an hour.
//!
//! What the keys mean is decided in [`super::tracker`].

#[cfg(windows)]
pub use system::{Tap, send_talk};

#[cfg(windows)]
mod system {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::Duration;

    use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use ::windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
    };
    use ::windows::Win32::System::Threading::GetCurrentThreadId;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HC_ACTION,
        HHOOK, KBDLLHOOKSTRUCT, KillTimer, LLKHF_INJECTED, LLKHF_UP, MSG, PBT_APMRESUMEAUTOMATIC,
        PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_KEYBOARD_LL, WINDOW_STYLE, WM_APP, WM_POWERBROADCAST, WM_QUIT,
        WM_TIMER, WM_USER, WM_WTSSESSION_CHANGE, WS_EX_TOOLWINDOW, WTS_SESSION_LOCK,
        WTS_SESSION_UNLOCK,
    };
    use ::windows::core::PCWSTR;

    use dhvani_core::{Button, Event, EventSender, HotkeyError};

    use crate::windows::PlatformError;
    use crate::windows::front::is_closed_to_us;
    use crate::windows::keys;
    use crate::windows::sys;
    use crate::windows::tracker::{Edge, Press, Step, Talk, Tracker};

    const WM_DELIVER: u32 = WM_APP + 1;
    const WM_WATCH: u32 = WM_APP + 2;
    const WM_LISTEN: u32 = WM_APP + 3;
    const WM_FRESH: u32 = WM_APP + 4;
    const HOUR: u32 = 60 * 60 * 1000;
    const CLASS: &str = "DhvaniKeys";

    pub fn send_talk(events: &EventSender, talk: Talk) {
        events(match talk {
            Talk::Down { release_visible } => Event::KeyDown { release_visible },
            Talk::Up => Event::KeyUp,
        });
    }

    /// The hook thread's own state.
    #[derive(Default)]
    struct State {
        tracker: Tracker,
        /// What the callback found, waiting to be passed on outside it.
        found: VecDeque<Step>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn closed_to_us() -> bool {
        let window = sys::front_window().map(|(_, _, window)| window);
        is_closed_to_us(sys::we_are_elevated(), window)
    }

    fn post(thread: u32, message: u32, value: usize) {
        // SAFETY: a plain message with no pointers; it fails harmlessly once the thread is gone.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-postthreadmessagew
        if unsafe { PostThreadMessageW(thread, message, WPARAM(value), LPARAM(0)) }.is_err() {
            tracing::warn!("the key thread could not be reached");
        }
    }

    /// Runs for every key on the computer, so it does as little as it can.
    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            // A panic must not cross into Windows.
            let swallow = catch_unwind(AssertUnwindSafe(|| {
                // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a KBDLLHOOKSTRUCT for the call.
                let data = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
                let key = data.vkCode as u16;
                let down = !data.flags.contains(LLKHF_UP);
                let injected = data.flags.contains(LLKHF_INJECTED);
                STATE.with(|state| {
                    let Ok(mut state) = state.try_borrow_mut() else {
                        return false;
                    };
                    // "Up" is only believed when the window in front lets us read keys.
                    let step = state.tracker.key(key, down, injected, data.time, |k| {
                        !keys::is_down(k) && !closed_to_us()
                    });
                    let swallow = step.swallow;
                    if step.has_news() {
                        state.found.push_back(step);
                        // SAFETY: takes nothing.
                        post(unsafe { GetCurrentThreadId() }, WM_DELIVER, 0);
                    }
                    swallow
                })
            }));
            if swallow.unwrap_or(false) {
                return LRESULT(1);
            }
        }
        // SAFETY: passes on the arguments Windows gave us.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    /// Hears about sleep, lock and unlock. It has to be a top-level window: message-only windows get no
    /// broadcasts. It only tells the loop.
    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        sys::guard(window, message, wparam, lparam, || {
            // https://learn.microsoft.com/en-us/windows/win32/power/pbt-apmresumeautomatic
            // https://learn.microsoft.com/en-us/windows/win32/termserv/wm-wtssession-change
            let event = wparam.0 as u32;
            let woke = message == WM_POWERBROADCAST && event == PBT_APMRESUMEAUTOMATIC;
            let session = message == WM_WTSSESSION_CHANGE
                && (event == WTS_SESSION_LOCK || event == WTS_SESSION_UNLOCK);
            if woke || session {
                // SAFETY: takes nothing.
                post(unsafe { GetCurrentThreadId() }, WM_FRESH, 0);
            }
            None
        })
    }

    fn install() -> Result<HHOOK, PlatformError> {
        let instance = sys::instance()?;
        // SAFETY: `hook` has the signature of a LowLevelKeyboardProc and lives as long as the program; this
        // thread runs a message loop, as the hook needs.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowshookexw
        let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(instance), 0) }?;
        Ok(hook)
    }

    fn remove(hook: HHOOK) {
        // SAFETY: a hook this thread installed. It fails if Windows had removed it already.
        if unsafe { UnhookWindowsHookEx(hook) }.is_err() {
            tracing::debug!("the keyboard hook was already gone");
        }
    }

    fn window() -> Result<HWND, PlatformError> {
        let class = sys::wide(CLASS);
        sys::register_class(&class, Some(procedure), None)?;
        let instance = sys::instance()?;
        // SAFETY: a registered class, a name that outlives the call, no creation data. It is never shown.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                PCWSTR(class.as_ptr()),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        Ok(window)
    }

    fn deliver(press: &mut Press, events: &EventSender) {
        while let Some(step) = STATE.with(|state| state.borrow_mut().found.pop_front()) {
            if step.mask_menu {
                // The key is still held, so its release no longer counts as "pressed alone".
                keys::tap(keys::VK_UNASSIGNED);
            }
            match step.talk {
                Some(Edge::Down) => {
                    for talk in press.press(closed_to_us()).into_iter().flatten() {
                        send_talk(events, talk);
                    }
                }
                Some(Edge::Up) => {
                    if let Some(talk) = press.release() {
                        send_talk(events, talk);
                    }
                }
                None => {}
            }
            if step.typed {
                // The hook sees every key in order, so there is no doubt that it came after the press.
                events(Event::Typed { since: None });
            }
            if step.cancel {
                events(Event::Cancel);
            }
        }
    }

    /// The thread: installs the hook, says whether that worked, and then serves it.
    fn run(events: EventSender, button: Button, ready: mpsc::Sender<Result<u32, PlatformError>>) {
        let mut message = MSG::default();
        // SAFETY: asking for a message creates this thread's queue, so that posts to it are not lost.
        let _ = unsafe { PeekMessageW(&mut message, None, WM_USER, WM_USER, PM_NOREMOVE) };
        STATE.with(|state| {
            state.borrow_mut().tracker.watch(Some(button));
        });
        let mut hook = match install() {
            Ok(hook) => Some(hook),
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        // Without the window the hook still works; only the fresh start after sleep is lost.
        let window = window().ok();
        if let Some(window) = window {
            // SAFETY: our window; unregistered below before it is destroyed.
            // https://learn.microsoft.com/en-us/windows/win32/api/wtsapi32/nf-wtsapi32-wtsregistersessionnotification
            if unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) }.is_err() {
                tracing::warn!("no news about locking the screen");
            }
        }
        // SAFETY: a timer without a window posts WM_TIMER to this thread.
        let timer = unsafe { SetTimer(None, 0, HOUR, None) };
        // Nobody is waiting any more: `start` gave up, so take the hook down again at once.
        // SAFETY: takes nothing.
        let wanted = ready.send(Ok(unsafe { GetCurrentThreadId() })).is_ok();

        let mut press = Press::default();
        // SAFETY: `message` is a valid MSG; 0 is WM_QUIT and -1 an error.
        while wanted && unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            if !message.hwnd.is_invalid() {
                // SAFETY: a message just received for a window of this thread.
                unsafe { DispatchMessageW(&message) };
                continue;
            }
            match message.message {
                WM_DELIVER => {}
                WM_WATCH => {
                    let button = button_from(message.wParam.0);
                    STATE.with(|state| {
                        let mut state = state.borrow_mut();
                        let edge = state.tracker.watch(button);
                        state.found.extend(edge.map(|edge| Step {
                            talk: Some(edge),
                            ..Step::default()
                        }));
                    });
                }
                WM_LISTEN => {
                    let on = message.wParam.0 != 0;
                    STATE.with(|state| state.borrow_mut().tracker.listen_for_cancel(on));
                }
                WM_FRESH | WM_TIMER => {
                    if let Some(old) = hook.take() {
                        remove(old);
                    }
                    match install() {
                        Ok(fresh) => hook = Some(fresh),
                        Err(error) => tracing::warn!(%error, "the hotkey is not watched"),
                    }
                    // After the hourly renewal keys may really be held; after sleep or lock nothing is.
                    if message.message == WM_FRESH {
                        STATE.with(|state| {
                            let mut state = state.borrow_mut();
                            let edge = state.tracker.reset();
                            state.found.extend(edge.map(|edge| Step {
                                talk: Some(edge),
                                ..Step::default()
                            }));
                        });
                    }
                }
                _ => {}
            }
            deliver(&mut press, &events);
        }

        // A button held while the hotkey changes must not leave a dictation hanging.
        if let Some(talk) = press.release() {
            send_talk(&events, talk);
        }
        if let Some(hook) = hook {
            remove(hook);
        }
        // SAFETY: undoes what was set up above, in reverse order, on the same thread.
        unsafe {
            let _ = KillTimer(None, timer);
            if let Some(window) = window {
                let _ = WTSUnRegisterSessionNotification(window);
                let _ = DestroyWindow(window);
            }
        }
    }

    fn number(button: Button) -> usize {
        match button {
            Button::RightOption => 1,
            Button::RightControl => 2,
            Button::ControlMeta => 3,
            Button::Fn => 0,
        }
    }

    fn button_from(number: usize) -> Option<Button> {
        match number {
            1 => Some(Button::RightOption),
            2 => Some(Button::RightControl),
            3 => Some(Button::ControlMeta),
            _ => None,
        }
    }

    /// The running hook thread. Dropping it removes the hook and sends the release of a button that is down.
    pub struct Tap {
        thread: u32,
        join: Option<JoinHandle<()>>,
    }

    impl Tap {
        pub fn start(events: EventSender, button: Button) -> Result<Tap, HotkeyError> {
            let (ready, started) = mpsc::channel();
            let join = std::thread::Builder::new()
                .name("dhvani-keys".into())
                .spawn(move || run(events, button, ready))
                .map_err(|_| HotkeyError::Failed("no thread for the keyboard hook".into()))?;
            // Installing a hook takes well under a millisecond; the limit only guards against a stuck system.
            match started.recv_timeout(Duration::from_millis(500)) {
                Ok(Ok(thread)) => Ok(Tap {
                    thread,
                    join: Some(join),
                }),
                Ok(Err(error)) => Err(HotkeyError::Failed(error.to_string())),
                Err(_) => Err(HotkeyError::Failed(
                    "the keyboard hook did not start".into(),
                )),
            }
        }

        pub fn watch(&self, button: Button) {
            post(self.thread, WM_WATCH, number(button));
        }

        pub fn listen_for_cancel(&self, on: bool) {
            post(self.thread, WM_LISTEN, usize::from(on));
        }
    }

    impl Drop for Tap {
        fn drop(&mut self) {
            post(self.thread, WM_QUIT, 0);
            if let Some(join) = self.join.take()
                && join.join().is_err()
            {
                tracing::warn!("the key thread had stopped early");
            }
        }
    }
}
