//! What is sent when the user leaves, and that the real state machine records nothing afterwards.

use std::collections::VecDeque;

use dhvani_core::machine::Machine;
use dhvani_core::{Effect, MicError, SessionId, Settings};

use super::super::release_was_lost;
use super::*;

/// The app and the core as the Mac's hotkey meets them. What the hotkey sends waits in a queue until the app
/// comes to it, and the core's clock reads some time later than the hotkey's did. The core is woken when it
/// asks to be, and is told whether the key is still down. The Esc keys and the lost release are handled as
/// `MacHotkeys` handles them.
struct Mac {
    machine: Machine,
    wire: Wire,
    queue: VecDeque<(Instant, Event)>,
    start: Instant,
    /// The core's clock, which never goes back.
    core: Instant,
    /// The key, as a hand holds it.
    held: bool,
    /// Whether macOS can be asked if it is down. Not for a chord without modifiers.
    known: bool,
    /// The app's main thread is busy until then, and comes to nothing before.
    free: Instant,
    /// How far behind the hotkey the core reads a press, a release and a notice.
    lag: Lag,
    open: Vec<SessionId>,
    stopped: Vec<SessionId>,
    cancelled: Vec<SessionId>,
}

#[derive(Clone, Copy, Debug)]
struct Lag {
    press: u64,
    release: u64,
    notice: u64,
}

const NONE: Lag = Lag {
    press: 0,
    release: 0,
    notice: 0,
};

/// The core's clock 0, 20 or 50 ms behind, in every mix for the three.
fn lags() -> impl Iterator<Item = Lag> {
    const BY: [u64; 3] = [0, 20, 50];
    BY.into_iter().flat_map(|press| {
        BY.into_iter().flat_map(move |release| {
            BY.into_iter().map(move |notice| Lag {
                press,
                release,
                notice,
            })
        })
    })
}

impl Mac {
    fn new(start: Instant, lag: Lag) -> Mac {
        Mac {
            machine: Machine::new(Settings::default()),
            wire: Wire::new(),
            queue: VecDeque::new(),
            start,
            core: start,
            held: false,
            known: true,
            free: start,
            lag,
            open: Vec::new(),
            stopped: Vec::new(),
            cancelled: Vec::new(),
        }
    }

    fn at(&self, ms: u64) -> Instant {
        self.start + Duration::from_millis(ms)
    }

    fn send(&mut self, event: Event, when: Instant) {
        let before = self.queue.back().map_or(self.core, |&(at, _)| at);
        self.queue
            .push_back((when.max(before).max(self.free), event));
    }

    /// The app works off what it can have seen by `now`, the core's timer included.
    fn run_until(&mut self, now: Instant) {
        // Far more steps than any walk has: a core that asks to be woken without end must not hang the test.
        for _ in 0..100_000 {
            let event = self.queue.front().map(|&(at, _)| at);
            let event = event.filter(|&at| at <= now);
            let wake = self.machine.wake_at();
            let wake = wake.map(|at| at.max(self.core).max(self.free));
            let wake = wake.filter(|&at| at <= now);
            if let Some(at) = wake.filter(|&wake| event.is_none_or(|event| wake < event)) {
                self.core = at;
                let effects = self.machine.on(Event::Wake, at);
                self.carry_out(effects);
                continue;
            }
            if event.is_none() {
                return;
            }
            let Some((at, event)) = self.queue.pop_front() else {
                return;
            };
            self.core = at;
            if let Event::MicLost(id, ..) = event {
                // A microphone that is gone records nothing.
                self.open.retain(|&open| open != id);
            }
            let effects = self.machine.on(event, at);
            self.carry_out(effects);
        }
        panic!("the core never comes to rest");
    }

