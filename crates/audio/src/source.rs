//! Where sound comes from, behind a small trait: the real microphone, a WAV file, or a source a test invents.
//! The session logic in `recorder` sees nothing else of a device, so each kind of trouble can be staged.

use std::time::{Duration, Instant};

use dhvani_core::{MicChoice, MicError};

/// Opens captures. Called on the audio worker thread only.
///
/// The text of a [`MicError::Failed`] is printed and logged, so it must never hold a device's name or id: a name
/// such as "Somebody's AirPods" holds a person's name.
pub trait Backend: Send {
    /// Which device `choice` means at `now`, as a key. Two equal keys are one device, so a recording that starts
    /// while another is finishing shares its open stream. Looks things up only; opens nothing.
    fn resolve(&mut self, choice: &MicChoice, now: Instant) -> Result<String, MicError>;

    /// Opens and starts the device that `resolve` named. It returns at once: a device can take seconds to open, or
    /// never open, and [`Capture::format`] and [`Capture::trouble`] tell how it went.
    fn open(&mut self, key: &str, now: Instant) -> Result<Box<dyn Capture>, MicError>;
}

/// One open stream. Dropping it closes the device.
pub trait Capture {
    /// The device's rate and channels, or None while it is still being opened.
    fn format(&mut self) -> Option<Format>;

    /// How far behind the sound the samples arrive. The tail after a release is longer by this.
    fn delay(&self) -> Duration {
        Duration::ZERO
    }

    /// Appends the interleaved samples that arrived since the last call, in whole frames. True when there is more
    /// waiting and it wants to be called again.
    fn read(&mut self, now: Instant, into: &mut Vec<f32>) -> bool;

    /// A failure the stream has reported. It will deliver nothing more that can be relied on.
    fn trouble(&mut self) -> Option<MicError>;

    /// Counted since the stream was opened.
    fn counters(&self) -> Counters {
        Counters::default()
    }

    fn rules(&self) -> Rules;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    pub rate: u32,
    pub channels: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Samples that found the ring full and are gone.
    pub lost_samples: u64,
    /// Dropouts the system reported.
    pub glitches: u64,
}

/// What a kind of source can be expected to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    /// How much longer to record after `stop`, because people let go during the last syllable.
    pub tail: Duration,
    /// Give up when nothing at all has arrived for this long after opening.
    pub start_timeout: Option<Duration>,
    /// Give up when a stream that was running has delivered nothing for this long.
    pub stall_timeout: Option<Duration>,
    /// Headsets often send zeros first: the source counts as live at the first sound, or after this long.
    /// None: as soon as anything arrives.
    pub wait_for_sound: Option<Duration>,
    /// A real microphone never gives exact zeros for long, so a recording of them is a fault: muted or turned
    /// down, or, where the system hands out silence for a refusal (Windows), not allowed.
    pub zeros_mean_denied: bool,
}

impl Rules {
    /// A real microphone.
    pub const MICROPHONE: Rules = Rules {
        tail: Duration::from_millis(100),
        start_timeout: Some(Duration::from_secs(5)),
        stall_timeout: Some(Duration::from_secs(2)),
        wait_for_sound: Some(Duration::from_millis(300)),
        zeros_mean_denied: true,
    };
}
