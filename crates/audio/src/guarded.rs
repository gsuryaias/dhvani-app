//! The policy around a sound system that may hang: which device to use, when to stop trying one, and when to say
//! so. The system itself is behind [`Sound`], so all of it is tested with invented devices that never answer.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use dhvani_core::{MicChoice, MicError};

use crate::cpal_backend::Reports;
use crate::device::{Microphone, Transport, pick};
use crate::later::{self, Ledger, not_answering};
use crate::ring::Drain;
use crate::source::{Backend, Capture, Counters, Format, Rules};

/// How long finding the devices may take. It only reads properties, a millisecond or so, and the worker waits.
const LOOKUP_LIMIT: Duration = Duration::from_secs(1);

/// What lookups are counted as. No device has this id.
const LOOKUPS: &str = "";

/// A delay the system reports beyond this is not believed.
const MOST_DELAY: Duration = Duration::from_millis(500);

/// The calls into the system. Each may take seconds or never return.
pub(crate) trait Sound: Send + Sync + 'static {
    /// The microphones present, without their names.
    fn list(&self) -> Result<Vec<Microphone>, MicError>;

    /// Opens and starts one.
    fn open(&self, id: &str, reports: &Arc<Reports>) -> Result<Opened, MicError>;
}

/// A running stream.
pub(crate) struct Opened {
    pub format: Format,
    pub drain: Drain,
    /// Dropping it closes the microphone, which may take as long as opening.
    pub handle: Box<dyn Send>,
}

pub(crate) struct Guarded<S> {
    sound: Arc<S>,
    ledger: Ledger,
    /// The devices at the last lookup that answered.
    known: Vec<Microphone>,
    lookup_limit: Duration,
    /// How often something was reported as not answering.
    reports: u32,
}

impl<S: Sound> Guarded<S> {
    pub(crate) fn new(sound: S) -> Guarded<S> {
        Guarded {
            sound: Arc::new(sound),
            ledger: Ledger::default(),
            known: Vec::new(),
            lookup_limit: LOOKUP_LIMIT,
            reports: 0,
        }
    }

    /// The devices present, or None when the system does not answer in time.
    fn look(&mut self, now: Instant) -> Option<Result<Vec<Microphone>, MicError>> {
        let ticket = self.ledger.enter(LOOKUPS, now)?;
        let sound = self.sound.clone();
        let answer = later::run(ticket, move || sound.list()).ok()?;
        answer.recv_timeout(self.lookup_limit).ok()
    }

    fn report(&mut self, now: Instant) {
        if self.ledger.report(LOOKUPS, now) {
            self.reports += 1;
            tracing::warn!("looking for microphones gets no answer; using the ones seen before");
        }
        for mic in &self.known {
            if self.ledger.report(&mic.id, now) {
                self.reports += 1;
                // Neither name nor id: both can tell who the user is.
                tracing::warn!(
                    transport = mic.transport.label(),
                    "a microphone does not answer and is left alone until it does"
                );
            }
        }
    }
}

/// The id to open, or None when the list is empty.
///
/// `auto` takes what it always takes unless that one is unwell: its opening is stuck, or it has too many calls
/// unanswered. Then only another real microphone stands in. A virtual one or a phone would record silence or the
/// wrong room, so without a stand-in the unwell one is named again, and [`Backend::open`] refuses it if it has to.
/// A device the user chose is tried until it has too many calls unanswered. `current` is false when the list is an
/// old one, because the lookup got no answer: a device in it may be gone, so the built-in one is taken, which
/// cannot have been unplugged.
fn usable(
    known: &[Microphone],
    current: bool,
    choice: &MicChoice,
    stuck: impl Fn(&str) -> bool,
    full: impl Fn(&str) -> bool,
) -> Option<String> {
    let well = |mic: &Microphone| !stuck(&mic.id) && !full(&mic.id);
    if !current
        && let Some(built_in) = known
            .iter()
            .find(|mic| mic.transport == Transport::BuiltIn && well(mic))
    {
        return Some(built_in.id.clone());
    }
    if let MicChoice::Device(id) = choice
        && known
            .iter()
            .any(|mic| mic.id == *id && mic.transport != Transport::LidClosed)
        && !full(id)
    {
        return Some(id.clone());
    }
    let usual = pick(known, &MicChoice::Auto)?;
    if well(usual) {
        return Some(usual.id.clone());
    }
    let stand_ins: Vec<Microphone> = known
        .iter()
        .filter(|mic| {
            matches!(
                mic.transport,
                Transport::BuiltIn | Transport::Usb | Transport::Other
            ) && well(mic)
        })
        .cloned()
        .collect();
    let stand_in = pick(&stand_ins, &MicChoice::Auto).unwrap_or(usual);
    Some(stand_in.id.clone())
}

