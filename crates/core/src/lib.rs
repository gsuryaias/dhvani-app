//! The plain logic of Dhvani: the interfaces every part shares, the dictation state machine, the text rules,
//! the settings and fakes for tests. Nothing here calls the operating system, reads a clock or starts a thread.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

pub mod config;
pub mod contracts;
pub mod fakes;
pub mod machine;
pub mod settings_view;
pub mod text;

pub use contracts::*;
