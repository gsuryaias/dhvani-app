//! The one hotkey: [`dhvani_core::Hotkeys`].
//!
//! - A chord is registered with `RegisterHotKey` through the `global-hotkey` crate, which finds the release by
//!   polling `GetAsyncKeyState`: <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey>
//! - A single button, or Ctrl+Win, is watched by a low-level keyboard hook ([`super::tap`]).
//!
//! With a window of a more privileged program in front, Windows reports every key as up
//! (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getasynckeystate>), so a press there is
//! sent with `release_visible: false` and its release is not reported.
//!
//! That covers the chord. A hook of an ordinary program is widely reported to hear no keys at all while such a
//! window is in front, so a single button or Ctrl+Win would do nothing there. No Microsoft page read for this says
//! so either way; it is to be settled on a real machine.

use dhvani_core::{Chord, Key, Modifiers};
use global_hotkey::hotkey::{Code, HotKey, Modifiers as Mods};

#[cfg(windows)]
pub use system::WindowsHotkeys;

const LETTERS: [Code; 26] = [
    Code::KeyA,
    Code::KeyB,
    Code::KeyC,
    Code::KeyD,
    Code::KeyE,
    Code::KeyF,
    Code::KeyG,
    Code::KeyH,
    Code::KeyI,
    Code::KeyJ,
    Code::KeyK,
    Code::KeyL,
    Code::KeyM,
    Code::KeyN,
    Code::KeyO,
    Code::KeyP,
    Code::KeyQ,
    Code::KeyR,
    Code::KeyS,
    Code::KeyT,
    Code::KeyU,
    Code::KeyV,
    Code::KeyW,
    Code::KeyX,
    Code::KeyY,
    Code::KeyZ,
];

const DIGITS: [Code; 10] = [
    Code::Digit0,
    Code::Digit1,
    Code::Digit2,
    Code::Digit3,
    Code::Digit4,
    Code::Digit5,
    Code::Digit6,
    Code::Digit7,
    Code::Digit8,
    Code::Digit9,
];

const FUNCTIONS: [Code; 24] = [
    Code::F1,
    Code::F2,
    Code::F3,
    Code::F4,
    Code::F5,
    Code::F6,
    Code::F7,
    Code::F8,
    Code::F9,
    Code::F10,
    Code::F11,
    Code::F12,
    Code::F13,
    Code::F14,
    Code::F15,
    Code::F16,
    Code::F17,
    Code::F18,
    Code::F19,
    Code::F20,
    Code::F21,
    Code::F22,
    Code::F23,
    Code::F24,
];

fn code(key: Key) -> Option<Code> {
    match key {
        Key::Space => Some(Code::Space),
        Key::Letter(c) => LETTERS
            .get((c as usize).checked_sub('A' as usize)?)
            .copied(),
        Key::Digit(d) => DIGITS.get(usize::from(d)).copied(),
        Key::Function(n) => FUNCTIONS.get(usize::from(n).checked_sub(1)?).copied(),
    }
}

fn modifiers(mods: Modifiers) -> Mods {
    let mut set = Mods::empty();
    set.set(Mods::CONTROL, mods.ctrl);
    set.set(Mods::ALT, mods.alt);
    set.set(Mods::SHIFT, mods.shift);
    set.set(Mods::META, mods.meta);
    set
}

/// The chord as the crate registers it. None for a key Windows must not be given: F12 belongs to debuggers at
/// all times. <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey#remarks>
pub fn to_hotkey(chord: Chord) -> Option<HotKey> {
    if chord.key == Key::Function(12) {
        return None;
    }
    Some(HotKey::new(Some(modifiers(chord.mods)), code(chord.key)?))
}

/// What to register for Cancel while recording: Esc plain, and with the hotkey's modifiers, because they are
/// often still held.
pub fn cancel_hotkeys(mods: Modifiers) -> Vec<HotKey> {
    let mut hotkeys = vec![HotKey::new(None, Code::Escape)];
    let mods = modifiers(mods);
    if !mods.is_empty() {
        hotkeys.push(HotKey::new(Some(mods), Code::Escape));
    }
    hotkeys
}

