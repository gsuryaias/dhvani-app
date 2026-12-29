//! Thousands of random runs of the state machine: any event, at any time, late, repeated or for a dictation
//! that does not exist. After every step nothing may be impossible, and once every deadline has passed the
//! machine must be idle, with every finished text inserted exactly once and in the order spoken. The pretend
//! inserter is the Mac's as far as the machine can see: it drops nothing, one paste carries all that waits for the
//! user, and nothing is pasted while a key is down.
//!
//! The end cannot see a recording that was thrown away, because nothing was ever owed for it. So every step also
//! asks: was there a reason to stop or cancel, and was audio that arrived sent to be recognised?
//!
//! Other keys are typed too, and are told as the Mac's watcher tells them ([`Watcher`]). A recording may be thrown
//! away for that only when the machine was told of a key at or after the first press of the dictation, so never for
//! one typed before it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use dhvani_core::fakes::transcript;
use dhvani_core::machine::{
    LIMIT, MIC_START_TIMEOUT, MIC_STOP_TIMEOUT, Machine, QUIT_WAIT, RECOGNIZE_TIMEOUT, TAP,
    TYPING_END, UNSEEN_RELEASE,
};
use dhvani_core::*;
use proptest::prelude::*;
use proptest::sample::Index;

/// How the real key answers `CheckKey`.
#[derive(Clone, Copy, Debug)]
enum KeyState {
    Truthful,
    Unreadable,
    Stuck,
}

#[derive(Clone, Debug)]
enum Op {
    Press {
        visible: bool,
    },
    Release,
    /// The keys go up and no event says so.
    LoseRelease,
    /// Another key is typed, which the Mac's watcher sees at its next beat.
    Type,
    /// Another key is typed, which the platform knows at once to be after the press.
    Modifier,
    Esc,
    Quit,
    /// The microphone says it is live, or how loud.
    MicSound {
        id: Pick,
        level: f32,
    },
    /// The recording arrives.
    MicHeard {
        id: Pick,
    },
    MicLost {
        id: Pick,
        error: u8,
        audio: bool,
    },
    Transcribed {
        id: Pick,
        kind: u8,
    },
    Inserted {
        id: Pick,
        outcome: u8,
    },
    KeyHeld(Option<bool>),
    Download(u8),
    Settings(u8),
    Setup,
    /// Time passes without a wake-up: the computer slept.
    Sleep,
}

/// Which id an event is about.
#[derive(Clone, Copy, Debug)]
enum Pick {
    /// The oldest one that something is owed to.
    Waiting,
    /// Any that was ever handed out.
    Issued(Index),
    /// One that never was.
    Foreign,
}

fn pick() -> impl Strategy<Value = Pick> {
    prop_oneof![
        12 => Just(Pick::Waiting),
        4 => any::<Index>().prop_map(Pick::Issued),
        1 => Just(Pick::Foreign),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        18 => prop::bool::weighted(0.93).prop_map(|visible| Op::Press { visible }),
        16 => Just(Op::Release),
        3 => Just(Op::LoseRelease),
        4 => Just(Op::Esc),
        1 => Just(Op::Quit),
        7 => (pick(), -1.0f32..2.0).prop_map(|(id, level)| Op::MicSound { id, level }),
        12 => pick().prop_map(|id| Op::MicHeard { id }),
        2 => (pick(), 0u8..4, any::<bool>()).prop_map(|(id, error, audio)| Op::MicLost { id, error, audio }),
        12 => (pick(), 0u8..8).prop_map(|(id, kind)| Op::Transcribed { id, kind }),
        9 => (pick(), 0u8..8).prop_map(|(id, outcome)| Op::Inserted { id, outcome }),
        2 => prop::option::of(any::<bool>()).prop_map(Op::KeyHeld),
        2 => (0u8..10).prop_map(Op::Download),
        2 => (0u8..6).prop_map(Op::Settings),
        1 => Just(Op::Setup),
        2 => Just(Op::Sleep),
    ]
}

/// The same, with other keys being typed all the while.
fn op_with_typing() -> impl Strategy<Value = Op> {
    prop_oneof![
        18 => op(),
        2 => Just(Op::Type),
        1 => Just(Op::Modifier),
    ]
}

/// Milliseconds before each step.
fn wait() -> impl Strategy<Value = u64> {
    prop_oneof![
        22 => 0u64..60,
        40 => 60u64..700,
        30 => 700u64..5_000,
        7 => 5_000u64..45_000,
        1 => 250_000u64..320_000,
    ]
}

fn settings(which: u8) -> Settings {
    let default = Settings::default();
    match which {
        1 => Settings {
            forced: Some(Lang::TELUGU),
            ..default
        },
        2 => Settings {
            hotkey: "Ctrl+Alt+F19".parse().unwrap_or_default(),
            ..default
        },
        3 => Settings {
            languages: vec![Lang::HINDI],
            ..default
        },
        4 => Settings {
            languages: Vec::new(),
            ..default
        },
        _ => default,
    }
}

fn download(which: u8) -> DownloadState {
    let (file, languages): (&str, Vec<Lang>) = match which % 4 {
        0 => ("en-ru-uk.tzf", vec![Lang::ENGLISH]),
        1 => ("ta-te-kn-ml.tzf", vec![Lang::TELUGU]),
        2 => ("hi-mr-ur.tzf", vec![Lang::HINDI]),
        _ => ("tinylid.bin", Vec::new()),
    };
    DownloadState {
        file: file.into(),
        languages,
        done: 40,
        total: 100,
        status: if which < 4 {
            DownloadStatus::Fetching
        } else {
            DownloadStatus::Ready
        },
    }
}

/// How often the watcher reads macOS's count of typed keys, from each press until [`WATCHES`] after it.
const POLL: Duration = Duration::from_millis(25);
const WATCHES: Duration = Duration::from_millis(1600);
/// What the watcher takes off the time of its last reading: macOS shows a key only every half second.
const BEHIND: Duration = Duration::from_millis(550);
/// A reading this long after the one before came late: the main thread waited.
const STALL: Duration = Duration::from_millis(100);
const BEAT: u64 = 500;

