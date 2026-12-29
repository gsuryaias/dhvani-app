//! What this process can see of the machine, as lines of `name: value`. The app prints them when it is started
//! for that, and `dhvani-cli doctor --app` reads them: the only way to learn the app's own permissions, since a
//! program started from a terminal has the terminal's.
//!
//! Nothing here asks the user anything, and nothing names a person, a device or a file.

use std::ffi::c_void;

use dhvani_core::{Access, AppId, KeySpec, KeyStyle};
use objc2::MainThreadMarker;
use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_foundation::CFString;
use objc2_core_graphics::{CGPreflightPostEventAccess, CGSessionCopyCurrentDictionary};
use objc2_foundation::NSBundle;

use super::extras;
use super::hotkey;
use super::permissions;

/// The last line. Without it, the program that reports did not finish.
pub const END: &str = "report: complete";

/// Whether an app has switched on secure keyboard entry, as password fields do. Keys are then not to be had.
pub fn secure_input() -> bool {
    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        // CarbonEventsCore.h: returns a Boolean.
        safe fn IsSecureEventInputEnabled() -> u8;
    }
    IsSecureEventInputEnabled() != 0
}

/// Whether the screen is locked, or there is no login session at all: keys sent now would not arrive.
pub fn screen_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return true;
    };
    let name = CFString::from_static_str("CGSSessionScreenIsLocked");
    let key: *const CFString = &*name;
    // SAFETY: the dictionary's keys are CFStrings, so a CFString pointer is a valid key to look for. Only
    // whether it is there is read.
    unsafe { session.contains_ptr_key(key.cast::<c_void>()) }
}

/// Whether there is any microphone. Asking does not need the permission to use it.
fn has_microphone() -> bool {
    // SAFETY: the constant is an immutable string exported by AVFoundation.
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return false;
    };
    // SAFETY: a valid media type; the call only looks up the default device.
    unsafe { AVCaptureDevice::defaultDeviceWithMediaType(audio) }.is_some()
}

fn access(state: Access) -> &'static str {
    match state {
        Access::Allowed => "allowed",
        Access::NotAsked => "not asked",
        Access::Denied => "denied",
    }
}

fn yes(state: bool) -> &'static str {
    if state { "yes" } else { "no" }
}

/// The keys pressed together that are offered first. A single key is watched and not registered, so no other
/// program can hold it.
const KEYS_TOGETHER: &str = "Alt+Shift+Space";

/// Registers [`KEYS_TOGETHER`] and lets them go again.
fn hotkey_state(mtm: MainThreadMarker) -> &'static str {
    let tried = match KEYS_TOGETHER.parse() {
        Ok(KeySpec::Chord(chord)) => hotkey::is_free(mtm, chord),
        _ => None,
    };
    match tried {
        Some(true) => "free",
        // By another program, or by this one if the app asks while it runs.
        Some(false) => "held already",
        None => "could not be tried",
    }
}

/// The report. The last line is [`END`]. The hotkey can be tried only on the main thread.
pub fn lines() -> Vec<String> {
    let (major, minor, patch) = permissions::macos_version();
    let bundle = NSBundle::mainBundle()
        .bundleIdentifier()
        .map_or_else(|| "none (not a bundle)".to_owned(), |id| id.to_string());
    // SAFETY: `getppid` takes nothing and cannot fail.
    let parent = unsafe { libc::getppid() };
    let started = if parent == 1 {
        "macOS, so these are the app's own permissions"
    } else {
        "another program, whose permissions these are"
    };
    let login = match extras::login_item() {
        extras::LoginItem::On => "on",
        extras::LoginItem::Off => "off",
        extras::LoginItem::NeedsApproval => "waiting for approval",
        extras::LoginItem::Unavailable => "unavailable",
    };
    let testpad = AppId("dev.dhvani.testpad".to_owned());
    let hotkey = KEYS_TOGETHER.parse::<KeySpec>().map_or_else(
        |_| KEYS_TOGETHER.to_owned(),
        |keys| keys.label_for(KeyStyle::Mac),
    );
    let mut lines: Vec<(&str, String)> = vec![
        ("macOS", format!("{major}.{minor}.{patch}")),
        ("bundle id", bundle),
        ("started by", started.to_owned()),
        ("microphone", access(permissions::microphone()).to_owned()),
        ("a microphone is there", yes(has_microphone()).to_owned()),
        ("post events", yes(CGPreflightPostEventAccess()).to_owned()),
        (
            "paste into testpad",
            yes(permissions::may_paste_into(&testpad)).to_owned(),
        ),
        (
            "paste into any app",
            yes(permissions::may_paste_anywhere()).to_owned(),
        ),
        (
            "read clipboard",
            access(permissions::read_clipboard()).to_owned(),
        ),
        (
            "paste settings page",
            permissions::paste_page_name((major, minor, patch)).to_owned(),
        ),
        ("secure input", yes(secure_input()).to_owned()),
        ("screen locked", yes(screen_locked()).to_owned()),
        ("open at login", login.to_owned()),
    ];
    let state = MainThreadMarker::new().map_or("could not be tried", hotkey_state);
    lines.push(("keys together", format!("{hotkey} {state}")));
    lines
        .into_iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .chain([END.to_owned()])
        .collect()
}
