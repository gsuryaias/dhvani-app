//! Two languages in one dictation. [`dhvani_core::Mixing`] says which the user wants. See the
//! `mixed-language-speech` skill.
//!
//! - [`pauses`]: a language for each stretch of speech between pauses (`Mixing::ByPause`).
//! - [`words`]: English words inside a Telugu or Hindi sentence (`Mixing::WithinSentence`), with the English
//!   pack's output for the same audio as evidence, matched by [`sound`].
//! - [`decode`]: the two wired into [`crate::Engine`]. The other modules are plain functions.

use dhvani_core::Lang;

pub mod decode;
pub mod pauses;
pub mod sound;
pub mod words;

/// The languages whose English words are put back inside their own sentences under `Mixing::WithinSentence`.
/// The others are mixed by pause. A language goes on this list when it passes the pass mark of
/// `plan/04-mixed-language.md`; what each scored is in `plan/status/S5.md`.
pub const INSIDE_SENTENCES: &[Lang] = &[];
