//! The microphone and what happens to its sound: capture with cpal behind the [`dhvani_core::Mic`] interface,
//! device choice, conversion of any rate and channel count to 16 kHz mono, the level meter, and a stand-in
//! microphone that plays a WAV file. See the `audio-capture` skill.
//!
//! The audio callback never allocates, locks or logs.
//!
//! For the app: [`CaptureMic::real`] is the `Mic`, [`microphones`] is the list for the menu (opens nothing),
//! and [`pick`] says which of them a `MicChoice` means. Device names can hold a person's name, so show them and
//! never log them.

#![cfg_attr(not(test), warn(clippy::unwrap_used))]

mod convert;
#[cfg(target_os = "macos")]
mod coreaudio;
mod cpal_backend;
mod device;
mod guarded;
mod later;
mod meter;
mod mic;
mod recorder;
mod ring;
mod source;
mod wav;

pub use convert::{ConvertError, Converter, OUT_RATE, mix_to_mono, to_engine_format};
pub use device::{Microphone, Transport, microphones, pick};
pub use mic::CaptureMic;
pub use recorder::{ONLY_SILENCE, Stats};
pub use source::{Backend, Capture, Counters, Format, Rules};
pub use wav::{Pace, WavClip, WavError};
