//! The keyboard from the program's side: which keys are down, Command+V to paste, and the hotkey when a
//! test asks for it.

use std::ffi::c_void;
use std::ptr::NonNull;

use dhvani_core::{Button, Chord, Key, KeySpec, Modifiers};
use objc2::MainThreadMarker;
use objc2_core_foundation::{CFArray, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};

use super::held::{Held, Level};

/// Virtual key codes of an ANSI keyboard (`Events.h` of HIToolbox).
pub(crate) mod code {
    pub const V: u16 = 9;
    pub const SPACE: u16 = 49;
    pub const RIGHT_COMMAND: u16 = 54;
    pub const COMMAND: u16 = 55;
    pub const SHIFT: u16 = 56;
    pub const OPTION: u16 = 58;
    pub const CONTROL: u16 = 59;
    pub const RIGHT_SHIFT: u16 = 60;
    pub const RIGHT_OPTION: u16 = 61;
    pub const RIGHT_CONTROL: u16 = 62;
    pub const FUNCTION: u16 = 63;
}

/// The device bits of the right-hand keys (`IOLLEvent.h`), which tell them from the left ones.
pub(crate) const RIGHT_OPTION_BIT: u64 = 0x40;
pub(crate) const RIGHT_CONTROL_BIT: u64 = 0x2000;

/// Where keys go.
#[derive(Clone, Copy, Debug)]
pub(crate) enum To {
    /// Into the session's event stream, to whatever has the focus. Never the hardware level: another
    /// project reports that macOS 27.3 with "Choose Apps" drops those events without a word.
    Front,
    /// To one process, wherever the focus is. For tests.
    Process(i32),
}

pub(crate) fn send(to: To, code: u16, down: bool, flags: CGEventFlags) {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    let event = CGEvent::new_keyboard_event(source.as_deref(), code, down);
    CGEvent::set_flags(event.as_deref(), flags);
    match to {
        To::Front => CGEvent::post(CGEventTapLocation::SessionEventTap, event.as_deref()),
        To::Process(pid) => CGEvent::post_to_pid(pid, event.as_deref()),
    }
}

/// Command down into whatever is in front, as a paste holds it, until it is let go. For the harness.
#[doc(hidden)]
pub fn hold_command() -> Held {
    let command = Held::note(code::COMMAND, Level::Session);
    send(To::Front, code::COMMAND, true, CGEventFlags::MaskCommand);
    command
}

/// Whether the key is down, as the app in front would see it. Needs no permission for modifier keys.
pub(crate) fn is_down(code: u16) -> bool {
    CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, code)
}

/// Whether the modifier with this device bit is down. It needs no permission, and unlike [`is_down`] it tells the
/// two Options apart: macOS names a simulated Right Option as the left one.
pub(crate) fn flags_down(bit: u64) -> bool {
    flags_down_by(bit, |state| CGEventSource::flags_state(state).0)
}

/// [`flags_down`], with what reads a state's flags.
fn flags_down_by(bit: u64, flags: impl Fn(CGEventSourceStateID) -> u64) -> bool {
    in_either(
        flags(CGEventSourceStateID::CombinedSessionState),
        flags(CGEventSourceStateID::HIDSystemState),
        bit,
    )
}

/// Down in the session's state or in the hardware's. Other programs post keys with flags of their own, as text
/// expanders and clipboard managers do, and the session then forgets a key somebody holds: only the hardware's
/// state still has it. A simulated key shows in the session only.
fn in_either(session: u64, hardware: u64, bit: u64) -> bool {
    (session | hardware) & bit != 0
}

/// The modifier keys that would turn Command+V into another shortcut.
pub(crate) fn any_modifier_down() -> bool {
    [
        code::COMMAND,
        code::RIGHT_COMMAND,
        code::SHIFT,
        code::RIGHT_SHIFT,
        code::OPTION,
        code::RIGHT_OPTION,
        code::CONTROL,
        code::RIGHT_CONTROL,
    ]
    .into_iter()
    .any(is_down)
}

/// Whether every one of these modifiers is down, on either side of the keyboard.
pub(crate) fn all_down(mods: Modifiers, down: impl Fn(u16) -> bool) -> bool {
    [
        (mods.ctrl, code::CONTROL, code::RIGHT_CONTROL),
        (mods.alt, code::OPTION, code::RIGHT_OPTION),
        (mods.shift, code::SHIFT, code::RIGHT_SHIFT),
        (mods.meta, code::COMMAND, code::RIGHT_COMMAND),
    ]
    .into_iter()
    .all(|(wanted, left, right)| !wanted || down(left) || down(right))
}