/// The Mac's watcher as far as the machine can see it. macOS's count of typed keys changes only on a beat of half a
/// second, at any phase of it. A rise is told as "after the reading before, less 550 ms", after the release that the
/// key's own bit shows and no monitor has told, and not at all when the reading came so late that the key may have
/// been typed during the wait.
#[derive(Debug)]
struct Watcher {
    /// The start of everything, and how long after it the first beat is, in ms.
    epoch: Instant,
    phase: u64,
    keys: Vec<Instant>,
    /// The last reading: when, and how many keys macOS showed.
    last: Option<(Instant, usize)>,
    /// The next reading. None: the count is no longer watched.
    next: Option<Instant>,
    until: Instant,
    /// The last reading that came late, since the press.
    stalled: Option<Instant>,
    /// A press was told and no release since, so a release is owed.
    owed: bool,
    /// The interval between two readings.
    poll: Duration,
}

impl Watcher {
    fn new(epoch: Instant, phase: u64) -> Watcher {
        Watcher {
            epoch,
            phase,
            keys: Vec::new(),
            last: None,
            next: None,
            until: epoch,
            stalled: None,
            owed: false,
            poll: POLL,
        }
    }

    /// The first beat after a key, when macOS starts to show it.
    fn shown_at(&self, key: Instant) -> Instant {
        let key = key.saturating_duration_since(self.epoch).as_millis() as u64;
        let beat = if key < self.phase {
            self.phase
        } else {
            self.phase + ((key - self.phase) / BEAT + 1) * BEAT
        };
        self.epoch + Duration::from_millis(beat)
    }

    fn count(&self, now: Instant) -> usize {
        let shown = |&&key: &&Instant| self.shown_at(key) <= now;
        self.keys.iter().filter(shown).count()
    }

    /// A reading at `now`, with the key `down` or not: what it tells the machine.
    fn read(&mut self, now: Instant, down: bool) -> Vec<Event> {
        let count = self.count(now);
        let Some((at, before)) = self.last else {
            return Vec::new();
        };
        let rose = count > before;
        if now.saturating_duration_since(at) > STALL {
            self.stalled = Some(now);
        }
        self.last = Some((now, count));
        self.next = Some(now + self.poll).filter(|&at| at <= self.until);
        let mut told = Vec::new();
        if rose && !down && std::mem::take(&mut self.owed) {
            told.push(Event::KeyUp);
        }
        let since = at - BEHIND;
        if rose && self.stalled.is_none_or(|late| since >= late) {
            told.push(Event::Typed { since: Some(since) });
        }
        told
    }

    /// A press: what the watch of the press before still had to tell, which comes after this one's `KeyDown`.
    fn pressed(&mut self, now: Instant, seen: bool) -> Vec<Event> {
        let mut before = Vec::new();
        if self.next.is_some() {
            before = self.read(now, true);
        }
        self.until = now + WATCHES;
        self.last = Some((now, self.count(now)));
        self.next = Some(now + self.poll);
        self.stalled = None;
        self.owed = seen;
        before
    }
}

/// The word a dictation is heard as, so that each text can be told apart.
fn word(id: SessionId) -> String {
    format!("k{id}")
}

/// The machine, and the parts as its effects leave them.
struct World {
    machine: Machine,
    now: Instant,
    watcher: Watcher,
    /// The first press of the dictation that a recording belongs to.
    first_press: BTreeMap<SessionId, Instant>,
    /// Recordings the machine was told a key about that was typed at or after that press.
    typed_after: BTreeSet<SessionId>,
    /// Recordings that were thrown away for it.
    typed_away: usize,
    key_state: KeyState,
    /// The microphone says it is live as soon as it is started, as a real one does.
    mic_answers: bool,
    physically_down: bool,
    /// What a machine that follows the rules takes the key to be: held since then.
    held_since: Option<Instant>,
    /// A `CheckKey` is out, and how many answers in a row said "no".
    key_asked: bool,
    misses: u8,
    /// The recording the last press started, and whether that press was the second of a double-tap.
    pressed: Option<(SessionId, bool)>,
    /// A recording that was only tapped. It may be dropped.
    tapped: Option<SessionId>,
    /// Recordings that the microphone has said something about.
    live: BTreeSet<SessionId>,
    stopped_at: BTreeMap<SessionId, Instant>,
    /// Settings or downloads have changed, so there may be nothing that could hear a recording.
    may_be_deaf: bool,
    /// Started, neither stopped nor cancelled, and when.
    recording: Vec<(SessionId, Instant)>,
    /// Stopped, its audio not yet delivered.
    stopping: VecDeque<SessionId>,
    /// `Recognize` not answered, and when it was asked.
    asked: VecDeque<(SessionId, Instant)>,
    asked_ever: BTreeSet<SessionId>,
    /// Inserted and waiting for a final outcome.
    pasting: VecDeque<SessionId>,
    /// Those of them in the paste that the user is asked to make.
    waiting: Vec<SessionId>,
    /// Those that an app has read.
    arrived: BTreeSet<SessionId>,
    /// Pastes that came due under a held key.
    refused: usize,
    issued: Vec<SessionId>,
    esc: bool,
    pill: OverlayState,
    /// Transcripts with words that the machine was given while it asked for them.
    delivered: BTreeSet<SessionId>,
    /// Those of them given soon enough that they must be inserted.
    must: BTreeSet<SessionId>,
    inserted: BTreeMap<SessionId, usize>,
    last_inserted: SessionId,
    quit: bool,
    quit_at: Option<Instant>,
    /// Wake-ups have been missed since then, so the quit may take longer than it should.
    slept_quitting: bool,
    /// `FinishInserting` has been asked for.
    done: bool,
    /// Texts that were handed over during the wait of a quit.
    written_late: usize,
}

