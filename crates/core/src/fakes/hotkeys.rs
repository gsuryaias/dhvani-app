use std::time::Instant;

use crate::{Event, EventSender, HotkeyError, Hotkeys, KeySpec};

/// A keyboard and the system's hotkey service.
pub struct FakeHotkeys {
    events: EventSender,
    /// What `is_held` answers. `press` and `release` keep it up to date; set it to None for a system that
    /// does not say, or leave it true after a `lose_release` to keep answering "held".
    pub held: Option<bool>,
    pub bound: Option<KeySpec>,
    pub listening_for_cancel: bool,
    /// When set, `bind` fails with it.
    pub refuse: Option<HotkeyError>,
}

impl FakeHotkeys {
    pub fn new(events: EventSender) -> FakeHotkeys {
        FakeHotkeys {
            events,
            held: Some(false),
            bound: None,
            listening_for_cancel: false,
            refuse: None,
        }
    }

    pub fn press(&mut self) {
        self.set_held(true);
        (self.events)(Event::KeyDown {
            release_visible: true,
        });
    }

    pub fn release(&mut self) {
        self.set_held(false);
        (self.events)(Event::KeyUp);
    }

    /// The keys go up and no event says so (sleep, lock screen).
    pub fn lose_release(&mut self) {
        self.set_held(false);
    }

    /// Another key goes down. `since`: it went down after that; None: surely after the hotkey's last press.
    pub fn typed(&self, since: Option<Instant>) {
        (self.events)(Event::Typed { since });
    }

    /// Esc. It arrives only while the app asked for it.
    pub fn esc(&self) {
        if self.listening_for_cancel {
            (self.events)(Event::Cancel);
        }
    }

    fn set_held(&mut self, held: bool) {
        if self.held.is_some() {
            self.held = Some(held);
        }
    }
}

impl Hotkeys for FakeHotkeys {
    fn bind(&mut self, keys: &KeySpec) -> Result<(), HotkeyError> {
        if let Some(error) = &self.refuse {
            return Err(error.clone());
        }
        self.bound = Some(*keys);
        Ok(())
    }

    fn listen_for_cancel(&mut self, on: bool) {
        self.listening_for_cancel = on;
    }

    fn is_held(&self) -> Option<bool> {
        self.held
    }
}