/// The virtual key code of a chord's key. None: this Mac has no such key.
pub(crate) fn key_code(key: Key) -> Option<u16> {
    const LETTERS: [u16; 26] = [
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16,
        6,
    ];
    const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    const FUNCTION: [u16; 20] = [
        122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
    ];
    match key {
        Key::Space => Some(code::SPACE),
        Key::Letter(letter) => {
            let place = u32::from(letter.to_ascii_uppercase()).checked_sub(u32::from('A'))?;
            LETTERS.get(place as usize).copied()
        }
        Key::Digit(digit) => DIGITS.get(usize::from(digit)).copied(),
        Key::Function(number) => FUNCTION.get(usize::from(number).checked_sub(1)?).copied(),
    }
}

fn button_code(button: Button) -> Option<(u16, CGEventFlags)> {
    match button {
        Button::RightOption => Some((
            code::RIGHT_OPTION,
            CGEventFlags(CGEventFlags::MaskAlternate.0 | RIGHT_OPTION_BIT),
        )),
        Button::RightControl => Some((
            code::RIGHT_CONTROL,
            CGEventFlags(CGEventFlags::MaskControl.0 | RIGHT_CONTROL_BIT),
        )),
        Button::Fn => Some((code::FUNCTION, CGEventFlags::MaskSecondaryFn)),
        Button::ControlMeta => None,
    }
}

/// The key events that press or let go of a hotkey: `(code, down, flags)` in order. None: not on this Mac.
pub(crate) fn steps(spec: KeySpec, down: bool) -> Option<Vec<(u16, bool, CGEventFlags)>> {
    let Chord { mods, key } = match spec {
        KeySpec::Chord(chord) => chord,
        KeySpec::Button(button) => {
            let (code, flags) = button_code(button)?;
            let flags = if down { flags } else { CGEventFlags::empty() };
            return Some(vec![(code, down, flags)]);
        }
    };
    let held: Vec<(u16, CGEventFlags)> = [
        (mods.ctrl, code::CONTROL, CGEventFlags::MaskControl),
        (mods.alt, code::OPTION, CGEventFlags::MaskAlternate),
        (mods.shift, code::SHIFT, CGEventFlags::MaskShift),
        (mods.meta, code::COMMAND, CGEventFlags::MaskCommand),
    ]
    .into_iter()
    .filter_map(|(wanted, code, flag)| wanted.then_some((code, flag)))
    .collect();
    let all = held
        .iter()
        .fold(CGEventFlags::empty(), |sum, (_, flag)| sum | *flag);
    let main = key_code(key)?;
    // A simulated function key without the Fn flag does not reach the hotkey service.
    let main_flags = match key {
        Key::Function(_) => all | CGEventFlags::MaskSecondaryFn,
        _ => all,
    };
    let mut steps = Vec::new();
    let mut flags = CGEventFlags::empty();
    if down {
        for (code, flag) in &held {
            flags |= *flag;
            steps.push((*code, true, flags));
        }
        steps.push((main, true, main_flags));
    } else {
        steps.push((main, false, main_flags));
        flags = all;
        for (code, flag) in held.iter().rev() {
            flags = CGEventFlags(flags.0 & !flag.0);
            steps.push((*code, false, flags));
        }
    }
    Some(steps)
}

/// Whether macOS lets this process post key events at all.
pub fn may_post() -> bool {
    objc2_core_graphics::CGPreflightPostEventAccess()
}

/// Presses or lets go of a hotkey in the event stream, as `dhvani-cli key` does for tests. It reaches
/// whatever has the focus, so the caller makes sure of what that is. False: this Mac has no such key.
pub fn press(spec: KeySpec, down: bool) -> bool {
    let Some(steps) = steps(spec, down) else {
        return false;
    };
    for (code, down, flags) in steps {
        send(To::Front, code, down, flags);
    }
    true
}

/// The key that types "v" under Command on the keyboard layout in use. Main thread only.
pub(crate) fn key_for_v() -> u16 {
    v_of(layout_of(TISCopyCurrentKeyboardLayoutInputSource))
}

fn v_of(layout: Option<CFRetained<CFType>>) -> u16 {
    layout
        .and_then(|source| key_typing(&source, 'v'))
        // A layout without Latin letters: the one macOS uses for shortcuts instead.
        .or_else(|| {
            layout_of(TISCopyCurrentASCIICapableKeyboardLayoutInputSource)
                .and_then(|source| key_typing(&source, 'v'))
        })
        .unwrap_or(code::V)
}