    fn carry_out(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::StartMic(id) => {
                    self.open.push(id);
                    // Without this the core gives the recording up after five seconds.
                    let now = self.core;
                    self.send(Event::MicLive(id), now);
                }
                Effect::StopMic(id) => {
                    self.open.retain(|&open| open != id);
                    self.stopped.push(id);
                }
                Effect::CancelMic(id) => {
                    self.open.retain(|&open| open != id);
                    self.cancelled.push(id);
                }
                Effect::ListenForCancel(on) => {
                    self.wire.listening(on);
                    if !on {
                        self.forget_lost_release(self.core);
                    }
                }
                Effect::CheckKey => {
                    let (held, core) = (self.known.then_some(self.held), self.core);
                    self.send(Event::KeyHeld(held), core);
                }
                _ => {}
            }
        }
    }

    fn forget_lost_release(&mut self, now: Instant) {
        let held = self.known.then_some(self.held);
        if release_was_lost(self.wire.down, held)
            && let Some(event) = self.wire.release(now)
        {
            self.send(event, now);
        }
    }

    /// A notice that the user is back, as `Registered::came_back` takes it.
    fn come_back(&mut self, ms: u64) {
        let now = self.at(ms);
        if may_make_up(&self.wire, now) {
            self.forget_lost_release(now);
        }
    }

    fn press(&mut self, ms: u64) {
        let now = self.at(ms);
        self.run_until(now);
        self.held = true;
        if let Some(event) = self.wire.press(now) {
            self.send(event, now + Duration::from_millis(self.lag.press));
        }
    }

    fn release(&mut self, ms: u64) {
        let now = self.at(ms);
        self.run_until(now);
        self.held = false;
        if let Some(event) = self.wire.release(now) {
            self.send(event, now + Duration::from_millis(self.lag.release));
        }
    }

    /// A notice that the user is leaving. Returns what it sent.
    fn leave(&mut self, ms: u64) -> Vec<Event> {
        let now = self.at(ms);
        self.run_until(now);
        self.notice(ms)
    }

    /// A notice that comes before the app has got on with anything.
    fn notice(&mut self, ms: u64) -> Vec<Event> {
        let now = self.at(ms);
        let sent = ending(&mut self.wire, now);
        for event in sent.clone() {
            self.send(event, now + Duration::from_millis(self.lag.notice));
        }
        sent
    }

    /// The app works off everything, and two seconds of the core's timer after it: the core's short windows
    /// and two looks at the key, and far from the five minutes that would end any recording by itself.
    fn settle(&mut self) {
        let last = self.queue.back().map_or(self.core, |&(at, _)| at);
        self.run_until(last.max(self.free) + Duration::from_secs(2));
    }
}

const FINISH: Event = Event::KeyDown {
    release_visible: false,
};

fn mac() -> Mac {
    Mac::new(Instant::now(), NONE)
}

/// Double-tap: the second press is let go at once, and it records on.
fn hands_free(mac: &mut Mac) {
    mac.press(0);
    mac.release(100);
    mac.press(200);
    mac.release(250);
    mac.run_until(mac.at(300));
    assert_eq!(mac.open, [2]);
}

#[test]
fn a_held_key_is_let_go_and_the_words_are_kept() {
    let mut mac = mac();
    mac.press(0);
    assert_eq!(mac.leave(5000), [Event::KeyUp]);
    mac.settle();
    assert_eq!((mac.open, mac.stopped), (vec![], vec![1]));
    assert!(mac.wire.down, "the real release is still to come");
}

#[test]
fn hands_free_is_finished_as_by_a_press_and_the_words_are_kept() {
    let mut mac = mac();
    hands_free(&mut mac);
    assert_eq!(mac.leave(5000), [FINISH, Event::Cancel]);
    mac.settle();
    assert_eq!((mac.open, mac.stopped), (vec![], vec![2]));
    assert_eq!(mac.cancelled, [1], "only the first tap of the double-tap");
}

#[test]
fn a_lock_just_after_the_key_is_let_go_leaves_the_words_alone() {
    // Before the app has come to the release, and after, while the text is on its way.
    for lag in lags() {
        for left in [3000, 3010, 3100, 4500] {
            let mut mac = Mac::new(Instant::now(), lag);
            mac.press(0);
            mac.release(3000);
            mac.leave(left);
            mac.settle();
            let heard = (mac.open, mac.stopped, mac.cancelled);
            assert_eq!(heard, (vec![], vec![1], vec![]), "{left}, {lag:?}");
        }
    }
}

#[test]
fn a_key_that_moved_less_than_a_second_ago_is_cancelled() {
    // Down.
    let mut mac1 = mac();
    mac1.press(0);
    assert_eq!(mac1.leave(999), [Event::Cancel]);
    mac1.settle();
    assert_eq!((mac1.open, mac1.cancelled), (vec![], vec![1]));
    // Up: a tap, waiting for its second press.
    let mut mac2 = mac();
    mac2.press(0);
    mac2.release(100);
    assert_eq!(mac2.leave(499), [Event::Cancel]);
    // Up: hands-free that has just begun, a millisecond short of the second.
    let mut mac3 = mac();
    hands_free(&mut mac3);
    assert_eq!(mac3.leave(1249), [Event::Cancel]);
    mac3.settle();
    assert_eq!(mac3.open, []);
    // A whole second on, it is worth keeping.
    let mut mac4 = mac();
    mac4.press(0);
    assert_eq!(mac4.leave(1000), [Event::KeyUp]);
}

