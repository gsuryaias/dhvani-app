//! A stand-in for every interface in [`crate::contracts`], for tests and the simulator. Each answers the way
//! its contract says, into one [`EventQueue`], without threads or real time. A test sets the public fields to
//! steer it, and reads them to see what was asked.

mod clock;
mod hotkeys;
mod inserter;
mod mic;
mod overlay;
mod permissions;
mod queue;
mod recognizer;
mod rig;
mod setup;

pub use clock::FakeClock;
pub use hotkeys::FakeHotkeys;
pub use inserter::{FakeInserter, FakePaste};
pub use mic::FakeMic;
pub use overlay::FakeOverlay;
pub use permissions::FakePermissions;
pub use queue::EventQueue;
pub use recognizer::{FakeRecognizer, transcript};
pub use rig::Rig;
pub use setup::FakeSetupWindow;
