//! What macOS allows this process to do, one function for each permission, with the rules of each version
//! (.claude/skills/macos-dictation/references/permissions.md). Nothing here asks the user unless its name
//! says so.

use std::ffi::CStr;

use block2::RcBlock;
use dhvani_core::{Access, AppId, Permission, PermissionReport, Permissions};
use dispatch2::DispatchQueue;
use objc2::runtime::Bool;
use objc2::sel;
use objc2_app_kit::{
    NSApplicationActivationPolicy, NSPasteboard, NSPasteboardTypeString, NSWorkspace,
};
use objc2_application_services::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions};
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString, CFType};
use objc2_core_graphics::CGRequestPostEventAccess;
use objc2_foundation::{NSObjectProtocol, NSProcessInfo, NSString, NSURL};

/// Every permission as macOS sees this process. It never shows a question.
#[derive(Default)]
pub struct MacPermissions;

impl Permissions for MacPermissions {
    fn check(&self, target: Option<&AppId>) -> PermissionReport {
        let paste = match target {
            Some(app) => may_paste_into(app),
            None => may_paste_anywhere(),
        };
        PermissionReport {
            microphone: microphone(),
            // macOS does not say whether it has ever asked, and asking shows its question again.
            paste: if paste {
                Access::Allowed
            } else {
                Access::NotAsked
            },
            read_clipboard: read_clipboard(),
        }
    }

    fn ask(&mut self, what: Permission, target: Option<&AppId>) {
        match what {
            Permission::Microphone => ask_for_microphone(),
            Permission::Paste => ask_to_paste(target),
            Permission::ReadClipboard => ask_to_read_clipboard(),
        }
    }

    fn open_settings(&self, what: Permission) {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(settings_link(what))) {
            NSWorkspace::sharedWorkspace().openURL(&url);
        }
    }
}

/// The system's version: major, minor, patch.
pub fn macos_version() -> (u32, u32, u32) {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    let part = |n: isize| u32::try_from(n).unwrap_or(0);
    (
        part(version.majorVersion),
        part(version.minorVersion),
        part(version.patchVersion),
    )
}

/// What this version of macOS calls the page where pasting is allowed.
pub fn paste_page_name(version: (u32, u32, u32)) -> &'static str {
    match (version.0, version.1) {
        (major, _) if major < 27 => "Accessibility",
        (27, minor) if minor < 3 => "Device Control and Data Access",
        _ => "System & App Protection Override",
    }
}

fn settings_link(what: Permission) -> &'static str {
    macro_rules! page {
        ($name:literal) => {
            concat!(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_",
                $name
            )
        };
    }
    match what {
        Permission::Microphone => page!("Microphone"),
        Permission::Paste => page!("Accessibility"),
        Permission::ReadClipboard => page!("Pasteboard"),
    }
}

// --- microphone ------------------------------------------------------------------------------------------

fn microphone_of(status: AVAuthorizationStatus) -> Access {
    match status {
        AVAuthorizationStatus::Authorized => Access::Allowed,
        AVAuthorizationStatus::NotDetermined => Access::NotAsked,
        _ => Access::Denied,
    }
}

pub fn microphone() -> Access {
    // SAFETY: the constant is an immutable string exported by AVFoundation.
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return Access::Denied;
    };
    // SAFETY: reading the status with a valid media type shows no question.
    microphone_of(unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) })
}

fn ask_for_microphone() {
    // SAFETY: the constant is an immutable string exported by AVFoundation.
    let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
        return;
    };
    // The answer shows up in a later `check`.
    let answer = RcBlock::new(|_granted: Bool| {});
    // SAFETY: the media type is valid, and the block may run on any thread since it does nothing.
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answer) };
}

// --- pasting ---------------------------------------------------------------------------------------------

/// A `CFStringRef const` that only some versions export, looked up so that older ones still start.
fn ax_constant(name: &CStr) -> Option<&'static CFString> {
    // SAFETY: the name is a valid C string. dlsym returns null when there is no such symbol, which is
    // checked below.
    let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if symbol.is_null() {
        return None;
    }
    // SAFETY: `AXUIElement.h` declares both names looked up here as `CFStringRef const`, so the address
    // holds a pointer to a constant CFString that lives as long as the process.
    unsafe { (*symbol.cast::<*const CFString>()).as_ref() }
}

/// Whether Command+V may be sent to this app. The answer can change at any time, so it is never kept.
pub fn may_paste_into(app: &AppId) -> bool {
    let Some(key) = ax_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier") else {
        // Before macOS 27.3 one switch covers every app.
        return may_paste_anywhere();
    };
    let target = CFString::from_str(&app.0);
    let options = CFDictionary::from_slices(&[key], &[&*target]);
    // SAFETY: the dictionary holds the documented key with a CFString value and no prompt option.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

