//! Calls into the audio system can take seconds, and a sick device may never answer. Each runs on a thread of its
//! own and is counted against the device it is for, so that the audio worker keeps its timeouts and one bad
//! device cannot take the others with it.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use dhvani_core::MicError;

/// With this many calls unanswered, no more are made for a device until one comes back. Each one is a thread.
pub(crate) const MOST: usize = 3;

/// A call unanswered for this long has hung. A healthy open takes a fraction of a second.
pub(crate) const HUNG_AFTER: Duration = Duration::from_secs(3);

/// The calls that have not come back, by what they are for.
#[derive(Clone, Default)]
pub(crate) struct Ledger(Arc<Mutex<HashMap<String, Calls>>>);

#[derive(Default)]
struct Calls {
    waiting: Vec<Call>,
    made: u64,
    reported: bool,
}

struct Call {
    number: u64,
    since: Instant,
    closing: bool,
}

impl Calls {
    fn hung(&self, now: Instant, of: impl Fn(&Call) -> bool) -> bool {
        self.waiting
            .iter()
            .any(|call| of(call) && now.saturating_duration_since(call.since) >= HUNG_AFTER)
    }
}

/// One unanswered call. Dropping it, when the call returns or panics, takes it off the ledger.
pub(crate) struct Ticket {
    ledger: Ledger,
    key: String,
    number: u64,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(calls) = self.ledger.lock().get_mut(&self.key) {
            calls.waiting.retain(|call| call.number != self.number);
            // Everything has answered, so a later failure is news. Not before: with one call stuck for good,
            // every healthy one that comes and goes would be reported again.
            calls.reported &= !calls.waiting.is_empty();
        }
    }
}

impl Ledger {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Calls>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, key: &str, now: Instant, closing: bool) -> Ticket {
        let mut all = self.lock();
        let calls = all.entry(key.to_owned()).or_default();
        calls.made += 1;
        calls.waiting.push(Call {
            number: calls.made,
            since: now,
            closing,
        });
        Ticket {
            ledger: self.clone(),
            key: key.to_owned(),
            number: calls.made,
        }
    }

    /// Counts a close, which has to be made whatever the count is.
    pub(crate) fn closing(&self, key: &str, now: Instant) -> Ticket {
        self.add(key, now, true)
    }

    /// Counts a lookup or an open, which may be refused: None when `key` has too many calls unanswered.
    pub(crate) fn enter(&self, key: &str, now: Instant) -> Option<Ticket> {
        (!self.full(key)).then(|| self.add(key, now, false))
    }

    /// Whether a lookup or an open for `key` has been unanswered too long. A close that hangs says nothing about
    /// whether the device opens.
    pub(crate) fn stuck(&self, key: &str, now: Instant) -> bool {
        self.lock()
            .get(key)
            .is_some_and(|calls| calls.hung(now, |call| !call.closing))
    }

    /// No more calls are made for `key` until one comes back.
    pub(crate) fn full(&self, key: &str) -> bool {
        self.lock()
            .get(key)
            .is_some_and(|calls| calls.waiting.len() >= MOST)
    }

    /// True once when `key` is first left alone: an open hangs, or too many calls are unanswered and one of them
    /// has hung. Calls that are only slow are not worth a word.
    pub(crate) fn report(&self, key: &str, now: Instant) -> bool {
        self.lock().get_mut(key).is_some_and(|calls| {
            let left_alone = calls.hung(now, |call| !call.closing)
                || (calls.waiting.len() >= MOST && calls.hung(now, |_| true));
            let news = left_alone && !calls.reported;
            calls.reported |= news;
            news
        })
    }
}

/// Runs `work` on a thread of its own and gives where its answer will be. The ticket is held until it returns. The
/// channel holds nothing: an answer nobody waits for any more stays with that thread, which drops it, so a stream
/// is never closed by surprise on the thread that gave up on it.
pub(crate) fn run<T: Send + 'static>(
    ticket: Ticket,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Receiver<T>, MicError> {
    let (send, answer) = mpsc::sync_channel(0);
    thread::Builder::new()
        .name("dhvani-audio-call".into())
        .spawn(move || {
            let value = work();
            drop(ticket);
            // Waits until the answer is taken, or comes back at once when nobody will.
            let _ = send.send(value);
        })
        .map_err(|_| MicError::Failed("no thread for the audio system".into()))?;
    Ok(answer)
}

