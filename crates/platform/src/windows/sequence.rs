//! When to press Ctrl+V, when to put the old clipboard back, and what to report for each text.
//!
//! No Windows calls: [`Sequencer`] reaches the system through [`PasteSystem`], with the time passed in.
//! `paste.rs` is the Windows side. The rules are those of the Mac, and this follows `mac/paste/flow.rs` stage
//! by stage:
//!
//! - The keys wait for the user's modifier keys. After 1 s the user is asked to paste, and the keys still go
//!   out when the modifiers come up: once, only into the app the text was ready for, and only if nothing has
//!   read the text and the clipboard still holds it.
//! - Words that no app has read are never dropped. A new text for the same app joins them in one paste. Any
//!   other new text is typed where the user is, and the unread words are what is left on the clipboard
//!   afterwards, in place of what the user had copied.
//! - A text is typed only into the app that was in front when it was handed over.
//! - What the user copies wins over anything that would have been put there.
//! - Quitting leaves every unread text on the clipboard, oldest first.
//! - Only [`Sequencer::wake`], on the timer's step, starts a paste or sends keys. On quit the machine hands over
//!   the last text and says `finish` in the same turn, and that text is left, not typed: the user may be in
//!   another window by then (plan/03-architecture.md).
//!
//! What differs on Windows:
//!
//! - Another program can hold the clipboard open, so every write may have to be tried again. A text already on
//!   the clipboard therefore stays as it is until the new promise is made (when texts are joined), and keys
//!   that come late are sent without writing anything. Words or an old clipboard that are owed to it are tried
//!   for as long as nothing else waits, and are kept for after the next paste otherwise. At quit a busy
//!   clipboard is tried for 0.2 s, once, as `Inserter::finish` allows.
//! - [`Sequencer::copy`] writes at once but starts no paste; the next timer step does. On the Mac `copy` also
//!   takes a step.
//! - A modifier key pressed while the old clipboard is being copied is told at once, not after a second: the
//!   text is promised by then, and keeping that promise and its receipt is what stops a paste by hand from
//!   being followed by ours.
//! - With nothing in front when a text is handed over, nobody knows which app it was for: it is not typed.
//! - The old clipboard is copied in one call while we hold it open, so nothing can change while it is read.
//!   The Mac copies in steps and has rules for a change in between.
//! - The receipt (WM_RENDERFORMAT) comes once for each promise, as on the Mac: rendering puts the data on the
//!   clipboard and later readers are not asked. `GetOpenClipboardWindow` could name the reader, but it is
//!   null for a program that opens the clipboard without a window, so a read is not judged by who made it.
//!   <https://learn.microsoft.com/en-us/windows/win32/dataxchg/wm-renderformat>
//!   <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getopenclipboardwindow>
//! - A window of a program that runs as administrator takes no keys, and while it is in front the modifier
//!   keys read as up. Late keys are given up there.
//! - For a moment between two windows nothing is in front. That says nothing about the app being gone.
//!   <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getforegroundwindow>
//! - A pick from clipboard history (Win+V) is a copy by the user like any other. Our own text is kept out of
//!   the history.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dhvani_core::{InsertError, Inserted, OldClipboard, Reason, SessionId, Spoken};

/// How long the user's modifier keys may stay down before the user is asked to paste.
pub const KEYS_WAIT: Duration = Duration::from_secs(1);
/// The first read may not be the app's, so the old clipboard waits this long after it.
pub const SETTLE_AFTER_READ: Duration = Duration::from_secs(1);
/// Keys sent and nothing read for this long: tell the user to paste by hand.
pub const UNREAD_AFTER_SEND: Duration = Duration::from_millis(1500);
/// With no keys sent, a read sooner than this is no paste by hand but a program watching the clipboard.
pub const BY_HAND_AFTER: Duration = Duration::from_secs(1);
/// Unread for this long: the text becomes ordinary clipboard text and nothing is put back.
pub const GIVE_UP: Duration = Duration::from_secs(8);
/// Keys that come late are sent only once the modifiers have been up this long, so that a Ctrl+V the user
/// presses as they let go is seen first.
pub const UP_BEFORE_LATE_KEYS: Duration = Duration::from_millis(300);
/// Longer than any dictation lasts: modifiers still down after this are not coming up.
pub const HELD_LIMIT: Duration = Duration::from_secs(360);
/// How often to look again while anything is under way.
pub const TICK: Duration = Duration::from_millis(20);
/// How long to keep trying a busy clipboard before a new text fails.
pub const BUSY_PUT: Duration = Duration::from_millis(200);
/// How long to keep trying a busy clipboard for anything else.
pub const BUSY_LATER: Duration = Duration::from_secs(2);
/// How often a busy clipboard is tried at quit, with [`PasteSystem::pause`] after each: 0.2 s in all, as
/// `Inserter::finish` allows.
const QUIT_TRIES: u32 = 100;

