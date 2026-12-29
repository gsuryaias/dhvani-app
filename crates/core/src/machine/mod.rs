//! The dictation state machine. It decides everything and does nothing: it gets an event and the time, and
//! returns effects. The walks it follows are at the top of [`crate::contracts`], and the rules in
//! plan/03-architecture.md.
//!
//! Recording and writing are separate. At most one recording runs. Stopped dictations queue up in the order they
//! were spoken, and only the front of the queue can go to the inserter. Every state that waits for somebody has a
//! deadline, so a part that never answers cannot leave the machine busy.
//!
//! What the app does with it: carry out the effects in the order given, and send [`Event::Wake`] once
//! [`Machine::wake_at`] has passed. Every call first does whatever was due by `now`, so it does not matter whether
//! a `Wake` comes late, or after the event it was meant to come before. An answer that arrives after its deadline
//! is too late. `StopMic` or `CancelMic` may name a recording that has just ended by itself.

mod downloads;
mod pill;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use self::downloads::Downloads;
use self::pill::{Message, Pill};
use crate::text;
use crate::{
    AsrError, Effect, Event, Inserted, Lang, MicError, OldClipboard, OverlayState, Problem, Reason,
    SessionId, Settings, SpeechOptions, Spoken, Transcript, Utterance,
};

/// A press shorter than this is a tap.
pub const TAP: Duration = Duration::from_millis(300);
/// From a tap's release to the next press, at most, for the two to count as a double-tap.
pub const DOUBLE_TAP: Duration = Duration::from_millis(400);
/// How often the real key is checked while it counts as held.
pub const KEY_CHECK: Duration = Duration::from_millis(250);
/// How long a key that records nothing may hold texts back when nobody can say whether it is still down.
pub const UNSEEN_RELEASE: Duration = Duration::from_secs(5);
/// Every recording ends after this, and a held key stops counting as held.
pub const LIMIT: Duration = Duration::from_secs(300);
/// How long before the limit the pill says so.
pub const WARN_BEFORE: Duration = Duration::from_secs(30);
/// Another key typed within this long after the press means the hotkey was part of typing. Older, the press stands:
/// words are worth more than a key hit by accident.
pub const TYPING_END: Duration = Duration::from_millis(1500);
/// A recording that typing ended says so if the key is still down this long after: somebody may be speaking to
/// nothing.
pub const SAY_CANCELLED: Duration = Duration::from_secs(1);
/// A hold shorter than this that had no words says nothing: a letter typed with the key ends like that.
pub const SHORT_HOLD: Duration = Duration::from_millis(600);
/// For the microphone to say anything after `StartMic`.
pub const MIC_START_TIMEOUT: Duration = Duration::from_secs(5);
/// For the recording to arrive after `StopMic`.
pub const MIC_STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// For the recogniser to answer, plus half the length of all the audio waiting for it.
pub const RECOGNIZE_TIMEOUT: Duration = Duration::from_secs(30);
/// For the inserter to say anything about a text, counted from the last thing it said.
pub const INSERT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a quit waits for dictations that are stopped and not yet written. Enough for the longest one: two
/// minutes of Telugu take about 4 s (measured), and a recording ends after five.
pub const QUIT_WAIT: Duration = Duration::from_secs(15);
/// A dictation that starts this soon after the last one ended may be the same sentence going on.
pub const CONTINUES_WITHIN: Duration = Duration::from_secs(10);
/// How many texts "Copy last text" can reach.
pub const HISTORY: usize = 10;

/// The one recording.
#[derive(Clone, Copy, Debug)]
struct Recording {
    id: SessionId,
    /// The press that started it.
    started: Instant,
    mode: Mode,
    /// Sound has arrived.
    live: bool,
    level: f32,
    /// The pill said that the limit is near.
    warned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The key is down. Let go within [`TAP`] it is a tap.
    Held,
    /// The second press of a double-tap is down. Let go within [`TAP`] it starts hands-free.
    Second {
        /// The first press of the two.
        first: Instant,
        /// The latest `since` of a key typed, which may have been typed before this press.
        typed: Option<Instant>,
    },
    /// A tap, waiting for a second press until then.
    Tapped { until: Instant },
    /// `double`: for one a double-tap started, its first press and second release. A key typed between the two
    /// means they were part of typing.
    HandsFree { double: Option<(Instant, Instant)> },
}

