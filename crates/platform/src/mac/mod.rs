//! The Mac side of Dhvani: the one hotkey, pasting, permissions, the pill, the setup window and the settings window.
//!
//! Everything here lives on the main thread and relies on its run loop.

mod art;
mod button;
mod draw;
pub mod extras;
mod guide_card;
pub mod held;
pub mod hotkey;
pub mod keys;
pub mod overlay;
pub mod paste;
pub mod permissions;
mod picture;
pub mod report;
mod scene;
pub mod settings;
pub mod setup;
// No window draws `sheet.rs`'s own box "Put back what I had copied" any more.
#[allow(dead_code)]
mod sheet;
pub mod signals;

pub use draw::Picture;
