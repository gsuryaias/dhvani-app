//! Parts that somebody else keeps a hold of: the app owns one handle to a fake, and a test (or, in the test
//! build, the test socket) owns another. Never in the app people use.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dhvani_core::fakes::FakeSetupWindow;
use dhvani_core::settings_view::{SettingsState, SettingsWindow};
use dhvani_core::{
    AppId, HotkeyError, Hotkeys, Inserter, KeySpec, Mic, MicChoice, Overlay, OverlayState,
    Permission, PermissionReport, Permissions, SessionId, SetupState, SetupWindow, Spoken,
};
use dhvani_platform::InTheWay;

use crate::app::{GuideWindow, LoginItem, System};

pub struct Shared<T>(pub Rc<RefCell<T>>);

impl<T> Shared<T> {
    pub fn new(inner: T) -> Shared<T> {
        Shared(Rc::new(RefCell::new(inner)))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Shared<T> {
        Shared(self.0.clone())
    }
}

impl<T: Hotkeys> Hotkeys for Shared<T> {
    fn bind(&mut self, keys: &KeySpec) -> Result<(), HotkeyError> {
        self.0.borrow_mut().bind(keys)
    }

    fn listen_for_cancel(&mut self, on: bool) {
        self.0.borrow_mut().listen_for_cancel(on);
    }

    fn is_held(&self) -> Option<bool> {
        self.0.borrow().is_held()
    }
}

impl<T: Mic> Mic for Shared<T> {
    fn choose(&mut self, choice: &MicChoice) {
        self.0.borrow_mut().choose(choice);
    }

    fn start(&mut self, id: SessionId) {
        self.0.borrow_mut().start(id);
    }

    fn stop(&mut self, id: SessionId) {
        self.0.borrow_mut().stop(id);
    }

    fn cancel(&mut self, id: SessionId) {
        self.0.borrow_mut().cancel(id);
    }
}

impl<T: Inserter> Inserter for Shared<T> {
    fn insert(&mut self, id: SessionId, text: &Spoken) {
        self.0.borrow_mut().insert(id, text);
    }

    fn copy(&mut self, text: &Spoken) {
        self.0.borrow_mut().copy(text);
    }

    fn restore_clipboard(&mut self, on: bool) {
        self.0.borrow_mut().restore_clipboard(on);
    }

    fn finish(&mut self) {
        self.0.borrow_mut().finish();
    }
}

impl<T: Overlay> Overlay for Shared<T> {
    fn show(&mut self, state: OverlayState) {
        self.0.borrow_mut().show(state);
    }
}

impl<T: SetupWindow> SetupWindow for Shared<T> {
    fn open(&mut self, state: &SetupState) {
        self.0.borrow_mut().open(state);
    }

    fn update(&mut self, state: &SetupState) {
        self.0.borrow_mut().update(state);
    }

    fn close(&mut self) {
        self.0.borrow_mut().close();
    }

    fn is_front(&self) -> bool {
        self.0.borrow().is_front()
    }
}

impl<T: GuideWindow> GuideWindow for Shared<T> {
    fn in_the_way(&mut self, way: &InTheWay) {
        self.0.borrow_mut().in_the_way(way);
    }
}

/// The stand-in records states; what stands in the way is the platform's to draw.
impl GuideWindow for FakeSetupWindow {
    fn in_the_way(&mut self, _: &InTheWay) {}
}

impl<T: SettingsWindow> SettingsWindow for Shared<T> {
    fn open(&mut self, state: &SettingsState) {
        self.0.borrow_mut().open(state);
    }

    fn show_quietly(&mut self, state: &SettingsState) {
        self.0.borrow_mut().show_quietly(state);
    }

    fn update(&mut self, state: &SettingsState) {
        self.0.borrow_mut().update(state);
    }

    fn close(&mut self) {
        self.0.borrow_mut().close();
    }

    fn is_shown(&self) -> bool {
        self.0.borrow().is_shown()
    }

    fn is_front(&self) -> bool {
        self.0.borrow().is_front()
    }
}

impl<T: Permissions> Permissions for Shared<T> {
    fn check(&self, target: Option<&AppId>) -> PermissionReport {
        self.0.borrow().check(target)
    }

    fn ask(&mut self, what: Permission, target: Option<&AppId>) {
        self.0.borrow_mut().ask(what, target);
    }

