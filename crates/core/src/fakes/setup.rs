use crate::{SetupState, SetupWindow};

/// A setup window nobody sees. A test sends the user's choices as `Event::Setup` itself.
#[derive(Default)]
pub struct FakeSetupWindow {
    /// What it shows now, if it is open.
    pub state: Option<SetupState>,
    /// Set by `open`; a test may clear it to play another window coming to the front.
    pub front: bool,
}

impl FakeSetupWindow {
    pub fn new() -> FakeSetupWindow {
        FakeSetupWindow::default()
    }
}

impl SetupWindow for FakeSetupWindow {
    fn open(&mut self, state: &SetupState) {
        self.state = Some(state.clone());
        self.front = true;
    }

    fn update(&mut self, state: &SetupState) {
        if self.state.is_some() {
            self.state = Some(state.clone());
        }
    }

    fn close(&mut self) {
        self.state = None;
        self.front = false;
    }

    fn is_front(&self) -> bool {
        self.front
    }
}