/// The hotkey, while it counts as down.
#[derive(Debug)]
struct Held {
    since: Instant,
    next_check: Instant,
    /// A `CheckKey` is out and not answered.
    asked: bool,
    /// "No" answers in a row.
    misses: u8,
    /// Typing ended this press's recording: if the key is still down then, the pill says so.
    tell: Option<Instant>,
}

/// A stopped dictation that has not gone to the inserter.
#[derive(Debug)]
struct Job {
    id: SessionId,
    started: Instant,
    stopped: Instant,
    /// The key was held down to speak it, rather than hands-free.
    hold: bool,
    state: JobState,
}

#[derive(Debug)]
enum JobState {
    /// `StopMic` was sent.
    Audio {
        until: Instant,
    },
    Recognizing {
        until: Instant,
        audio: Duration,
    },
    /// Waiting for the ones before it, or for the key to be let go.
    Ready(Ready),
}

#[derive(Debug)]
struct Ready {
    text: Spoken,
    languages: Vec<Lang>,
    /// Of its first and of its last stretch.
    first: Lang,
    last: Lang,
}

/// Handed to the inserter, without a final outcome yet.
#[derive(Debug)]
struct Inserting {
    id: SessionId,
    languages: Vec<Lang>,
    until: Instant,
    /// The app in front has read it.
    read: bool,
    /// The user is being told to paste by hand.
    waiting: bool,
}

/// The last text that went to the inserter, as far as the next one needs it.
#[derive(Debug)]
struct Previous {
    id: SessionId,
    stopped: Instant,
    /// English that stops in the middle of a sentence.
    open: bool,
}

/// The state of dictation. Make one, give it every [`Event`], and carry out what it returns.
#[derive(Debug)]
pub struct Machine {
    settings: Settings,
    next_id: SessionId,
    recording: Option<Recording>,
    held: Option<Held>,
    /// In the order spoken.
    jobs: VecDeque<Job>,
    inserting: Vec<Inserting>,
    pill: Pill,
    downloads: Downloads,
    last_lang: Option<Lang>,
    history: VecDeque<Spoken>,
    previous: Option<Previous>,
    /// The length of the last recording that was stopped, for the "writing" pill.
    last_length: Duration,
    /// Esc is being listened for.
    esc: bool,
    /// Set by `Quit`: when to stop waiting for what is still being written.
    leaving: Option<Instant>,
    /// `FinishInserting` has been returned: there is nothing more.
    done: bool,
}

impl Machine {
    pub fn new(settings: Settings) -> Machine {
        Machine {
            settings,
            next_id: 1,
            recording: None,
            held: None,
            jobs: VecDeque::new(),
            inserting: Vec::new(),
            pill: Pill::default(),
            downloads: Downloads::default(),
            last_lang: None,
            history: VecDeque::new(),
            previous: None,
            last_length: Duration::ZERO,
            esc: false,
            leaving: None,
            done: false,
        }
    }

    /// What `event`, arriving at `now`, leads to. `now` never goes backwards. After `FinishInserting` there is
    /// nothing more.
    pub fn on(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        let mut out = Vec::new();
        if self.done {
            return out;
        }
        self.expire(now, &mut out);
        let mut meter = false;
        // From `Quit` on the key means nothing. What is already stopped is still heard and written.
        let ignored = self.leaving.is_some()
            && matches!(
                event,
                Event::KeyDown { .. }
                    | Event::KeyUp
                    | Event::Typed { .. }
                    | Event::Cancel
                    | Event::KeyHeld(_)
                    | Event::Quit
            );
        match event {
            _ if ignored => {}
            Event::KeyDown { release_visible } => self.key_down(release_visible, now, &mut out),
            Event::KeyUp => self.release(now, &mut out),
            Event::Typed { since } => self.typed(since, now, &mut out),
            Event::Cancel => self.cancel(now, &mut out),
            Event::Quit => self.quit(now, &mut out),
            Event::Wake => self.check_key(now, &mut out),
            Event::KeyHeld(answer) => self.key_answer(answer, now, &mut out),
            Event::MicLive(id) => {
                self.sound(id, None);
            }
            Event::MicLevel(id, level) => meter = self.sound(id, Some(level)),
            Event::Heard(audio) => self.heard(audio, now, &mut out),
            Event::MicLost(id, error, audio) => self.mic_lost(id, &error, audio, now, &mut out),
            Event::Transcribed(id, result) => self.transcribed(id, result, now),
            Event::Inserted(id, outcome) => self.inserted(id, &outcome, now),
            Event::Download(state) => {
                self.downloads.update(state);
                let downloads = &self.downloads;
                self.pill.update_download(|lang| {
                    (!downloads.usable(lang)).then(|| downloads.why_not(lang))
                });
            }
            // A change of hotkey needs nothing here: `Hotkeys::bind` sends the old key's `KeyUp` first.
            Event::Settings(settings) => self.settings = settings,
            // The setup window is the app's business; what it changes arrives as `Settings`.
            Event::Setup(_) => {}
        }
        self.insert_ready(now, &mut out);
        match self.leaving {
            Some(until) if self.jobs.is_empty() || now >= until => self.leave(now, &mut out),
            _ => self.redraw(now, meter, &mut out),
        }
        out
    }