/// The running apps, of those with a place in the Dock, that this process may paste into, by the names people
/// know, in the order of the alphabet. Asking shows nothing, and nothing is kept or logged.
pub fn allowed_apps() -> Vec<String> {
    let mut names: Vec<String> = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter(|app| {
            app.bundleIdentifier()
                .is_some_and(|id| may_paste_into(&AppId(id.to_string())))
        })
        .filter_map(|app| app.localizedName().map(|name| name.to_string()))
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names
}

/// Whether this process may paste into at least one app.
pub fn may_paste_anywhere() -> bool {
    // SAFETY: the function takes nothing and only reads this process's trust state.
    unsafe { AXIsProcessTrusted() }
}

/// Makes macOS show its question about pasting, into one app where it can ask that.
fn ask_to_paste(target: Option<&AppId>) {
    let Some(prompt) = ax_constant(c"kAXTrustedCheckOptionPrompt") else {
        return;
    };
    let yes: &CFType = CFBoolean::new(true);
    let app = target.map(|app| CFString::from_str(&app.0));
    let key = ax_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier");
    if key.is_some() {
        ask_to_post_events();
    }
    let options = match (key, app.as_deref()) {
        (Some(key), Some(app)) => {
            let app: &CFType = app;
            CFDictionary::from_slices(&[prompt, key], &[yes, app])
        }
        _ => CFDictionary::from_slices(&[prompt], &[yes]),
    };
    // SAFETY: both keys are documented for this call, with a boolean and a string.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
}

/// Asks for the right to send keys as well. On macOS 27.3 this is reported to put Dhvani under "Recently
/// Requested" on the page where pasting is allowed, which is one way of adding it there (reported once; not
/// seen here). Nothing is sent.
fn ask_to_post_events() {
    CGRequestPostEventAccess();
}

// --- reading the clipboard --------------------------------------------------------------------------------

/// From the `NSPasteboardAccessBehavior` value; None on a system that has no such thing.
fn clipboard_of(behavior: Option<isize>) -> Access {
    match behavior {
        // Always allowed, or a system from before the question existed.
        None | Some(2) => Access::Allowed,
        // Never asked.
        Some(0) => Access::NotAsked,
        // "Ask every time" counts as no, and so does "never".
        _ => Access::Denied,
    }
}

/// The access behaviour of a pasteboard. None before macOS 15.4.
pub(crate) fn access_behavior(board: &NSPasteboard) -> Option<isize> {
    board
        .respondsToSelector(sel!(accessBehavior))
        .then(|| board.accessBehavior().0)
}

/// Whether the clipboard can be read without macOS asking the user.
pub fn read_clipboard() -> Access {
    clipboard_of(access_behavior(&NSPasteboard::generalPasteboard()))
}

/// Reads the clipboard once, on purpose: only that makes macOS ask and list the app in Settings.
fn ask_to_read_clipboard() {
    // On the next turn of the run loop, so that `ask` returns first. The read itself waits for the answer.
    DispatchQueue::main().exec_async(|| {
        // SAFETY: the constant is an immutable string exported by AppKit.
        let text = unsafe { NSPasteboardTypeString };
        let _ = NSPasteboard::generalPasteboard().stringForType(text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paste_page_has_the_name_of_the_running_system() {
        assert_eq!(paste_page_name((15, 4, 0)), "Accessibility");
        assert_eq!(paste_page_name((26, 9, 1)), "Accessibility");
        assert_eq!(
            paste_page_name((27, 0, 0)),
            "Device Control and Data Access"
        );
        assert_eq!(
            paste_page_name((27, 2, 0)),
            "Device Control and Data Access"
        );
        for new in [(27, 3, 0), (28, 0, 0)] {
            assert_eq!(paste_page_name(new), "System & App Protection Override");
        }
    }

    #[test]
    fn the_system_answers_become_three_states() {
        assert_eq!(
            microphone_of(AVAuthorizationStatus::Restricted),
            Access::Denied
        );
        assert_eq!(clipboard_of(None), Access::Allowed);
        assert_eq!(clipboard_of(Some(0)), Access::NotAsked);
        assert_eq!(clipboard_of(Some(1)), Access::Denied);
        assert_eq!(clipboard_of(Some(2)), Access::Allowed);
        assert_eq!(clipboard_of(Some(3)), Access::Denied);
    }

    /// The addresses are the same from macOS 13 to 27.3, where `Privacy_Accessibility` is reported to open
    /// the override page. None has been opened here.
    #[test]
    fn every_permission_has_its_own_settings_page() {
        let base = "x-apple.systempreferences:com.apple.preference.security?";
        for (what, page) in [
            (Permission::Microphone, "Privacy_Microphone"),
            (Permission::Paste, "Privacy_Accessibility"),
            (Permission::ReadClipboard, "Privacy_Pasteboard"),
        ] {
            assert_eq!(settings_link(what), format!("{base}{page}"), "{what:?}");
        }
    }
}