/// What one keyboard layout gives for Command+V.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct LayoutV {
    /// The key of the layout itself that types "v". None: it has no Latin letters.
    pub own: Option<u16>,
    /// The key that would be sent while it is in use.
    pub used: u16,
}

/// For the check of the key for "v": what the installed layout named `id` gives, without switching to it.
/// None: it is not installed, or cannot be read.
#[doc(hidden)]
pub fn v_on_layout(_mtm: MainThreadMarker, id: &str) -> Option<LayoutV> {
    let layout = installed_layout(id)?;
    // A source without layout data cannot be asked.
    layout_data(&layout)?;
    Some(LayoutV {
        own: key_typing(&layout, 'v'),
        used: v_of(Some(layout)),
    })
}

/// The first key for which `typed` gives `wanted`, looking at the usual place for "v" first.
fn find_key(wanted: char, typed: impl Fn(u16) -> Option<char>) -> Option<u16> {
    std::iter::once(code::V)
        .chain(0..128)
        .find(|&code| typed(code) == Some(wanted))
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    // TextInputSources.h and UnicodeUtilities.h. No objc2 crate has them.
    fn TISCopyCurrentKeyboardLayoutInputSource() -> *mut CFType;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *mut CFType;
    fn TISCreateInputSourceList(
        properties: &CFDictionary,
        include_all_installed: u8,
    ) -> *mut CFArray;
    static kTISPropertyInputSourceID: &'static CFString;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const c_void;
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        virtual_key_code: u16,
        key_action: u16,
        modifier_key_state: u32,
        keyboard_type: u32,
        options: u32,
        dead_key_state: *mut u32,
        max_length: usize,
        actual_length: *mut usize,
        string: *mut u16,
    ) -> i32;
}

fn layout_of(copy: unsafe extern "C" fn() -> *mut CFType) -> Option<CFRetained<CFType>> {
    // SAFETY: both functions take nothing and return a retained input source or null.
    let source = NonNull::new(unsafe { copy() })?;
    // SAFETY: a "Copy" function hands over one reference, which `CFRetained` releases.
    Some(unsafe { CFRetained::from_raw(source) })
}

/// The installed input source with this id, enabled or not.
fn installed_layout(id: &str) -> Option<CFRetained<CFType>> {
    // SAFETY: the constant is an immutable string exported by the Text Input Source Services.
    let key = unsafe { kTISPropertyInputSourceID };
    let value = CFString::from_str(id);
    let filter = CFDictionary::from_slices(&[key], &[&*value]);
    // SAFETY: TextInputSources.h: takes a dictionary of properties to match and a Boolean, and returns a
    // retained array or null.
    let list = NonNull::new(unsafe { TISCreateInputSourceList(filter.as_opaque(), 1) })?;
    // SAFETY: a "Create" function hands over one reference, which `CFRetained` releases.
    let list = unsafe { CFRetained::from_raw(list) };
    if list.count() < 1 {
        return None;
    }
    // SAFETY: the index is within the array, whose values are input sources.
    let source = NonNull::new(
        unsafe { list.value_at_index(0) }
            .cast_mut()
            .cast::<CFType>(),
    )?;
    // SAFETY: the array holds the source, so it is alive; `retain` adds the reference `CFRetained` releases.
    Some(unsafe { CFRetained::retain(source) })
}

/// The layout data of a source, owned by it.
fn layout_data(source: &CFType) -> Option<&CFData> {
    // SAFETY: the constant is an immutable string exported by the Text Input Source Services.
    let key = unsafe { kTISPropertyUnicodeKeyLayoutData };
    // SAFETY: `source` is a live input source, and the property is either null or its CFData.
    let data = unsafe { TISGetInputSourceProperty(source, key) };
    // SAFETY: the pointer is owned by `source`, which the returned borrow keeps alive.
    unsafe { data.cast::<CFData>().as_ref() }
}

/// Which key of this layout types `wanted` while Command is down.
fn key_typing(source: &CFType, wanted: char) -> Option<u16> {
    let layout = layout_data(source)?.byte_ptr();
    find_key(wanted, |code| translate(layout, code))
}

