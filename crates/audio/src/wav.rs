//! A WAV file that plays as the microphone, for the end-to-end tests. Its sound goes through the same ring,
//! mixing and conversion as a real device's, in blocks of uneven size.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dhvani_core::{MicChoice, MicError};
use thiserror::Error;

use crate::ring::{Drain, Tap, ring};
use crate::source::{Backend, Capture, Counters, Format, Rules};

/// Frames per block, the sizes a real callback might use and one that is awkward.
const BLOCKS: [usize; 4] = [441, 480, 512, 1];

/// How fast the file plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Like a microphone: a second of sound takes a second, and silence follows the end of the file.
    RealTime,
    /// The whole file at once. `stop` delivers all of it, however soon it comes.
    Fast,
}

#[derive(Debug, Error)]
pub enum WavError {
    #[error("{file}: {what}")]
    Read { file: String, what: String },
    #[error("no WAV file was given")]
    None,
}

/// A decoded file: interleaved samples at its own rate and channel count.
pub struct WavClip {
    pub format: Format,
    pub samples: Vec<f32>,
}

impl WavClip {
    /// Reads any WAV file hound understands: any rate, channel count, 8 to 32 bits, integer or float.
    pub fn read(path: &Path) -> Result<WavClip, WavError> {
        let failed = |what: String| WavError::Read {
            file: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            what,
        };
        let mut reader = hound::WavReader::open(path).map_err(|e| failed(e.to_string()))?;
        let spec = reader.spec();
        let samples: Result<Vec<f32>, hound::Error> = match spec.sample_format {
            hound::SampleFormat::Float => reader.samples::<f32>().collect(),
            hound::SampleFormat::Int => {
                let full = (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
                reader
                    .samples::<i32>()
                    .map(|sample| sample.map(|s| s as f32 / full))
                    .collect()
            }
        };
        let samples = samples.map_err(|e| failed(e.to_string()))?;
        if spec.channels == 0 || samples.len() < usize::from(spec.channels) {
            return Err(failed("there is no sound in it".into()));
        }
        Ok(WavClip {
            format: Format {
                rate: spec.sample_rate,
                channels: spec.channels,
            },
            samples,
        })
    }

    fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.format.channels)
    }
}

pub(crate) struct WavBackend {
    clips: Vec<Arc<WavClip>>,
    pace: Pace,
    opened: usize,
}

impl WavBackend {
    pub(crate) fn load(files: &[PathBuf], pace: Pace) -> Result<WavBackend, WavError> {
        let clips = files
            .iter()
            .map(|path| WavClip::read(path).map(Arc::new))
            .collect::<Result<Vec<_>, _>>()?;
        if clips.is_empty() {
            return Err(WavError::None);
        }
        Ok(WavBackend {
            clips,
            pace,
            opened: 0,
        })
    }
}

impl Backend for WavBackend {
    /// A new key each time, so that every recording plays its file from the start. The n-th stream opened plays
    /// the n-th file, including one that is cancelled again, as the first half of a double-tap is.
    fn resolve(&mut self, _: &MicChoice, _: Instant) -> Result<String, MicError> {
        Ok(format!("wav-{}", self.opened))
    }

    fn open(&mut self, _: &str, now: Instant) -> Result<Box<dyn Capture>, MicError> {
        let clip = self.clips[self.opened.min(self.clips.len() - 1)].clone();
        self.opened += 1;
        let (tap, drain) = ring(clip.format.rate, clip.format.channels);
        Ok(Box::new(WavCapture {
            clip,
            pace: self.pace,
            started: now,
            at: 0,
            block: 0,
            tap,
            drain,
            scratch: Vec::new(),
        }))
    }
}

struct WavCapture {
    clip: Arc<WavClip>,
    pace: Pace,
    started: Instant,
    /// Frames played.
    at: usize,
    block: usize,
    tap: Tap,
    drain: Drain,
    scratch: Vec<f32>,
}

impl Capture for WavCapture {
    fn format(&mut self) -> Option<Format> {
        Some(self.clip.format)
    }

    /// At most a second per call, so that a long file does not sit in one buffer.
    fn read(&mut self, now: Instant, into: &mut Vec<f32>) -> bool {
        let rate = self.clip.format.rate;
        let channels = usize::from(self.clip.format.channels);
        let due = match self.pace {
            Pace::Fast => self.clip.frames(),
            Pace::RealTime => {
                let played = now.saturating_duration_since(self.started).as_secs_f64();
                (played * f64::from(rate)) as usize
            }
        };
        let end = due.min(self.at + rate as usize);
        while self.at < end {
            let frames = BLOCKS[self.block % BLOCKS.len()].min(end - self.at);
            self.block += 1;
            self.scratch.clear();
            let from = (self.at * channels).min(self.clip.samples.len());
            let to = ((self.at + frames) * channels).min(self.clip.samples.len());
            self.scratch.extend_from_slice(&self.clip.samples[from..to]);
            // Past the end of the file there is silence.
            self.scratch.resize(frames * channels, 0.0);
            self.tap.write(&self.scratch);
            self.drain.read(into);
            self.at += frames;
        }
        end < due
    }

    fn trouble(&mut self) -> Option<MicError> {
        None
    }

    fn counters(&self) -> Counters {
        Counters {
            lost_samples: self.drain.lost(),
            glitches: 0,
        }
    }

    fn rules(&self) -> Rules {
        let real = Rules::MICROPHONE;
        Rules {
            tail: match self.pace {
                Pace::RealTime => real.tail,
                Pace::Fast => Duration::ZERO,
            },
            start_timeout: None,
            stall_timeout: None,
            wait_for_sound: None,
            zeros_mean_denied: false,
        }
    }
}

#[cfg(test)]
mod tests;
