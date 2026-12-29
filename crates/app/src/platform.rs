//! The parts that differ between a Mac and Windows, built in one place. Everything else in the app is the same
//! on both.

use std::path::Path;
use std::time::Duration;

use dhvani_core::settings_view::SettingsWindow;
use dhvani_core::{AppId, HotkeyError, Hotkeys, Inserter, KeySpec, Overlay, Permissions};
use dhvani_platform::InTheWay;

use crate::app::{GuideWindow, LoginItem, Msg, System};
use crate::workers::Post;

/// What a system builds. The microphone, the speech thread and the downloads are the same everywhere.
pub struct PlatformParts {
    pub hotkeys: Box<dyn Hotkeys>,
    pub inserter: Box<dyn Inserter>,
    pub overlay: Box<dyn Overlay>,
    pub window: Box<dyn GuideWindow>,
    pub settings: Box<dyn SettingsWindow>,
    pub permissions: Box<dyn Permissions>,
    pub system: Box<dyn System>,
}

/// In place of the hotkey service when the system gives none: the app runs and says so.
struct NoHotkeys(HotkeyError);

impl Hotkeys for NoHotkeys {
    fn bind(&mut self, _: &KeySpec) -> Result<(), HotkeyError> {
        Err(self.0.clone())
    }

    fn listen_for_cancel(&mut self, _: bool) {}

    fn is_held(&self) -> Option<bool> {
        None
    }
}

/// The list of microphones can take a moment, so a thread of its own asks. Names are never logged.
fn list_microphones_on_a_thread(post: &Post) {
    let post = post.clone();
    let spawned = std::thread::Builder::new()
        .name("dhvani-devices".into())
        .spawn(move || match dhvani_audio::microphones() {
            Ok(found) => post(Msg::Microphones(found)),
            Err(error) => tracing::warn!("the microphones could not be listed: {error}"),
        });
    if let Err(error) = spawned {
        tracing::warn!("no thread: {error}");
    }
}

/// Starts a program and collects it when it ends, so that none lingers.
fn open_with(mut command: std::process::Command) {
    match command.spawn() {
        Ok(mut child) => {
            let _ = std::thread::Builder::new()
                .name("dhvani-open".into())
                .spawn(move || child.wait());
        }
        Err(error) => tracing::warn!("the file could not be opened: {error}"),
    }
}

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(target_os = "macos")]
mod mac {
    use std::any::Any;

    use dhvani_core::EventSender;
    use dhvani_platform::mac::{
        extras,
        hotkey::MacHotkeys,
        overlay::MacOverlay,
        paste::MacInserter,
        permissions::{self, MacPermissions},
        report,
        settings::MacSettingsWindow,
        setup::MacSetupWindow,
    };
    use objc2::MainThreadMarker;

    use super::*;

    impl GuideWindow for MacSetupWindow {
        fn in_the_way(&mut self, way: &InTheWay) {
            self.set_in_the_way(way);
        }
    }

    pub fn main_thread() -> anyhow::Result<MainThreadMarker> {
        MainThreadMarker::new().ok_or_else(|| anyhow::anyhow!("not on the main thread"))
    }

    pub fn hotkeys(mtm: MainThreadMarker, events: EventSender) -> Box<dyn Hotkeys> {
        match MacHotkeys::new(mtm, events) {
            Ok(hotkeys) => Box::new(hotkeys),
            Err(error) => {
                tracing::error!("no hotkeys: {error}");
                Box::new(NoHotkeys(error))
            }
        }
    }

    pub fn build(events: EventSender, post: Post) -> anyhow::Result<PlatformParts> {
        let mtm = main_thread()?;
        Ok(PlatformParts {
            hotkeys: hotkeys(mtm, events.clone()),
            inserter: Box::new(MacInserter::new(mtm, events.clone())),
            overlay: Box::new(MacOverlay::new(mtm)),
            window: {
                let window = MacSetupWindow::new(mtm, events);
                // Back from System Settings, the window is brought up to date.
                let post = post.clone();
                window.on_front(move || post(Msg::Look));
                Box::new(window)
            },
            settings: {
                let post = post.clone();
                Box::new(MacSettingsWindow::new(mtm, move |click| {
                    post(Msg::Settings(click));
                }))
            },
            permissions: Box::new(MacPermissions),
            system: Box::new(MacSystem { post }),
        })
    }

    /// Held for as long as this is the one copy. None: another is running.
    pub fn only_instance(support: &Path) -> anyhow::Result<Option<Box<dyn Any>>> {
        Ok(extras::only_instance(support)?.map(|held| Box::new(held) as Box<dyn Any>))
    }

    /// What this process is allowed to do, printed for `dhvani-cli doctor --app`, which starts the app to ask.
    pub fn print_report() {
        for line in report::lines() {
            println!("{line}");
        }
    }

    pub struct MacSystem {
        pub post: Post,
    }

    impl System for MacSystem {
        fn login_item(&self) -> LoginItem {
            match extras::login_item() {
                extras::LoginItem::On => LoginItem::On,
                extras::LoginItem::Off => LoginItem::Off,
                extras::LoginItem::NeedsApproval => LoginItem::NeedsApproval,
                extras::LoginItem::Unavailable => LoginItem::Unavailable,
            }
        }