pub(crate) fn not_answering() -> MicError {
    MicError::Failed("the audio system is not answering".into())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::RecvTimeoutError;

    use super::*;

    const LONG: Duration = Duration::from_secs(5);

    #[test]
    fn each_key_has_a_limit_of_its_own_and_gets_it_back() {
        let ledger = Ledger::default();
        let now = Instant::now();
        let mut waiting: Vec<Ticket> = (0..MOST).filter_map(|_| ledger.enter("a", now)).collect();
        assert_eq!(waiting.len(), MOST);
        assert!(ledger.enter("a", now).is_none());
        assert!(ledger.enter("b", now).is_some());
        waiting.pop();
        assert!(ledger.enter("a", now).is_some());
    }

    #[test]
    fn only_an_open_that_hangs_makes_a_device_stuck() {
        let ledger = Ledger::default();
        let now = Instant::now();
        let late = now + HUNG_AFTER;
        let open = ledger.enter("a", now);
        assert!(!ledger.stuck("a", late - Duration::from_millis(1)));
        assert!(ledger.stuck("a", late));
        assert!(!ledger.stuck("b", late));
        drop(open);
        assert!(!ledger.stuck("a", late));
        let _close = ledger.closing("a", now);
        assert!(!ledger.stuck("a", late));
    }

    #[test]
    fn it_is_said_once_and_again_only_after_everything_answered() {
        let ledger = Ledger::default();
        let now = Instant::now();
        let late = now + HUNG_AFTER;
        // Three slow calls are not worth a word.
        let slow: Vec<_> = (0..MOST).filter_map(|_| ledger.enter("a", now)).collect();
        assert!(!ledger.report("a", now));
        drop(slow);
        // Two closes hang for good. Healthy calls come and go around them and fill the count.
        let closes = [ledger.closing("a", now), ledger.closing("a", now)];
        assert!(!ledger.report("a", late), "two closes are not yet too many");
        let mut said = 0;
        for _ in 0..5 {
            let healthy = ledger.enter("a", late);
            said += u32::from(ledger.report("a", late));
            drop(healthy);
        }
        assert_eq!(said, 1);
        drop(closes);
        let _open = ledger.enter("a", now);
        assert!(ledger.report("a", late), "a later failure is news");
    }

    #[test]
    fn an_answer_arrives_when_it_is_waited_for() {
        let ticket = Ledger::default().closing("a", Instant::now());
        let answer = run(ticket, || 7).expect("a thread");
        assert_eq!(answer.recv_timeout(LONG), Ok(7));
    }

    #[test]
    fn a_call_that_panics_is_not_counted_for_ever() {
        let ledger = Ledger::default();
        let ticket = ledger.closing("a", Instant::now());
        let answer = run(ticket, || -> u8 { panic!("boom") }).expect("a thread");
        assert_eq!(
            answer.recv_timeout(LONG),
            Err(RecvTimeoutError::Disconnected)
        );
        // The ticket went with the thread, before its end of the channel.
        assert!(ledger.lock().get("a").is_some_and(|c| c.waiting.is_empty()));
    }

    /// The value goes back to the thread that made it, and is dropped there.
    #[test]
    fn an_answer_nobody_waits_for_is_dropped_on_its_own_thread() {
        struct Where(mpsc::Sender<bool>, thread::ThreadId);
        impl Drop for Where {
            fn drop(&mut self) {
                let _ = self.0.send(thread::current().id() != self.1);
            }
        }
        let (said, heard) = mpsc::channel();
        let me = thread::current().id();
        let ledger = Ledger::default();
        let answer = run(ledger.closing("a", Instant::now()), move || Where(said, me));
        // Long enough for the thread to have handed the answer over, if the channel could hold one.
        while ledger
            .lock()
            .get("a")
            .is_some_and(|c| !c.waiting.is_empty())
        {
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(50));
        drop(answer);
        assert_eq!(heard.recv_timeout(LONG), Ok(true));
    }
}
