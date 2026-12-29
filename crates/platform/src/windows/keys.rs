//! Virtual-key codes, sending Ctrl+V, and reading whether a key is down.
//!
//! Codes: <https://learn.microsoft.com/en-us/windows/win32/inputdev/virtual-key-codes>

use dhvani_core::Key;

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CONTROL: u16 = 0x11;
pub const VK_MENU: u16 = 0x12;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_SPACE: u16 = 0x20;
pub const VK_V: u16 = 0x56;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;
pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
pub const VK_LCONTROL: u16 = 0xA2;
pub const VK_RCONTROL: u16 = 0xA3;
pub const VK_LMENU: u16 = 0xA4;
pub const VK_RMENU: u16 = 0xA5;
/// Assigned to nothing. Pressed while Alt or Windows is held, so that letting go of it alone does not open the
/// menu bar or the Start menu.
pub const VK_UNASSIGNED: u16 = 0xE8;

/// Every modifier the user may still be holding, which would turn Ctrl+V into another shortcut. Each of these
/// stands for both sides, except the Windows keys, which have no shared code.
pub const MODIFIERS: [u16; 5] = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];

/// The four events of Ctrl+V: (key, is release).
pub const PASTE_KEYS: [(u16, bool); 4] = [
    (VK_CONTROL, false),
    (VK_V, false),
    (VK_V, true),
    (VK_CONTROL, true),
];

/// The code of a hotkey's main key. None for a key Windows has no code for.
pub fn virtual_key(key: Key) -> Option<u16> {
    match key {
        Key::Space => Some(VK_SPACE),
        Key::Letter(c) if c.is_ascii_uppercase() => Some(c as u16),
        Key::Digit(d) if d <= 9 => Some(0x30 + u16::from(d)),
        Key::Function(n) if (1..=24).contains(&n) => Some(0x70 + u16::from(n) - 1),
        _ => None,
    }
}

#[cfg(windows)]
pub use system::{is_down, send, tap};

#[cfg(windows)]
mod system {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
        KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    };

    /// Whether the key is down now. Windows answers "up" for every key while a more privileged window is in
    /// front, so callers check that first.
    pub fn is_down(key: u16) -> bool {
        // SAFETY: takes a number and returns one.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getasynckeystate
        unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
    }

    fn input(key: u16, release: bool) -> INPUT {
        // SAFETY: takes numbers and returns one.
        let scan = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC) };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(key),
                    wScan: scan as u16,
                    dwFlags: if release {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Sends the events in one call, so that nothing the user types lands between them. False when Windows did
    /// not take them all. A refusal by a more privileged program looks like success:
    /// <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput>
    pub fn send(events: &[(u16, bool)]) -> bool {
        let inputs: Vec<INPUT> = events
            .iter()
            .map(|&(key, release)| input(key, release))
            .collect();
        // SAFETY: the array holds `inputs.len()` whole INPUT structures and the size of one is passed.
        let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        sent as usize == inputs.len()
    }

    /// Presses and releases one key.
    pub fn tap(key: u16) {
        if !send(&[(key, false), (key, true)]) {
            tracing::debug!("a key press was not taken");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_keys_have_their_codes() {
        assert_eq!(virtual_key(Key::Space), Some(0x20));
        assert_eq!(virtual_key(Key::Letter('A')), Some(0x41));
        assert_eq!(virtual_key(Key::Letter('V')), Some(VK_V));
        assert_eq!(virtual_key(Key::Digit(0)), Some(0x30));
        assert_eq!(virtual_key(Key::Digit(9)), Some(0x39));
        assert_eq!(virtual_key(Key::Function(1)), Some(0x70));
        assert_eq!(virtual_key(Key::Function(24)), Some(0x87));
        assert_eq!(virtual_key(Key::Function(25)), None);
        assert_eq!(virtual_key(Key::Letter('a')), None);
    }

    #[test]
    fn paste_presses_and_releases_both_keys_in_order() {
        assert_eq!(
            PASTE_KEYS,
            [(0x11, false), (0x56, false), (0x56, true), (0x11, true)]
        );
    }
}
