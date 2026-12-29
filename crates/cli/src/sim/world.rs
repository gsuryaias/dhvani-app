//! The pretend keyboard, microphone, inserter and clock around the real state machine.
//!
//! Nothing waits: the clock jumps to whatever comes next, a step of the script, a part's answer or the time the
//! machine asked to be woken at. Recognition really runs, and how long it really took is reported beside the
//! simulated time, never mixed into it.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::time::{Duration, Instant};

use dhvani_core::machine::Machine;
use dhvani_core::{
    AsrError, Effect, Event, InsertError, Inserted, MicError, OldClipboard, OverlayState, Reason,
    Recognizer, SessionId, Spoken, Utterance,
};
use serde::Serialize;

use super::script::{Action, KeyState, Paste, Script, Step, When};

const RATE: f64 = Utterance::SAMPLE_RATE as f64;
/// The real microphone records this much longer after `stop`.
const TAIL: Duration = Duration::from_millis(100);
/// How often the level meter moves here. The real one moves about 30 times a second.
const METER: Duration = Duration::from_millis(100);
/// How long a blocked paste waits for the user.
const GIVE_UP: Duration = Duration::from_secs(8);
/// From a paste nothing has read to the next one.
const UNREAD_SETTLES: Duration = Duration::from_millis(1_500);
/// How long a paste waits for the user's modifier keys to come up.
const KEYS_WAIT: Duration = Duration::from_secs(1);
/// From a read to the old clipboard being put back, when the next paste may start.
const SETTLE: Duration = Duration::from_secs(1);
/// From a text being taken to the inserter's next turn, which begins its paste.
const TICK: Duration = Duration::from_millis(10);
/// From the modifiers coming up to the keys that could not be sent before.
const UP_BEFORE_LATE_KEYS: Duration = Duration::from_millis(300);
/// From keys sent, or refused, to the inserter saying so.
const SOON: Duration = Duration::from_millis(50);
/// A script that goes on longer than this has a machine that never comes to rest.
const LONGEST: Duration = Duration::from_secs(1_200);

/// What happened, as it is printed.
#[derive(Default, Serialize)]
pub struct Report {
    pub inserted: Vec<InsertedText>,
    /// What the app in front has read.
    pub document: String,
    /// Every change of the pill, by name.
    pub pills: Vec<Pill>,
    pub keys: Vec<Key>,
    pub mic: Vec<MicOp>,
    pub recognized: Vec<Recognized>,
    /// For "Copy last text", newest first.
    pub history: Vec<String>,
    pub mic_open: bool,
    pub listening_for_cancel: bool,
    /// The machine said `FinishInserting`: the app may exit. `quit_at` says when.
    pub quit: bool,
    pub quit_at: Option<f64>,
    /// What a quit leaves on the clipboard for the user to paste.
    pub clipboard: String,
    pub simulated_s: f64,
    pub load_ms: f64,
}

#[derive(Serialize)]
pub struct InsertedText {
    pub at: f64,
    pub id: SessionId,
    pub text: String,
    pub languages: Vec<String>,
    /// Whether the real key was down.
    pub key_down: bool,
}

#[derive(Serialize)]
pub struct Pill {
    pub at: f64,
    pub pill: String,
}

#[derive(Serialize)]
pub struct Key {
    pub at: f64,
    pub key: &'static str,
}

#[derive(Serialize)]
pub struct MicOp {
    pub at: f64,
    pub op: &'static str,
    pub id: SessionId,
}

#[derive(Serialize)]
pub struct Recognized {
    pub id: SessionId,
    pub audio_s: f64,
    /// Measured, on this machine. The rest of the report is simulated time.
    pub real_ms: f64,
    pub detect_ms: f64,
    pub decode_ms: f64,
    pub words: usize,
    pub languages: Vec<String>,
}

/// The recording the microphone is making.
struct Recording {
    id: SessionId,
    from: Duration,
}