/// An answer this long after `Recognize` may or may not be too late.
const SURELY_IN_TIME: Duration = Duration::from_secs(25);

impl World {
    fn new(key_state: KeyState, mic_answers: bool, phase: u64) -> World {
        // Well after the start of the clock, so that a `since` half a second back can be said.
        let now = Instant::now() + Duration::from_secs(60);
        World {
            machine: Machine::new(Settings::default()),
            now,
            watcher: Watcher::new(now, phase),
            first_press: BTreeMap::new(),
            typed_after: BTreeSet::new(),
            typed_away: 0,
            key_state,
            mic_answers,
            physically_down: false,
            held_since: None,
            key_asked: false,
            misses: 0,
            pressed: None,
            tapped: None,
            live: BTreeSet::new(),
            stopped_at: BTreeMap::new(),
            may_be_deaf: false,
            recording: Vec::new(),
            stopping: VecDeque::new(),
            asked: VecDeque::new(),
            asked_ever: BTreeSet::new(),
            pasting: VecDeque::new(),
            waiting: Vec::new(),
            arrived: BTreeSet::new(),
            refused: 0,
            issued: Vec::new(),
            esc: false,
            pill: OverlayState::Hidden,
            delivered: BTreeSet::new(),
            must: BTreeSet::new(),
            inserted: BTreeMap::new(),
            last_inserted: 0,
            quit: false,
            quit_at: None,
            slept_quitting: false,
            done: false,
            written_late: 0,
        }
    }

    /// Gives the machine `event` and does what it asks, then answers its key checks.
    fn deliver(&mut self, event: Event) -> Result<(), TestCaseError> {
        let mut queue = VecDeque::from([event]);
        while let Some(event) = queue.pop_front() {
            self.note(&event);
            let quitting = matches!(event, Event::Quit);
            let wake = matches!(event, Event::Wake);
            let closed = match &event {
                Event::Heard(audio) => Some(audio.id),
                Event::MicLost(id, ..) => Some(*id),
                _ => None,
            };
            let owed = self.owed_to_the_recogniser(&event);
            let cause = event.clone();
            let effects = self.machine.on(event, self.now);
            if self.done {
                prop_assert!(effects.is_empty(), "after FinishInserting: {effects:?}");
                continue;
            }
            if quitting && !self.quit {
                self.quit = true;
                self.quit_at = Some(self.now);
            }
            let ends = effects.contains(&Effect::FinishInserting);
            prop_assert!(
                !ends || effects.last() == Some(&Effect::FinishInserting),
                "not the last: {effects:?}"
            );
            if let Some(id) = owed {
                // Unless the machine had already given up waiting for it.
                prop_assert!(
                    effects.iter().any(
                        |effect| matches!(effect, Effect::Recognize(a, _) if a.id == id)
                            || *effect == Effect::CancelMic(id)
                    ),
                    "the audio of {id} was thrown away: {effects:?}"
                );
            }
            // A second press cancels the tapped recording and starts its own.
            let second = effects
                .iter()
                .any(|effect| matches!(effect, Effect::CancelMic(id) if Some(*id) == self.tapped));
            for effect in effects {
                if let Effect::StartMic(id) = effect
                    && matches!(cause, Event::KeyDown { .. })
                {
                    self.pressed = Some((id, second));
                    let first = self
                        .tapped
                        .filter(|_| second)
                        .and_then(|tapped| self.first_press.get(&tapped).copied());
                    self.first_press.insert(id, first.unwrap_or(self.now));
                }
                self.carry_out(effect, &cause, &mut queue)?;
            }
            // Only now is a microphone that reported closed: the machine may first have given up on it.
            if let Some(id) = closed {
                self.recording.retain(|&(open, _)| open != id);
                self.stopping.retain(|&open| open != id);
            }
            if ends {
                self.check_the_end()?;
            }
            if wake && let Some(at) = self.machine.wake_at() {
                prop_assert!(at > self.now, "woken, and asks for the past");
            }
            self.check()?;
        }
        Ok(())
    }

    /// The recording whose audio `event` brings and that must now be recognised.
    fn owed_to_the_recogniser(&self, event: &Event) -> Option<SessionId> {
        let id = match event {
            Event::Heard(audio) => audio.id,
            Event::MicLost(id, _, Some(audio)) if audio.id == *id => *id,
            _ => return None,
        };
        let open =
            self.recording.iter().any(|&(open, _)| open == id) || self.stopping.contains(&id);
        (open && self.tapped != Some(id) && !self.may_be_deaf && !self.done).then_some(id)
    }

    /// The key counts as up from now.
    fn key_is_up(&mut self) {
        if let Some(since) = self.held_since.take()
            && self.now.saturating_duration_since(since) < TAP
            && let Some((id, false)) = self.pressed
            && self.recording.iter().any(|&(open, _)| open == id)
        {
            self.tapped = Some(id);
        }
    }