/// Why the clipboard could not be changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipError {
    /// Another program holds it open. Worth trying again.
    Busy,
    /// Somebody else emptied it between the last look and the opening. Nothing was changed.
    NotOurs,
    /// Anything else. The text is never part of the message.
    Failed(String),
}

fn describe(error: ClipError) -> String {
    match error {
        ClipError::Busy => "another program holds the clipboard".into(),
        ClipError::NotOurs => "another program took the clipboard".into(),
        ClipError::Failed(why) => why,
    }
}

/// What is in front, as far as pasting is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Front {
    /// A window that takes our keys.
    Ready,
    /// A window of a more privileged program. Windows would drop the keys without saying so.
    Refuses,
    /// Nothing in front, or one of our own windows.
    Nothing,
}

/// Everything the sequencer asks of Windows. Every call returns at once.
pub trait PasteSystem {
    /// What the clipboard held.
    type Copy;

    /// Puts `text` on the clipboard as a promise, marked to stay out of history and sync, and forgets the last
    /// receipt. With `read_old` it first copies what is there; `Ok(None)` then means that it could not be
    /// kept. Without, it never reads.
    fn put(&mut self, text: &str, read_old: bool) -> Result<Option<Self::Copy>, ClipError>;
    /// When the promised text was first asked for, since the last `put` or `leave`.
    fn read_at(&mut self) -> Option<Instant>;
    /// Puts the old clipboard back, only if it is still ours to replace.
    fn restore(&mut self, copy: &Self::Copy) -> Result<(), ClipError>;
    /// Empties the clipboard and leaves `text` on it as ordinary text, marked like `put`.
    fn leave(&mut self, text: &str) -> Result<(), ClipError>;
    /// Whether nobody else has emptied the clipboard since our last write.
    fn owns_clipboard(&mut self) -> bool;
    fn front(&mut self) -> Front;
    /// A number for the app in front. None while nothing is.
    fn app(&mut self) -> Option<u64>;
    fn modifiers_down(&mut self) -> bool;
    /// False when Windows did not take all the keys.
    fn send_paste_keys(&mut self) -> bool;
    fn report(&mut self, id: SessionId, outcome: Inserted);
    /// Waits 2 ms, letting messages sent to our windows through: a program may hold the clipboard while it
    /// waits for us. The only call that waits, and only made at quit.
    fn pause(&mut self);
}

/// What one paste carries.
struct Job {
    /// One text, or several that never reached an app and were joined so that none is lost.
    ids: Vec<SessionId>,
    text: Spoken,
    /// The app that was in front when they were ready. Their words are typed nowhere else.
    app: Option<u64>,
}

/// Two dictations as one text, with a space between them unless one is there.
fn joined(first: &Spoken, second: &Spoken) -> Spoken {
    let (first, second) = (first.reveal(), second.reveal());
    let there = first.ends_with(char::is_whitespace) || second.starts_with(char::is_whitespace);
    let space = if there { "" } else { " " };
    Spoken::new(format!("{first}{space}{second}"))
}

/// Keys still to be sent: the modifiers were down when the text was ready.
struct LateKeys {
    since: Instant,
    /// Since when the modifiers have all been up.
    up: Option<Instant>,
}

