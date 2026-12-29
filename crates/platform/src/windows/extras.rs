//! The app in front, launch at login, one copy at a time, and how a second copy tells the first.
//!
//! The microphone settings page is in [`super::permissions`].

/// A command longer than this is ignored by Windows:
/// <https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys>
const LONGEST_RUN_COMMAND: usize = 260;

/// The event a second copy sets for the first. `Local\` keeps it to this sign-in, as the mutex of the one copy is.
/// `scripts/checks/windows/21-opened-again.ps1` expects a second copy to be heard through it.
pub const AGAIN_EVENT: &str = r"Local\dev.dhvani.app.again";

/// Whether Dhvani starts when the user signs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginState {
    Off,
    On,
    /// Set up, but the user switched it off in Task Manager or in Settings. Only they can switch it on again.
    BlockedByUser,
}

/// What to store under the Run key for the program at `exe`: the path in quotes. None when Windows could not
/// run it.
pub fn run_command(exe: &str) -> Option<String> {
    let command = format!("\"{exe}\"");
    let fits = command.encode_utf16().count() <= LONGEST_RUN_COMMAND;
    (fits && !exe.is_empty() && !exe.contains('"')).then_some(command)
}

/// Whether the taskbar is light, from the value `SystemUsesLightTheme`. Without the value it is dark, as Windows
/// 10 drew it before there was a choice. **Not documented by Microsoft** as a way to ask.
pub fn light_taskbar(system_uses_light_theme: Option<u32>) -> bool {
    system_uses_light_theme.is_some_and(|value| value != 0)
}

/// `stored` is the Run value, `ours` what [`run_command`] gives now. A value pointing at an old place counts
/// as off, so that switching it on again repairs it.
///
/// `approved` is the value Task Manager keeps under `StartupApproved\Run`. **Not documented by Microsoft:** an
/// odd first byte has meant "disabled" since Windows 8.
pub fn login_state(stored: Option<&str>, ours: &str, approved: Option<&[u8]>) -> LoginState {
    if !stored.is_some_and(|stored| stored.to_lowercase() == ours.to_lowercase()) {
        return LoginState::Off;
    }
    match approved.and_then(|bytes| bytes.first()) {
        Some(first) if first % 2 == 1 => LoginState::BlockedByUser,
        _ => LoginState::On,
    }
}

#[cfg(windows)]
pub use system::{
    SingleInstance, front_app, launch_at_login, on_second_copy, ring_first_copy,
    set_launch_at_login, taskbar_is_light,
};