    /// What an event tells the parts, before the machine sees it.
    fn note(&mut self, event: &Event) {
        // From `Quit` on the key means nothing.
        let key = matches!(
            event,
            Event::KeyDown { .. } | Event::KeyUp | Event::KeyHeld(_)
        );
        if self.quit && key {
            return;
        }
        match *event {
            Event::KeyDown { release_visible } => {
                // A press while the key counts as down: its release was lost.
                self.key_is_up();
                self.held_since = release_visible.then_some(self.now);
                self.key_asked = false;
                self.misses = 0;
            }
            Event::KeyUp => self.key_is_up(),
            Event::Quit => self.held_since = None,
            Event::KeyHeld(answer) if self.key_asked && self.held_since.is_some() => {
                self.key_asked = false;
                self.misses = if answer == Some(false) {
                    self.misses + 1
                } else {
                    0
                };
                let waited = self.held_since.is_some_and(|since| {
                    self.now.saturating_duration_since(since) >= UNSEEN_RELEASE
                });
                if self.misses >= 2 {
                    self.key_is_up();
                } else if answer.is_none() && waited && self.recording.is_empty() {
                    self.held_since = None;
                }
            }
            Event::MicLive(id) | Event::MicLevel(id, _)
                if self.recording.iter().any(|&(open, _)| open == id) =>
            {
                self.live.insert(id);
            }
            Event::Download(_) | Event::Settings(_) => self.may_be_deaf = true,
            Event::Typed { since } => {
                for &(id, _) in &self.recording {
                    if since.is_none_or(|since| {
                        self.first_press
                            .get(&id)
                            .is_some_and(|&first| since >= first)
                    }) {
                        self.typed_after.insert(id);
                    }
                }
            }
            Event::Transcribed(id, ref result) => {
                if let Some(at) = self.asked.iter().position(|&(asked, _)| asked == id) {
                    let (_, when) = self.asked.remove(at).unwrap_or((id, self.now));
                    if result.as_ref().is_ok_and(|t| !t.is_empty()) && !self.done {
                        self.delivered.insert(id);
                        if self.now.saturating_duration_since(when) <= SURELY_IN_TIME {
                            self.must.insert(id);
                        }
                    }
                }
            }
            Event::Inserted(id, ref outcome) if self.pasting.contains(&id) => {
                match outcome {
                    Inserted::Waiting(_) if !self.waiting.contains(&id) => self.waiting.push(id),
                    Inserted::Waiting(_) => {}
                    _ => self.waiting.retain(|&waiting| waiting != id),
                }
                if matches!(outcome, Inserted::Read | Inserted::Pasted(_)) {
                    self.arrived.insert(id);
                }
                if outcome.is_final() {
                    self.pasting.retain(|&open| open != id);
                }
            }
            _ => {}
        }
    }

    fn carry_out(
        &mut self,
        effect: Effect,
        cause: &Event,
        queue: &mut VecDeque<Event>,
    ) -> Result<(), TestCaseError> {
        let quitting = matches!(cause, Event::Quit);
        match effect {
            Effect::StartMic(id) => {
                prop_assert!(!self.quit, "recording after Quit");
                prop_assert!(!self.issued.contains(&id), "id {id} used twice");
                prop_assert!(
                    self.issued.last().is_none_or(|&last| id > last),
                    "ids do not rise"
                );
                self.issued.push(id);
                self.recording.push((id, self.now));
                if self.mic_answers {
                    queue.push_back(Event::MicLive(id));
                }
            }
            Effect::StopMic(id) => {
                let Some(&(_, started)) = self.recording.iter().find(|&&(open, _)| open == id)
                else {
                    return Err(TestCaseError::fail(format!(
                        "stopped {id}, which was not recording"
                    )));
                };
                // The key went up, or was pressed again, or was twice not there, or time ran out.
                prop_assert!(
                    matches!(cause, Event::KeyDown { .. } | Event::KeyUp)
                        || self.misses >= 2
                        || self.now.saturating_duration_since(started) >= LIMIT,
                    "{id} stopped for no reason, by {cause:?}"
                );
                self.recording.retain(|&(open, _)| open != id);
                self.stopping.push_back(id);
                self.stopped_at.insert(id, self.now);
            }
            Effect::CancelMic(id) => {
                prop_assert!(
                    self.recording.iter().any(|&(open, _)| open == id)
                        || self.stopping.contains(&id),
                    "cancelled {id}, which was not open"
                );
                let since =
                    |at: Option<&Instant>| at.map(|&at| self.now.saturating_duration_since(at));
                let silent = self.recording.iter().any(|(open, started)| {
                    *open == id
                        && !self.live.contains(&id)
                        && since(Some(started)) >= Some(MIC_START_TIMEOUT)
                });
                // The second press of a double-tap, or a tap nobody followed, or typing.
                let tapped = self.tapped == Some(id);
                // Typing ends only what is being recorded. A deadline that has passed may be seen by the reading
                // that brings a key, and is no typing.
                let open = self.recording.iter().any(|&(open, _)| open == id);
                if matches!(cause, Event::Typed { .. })
                    && open
                    && !silent
                    && !tapped
                    && let Some(since) = self.held_since
                    && self.pressed.is_some_and(|(pressed, _)| pressed == id)
                {
                    prop_assert!(
                        self.now.saturating_duration_since(since) <= TYPING_END,
                        "{id} thrown away for typing, though held for longer than typing is"
                    );
                }
                self.typed_away += usize::from(
                    open && !silent
                        && !tapped
                        && !matches!(cause, Event::Cancel)
                        && self.typed_after.contains(&id),
                );
                prop_assert!(
                    matches!(cause, Event::Cancel | Event::Quit)
                        || tapped
                        || self.typed_after.contains(&id)
                        || silent
                        || since(self.stopped_at.get(&id)) >= Some(MIC_STOP_TIMEOUT)
                        || since(self.quit_at.as_ref()) >= Some(QUIT_WAIT),
                    "{id} cancelled for no reason, by {cause:?}"
                );
                self.recording.retain(|&(open, _)| open != id);
                self.stopping.retain(|&open| open != id);
            }
            Effect::ListenForCancel(on) => self.esc = on,
            Effect::CheckKey => {
                self.key_asked = true;
                queue.push_back(Event::KeyHeld(match self.key_state {
                    KeyState::Truthful => Some(self.physically_down),
                    KeyState::Unreadable => None,
                    KeyState::Stuck => Some(true),
                }));
            }
            Effect::Recognize(audio, _) => {
                prop_assert!(
                    self.asked_ever.insert(audio.id),
                    "asked twice for {}",
                    audio.id
                );
                self.asked.push_back((audio.id, self.now));
            }
            Effect::Insert(id, text) => {
                prop_assert!(self.delivered.contains(&id), "inserted {id} out of nowhere");
                prop_assert!(id > self.last_inserted, "{id} after {}", self.last_inserted);
                prop_assert_eq!(text.reveal(), format!("{} ", word(id)));
                let held = self
                    .held_since
                    .is_some_and(|since| self.now.saturating_duration_since(since) < LIMIT);
                prop_assert!(!held, "inserted while the key is held");
                self.last_inserted = id;
                *self.inserted.entry(id).or_default() += 1;
                self.written_late += usize::from(self.quit && !quitting);
                self.pasting.push_back(id);
                // A paste that waits for the user takes the new text with it.
                if !self.waiting.is_empty() {
                    self.waiting.push(id);
                }
            }
            Effect::Show(state) => {
                prop_assert_ne!(&state, &self.pill_before(), "shown twice in a row");
                self.pill = state;
            }
            Effect::FinishInserting => {
                prop_assert!(self.quit, "finished without quitting");
                self.done = true;
            }
        }
        Ok(())
    }

