//! How long each dictation took, stage by stage, counted from the moment the key was let go. Numbers and
//! outcomes only: there is no room here for a word that was said.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use dhvani_core::{Inserted, OldClipboard, Reason, SessionId, Timings};

/// How many dictations are kept.
const KEPT: usize = 200;

#[derive(Clone, Debug)]
pub struct Dictation {
    pub id: SessionId,
    /// The key was let go (or the microphone ended the recording itself).
    pub stopped: Instant,
    pub sound: Duration,
    pub heard: Option<Instant>,
    /// Sent to the speech thread.
    pub sent: Option<Instant>,
    pub transcribed: Option<Instant>,
    pub engine: Timings,
    /// Handed to the inserter.
    pub insert: Option<Instant>,
    pub chars: usize,
    /// The app in front read the text.
    pub read: Option<Instant>,
    pub done: Option<Instant>,
    pub outcome: Option<&'static str>,
}

#[derive(Default)]
pub struct Records {
    list: VecDeque<Dictation>,
    /// Those that were over when the list let them go, so that the count of the finished ones keeps growing.
    #[cfg(any(test, feature = "e2e"))]
    forgotten: usize,
}

#[cfg(any(test, feature = "e2e"))]
fn is_over(d: &Dictation) -> bool {
    d.done.is_some() || matches!(d.outcome, Some("nothing heard" | "could not be written"))
}

pub fn outcome_name(outcome: &Inserted) -> &'static str {
    match outcome {
        Inserted::Read => "read",
        Inserted::Waiting(Reason::NotAllowed) => "waiting: not allowed",
        Inserted::Waiting(Reason::NotRead) => "waiting: not read",
        Inserted::Waiting(Reason::KeysHeld) => "waiting: keys held",
        Inserted::Waiting(Reason::NoTarget) => "waiting: no app to paste into",
        Inserted::Waiting(Reason::ReplacedByNext) => "waiting",
        Inserted::Pasted(OldClipboard::Restored) => "pasted",
        Inserted::Pasted(OldClipboard::NotKept) => "pasted, earlier copy not kept",
        Inserted::Pasted(OldClipboard::UserCopiedSince) => "pasted, user copied since",
        Inserted::Pasted(OldClipboard::NotWanted) => "pasted, nothing put back",
        Inserted::Pasted(OldClipboard::Untouched) => "put in the practice box",
        Inserted::OnClipboard(Reason::NotAllowed) => "on clipboard: not allowed",
        Inserted::OnClipboard(Reason::NotRead) => "on clipboard: not read",
        Inserted::OnClipboard(Reason::KeysHeld) => "on clipboard: keys held",
        Inserted::OnClipboard(Reason::NoTarget) => "on clipboard: no app to paste into",
        Inserted::OnClipboard(Reason::ReplacedByNext) => "on clipboard: the next took its place",
        Inserted::Failed(_) => "clipboard refused",
    }
}

#[cfg(any(test, feature = "e2e"))]
fn millis(from: Instant, to: Option<Instant>) -> String {
    to.map_or_else(
        || "-".into(),
        |to| to.saturating_duration_since(from).as_millis().to_string(),
    )
}

impl Records {
    #[cfg(test)]
    fn insert_a_finished_one(&mut self, id: SessionId, now: Instant) {
        self.stopped(id, now);
        self.inserted(id, now, &Inserted::Pasted(OldClipboard::Restored));
    }

    fn find(&mut self, id: SessionId) -> Option<&mut Dictation> {
        self.list.iter_mut().rev().find(|d| d.id == id)
    }

    /// A recording was stopped, or ended by itself.
    pub fn stopped(&mut self, id: SessionId, now: Instant) {
        if self.find(id).is_some() {
            return;
        }
        self.list.push_back(Dictation {
            id,
            stopped: now,
            sound: Duration::ZERO,
            heard: None,
            sent: None,
            transcribed: None,
            engine: Timings::default(),
            insert: None,
            chars: 0,
            read: None,
            done: None,
            outcome: None,
        });
        if self.list.len() > KEPT {
            let _oldest = self.list.pop_front();
            #[cfg(any(test, feature = "e2e"))]
            {
                self.forgotten += usize::from(_oldest.as_ref().is_some_and(is_over));
            }
        }
    }

    pub fn heard(&mut self, id: SessionId, now: Instant, sound: Duration) {
        self.stopped(id, now);
        if let Some(d) = self.find(id) {
            d.heard = Some(now);
            d.sound = sound;
        }
    }

    pub fn sent(&mut self, id: SessionId, now: Instant) {
        if let Some(d) = self.find(id) {
            d.sent = Some(now);
        }
    }

