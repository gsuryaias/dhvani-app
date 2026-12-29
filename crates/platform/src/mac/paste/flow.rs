//! The timing rules of pasting (plan/03-architecture.md, "Paste, step by step"), free of AppKit, so that
//! they can be tested with a made-up clock and a made-up clipboard.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dhvani_core::{InsertError, Inserted, OldClipboard, Reason, SessionId, Spoken};

/// How long the user's modifier keys may stay down before the paste keys are given up.
pub(crate) const KEYS_WAIT: Duration = Duration::from_secs(1);
/// Command stays down this long after V: some apps ask the keyboard, not the event.
pub(crate) const COMMAND_HOLD: Duration = Duration::from_millis(100);
/// macOS reports only the first read, which may not be the app's, so wait this long after it.
pub(crate) const SETTLE_AFTER_READ: Duration = Duration::from_secs(1);
/// Keys sent and nothing read for this long: tell the user to paste by hand.
pub(crate) const UNREAD_AFTER_SEND: Duration = Duration::from_millis(1500);
/// With no keys sent, a read sooner than this is no paste by hand but a program watching the clipboard: no
/// one reads the pill and presses Command+V this fast.
pub(crate) const BY_HAND_AFTER: Duration = Duration::from_secs(1);
/// Unread for this long: the text becomes ordinary clipboard text and nothing is put back.
pub(crate) const GIVE_UP: Duration = Duration::from_secs(8);
/// Keys that come late are sent only once the modifiers have been up this long, so that a Command+V the user
/// presses as they let go is seen first.
pub(crate) const UP_BEFORE_LATE_KEYS: Duration = Duration::from_millis(300);
/// Longer than any dictation lasts: modifiers still down after this are not coming up.
pub(crate) const HELD_LIMIT: Duration = Duration::from_secs(360);
/// How often a copy of the clipboard starts again because something else was copied meanwhile.
const SAVE_AGAIN: u8 = 3;
/// How long a text waits for the system to say what is in front, when it gave no answer.
pub(crate) const LOOK_FOR: Duration = Duration::from_millis(500);

/// Whether the paste keys may be sent now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Allowed,
    NotAllowed,
    /// It is Dhvani, the lock screen, or an app nothing is pasted into.
    Nowhere,
}

/// The system gave no answer about the app in front, or two that do not fit. It says which, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unclear(pub(crate) &'static str);

/// What the rules need from the Mac. No call waits for anything.
pub(crate) trait Desk {
    /// What the user had copied.
    type Saved;

    /// The process in front.
    fn front(&mut self) -> Result<i32, Unclear>;
    /// Whether the paste keys may go to `app`, which [`front`](Desk::front) has just named. Asked about that one
    /// process, so that the two answers are never about different apps.
    fn target(&mut self, app: i32) -> Result<Target, Unclear>;
    fn modifiers_down(&mut self) -> bool;
    fn change_count(&mut self) -> isize;
    /// Starts a copy of the clipboard, which [`save_step`](Desk::save_step) takes a piece at a time.
    fn begin_save(&mut self);
    /// Reads a little more. None: there is more to read. Some(None): it cannot all be kept, because it is
    /// too big or too slow, or reading it would raise a question.
    fn save_step(&mut self) -> Option<Option<Self::Saved>>;
    /// Puts `text` on the clipboard as a promise that notes when it is asked for. Returns the change count.
    fn promise(&mut self, text: &str) -> Result<isize, String>;
    /// When the promised text was first asked for, since the last `promise`.
    fn read_at(&mut self) -> Option<Instant>;
    fn restore(&mut self, saved: &Self::Saved);
    /// Puts `text` on the clipboard as ordinary text, with the same private marks. Returns the change count.
    fn plain(&mut self, text: &str) -> Result<isize, String>;
    /// Command down, V down, V up.
    fn press_paste(&mut self);
    fn release_command(&mut self);
}