#[test]
fn with_nothing_recording_a_cancel_goes_out_and_does_nothing() {
    let mut idle = mac();
    assert_eq!(idle.leave(5000), [Event::Cancel]);
    // A dictation that is over, a while ago and just now.
    idle.press(6000);
    idle.release(8000);
    idle.run_until(idle.at(8000));
    assert_eq!(idle.stopped, [1]);
    assert_eq!(idle.leave(8001), [Event::Cancel]);
    idle.settle();
    let heard = (&idle.open, &idle.stopped, &idle.cancelled);
    let kept = (&vec![], &vec![1], &vec![]);
    assert_eq!(heard, kept, "the dictation is left alone");
    assert_eq!(idle.leave(20_000), [Event::Cancel]);
}

#[test]
fn sleep_and_then_lock_end_it_once() {
    let mut held = mac();
    held.press(0);
    assert_eq!(held.leave(5000), [Event::KeyUp]);
    // Before the app has answered the first notice, and after.
    assert_eq!(held.notice(5000), []);
    held.settle();
    assert_eq!((held.open, held.stopped), (vec![], vec![1]));

    let mut free = mac();
    hands_free(&mut free);
    assert_eq!(free.leave(5000), [FINISH, Event::Cancel]);
    assert_eq!(free.notice(5000), []);
    free.settle();
    assert_eq!(free.open, []);
}

#[test]
fn a_new_recording_can_be_ended_again() {
    let mut mac = mac();
    mac.press(0);
    assert_eq!(mac.leave(5000), [Event::KeyUp]);
    mac.release(6000);
    mac.press(10_000);
    assert_eq!(mac.leave(15_000), [Event::KeyUp]);
}

#[test]
fn a_recording_counts_when_esc_could_not_be_registered() {
    let mut wire = Wire::new();
    let start = Instant::now();
    wire.press(start);
    wire.listening(true);
    assert!(wire.cancel.is_empty());
    assert_eq!(
        ending(&mut wire, start + Duration::from_secs(5)),
        [Event::KeyUp]
    );
}

#[test]
fn a_press_the_app_has_not_come_to_is_cancelled_behind_it() {
    let mut mac = mac();
    mac.press(0);
    assert_eq!(mac.notice(1), [Event::Cancel]);
    mac.settle();
    assert_eq!(mac.open, []);
    assert_eq!(mac.cancelled, [1]);
    // A cancel that may have met nothing is not the end of anything.
    let mut two = self::mac();
    two.press(0);
    assert_eq!(two.notice(1), [Event::Cancel]);
    assert_eq!(two.notice(2), [Event::Cancel]);
}

#[test]
fn a_press_still_unanswered_after_a_second_is_cancelled_behind_it() {
    // The main thread was held 1,033 ms once: the notice is heard before the app has come to the press.
    let mut mac = mac();
    mac.free = mac.at(1100);
    mac.press(0);
    assert_eq!(mac.notice(1033), [Event::Cancel]);
    mac.settle();
    assert_eq!((mac.open, mac.cancelled), (vec![], vec![1]));
}

#[test]
fn a_press_waiting_while_the_core_drops_a_tap_is_cancelled_behind_it() {
    let mut mac = mac();
    mac.lag.press = 20;
    mac.press(0);
    mac.release(50);
    // The second press, which the app has not come to: the core's timer drops the tap first, and Esc is let go.
    mac.press(440);
    assert_eq!(mac.leave(455), [Event::Cancel]);
    mac.settle();
    assert_eq!((mac.open, mac.cancelled), (vec![], vec![1, 2]));
}

#[test]
fn a_late_cancel_leaves_the_next_recording_alone() {
    // A press the app did nothing with, and a cancel at the lock a minute on.
    let mut mac = mac();
    mac.wire.press(mac.at(0));
    mac.wire.release(mac.at(100));
    assert_eq!(mac.leave(60_000), [Event::Cancel]);
    mac.press(70_000);
    mac.release(72_000);
    mac.settle();
    assert_eq!((mac.stopped, mac.cancelled), (vec![1], vec![]));
}

#[test]
fn a_press_at_the_moment_of_coming_back_is_left_alone() {
    for known in [true, false] {
        let mut mac = mac();
        mac.known = known;
        mac.press(5000);
        mac.come_back(5000);
        mac.release(8000);
        mac.settle();
        let heard = (mac.stopped, mac.cancelled);
        assert_eq!(heard, (vec![1], vec![]), "modifiers known: {known}");
    }
}

#[test]
fn a_release_still_owed_is_made_up_for_unless_the_press_is_fresh_or_recorded() {
    let start = Instant::now();
    let later = start + Duration::from_secs(5);
    let mut wire = Wire::new();
    wire.press(start);
    assert!(!may_make_up(&wire, start), "just pressed");
    assert!(may_make_up(&wire, later), "a press nothing was done with");
    wire.listening(true);
    assert!(!may_make_up(&wire, later), "the recording's end does it");
}

