//! What Windows lets Dhvani do: [`dhvani_core::Permissions`].
//!
//! A desktop program needs no permission to paste, to read the clipboard or to watch keys, so only the
//! microphone can be closed. All desktop programs share one switch for it, on the page
//! `ms-settings:privacy-microphone`:
//! <https://learn.microsoft.com/en-us/windows/apps/develop/launch/launch-settings-app>
//!
//! **Not documented by Microsoft:** there is no API that reads that switch for a desktop program. The registry
//! values read here are where Windows 10 and 11 keep it. If they are missing or moved, the answer is "allowed",
//! and a closed microphone shows up as a recording error instead.

use dhvani_core::{Access, Permission};

/// The page where `what` can be changed, if Windows has one.
pub fn settings_page(what: Permission) -> Option<&'static str> {
    match what {
        Permission::Microphone => Some("ms-settings:privacy-microphone"),
        Permission::Paste | Permission::ReadClipboard => None,
    }
}

/// From the "Value" of each place where the microphone can be switched off: for the whole computer, for this
/// user, and for this user's desktop programs.
pub fn microphone_access(values: &[Option<String>]) -> Access {
    let denied = values
        .iter()
        .flatten()
        .any(|value| value.eq_ignore_ascii_case("Deny"));
    if denied {
        Access::Denied
    } else {
        Access::Allowed
    }
}

#[cfg(windows)]
pub use system::WindowsPermissions;

#[cfg(windows)]
mod system {
    use ::windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use ::windows::Win32::UI::Shell::ShellExecuteW;
    use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use ::windows::core::PCWSTR;

    use dhvani_core::{Access, AppId, Permission, PermissionReport, Permissions};

    use super::{microphone_access, settings_page};
    use crate::windows::sys;

    const CONSENT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";

    fn microphone() -> Access {
        let desktop = format!(r"{CONSENT}\NonPackaged");
        microphone_access(&[
            sys::registry_text(HKEY_LOCAL_MACHINE, CONSENT, "Value"),
            sys::registry_text(HKEY_CURRENT_USER, CONSENT, "Value"),
            sys::registry_text(HKEY_CURRENT_USER, &desktop, "Value"),
        ])
    }

    fn open(page: &str) {
        let page = sys::wide(page);
        // SAFETY: the strings end in NUL and outlive the call; no window and no parameters are passed.
        // https://learn.microsoft.com/en-us/windows/win32/api/shellapi/nf-shellapi-shellexecutew
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::null(),
                PCWSTR(page.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        // Values up to 32 are error codes.
        if result.0 as isize <= 32 {
            tracing::warn!("the settings page could not be opened");
        }
    }

    #[derive(Default)]
    pub struct WindowsPermissions;

    impl WindowsPermissions {
        pub fn new() -> WindowsPermissions {
            WindowsPermissions
        }
    }

    impl Permissions for WindowsPermissions {
        /// Pasting needs no permission. A program run as administrator refuses it, which the paste itself
        /// reports, so `target` changes nothing here.
        fn check(&self, _target: Option<&AppId>) -> PermissionReport {
            PermissionReport {
                microphone: microphone(),
                paste: Access::Allowed,
                read_clipboard: Access::Allowed,
            }
        }

        /// Windows shows desktop programs no question, so asking for a closed microphone opens its settings.
        fn ask(&mut self, what: Permission, _target: Option<&AppId>) {
            if what == Permission::Microphone && microphone() == Access::Denied {
                self.open_settings(what);
            }
        }

        fn open_settings(&self, what: Permission) {
            if let Some(page) = settings_page(what) {
                open(page);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn any_switch_that_says_deny_closes_the_microphone() {
        assert_eq!(microphone_access(&[None, None, None]), Access::Allowed);
        assert_eq!(
            microphone_access(&[value("Allow"), value("Allow"), None]),
            Access::Allowed
        );
        assert_eq!(
            microphone_access(&[value("Allow"), None, value("Deny")]),
            Access::Denied
        );
    }

    #[test]
    fn only_the_microphone_has_a_page() {
        assert_eq!(
            settings_page(Permission::Microphone),
            Some("ms-settings:privacy-microphone")
        );
        assert_eq!(settings_page(Permission::Paste), None);
    }
}