/// What one paste carries.
struct Job {
    /// One text, or several that never reached an app and were joined so that none is lost.
    ids: Vec<SessionId>,
    text: Spoken,
    /// The process that was in front when they were ready, or at the first turn after that the system could say.
    /// Their words are typed nowhere else.
    app: Option<i32>,
    /// Since when a lookup for this text has had no answer.
    unsure: Option<Instant>,
}

impl Job {
    fn add(&mut self, next: Job) {
        self.text = joined(&self.text, &next.text);
        self.ids.extend(next.ids);
    }
}

/// Two dictations as one text, with a space between them unless one is there.
fn joined(first: &Spoken, second: &Spoken) -> Spoken {
    let (first, second) = (first.reveal(), second.reveal());
    let there = first.ends_with(char::is_whitespace) || second.starts_with(char::is_whitespace);
    let space = if there { "" } else { " " };
    Spoken::new(format!("{first}{space}{second}"))
}

/// What is known about the keys when a text is about to go on the clipboard.
#[derive(Clone, Copy)]
enum Press {
    /// Ask what is in front just before writing. Only for a text that is not on the clipboard yet, so that
    /// waiting for an answer leaves nothing half done.
    Ask,
    /// Asked in this turn already, with this answer: why the keys may not go, if they may not.
    Answered(Option<Reason>),
}

/// Keys still to be sent: the modifiers were down when the text was ready.
struct LateKeys {
    since: Instant,
    /// Since when the modifiers have all been up.
    up: Option<Instant>,
}

enum Stage {
    Idle,
    /// Waiting for the user's modifier keys to come up.
    Keys {
        job: Job,
        since: Instant,
    },
    /// Copying the clipboard before the text takes its place.
    Saving {
        job: Job,
        refused: Option<Reason>,
        /// The change count the copy began at.
        count: isize,
        /// How many times it has started again.
        again: u8,
    },
    /// The system could not say what is in front. Nothing is written until the next turn has asked again.
    Unsure {
        job: Job,
        since: Instant,
    },
    /// The keys are sent and nothing has read the text yet.
    Sent {
        job: Job,
        sent: Instant,
        promised: Instant,
    },
    /// The user was told to paste by hand.
    Waiting {
        job: Job,
        promised: Instant,
        reason: Reason,
        /// Some while the keys may still be sent.
        late: Option<LateKeys>,
    },
    /// Read. The app may still be about to read it too.
    Read {
        job: Job,
        read: Instant,
        promised: Instant,
        /// No keys were sent, so this read may be a clipboard manager's and the user's paste still to come.
        unsent: bool,
    },
}

/// What goes back on the clipboard once the paste over it is done.
enum Before<S> {
    /// What the user had copied. None: it was not kept.
    Theirs(Option<S>),
    /// Our own words that no app has had. They stand in its place, and keeping them reads nothing.
    Ours(Spoken),
}

/// Our hold on the clipboard. It lasts from the first promise until what the user had is back, and, once our
/// own words have been left there, until something else is copied.
struct Chain<S> {
    /// The change count of our last write. Any other count means somebody else wrote.
    count: isize,
    before: Before<S>,
    /// Whether putting back was wanted when this paste began.
    restore: bool,
}

pub(crate) struct Flow<D: Desk> {
    pub(crate) desk: D,
    stage: Stage,
    queue: VecDeque<Job>,
    chain: Option<Chain<D::Saved>>,
    command_up: Option<Instant>,
    /// Nothing new starts before this, because an app may still be about to read.
    not_before: Option<Instant>,
    restore: bool,
    out: Vec<(SessionId, Inserted)>,
}

impl<D: Desk> Flow<D> {
    pub(crate) fn new(desk: D) -> Flow<D> {
        Flow {
            desk,
            stage: Stage::Idle,
            queue: VecDeque::new(),
            chain: None,
            command_up: None,
            not_before: None,
            restore: true,
            out: Vec::new(),
        }
    }