    /// `FinishInserting` comes when nothing is pending, or when the time is over, and no later.
    fn check_the_end(&self) -> Result<(), TestCaseError> {
        let waited = self
            .quit_at
            .map(|at| self.now.saturating_duration_since(at));
        if !self.slept_quitting {
            prop_assert!(waited <= Some(QUIT_WAIT), "waited {waited:?}");
        }
        if waited < Some(QUIT_WAIT) {
            prop_assert!(
                self.stopping.is_empty(),
                "did not wait for the audio of {:?}",
                self.stopping
            );
            for &(id, when) in &self.asked {
                let late = self.now.saturating_duration_since(when) >= RECOGNIZE_TIMEOUT;
                prop_assert!(late, "did not wait for the words of {id}");
            }
        }
        Ok(())
    }

    /// For comparing: a level meter may well show the same pill again, and `Quit` always hides it.
    fn pill_before(&self) -> OverlayState {
        match self.pill {
            OverlayState::Listening { .. }
            | OverlayState::HandsFree { .. }
            | OverlayState::EndingSoon { .. } => OverlayState::NothingHeard,
            OverlayState::Hidden if self.quit => OverlayState::NothingHeard,
            ref state => state.clone(),
        }
    }

    /// What must hold after every step.
    fn check(&self) -> Result<(), TestCaseError> {
        prop_assert!(self.recording.len() <= 1, "two recordings");
        prop_assert_eq!(
            self.esc,
            !self.recording.is_empty(),
            "Esc and the microphone"
        );
        for &(id, started) in &self.recording {
            prop_assert!(
                self.now.saturating_duration_since(started) < LIMIT,
                "{id} records past the limit"
            );
        }
        let listening = matches!(
            self.pill,
            OverlayState::Starting
                | OverlayState::Listening { .. }
                | OverlayState::HandsFree { .. }
                | OverlayState::EndingSoon { .. }
        );
        prop_assert!(
            !listening || !self.recording.is_empty(),
            "the pill says {:?} with a closed microphone",
            self.pill
        );
        // "Copy last text" is the newest text.
        if let Some(&newest) = self.inserted.keys().next_back() {
            let copy = self.machine.last_text().map(Spoken::reveal);
            let expected = word(newest);
            prop_assert_eq!(copy, Some(expected.as_str()));
        }
        if self.done {
            prop_assert_eq!(self.machine.wake_at(), None);
            prop_assert_eq!(&self.pill, &OverlayState::Hidden);
        } else if let Some(at) = self.quit_at {
            prop_assert!(
                self.recording.is_empty() && !self.esc,
                "recording after Quit"
            );
            prop_assert!(
                matches!(self.pill, OverlayState::Writing { .. }),
                "{:?} while quitting",
                self.pill
            );
            let wake = self.machine.wake_at();
            prop_assert!(wake.is_some_and(|wake| wake <= at + QUIT_WAIT), "{wake:?}");
        }
        Ok(())
    }

    /// A reading of the watcher, and what it tells the machine.
    fn read(&mut self) -> Result<(), TestCaseError> {
        for event in self.watcher.read(self.now, self.physically_down) {
            self.deliver(event)?;
        }
        Ok(())
    }

    /// Time passes. Unless the computer slept, every wake-up and every reading on the way happens.
    fn pass(&mut self, time: Duration, slept: bool) -> Result<(), TestCaseError> {
        let target = self.now + time;
        let mut wakes = 0;
        if !slept {
            loop {
                let wake = self.machine.wake_at().filter(|&at| at <= target);
                let read = self.watcher.next.filter(|&at| at <= target);
                if let Some(read) = read.filter(|&read| wake.is_none_or(|wake| read <= wake)) {
                    self.now = self.now.max(read);
                    self.read()?;
                    continue;
                }
                let Some(at) = wake else { break };
                wakes += 1;
                prop_assert!(wakes < 10_000, "woken for ever");
                self.now = self.now.max(at);
                self.deliver(Event::Wake)?;
            }
        }
        self.now = target;
        self.slept_quitting |= slept && self.quit;
        Ok(())
    }

    fn id(&self, pick: Pick, waiting: Option<SessionId>) -> SessionId {
        let newest = self.issued.last().copied();
        match pick {
            Pick::Waiting => waiting.or(newest).unwrap_or(999),
            Pick::Issued(at) if !self.issued.is_empty() => self.issued[at.index(self.issued.len())],
            Pick::Issued(_) | Pick::Foreign => 999,
        }
    }

    /// Nothing is pasted while a key is down: the user is asked to do it.
    fn under_a_held_key(&mut self, id: SessionId, outcome: Inserted) -> Inserted {
        let due = self.pasting.contains(&id)
            && !self.waiting.contains(&id)
            && !self.arrived.contains(&id);
        if due && self.physically_down && matches!(outcome, Inserted::Read | Inserted::Pasted(_)) {
            self.refused += 1;
            Inserted::Waiting(Reason::KeysHeld)
        } else {
            outcome
        }
    }