struct World<'a> {
    script: &'a Script,
    clips: &'a HashMap<String, Vec<f32>>,
    engine: &'a dyn Recognizer,
    machine: Machine,
    base: Instant,
    now: Duration,
    /// What the parts will report, in order of time, then of asking.
    due: BTreeMap<(Duration, u64), Event>,
    asked: u64,
    recording: Option<Recording>,
    /// Clips being spoken, with their start.
    said: Vec<(Duration, &'a [f32])>,
    speech_ends: Duration,
    mic_denied: bool,
    engine_fails: bool,
    engine_free: Duration,
    key_down: bool,
    /// Given to the inserter and not read yet.
    unread: BTreeMap<SessionId, Spoken>,
    /// Those that Command+V has been sent for.
    sent: BTreeSet<SessionId>,
    /// What the user is asked to paste by hand: on the clipboard as one text.
    waiting: Vec<SessionId>,
    /// Since when.
    told: Duration,
    /// Pasted by hand, and not settled yet.
    by_hand_read: Vec<SessionId>,
    /// Given to the inserter and not started on.
    queue: VecDeque<SessionId>,
    /// What it holds until the user's keys come up, and since when.
    keys: Option<(Vec<SessionId>, Duration)>,
    /// When the keys that could not be sent are due: far off while the key is down.
    late: Option<Duration>,
    /// The paste before has settled by then.
    paste_free: Duration,
    /// When the inserter has something to do again.
    ticks: BTreeSet<Duration>,
    languages: HashMap<SessionId, Vec<String>>,
    report: Report,
}

pub fn play(
    script: &Script,
    clips: &HashMap<String, Vec<f32>>,
    engine: &dyn Recognizer,
) -> Result<Report, String> {
    let mut world = World::new(script, clips, engine);
    world.run()?;
    let mut report = world.report;
    report.history = world
        .machine
        .history()
        .map(|text| text.reveal().to_owned())
        .collect();
    report.simulated_s = world.now.as_secs_f64();
    report.mic_open = world.recording.is_some();
    Ok(report)
}