    /// Takes the text. The timer's next turn begins the paste, never this call: on a quit the state machine sends
    /// one more text and says `finish` at once, and that text must be left on the clipboard, not typed into
    /// whatever window is in front by then.
    pub(crate) fn insert(&mut self, id: SessionId, text: Spoken) {
        let app = self
            .desk
            .front()
            .inspect_err(|why| {
                tracing::info!(case = why.0, "cannot tell what is in front as a text comes")
            })
            .ok();
        self.queue.push_back(Job {
            ids: vec![id],
            text,
            app,
            unsure: None,
        });
    }

    pub(crate) fn set_restore(&mut self, on: bool) {
        self.restore = on;
    }

    /// Whether `step` still has something to do later.
    pub(crate) fn busy(&self) -> bool {
        !matches!(self.stage, Stage::Idle) || !self.queue.is_empty() || self.command_up.is_some()
    }

    /// The outcomes since the last call.
    pub(crate) fn take(&mut self) -> Vec<(SessionId, Inserted)> {
        std::mem::take(&mut self.out)
    }

    /// Does everything that is due at `now`.
    pub(crate) fn step(&mut self, now: Instant) {
        if self.command_up.is_some_and(|due| now >= due) {
            self.command_up = None;
            self.desk.release_command();
        }
        self.name_apps();
        while self.advance(now) {}
    }

    /// A text that came while nobody could say what was in front is meant for what is there at the next turn
    /// that can, whether it is still in line or already on its way to the clipboard.
    fn name_apps(&mut self) {
        let on_its_way = match &mut self.stage {
            Stage::Keys { job, .. } | Stage::Saving { job, .. } | Stage::Unsure { job, .. } => {
                Some(job)
            }
            _ => None,
        };
        let mut unnamed = on_its_way
            .into_iter()
            .chain(&mut self.queue)
            .filter(|job| job.app.is_none())
            .peekable();
        if unnamed.peek().is_some()
            && let Ok(front) = self.desk.front()
        {
            for job in unnamed {
                job.app = Some(front);
            }
        }
    }

    /// Why the keys may not go now, for this text. Nothing is decided without an answer about one and the same
    /// process.
    fn aim(&mut self, job: &mut Job) -> Result<Option<Reason>, Unclear> {
        let front = self.desk.front()?;
        let target = self.desk.target(front)?;
        job.unsure = None;
        let meant = *job.app.get_or_insert(front);
        Ok(match target {
            // Another app than the one the words were meant for is no target either.
            Target::Allowed => (meant != front).then_some(Reason::NoTarget),
            Target::NotAllowed => Some(Reason::NotAllowed),
            Target::Nowhere => Some(Reason::NoTarget),
        })
    }

    /// Whether a lookup without an answer is worth another turn. Says which case it was, and when it gives up.
    fn look_later(now: Instant, job: &mut Job, why: Unclear) -> bool {
        let since = *job.unsure.get_or_insert_with(|| {
            tracing::info!(case = why.0, "cannot tell what is in front, looking again");
            now
        });
        let again = now.duration_since(since) < LOOK_FOR;
        if !again {
            job.unsure = None;
            tracing::warn!(case = why.0, "cannot tell what is in front, giving up");
        }
        again
    }