    fn apply(&mut self, op: &Op) -> Result<(), TestCaseError> {
        let audio = |id| Utterance {
            id,
            pcm: vec![0.1; 160].into(),
        };
        let recording = self.recording.first().map(|&(id, _)| id);
        let event = match *op {
            Op::Press { visible } => {
                self.physically_down = visible;
                let before = self.watcher.pressed(self.now, visible);
                self.deliver(Event::KeyDown {
                    release_visible: visible,
                })?;
                for event in before {
                    self.deliver(event)?;
                }
                return Ok(());
            }
            Op::Type => {
                self.watcher.keys.push(self.now);
                return Ok(());
            }
            Op::Modifier => Event::Typed { since: None },
            Op::Release => {
                self.physically_down = false;
                self.watcher.owed = false;
                Event::KeyUp
            }
            Op::LoseRelease => {
                self.physically_down = false;
                return Ok(());
            }
            Op::Esc => Event::Cancel,
            Op::Quit => Event::Quit,
            Op::MicSound { id, level } => {
                let id = self.id(id, recording);
                if level < 0.0 {
                    Event::MicLive(id)
                } else {
                    Event::MicLevel(id, level)
                }
            }
            Op::MicHeard { id } => {
                let id = self.id(id, self.stopping.front().copied());
                Event::Heard(audio(id))
            }
            Op::MicLost {
                id,
                error,
                audio: caught,
            } => {
                let id = self.id(id, recording.or(self.stopping.front().copied()));
                let error = [
                    MicError::Denied,
                    MicError::NoDevice,
                    MicError::Disconnected,
                    MicError::Failed("x".into()),
                ][usize::from(error % 4)]
                .clone();
                Event::MicLost(id, error, caught.then(|| audio(id)))
            }
            Op::Transcribed { id, kind } => {
                let id = self.id(id, self.asked.front().map(|&(id, _)| id));
                let result = match kind {
                    0 => Ok(Transcript::default()),
                    1 => Err(AsrError::Engine("x".into())),
                    2 => Err(AsrError::NoPack(Lang::HINDI)),
                    _ => Ok(transcript(Lang::ENGLISH, &word(id))),
                };
                Event::Transcribed(id, result)
            }
            Op::Inserted { id, outcome } => {
                let id = self.id(id, self.pasting.front().copied());
                let outcome = match outcome {
                    0 => Inserted::Read,
                    1 => Inserted::Waiting(Reason::NotAllowed),
                    2 => Inserted::OnClipboard(Reason::NotRead),
                    3 => Inserted::OnClipboard(Reason::ReplacedByNext),
                    4 => Inserted::Failed(InsertError::Clipboard("x".into())),
                    5 => Inserted::Pasted(OldClipboard::NotKept),
                    6 => Inserted::Pasted(OldClipboard::NotWanted),
                    _ => Inserted::Pasted(OldClipboard::Restored),
                };
                let outcome = self.under_a_held_key(id, outcome);
                // What waits for the user is one paste: what happens to it happens to all of it.
                let ids = if self.waiting.contains(&id) {
                    self.waiting.clone()
                } else {
                    vec![id]
                };
                for id in ids {
                    self.deliver(Event::Inserted(id, outcome.clone()))?;
                }
                return Ok(());
            }
            Op::KeyHeld(answer) => Event::KeyHeld(answer),
            Op::Download(which) => Event::Download(download(which)),
            Op::Settings(which) => Event::Settings(settings(which)),
            Op::Setup => Event::Setup(SetupEvent::Done),
            Op::Sleep => return Ok(()),
        };
        self.deliver(event)
    }

    /// Lets every deadline pass, with or without answers from the parts.
    fn settle(&mut self, answered: bool) -> Result<(), TestCaseError> {
        for _ in 0..20_000 {
            if answered {
                if let Some(&id) = self.stopping.front() {
                    let pcm = vec![0.1; 160].into();
                    self.deliver(Event::Heard(Utterance { id, pcm }))?;
                }
                if let Some(&(id, _)) = self.asked.front() {
                    let result = Ok(transcript(Lang::ENGLISH, &word(id)));
                    self.deliver(Event::Transcribed(id, result))?;
                }
                if let Some(&id) = self.pasting.front() {
                    let outcome = Inserted::Pasted(OldClipboard::Restored);
                    self.deliver(Event::Inserted(id, outcome))?;
                }
            }
            let wake = self.machine.wake_at();
            if let Some(read) = self.watcher.next
                && wake.is_none_or(|wake| read <= wake)
            {
                self.now = self.now.max(read);
                self.read()?;
                continue;
            }
            let Some(at) = wake else {
                return Ok(());
            };
            self.now = self.now.max(at);
            self.deliver(Event::Wake)?;
        }
        Err(TestCaseError::fail("never stops asking to be woken"))
    }

    fn at_rest(&self) -> Result<(), TestCaseError> {
        prop_assert_eq!(self.machine.wake_at(), None, "asks to be woken");
        prop_assert!(self.recording.is_empty(), "the microphone is open");
        prop_assert!(!self.esc, "Esc is registered");
        prop_assert_eq!(&self.pill, &OverlayState::Hidden);
        for id in &self.must {
            prop_assert_eq!(self.inserted.get(id), Some(&1), "text {} was lost", id);
        }
        prop_assert!(self.inserted.values().all(|&times| times == 1));
        prop_assert_eq!(self.done, self.quit, "the quit never ended");
        Ok(())
    }
}

fn run(
    key_state: KeyState,
    mic_answers: bool,
    steps: &[(u64, Op)],
    answered: bool,
) -> Result<World, TestCaseError> {
    run_at(0, key_state, mic_answers, steps, answered)
}

