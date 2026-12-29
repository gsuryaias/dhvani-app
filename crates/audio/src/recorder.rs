//! What happens to each recording, from `start` to its one `Heard` or `MicLost`. No thread and no clock: the
//! time is passed in and the source is behind a trait, so every way a recording can end is tested with invented
//! sound and invented times.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dhvani_core::{Event, EventSender, MicChoice, MicError, SessionId, Utterance};

use crate::convert::{Converter, OUT_RATE, mix_to_mono};
use crate::meter::Meter;
use crate::source::{Backend, Capture, Counters, Format, Rules};

/// The longest recording that is kept: the machine stops at 5 minutes, and a little more leaves its tail room.
pub(crate) const MAX_SAMPLES: usize = (5 * 60 + 10) * OUT_RATE as usize;

/// At most about 30 levels a second.
const LEVEL_EVERY: Duration = Duration::from_nanos(1_000_000_000 / 30);

/// How long a stream whose recording was cancelled stays open. A double-tap cancels one recording and starts the
/// next in two calls, and if the worker runs between them, closing and reopening would lose the first words.
const LINGER: Duration = Duration::from_millis(50);

/// A recording held this long on a device that never delivered anything is a failure worth telling, not a tap.
const HELD: Duration = Duration::from_secs(1);

/// A source that always says it has more is read this often per tick and no more.
const MOST_READS: u32 = 10_000;

/// What the audio worker can tell about the microphones it opened, for `dhvani-cli mic-check` and the logs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Rate and channels of the device opened last.
    pub format: Option<Format>,
    /// Since the microphone was made.
    pub counters: Counters,
}

struct Line {
    key: String,
    capture: Box<dyn Capture>,
    rules: Rules,
    /// Not known while the device is still being opened.
    format: Option<Format>,
    /// A stream that broke before any sound is opened once more.
    reopened: bool,
    /// The first tick after it was opened, from which the start timeout counts.
    opened: Option<Instant>,
    first: Option<Instant>,
    last: Option<Instant>,
    heard_sound: bool,
    live: bool,
    counted: Counters,
    sessions: Vec<Session>,
    /// The last recording on it was cancelled, so it closes a moment later unless another one starts.
    cancelled: bool,
    empty_since: Option<Instant>,
}

struct Session {
    id: SessionId,
    /// Made when the first samples arrive, because only then is the rate certain.
    converter: Option<Converter>,
    meter: Option<Meter>,
    started: Instant,
    frames: u64,
    /// Some sample since `start` was not exactly zero.
    sound: bool,
    told_live: bool,
    stop_at: Option<Instant>,
    next_level: Option<Instant>,
    lost_before: u64,
}

pub(crate) struct Recorder<B> {
    backend: B,
    events: EventSender,
    stats: Arc<Mutex<Stats>>,
    choice: MicChoice,
    lines: Vec<Line>,
    /// Every id that was started and has not ended or been cancelled.
    open: Vec<SessionId>,
    raw: Vec<f32>,
    mono: Vec<f32>,
}

/// What a session needs to know about its stream to end.
#[derive(Clone, Copy)]
struct Closing {
    rules: Rules,
    format: Option<Format>,
    counted: Counters,
    heard_anything: bool,
}

impl Closing {
    fn of(line: &Line) -> Closing {
        Closing {
            rules: line.rules,
            format: line.format,
            counted: line.counted,
            heard_anything: line.first.is_some(),
        }
    }
}

impl Line {
    /// A new stream for the same recordings, which start from nothing.
    fn restart(&mut self, capture: Box<dyn Capture>) {
        self.rules = capture.rules();
        self.capture = capture;
        self.reopened = true;
        self.format = None;
        self.opened = None;
        self.first = None;
        self.last = None;
        self.counted = Counters::default();
        for session in &mut self.sessions {
            session.converter = None;
            session.meter = None;
            session.frames = 0;
            session.lost_before = 0;
        }
    }
}

