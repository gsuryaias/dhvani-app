use crate::{Overlay, OverlayState};

/// Remembers every pill it was asked to show.
#[derive(Default)]
pub struct FakeOverlay {
    pub shown: Vec<OverlayState>,
}

impl FakeOverlay {
    pub fn new() -> FakeOverlay {
        FakeOverlay::default()
    }

    pub fn current(&self) -> Option<&OverlayState> {
        self.shown.last()
    }
}

impl Overlay for FakeOverlay {
    fn show(&mut self, state: OverlayState) {
        self.shown.push(state);
    }
}
