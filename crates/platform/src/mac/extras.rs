//! The app in front, opening at login, when the person logged in, and running only once.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dhvani_core::AppId;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSBundle, NSString};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// The app in front and its process. None when there is none, or it has no bundle id.
pub fn front_app() -> Option<(AppId, i32)> {
    identify(&*NSWorkspace::sharedWorkspace().frontmostApplication()?)
}

/// The process in front, whether or not its app has a bundle id.
pub fn front_process() -> Option<i32> {
    let pid = NSWorkspace::sharedWorkspace()
        .frontmostApplication()?
        .processIdentifier();
    (pid > 0).then_some(pid)
}

/// The bundle id of a running process.
pub fn app_of(pid: i32) -> Option<AppId> {
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    identify(&app).map(|(id, _)| id)
}

/// What a running app is called, as the person reads it in the Dock. None: it is not running.
pub fn app_name(app: &AppId) -> Option<String> {
    NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(&app.0))
        .iter()
        .find_map(|running| running.localizedName())
        .map(|name| name.to_string())
}

fn identify(app: &NSRunningApplication) -> Option<(AppId, i32)> {
    let id = app.bundleIdentifier()?.to_string();
    Some((AppId(id), app.processIdentifier()))
}

/// Whether the app opens when the user logs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItem {
    On,
    Off,
    /// Switched on, but the user still has to allow it in System Settings.
    NeedsApproval,
    /// macOS does not know this program as something it can open, for example outside a bundle.
    Unavailable,
}

fn login_item_of(status: SMAppServiceStatus, bundled: bool) -> LoginItem {
    match status {
        SMAppServiceStatus::Enabled => LoginItem::On,
        SMAppServiceStatus::NotRegistered => LoginItem::Off,
        SMAppServiceStatus::RequiresApproval => LoginItem::NeedsApproval,
        // Seen on 27.3: a signed app that was never registered answers "not found", not "not registered". It is
        // off, and registering is what would tell of a real obstacle.
        _ if bundled => LoginItem::Off,
        _ => LoginItem::Unavailable,
    }
}

pub fn login_item() -> LoginItem {
    // SAFETY: both calls only read; `mainAppService` stands for the running app.
    let status = unsafe { SMAppService::mainAppService().status() };
    login_item_of(status, NSBundle::mainBundle().bundleIdentifier().is_some())
}

/// Switches opening at login on or off. macOS shows its own notice when it is switched on.
pub fn set_login_item(on: bool) -> Result<(), String> {
    // SAFETY: the object stands for the running app, and both calls report errors rather than raise.
    let result = unsafe {
        let service = SMAppService::mainAppService();
        if on {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    // The error's text can name the app's path, so only its number is passed on.
    result.map_err(|error| format!("macOS error {}", error.code()))
}

/// Four letters as macOS writes its codes (`AERegistry.h`).
const fn code(letters: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*letters)
}

/// What the launch event says of why the app was started: `event` is its kind, `property` the code it carries, if
/// it carries one. None: it is not the event that opens an app, so it says nothing.
fn at_login_by(event: u32, property: Option<u32>) -> Option<bool> {
    (event == code(b"oapp")).then_some(property == Some(code(b"lgit")))
}

/// Whether macOS started this process because it is to open at login. None: there is no launch event to read.
/// Call it on the main thread while the app is being started, when that event is the current one. Whether
/// `SMAppService` sets the mark has not been seen.
pub fn started_at_login() -> Option<bool> {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent()?;
    // `msg_send!` here and below: objc2-foundation offers these two only together with the whole of Core
    // Services, which is a dependency for two calls.
    // SAFETY: `NSAppleEventDescriptor` answers `eventID` with an `AEEventID`, a four-letter code.
    let kind: u32 = unsafe { msg_send![&*event, eventID] };
    // SAFETY: `paramDescriptorForKeyword:` takes an `AEKeyword`, also a four-letter code, and answers with a
    // descriptor or nil.
    let property: Option<Retained<NSAppleEventDescriptor>> =
        unsafe { msg_send![&*event, paramDescriptorForKeyword: code(b"prdt")] };
    at_login_by(kind, property.map(|value| value.enumCodeValue()))
}

/// One line of the system's list of logins (`utmpx`).
struct Login<'a> {
    user: &'a [u8],
    line: &'a [u8],
    /// A person's login, not one that has ended or a note about the system.
    person: bool,
    at: SystemTime,
}

/// The letters of a field up to its first zero.
fn letters(field: &[libc::c_char]) -> Vec<u8> {
    let bytes = field.iter().map(|&c| c.to_ne_bytes()[0]);
    bytes.take_while(|&c| c != 0).collect()
}

