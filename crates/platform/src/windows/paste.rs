//! Pasting with delayed rendering as the receipt: [`dhvani_core::Inserter`].
//!
//! The text is put on the clipboard as a promise. Windows asks our window for it (WM_RENDERFORMAT) when a
//! program reads it, which tells us that the paste arrived. The method comes from Handy (MIT licence,
//! <https://github.com/cjpais/Handy>); the code here is our own.
//!
//! - <https://learn.microsoft.com/en-us/windows/win32/dataxchg/clipboard-operations#delayed-rendering>
//! - <https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-renderallformats>
//!
//! The rules (when to restore, what to report) are in [`super::sequence`], which has no Windows calls.
//!
//! Window messages can arrive while a call below is still running: emptying the clipboard sends
//! WM_DESTROYCLIPBOARD to our own window, and reading a delayed format sends messages to other programs. So the
//! window procedure never touches the sequencer. It renders if asked and notes what happened in flags, which the
//! sequencer looks at on its next tick. Only the timer steps the sequencer: what the app asks for is handed over
//! and nothing more, so that a text that comes with `finish` is not typed.

use std::cell::Cell;
use std::time::Instant;

#[cfg(windows)]
pub use system::WindowsInserter;

#[cfg(windows)]
mod system {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};

    use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, KillTimer, MSG, PM_NOREMOVE, PeekMessageW,
        SetTimer, SetWindowLongPtrW, WM_DESTROYCLIPBOARD, WM_RENDERALLFORMATS, WM_RENDERFORMAT,
        WM_TIMER,
    };

    use dhvani_core::{Event, EventSender, Inserted, Inserter, SessionId, Spoken};

    use super::{Flags, Signal};
    use crate::windows::PlatformError;
    use crate::windows::clipboard::{self, Copy, Open};
    use crate::windows::formats::CF_UNICODETEXT;
    use crate::windows::front::{app_id, paste_front};
    use crate::windows::keys;
    use crate::windows::sequence::{ClipError, Front, PasteSystem, Sequencer};
    use crate::windows::sys;

    const TIMER: usize = 1;
    const CLASS: &str = "DhvaniPaste";

    /// What the window procedure and the sequencer's calls share.
    struct Shared {
        window: HWND,
        flags: Flags,
        /// The text promised on the clipboard now.
        offered: RefCell<Option<Spoken>>,
    }

    struct System {
        shared: *const Shared,
        events: EventSender,
    }

    impl System {
        fn shared(&self) -> &Shared {
            // SAFETY: `shared` points into the Inner that owns this System, which outlives it.
            unsafe { &*self.shared }
        }
    }

    impl PasteSystem for System {
        type Copy = Copy;

        fn put(&mut self, text: &str, read_old: bool) -> Result<Option<Copy>, ClipError> {
            let shared = self.shared();
            let open = Open::new(shared.window)?;
            let copy = read_old
                .then(|| {
                    // Reading our own promise would look like a paste.
                    shared.flags.saving.set(true);
                    let copy = clipboard::save(&open, shared.window);
                    shared.flags.saving.set(false);
                    copy
                })
                .flatten();
            shared.flags.emptying.set(true);
            let emptied = open.empty();
            shared.flags.emptying.set(false);
            emptied?;
            shared.flags.lost.set(false);
            // A read noted before this was of an earlier promise.
            shared.flags.read.set(None);
            clipboard::mark_private(&open, &[]);
            *shared.offered.borrow_mut() = Some(Spoken::new(text));
            if let Err(error) = clipboard::promise_text(&open) {
                // Leave the user's clipboard as it was.
                if let Some(copy) = &copy {
                    let _ = clipboard::put_back(&open, copy);
                }
                *shared.offered.borrow_mut() = None;
                return Err(error);
            }
            Ok(copy)
        }

        fn read_at(&mut self) -> Option<Instant> {
            self.shared().flags.read.get()
        }

        fn restore(&mut self, copy: &Copy) -> Result<(), ClipError> {
            let open = Open::new(self.shared().window)?;
            // Between the last look and the opening somebody may have taken it.
            if !self.owns_clipboard() {
                return Err(ClipError::NotOurs);
            }
            let shared = self.shared();
            shared.flags.emptying.set(true);
            let emptied = open.empty();
            shared.flags.emptying.set(false);
            emptied?;
            *shared.offered.borrow_mut() = None;
            clipboard::put_back(&open, copy)
        }

        fn leave(&mut self, text: &str) -> Result<(), ClipError> {
            let shared = self.shared();
            let open = Open::new(shared.window)?;
            shared.flags.emptying.set(true);
            let emptied = open.empty();
            shared.flags.emptying.set(false);
            emptied?;
            shared.flags.lost.set(false);
            shared.flags.read.set(None);
            *shared.offered.borrow_mut() = None;
            clipboard::mark_private(&open, &[]);
            clipboard::put_text(text)
        }

        fn owns_clipboard(&mut self) -> bool {
            let shared = self.shared();
            !shared.flags.lost.get() && clipboard::owner_is(shared.window)
        }

        fn front(&mut self) -> Front {
            let window = sys::front_window().map(|(_, _, window)| window);
            paste_front(sys::we_are_elevated(), window)
        }

        fn app(&mut self) -> Option<u64> {
            sys::foreground().map(|(window, process)| {
                app_id(window.0 as usize, process, &sys::class_name(window))
            })
        }

        fn modifiers_down(&mut self) -> bool {
            keys::MODIFIERS.iter().any(|&key| keys::is_down(key))
        }

        fn send_paste_keys(&mut self) -> bool {
            let sent = keys::send(&keys::PASTE_KEYS);
            if !sent {
                // Do not leave Ctrl stuck down.
                let _ = keys::send(&[(keys::VK_V, true), (keys::VK_CONTROL, true)]);
            }
            sent
        }

        fn report(&mut self, id: SessionId, outcome: Inserted) {
            // Only queues, and never calls back.
            (self.events)(Event::Inserted(id, outcome));
        }

        fn pause(&mut self) {
            let mut message = MSG::default();
            // SAFETY: a MSG of our own to fill. Looking delivers the messages sent to this thread's windows,
            // whose procedures touch no state that is borrowed here; PM_NOREMOVE leaves posted ones queued.
            // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-peekmessagew
            let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
            // Spun, not slept: a sleep may last a whole tick of the system timer, about 16 ms.
            let until = Instant::now() + Duration::from_millis(2);
            while Instant::now() < until {
                std::thread::yield_now();
            }
        }
    }

    struct Inner {
        shared: Shared,
        sequencer: RefCell<Sequencer<Copy>>,
        system: RefCell<System>,
        signals: RefCell<VecDeque<Signal>>,
        driving: Cell<bool>,
    }

    impl Inner {
        /// Hands the sequencer what it was asked, and on the timer's step also does what is due. Then arms the
        /// timer. Does nothing when it is already running further up the stack; that run picks the new signals
        /// up.
        fn drive(&self, step: bool) {
            if self.driving.replace(true) {
                return;
            }
            let (Ok(mut sequencer), Ok(mut system)) = (
                self.sequencer.try_borrow_mut(),
                self.system.try_borrow_mut(),
            ) else {
                self.driving.set(false);
                return;
            };
            loop {
                loop {
                    let Some(signal) = self.signals.borrow_mut().pop_front() else {
                        break;
                    };
                    let now = Instant::now();
                    match signal {
                        Signal::Insert(id, text) => sequencer.insert(id, text, now, &mut *system),
                        Signal::Copy(text) => sequencer.copy(text, now, &mut *system),
                        Signal::Restore(on) => sequencer.restore_clipboard(on),
                    }
                }
                let now = Instant::now();
                if step && sequencer.wake_at().is_some_and(|at| at <= now) {
                    sequencer.wake(now, &mut *system);
                }
                if self.signals.borrow().is_empty() {
                    break;
                }
            }
            self.arm(sequencer.wake_at());
            self.driving.set(false);
        }

        fn arm(&self, wake: Option<Instant>) {
            let window = self.shared.window;
            match wake {
                Some(at) => {
                    let delay = at.saturating_duration_since(Instant::now());
                    // Rounded up, so the deadline has passed when the timer fires.
                    let delay = delay + Duration::from_millis(1);
                    let delay = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX);
                    // SAFETY: our own window; a timer with this id is replaced.
                    // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-settimer
                    if unsafe { SetTimer(Some(window), TIMER, delay, None) } == 0 {
                        tracing::warn!("the paste timer could not be set");
                    }
                }
                // SAFETY: our own window; killing a timer that is not there only fails.
                None => {
                    let _ = unsafe { KillTimer(Some(window), TIMER) };
                }
            }
        }

        /// A program asks for the promised text. It waits for us, so this only renders and notes it.
        fn render(&self, format: u32) {
            if format != CF_UNICODETEXT {
                return;
            }
            let text = self.shared.offered.borrow().clone();
            let Some(text) = text else {
                return;
            };
            // Do not open the clipboard: the reader holds it open.
            if clipboard::put_text(text.reveal()).is_err() {
                tracing::warn!("the text could not be rendered");
                return;
            }
            // The receipt. The sequencer looks at it on its next tick.
            let flags = &self.shared.flags;
            if !flags.saving.get() && flags.read.get().is_none() {
                flags.read.set(Some(Instant::now()));
            }
        }

        /// Our window is going away with the promise unread.
        fn render_all(&self) {
            let text = self.shared.offered.borrow().clone();
            let Some(text) = text else {
                return;
            };
            let Ok(_open) = Open::new(self.shared.window) else {
                return;
            };
            // Another program may have taken it between the message and the opening.
            if clipboard::owner_is(self.shared.window)
                && clipboard::put_text(text.reveal()).is_err()
            {
                tracing::warn!("the text could not be left on the clipboard");
            }
        }

        fn taken_over(&self) {
            if self.shared.flags.emptying.get() {
                return;
            }
            self.shared.flags.lost.set(true);
            *self.shared.offered.borrow_mut() = None;
        }
    }

    unsafe extern "system" fn procedure(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        sys::guard(window, message, wparam, lparam, || {
            // SAFETY: GWLP_USERDATA holds the Inner set in `new`, or zero before that. Inner is freed only after
            // the window is destroyed, so no message can arrive for it afterwards.
            let inner = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Inner;
            // SAFETY: a non-null value points to a live Inner, and only this thread runs this procedure.
            let inner = unsafe { inner.as_ref() }?;
            match message {
                WM_RENDERFORMAT => inner.render(wparam.0 as u32),
                WM_RENDERALLFORMATS => inner.render_all(),
                WM_DESTROYCLIPBOARD => inner.taken_over(),
                WM_TIMER if wparam.0 == TIMER => inner.drive(true),
                _ => return None,
            }
            Some(LRESULT(0))
        })
    }

    /// Pastes dictated text into the app in front. Make it on the thread that runs the message loop.
    pub struct WindowsInserter {
        /// Owned: from `Box::leak` in `new`, freed in `drop`. A raw pointer, not a `Box`, because the window
        /// keeps a copy of it while this value moves around.
        inner: NonNull<Inner>,
    }

    impl WindowsInserter {
        pub fn new(events: EventSender) -> Result<WindowsInserter, PlatformError> {
            let class = sys::wide(CLASS);
            sys::register_class(&class, Some(procedure), None)?;
            let window = sys::message_window(&class)?;
            let inner = NonNull::from(Box::leak(Box::new(Inner {
                shared: Shared {
                    window,
                    flags: Flags::default(),
                    offered: RefCell::new(None),
                },
                sequencer: RefCell::new(Sequencer::new()),
                system: RefCell::new(System {
                    shared: std::ptr::null(),
                    events,
                }),
                signals: RefCell::new(VecDeque::new()),
                driving: Cell::new(false),
            })));
            // SAFETY: nothing else has the pointer yet.
            let shared: *const Shared = unsafe { &raw const (*inner.as_ptr()).shared };
            // SAFETY: as above.
            unsafe { inner.as_ref() }.system.borrow_mut().shared = shared;
            // SAFETY: Inner stays where it is until Drop, which destroys the window before freeing it.
            unsafe {
                SetWindowLongPtrW(window, GWLP_USERDATA, inner.as_ptr() as isize);
            }
            Ok(WindowsInserter { inner })
        }

        fn inner(&self) -> &Inner {
            // SAFETY: valid until Drop, and only ever used through shared references.
            unsafe { self.inner.as_ref() }
        }

        fn send(&self, signal: Signal) {
            self.inner().signals.borrow_mut().push_back(signal);
            self.inner().drive(false);
        }
    }

    impl Inserter for WindowsInserter {
        fn insert(&mut self, id: SessionId, text: &Spoken) {
            self.send(Signal::Insert(id, text.clone()));
        }

        fn copy(&mut self, text: &Spoken) {
            self.send(Signal::Copy(text.clone()));
        }

        fn restore_clipboard(&mut self, on: bool) {
            self.send(Signal::Restore(on));
        }

        fn finish(&mut self) {
            let inner = self.inner();
            inner.drive(false);
            let (Ok(mut sequencer), Ok(mut system)) = (
                inner.sequencer.try_borrow_mut(),
                inner.system.try_borrow_mut(),
            ) else {
                return;
            };
            sequencer.finish(&mut *system);
            inner.arm(None);
        }
    }

    impl Drop for WindowsInserter {
        fn drop(&mut self) {
            self.finish();
            let window = self.inner().shared.window;
            // SAFETY: our own window, destroyed once, on the thread that made it (this value is not Send).
            // Destroying it with an unread promise sends WM_RENDERALLFORMATS while Inner is still alive.
            if let Err(error) = unsafe { DestroyWindow(window) } {
                // The window may still call us, so Inner is left in memory.
                tracing::warn!(code = error.code().0, "DestroyWindow failed");
                return;
            }
            // SAFETY: from Box::leak in `new`; the window that had a copy is gone.
            drop(unsafe { Box::from_raw(self.inner.as_ptr()) });
        }
    }
}

/// What was asked, waiting for the sequencer.
pub enum Signal {
    Insert(dhvani_core::SessionId, dhvani_core::Spoken),
    Copy(dhvani_core::Spoken),
    Restore(bool),
}

/// State the window procedure changes while a clipboard call is still running.
#[derive(Default)]
pub struct Flags {
    /// We are emptying the clipboard ourselves, so WM_DESTROYCLIPBOARD does not mean somebody else did.
    pub emptying: Cell<bool>,
    /// We are reading the old clipboard, so a render does not mean a paste.
    pub saving: Cell<bool>,
    /// Somebody else emptied the clipboard since our last put.
    pub lost: Cell<bool>,
    /// When the promised text was first asked for.
    pub read: Cell<Option<Instant>>,
}
