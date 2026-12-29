use std::collections::VecDeque;

use crate::{
    Event, EventSender, InsertError, Inserted, Inserter, OldClipboard, Reason, SessionId, Spoken,
};

/// What the next pastes do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakePaste {
    /// The app reads the text, and the clipboard ends up as given.
    Reads(OldClipboard),
    /// Nobody reads it: the user is told to paste by hand. `give_up` ends it.
    Blocked(Reason),
    /// The clipboard refuses the text.
    Fails,
    /// Says nothing; the test sends outcomes itself with `outcome`.
    Silent,
}

/// An app in front that takes, or refuses, what is pasted. Like the Mac's inserter it drops no text: what waits
/// for the user goes along with the next one. `insert` only takes a text. The paste begins on the next
/// [`turn`](FakeInserter::turn), so a `finish` that comes first leaves the text on the clipboard.
pub struct FakeInserter {
    events: EventSender,
    pub next: FakePaste,
    /// Everything that was inserted, in order.
    pub inserted: Vec<(SessionId, Spoken)>,
    /// Texts whose outcome is not final yet.
    pub waiting: VecDeque<(SessionId, Reason)>,
    /// Taken by `insert` and not started on.
    queued: VecDeque<SessionId>,
    /// The user's keys are down: nothing is pasted.
    pub keys_held: bool,
    /// What `finish` left on the clipboard for the user to paste, oldest first.
    pub left: Vec<SessionId>,
    /// What "Copy last text" put on the clipboard.
    pub copied: Vec<Spoken>,
    /// The last word on `restore_clipboard`.
    pub restores: bool,
    /// `finish` was called.
    pub finished: bool,
}

impl FakeInserter {
    pub fn new(events: EventSender) -> FakeInserter {
        FakeInserter {
            events,
            next: FakePaste::Reads(OldClipboard::Restored),
            inserted: Vec::new(),
            waiting: VecDeque::new(),
            queued: VecDeque::new(),
            keys_held: false,
            left: Vec::new(),
            copied: Vec::new(),
            restores: true,
            finished: false,
        }
    }

    pub fn outcome(&mut self, id: SessionId, outcome: Inserted) {
        if outcome.is_final() {
            self.waiting.retain(|&(waiting, _)| waiting != id);
        }
        (self.events)(Event::Inserted(id, outcome));
    }

    /// The inserter's next turn: it begins the paste of what it has taken.
    pub fn turn(&mut self) {
        while let Some(id) = self.queued.pop_front() {
            self.paste(id);
        }
    }

    fn paste(&mut self, id: SessionId) {
        if self.next == FakePaste::Silent {
            return;
        }
        // What waits for the user is pasted with this text, in one paste. Words whose keys were sent and that
        // nothing read may be in the app already: they stay on the clipboard and are not typed again.
        let mut ids = Vec::new();
        for (earlier, reason) in std::mem::take(&mut self.waiting) {
            if reason == Reason::NotRead {
                self.outcome(earlier, Inserted::OnClipboard(reason));
            } else {
                ids.push(earlier);
            }
        }
        ids.push(id);
        let next = match self.next {
            FakePaste::Reads(_) if self.keys_held => FakePaste::Blocked(Reason::KeysHeld),
            ref next => next.clone(),
        };
        for id in ids {
            match next {
                FakePaste::Reads(old) => {
                    let old = if self.restores {
                        old
                    } else {
                        OldClipboard::NotWanted
                    };
                    self.outcome(id, Inserted::Read);
                    self.outcome(id, Inserted::Pasted(old));
                }
                FakePaste::Blocked(reason) => {
                    self.waiting.push_back((id, reason));
                    self.outcome(id, Inserted::Waiting(reason));
                }
                FakePaste::Fails => {
                    let error = InsertError::Clipboard("busy".into());
                    self.outcome(id, Inserted::Failed(error));
                }
                FakePaste::Silent => {}
            }
        }
    }

    /// The user pastes by hand, which reads all that waits: it is on the clipboard as one text.
    pub fn read_waiting(&mut self) {
        let waiting: Vec<SessionId> = self.waiting.iter().map(|&(id, _)| id).collect();
        for id in waiting {
            self.outcome(id, Inserted::Read);
            self.outcome(id, Inserted::Pasted(OldClipboard::Restored));
        }
    }

    /// The 8 seconds are over, or another app came in front: every waiting text stays on the clipboard.
    pub fn give_up(&mut self) {
        while let Some((id, reason)) = self.waiting.front().copied() {
            self.outcome(id, Inserted::OnClipboard(reason));
        }
    }
}

impl Inserter for FakeInserter {
    fn insert(&mut self, id: SessionId, text: &Spoken) {
        self.inserted.push((id, text.clone()));
        self.queued.push_back(id);
    }

    fn copy(&mut self, text: &Spoken) {
        while let Some((earlier, _)) = self.waiting.front().copied() {
            self.outcome(earlier, Inserted::OnClipboard(Reason::ReplacedByNext));
        }
        self.copied.push(text.clone());
    }

    fn restore_clipboard(&mut self, on: bool) {
        self.restores = on;
    }

    fn finish(&mut self) {
        self.finished = true;
        let waiting = self.waiting.drain(..).map(|(id, _)| id);
        self.left = waiting.chain(self.queued.drain(..)).collect();
    }
}