impl Session {
    fn take(&mut self, rate: u32, mono: &[f32]) -> Result<(), MicError> {
        let failed = |e: crate::convert::ConvertError| MicError::Failed(e.to_string());
        let converter = match &mut self.converter {
            Some(converter) => converter,
            none => none.insert(Converter::new(rate, MAX_SAMPLES).map_err(failed)?),
        };
        converter.push(mono).map_err(failed)?;
        self.meter
            .get_or_insert_with(|| Meter::new(rate))
            .push(mono);
        Ok(())
    }
}

/// What a recording of nothing but exact zeros fails with on a Mac. A terminal, which has no say in what macOS
/// hands it, looks for this to give its own advice.
pub const ONLY_SILENCE: &str = "only silence arrived";

/// The error for exact zeros. A Mac's app opens a microphone only when macOS says it may, so there the zeros are
/// a microphone that is muted or turned down to nothing. On Windows they are how a refusal looks.
fn silence() -> MicError {
    if cfg!(target_os = "macos") {
        MicError::Failed(ONLY_SILENCE.into())
    } else {
        MicError::Denied
    }
}

/// Whether a session ended because it was told to, or because the source failed.
enum End {
    Stopped,
    Lost(MicError),
}

impl<B: Backend> Recorder<B> {
    pub(crate) fn new(backend: B, events: EventSender, stats: Arc<Mutex<Stats>>) -> Recorder<B> {
        Recorder {
            backend,
            events,
            stats,
            choice: MicChoice::Auto,
            lines: Vec::new(),
            open: Vec::new(),
            raw: Vec::new(),
            mono: Vec::new(),
        }
    }

    /// Nothing is open, so nothing needs to be woken for.
    pub(crate) fn is_idle(&self) -> bool {
        self.lines.is_empty()
    }

    pub(crate) fn choose(&mut self, choice: MicChoice) {
        self.choice = choice;
    }

    pub(crate) fn start(&mut self, id: SessionId, now: Instant) {
        if self.open.contains(&id) {
            return;
        }
        self.open.push(id);
        // What is in the rings now was said before this press.
        self.pump(now);
        if let Err(error) = self.join(id, now) {
            self.open.retain(|&open| open != id);
            (self.events)(Event::MicLost(id, error, None));
        }
    }

    /// Puts `id` on the stream of the chosen device, opening it if it is not open already.
    fn join(&mut self, id: SessionId, now: Instant) -> Result<(), MicError> {
        let key = self.backend.resolve(&self.choice, now)?;
        let at = match self.lines.iter().position(|line| line.key == key) {
            Some(at) => at,
            None => {
                let capture = self.backend.open(&key, now)?;
                self.lines.push(Line {
                    key,
                    rules: capture.rules(),
                    capture,
                    format: None,
                    reopened: false,
                    opened: None,
                    first: None,
                    last: None,
                    heard_sound: false,
                    live: false,
                    counted: Counters::default(),
                    sessions: Vec::new(),
                    cancelled: false,
                    empty_since: None,
                });
                self.lines.len() - 1
            }
        };
        let line = &mut self.lines[at];
        line.cancelled = false;
        line.empty_since = None;
        // A stream that is already running has nothing to wait for.
        let told_live = line.live;
        line.sessions.push(Session {
            id,
            converter: None,
            meter: None,
            started: now,
            frames: 0,
            sound: false,
            told_live,
            stop_at: None,
            next_level: None,
            lost_before: line.capture.counters().lost_samples,
        });
        if told_live {
            (self.events)(Event::MicLive(id));
        }
        Ok(())
    }

    pub(crate) fn stop(&mut self, id: SessionId, now: Instant) {
        for line in &mut self.lines {
            if let Some(session) = line.sessions.iter_mut().find(|s| s.id == id) {
                // A second `stop` does not move the end.
                session
                    .stop_at
                    .get_or_insert(now + line.rules.tail + line.capture.delay());
            }
        }
    }

