use crate::{AppId, Permission, PermissionReport, Permissions};

/// Permissions as a test sets them.
#[derive(Default)]
pub struct FakePermissions {
    pub report: PermissionReport,
    pub asked: Vec<(Permission, Option<AppId>)>,
    pub opened: std::cell::RefCell<Vec<Permission>>,
}

impl FakePermissions {
    pub fn new() -> FakePermissions {
        FakePermissions::default()
    }
}

impl Permissions for FakePermissions {
    fn check(&self, _target: Option<&AppId>) -> PermissionReport {
        self.report
    }

    fn ask(&mut self, what: Permission, target: Option<&AppId>) {
        self.asked.push((what, target.cloned()));
    }

    fn open_settings(&self, what: Permission) {
        self.opened.borrow_mut().push(what);
    }
}
