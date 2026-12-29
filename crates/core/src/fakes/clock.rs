use std::time::{Duration, Instant};

/// Invented time. It reads the real clock once, for a starting point.
#[derive(Clone, Copy, Debug)]
pub struct FakeClock {
    start: Instant,
    now: Instant,
}

impl Default for FakeClock {
    fn default() -> FakeClock {
        let start = Instant::now();
        FakeClock { start, now: start }
    }
}

impl FakeClock {
    pub fn new() -> FakeClock {
        FakeClock::default()
    }

    pub fn now(&self) -> Instant {
        self.now
    }

    /// Since the start.
    pub fn elapsed(&self) -> Duration {
        self.now - self.start
    }

    /// Moves on, and says what time it is then.
    pub fn advance(&mut self, by: Duration) -> Instant {
        self.now += by;
        self.now
    }
}