    /// The stream is closed shortly after, unless a `start` takes it over first.
    pub(crate) fn cancel(&mut self, id: SessionId) {
        for line in &mut self.lines {
            let before = line.sessions.len();
            line.sessions.retain(|session| session.id != id);
            line.cancelled |= before > 0 && line.sessions.is_empty();
        }
        self.open.retain(|&open| open != id);
    }

    /// Takes what arrived, ends what is due, and closes streams nobody records from.
    pub(crate) fn tick(&mut self, now: Instant) {
        self.pump(now);
        let mut done = Vec::new();
        for line in &mut self.lines {
            let mut at = 0;
            while at < line.sessions.len() {
                if line.sessions[at].stop_at.is_some_and(|due| now >= due) {
                    let session = line.sessions.remove(at);
                    done.push((session, End::Stopped, Closing::of(line)));
                } else {
                    at += 1;
                }
            }
        }
        for (session, how, line) in done {
            self.end(session, how, line, now);
        }
        self.lines.retain_mut(|line| {
            if !line.sessions.is_empty() {
                return true;
            }
            line.cancelled && now.duration_since(*line.empty_since.get_or_insert(now)) < LINGER
        });
    }

    /// Ends every recording with `error`, after the worker itself failed.
    pub(crate) fn abandon(&mut self, error: MicError) {
        self.lines.clear();
        for id in std::mem::take(&mut self.open) {
            (self.events)(Event::MicLost(id, error.clone(), None));
        }
    }

    /// Reads every stream, reports live and level, and ends what a failed stream was recording.
    fn pump(&mut self, now: Instant) {
        let mut failed = Vec::new();
        let mut at = 0;
        while at < self.lines.len() {
            let line = &mut self.lines[at];
            let opened = *line.opened.get_or_insert(now);
            let mut broken = None;
            if line.format.is_none() {
                line.format = line.capture.format();
                if let Some(format) = line.format {
                    self.stats
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .format = Some(format);
                }
            }
            let reads = if line.format.is_some() { MOST_READS } else { 0 };
            for _ in 0..reads {
                let Some(format) = line.format else { break };
                self.raw.clear();
                let more = line.capture.read(now, &mut self.raw);
                if !self.raw.is_empty() {
                    line.first.get_or_insert(now);
                    line.last = Some(now);
                    let sound = self.raw.iter().any(|&s| s != 0.0);
                    line.heard_sound |= sound;
                    self.mono.clear();
                    mix_to_mono(&self.raw, format.channels, &mut self.mono);
                    for session in &mut line.sessions {
                        session.sound |= sound;
                        session.frames += self.mono.len() as u64;
                        if let Err(error) = session.take(format.rate, &self.mono) {
                            broken = Some(error);
                        }
                    }
                }
                if !more {
                    break;
                }
            }

            let counters = line.capture.counters();
            let lost = counters.lost_samples - line.counted.lost_samples;
            let glitches = counters.glitches - line.counted.glitches;
            line.counted = counters;

            if !line.live
                && let Some(first) = line.first
                && (line.heard_sound
                    || line
                        .rules
                        .wait_for_sound
                        .is_none_or(|wait| now.duration_since(first) >= wait))
            {
                line.live = true;
            }
            if line.live {
                for session in &mut line.sessions {
                    if session.stop_at.is_some() {
                        continue;
                    }
                    if !session.told_live {
                        session.told_live = true;
                        (self.events)(Event::MicLive(session.id));
                    }
                    if session.next_level.is_none_or(|due| now >= due)
                        && let Some(level) = session.meter.as_mut().and_then(Meter::take)
                    {
                        (self.events)(Event::MicLevel(session.id, level));
                        let next = session.next_level.unwrap_or(now) + LEVEL_EVERY;
                        session.next_level = Some(next.max(now));
                    }
                }
            }

            let mut broken = broken.or_else(|| line.capture.trouble()).or_else(|| {
                let silent_for = now.duration_since(line.last.unwrap_or(opened));
                match line.last {
                    None => line
                        .rules
                        .start_timeout
                        .filter(|&t| silent_for >= t)
                        .map(|_| MicError::Failed("no sound arrived".into())),
                    Some(_) => line
                        .rules
                        .stall_timeout
                        .filter(|&t| silent_for >= t)
                        .map(|_| MicError::Failed("it stopped answering".into())),
                }
            });

            if lost > 0 || glitches > 0 {
                let mut stats = self.stats.lock().unwrap_or_else(PoisonError::into_inner);
                stats.counters.lost_samples += lost;
                stats.counters.glitches += glitches;
            }
            // Some headsets change their rate as they start, which ends the stream. Nothing has been said into it
            // yet, so it is opened again, once.
            if broken == Some(MicError::Disconnected)
                && !line.heard_sound
                && !line.reopened
                && line.sessions.iter().any(|s| s.stop_at.is_none())
                && let Ok(capture) = self.backend.open(&line.key, now)
            {
                line.restart(capture);
                broken = None;
            }
            match broken {
                Some(error) => {
                    let mut line = self.lines.remove(at);
                    let closing = Closing::of(&line);
                    for session in line.sessions.drain(..) {
                        // Released already: the recording is complete, so it is not a lost one. Unless nothing
                        // ever arrived, and then the reason is worth telling.
                        let how = match session.stop_at {
                            Some(_) if closing.heard_anything => End::Stopped,
                            _ => End::Lost(error.clone()),
                        };
                        failed.push((session, how, closing));
                    }
                }
                None => at += 1,
            }
        }
        for (session, how, line) in failed {
            self.end(session, how, line, now);
        }
    }