impl<'a> World<'a> {
    fn new(
        script: &'a Script,
        clips: &'a HashMap<String, Vec<f32>>,
        engine: &'a dyn Recognizer,
    ) -> World<'a> {
        World {
            script,
            clips,
            engine,
            machine: Machine::new(script.settings.clone()),
            base: Instant::now(),
            now: Duration::ZERO,
            due: BTreeMap::new(),
            asked: 0,
            recording: None,
            said: Vec::new(),
            speech_ends: Duration::ZERO,
            mic_denied: false,
            engine_fails: false,
            engine_free: Duration::ZERO,
            key_down: false,
            unread: BTreeMap::new(),
            sent: BTreeSet::new(),
            waiting: Vec::new(),
            told: Duration::ZERO,
            by_hand_read: Vec::new(),
            queue: VecDeque::new(),
            keys: None,
            late: None,
            paste_free: Duration::ZERO,
            ticks: BTreeSet::new(),
            languages: HashMap::new(),
            report: Report::default(),
        }
    }

    fn run(&mut self) -> Result<(), String> {
        let mut steps = self.script.steps.iter().peekable();
        let mut previous = Duration::ZERO;
        for _ in 0..1_000_000 {
            let step_at = match steps.peek() {
                Some(step) => Some(self.time_of(step, previous)?),
                None => None,
            };
            let part_at = self.due.keys().next().map(|&(at, _)| at);
            let wake_at = self
                .machine
                .wake_at()
                .map(|at| at.saturating_duration_since(self.base));
            let tick_at = self.ticks.first().copied();
            let next = [part_at, step_at, tick_at, wake_at];
            let Some(next) = next.into_iter().flatten().min() else {
                return Ok(());
            };
            if next > LONGEST {
                break;
            }
            self.now = self.now.max(next);
            // At the same moment the parts speak first, then the user, then the inserter and the clock.
            if part_at == Some(next) {
                if let Some((_, event)) = self.due.pop_first() {
                    self.deliver(event);
                }
            } else if step_at == Some(next) {
                if let Some(step) = steps.next() {
                    previous = next;
                    self.act(&step.action)?;
                }
            } else if tick_at == Some(next) {
                self.ticks.pop_first();
                self.turn();
            } else {
                self.deliver(Event::Wake);
            }
        }
        Err("the machine never came to rest".into())
    }

    /// A step's time is known only when its turn comes: it can depend on what has been said.
    fn time_of(&self, step: &Step, previous: Duration) -> Result<Duration, String> {
        let at = match step.when {
            When::At(at) => at,
            When::After(by) => previous + by,
            When::AfterSpeech(by) => self.speech_ends + by,
        };
        if at < previous {
            return Err("a step is earlier than the one before it".into());
        }
        Ok(at)
    }

    fn later(&mut self, at: Duration, event: Event) {
        self.asked += 1;
        self.due.insert((at, self.asked), event);
    }

    fn after(&mut self, by: Duration, event: Event) {
        self.later(self.now + by, event);
    }

    fn forget_mic(&mut self, id: SessionId) {
        self.due.retain(|_, event| {
            !matches!(event, Event::MicLive(of) | Event::MicLevel(of, _) | Event::MicLost(of, ..) if *of == id)
                && !matches!(event, Event::Heard(audio) if audio.id == id)
        });
    }

    fn forget_paste(&mut self, id: SessionId) {
        self.due
            .retain(|_, event| !matches!(event, Event::Inserted(of, _) if *of == id));
    }

    fn key(&mut self, key: &'static str) {
        let at = self.now.as_secs_f64();
        self.report.keys.push(Key { at, key });
    }

    fn mic_op(&mut self, op: &'static str, id: SessionId) {
        let at = self.now.as_secs_f64();
        self.report.mic.push(MicOp { at, op, id });
    }

    fn act(&mut self, action: &Action) -> Result<(), String> {
        match action {
            Action::Say(name) => {
                let clips = self.clips;
                let pcm = clips
                    .get(name)
                    .ok_or_else(|| format!("no recording called {name}"))?;
                self.said.push((self.now, pcm));
                self.speech_ends = self.now + Duration::from_secs_f64(pcm.len() as f64 / RATE);
            }
            Action::Press => {
                self.key_down = true;
                self.key("press");
                self.deliver(Event::KeyDown {
                    release_visible: true,
                });
            }
            Action::PressUnseen => {
                self.key("press");
                self.deliver(Event::KeyDown {
                    release_visible: false,
                });
            }
            Action::Release => {
                self.keys_up();
                self.key("release");
                self.deliver(Event::KeyUp);
            }
            Action::LoseRelease => {
                self.keys_up();
                self.key("release unnoticed");
            }
            Action::Typed(before) => {
                self.key("typed");
                let now = self.base + self.now;
                self.deliver(Event::Typed {
                    since: before.map(|before| now.checked_sub(before).unwrap_or(self.base)),
                });
            }
            Action::Esc => {
                self.key("esc");
                // Esc reaches Dhvani only while it listens for it.
                if self.report.listening_for_cancel {
                    self.deliver(Event::Cancel);
                }
            }
            Action::Quit => self.deliver(Event::Quit),
            Action::PasteByHand => self.paste_by_hand(),
            Action::MicLost => {
                if let Some(recording) = self.recording.take() {
                    self.forget_mic(recording.id);
                    let audio = self.capture(&recording, self.now);
                    self.deliver(Event::MicLost(
                        recording.id,
                        MicError::Disconnected,
                        Some(audio),
                    ));
                }
            }
            Action::MicDenied => self.mic_denied = true,
            Action::EngineFails => self.engine_fails = true,
            Action::Download(state) => self.deliver(Event::Download(state.clone())),
        }
        Ok(())
    }

    /// What the microphone heard from its start to `until`: a little noise, and whatever was spoken.
    fn capture(&self, recording: &Recording, until: Duration) -> Utterance {
        let length = (until.saturating_sub(recording.from).as_secs_f64() * RATE).round() as usize;
        // The same noise every run. Never all zeros, which would mean that the microphone is not allowed.
        let mut seed = 0x2545_F491_u32;
        let mut pcm: Vec<f32> = (0..length)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed % 1_000) as f32 / 1_000_000.0 - 0.000_5
            })
            .collect();
        for &(start, clip) in &self.said {
            let offset =
                ((start.as_secs_f64() - recording.from.as_secs_f64()) * RATE).round() as i64;
            for (at, sample) in pcm.iter_mut().enumerate() {
                if let Ok(from_clip) = usize::try_from(at as i64 - offset)
                    && let Some(&spoken) = clip.get(from_clip)
                {
                    *sample += spoken;
                }
            }
        }
        Utterance {
            id: recording.id,
            pcm: pcm.into(),
        }
    }

    fn deliver(&mut self, event: Event) {
        match &event {
            Event::MicLevel(id, _) | Event::MicLive(id)
                if self.recording.as_ref().is_some_and(|r| r.id == *id) =>
            {
                let speaking = self.now < self.speech_ends;
                let level = if speaking { 0.6 } else { 0.02 };
                self.after(METER, Event::MicLevel(*id, level));
            }
            Event::Inserted(id, Inserted::Read) => {
                if let Some(text) = self.unread.remove(id) {
                    self.report.document.push_str(text.reveal());
                }
            }
            Event::Inserted(id, outcome) if outcome.is_final() => {
                self.waiting.retain(|waiting| waiting != id);
                self.by_hand_read.retain(|read| read != id);
                // Whatever became of it, a paste by hand or a read can no longer reach it.
                self.unread.remove(id);
            }
            _ => {}
        }
        let now = self.base + self.now;
        for effect in self.machine.on(event, now) {
            self.carry_out(effect);
        }
    }

    fn carry_out(&mut self, effect: Effect) {
        match effect {
            Effect::StartMic(id) => {
                self.mic_op("start", id);
                let start = Duration::from_millis(self.script.parts.mic_start_ms);
                if std::mem::take(&mut self.mic_denied) {
                    self.after(start, Event::MicLost(id, MicError::Denied, None));
                } else {
                    self.recording = Some(Recording { id, from: self.now });
                    self.after(start, Event::MicLive(id));
                }
            }
            Effect::StopMic(id) => {
                self.mic_op("stop", id);
                if let Some(recording) = self.recording.take_if(|r| r.id == id) {
                    self.forget_mic(id);
                    let audio = self.capture(&recording, self.now + TAIL);
                    self.after(TAIL, Event::Heard(audio));
                }
            }
            Effect::CancelMic(id) => {
                self.mic_op("cancel", id);
                self.recording.take_if(|r| r.id == id);
                self.forget_mic(id);
            }
            Effect::ListenForCancel(on) => self.report.listening_for_cancel = on,
            Effect::CheckKey => {
                let held = match self.script.parts.key_state {
                    KeyState::Readable => Some(self.key_down),
                    KeyState::Unreadable => None,
                    KeyState::Stuck => Some(true),
                };
                self.after(Duration::ZERO, Event::KeyHeld(held));
            }
            Effect::Recognize(audio, options) => self.recognize(&audio, &options),
            Effect::Insert(id, text) => self.insert(id, text),
            Effect::Show(state) => {
                let pill = name(&state);
                if self.report.pills.last().map(|last| &last.pill) != Some(&pill) {
                    let at = self.now.as_secs_f64();
                    self.report.pills.push(Pill { at, pill });
                }
            }
            // The quit: whatever nothing has read is left on the clipboard, and nothing more happens here. An app
            // that was already sent Command+V reads the clipboard when it gets to it, and so gets all of that.
            Effect::FinishInserting => {
                self.report.quit = true;
                self.report.quit_at = Some(self.now.as_secs_f64());
                self.report.clipboard = self.unread.values().map(Spoken::reveal).collect();
                if self.sent.iter().any(|id| self.unread.contains_key(id)) {
                    self.report.document.push_str(&self.report.clipboard);
                }
                self.unread.clear();
                self.due.clear();
                self.queue.clear();
                self.ticks.clear();
                self.keys = None;
                self.late = None;
            }
        }
    }

    fn recognize(&mut self, audio: &Utterance, options: &dhvani_core::SpeechOptions) {
        let started = Instant::now();
        let result = if std::mem::take(&mut self.engine_fails) {
            Err(AsrError::Engine("simulated".into()))
        } else {
            self.engine.transcribe(audio, options)
        };
        let real = started.elapsed();
        let ms = |time: Duration| (time.as_secs_f64() * 10_000.0).round() / 10.0;
        if let Ok(transcript) = &result {
            let languages: Vec<String> = transcript
                .languages()
                .iter()
                .map(|lang| lang.code().to_owned())
                .collect();
            self.languages.insert(audio.id, languages.clone());
            self.report.recognized.push(Recognized {
                id: audio.id,
                audio_s: audio.duration().as_secs_f64(),
                real_ms: ms(real),
                detect_ms: ms(transcript.timings.detect),
                decode_ms: ms(transcript.timings.decode),
                words: transcript.words().count(),
                languages,
            });
        }
        // One speech thread: one after the other.
        self.engine_free =
            self.engine_free.max(self.now) + Duration::from_millis(self.script.parts.recognize_ms);
        self.later(self.engine_free, Event::Transcribed(audio.id, result));
    }

    fn insert(&mut self, id: SessionId, text: Spoken) {
        self.report.inserted.push(InsertedText {
            at: self.now.as_secs_f64(),
            id,
            text: text.reveal().to_owned(),
            languages: self.languages.get(&id).cloned().unwrap_or_default(),
            key_down: self.key_down,
        });
        self.unread.insert(id, text);
        self.queue.push_back(id);
        // Something follows what was pasted by hand, so that settles a second from now.
        for read in std::mem::take(&mut self.by_hand_read) {
            self.forget_paste(read);
            let done = Inserted::Pasted(OldClipboard::Restored);
            self.after(SETTLE, Event::Inserted(read, done));
            self.paste_free = self.now + SETTLE;
        }
        if self.script.parts.paste_from_insert {
            self.turn();
        } else {
            self.ticks.insert(self.now + TICK);
        }
    }

    /// What the pretend inserter does next, after the Mac's: it drops no text. It takes one at a time, together
    /// with any that wait for the user, and pastes nothing while the keys are down.
    fn turn(&mut self) {
        if let Some((ids, since)) = self.keys.take() {
            if self.key_down && self.now < since + KEYS_WAIT {
                self.keys = Some((ids, since));
                return;
            }
            if self.key_down {
                self.by_hand(ids, Reason::KeysHeld);
            } else {
                self.paste(ids);
            }
        }
        if self.late.is_some_and(|due| self.now >= due) {
            let ids = self.take_waiting();
            if !ids.is_empty() {
                self.paste(ids);
            }
        }
        if self.queue.is_empty() {
            return;
        }
        if self.waiting.is_empty() && self.now < self.paste_free {
            self.ticks.insert(self.paste_free);
            return;
        }
        let Some(next) = self.queue.pop_front() else {
            return;
        };
        let mut ids = self.take_waiting();
        ids.push(next);
        if self.key_down {
            self.keys = Some((ids, self.now));
            self.ticks.insert(self.now + KEYS_WAIT);
        } else {
            self.paste(ids);
        }
    }

    /// The texts that wait for the user, for another try. What was going to be said about them is not.
    fn take_waiting(&mut self) -> Vec<SessionId> {
        self.late = None;
        let ids = std::mem::take(&mut self.waiting);
        for &id in &ids {
            self.forget_paste(id);
        }
        ids
    }

    fn keys_up(&mut self) {
        self.key_down = false;
        if self.late.is_some() {
            let due = self.now + UP_BEFORE_LATE_KEYS;
            self.late = Some(due);
            self.ticks.insert(due);
        }
    }

    fn by_hand(&mut self, ids: Vec<SessionId>, reason: Reason) {
        for &id in &ids {
            self.after(SOON, Event::Inserted(id, Inserted::Waiting(reason)));
            // With keys still to be sent it is not given up on yet.
            if reason != Reason::KeysHeld {
                self.after(GIVE_UP, Event::Inserted(id, Inserted::OnClipboard(reason)));
            }
        }
        self.late = (reason == Reason::KeysHeld).then_some(Duration::MAX);
        self.told = self.now;
        self.waiting = ids;
        self.paste_free = self.now;
    }

    /// One Command+V brings all that waits.
    fn paste_by_hand(&mut self) {
        let ids = self.take_waiting();
        if ids.is_empty() {
            return;
        }
        // With no keys sent the read may not have been the user's paste, so the real one keeps the text until it
        // would have given up, unless another waits behind it.
        let settled = (self.now + SETTLE).max(self.told + GIVE_UP);
        for &id in &ids {
            self.after(Duration::ZERO, Event::Inserted(id, Inserted::Read));
            let done = Inserted::Pasted(OldClipboard::Restored);
            self.later(settled, Event::Inserted(id, done));
        }
        self.paste_free = settled;
        self.by_hand_read = ids;
    }

    fn paste(&mut self, ids: Vec<SessionId>) {
        let old = match self.script.parts.paste {
            Paste::Reads => OldClipboard::Restored,
            Paste::NotKept => OldClipboard::NotKept,
            Paste::Blocked => return self.by_hand(ids, Reason::NotAllowed),
            Paste::Silent => {
                self.paste_free = self.now + UNREAD_SETTLES;
                return;
            }
            Paste::Fails => {
                for id in ids {
                    let error = InsertError::Clipboard("simulated".into());
                    self.after(SOON, Event::Inserted(id, Inserted::Failed(error)));
                }
                self.paste_free = self.now + SOON;
                return;
            }
        };
        let read = Duration::from_millis(self.script.parts.read_ms);
        self.sent.extend(ids.iter().copied());
        for id in ids {
            self.after(read, Event::Inserted(id, Inserted::Read));
            self.after(read + SETTLE, Event::Inserted(id, Inserted::Pasted(old)));
        }
        self.paste_free = self.now + read + SETTLE;
    }
}