enum Stage {
    Idle,
    /// Waiting for the user's modifier keys to come up. The clipboard is not touched meanwhile.
    Keys {
        job: Job,
        since: Instant,
    },
    /// Waiting for the clipboard, to promise the text.
    Putting {
        job: Job,
        refused: Option<Reason>,
        since: Instant,
    },
    /// The keys are sent and nothing has read the text yet.
    Sent {
        job: Job,
        sent: Instant,
    },
    /// The user was told to paste by hand.
    Waiting(Waiting),
    /// Read. The app may still be about to read it too.
    Read {
        job: Job,
        read: Instant,
        promised: Instant,
        /// No keys were sent, so this read may be a clipboard manager's and the user's paste still to come.
        unsent: bool,
        /// Some while a busy clipboard keeps the old one from being put back.
        restoring: Option<Instant>,
    },
}

/// A text the user was told to paste.
struct Waiting {
    job: Job,
    promised: Instant,
    reason: Reason,
    /// Some while the keys may still be sent.
    late: Option<LateKeys>,
    /// Since when a busy clipboard has kept the next write from being made.
    busy: Option<Instant>,
}

/// What goes back on the clipboard once the paste over it is done.
enum Before<C> {
    /// What the user had copied. None: it was not kept.
    Theirs(Option<C>),
    /// Our own words that no app has had. They stand in its place, and keeping them reads nothing.
    Ours(Spoken),
}

/// Our hold on the clipboard. It lasts from the first promise until what the user had is back, and, once our
/// own words have been left there, until something else is copied.
struct Chain<C> {
    before: Before<C>,
    /// Whether putting back was wanted when this paste began.
    restore: bool,
}

/// What was kept, for a further promise over our own text: the user's copy only while it is still wanted.
fn carried<C>(chain: Chain<C>, restore: bool) -> Before<C> {
    match chain.before {
        Before::Theirs(saved) if chain.restore && restore => Before::Theirs(saved),
        Before::Theirs(_) => Before::Theirs(None),
        ours => ours,
    }
}

/// A write that no text is waiting for, to be made before anything else touches the clipboard.
enum Owed<C> {
    /// "Copy last text": written whatever is there.
    Copy(Spoken),
    /// Our words, which stay and come back after later pastes. Written only over our own.
    Words(Spoken),
    /// What the user had. Written only over our own.
    Theirs(C),
}

/// One paste at a time, in the order the texts came.
pub struct Sequencer<C> {
    stage: Stage,
    queue: VecDeque<Job>,
    chain: Option<Chain<C>>,
    /// The write, and since when it has been tried.
    owed: Option<(Owed<C>, Instant)>,
    /// Nothing new starts before this, because an app may still be about to read.
    not_before: Option<Instant>,
    restore: bool,
    wake: Option<Instant>,
    finished: bool,
}

impl<C> Default for Sequencer<C> {
    fn default() -> Self {
        Sequencer::new()
    }
}

impl<C> Sequencer<C> {
    pub fn new() -> Sequencer<C> {
        Sequencer {
            stage: Stage::Idle,
            queue: VecDeque::new(),
            chain: None,
            owed: None,
            not_before: None,
            restore: true,
            wake: None,
            finished: false,
        }
    }

    /// When [`Sequencer::wake`] must be called next. None while nothing is going on.
    pub fn wake_at(&self) -> Option<Instant> {
        self.wake
    }

    /// Whether nothing is being pasted or copied, or waits to be.
    pub fn is_idle(&self) -> bool {
        matches!(self.stage, Stage::Idle) && self.queue.is_empty() && self.owed.is_none()
    }

    /// Whether to put back what the user had copied, from the next paste on.
    pub fn restore_clipboard(&mut self, on: bool) {
        self.restore = on;
    }

    pub fn insert<S: PasteSystem<Copy = C>>(
        &mut self,
        id: SessionId,
        text: Spoken,
        now: Instant,
        system: &mut S,
    ) {
        if self.finished {
            return;
        }
        let app = system.app();
        self.queue.push_back(Job {
            ids: vec![id],
            text,
            app,
        });
        // Only queued: the timer's next step, due at once, starts it.
        self.wake = Some(self.wake.map_or(now, |at| at.min(now)));
    }