    pub fn transcribed(
        &mut self,
        id: SessionId,
        now: Instant,
        engine: Option<Timings>,
        silent: bool,
    ) {
        if let Some(d) = self.find(id) {
            d.transcribed = Some(now);
            d.engine = engine.unwrap_or_default();
            if engine.is_none() {
                d.outcome = Some("could not be written");
            } else if silent {
                d.outcome = Some("nothing heard");
            }
        }
    }

    pub fn insert(&mut self, id: SessionId, now: Instant, chars: usize) {
        if let Some(d) = self.find(id) {
            d.insert = Some(now);
            d.chars = chars;
        }
    }

    /// Returns the dictation once, when its outcome is final.
    pub fn inserted(
        &mut self,
        id: SessionId,
        now: Instant,
        outcome: &Inserted,
    ) -> Option<&Dictation> {
        let d = self.find(id)?;
        if matches!(
            outcome,
            Inserted::Read | Inserted::Pasted(OldClipboard::Untouched)
        ) {
            d.read.get_or_insert(now);
        }
        d.outcome = Some(outcome_name(outcome));
        if outcome.is_final() {
            d.done = Some(now);
            return Some(d);
        }
        None
    }

    #[cfg(any(test, feature = "e2e"))]
    pub fn last(&self) -> Option<&Dictation> {
        self.list.back()
    }

    /// How many were handed to the speech engine and never answered.
    pub fn unanswered(&self) -> usize {
        self.list
            .iter()
            .filter(|d| d.sent.is_some() && d.transcribed.is_none())
            .count()
    }

    #[cfg(any(test, feature = "e2e"))]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// How many are over, however they ended.
    #[cfg(any(test, feature = "e2e"))]
    pub fn finished(&self) -> usize {
        self.forgotten + self.list.iter().filter(|d| is_over(d)).count()
    }

    #[cfg(any(test, feature = "e2e"))]
    /// One line per dictation, tab separated, in milliseconds from the release:
    /// id, sound, heard, sent, detect, decode, transcribed, insert, read, done, characters, outcome.
    pub fn rows(&self) -> Vec<String> {
        self.list.iter().map(row).collect()
    }
}

#[cfg(any(test, feature = "e2e"))]
pub fn row(d: &Dictation) -> String {
    let at = |t| millis(d.stopped, t);
    [
        d.id.to_string(),
        d.sound.as_millis().to_string(),
        at(d.heard),
        at(d.sent),
        d.engine.detect.as_millis().to_string(),
        d.engine.decode.as_millis().to_string(),
        at(d.transcribed),
        at(d.insert),
        at(d.read),
        at(d.done),
        d.chars.to_string(),
        d.outcome.unwrap_or("-").to_string(),
    ]
    .join("\t")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_of_finished_ones_does_not_stop_at_the_length_of_the_list() {
        let mut records = Records::default();
        let now = Instant::now();
        for id in 0..KEPT as u64 + 50 {
            records.insert_a_finished_one(id, now);
        }
        assert_eq!(records.len(), KEPT);
        assert_eq!(records.finished(), KEPT + 50);
    }

    #[test]
    fn only_what_was_sent_and_never_answered_is_unanswered() {
        let mut records = Records::default();
        let now = Instant::now();
        records.stopped(1, now);
        records.sent(1, now);
        // Too short: heard and never sent.
        records.stopped(2, now);
        assert_eq!(records.unanswered(), 1);
        records.transcribed(1, now, None, false);
        assert_eq!(records.unanswered(), 0);
    }

    #[test]
    fn stages_are_counted_from_the_release() {
        let mut records = Records::default();
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        records.stopped(1, ms(0));
        records.heard(1, ms(110), Duration::from_secs(2));
        records.sent(1, ms(111));
        let engine = Timings {
            detect: Duration::from_millis(20),
            decode: Duration::from_millis(100),
        };
        records.transcribed(1, ms(240), Some(engine), false);
        records.insert(1, ms(241), 12);
        assert!(records.inserted(1, ms(260), &Inserted::Read).is_none());
        let done = records.inserted(1, ms(1260), &Inserted::Pasted(OldClipboard::Restored));
        assert!(done.is_some());
        assert_eq!(
            records.rows(),
            vec!["1\t2000\t110\t111\t20\t100\t240\t241\t260\t1260\t12\tpasted"]
        );
    }

    #[test]
    fn the_list_stays_short() {
        let mut records = Records::default();
        let now = Instant::now();
        for id in 0..(KEPT as u64 + 5) {
            records.stopped(id, now);
        }
        assert_eq!(records.len(), KEPT);
        assert_eq!(records.last().map(|d| d.id), Some(KEPT as u64 + 4));
    }
}