    /// When to send [`Event::Wake`]. None while idle, so an idle app has no timer.
    pub fn wake_at(&self) -> Option<Instant> {
        if self.done {
            return None;
        }
        let jobs = self.jobs.iter().filter_map(Job::deadline);
        if let Some(until) = self.leaving {
            return jobs.chain([until]).min();
        }
        let key = self
            .held
            .iter()
            .flat_map(|held| [Some(held.next_check), Some(held.since + LIMIT), held.tell])
            .flatten();
        let recording = self.recording.iter().flat_map(Recording::deadlines);
        let inserting = self.inserting.iter().map(|entry| entry.until);
        key.chain(recording)
            .chain(jobs)
            .chain(inserting)
            .chain(self.pill.expires_at())
            .min()
    }

    /// The last [`HISTORY`] texts that went to the inserter, newest first, for "Copy last text". They are kept in
    /// memory only.
    pub fn history(&self) -> impl ExactSizeIterator<Item = &Spoken> {
        self.history.iter()
    }

    pub fn last_text(&self) -> Option<&Spoken> {
        self.history.front()
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    // -----------------------------------------------------------------------------------------------------------
    // The key
    // -----------------------------------------------------------------------------------------------------------

    fn key_down(&mut self, release_visible: bool, now: Instant, out: &mut Vec<Effect>) {
        // A press while the key still counts as held: its release was lost.
        self.release(now, out);
        self.held = release_visible.then(|| Held {
            since: now,
            next_check: now + KEY_CHECK,
            asked: false,
            misses: 0,
            tell: None,
        });
        // When the release will never be seen, this press starts hands-free and the next one finishes.
        let fresh = if release_visible {
            Mode::Held
        } else {
            Mode::HandsFree { double: None }
        };
        match self
            .recording
            .map(|recording| (recording.mode, recording.started))
        {
            None => self.start(fresh, now, out),
            Some((Mode::HandsFree { .. }, _)) => self.finish(now, out),
            Some((Mode::Tapped { .. }, first)) => {
                // The second press of a double-tap. The dictation is the recording that starts now.
                self.cancel_mic(out);
                let mode = if release_visible {
                    Mode::Second { first, typed: None }
                } else {
                    Mode::HandsFree { double: None }
                };
                self.start(mode, now, out);
            }
            // Cannot be: a key that recording waits for counts as held, and was released above.
            Some((Mode::Held | Mode::Second { .. }, _)) => {
                self.finish(now, out);
                self.start(fresh, now, out);
            }
        }
    }

    /// The key counts as up from now: it was let go, or its release was lost.
    fn release(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let Some(held) = self.held.take() else {
            return;
        };
        let Some(mode) = self.recording.map(|recording| recording.mode) else {
            return;
        };
        let tap = now.saturating_duration_since(held.since) < TAP;
        let next = match mode {
            Mode::Held if tap => Mode::Tapped {
                until: now + DOUBLE_TAP,
            },
            // A key was typed between the first press and this release: the two taps were part of typing.
            Mode::Second {
                first,
                typed: Some(typed),
            } if tap && typed >= first => return self.drop_recording(now, out),
            Mode::Second { first, .. } if tap => Mode::HandsFree {
                double: Some((first, now)),
            },
            Mode::Held | Mode::Second { .. } => return self.finish(now, out),
            Mode::HandsFree { .. } | Mode::Tapped { .. } => return,
        };
        if let Some(recording) = self.recording.as_mut() {
            recording.mode = next;
        }
    }

    /// Another key went down after `since`; None: surely after the hotkey's last press. Nobody knows which key, and
    /// `since` can lie before the press, so what is unsure does nothing: nobody's words are to be lost.
    fn typed(&mut self, since: Option<Instant>, now: Instant, out: &mut Vec<Effect>) {
        let Some(recording) = self.recording else {
            return;
        };
        let after = |press: Instant| since.is_none_or(|since| since >= press);
        match recording.mode {
            Mode::Held if after(recording.started) => self.typing_ends(recording.started, now, out),
            Mode::Second { .. } if after(recording.started) => {
                self.typing_ends(recording.started, now, out);
            }
            // It was typed before the second press, or nobody can say. Kept: whether that press is a tap, and so
            // whether hands-free starts, is not known yet.
            Mode::Second { first, typed } => {
                if let Some(recording) = self.recording.as_mut() {
                    recording.mode = Mode::Second {
                        first,
                        typed: typed.max(since),
                    };
                }
            }
            Mode::Tapped { .. } if after(recording.started) => self.drop_recording(now, out),
            // Between the two presses of the double-tap. Somebody may be speaking by now, so it says so.
            Mode::HandsFree {
                double: Some((first, second)),
            } if since.is_some_and(|since| since >= first && since < second) => {
                self.cancel(now, out)
            }
            Mode::Held | Mode::Tapped { .. } | Mode::HandsFree { .. } => {}
        }
    }

    /// The key is still down and another was typed: a press that young was part of typing, so its recording is
    /// thrown away without a word. The key still counts as held, or an earlier text would be pasted while it is
    /// down.
    fn typing_ends(&mut self, pressed: Instant, now: Instant, out: &mut Vec<Effect>) {
        if now.saturating_duration_since(pressed) > TYPING_END {
            return;
        }
        self.drop_recording(now, out);
        if let Some(held) = self.held.as_mut() {
            held.tell = Some(now + SAY_CANCELLED);
        }
    }

    fn check_key(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if let Some(held) = self.held.as_mut()
            && now >= held.next_check
        {
            held.next_check = now + KEY_CHECK;
            held.asked = true;
            out.push(Effect::CheckKey);
        }
    }

    fn key_answer(&mut self, answer: Option<bool>, now: Instant, out: &mut Vec<Effect>) {
        // A stray or repeated answer must not count twice.
        let Some(held) = self.held.as_mut().filter(|held| held.asked) else {
            return;
        };
        held.asked = false;
        held.misses = if answer == Some(false) {
            held.misses.saturating_add(1)
        } else {
            0
        };
        let waited = now >= held.since + UNSEEN_RELEASE;
        let records = matches!(
            self.recording.map(|recording| recording.mode),
            Some(Mode::Held | Mode::Second { .. })
        );
        if held.misses >= 2 {
            self.release(now, out);
        } else if answer.is_none() && waited && !records {
            // Nothing is being recorded for this press, so nothing but typing waits for its release. The
            // inserter has its own guard against keys that are still down.
            self.held = None;
        }
    }

    // -----------------------------------------------------------------------------------------------------------
    // Recording
    // -----------------------------------------------------------------------------------------------------------

    fn start(&mut self, mode: Mode, now: Instant, out: &mut Vec<Effect>) {
        if let Some(why) = self.cannot_hear() {
            self.listen_for_esc(false, out);
            // A second press may have just closed the first recording.
            self.pill.recording_ends(now);
            self.warn(why, now);
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.pill.recording_starts();
        self.recording = Some(Recording {
            id,
            started: now,
            mode,
            live: false,
            level: 0.0,
            warned: false,
        });
        out.push(Effect::StartMic(id));
        self.listen_for_esc(true, out);
    }

    /// Ends the recording and asks for its audio.
    fn finish(&mut self, now: Instant, out: &mut Vec<Effect>) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        out.push(Effect::StopMic(recording.id));
        self.listen_for_esc(false, out);
        self.queue(recording, now);
        self.pill.recording_ends(now);
    }

    fn queue(&mut self, recording: Recording, now: Instant) {
        self.last_length = now.saturating_duration_since(recording.started);
        self.jobs.push_back(Job {
            id: recording.id,
            started: recording.started,
            stopped: now,
            hold: matches!(recording.mode, Mode::Held | Mode::Second { .. }),
            state: JobState::Audio {
                until: now + MIC_STOP_TIMEOUT,
            },
        });
    }

    /// Closes the microphone and forgets the recording. Says nothing about Esc or the pill.
    fn cancel_mic(&mut self, out: &mut Vec<Effect>) {
        if let Some(recording) = self.recording.take() {
            out.push(Effect::CancelMic(recording.id));
        }
    }

    fn drop_recording(&mut self, now: Instant, out: &mut Vec<Effect>) {
        self.cancel_mic(out);
        self.listen_for_esc(false, out);
        self.pill.recording_ends(now);
    }

    fn cancel(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if self.recording.is_none() {
            return;
        }
        self.cancel_mic(out);
        self.listen_for_esc(false, out);
        self.inform(OverlayState::Cancelled, now);
        self.pill.recording_ends(now);
    }

    fn listen_for_esc(&mut self, on: bool, out: &mut Vec<Effect>) {
        if self.esc != on {
            self.esc = on;
            out.push(Effect::ListenForCancel(on));
        }
    }

    /// Sound, and maybe how loud, for `id`. True when the level meter moved.
    fn sound(&mut self, id: SessionId, level: Option<f32>) -> bool {
        let Some(recording) = self.recording.as_mut().filter(|r| r.id == id) else {
            return false;
        };
        recording.live = true;
        if let Some(level) = level {
            recording.level = if level.is_finite() {
                level.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
        level.is_some()
    }

    fn mic_lost(
        &mut self,
        id: SessionId,
        error: &MicError,
        audio: Option<Utterance>,
        now: Instant,
        out: &mut Vec<Effect>,
    ) {
        let caught = audio.filter(|audio| audio.id == id && !audio.pcm.is_empty());
        let said = match error {
            MicError::Denied => OverlayState::MicDenied,
            MicError::NoDevice => OverlayState::Problem(Problem::NoMicrophone),
            MicError::Disconnected => OverlayState::MicLost,
            MicError::Failed(_) => OverlayState::Problem(Problem::MicFailed),
        };
        if let Some(recording) = self.recording.filter(|r| r.id == id) {
            self.recording = None;
            self.listen_for_esc(false, out);
            self.pill.recording_ends(now);
            self.warn(said, now);
            // A tap was going to be dropped anyway.
            if !matches!(recording.mode, Mode::Tapped { .. }) && caught.is_some() {
                self.queue(recording, now);
            }
        } else if self
            .jobs
            .iter()
            .any(|job| job.id == id && job.awaits_audio())
        {
            self.warn(said, now);
            if caught.is_none() {
                self.jobs.retain(|job| job.id != id);
            }
        } else {
            return;
        }
        if let Some(audio) = caught {
            // The message first, then the work: what was caught is still written.
            self.redraw(now, false, out);
            self.recognize(audio, now, out);
        }
    }

    // -----------------------------------------------------------------------------------------------------------
    // Writing
    // -----------------------------------------------------------------------------------------------------------

    fn heard(&mut self, audio: Utterance, now: Instant, out: &mut Vec<Effect>) {
        if let Some(recording) = self.recording.filter(|r| r.id == audio.id) {
            // The microphone ended it by itself.
            self.recording = None;
            self.listen_for_esc(false, out);
            self.pill.recording_ends(now);
            if matches!(recording.mode, Mode::Tapped { .. }) {
                return;
            }
            self.queue(recording, now);
        }
        self.recognize(audio, now, out);
    }

    /// Sends `audio` to the recogniser, if a dictation waits for it.
    fn recognize(&mut self, audio: Utterance, now: Instant, out: &mut Vec<Effect>) {
        let Some(at) = self
            .jobs
            .iter()
            .position(|job| job.id == audio.id && job.awaits_audio())
        else {
            return;
        };
        if let Some(why) = self.cannot_hear() {
            self.jobs.remove(at);
            self.warn(why, now);
            return;
        }
        let ahead: Duration = self
            .jobs
            .iter()
            .filter_map(|job| match job.state {
                JobState::Recognizing { audio, .. } => Some(audio),
                _ => None,
            })
            .sum();
        self.jobs[at].state = JobState::Recognizing {
            until: now + RECOGNIZE_TIMEOUT + (ahead + audio.duration()) / 2,
            audio: audio.duration(),
        };
        let options = self.speech_options();
        out.push(Effect::Recognize(audio, options));
    }

    /// Why a dictation cannot be heard now: no language it could be in is there.
    fn cannot_hear(&self) -> Option<OverlayState> {
        let wanted = match &self.settings.forced {
            Some(lang) => std::slice::from_ref(lang),
            None => &self.settings.languages,
        };
        if wanted.iter().any(|&lang| self.downloads.usable(lang)) {
            None
        } else {
            wanted.first().map(|&lang| self.downloads.why_not(lang))
        }
    }

    fn speech_options(&self) -> SpeechOptions {
        let settings = &self.settings;
        SpeechOptions {
            languages: settings
                .languages
                .iter()
                .copied()
                .filter(|&lang| self.downloads.usable(lang))
                .collect(),
            forced: settings.forced,
            last: self.last_lang,
            mixing: settings.mixing,
            dictionary: settings.dictionary.clone(),
        }
    }

    fn transcribed(&mut self, id: SessionId, result: Result<Transcript, AsrError>, now: Instant) {
        let Some(at) = self
            .jobs
            .iter()
            .position(|job| job.id == id && matches!(job.state, JobState::Recognizing { .. }))
        else {
            return;
        };
        let transcript = match result {
            Ok(transcript) => transcript,
            Err(error) => {
                self.jobs.remove(at);
                let problem = match error {
                    AsrError::NoPack(lang) => Problem::LanguageMissing(lang),
                    _ => Problem::Engine,
                };
                self.warn(OverlayState::Problem(problem), now);
                return;
            }
        };
        let text = text::clean(&transcript, &self.settings);
        let mut stretches = transcript
            .segments
            .iter()
            .filter(|segment| !segment.words.is_empty())
            .map(|segment| segment.lang);
        let first = stretches.next();
        match first {
            Some(first) if !text.is_empty() => {
                let last = stretches.next_back().unwrap_or(first);
                self.last_lang = Some(last);
                self.jobs[at].state = JobState::Ready(Ready {
                    text,
                    languages: transcript.languages(),
                    first,
                    last,
                });
            }
            _ => {
                let job = self.jobs.remove(at);
                // A letter typed with the key is a short hold of nothing: saying "No words heard" would be noise.
                let short = job.is_some_and(|job| {
                    job.hold && job.stopped.saturating_duration_since(job.started) < SHORT_HOLD
                });
                if !short {
                    self.inform(OverlayState::NothingHeard, now);
                }
            }
        }
    }

    /// Hands over what is ready, in the order spoken. Not while the key is down: it would turn the paste keys
    /// into another shortcut.
    fn insert_ready(&mut self, now: Instant, out: &mut Vec<Effect>) {
        if self.held.is_some() {
            return;
        }
        while matches!(
            self.jobs.front(),
            Some(Job {
                state: JobState::Ready(_),
                ..
            })
        ) {
            if let Some(job) = self.jobs.pop_front() {
                self.hand_over(job, now, out);
            }
        }
    }

    fn hand_over(&mut self, job: Job, now: Instant, out: &mut Vec<Effect>) {
        let JobState::Ready(ready) = job.state else {
            return;
        };
        let goes_on = self.previous.as_ref().is_some_and(|previous| {
            // Nor from one that still waits for the user to paste it: it is not there, and may never be.
            let landed = !self
                .inserting
                .iter()
                .any(|entry| entry.id == previous.id && entry.waiting);
            previous.open
                && landed
                && job.started.saturating_duration_since(previous.stopped) <= CONTINUES_WITHIN
        });
        let text = if goes_on && text::is_english(ready.first) {
            text::lower_first(ready.text)
        } else {
            ready.text
        };
        self.previous = Some(Previous {
            id: job.id,
            stopped: job.stopped,
            open: text::is_english(ready.last) && text::ends_open(&text),
        });
        self.history.push_front(text.clone());
        self.history.truncate(HISTORY);
        out.push(Effect::Insert(job.id, text::spaced(text, ready.last)));
        self.inserting.push(Inserting {
            id: job.id,
            languages: ready.languages,
            until: now + INSERT_TIMEOUT,
            read: false,
            waiting: false,
        });
    }

    fn inserted(&mut self, id: SessionId, outcome: &Inserted, now: Instant) {
        let Some(at) = self.inserting.iter().position(|entry| entry.id == id) else {
            return;
        };
        let entry = &mut self.inserting[at];
        let (read, waiting) = (entry.read, entry.waiting);
        match outcome {
            Inserted::Read => {
                entry.read = true;
                entry.waiting = false;
                entry.until = now + INSERT_TIMEOUT;
            }
            Inserted::Waiting(_) => {
                entry.waiting = true;
                entry.until = now + INSERT_TIMEOUT;
            }
            _ => {}
        }
        let languages = entry.languages.clone();
        if outcome.is_final() {
            self.inserting.remove(at);
        }
        if waiting && !matches!(outcome, Inserted::Waiting(_)) {
            self.pill.retract(id);
        }
        // A text that never reached the app is not one the next can go on from.
        if matches!(outcome, Inserted::OnClipboard(_) | Inserted::Failed(_))
            && self.previous.as_ref().is_some_and(|p| p.id == id)
        {
            self.previous = None;
        }
        let recording = self.recording.is_some();
        match outcome {
            Inserted::Pasted(OldClipboard::NotKept) => {
                self.warn(OverlayState::EarlierCopyReplaced, now);
            }
            Inserted::Read | Inserted::Pasted(_) if !read => {
                self.inform(OverlayState::Done { languages }, now);
            }
            Inserted::Read | Inserted::Pasted(_) => {}
            Inserted::Waiting(_) => {
                let message = Message::press_to_paste(id, INSERT_TIMEOUT);
                self.pill.post(message, recording, now);
            }
            // The next text took its place, and speaks for itself.
            Inserted::OnClipboard(Reason::ReplacedByNext) => self.pill.retract(id),
            Inserted::OnClipboard(_) => {
                self.pill
                    .post(Message::left_on_clipboard(id), recording, now);
            }
            Inserted::Failed(_) => self.warn(OverlayState::Problem(Problem::Insert), now),
        }
    }

    // -----------------------------------------------------------------------------------------------------------
    // Time, the pill and the end
    // -----------------------------------------------------------------------------------------------------------

    /// Does whatever was due by `now`.
    fn expire(&mut self, now: Instant, out: &mut Vec<Effect>) {
        self.pill.expire(now);
        if let Some(recording) = self.recording {
            let due = |after: Duration| now >= recording.started + after;
            match recording.mode {
                Mode::Tapped { until } => {
                    if now > until {
                        self.drop_recording(now, out);
                    }
                }
                _ if due(LIMIT) => {
                    self.held = None;
                    self.finish(now, out);
                }
                _ if !recording.live && due(MIC_START_TIMEOUT) => {
                    self.drop_recording(now, out);
                    self.warn(OverlayState::Problem(Problem::MicFailed), now);
                }
                _ => {
                    if due(LIMIT - WARN_BEFORE)
                        && let Some(recording) = self.recording.as_mut()
                    {
                        recording.warned = true;
                    }
                }
            }
        }
        if self.held.as_ref().is_some_and(|h| now >= h.since + LIMIT) {
            self.held = None;
        }
        if let Some(held) = self.held.as_mut()
            && held.tell.is_some_and(|at| now >= at)
        {
            held.tell = None;
            self.inform(OverlayState::Cancelled, now);
        }

        let mut failed = Vec::new();
        self.jobs.retain(|job| {
            let late = job.deadline().is_some_and(|until| now >= until);
            if late {
                failed.push((job.id, job.awaits_audio()));
            }
            !late
        });
        for (id, microphone) in failed {
            let problem = if microphone {
                out.push(Effect::CancelMic(id));
                Problem::MicFailed
            } else {
                Problem::Engine
            };
            self.warn(OverlayState::Problem(problem), now);
        }

        let mut silent = Vec::new();
        self.inserting.retain(|entry| {
            let late = now >= entry.until;
            if late {
                silent.push((entry.id, entry.read, entry.waiting));
            }
            !late
        });
        for (id, read, waiting) in silent {
            if waiting {
                self.pill.retract(id);
            } else if !read {
                self.warn(OverlayState::Problem(Problem::Insert), now);
            }
        }
    }

    fn warn(&mut self, state: OverlayState, now: Instant) {
        let recording = self.recording.is_some();
        self.pill.post(Message::warning(state), recording, now);
    }

    fn inform(&mut self, state: OverlayState, now: Instant) {
        let recording = self.recording.is_some();
        self.pill.post(Message::info(state), recording, now);
    }

    /// What the pill should show. None: leave it as it is, while a tap waits for its second press.
    fn view(&self, now: Instant) -> Option<OverlayState> {
        if self.leaving.is_some() {
            return Some(OverlayState::Writing {
                elapsed: self.last_length,
            });
        }
        if let Some(recording) = &self.recording {
            if matches!(recording.mode, Mode::Tapped { .. }) {
                return None;
            }
            if !recording.live {
                return Some(OverlayState::Starting);
            }
            let elapsed = now.saturating_duration_since(recording.started);
            let level = recording.level;
            return Some(if recording.warned {
                OverlayState::EndingSoon {
                    level,
                    left: LIMIT.saturating_sub(elapsed),
                }
            } else if matches!(recording.mode, Mode::HandsFree { .. }) {
                OverlayState::HandsFree {
                    level,
                    elapsed,
                    keys: self.settings.hotkey,
                }
            } else {
                OverlayState::Listening { level, elapsed }
            });
        }
        if let Some(message) = self.pill.message() {
            return Some(message.clone());
        }
        let writing = OverlayState::Writing {
            elapsed: self.last_length,
        };
        Some(if !self.jobs.is_empty() {
            writing
        } else if self.inserting.iter().any(|entry| entry.waiting) {
            // Still true after whatever came over it, a mistaken tap or a problem, has gone.
            OverlayState::PressToPaste
        } else if self.inserting.iter().any(|entry| !entry.read) {
            writing
        } else {
            OverlayState::Hidden
        })
    }

    fn redraw(&mut self, now: Instant, meter: bool, out: &mut Vec<Effect>) {
        if let Some(state) = self.view(now)
            && self.pill.shows(&state, meter)
        {
            out.push(Effect::Show(state));
        }
    }

    /// The running recording is cancelled. What was stopped before is still wanted, for [`QUIT_WAIT`].
    fn quit(&mut self, now: Instant, out: &mut Vec<Effect>) {
        self.leaving = Some(now + QUIT_WAIT);
        self.cancel_mic(out);
        self.esc = false;
        out.push(Effect::ListenForCancel(false));
        self.held = None;
    }

    /// The end. Everything is written, or the time for it is over: what is written but stood behind a text that
    /// is not goes out now. The inserter leaves on the clipboard whatever no app reads.
    fn leave(&mut self, now: Instant, out: &mut Vec<Effect>) {
        self.done = true;
        out.extend(
            self.jobs
                .iter()
                .filter(|job| job.awaits_audio())
                .map(|job| Effect::CancelMic(job.id)),
        );
        for job in std::mem::take(&mut self.jobs) {
            self.hand_over(job, now, out);
        }
        out.push(Effect::Show(OverlayState::Hidden));
        out.push(Effect::FinishInserting);
    }
}

impl Recording {
    /// The times at which something happens to it by itself.
    fn deadlines(&self) -> impl Iterator<Item = Instant> {
        let going = !matches!(self.mode, Mode::Tapped { .. });
        let tap_over = match self.mode {
            // A press at `until` still counts, so the tap is over just after it.
            Mode::Tapped { until } => Some(until + Duration::from_millis(1)),
            _ => None,
        };
        [
            tap_over,
            going.then(|| self.started + LIMIT),
            (going && !self.warned).then(|| self.started + LIMIT - WARN_BEFORE),
            (going && !self.live).then(|| self.started + MIC_START_TIMEOUT),
        ]
        .into_iter()
        .flatten()
    }
}

impl Job {
    fn awaits_audio(&self) -> bool {
        matches!(self.state, JobState::Audio { .. })
    }

    fn deadline(&self) -> Option<Instant> {
        match self.state {
            JobState::Audio { until } | JobState::Recognizing { until, .. } => Some(until),
            JobState::Ready(_) => None,
        }
    }
}