/// The same, with macOS's beat at `phase`.
fn run_at(
    phase: u64,
    key_state: KeyState,
    mic_answers: bool,
    steps: &[(u64, Op)],
    answered: bool,
) -> Result<World, TestCaseError> {
    let mut world = World::new(key_state, mic_answers, phase);
    for (wait, op) in steps {
        world.pass(Duration::from_millis(*wait), matches!(op, Op::Sleep))?;
        world.apply(op)?;
    }
    world.settle(answered)?;
    world.at_rest()?;
    Ok(world)
}

fn key_state() -> impl Strategy<Value = KeyState> {
    prop_oneof![
        6 => Just(KeyState::Truthful),
        2 => Just(KeyState::Unreadable),
        1 => Just(KeyState::Stuck),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3_000, ..ProptestConfig::default() })]

    #[test]
    fn whatever_happens_it_comes_to_rest_with_no_text_lost(
        key_state in key_state(),
        steps in prop::collection::vec((wait(), op()), 1..50),
        mic_answers in prop::bool::weighted(0.85),
        answered in any::<bool>(),
    ) {
        run(key_state, mic_answers, &steps, answered)?;
    }

    #[test]
    fn whatever_is_typed_meanwhile_it_comes_to_rest_with_no_text_lost(
        key_state in key_state(),
        steps in prop::collection::vec((wait(), op_with_typing()), 1..50),
        mic_answers in prop::bool::weighted(0.85),
        answered in any::<bool>(),
        phase in 0u64..BEAT,
    ) {
        run_at(phase, key_state, mic_answers, &steps, answered)?;
    }
}

/// Runs made mostly of whole dictations, so that texts really do pile up behind each other.
#[derive(Clone, Debug)]
struct Dictation {
    hands_free: bool,
    held: u64,
    after: u64,
    /// What the parts report while the key is down, and after it.
    during: Vec<(u64, Op)>,
    answers: Vec<(u64, Op)>,
}

fn answer() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => pick().prop_map(|id| Op::MicHeard { id }),
        4 => (pick(), 0u8..9).prop_map(|(id, kind)| Op::Transcribed { id, kind: kind.max(2) + 1 }),
        3 => (pick(), 0u8..8).prop_map(|(id, outcome)| Op::Inserted { id, outcome }),
        // Mostly the paste goes well.
        2 => Just(Op::Inserted { id: Pick::Waiting, outcome: 0 }),
        2 => Just(Op::Inserted { id: Pick::Waiting, outcome: 7 }),
    ]
}

fn dictation() -> impl Strategy<Value = Dictation> {
    (
        prop::bool::weighted(0.25),
        310u64..3_000,
        0u64..900,
        prop::collection::vec((0u64..400, answer()), 0..4),
        prop::collection::vec((0u64..800, answer()), 0..5),
    )
        .prop_map(|(hands_free, held, after, during, answers)| Dictation {
            hands_free,
            held,
            after,
            during,
            answers,
        })
}

fn steps_of(dictations: &[Dictation]) -> Vec<(u64, Op)> {
    let press = Op::Press { visible: true };
    let mut steps = Vec::new();
    for dictation in dictations {
        if dictation.hands_free {
            steps.extend([
                (dictation.after, press.clone()),
                (100, Op::Release),
                (100, press.clone()),
                (100, Op::Release),
                (dictation.held, press.clone()),
                (100, Op::Release),
            ]);
        } else {
            steps.push((dictation.after, press.clone()));
            steps.extend(dictation.during.iter().cloned());
            steps.push((dictation.held, Op::Release));
        }
        steps.extend(dictation.answers.iter().cloned());
    }
    steps
}

/// A quit somewhere in a row of dictations, and what still arrives after it: mostly the parts answering, and
/// sometimes anything at all.
fn a_quit_among_dictations() -> impl Strategy<Value = Vec<(u64, Op)>> {
    let row = prop::collection::vec(dictation(), 1..4);
    let late = prop_oneof![5 => answer(), 1 => op()];
    let after = prop::collection::vec((0u64..1_200, late), 0..6);
    (row, any::<Index>(), 0u64..900, after).prop_map(|(dictations, at, wait, after)| {
        let mut steps = steps_of(&dictations);
        steps.truncate(at.index(steps.len() + 1));
        steps.push((wait, Op::Quit));
        steps.extend(after);
        steps
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1_500, ..ProptestConfig::default() })]

    #[test]
    fn quitting_among_dictations_loses_nothing_that_is_written_in_time(
        steps in a_quit_among_dictations(),
        answered in any::<bool>(),
    ) {
        run(KeyState::Truthful, true, &steps, answered)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1_500, ..ProptestConfig::default() })]

    #[test]
    fn dictations_in_quick_succession_are_inserted_in_order(
        dictations in prop::collection::vec(dictation(), 1..8),
        answered in any::<bool>(),
    ) {
        run(KeyState::Truthful, true, &steps_of(&dictations), answered)?;
    }
}

/// The generator is only worth something if it gets somewhere.
#[test]
fn the_random_runs_reach_inserts_and_quits() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let strategy = prop::collection::vec((wait(), op()), 1..50);
    let (mut inserted, mut recorded, mut queued, mut limit) = (0, 0, 0, 0);
    for _ in 0..300 {
        let steps = strategy
            .new_tree(&mut runner)
            .map(|tree| tree.current())
            .unwrap_or_default();
        let Ok(world) = run(KeyState::Truthful, true, &steps, true) else {
            panic!("a run failed: {steps:?}");
        };
        inserted += world.inserted.len();
        recorded += world.issued.len();
        queued += usize::from(world.inserted.len() > 1);
        limit += usize::from(steps.iter().any(|&(wait, _)| wait >= 250_000));
    }
    assert!(recorded > 1_000, "{recorded}");
    assert!(inserted > 300, "{inserted}");
    assert!(queued > 50, "{queued}");
    assert!(limit > 20, "{limit}");
}