    /// One change of stage, if one is due.
    fn advance(&mut self, now: Instant) -> bool {
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Idle => {
                if self.not_before.is_some_and(|due| now < due) {
                    return false;
                }
                let Some(job) = self.queue.pop_front() else {
                    return false;
                };
                self.not_before = None;
                self.stage = Stage::Keys { job, since: now };
                true
            }
            Stage::Keys { mut job, since } => {
                if !self.desk.modifiers_down() {
                    self.paste(now, job, Press::Ask);
                } else if now.duration_since(since) >= KEYS_WAIT {
                    self.paste(now, job, Press::Answered(Some(Reason::KeysHeld)));
                } else {
                    // The half second for an answer starts again once they are up.
                    job.unsure = None;
                    self.stage = Stage::Keys { job, since };
                    return false;
                }
                true
            }
            Stage::Unsure { job, since } => {
                // One turn on, the system may know.
                if now <= since {
                    self.stage = Stage::Unsure { job, since };
                    return false;
                }
                self.stage = Stage::Keys { job, since: now };
                true
            }
            Stage::Saving {
                job,
                refused,
                count,
                again,
            } => {
                let mut read = None;
                if self.desk.change_count() == count {
                    let Some(kept) = self.desk.save_step() else {
                        self.stage = Stage::Saving {
                            job,
                            refused,
                            count,
                            again,
                        };
                        return false;
                    };
                    read = Some(kept);
                }
                let changed = self.desk.change_count();
                let kept = match read {
                    Some(kept) if changed == count => kept,
                    // Something was copied while we read: that is what to keep.
                    _ if again < SAVE_AGAIN => {
                        self.begin_save(job, refused, again + 1);
                        return false;
                    }
                    // It will not hold still, and the words cannot wait for it.
                    _ => None,
                };
                let count = changed;
                if refused.is_none() && self.desk.modifiers_down() {
                    // Pressed while we read. Wait for them again, with what was read kept for then.
                    self.chain = Some(Chain {
                        count,
                        before: Before::Theirs(kept),
                        restore: true,
                    });
                    self.stage = Stage::Keys { job, since: now };
                } else {
                    let press = refused.map_or(Press::Ask, |reason| Press::Answered(Some(reason)));
                    self.promise(now, job, press, Before::Theirs(kept), true);
                }
                true
            }
            Stage::Sent {
                job,
                sent,
                promised,
            } => {
                if let Some(read) = self.desk.read_at() {
                    self.end(&job, Inserted::Read);
                    self.stage = Stage::Read {
                        job,
                        read,
                        promised,
                        unsent: false,
                    };
                } else if self.taken_over() {
                    self.end(&job, Inserted::OnClipboard(Reason::ReplacedByNext));
                    self.chain = None;
                    self.not_before = Some(sent + UNREAD_AFTER_SEND);
                } else if now.duration_since(sent) < UNREAD_AFTER_SEND {
                    self.stage = Stage::Sent {
                        job,
                        sent,
                        promised,
                    };
                    return false;
                } else if self.queue.is_empty() {
                    let reason = Reason::NotRead;
                    self.end(&job, Inserted::Waiting(reason));
                    self.stage = Stage::Waiting {
                        job,
                        promised,
                        reason,
                        late: None,
                    };
                } else {
                    // The next text takes the clipboard. No app has had these words, so they come back after it.
                    self.keep(&job.text);
                    self.end(&job, Inserted::OnClipboard(Reason::ReplacedByNext));
                }
                true
            }
            Stage::Waiting {
                mut job,
                promised,
                reason,
                mut late,
            } => {
                let read = self.desk.read_at();
                // With no keys sent, taking a watcher's read for the user's paste would take the words off
                // the clipboard before they were pasted. macOS reports no second read.
                let theirs = read.filter(|read| {
                    reason == Reason::NotRead || read.duration_since(promised) >= BY_HAND_AFTER
                });
                let send = self.late_keys_due(now, &mut job, &mut late) && read.is_none();
                // With another app in front there is nothing more to wait for: say that the words are on the
                // clipboard, which lets the state machine send the next text. The promise stays, so a paste by
                // hand still counts.
                if theirs.is_none()
                    && late.is_none()
                    && !job.ids.is_empty()
                    && !self.taken_over()
                    && self.desk.front().is_ok_and(|front| job.app != Some(front))
                {
                    self.end(&job, Inserted::OnClipboard(reason));
                    job.ids.clear();
                }
                if let Some(read) = theirs {
                    self.end(&job, Inserted::Read);
                    self.stage = Stage::Read {
                        job,
                        read,
                        promised,
                        unsent: reason != Reason::NotRead,
                    };
                } else if self.taken_over() {
                    self.end(&job, Inserted::OnClipboard(Reason::ReplacedByNext));
                    self.chain = None;
                } else if send {
                    // `late_keys_due` has just asked.
                    self.paste(now, job, Press::Answered(None));
                } else if !self.queue.is_empty() && late.as_ref().is_none_or(|l| l.up.is_none()) {
                    let same_app = self.queue.front().is_some_and(|next| next.app == job.app);
                    // Not once they have been reported left: from then on they are only ever put back.
                    if same_app
                        && !job.ids.is_empty()
                        && read.is_none()
                        && reason != Reason::NotRead
                    {
                        match self.ask_for_waiting(now, &mut job) {
                            Some(press) => self.join(now, job, press),
                            // No answer yet: the words stay as they are, and can still be pasted by hand.
                            None => {
                                self.stage = Stage::Waiting {
                                    job,
                                    promised,
                                    reason,
                                    late,
                                };
                                return false;
                            }
                        }
                    } else {
                        // The next text takes the clipboard, and these words are what comes back after it.
                        // They are not typed with it: for another app they are the wrong words, and once read
                        // (macOS reports no second read) or sent keys they may be in place already.
                        self.keep(&job.text);
                        self.end(&job, Inserted::OnClipboard(reason));
                    }
                } else if late.is_none() && now.duration_since(promised) >= GIVE_UP {
                    self.leave(&job.text);
                    self.end(&job, Inserted::OnClipboard(reason));
                } else {
                    self.stage = Stage::Waiting {
                        job,
                        promised,
                        reason,
                        late,
                    };
                    return false;
                }
                true
            }
            Stage::Read {
                job,
                read,
                promised,
                unsent,
            } => {
                let mut due = read + SETTLE_AFTER_READ;
                // With nothing sent, restoring a second after the read could put the old clipboard back
                // just before the user presses Command+V, so it stays until the paste would be given up.
                if unsent && self.queue.is_empty() {
                    due = due.max(promised + GIVE_UP);
                }
                if now < due {
                    self.stage = Stage::Read {
                        job,
                        read,
                        promised,
                        unsent,
                    };
                    return false;
                }
                let old = self.settle();
                self.end(&job, Inserted::Pasted(old));
                true
            }
        }
    }

    /// Whether somebody else has written the clipboard since we did.
    fn taken_over(&mut self) -> bool {
        let count = self.desk.change_count();
        self.chain
            .as_ref()
            .is_some_and(|chain| chain.count != count)
    }

    /// Whether to send the keys now. They get one chance, when the modifiers come up: never minutes later,
    /// into an app the user has come back to.
    fn late_keys_due(&mut self, now: Instant, job: &mut Job, late: &mut Option<LateKeys>) -> bool {
        let Some(keys) = late else {
            return false;
        };
        if self.desk.modifiers_down() {
            keys.up = None;
            if now.duration_since(keys.since) >= HELD_LIMIT {
                *late = None;
            }
            return false;
        }
        if now.duration_since(*keys.up.get_or_insert(now)) < UP_BEFORE_LATE_KEYS {
            return false;
        }
        // Keys this late never go to an app that was only guessed at.
        if job.app.is_none() {
            *late = None;
            return false;
        }
        match self.aim(job) {
            Ok(reason) => {
                *late = None;
                reason.is_none()
            }
            Err(why) => {
                if !Self::look_later(now, job, why) {
                    *late = None;
                }
                false
            }
        }
    }

    /// Whether the keys may go for a text that is on the clipboard already. None: there is no answer yet. It is
    /// asked here, before the clipboard is touched, so that until there is one a paste by hand, a copy of the
    /// user's and a quit find everything as it was.
    fn ask_for_waiting(&mut self, now: Instant, job: &mut Job) -> Option<Press> {
        if self.desk.modifiers_down() {
            return Some(Press::Answered(Some(Reason::KeysHeld)));
        }
        match self.aim(job) {
            Ok(reason) => Some(Press::Answered(reason)),
            Err(why) if Self::look_later(now, job, why) => None,
            Err(_) => Some(Press::Answered(Some(Reason::NoTarget))),
        }
    }

    /// A text that never reached an app takes those behind it for the same app along: one paste.
    fn join(&mut self, now: Instant, mut job: Job, press: Press) {
        while self.queue.front().is_some_and(|next| next.app == job.app)
            && let Some(next) = self.queue.pop_front()
        {
            job.add(next);
        }
        self.paste(now, job, press);
    }

    /// Makes unread words what comes back after the next paste, after any kept so already. What the user had
    /// copied before them is let go: they were told to paste these.
    fn keep(&mut self, text: &Spoken) {
        if let Some(chain) = &mut self.chain {
            chain.before = Before::Ours(match &chain.before {
                Before::Ours(older) => joined(older, text),
                Before::Theirs(_) => text.clone(),
            });
        }
    }

    /// Gives up on unread words: with any kept before them they stay on the clipboard.
    fn leave(&mut self, text: &Spoken) {
        let words = match self.chain.take().map(|chain| chain.before) {
            Some(Before::Ours(older)) => joined(&older, text),
            _ => text.clone(),
        };
        self.put_words(words);
    }

    /// Writes our own words as ordinary text, and holds on to them: they come back after later pastes until
    /// something else is copied.
    fn put_words(&mut self, words: Spoken) {
        let restore = self.restore;
        self.chain = self.write_plain(words.reveal()).map(|count| Chain {
            count,
            before: Before::Ours(words),
            restore,
        });
    }

    /// Says the same about every text of a paste.
    fn end(&mut self, job: &Job, outcome: Inserted) {
        for &id in &job.ids {
            self.out.push((id, outcome.clone()));
        }
    }

    /// The read paste is over: put the old clipboard back, unless another text follows.
    fn settle(&mut self) -> OldClipboard {
        if self.taken_over() {
            self.chain = None;
            return OldClipboard::UserCopiedSince;
        }
        let Some(chain) = self.chain.take() else {
            return OldClipboard::UserCopiedSince;
        };
        // The choice made when this paste began: a change counts from the next one on.
        let old = match (&chain.before, chain.restore) {
            (_, false) => OldClipboard::NotWanted,
            (Before::Theirs(None), true) => OldClipboard::NotKept,
            (_, true) => OldClipboard::Restored,
        };
        if !self.queue.is_empty() {
            self.chain = Some(chain);
        } else {
            match chain.before {
                // Our own words go back whatever the choice: nothing else holds them.
                Before::Ours(words) => self.put_words(words),
                Before::Theirs(Some(saved)) if chain.restore => self.desk.restore(&saved),
                Before::Theirs(_) => {}
            }
        }
        old
    }

    /// Steps 2 to 5: keep what is there, promise the text, and send the keys if that is allowed.
    fn paste(&mut self, now: Instant, job: Job, press: Press) {
        let restore = self.restore;
        // Saving takes turns of the timer, after which an answer of "yes" is too old to act on.
        let refused = match press {
            Press::Answered(reason) => reason,
            Press::Ask => None,
        };
        let count = self.desk.change_count();
        match self.chain.take() {
            // The clipboard still holds our own text, so what was kept before it still stands.
            Some(chain)
                if chain.count == count
                    && (matches!(chain.before, Before::Ours(_)) || chain.restore && restore) =>
            {
                self.promise(now, job, press, chain.before, restore);
            }
            _ if restore => self.begin_save(job, refused, 0),
            _ => self.promise(now, job, press, Before::Theirs(None), restore),
        }
    }

    fn begin_save(&mut self, job: Job, refused: Option<Reason>, again: u8) {
        let count = self.desk.change_count();
        self.desk.begin_save();
        self.stage = Stage::Saving {
            job,
            refused,
            count,
            again,
        };
    }

    fn promise(
        &mut self,
        now: Instant,
        mut job: Job,
        press: Press,
        before: Before<D::Saved>,
        restore: bool,
    ) {
        // Asked before anything is written, so that without an answer nothing has happened yet.
        let reason = match press {
            Press::Answered(reason) => reason,
            Press::Ask => match self.aim(&mut job) {
                Ok(reason) => reason,
                Err(why) if Self::look_later(now, &mut job, why) => {
                    let count = self.desk.change_count();
                    self.chain = Some(Chain {
                        count,
                        before,
                        restore,
                    });
                    self.stage = Stage::Unsure { job, since: now };
                    return;
                }
                Err(_) => Some(Reason::NoTarget),
            },
        };
        job.unsure = None;
        let count = match self.desk.promise(job.text.reveal()) {
            Ok(count) => count,
            Err(why) => {
                // Promising may already have cleared the clipboard.
                match before {
                    Before::Theirs(Some(saved)) => self.desk.restore(&saved),
                    Before::Ours(words) => self.put_words(words),
                    Before::Theirs(None) => {}
                }
                let error = InsertError::Clipboard(why);
                self.end(&job, Inserted::Failed(error));
                return;
            }
        };
        self.chain = Some(Chain {
            count,
            before,
            restore,
        });
        match reason {
            None => {
                self.desk.press_paste();
                self.command_up = Some(now + COMMAND_HOLD);
                self.stage = Stage::Sent {
                    job,
                    sent: now,
                    promised: now,
                };
            }
            Some(reason) => {
                self.end(&job, Inserted::Waiting(reason));
                let late = (reason == Reason::KeysHeld).then_some(LateKeys {
                    since: now,
                    up: None,
                });
                self.stage = Stage::Waiting {
                    job,
                    promised: now,
                    reason,
                    late,
                };
            }
        }
    }

    /// The change count of the write, unless the clipboard refused it.
    fn write_plain(&mut self, text: &str) -> Option<isize> {
        self.desk
            .plain(text)
            .inspect_err(|why| tracing::warn!(%why, "the clipboard refused the text"))
            .ok()
    }

    /// "Copy last text": ordinary text that stays.
    pub(crate) fn copy(&mut self, now: Instant, text: &Spoken) {
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Idle => {}
            // It has not touched the clipboard yet. It will keep this copy and put it back.
            untouched @ (Stage::Keys { .. } | Stage::Saving { .. } | Stage::Unsure { .. }) => {
                self.stage = untouched;
            }
            Stage::Sent { job, sent, .. } => {
                self.end(&job, Inserted::OnClipboard(Reason::ReplacedByNext));
                self.not_before = Some(sent + UNREAD_AFTER_SEND);
            }
            Stage::Waiting { job, .. } => {
                self.end(&job, Inserted::OnClipboard(Reason::ReplacedByNext));
            }
            Stage::Read { job, read, .. } => {
                self.end(&job, Inserted::Pasted(OldClipboard::UserCopiedSince));
                self.not_before = Some(read + SETTLE_AFTER_READ);
            }
        }
        self.chain = None;
        self.write_plain(text.reveal());
        self.step(now);
    }

    /// The app is quitting: a text nobody has read is left on the clipboard, and nothing waits.
    pub(crate) fn finish(&mut self) {
        if self.command_up.take().is_some() {
            self.desk.release_command();
        }
        let ours = !self.taken_over();
        let queued = !self.queue.is_empty();
        // Every text no app has had, oldest first. One that was never on the clipboard is written over whatever
        // is there, or it would be gone. One that was, and that the user has since copied over, leaves their
        // copy, unless there are more texts to write anyway.
        let current = match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Keys { job, .. } | Stage::Saving { job, .. } | Stage::Unsure { job, .. } => {
                Some(job)
            }
            Stage::Sent { job, .. } | Stage::Waiting { job, .. } => (ours || queued).then_some(job),
            Stage::Idle | Stage::Read { .. } => None,
        };
        let mut unread = current.map(|job| job.text);
        for next in std::mem::take(&mut self.queue) {
            unread = Some(match unread {
                Some(older) => joined(&older, &next.text),
                None => next.text,
            });
        }
        let before = self.chain.take().filter(|_| ours).map(|chain| chain.before);
        match (unread, before) {
            (Some(text), Some(Before::Ours(words))) => {
                self.write_plain(joined(&words, &text).reveal());
            }
            (Some(text), _) | (None, Some(Before::Ours(text))) => {
                self.write_plain(text.reveal());
            }
            (None, Some(Before::Theirs(Some(saved)))) => self.desk.restore(&saved),
            (None, _) => {}
        }
    }
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;
