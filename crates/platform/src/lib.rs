//! Everything of Dhvani that touches the operating system: the hotkey, pasting, permissions, the pill, the setup
//! window and a few small things. Each module says which interface of [`dhvani_core`] it implements.
//!
//! `unsafe` is allowed here, in small functions, each with a `SAFETY:` comment naming the rule it relies on.
//!
//! `windows` also builds on other systems, so that its plain decisions (restore the clipboard now? is this a
//! release?) are tested on a Mac. Calls into Windows stay behind `cfg(windows)` inside it. Because it shares its
//! name with the `windows` crate, write `::windows::...` for the crate.

#[cfg(target_os = "macos")]
pub mod mac;
pub mod windows;

/// What stands in the way of talking now that [`dhvani_core::SetupState`] has no room for. The words are the
/// settings window's own, so that the guide never says ready while that window says why not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InTheWay {
    /// Why no microphone can hear: none is connected, or the lid is shut. None where it is refused.
    pub microphone: Option<String>,
    /// A chosen language that cannot be heard yet.
    pub language: Option<LanguageTrouble>,
}

/// A chosen language that cannot be heard yet.
#[derive(Clone, Debug, PartialEq)]
pub struct LanguageTrouble {
    pub words: String,
    /// The settings window's button for it, and what a press of it does in the guide.
    pub button: Option<(String, dhvani_core::SetupEvent)>,
    /// Another language serves, so what is said now would still be written.
    pub writes: bool,
    /// Where it would, and the key works: that window's line for it, "You can still talk: hold X."
    pub still: Option<String>,
}
