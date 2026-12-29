//! Messages on the pill: how long each stays, and which may hide which.
//!
//! While a recording runs the pill shows the recording, never a message. A warning that arrives then is kept and
//! shown when the recording ends; good news about an older dictation is dropped, because the user has moved on.
//! Without a recording, good news cannot replace a warning.

use std::time::{Duration, Instant};

use crate::{Lang, OverlayState, SessionId};

const DONE: Duration = Duration::from_millis(1200);
const NOTHING_HEARD: Duration = Duration::from_millis(1500);
const CANCELLED: Duration = Duration::from_millis(900);
const PROBLEM: Duration = Duration::from_secs(3);
const MIC_DENIED: Duration = Duration::from_secs(5);
const REPLACED: Duration = Duration::from_secs(3);
const DOWNLOADING: Duration = Duration::from_millis(2500);
/// "Press ⌘V" once the inserter has given up: the text is still on the clipboard.
const AFTER_GIVING_UP: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Info,
    Warning,
}

/// A message, and how long it wants to stay.
#[derive(Clone, Debug)]
pub(super) struct Message {
    state: OverlayState,
    rank: Rank,
    stays: Duration,
    /// The dictation it is about, when the message can be taken back.
    about: Option<SessionId>,
}

impl Message {
    fn new(state: OverlayState, rank: Rank, stays: Duration) -> Message {
        Message {
            state,
            rank,
            stays,
            about: None,
        }
    }

    pub(super) fn info(state: OverlayState) -> Message {
        let stays = match state {
            OverlayState::Done { .. } => DONE,
            OverlayState::NothingHeard => NOTHING_HEARD,
            _ => CANCELLED,
        };
        Message::new(state, Rank::Info, stays)
    }

    /// Something went wrong, or the user has to do something.
    pub(super) fn warning(state: OverlayState) -> Message {
        let stays = match state {
            OverlayState::MicDenied => MIC_DENIED,
            OverlayState::EarlierCopyReplaced => REPLACED,
            OverlayState::Downloading { .. } => DOWNLOADING,
            _ => PROBLEM,
        };
        Message::new(state, Rank::Warning, stays)
    }

    /// "Press ⌘V to paste" while the inserter still waits for it, for at most `stays`.
    pub(super) fn press_to_paste(id: SessionId, stays: Duration) -> Message {
        Message {
            about: Some(id),
            ..Message::new(OverlayState::PressToPaste, Rank::Warning, stays)
        }
    }

    pub(super) fn left_on_clipboard(id: SessionId) -> Message {
        Message::press_to_paste(id, AFTER_GIVING_UP)
    }
}

#[derive(Debug)]
pub(super) struct Pill {
    /// What the pill shows now.
    shown: OverlayState,
    message: Option<(Message, Instant)>,
    /// A warning that arrived during a recording.
    kept: Option<Message>,
}

impl Default for Pill {
    fn default() -> Pill {
        Pill {
            shown: OverlayState::Hidden,
            message: None,
            kept: None,
        }
    }
}

impl Pill {
    pub(super) fn post(&mut self, message: Message, recording: bool, now: Instant) {
        if recording {
            if message.rank == Rank::Warning {
                self.kept = Some(message);
            }
        } else if self
            .message
            .as_ref()
            .is_none_or(|(current, until)| message.rank >= current.rank || *until <= now)
        {
            let until = now + message.stays;
            self.message = Some((message, until));
        }
    }

    /// Takes back what was said about `id`.
    pub(super) fn retract(&mut self, id: SessionId) {
        if self
            .message
            .as_ref()
            .is_some_and(|(m, _)| m.about == Some(id))
        {
            self.message = None;
        }
        if self.kept.as_ref().is_some_and(|m| m.about == Some(id)) {
            self.kept = None;
        }
    }

    /// The user has moved on to a new dictation, and has seen what was showing. A warning that was never
    /// shown stays for later: the second press of a double-tap is such a start.
    pub(super) fn recording_starts(&mut self) {
        self.message = None;
    }

    /// What was kept back is shown now.
    pub(super) fn recording_ends(&mut self, now: Instant) {
        if let Some(message) = self.kept.take() {
            self.post(message, false, now);
        }
    }

    /// Updates a "Hindi 62%" that is showing or kept back. None takes it away.
    pub(super) fn update_download(&mut self, news: impl Fn(Lang) -> Option<OverlayState>) {
        // False: there is nothing left to say.
        let update = |message: &mut Message| match message.state {
            OverlayState::Downloading { lang, .. } => match news(lang) {
                Some(state) => {
                    message.state = state;
                    true
                }
                None => false,
            },
            _ => true,
        };
        if self.message.as_mut().is_some_and(|(m, _)| !update(m)) {
            self.message = None;
        }
        if self.kept.as_mut().is_some_and(|m| !update(m)) {
            self.kept = None;
        }
    }

    pub(super) fn expire(&mut self, now: Instant) {
        if self
            .message
            .as_ref()
            .is_some_and(|(_, until)| *until <= now)
        {
            self.message = None;
        }
    }

    pub(super) fn expires_at(&self) -> Option<Instant> {
        self.message.as_ref().map(|(_, until)| *until)
    }

    pub(super) fn message(&self) -> Option<&OverlayState> {
        self.message.as_ref().map(|(m, _)| &m.state)
    }

    /// Whether `state` must be sent to the overlay, and remembers it. Elapsed times alone do not make a new
    /// state, unless `meter` says the level meter just moved.
    pub(super) fn shows(&mut self, state: &OverlayState, meter: bool) -> bool {
        let new = meter || !same(&self.shown, state);
        if new {
            self.shown = state.clone();
        }
        new
    }
}

/// The same pill, apart from the clock on it.
fn same(a: &OverlayState, b: &OverlayState) -> bool {
    use OverlayState::{EndingSoon, HandsFree, Listening, Writing};
    match (a, b) {
        (Writing { .. }, Writing { .. }) => true,
        (Listening { level: a, .. }, Listening { level: b, .. })
        | (EndingSoon { level: a, .. }, EndingSoon { level: b, .. }) => a == b,
        (
            HandsFree {
                level: a, keys: k, ..
            },
            HandsFree {
                level: b, keys: l, ..
            },
        ) => a == b && k == l,
        _ => a == b,
    }
}