/// The pill's state without its clocks.
fn name(state: &OverlayState) -> String {
    use OverlayState as S;
    match state {
        S::Hidden => "hidden",
        S::Starting => "starting",
        S::Listening { .. } => "listening",
        S::HandsFree { .. } => "hands-free",
        S::EndingSoon { .. } => "ending-soon",
        S::Writing { .. } => "writing",
        S::Done { .. } => "done",
        S::Cancelled => "cancelled",
        S::NothingHeard => "nothing-heard",
        S::PressToPaste => "press-to-paste",
        S::EarlierCopyReplaced => "earlier-copy-replaced",
        S::Downloading { .. } => "downloading",
        S::MicDenied => "mic-denied",
        S::MicLost => "mic-lost",
        S::Problem(problem) => return format!("problem: {}", problem.sentence()),
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use dhvani_core::Lang;
    use dhvani_core::fakes::FakeRecognizer;

    use super::*;
    use crate::sim::script::parse;

    fn hold(extra: &str) -> Script {
        parse(&format!(
            "{extra}\n[[step]]\ndo = \"press\"\n[[step]]\nsay = \"a\"\n[[step]]\nafter_speech = 0.2\ndo = \"release\"\n"
        ))
        .expect("a script")
    }

    fn played(script: &Script, engine: &FakeRecognizer) -> Report {
        let clips = HashMap::from([("a".to_owned(), vec![0.25; 16_000])]);
        play(script, &clips, engine).expect("plays")
    }

    fn pills(report: &Report) -> Vec<&str> {
        report.pills.iter().map(|pill| pill.pill.as_str()).collect()
    }

    #[test]
    fn a_held_dictation_is_played_in_simulated_time() {
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "Heard.");
        let report = played(&hold(""), &engine);
        assert_eq!(report.document, "Heard. ");
        assert_eq!(report.inserted.len(), 1);
        assert_eq!(report.inserted[0].languages, ["en"]);
        // 1.2 s of key, 0.1 s of tail, 0.15 s of recognition.
        assert!((report.inserted[0].at - 1.45).abs() < 1e-6);
        assert_eq!(
            pills(&report),
            ["starting", "listening", "writing", "done", "hidden"]
        );
        assert!(!report.mic_open && !report.listening_for_cancel);
        // The recording holds the whole clip, and the tail.
        assert!((report.recognized[0].audio_s - 1.3).abs() < 1e-3);
    }

    #[test]
    fn the_recording_is_what_was_spoken_while_the_microphone_was_open() {
        let script = parse(
            "[[step]]\nsay = \"a\"\n[[step]]\nafter = 0.5\ndo = \"press\"\n[[step]]\nafter = 1\ndo = \"release\"\n",
        )
        .expect("a script");
        let clips = HashMap::from([("a".to_owned(), vec![0.25; 16_000])]);
        struct Loud(std::sync::Mutex<Vec<usize>>);
        impl Recognizer for Loud {
            fn transcribe(
                &self,
                audio: &Utterance,
                _: &dhvani_core::SpeechOptions,
            ) -> Result<dhvani_core::Transcript, AsrError> {
                let loud = audio.pcm.iter().filter(|s| s.abs() > 0.1).count();
                self.0.lock().expect("lock").push(loud);
                Ok(dhvani_core::Transcript::default())
            }
        }
        let engine = Loud(Default::default());
        let report = play(&script, &clips, &engine).expect("plays");
        // Half of the one second clip was over when the key went down.
        assert_eq!(*engine.0.lock().expect("lock"), [8_000]);
        assert!(pills(&report).contains(&"nothing-heard"));
    }

    #[test]
    fn a_blocked_paste_is_read_only_when_pasted_by_hand() {
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "Blocked.");
        let report = played(&hold("[sim]\npaste = \"blocked\""), &engine);
        assert_eq!(report.document, "");
        assert!(pills(&report).contains(&"press-to-paste"));

        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "Blocked.");
        let mut script = hold("[sim]\npaste = \"blocked\"");
        script.steps.push(Step {
            when: When::After(Duration::from_secs(2)),
            action: Action::PasteByHand,
        });
        assert_eq!(played(&script, &engine).document, "Blocked. ");
    }

    #[test]
    fn a_second_paste_waits_for_the_first_to_settle() {
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "First.");
        engine.says(Lang::ENGLISH, "Second.");
        let script = parse(
            "[[step]]\ndo = \"press\"\n[[step]]\nafter = 0.5\ndo = \"release\"\n\
             [[step]]\nafter = 0.1\ndo = \"press\"\n[[step]]\nafter = 0.4\ndo = \"release\"\n",
        )
        .expect("a script");
        assert_eq!(played(&script, &engine).document, "First. Second. ");

        // Quitting half a second later drops the second paste, which was waiting its turn.
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "First.");
        engine.says(Lang::ENGLISH, "Second.");
        let mut script = script;
        script.steps.push(Step {
            when: When::After(Duration::from_millis(500)),
            action: Action::Quit,
        });
        let report = played(&script, &engine);
        assert_eq!(report.inserted.len(), 2);
        assert_eq!(report.document, "First. ");
        assert!(report.quit);
    }

    #[test]
    fn a_quit_leaves_the_last_text_on_the_clipboard_and_types_nothing() {
        for (inserter, typed) in [("", ""), ("paste_from_insert = true", "Last. ")] {
            let engine = FakeRecognizer::new();
            engine.says(Lang::ENGLISH, "Last.");
            let mut script = hold(&format!("[sim]\nrecognize_ms = 1000\n{inserter}"));
            script.steps.push(Step {
                when: When::After(Duration::from_millis(100)),
                action: Action::Quit,
            });
            let report = played(&script, &engine);
            assert_eq!(report.clipboard, "Last. ");
            assert_eq!(report.document, typed);
        }
    }

    #[test]
    fn a_text_waiting_to_be_pasted_by_hand_holds_nothing_back() {
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "First.");
        engine.says(Lang::ENGLISH, "Second.");
        let mut script = hold("[sim]\npaste = \"blocked\"");
        for (after, action) in [
            (1, Action::Press),
            (1, Action::Release),
            (3, Action::PasteByHand),
        ] {
            script.steps.push(Step {
                when: When::After(Duration::from_secs(after)),
                action,
            });
        }
        let report = played(&script, &engine);
        // Handed over as soon as it is written, and one paste by hand brings both.
        assert!(report.inserted[1].at < report.inserted[0].at + 3.0);
        assert_eq!(report.document, "First. Second. ");
    }

    #[test]
    fn the_pretend_inserter_drops_nothing_and_pastes_nothing_under_a_held_key() {
        let engine = FakeRecognizer::new();
        let clips = HashMap::new();
        let script = hold("");
        let mut world = World::new(&script, &clips, &engine);
        world.insert(1, Spoken::new("One. "));
        world.turn();
        // The second waits its turn, and its turn comes while the keys are down.
        world.insert(2, Spoken::new("Two. "));
        assert_eq!(world.queue, [2]);
        world.key_down = true;
        world.now = world.paste_free;
        world.turn();
        world.now += KEYS_WAIT;
        world.turn();
        assert_eq!(world.waiting, [2]);
        // The third takes it along, and both come when the keys are up.
        world.insert(3, Spoken::new("Three. "));
        world.turn();
        world.now += KEYS_WAIT;
        world.turn();
        assert_eq!(world.waiting, [2, 3]);
        world.keys_up();
        world.now += UP_BEFORE_LATE_KEYS;
        world.turn();
        assert!(world.waiting.is_empty() && world.queue.is_empty());
        let read: Vec<SessionId> = world
            .due
            .values()
            .filter_map(|event| match event {
                Event::Inserted(id, Inserted::Read) if *id > 1 => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(read, [2, 3]);
    }

    #[test]
    fn esc_reaches_the_machine_only_while_it_listens() {
        let script = parse("[[step]]\ndo = \"esc\"\n[[step]]\ndo = \"press\"\n[[step]]\nafter = 1\ndo = \"esc\"\n[[step]]\ndo = \"release\"\n")
            .expect("a script");
        let report = played(&script, &FakeRecognizer::new());
        assert_eq!(
            pills(&report),
            ["starting", "listening", "cancelled", "hidden"]
        );
        assert!(report.recognized.is_empty());
    }

    #[test]
    fn a_typed_key_ends_the_recording_it_was_typed_into() {
        // Surely after the press: nothing is written and nothing is said.
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "Never.");
        let script = parse(
            "[[step]]\nat = 0.5\ndo = \"press\"\n[[step]]\nafter = 0.8\ndo = \"typed\"\n\
             [[step]]\nafter = 0.3\ndo = \"release\"\n",
        )
        .expect("a script");
        let report = played(&script, &engine);
        assert_eq!(report.document, "");
        assert!(report.recognized.is_empty());
        assert_eq!(pills(&report), ["starting", "listening", "hidden"]);

        // Typed before the press, as far as anybody can tell: the words arrive.
        let engine = FakeRecognizer::new();
        engine.says(Lang::ENGLISH, "Kept.");
        let script = parse(
            "[[step]]\nat = 0.5\ndo = \"press\"\n[[step]]\nafter = 0.2\ndo = \"typed\"\n\
             since = 0.4\n[[step]]\nafter = 0.6\ndo = \"release\"\n",
        )
        .expect("a script");
        assert_eq!(played(&script, &engine).document, "Kept. ");
    }

    #[test]
    fn a_step_in_the_past_is_refused() {
        let script =
            parse("[[step]]\nat = 2\ndo = \"press\"\n[[step]]\nat = 1\ndo = \"release\"\n")
                .expect("a script");
        assert!(play(&script, &HashMap::new(), &FakeRecognizer::new()).is_err());
    }
}