    fn open_settings(&self, what: Permission) {
        self.0.borrow().open_settings(what);
    }
}

impl<T: System> System for Shared<T> {
    fn login_item(&self) -> LoginItem {
        self.0.borrow().login_item()
    }

    fn set_login_item(&mut self, on: bool) -> Result<(), String> {
        self.0.borrow_mut().set_login_item(on)
    }

    fn open_file(&mut self, path: &Path) {
        self.0.borrow_mut().open_file(path);
    }

    fn list_microphones(&mut self) {
        self.0.borrow_mut().list_microphones();
    }

    fn front_app(&self) -> Option<AppId> {
        self.0.borrow().front_app()
    }

    fn app_name(&self, app: &AppId) -> Option<String> {
        self.0.borrow().app_name(app)
    }

    fn allowed_apps(&self) -> Vec<String> {
        self.0.borrow().allowed_apps()
    }

    fn per_app_pasting(&self) -> bool {
        self.0.borrow().per_app_pasting()
    }

    fn started_at_login(&self) -> Option<bool> {
        self.0.borrow().started_at_login()
    }

    fn since_login(&self) -> Option<Duration> {
        self.0.borrow().since_login()
    }
}

/// A settings window that shows nothing: it keeps what it was last given.
#[derive(Default)]
pub struct FakeSettingsWindow {
    pub state: Option<SettingsState>,
    pub shown: bool,
    pub front: bool,
    /// How often it was asked to come forward.
    pub opened: usize,
    /// How often it was shown without taking the keyboard.
    pub shown_quietly: usize,
    /// How often the program closed it.
    pub closed: usize,
}

impl SettingsWindow for FakeSettingsWindow {
    fn open(&mut self, state: &SettingsState) {
        self.state = Some(state.clone());
        self.shown = true;
        self.front = true;
        self.opened += 1;
    }

    fn show_quietly(&mut self, state: &SettingsState) {
        self.state = Some(state.clone());
        self.shown = true;
        self.shown_quietly += 1;
    }

    fn update(&mut self, state: &SettingsState) {
        if self.shown {
            self.state = Some(state.clone());
        }
    }

    fn close(&mut self) {
        self.shown = false;
        self.front = false;
        self.closed += 1;
    }

    fn is_shown(&self) -> bool {
        self.shown
    }

    fn is_front(&self) -> bool {
        self.front
    }
}

/// The rest of the system, which changes nothing: it only remembers what it was asked.
pub struct FakeSystem {
    pub login: LoginItem,
    pub login_fails: bool,
    pub login_set: Vec<bool>,
    pub opened: Vec<PathBuf>,
    pub front: Option<AppId>,
    pub listed: usize,
    /// What `allowed_apps` answers.
    pub allowed: Vec<String>,
    /// What `per_app_pasting` answers.
    pub per_app: bool,
    /// What `started_at_login` answers. At login unless a test says otherwise, so that a start opens no window.
    pub at_login: Option<bool>,
    /// What `since_login` answers.
    pub since_login: Option<Duration>,
}

impl Default for FakeSystem {
    fn default() -> FakeSystem {
        FakeSystem {
            login: LoginItem::Off,
            login_fails: false,
            login_set: Vec::new(),
            opened: Vec::new(),
            front: None,
            listed: 0,
            allowed: Vec::new(),
            per_app: true,
            at_login: Some(true),
            since_login: None,
        }
    }
}

impl System for FakeSystem {
    fn login_item(&self) -> LoginItem {
        self.login
    }

    fn set_login_item(&mut self, on: bool) -> Result<(), String> {
        self.login_set.push(on);
        if self.login_fails {
            return Err("refused".into());
        }
        self.login = if on { LoginItem::On } else { LoginItem::Off };
        Ok(())
    }

    fn open_file(&mut self, path: &Path) {
        self.opened.push(path.to_owned());
    }

    fn list_microphones(&mut self) {
        self.listed += 1;
    }

    fn front_app(&self) -> Option<AppId> {
        self.front.clone()
    }

    fn app_name(&self, app: &AppId) -> Option<String> {
        Some(app.0.clone())
    }

    fn allowed_apps(&self) -> Vec<String> {
        self.allowed.clone()
    }

    fn per_app_pasting(&self) -> bool {
        self.per_app
    }

    fn started_at_login(&self) -> Option<bool> {
        self.at_login
    }

    fn since_login(&self) -> Option<Duration> {
        self.since_login
    }
}