#[test]
fn the_runs_with_typing_reach_recordings_thrown_away_for_it() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let strategy = (
        prop::collection::vec((wait(), op_with_typing()), 1..50),
        0u64..BEAT,
    );
    let (mut inserted, mut typed) = (0, 0);
    for _ in 0..600 {
        let (steps, phase) = strategy
            .new_tree(&mut runner)
            .map(|tree| tree.current())
            .unwrap_or_default();
        let world = run_at(phase, KeyState::Truthful, true, &steps, true)
            .unwrap_or_else(|why| panic!("{why}\n{steps:?}"));
        inserted += world.inserted.len();
        typed += world.typed_away;
    }
    eprintln!("inserted {inserted}, thrown away for typing {typed}");
    assert!(typed > 100, "{typed}");
    assert!(inserted > 300, "{inserted}");
}

#[test]
fn the_random_quits_wait_for_what_is_being_written() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let strategy = a_quit_among_dictations();
    let mut written_late = 0;
    for _ in 0..600 {
        let steps = strategy
            .new_tree(&mut runner)
            .map(|tree| tree.current())
            .unwrap_or_default();
        let world = run(KeyState::Truthful, true, &steps, true)
            .unwrap_or_else(|why| panic!("{why}\n{steps:?}"));
        written_late += world.written_late;
    }
    assert!(written_late > 100, "{written_late}");
}

#[test]
fn the_quick_dictations_reach_a_paste_under_a_held_key() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let strategy = prop::collection::vec(dictation(), 1..8);
    let (mut inserted, mut refused) = (0, 0);
    for _ in 0..300 {
        let dictations = strategy
            .new_tree(&mut runner)
            .map(|tree| tree.current())
            .unwrap_or_default();
        let world = run(KeyState::Truthful, true, &steps_of(&dictations), true)
            .unwrap_or_else(|why| panic!("{why}\n{dictations:?}"));
        inserted += world.inserted.len();
        refused += world.refused;
    }
    assert!(inserted > 600, "{inserted}");
    assert!(refused > 30, "{refused}");
}

/// The run that once had the first text go out twice: no release is ever seen, three presses, the first text read
/// and then given up, and the app quits.
#[test]
fn the_run_that_sent_a_text_twice() {
    let press = Op::Press { visible: false };
    let heard = Op::MicHeard { id: Pick::Waiting };
    let written = Op::Transcribed {
        id: Pick::Waiting,
        kind: 3,
    };
    let inserted = |outcome| Op::Inserted {
        id: Pick::Waiting,
        outcome,
    };
    let steps = [
        press.clone(),
        heard.clone(),
        press.clone(),
        written.clone(),
        heard,
        written,
        press,
        inserted(0),
        inserted(2),
        Op::Quit,
    ]
    .map(|op| (0, op));
    let world = run(KeyState::Truthful, false, &steps, false).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(world.inserted, BTreeMap::from([(1, 1), (2, 1)]));
    assert!(world.done);
}

// ---------------------------------------------------------------------------------------------------------------
// Typing, then speaking
// ---------------------------------------------------------------------------------------------------------------

/// Six keys typed, the last of them `gap` ms before the first press, `between` ms apart.
fn typing_then(world: &mut World, gap: u64, between: u64) {
    let press = world.now + Duration::from_millis(2_000);
    for n in 0..6 {
        world
            .watcher
            .keys
            .push(press - Duration::from_millis(gap + n * between));
    }
}

/// A word is typed and at once the key is held, at every phase of the beat and every gap: the words arrive. And a
/// double-tap starts hands-free, whatever was typed before it.
#[test]
fn whoever_types_and_at_once_speaks_is_heard_at_every_phase_of_the_beat() {
    let press = Op::Press { visible: true };
    let mut runs = 0;
    for phase in (0..BEAT).step_by(20) {
        for gap in (0..=600).step_by(20) {
            // The readings are not always exactly 25 ms apart.
            for (between, poll) in [(80, 25), (200, 32)] {
                let told =
                    format!("phase {phase}, gap {gap}, {between} ms between, {poll} ms readings");
                for held in [310, 800, 2_000] {
                    let mut world = World::new(KeyState::Truthful, true, phase);
                    world.watcher.poll = Duration::from_millis(poll);
                    typing_then(&mut world, gap, between);
                    let steps = [(2_000, press.clone()), (held, Op::Release)];
                    for (wait, op) in &steps {
                        world.pass(Duration::from_millis(*wait), false).unwrap();
                        world.apply(op).unwrap();
                    }
                    world.settle(true).unwrap();
                    assert_eq!(world.typed_away, 0, "held {held}: {told}");
                    assert_eq!(world.inserted.len(), 1, "words lost, held {held}: {told}");
                    runs += 1;
                }
                for (tap, pause, second) in [
                    (80, 80, 80),
                    (200, 300, 200),
                    (80, 300, 200),
                    (200, 80, 80),
                    (140, 190, 140),
                ] {
                    let mut world = World::new(KeyState::Truthful, true, phase);
                    world.watcher.poll = Duration::from_millis(poll);
                    typing_then(&mut world, gap, between);
                    let steps = [
                        (2_000, press.clone()),
                        (tap, Op::Release),
                        (pause, press.clone()),
                        (second, Op::Release),
                    ];
                    for (wait, op) in &steps {
                        world.pass(Duration::from_millis(*wait), false).unwrap();
                        world.apply(op).unwrap();
                    }
                    // Long after the reading that could still tell of the word typed before.
                    world.pass(Duration::from_millis(1_800), false).unwrap();
                    assert!(
                        matches!(world.pill, OverlayState::HandsFree { .. }),
                        "hands-free refused ({tap}/{pause}/{second}): {:?}, {told}",
                        world.pill
                    );
                    world.apply(&press).unwrap();
                    world.apply(&Op::Release).unwrap();
                    world.settle(true).unwrap();
                    assert_eq!(
                        world.inserted.len(),
                        1,
                        "words lost ({tap}/{pause}/{second}): {told}"
                    );
                    runs += 1;
                }
            }
        }
    }
    assert_eq!(runs, 25 * 31 * 2 * 8);
}