#[cfg(windows)]
mod system {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Mutex, MutexGuard, Once, PoisonError};

    use dhvani_core::{Button, Event, EventSender, HotkeyError, Hotkeys, KeySpec};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

    use super::super::tap::{Tap, send_talk};
    use super::super::tracker::Press;
    use super::{cancel_hotkeys, to_hotkey};
    use crate::windows::front::{held, is_closed_to_us};
    use crate::windows::keys::{self, virtual_key};
    use crate::windows::sys;

    /// What the crate's handler needs. It runs on the thread that made the manager, from its window procedure.
    struct Listening {
        events: EventSender,
        talk: Option<u32>,
        escapes: Vec<u32>,
        press: Press,
    }

    static LISTENING: Mutex<Option<Listening>> = Mutex::new(None);

    fn listening() -> MutexGuard<'static, Option<Listening>> {
        // Nothing in the guarded sections can leave the value half changed.
        LISTENING.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn closed_to_us() -> bool {
        let window = sys::front_window().map(|(_, _, window)| window);
        is_closed_to_us(sys::we_are_elevated(), window)
    }

    /// Called from the crate's window procedure, which a panic must not cross.
    fn handle(event: GlobalHotKeyEvent) {
        if catch_unwind(AssertUnwindSafe(|| pass_on(&event))).is_err() {
            tracing::warn!("a hotkey event was lost");
        }
    }

    fn pass_on(event: &GlobalHotKeyEvent) {
        let mut guard = listening();
        let Some(state) = guard.as_mut() else {
            return;
        };
        let pressed = event.state == HotKeyState::Pressed;
        if state.talk == Some(event.id) {
            if pressed {
                for talk in state.press.press(closed_to_us()).into_iter().flatten() {
                    send_talk(&state.events, talk);
                }
            } else if let Some(talk) = state.press.release() {
                send_talk(&state.events, talk);
            }
        } else if pressed && state.escapes.contains(&event.id) {
            (state.events)(Event::Cancel);
        }
    }

    fn failed(error: global_hotkey::Error, keys: KeySpec) -> HotkeyError {
        match error {
            global_hotkey::Error::AlreadyRegistered(_) => HotkeyError::Taken(keys),
            global_hotkey::Error::OsError(error) => HotkeyError::Failed(format!(
                "Windows error {}",
                error.raw_os_error().unwrap_or(0)
            )),
            _ => HotkeyError::Failed("Windows refused the keys".into()),
        }
    }

    /// The hotkey on Windows. Make it on the thread that runs the message loop, and only once.
    pub struct WindowsHotkeys {
        events: EventSender,
        manager: GlobalHotKeyManager,
        bound: Option<KeySpec>,
        /// Esc as registered now.
        escapes: Vec<global_hotkey::hotkey::HotKey>,
        cancelling: bool,
        tap: Option<Tap>,
    }

    impl WindowsHotkeys {
        pub fn new(events: EventSender) -> Result<WindowsHotkeys, HotkeyError> {
            let manager = GlobalHotKeyManager::new()
                .map_err(|_| HotkeyError::Failed("Windows gave no hotkey window".into()))?;
            *listening() = Some(Listening {
                events: events.clone(),
                talk: None,
                escapes: Vec::new(),
                press: Press::default(),
            });
            static HANDLER: Once = Once::new();
            HANDLER.call_once(|| GlobalHotKeyEvent::set_event_handler(Some(handle)));
            Ok(WindowsHotkeys {
                events,
                manager,
                bound: None,
                escapes: Vec::new(),
                cancelling: false,
                tap: None,
            })
        }

        /// Takes the old chord away. Its release, if it is down, was sent by the caller.
        fn drop_chord(&mut self) {
            if let Some(KeySpec::Chord(chord)) = self.bound
                && let Some(hotkey) = to_hotkey(chord)
                && self.manager.unregister(hotkey).is_err()
            {
                tracing::warn!("the old hotkey could not be unregistered");
            }
        }

        /// Sends `KeyUp` for a chord that is down and forgets which one it was.
        fn release_chord(&mut self) {
            let mut guard = listening();
            let Some(state) = guard.as_mut() else {
                return;
            };
            state.talk = None;
            if let Some(talk) = state.press.release() {
                send_talk(&self.events, talk);
            }
        }

        /// Registers or removes Esc for the chord that is bound now.
        fn set_escapes(&mut self) {
            for hotkey in self.escapes.drain(..) {
                if self.manager.unregister(hotkey).is_err() {
                    tracing::warn!("Esc could not be unregistered");
                }
            }
            if self.cancelling
                && let Some(KeySpec::Chord(chord)) = self.bound
            {
                for hotkey in cancel_hotkeys(chord.mods) {
                    // Some combinations with Esc belong to Windows. The plain one is what matters.
                    match self.manager.register(hotkey) {
                        Ok(()) => self.escapes.push(hotkey),
                        Err(_) => tracing::warn!("Esc could not be registered"),
                    }
                }
            }
            if let Some(state) = listening().as_mut() {
                state.escapes = self.escapes.iter().map(|hotkey| hotkey.id()).collect();
            }
        }
    }

    impl Hotkeys for WindowsHotkeys {
        fn bind(&mut self, keys: &KeySpec) -> Result<(), HotkeyError> {
            if self.bound == Some(*keys) {
                return Ok(());
            }
            match *keys {
                KeySpec::Chord(chord) => {
                    let hotkey = to_hotkey(chord).ok_or(HotkeyError::Unsupported(*keys))?;
                    // The new one first: if it is refused, the old one stays.
                    self.manager
                        .register(hotkey)
                        .map_err(|error| failed(error, *keys))?;
                    self.release_chord();
                    self.drop_chord();
                    // Stopping the hook sends the release of a button that is down.
                    self.tap = None;
                    if let Some(state) = listening().as_mut() {
                        state.talk = Some(hotkey.id());
                    }
                }
                KeySpec::Button(button) => {
                    // A keyboard handles its Fn key itself; Windows never hears of it.
                    if button == Button::Fn {
                        return Err(HotkeyError::Unsupported(*keys));
                    }
                    match &self.tap {
                        Some(tap) => tap.watch(button),
                        None => self.tap = Some(Tap::start(self.events.clone(), button)?),
                    }
                    self.release_chord();
                    self.drop_chord();
                }
            }
            self.bound = Some(*keys);
            if let Some(tap) = &self.tap {
                tap.listen_for_cancel(self.cancelling);
            }
            self.set_escapes();
            Ok(())
        }

        fn listen_for_cancel(&mut self, on: bool) {
            if self.cancelling == on {
                return;
            }
            self.cancelling = on;
            match &self.tap {
                Some(tap) => tap.listen_for_cancel(on),
                None => self.set_escapes(),
            }
        }

        fn is_held(&self) -> Option<bool> {
            let down = match self.bound? {
                KeySpec::Chord(chord) => keys::is_down(virtual_key(chord.key)?),
                KeySpec::Button(Button::RightOption) => keys::is_down(keys::VK_RMENU),
                KeySpec::Button(Button::RightControl) => keys::is_down(keys::VK_RCONTROL),
                KeySpec::Button(Button::ControlMeta) => {
                    keys::is_down(keys::VK_CONTROL)
                        && (keys::is_down(keys::VK_LWIN) || keys::is_down(keys::VK_RWIN))
                }
                KeySpec::Button(Button::Fn) => return None,
            };
            held(closed_to_us(), down)
        }
    }

    impl Drop for WindowsHotkeys {
        fn drop(&mut self) {
            *listening() = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(mods: Modifiers, key: Key) -> Chord {
        Chord { mods, key }
    }

    const CTRL_ALT: Modifiers = Modifiers {
        ctrl: true,
        alt: true,
        shift: false,
        meta: false,
    };

    #[test]
    fn chords_keep_their_keys_and_modifiers() {
        let hotkey = to_hotkey(chord(CTRL_ALT, Key::Space)).unwrap();
        assert_eq!(hotkey.key, Code::Space);
        assert_eq!(hotkey.mods, Mods::CONTROL | Mods::ALT);
        assert!(!hotkey.repeat, "a held chord must not repeat");
        for (key, code) in [
            (Key::Letter('A'), Code::KeyA),
            (Key::Letter('Z'), Code::KeyZ),
            (Key::Digit(0), Code::Digit0),
            (Key::Digit(9), Code::Digit9),
            (Key::Function(1), Code::F1),
            (Key::Function(24), Code::F24),
        ] {
            assert_eq!(to_hotkey(chord(CTRL_ALT, key)).unwrap().key, code);
        }
    }

    #[test]
    fn f12_and_keys_that_do_not_exist_are_refused() {
        for key in [
            Key::Function(12),
            Key::Function(0),
            Key::Function(25),
            Key::Digit(10),
            Key::Letter('a'),
            Key::Letter('!'),
        ] {
            assert!(to_hotkey(chord(CTRL_ALT, key)).is_none(), "{key:?}");
        }
    }

    #[test]
    fn cancel_is_esc_plain_and_with_the_hotkeys_modifiers() {
        let both = cancel_hotkeys(CTRL_ALT);
        assert_eq!(both.len(), 2);
        assert!(both.iter().all(|h| h.key == Code::Escape));
        assert_eq!(both[0].mods, Mods::empty());
        assert_eq!(both[1].mods, Mods::CONTROL | Mods::ALT);
        assert_ne!(both[0].id(), both[1].id());
        assert_eq!(cancel_hotkeys(Modifiers::default()).len(), 1);
    }
}
