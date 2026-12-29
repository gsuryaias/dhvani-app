//! TinyASR for Dhvani: which pack serves which language, getting the packs, and turning a recording into a
//! transcript. See the `tinyasr-engine` skill.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

pub mod catalog;
pub mod dictionary;
pub mod engine;
pub mod memory;
pub mod mixed;
pub mod panics;
pub mod store;
pub mod worker;

pub use catalog::Catalog;
pub use dictionary::NoEffect;
pub use engine::Engine;
pub use panics::quiet_panics;
pub use worker::{SpeechEvent, Worker};