    /// "Copy last text": ordinary text that stays.
    pub fn copy<S: PasteSystem<Copy = C>>(&mut self, text: Spoken, now: Instant, system: &mut S) {
        if self.finished {
            return;
        }
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Idle => {}
            // It has not touched the clipboard yet. It will keep this copy and put it back.
            untouched @ (Stage::Keys { .. } | Stage::Putting { .. }) => self.stage = untouched,
            Stage::Sent { job, sent } => {
                end(&job, Inserted::OnClipboard(Reason::ReplacedByNext), system);
                self.not_before = Some(sent + UNREAD_AFTER_SEND);
            }
            Stage::Waiting(Waiting { job, .. }) => {
                end(&job, Inserted::OnClipboard(Reason::ReplacedByNext), system);
            }
            Stage::Read { job, read, .. } => {
                end(
                    &job,
                    Inserted::Pasted(OldClipboard::UserCopiedSince),
                    system,
                );
                self.not_before = Some(read + SETTLE_AFTER_READ);
            }
        }
        self.chain = None;
        self.owed = Some((Owed::Copy(text), now));
        // Written now if the clipboard is free. Nothing else moves before the timer's step.
        self.pay(now, system);
        self.wake = (!self.is_idle()).then(|| now + TICK);
    }

    /// Does everything that is due at `now`.
    pub fn wake<S: PasteSystem<Copy = C>>(&mut self, now: Instant, system: &mut S) {
        if self.finished {
            return;
        }
        while self.pay(now, system) && self.advance(now, system) {}
        self.wake = (!self.is_idle()).then(|| now + TICK);
    }

    /// The app is quitting: what nobody has read is left on the clipboard, and nothing waits.
    pub fn finish<S: PasteSystem<Copy = C>>(&mut self, system: &mut S) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.wake = None;
        let ours = !self.taken_over(system);
        let queued = !self.queue.is_empty();
        // Every text no app has had, oldest first. One that was never on the clipboard is written over whatever
        // is there, or it would be gone. One that was, and that the user has since copied over, leaves their
        // copy, unless there are more texts to write anyway.
        let current = match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Keys { job, .. } | Stage::Putting { job, .. } => Some(job),
            Stage::Sent { job, .. } | Stage::Waiting(Waiting { job, .. }) => {
                (ours || queued).then_some(job)
            }
            Stage::Idle | Stage::Read { .. } => None,
        };
        let mut unread = current.map(|job| job.text);
        for next in std::mem::take(&mut self.queue) {
            unread = Some(match unread {
                Some(older) => joined(&older, &next.text),
                None => next.text,
            });
        }
        let mut before = self.chain.take().filter(|_| ours).map(|chain| chain.before);
        let mut copied = None;
        match self.owed.take() {
            Some((Owed::Copy(text), _)) => copied = Some(text),
            Some((Owed::Words(words), _)) if system.owns_clipboard() => {
                before = Some(Before::Ours(words));
            }
            Some((Owed::Theirs(saved), _)) if system.owns_clipboard() => {
                before = Some(Before::Theirs(Some(saved)));
            }
            _ => {}
        }
        match (unread, before) {
            (Some(text), Some(Before::Ours(words))) => {
                let text = joined(&words, &text);
                persist(system, |system| system.leave(text.reveal()));
            }
            (Some(text), _) | (None, Some(Before::Ours(text))) => {
                persist(system, |system| system.leave(text.reveal()));
            }
            (None, Some(Before::Theirs(Some(saved)))) => {
                persist(system, |system| system.restore(&saved));
            }
            (None, _) => {
                if let Some(text) = copied {
                    persist(system, |system| system.leave(text.reveal()));
                }
            }
        }
    }

    /// Makes the write that is owed, if any. False while the clipboard is busy.
    fn pay<S: PasteSystem<Copy = C>>(&mut self, now: Instant, system: &mut S) -> bool {
        let Some((owed, since)) = self.owed.take() else {
            return true;
        };
        // What the user copied meanwhile wins.
        if !matches!(owed, Owed::Copy(_)) && !system.owns_clipboard() {
            return true;
        }
        let result = match &owed {
            Owed::Copy(text) | Owed::Words(text) => system.leave(text.reveal()),
            Owed::Theirs(saved) => system.restore(saved),
        };
        match result {
            Ok(()) => {
                if let Owed::Words(words) = owed {
                    self.chain = Some(Chain {
                        before: Before::Ours(words),
                        restore: self.restore,
                    });
                }
            }
            // What nothing else holds, our words or the user's copy, is tried for as long as no text waits.
            Err(ClipError::Busy)
                if now.saturating_duration_since(since) < BUSY_LATER
                    || (!matches!(owed, Owed::Copy(_)) && self.queue.is_empty()) =>
            {
                self.owed = Some((owed, since));
                return false;
            }
            // What could not be written is kept, for after the next paste.
            Err(ClipError::Busy) => match owed {
                Owed::Words(words) => {
                    self.chain = Some(Chain {
                        before: Before::Ours(words),
                        restore: self.restore,
                    });
                }
                Owed::Theirs(saved) => {
                    self.chain = Some(Chain {
                        before: Before::Theirs(Some(saved)),
                        restore: true,
                    });
                }
                Owed::Copy(_) => tracing::warn!("the text could not be copied"),
            },
            Err(ClipError::NotOurs) => {}
            Err(_) => tracing::warn!("the clipboard refused the text"),
        }
        true
    }

    /// One change of stage, if one is due.
    fn advance<S: PasteSystem<Copy = C>>(&mut self, now: Instant, system: &mut S) -> bool {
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
            Stage::Keys { job, since } => {
                if !system.modifiers_down() {
                    self.paste(now, job, None);
                } else if now.saturating_duration_since(since) >= KEYS_WAIT {
                    self.paste(now, job, Some(Reason::KeysHeld));
                } else {
                    self.stage = Stage::Keys { job, since };
                    return false;
                }
                true
            }
            Stage::Putting {
                job,
                refused,
                since,
            } => self.put(now, job, refused, since, system),
            Stage::Sent { job, sent } => self.sent(now, job, sent, system),
            Stage::Waiting(waiting) => self.waiting(now, waiting, system),
            Stage::Read {
                job,
                read,
                promised,
                unsent,
                mut restoring,
            } => {
                let mut due = read + SETTLE_AFTER_READ;
                // With nothing sent, restoring a second after the read could put the old clipboard back just
                // before the user presses Ctrl+V, so it stays until the paste would be given up.
                if unsent && self.queue.is_empty() {
                    due = due.max(promised + GIVE_UP);
                }
                if now >= due
                    && let Some(old) = self.settle(now, &mut restoring, system)
                {
                    end(&job, Inserted::Pasted(old), system);
                    return true;
                }
                self.stage = Stage::Read {
                    job,
                    read,
                    promised,
                    unsent,
                    restoring,
                };
                false
            }
        }
    }

    fn paste(&mut self, now: Instant, job: Job, refused: Option<Reason>) {
        self.stage = Stage::Putting {
            job,
            refused,
            since: now,
        };
    }

    /// Keeps what is there, and promises the text.
    fn put<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        job: Job,
        refused: Option<Reason>,
        since: Instant,
        system: &mut S,
    ) -> bool {
        // Pressed while the clipboard was busy: wait for them again, with nothing written.
        if refused.is_none() && system.modifiers_down() {
            self.stage = Stage::Keys { job, since: now };
            return true;
        }
        let restore = self.restore;
        // While the clipboard holds our own text there is nothing of the user's on it to read.
        let ours = self.chain.is_some() && system.owns_clipboard();
        match system.put(job.text.reveal(), restore && !ours) {
            Ok(copy) => {
                let before = match self.chain.take() {
                    Some(chain) if ours => carried(chain, restore),
                    _ => Before::Theirs(copy),
                };
                self.chain = Some(Chain { before, restore });
                self.send(now, job, refused, system);
            }
            Err(ClipError::Busy) if now.saturating_duration_since(since) < BUSY_PUT => {
                self.stage = Stage::Putting {
                    job,
                    refused,
                    since,
                };
                return false;
            }
            Err(error) => {
                // No promise was made. What was kept from before goes back, and unread words stay. A copy
                // taken by this call has been put back by the call itself.
                self.owed = match self.chain.take().filter(|_| ours).map(|chain| chain.before) {
                    Some(Before::Ours(words)) => Some((Owed::Words(words), now)),
                    Some(Before::Theirs(Some(saved))) => Some((Owed::Theirs(saved), now)),
                    Some(Before::Theirs(None)) | None => None,
                };
                let error = InsertError::Clipboard(describe(error));
                end(&job, Inserted::Failed(error), system);
            }
        }
        true
    }

    /// The promise is made: send the keys, or say why not.
    fn send<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        job: Job,
        refused: Option<Reason>,
        system: &mut S,
    ) {
        let reason = refused.or_else(|| match system.front() {
            // Another app than the one the words were meant for is no target either, and with none known
            // at the time there is no telling.
            Front::Ready => {
                (job.app.is_none() || system.app() != job.app).then_some(Reason::NoTarget)
            }
            Front::Refuses => Some(Reason::NotAllowed),
            Front::Nothing => Some(Reason::NoTarget),
        });
        let reason = match reason {
            Some(reason) => reason,
            // Somebody copied in the instant since the promise: the keys would paste that.
            None if !system.owns_clipboard() => {
                self.chain = None;
                end(&job, Inserted::OnClipboard(Reason::ReplacedByNext), system);
                return;
            }
            // Pressed while the old clipboard was copied: they would go out with our keys.
            None if system.modifiers_down() => Reason::KeysHeld,
            None if system.send_paste_keys() => {
                self.stage = Stage::Sent { job, sent: now };
                return;
            }
            None => Reason::NotAllowed,
        };
        end(&job, Inserted::Waiting(reason), system);
        let late = (reason == Reason::KeysHeld).then_some(LateKeys {
            since: now,
            up: None,
        });
        self.stage = Stage::Waiting(Waiting {
            job,
            promised: now,
            reason,
            late,
            busy: None,
        });
    }

    fn sent<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        job: Job,
        sent: Instant,
        system: &mut S,
    ) -> bool {
        if let Some(read) = system.read_at() {
            end(&job, Inserted::Read, system);
            self.stage = Stage::Read {
                job,
                read,
                promised: sent,
                unsent: false,
                restoring: None,
            };
        } else if self.taken_over(system) {
            end(&job, Inserted::OnClipboard(Reason::ReplacedByNext), system);
            self.chain = None;
            self.not_before = Some(sent + UNREAD_AFTER_SEND);
        } else if now.saturating_duration_since(sent) < UNREAD_AFTER_SEND {
            self.stage = Stage::Sent { job, sent };
            return false;
        } else if self.queue.is_empty() {
            end(&job, Inserted::Waiting(Reason::NotRead), system);
            self.stage = Stage::Waiting(Waiting {
                job,
                promised: sent,
                reason: Reason::NotRead,
                late: None,
                busy: None,
            });
        } else {
            // The next text takes the clipboard. No app has had these words, so they come back after it.
            self.keep(&job.text);
            end(&job, Inserted::OnClipboard(Reason::ReplacedByNext), system);
        }
        true
    }

    fn waiting<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        mut waiting: Waiting,
        system: &mut S,
    ) -> bool {
        let read = system.read_at();
        // With no keys sent, taking a watcher's read for the user's paste would take the words off the
        // clipboard before they were pasted. Windows asks for them only once.
        let theirs = read.filter(|read| {
            waiting.reason == Reason::NotRead
                || read.saturating_duration_since(waiting.promised) >= BY_HAND_AFTER
        });
        let send =
            self.late_keys_due(now, &waiting.job, &mut waiting.late, system) && read.is_none();
        // With another app in front there is nothing more to wait for: say that the words are on the
        // clipboard, which lets the state machine send the next text. The promise stays, so a paste by hand
        // still counts.
        if theirs.is_none()
            && waiting.late.is_none()
            && !waiting.job.ids.is_empty()
            && !self.taken_over(system)
            && system.app().is_some_and(|app| Some(app) != waiting.job.app)
        {
            end(&waiting.job, Inserted::OnClipboard(waiting.reason), system);
            waiting.job.ids.clear();
        }
        if let Some(read) = theirs {
            end(&waiting.job, Inserted::Read, system);
            self.stage = Stage::Read {
                job: waiting.job,
                read,
                promised: waiting.promised,
                unsent: waiting.reason != Reason::NotRead,
                restoring: None,
            };
        } else if self.taken_over(system) {
            end(
                &waiting.job,
                Inserted::OnClipboard(Reason::ReplacedByNext),
                system,
            );
            self.chain = None;
        } else if send {
            // The promise is still there and unread, so nothing needs writing: only the keys.
            if system.send_paste_keys() {
                self.stage = Stage::Sent {
                    job: waiting.job,
                    sent: now,
                };
            } else {
                waiting.reason = Reason::NotAllowed;
                end(&waiting.job, Inserted::Waiting(waiting.reason), system);
                self.stage = Stage::Waiting(waiting);
            }
        } else if !self.queue.is_empty() && waiting.late.as_ref().is_none_or(|l| l.up.is_none()) {
            let app = waiting.job.app;
            let same_app = self.queue.front().is_some_and(|next| next.app == app);
            // Not once they have been reported left: from then on they are only ever put back.
            if same_app
                && !waiting.job.ids.is_empty()
                && read.is_none()
                && waiting.reason != Reason::NotRead
            {
                return self.join(now, waiting, system);
            }
            // The next text takes the clipboard, and these words are what comes back after it. They are not
            // typed with it: for another app they are the wrong words, and once read or sent keys they may
            // be in place already.
            self.keep(&waiting.job.text);
            end(&waiting.job, Inserted::OnClipboard(waiting.reason), system);
        } else if waiting.late.is_none()
            && now.saturating_duration_since(waiting.promised) >= GIVE_UP
        {
            return self.give_up(now, waiting, system);
        } else {
            self.stage = Stage::Waiting(waiting);
            return false;
        }
        true
    }

    /// Makes unread words ordinary text, with any kept before them, and leaves them on the clipboard.
    fn give_up<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        mut waiting: Waiting,
        system: &mut S,
    ) -> bool {
        let words = match self.chain.as_ref().map(|chain| &chain.before) {
            Some(Before::Ours(older)) => joined(older, &waiting.job.text),
            _ => waiting.job.text.clone(),
        };
        match system.leave(words.reveal()) {
            Ok(()) => {
                self.chain = Some(Chain {
                    before: Before::Ours(words),
                    restore: self.restore,
                });
                end(&waiting.job, Inserted::OnClipboard(waiting.reason), system);
            }
            Err(ClipError::Busy)
                if now.saturating_duration_since(*waiting.busy.get_or_insert(now)) < BUSY_LATER =>
            {
                // A paste by hand can still arrive meanwhile.
                self.stage = Stage::Waiting(waiting);
                return false;
            }
            Err(ClipError::Busy) => {
                // We never got in, so the promise is still there for a paste by hand.
                self.keep(&waiting.job.text);
                end(&waiting.job, Inserted::OnClipboard(waiting.reason), system);
            }
            Err(error) => {
                self.chain = None;
                let error = InsertError::Clipboard(describe(error));
                end(&waiting.job, Inserted::Failed(error), system);
            }
        }
        true
    }

    /// Whether to send the keys now. They get one chance, when the modifiers come up: never minutes later,
    /// into an app the user has come back to.
    fn late_keys_due<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        job: &Job,
        late: &mut Option<LateKeys>,
        system: &mut S,
    ) -> bool {
        let Some(keys) = late else {
            return false;
        };
        let front = system.front();
        // Over an administrator's window the modifiers read as up and no keys arrive: the chance is gone.
        if front == Front::Refuses {
            *late = None;
            return false;
        }
        if system.modifiers_down() {
            keys.up = None;
            if now.saturating_duration_since(keys.since) >= HELD_LIMIT {
                *late = None;
            }
            return false;
        }
        let up = now.saturating_duration_since(*keys.up.get_or_insert(now));
        if up < UP_BEFORE_LATE_KEYS {
            return false;
        }
        let app = system.app();
        // Between two windows nothing is in front. Look again, but not for long.
        if app.is_none() && up < UP_BEFORE_LATE_KEYS + KEYS_WAIT {
            return false;
        }
        *late = None;
        job.app.is_some() && job.app == app && front == Front::Ready
    }

    /// A text that never reached an app takes those behind it for the same app along: one paste. The promise
    /// on the clipboard stands until the new one is made, so a busy clipboard changes nothing.
    fn join<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        mut waiting: Waiting,
        system: &mut S,
    ) -> bool {
        let app = waiting.job.app;
        let behind = self.queue.iter().take_while(|next| next.app == app).count();
        let text = self
            .queue
            .iter()
            .take(behind)
            .fold(waiting.job.text.clone(), |text, next| {
                joined(&text, &next.text)
            });
        match system.put(text.reveal(), false) {
            Ok(_) => {
                let restore = self.restore;
                self.chain = self.chain.take().map(|chain| Chain {
                    before: carried(chain, restore),
                    restore,
                });
                let mut job = waiting.job;
                job.ids
                    .extend(self.queue.drain(..behind).flat_map(|next| next.ids));
                job.text = text;
                // As `put` does: with a key down they are waited for, whatever is in front just now.
                let held = system.modifiers_down().then_some(Reason::KeysHeld);
                self.send(now, job, held, system);
            }
            Err(ClipError::Busy)
                if now.saturating_duration_since(*waiting.busy.get_or_insert(now)) < BUSY_LATER =>
            {
                self.stage = Stage::Waiting(waiting);
                return false;
            }
            // The waiting words give way, and are what comes back after the next text.
            Err(_) => {
                self.keep(&waiting.job.text);
                end(&waiting.job, Inserted::OnClipboard(waiting.reason), system);
            }
        }
        true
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

    /// Whether somebody else has written the clipboard since we did.
    fn taken_over<S: PasteSystem<Copy = C>>(&self, system: &mut S) -> bool {
        self.chain.is_some() && !system.owns_clipboard()
    }

    /// The read paste is over: put the old clipboard back, unless another text follows. None while the
    /// clipboard is busy.
    fn settle<S: PasteSystem<Copy = C>>(
        &mut self,
        now: Instant,
        restoring: &mut Option<Instant>,
        system: &mut S,
    ) -> Option<OldClipboard> {
        if self.taken_over(system) {
            self.chain = None;
            return Some(OldClipboard::UserCopiedSince);
        }
        let Some(chain) = self.chain.take() else {
            return Some(OldClipboard::UserCopiedSince);
        };
        // The choice made when this paste began: a change counts from the next one on.
        let old = match (&chain.before, chain.restore) {
            (_, false) => OldClipboard::NotWanted,
            (Before::Theirs(None), true) => OldClipboard::NotKept,
            (_, true) => OldClipboard::Restored,
        };
        if !self.queue.is_empty() {
            self.chain = Some(chain);
            return Some(old);
        }
        match chain.before {
            // Our own words go back whatever the choice: nothing else holds them.
            Before::Ours(words) => self.owed = Some((Owed::Words(words), now)),
            Before::Theirs(Some(saved)) if chain.restore => match system.restore(&saved) {
                Ok(()) => {}
                Err(ClipError::NotOurs) => return Some(OldClipboard::UserCopiedSince),
                Err(ClipError::Busy)
                    if now.saturating_duration_since(*restoring.get_or_insert(now))
                        < BUSY_LATER =>
                {
                    self.chain = Some(Chain {
                        before: Before::Theirs(Some(saved)),
                        restore: true,
                    });
                    return None;
                }
                Err(_) => return Some(OldClipboard::NotKept),
            },
            Before::Theirs(_) => {}
        }
        Some(old)
    }
}

/// Says the same about every text of a paste.
fn end<S: PasteSystem>(job: &Job, outcome: Inserted, system: &mut S) {
    for &id in &job.ids {
        system.report(id, outcome.clone());
    }
}

/// The writes of a quit: a busy clipboard is tried a few times, very briefly.
fn persist<S: PasteSystem>(system: &mut S, mut write: impl FnMut(&mut S) -> Result<(), ClipError>) {
    let owned = system.owns_clipboard();
    for _ in 0..QUIT_TRIES {
        // Copied while we waited: theirs wins.
        if owned && !system.owns_clipboard() {
            return;
        }
        if write(system) != Err(ClipError::Busy) {
            return;
        }
        system.pause();
    }
    tracing::warn!("the clipboard stayed busy at quitting");
}

#[cfg(test)]
mod tests;