impl<S: Sound> Backend for Guarded<S> {
    fn resolve(&mut self, choice: &MicChoice, now: Instant) -> Result<String, MicError> {
        let answered = match self.look(now) {
            Some(list) => {
                self.known = list?;
                true
            }
            None => false,
        };
        self.report(now);
        if self.known.is_empty() {
            return Err(if answered {
                MicError::NoDevice
            } else {
                not_answering()
            });
        }
        let ledger = &self.ledger;
        usable(
            &self.known,
            answered,
            choice,
            |id| ledger.stuck(id, now),
            |id| ledger.full(id),
        )
        .ok_or(MicError::NoDevice)
    }

    fn open(&mut self, key: &str, now: Instant) -> Result<Box<dyn Capture>, MicError> {
        let ticket = self.ledger.enter(key, now).ok_or_else(not_answering)?;
        let reports = Arc::new(Reports::default());
        let (sound, ledger) = (self.sound.clone(), self.ledger.clone());
        let (id, shared) = (key.to_owned(), reports.clone());
        let opening = later::run(ticket, move || {
            sound.open(&id, &shared).map(|opened| Stream {
                format: opened.format,
                drain: opened.drain,
                handle: Some(opened.handle),
                ledger,
                key: id,
                seen: now,
            })
        })?;
        Ok(Box::new(GuardedCapture {
            opening: Some(opening),
            stream: None,
            failed: None,
            reports,
        }))
    }
}

/// An open stream, closed on a thread of its own that is counted against its device.
struct Stream {
    format: Format,
    drain: Drain,
    handle: Option<Box<dyn Send>>,
    ledger: Ledger,
    key: String,
    /// The last time it was read, which is when a close that hangs counts from.
    seen: Instant,
}

impl Drop for Stream {
    fn drop(&mut self) {
        let handle = self.handle.take();
        let ticket = self.ledger.closing(&self.key, self.seen);
        // Without a thread it is closed here, as the closure is dropped.
        let _ = thread::Builder::new()
            .name("dhvani-audio-close".into())
            .spawn(move || {
                drop(handle);
                drop(ticket);
            });
    }
}

struct GuardedCapture {
    /// Where the stream will arrive; None once it has, or has failed.
    opening: Option<Receiver<Result<Stream, MicError>>>,
    stream: Option<Stream>,
    failed: Option<MicError>,
    reports: Arc<Reports>,
}

impl GuardedCapture {
    /// Takes the stream if it has arrived. Never waits.
    fn poll(&mut self) {
        let Some(opening) = &self.opening else {
            return;
        };
        match opening.try_recv() {
            Ok(Ok(stream)) => self.stream = Some(stream),
            Ok(Err(error)) => self.failed = Some(error),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.failed = Some(MicError::Failed("the audio system failed".into()));
            }
        }
        self.opening = None;
    }
}

impl Capture for GuardedCapture {
    fn format(&mut self) -> Option<Format> {
        self.poll();
        self.stream.as_ref().map(|stream| stream.format)
    }

    fn delay(&self) -> Duration {
        Duration::from_micros(self.reports.delay_us.load(Ordering::Relaxed)).min(MOST_DELAY)
    }

    fn read(&mut self, now: Instant, into: &mut Vec<f32>) -> bool {
        if let Some(stream) = &mut self.stream {
            stream.seen = now;
            stream.drain.read(into);
        }
        false
    }

    fn trouble(&mut self) -> Option<MicError> {
        self.poll();
        self.failed.clone().or_else(|| self.reports.trouble())
    }

    fn counters(&self) -> Counters {
        Counters {
            lost_samples: self.stream.as_ref().map_or(0, |s| s.drain.lost()),
            glitches: self.reports.glitches.load(Ordering::Relaxed),
        }
    }

    fn rules(&self) -> Rules {
        Rules::MICROPHONE
    }
}

#[cfg(test)]
mod tests;