fn translate(layout: *const u8, code: u16) -> Option<char> {
    const KEY_DOWN: u16 = 0;
    const NO_DEAD_KEYS: u32 = 1;
    // `cmdKey >> 8`, the form UCKeyTranslate wants.
    const COMMAND: u32 = 1;
    let mut dead = 0u32;
    let mut length = 0usize;
    let mut out = [0u16; 4];
    // SAFETY: the function takes nothing and returns the type of the last keyboard used.
    let kind = u32::from(unsafe { LMGetKbdType() });
    // SAFETY: `layout` points at the keyboard layout data of a live input source, `dead` and `length` are
    // writable, and `out` holds as many units as the length passed with it.
    let status = unsafe {
        UCKeyTranslate(
            layout,
            code,
            KEY_DOWN,
            COMMAND,
            kind,
            NO_DEAD_KEYS,
            &mut dead,
            out.len(),
            &mut length,
            out.as_mut_ptr(),
        )
    };
    if status != 0 || length != 1 {
        return None;
    }
    char::from_u32(u32::from(out[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(text: &str) -> KeySpec {
        text.parse().expect("a hotkey")
    }

    #[test]
    fn v_is_found_wherever_the_layout_puts_it() {
        let qwerty = |code| (code == 9).then_some('v');
        assert_eq!(find_key('v', qwerty), Some(9));
        // On Dvorak it is where QWERTY has its full stop.
        let dvorak = |code| match code {
            9 => Some('k'),
            47 => Some('v'),
            _ => None,
        };
        assert_eq!(find_key('v', dvorak), Some(47));
        assert_eq!(find_key('v', |_| None), None);
    }

    #[test]
    fn a_chord_goes_down_modifiers_first_and_up_key_first() {
        let down = steps(spec("Alt+Shift+Space"), true).expect("on a Mac");
        let codes: Vec<(u16, bool)> = down.iter().map(|&(c, d, _)| (c, d)).collect();
        assert_eq!(codes, [(58, true), (56, true), (49, true)]);
        let both = CGEventFlags::MaskAlternate | CGEventFlags::MaskShift;
        assert_eq!(down[2].2, both);
        let up = steps(spec("Alt+Shift+Space"), false).expect("on a Mac");
        let codes: Vec<(u16, bool)> = up.iter().map(|&(c, d, _)| (c, d)).collect();
        assert_eq!(codes, [(49, false), (56, false), (58, false)]);
        assert_eq!(up[2].2, CGEventFlags::empty(), "nothing is left down");
    }

    #[test]
    fn a_function_key_carries_the_fn_flag() {
        let down = steps(spec("Control+Alt+F19"), true).expect("on a Mac");
        let (code, _, flags) = down[2];
        assert_eq!(code, 80);
        assert!(flags.contains(CGEventFlags::MaskSecondaryFn));
        assert!(flags.contains(CGEventFlags::MaskControl));
    }

    #[test]
    fn keys_a_mac_does_not_have_are_refused() {
        assert_eq!(key_code(Key::Function(21)), None);
        assert_eq!(key_code(Key::Function(20)), Some(90));
        assert!(steps(KeySpec::Button(Button::ControlMeta), true).is_none());
    }

    #[test]
    fn modifiers_count_on_either_side() {
        let mods = Modifiers {
            alt: true,
            shift: true,
            ..Modifiers::default()
        };
        assert!(all_down(mods, |c| c == code::RIGHT_OPTION || c == code::SHIFT));
        assert!(!all_down(mods, |c| c == code::OPTION));
        assert!(all_down(Modifiers::default(), |_| false));
    }

    #[test]
    fn a_modifier_is_down_if_either_state_has_its_bit() {
        assert!(
            in_either(RIGHT_OPTION_BIT, 0, RIGHT_OPTION_BIT),
            "simulated"
        );
        assert!(
            in_either(0, RIGHT_OPTION_BIT, RIGHT_OPTION_BIT),
            "another's flags"
        );
        assert!(in_either(
            RIGHT_OPTION_BIT,
            RIGHT_OPTION_BIT,
            RIGHT_OPTION_BIT
        ));
        assert!(!in_either(0x20, 0x20, RIGHT_OPTION_BIT), "the left key");
    }

    #[test]
    fn both_states_are_asked_for_a_modifier() {
        for has_it in [
            CGEventSourceStateID::CombinedSessionState,
            CGEventSourceStateID::HIDSystemState,
        ] {
            let flags = |state| if state == has_it { RIGHT_OPTION_BIT } else { 0 };
            assert!(flags_down_by(RIGHT_OPTION_BIT, flags), "{has_it:?}");
        }
        assert!(!flags_down_by(RIGHT_OPTION_BIT, |_| 0x20), "the left key");
    }
}