#[cfg(windows)]
mod system {
    use ::windows::Win32::Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, GetLastError,
        HANDLE, WAIT_OBJECT_0,
    };
    use ::windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
    };
    use ::windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, OpenProcess,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        SetEvent, WaitForSingleObject,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use ::windows::core::{PCWSTR, PWSTR};

    use dhvani_core::AppId;

    use super::{AGAIN_EVENT, LoginState, light_taskbar, login_state, run_command};
    use crate::windows::PlatformError;
    use crate::windows::sys;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Dhvani";
    const THEMES: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

    /// Whether the taskbar, and so the tray, is light now.
    pub fn taskbar_is_light() -> bool {
        light_taskbar(sys::registry_number(
            HKEY_CURRENT_USER,
            THEMES,
            "SystemUsesLightTheme",
        ))
    }

    /// The program in front, by its path. None for our own windows and for programs we may not look at.
    pub fn front_app() -> Option<AppId> {
        let (_, id, window) = sys::front_window()?;
        if window.ours {
            return None;
        }
        // SAFETY: asks only for limited rights; closed below.
        // https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok()?;
        let mut buffer = [0u16; 1024];
        let mut length = buffer.len() as u32;
        // SAFETY: the buffer and its length are passed together; `length` receives the characters written.
        let result = unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut length,
            )
        };
        // SAFETY: closes the handle opened above, once.
        let _ = unsafe { CloseHandle(process) };
        result.ok()?;
        Some(AppId(String::from_utf16_lossy(
            buffer.get(..length as usize)?,
        )))
    }

    fn our_command() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        run_command(exe.to_str()?)
    }

    pub fn launch_at_login() -> LoginState {
        let Some(ours) = our_command() else {
            return LoginState::Off;
        };
        let stored = sys::registry_text(HKEY_CURRENT_USER, RUN, NAME);
        let approved = sys::registry_bytes(HKEY_CURRENT_USER, APPROVED, NAME);
        login_state(stored.as_deref(), &ours, approved.as_deref())
    }

    /// Adds or removes the Run value of this user. Leaves alone what the user switched in Task Manager.
    pub fn set_launch_at_login(on: bool) -> Result<(), PlatformError> {
        let key = sys::wide(RUN);
        let name = sys::wide(NAME);
        let result = if on {
            let command = our_command().ok_or(PlatformError {
                call: "the program's path is too long to start at login",
                code: 0,
            })?;
            let command = sys::wide(&command);
            // SAFETY: the strings end in NUL; the size given is that of `command` in bytes, NUL included.
            // https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regsetkeyvaluew
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(key.as_ptr()),
                    PCWSTR(name.as_ptr()),
                    REG_SZ.0,
                    Some(command.as_ptr().cast()),
                    (command.len() * 2) as u32,
                )
            }
        } else {
            // SAFETY: the strings end in NUL and outlive the call.
            // https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regdeletekeyvaluew
            unsafe {
                RegDeleteKeyValueW(
                    HKEY_CURRENT_USER,
                    PCWSTR(key.as_ptr()),
                    PCWSTR(name.as_ptr()),
                )
            }
        };
        let missing = !on && result == ERROR_FILE_NOT_FOUND;
        if result != ERROR_SUCCESS && !missing {
            return Err(PlatformError::new(
                "changing launch at login",
                &result.to_hresult().into(),
            ));
        }
        Ok(())
    }

    /// For the first copy: makes the event a second one sets, and calls `again` on a thread of its own each time it
    /// is set. The thread waits without using the processor and ends with the program.
    /// <https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createeventw>
    pub fn on_second_copy(again: impl Fn() + Send + 'static) -> Result<(), PlatformError> {
        let name = sys::wide(AGAIN_EVENT);
        // SAFETY: the name ends in NUL; no security attributes; it resets itself and starts unset.
        let event = unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }
            .map_err(|error| PlatformError::new("CreateEventW", &error))?;
        // A handle is a number that belongs to the process, not to one thread. This one is never closed: the
        // event is wanted for as long as the program runs.
        let event = event.0 as usize;
        std::thread::Builder::new()
            .name("dhvani-second".into())
            .spawn(move || {
                let event = HANDLE(event as *mut std::ffi::c_void);
                // Any answer but "set" ends the thread: better silent than going round without rest.
                // SAFETY: the handle from CreateEventW above, which nobody closes.
                // https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-waitforsingleobject
                while unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
                    again();
                }
            })
            .map_err(|_| PlatformError {
                call: "starting the thread that hears a second copy",
                code: 0,
            })?;
        Ok(())
    }

    /// For a second copy: asks the first to show itself. False when it cannot be reached, for example because it
    /// is still starting; the second copy ends all the same.
    pub fn ring_first_copy() -> bool {
        let name = sys::wide(AGAIN_EVENT);
        // SAFETY: the name ends in NUL; only the right to set the event is asked for.
        // https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-openeventw
        let opened = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) };
        let Ok(event) = opened else {
            return false;
        };
        // The person has just started this copy, so it may say who comes to the front; without this Windows only
        // makes the first copy's window flash in the taskbar.
        // SAFETY: takes a number; a refusal changes nothing.
        // https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-allowsetforegroundwindow
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        // SAFETY: the handle opened above, with the right to set it.
        let set = unsafe { SetEvent(event) }.is_ok();
        // SAFETY: closes the handle opened above, once.
        let _ = unsafe { CloseHandle(event) };
        set
    }

    /// Held for as long as this copy runs.
    pub struct SingleInstance(HANDLE);

    impl SingleInstance {
        /// None when another copy of Dhvani is already running for this user.
        /// <https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createmutexw>
        pub fn acquire() -> Result<Option<SingleInstance>, PlatformError> {
            let name = sys::wide(r"Local\dev.dhvani.app");
            // SAFETY: the name ends in NUL; no security attributes.
            let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }?;
            // SAFETY: reads what the call above left, before anything else runs.
            let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            let instance = SingleInstance(mutex);
            Ok((!exists).then_some(instance))
        }
    }

    impl Drop for SingleInstance {
        fn drop(&mut self) {
            // SAFETY: the handle from CreateMutexW, closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"D:\Apps\Dhvani\dhvani.exe";

    #[test]
    fn the_taskbar_is_light_only_when_windows_says_so() {
        assert!(light_taskbar(Some(1)));
        assert!(!light_taskbar(Some(0)));
        assert!(!light_taskbar(None));
    }

    #[test]
    fn the_run_command_quotes_the_path() {
        assert_eq!(
            run_command(EXE).as_deref(),
            Some(r#""D:\Apps\Dhvani\dhvani.exe""#)
        );
        assert!(run_command("").is_none());
        assert!(run_command("a\"b").is_none());
        assert!(run_command(&"a".repeat(258)).is_some());
        assert!(run_command(&"a".repeat(259)).is_none());
    }

    #[test]
    fn login_state_follows_the_value_and_the_users_switch() {
        let ours = run_command(EXE).unwrap();
        assert_eq!(login_state(None, &ours, None), LoginState::Off);
        assert_eq!(
            login_state(Some(r#""D:\Old\dhvani.exe""#), &ours, None),
            LoginState::Off
        );
        let same = ours.to_uppercase();
        assert_eq!(login_state(Some(&same), &ours, None), LoginState::On);
        assert_eq!(
            login_state(Some(&ours), &ours, Some(&[2, 0, 0, 0])),
            LoginState::On
        );
        assert_eq!(
            login_state(Some(&ours), &ours, Some(&[3, 0, 0, 0])),
            LoginState::BlockedByUser
        );
    }
}