#[test]
fn a_recording_that_ends_by_itself_on_the_way_leaves_nothing_on() {
    let mut mac = mac();
    hands_free(&mut mac);
    let now = mac.at(5000);
    mac.send(Event::MicLost(2, MicError::Disconnected, None), now);
    assert_eq!(mac.notice(5000), [FINISH, Event::Cancel]);
    mac.settle();
    assert_eq!(mac.open, [], "the press started one, and it was taken back");
    assert_eq!(mac.cancelled.last(), Some(&3));
}

#[test]
fn the_screens_notices_are_named_to_the_letter() {
    assert_eq!(LOCKED, "com.apple.screenIsLocked");
    assert_eq!(UNLOCKED, "com.apple.screenIsUnlocked");
}

/// The user leaves at every 10 ms through the core's two short windows: how long the first press is (a tap is
/// under 300 ms), and how long after a tap the second one comes (up to 400 ms), and on through that second press
/// and what follows it. Nothing records afterwards, however late the core reads its clock, with the hand still
/// on the key or gone from it unseen. Then the user comes back, and the next press records and is kept.
#[test]
fn wherever_the_user_leaves_nothing_records_afterwards() {
    let start = Instant::now();
    let mut walked = 0u32;
    let mut check = |lag: Lag, presses: &[(u64, Option<u64>)], leave: u64, what: &str| {
        let mut mac = Mac::new(start, lag);
        for &(down, up) in presses {
            mac.press(down);
            if let Some(up) = up {
                mac.release(up);
            }
        }
        // Which of the eight ways this one goes. The steps below have no common measure with eight, so every
        // moment meets every way.
        let way = walked % 8;
        let (known, seen, at_once) = (way & 1 == 0, way & 2 == 0, way & 4 == 0);
        mac.known = known;
        let told = || format!("{what}: {presses:?}, left at {leave}, {lag:?}, way {way}");
        mac.leave(leave);
        if mac.wire.ended {
            assert_eq!(mac.notice(leave), [], "{}", told());
        }
        // The hand stays on the key while what was sent is worked off, so no look at the key can help.
        mac.settle();
        assert_eq!(mac.open, [], "{}", told());
        // Behind the lock screen it lets go, seen or not.
        if mac.held {
            if seen {
                mac.release(leave + 4000);
            } else {
                mac.held = false;
            }
        }
        let back = leave + 8000;
        mac.run_until(mac.at(back));
        assert_eq!(mac.open, [], "{}", told());
        let press = if at_once { back } else { back + 1000 };
        if !at_once {
            mac.come_back(back);
        }
        // Heard after the press and before the app has come to it, the notice can only meet a press that went
        // out: with a release still owed, the hotkey service swallows the press whatever is done later.
        let late = at_once && !mac.wire.down;
        if at_once && !late {
            mac.come_back(back);
        }
        mac.press(press);
        if late {
            mac.come_back(press);
        }
        mac.run_until(mac.at(press + 100));
        let new = mac.open.clone();
        assert_eq!(new.len(), 1, "the next press: {}", told());
        mac.release(press + 2000);
        mac.settle();
        assert!(mac.stopped.ends_with(&new), "kept: {}", told());
        walked += 1;
    };
    let steps = |from: u64, to: u64| (from..=to).step_by(10);
    for lag in lags() {
        for leave in steps(0, 1500) {
            check(lag, &[(0, None)], leave, "a key held");
        }
        for up in steps(10, 600) {
            for after in steps(0, 1200) {
                check(lag, &[(0, Some(up))], up + after, "after one press");
            }
        }
        for up in [50, 290] {
            for gap in steps(10, 450) {
                for after in steps(0, 1200) {
                    let second = up + gap;
                    check(
                        lag,
                        &[(0, Some(up)), (second, None)],
                        second + after,
                        "in the second press",
                    );
                }
            }
        }
        for gap in [50, 390] {
            for long in steps(10, 450) {
                for after in steps(0, 1200) {
                    let (second, end) = (100 + gap, 100 + gap + long);
                    check(
                        lag,
                        &[(0, Some(100)), (second, Some(end))],
                        end + after,
                        "after the second press",
                    );
                }
            }
        }
    }
    // An app held up: nothing is come to until well after the notice.
    let held_up: [&[(u64, Option<u64>)]; 4] = [
        &[(0, None)],
        &[(0, Some(50))],
        &[(0, Some(50)), (200, None)],
        &[(0, Some(2000))],
    ];
    for presses in held_up {
        for leave in steps(2000, 5000) {
            let mut mac = Mac::new(start, NONE);
            mac.free = mac.at(leave + 100);
            for &(down, up) in presses {
                mac.press(down);
                if let Some(up) = up {
                    mac.release(up);
                }
            }
            mac.notice(leave);
            mac.settle();
            assert_eq!(mac.open, [], "held up: {presses:?}, left at {leave}");
            walked += 1;
        }
    }
    assert!(walked > 700_000, "{walked}");
}