        fn set_login_item(&mut self, on: bool) -> Result<(), String> {
            extras::set_login_item(on)
        }

        fn open_file(&mut self, path: &Path) {
            // -t: in the text editor, whatever program claims the ending.
            let mut command = std::process::Command::new("/usr/bin/open");
            command.arg("-t").arg(path);
            open_with(command);
        }

        fn list_microphones(&mut self) {
            list_microphones_on_a_thread(&self.post);
        }

        fn front_app(&self) -> Option<AppId> {
            let (app, pid) = extras::front_app()?;
            (u32::try_from(pid).ok() != Some(std::process::id())).then_some(app)
        }

        /// The name people know it by, asked of the running app. For one that has gone, the last part of the
        /// bundle id, which is the program's name for most apps.
        fn app_name(&self, app: &AppId) -> Option<String> {
            extras::app_name(app).or_else(|| app.0.rsplit('.').next().map(str::to_owned))
        }

        fn allowed_apps(&self) -> Vec<String> {
            permissions::allowed_apps()
        }

        fn per_app_pasting(&self) -> bool {
            let version = permissions::macos_version();
            (version.0, version.1) >= (27, 3)
        }

        fn started_at_login(&self) -> Option<bool> {
            extras::started_at_login()
        }

        fn since_login(&self) -> Option<Duration> {
            extras::since_login()
        }
    }
}

#[cfg(windows)]
pub use win::*;

#[cfg(windows)]
mod win {
    use std::any::Any;

    use dhvani_core::EventSender;
    use dhvani_core::settings_view::SettingsState;
    use dhvani_platform::windows::{
        extras, hotkey::WindowsHotkeys, overlay::WindowsOverlay, paste::WindowsInserter,
        permissions::WindowsPermissions, setup::WindowsSetup,
    };

    use super::*;

    /// Windows' window shows what the state says and no more; its menu says the rest.
    impl GuideWindow for WindowsSetup {
        fn in_the_way(&mut self, _: &InTheWay) {}
    }

    /// Call on the thread that runs the message loop.
    pub fn build(events: EventSender, post: Post) -> anyhow::Result<PlatformParts> {
        let hotkeys: Box<dyn Hotkeys> = match WindowsHotkeys::new(events.clone()) {
            Ok(hotkeys) => Box::new(hotkeys),
            Err(error) => {
                tracing::error!("no hotkeys: {error}");
                Box::new(NoHotkeys(error))
            }
        };
        Ok(PlatformParts {
            hotkeys,
            inserter: Box::new(WindowsInserter::new(events.clone())?),
            overlay: Box::new(WindowsOverlay::new()?),
            window: Box::new(WindowsSetup::new(events)?),
            settings: Box::new(NoSettingsWindow),
            permissions: Box::new(WindowsPermissions::new()),
            system: Box::new(WindowsSystem { post }),
        })
    }

    pub fn only_instance(_support: &Path) -> anyhow::Result<Option<Box<dyn Any>>> {
        Ok(extras::SingleInstance::acquire()?.map(|held| Box::new(held) as Box<dyn Any>))
    }

    pub fn print_report() {}

    /// Windows has no settings window: its menu holds the choices.
    struct NoSettingsWindow;

    impl SettingsWindow for NoSettingsWindow {
        fn open(&mut self, _: &SettingsState) {}
        fn show_quietly(&mut self, _: &SettingsState) {}
        fn update(&mut self, _: &SettingsState) {}
        fn close(&mut self) {}
        fn is_shown(&self) -> bool {
            false
        }
        fn is_front(&self) -> bool {
            false
        }
    }

    pub struct WindowsSystem {
        pub post: Post,
    }

    impl System for WindowsSystem {
        fn login_item(&self) -> LoginItem {
            match extras::launch_at_login() {
                extras::LoginState::On => LoginItem::On,
                extras::LoginState::Off => LoginItem::Off,
                extras::LoginState::BlockedByUser => LoginItem::NeedsApproval,
            }
        }

        fn set_login_item(&mut self, on: bool) -> Result<(), String> {
            extras::set_launch_at_login(on).map_err(|error| error.to_string())
        }

        fn open_file(&mut self, path: &Path) {
            let mut command = std::process::Command::new("notepad.exe");
            command.arg(path);
            open_with(command);
        }

        fn list_microphones(&mut self) {
            list_microphones_on_a_thread(&self.post);
        }

        fn front_app(&self) -> Option<AppId> {
            extras::front_app()
        }

        fn app_name(&self, app: &AppId) -> Option<String> {
            let file = app.0.rsplit(['/', '\\']).next()?;
            Some(file.trim_end_matches(".exe").to_owned())
        }

        /// Windows asks for no permission to paste, so it has no such list.
        fn allowed_apps(&self) -> Vec<String> {
            Vec::new()
        }

        fn per_app_pasting(&self) -> bool {
            false
        }

        fn started_at_login(&self) -> Option<bool> {
            None
        }

        /// Not asked: there is no settings window here yet to keep from opening.
        fn since_login(&self) -> Option<Duration> {
            None
        }
    }
}