    /// Sends the one `Heard` or `MicLost` of a session.
    fn end(&mut self, session: Session, how: End, line: Closing, now: Instant) {
        let Closing {
            rules,
            format,
            counted,
            heard_anything,
        } = line;
        let Session {
            id,
            converter,
            started,
            frames,
            sound,
            lost_before,
            stop_at,
            ..
        } = session;
        let lost = counted.lost_samples.saturating_sub(lost_before);
        if lost > 0 {
            tracing::warn!(samples = lost, "the recording has gaps: samples were lost");
        }
        if converter.as_ref().is_some_and(|c| c.dropped() > 0) {
            tracing::warn!("the recording reached the longest length and the rest was left out");
        }
        // Exact zeros are what a microphone gives that is muted, or not allowed. A quarter of a second of them is
        // needed, because a headset may send a few while it starts, and quiet speech is never exactly zero.
        let silenced = rules.zeros_mean_denied && !sound;
        let only_zeros =
            silenced && format.is_some_and(|format| frames >= u64::from(format.rate) / 4);
        // Held for a while on a device that never delivered anything: it did not start.
        let never_started = !heard_anything
            && rules.start_timeout.is_some()
            && stop_at.is_some_and(|_| now.duration_since(started) >= HELD);
        let pcm = converter.map_or_else(|| Ok(Vec::new()), Converter::finish);
        let event = match (how, pcm) {
            (End::Stopped, _) if never_started => {
                Event::MicLost(id, MicError::Failed("no sound arrived".into()), None)
            }
            (End::Stopped, _) if only_zeros => Event::MicLost(id, silence(), None),
            (End::Stopped, Ok(pcm)) => Event::Heard(Utterance {
                id,
                pcm: pcm.into(),
            }),
            (End::Stopped, Err(e)) => Event::MicLost(id, MicError::Failed(e.to_string()), None),
            (End::Lost(error), pcm) => {
                let caught = pcm
                    .ok()
                    .filter(|pcm| !pcm.is_empty() && !silenced)
                    .map(|pcm| Utterance {
                        id,
                        pcm: pcm.into(),
                    });
                Event::MicLost(id, error, caught)
            }
        };
        (self.events)(event);
        // Only now: should anything above fail, `abandon` still ends this one.
        self.open.retain(|&open| open != id);
    }
}

#[cfg(test)]
mod tests;