/// When `user` last logged in at the Mac's screen, which the list calls the console. A shell or a remote login
/// is another line.
fn at_the_screen<'a>(
    logins: impl IntoIterator<Item = Login<'a>>,
    user: &[u8],
) -> Option<SystemTime> {
    logins
        .into_iter()
        .filter(|login| login.person && login.line == b"console" && login.user == user)
        .map(|login| login.at)
        .max()
}

/// How long ago this person logged in at the screen. None: the system's list does not say, or says a time still
/// to come. Call it on the main thread: the list is read with one reader for the whole process.
pub fn since_login() -> Option<Duration> {
    // SAFETY: `getuid` cannot fail. `getpwuid` gives nil or an entry that stays until the next such call on this
    // thread, and its name is copied before anything else is done.
    let user = unsafe {
        let entry = libc::getpwuid(libc::getuid());
        let name = (!entry.is_null()).then(|| (*entry).pw_name)?;
        std::ffi::CStr::from_ptr(name).to_bytes().to_vec()
    };
    let mut logins = Vec::new();
    // SAFETY: `getutxent` gives nil at the end, or an entry that stays until the next call, and each one is
    // copied before the next is asked for. Nothing else in this process reads the list.
    unsafe {
        libc::setutxent();
        while let Some(entry) = libc::getutxent().as_ref() {
            let seconds = u64::try_from(entry.ut_tv.tv_sec).unwrap_or(0);
            logins.push((
                letters(&entry.ut_user),
                letters(&entry.ut_line),
                entry.ut_type == libc::USER_PROCESS,
                UNIX_EPOCH + Duration::from_secs(seconds),
            ));
        }
        libc::endutxent();
    }
    let logins = logins.iter().map(|(user, line, person, at)| Login {
        user,
        line,
        person: *person,
        at: *at,
    });
    SystemTime::now()
        .duration_since(at_the_screen(logins, &user)?)
        .ok()
}

/// Held for as long as this is the one running copy.
pub struct Instance {
    _lock: File,
}

/// None: another copy holds the lock in `dir`. The lock goes away with the process, however it ends.
pub fn only_instance(dir: &Path) -> io::Result<Option<Instance>> {
    std::fs::create_dir_all(dir)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("instance.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Instance { _lock: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_mark_of_a_login_item_says_it_was_started_at_login() {
        let open = code(b"oapp");
        assert_eq!(at_login_by(open, Some(code(b"lgit"))), Some(true));
        assert_eq!(at_login_by(open, Some(code(b"svit"))), Some(false));
        // Opened from the Finder or with `open`, the event carries nothing.
        assert_eq!(at_login_by(open, None), Some(false));
        // Another event says nothing about the start.
        assert_eq!(at_login_by(code(b"odoc"), Some(code(b"lgit"))), None);
    }

    #[test]
    fn the_login_at_the_screen_is_this_persons_latest_one() {
        let at = |seconds: u64| UNIX_EPOCH + Duration::from_secs(seconds);
        let login = |user: &'static [u8], line: &'static [u8], person: bool, seconds| Login {
            user,
            line,
            person,
            at: at(seconds),
        };
        let list = || {
            [
                login(b"asha", b"console", true, 100),
                login(b"ravi", b"console", true, 900),
                login(b"asha", b"ttys000", true, 800),
                login(b"asha", b"console", false, 700),
                login(b"asha", b"console", true, 300),
            ]
        };
        assert_eq!(at_the_screen(list(), b"asha"), Some(at(300)));
        assert_eq!(at_the_screen(list(), b"ravi"), Some(at(900)));
        assert_eq!(at_the_screen(list(), b"nobody"), None);
        assert_eq!(at_the_screen([], b"asha"), None);
    }

    #[test]
    fn the_list_of_logins_can_be_read_on_this_mac() {
        // Whoever runs the tests may have no login at the screen (a machine that builds by itself).
        if let Some(since) = since_login() {
            assert!(
                since < Duration::from_secs(10 * 366 * 24 * 3600),
                "{since:?}"
            );
        }
    }

    #[test]
    fn a_second_copy_is_turned_away_until_the_first_is_gone() {
        let dir = std::env::temp_dir().join(format!("dhvani-instance-{}", std::process::id()));
        let first = only_instance(&dir).expect("lock");
        assert!(first.is_some());
        assert!(only_instance(&dir).expect("lock").is_none());
        drop(first);
        assert!(only_instance(&dir).expect("lock").is_some());
        std::fs::remove_dir_all(&dir).expect("cleaned up");
    }

    #[test]
    fn login_states_are_told_apart() {
        let of = login_item_of;
        assert_eq!(of(SMAppServiceStatus::Enabled, true), LoginItem::On);
        assert_eq!(
            of(SMAppServiceStatus::RequiresApproval, true),
            LoginItem::NeedsApproval
        );
        assert_eq!(of(SMAppServiceStatus::NotFound, true), LoginItem::Off);
        assert_eq!(
            of(SMAppServiceStatus::NotFound, false),
            LoginItem::Unavailable
        );
    }
}
