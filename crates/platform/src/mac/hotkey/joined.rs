//! The watcher of a single button, the way to the app and the real state machine together, over a pretend count
//! of macOS's. Whatever was typed before a press and in whatever order the reports come, the words are kept. While the
//! main thread waits they are kept too, and no tap is swallowed, but for the cases that [`Tally`] counts apart.

use std::collections::BTreeMap;
use std::time::Duration;

use dhvani_core::machine::{DOUBLE_TAP, Machine, TAP};
use dhvani_core::{Effect, OverlayState, SessionId, Settings};
use objc2_core_graphics::CGEventFlags;

use super::super::button::{Modifier, Reading, Watcher};
use super::*;

/// Right Option and left Shift, as their flags say they are down.
const OPTION: u64 = CGEventFlags::MaskAlternate.0 | keys::RIGHT_OPTION_BIT;
const SHIFT: u64 = CGEventFlags::MaskShift.0 | 0x2;

/// What the timer of the watcher does.
const LOOK: i64 = 25;

/// The Mac and the app. Times are ms from the start; before it, negative.
struct Mac {
    machine: Machine,
    wire: Wire,
    watcher: Watcher,
    start: Instant,
    now: i64,
    /// macOS brings its count up to date every 500 ms, this long after the start.
    phase: i64,
    /// When keys are typed.
    typed: Vec<i64>,
    held: bool,
    shift: bool,
    /// The next look at the count, while it is watched.
    tick: Option<i64>,
    /// Everything the machine was told, in order.
    told: Vec<Event>,
    started: Vec<SessionId>,
    stopped: Vec<SessionId>,
    cancelled: Vec<SessionId>,
    shown: Vec<OverlayState>,
}

impl Mac {
    fn new(phase: i64, typed: &[i64]) -> Mac {
        let (code, bit) = button_key(Button::RightOption).expect("on a Mac");
        Mac {
            machine: Machine::new(Settings::default()),
            wire: Wire::new(),
            watcher: Watcher::new(code, bit),
            // Far enough from the start of the Mac for every `since`.
            start: Instant::now() + Duration::from_secs(10),
            now: -1000,
            phase,
            typed: typed.to_vec(),
            held: false,
            shift: false,
            tick: None,
            told: Vec::new(),
            started: Vec::new(),
            stopped: Vec::new(),
            cancelled: Vec::new(),
            shown: Vec::new(),
        }
    }

    fn at(&self, ms: i64) -> Instant {
        let by = Duration::from_millis(ms.unsigned_abs());
        if ms >= 0 {
            self.start + by
        } else {
            self.start - by
        }
    }

    /// The time since the Mac started, as events and readings have it.
    fn uptime(ms: i64) -> Duration {
        Duration::from_millis(u64::try_from(100_000 + ms).expect("after the Mac started"))
    }

    /// The count now: the keys typed before the last time macOS brought it up to date. And the key's own bit.
    fn reading(&self) -> Reading {
        let up_to = self.phase + (self.now - self.phase).div_euclid(500) * 500;
        let count = self.typed.iter().filter(|&&key| key < up_to).count();
        Reading {
            at: self.at(self.now),
            count: u32::try_from(count).expect("few"),
            down: self.held,
            uptime: Mac::uptime(self.now),
        }
    }

    /// When the machine next asks to be woken.
    fn wake_ms(&self) -> Option<i64> {
        self.machine.wake_at().map(|wake| {
            let ms = wake.saturating_duration_since(self.start).as_millis();
            i64::try_from(ms).expect("a few seconds").max(self.now)
        })
    }

    /// Lets the time pass: the looks at the count and the machine's own wakes, in their order.
    fn advance(&mut self, to: i64) {
        for _ in 0..10_000 {
            let tick = self.tick.filter(|&tick| tick <= to);
            let wake = self.wake_ms().filter(|&wake| wake <= to);
            match (tick, wake) {
                (Some(tick), wake) if wake.is_none_or(|wake| tick <= wake) => self.look(tick),
                (_, Some(wake)) => {
                    self.now = wake;
                    self.on(Event::Wake);
                }
                _ => {
                    self.now = to;
                    return;
                }
            }
        }
        panic!("the machine never comes to rest");
    }

    /// The timer reads the count.
    fn look(&mut self, now: i64) {
        self.now = now;
        self.tick = Some(now + LOOK);
        let changes = self.watcher.look(self.reading());
        self.heard(changes);
    }

    /// As the watched key's own side does it: the timer first, then the changes to the app.
    fn heard(&mut self, changes: Vec<Change>) {
        match (self.watcher.watching(), self.tick) {
            (true, None) => self.tick = Some(self.now + LOOK),
            (false, Some(_)) => self.tick = None,
            _ => {}
        }
        let now = self.at(self.now);
        for change in changes {
            for event in self.wire.button(change, now) {
                self.on(event);
            }
        }
    }

    /// The machine gets an event, and what it asks for is done at once.
    fn on(&mut self, event: Event) {
        if !matches!(event, Event::Wake | Event::MicLive(_) | Event::KeyHeld(_)) {
            self.told.push(event.clone());
        }
        for effect in self.machine.on(event, self.at(self.now)) {
            match effect {
                Effect::StartMic(id) => {
                    self.started.push(id);
                    self.on(Event::MicLive(id));
                }
                Effect::StopMic(id) => self.stopped.push(id),
                // After `StopMic` it only tidies up what no pretend microphone ever sent.
                Effect::CancelMic(id) if !self.stopped.contains(&id) => self.cancelled.push(id),
                Effect::CheckKey => self.on(Event::KeyHeld(Some(self.held))),
                Effect::ListenForCancel(on) => {
                    self.wire.listening(on);
                    if !on && release_was_lost(self.wire.down, Some(self.held)) {
                        self.watcher.forget();
                        if let Some(event) = self.wire.release(self.at(self.now)) {
                            self.on(event);
                        }
                    }
                }
                Effect::Show(state) => self.shown.push(state),
                _ => {}
            }
        }
    }

    fn modifier(&mut self, ms: i64, code: u16) {
        self.advance(ms);
        let flags = if self.held { OPTION } else { 0 } | if self.shift { SHIFT } else { 0 };
        self.change(code, flags, ms);
    }

    /// A monitor hears now of a change made at `made`.
    fn change(&mut self, code: u16, flags: u64, made: i64) {
        let change = Modifier {
            code,
            flags,
            own: false,
            at: Mac::uptime(made),
        };
        let changes = self.watcher.feed(change, self.reading(), || false);
        self.heard(changes);
    }

    fn press(&mut self, ms: i64) {
        self.advance(ms);
        self.held = true;
        self.modifier(ms, 61);
    }

    fn release(&mut self, ms: i64) {
        self.advance(ms);
        self.held = false;
        self.modifier(ms, 61);
    }

    fn shift(&mut self, ms: i64, down: bool) {
        self.advance(ms);
        self.shift = down;
        self.modifier(ms, 56);
    }

    /// The recordings that are still going.
    fn recordings(&self) -> usize {
        self.started.len() - self.stopped.len() - self.cancelled.len()
    }

    fn told_typed(&self) -> bool {
        self.told.iter().any(|e| matches!(e, Event::Typed { .. }))
    }

    fn said_cancelled(&self) -> bool {
        self.shown.contains(&OverlayState::Cancelled)
    }

    fn said_hands_free(&self) -> bool {
        let hands_free = |s: &OverlayState| matches!(s, OverlayState::HandsFree { .. });
        self.shown.iter().any(hands_free)
    }
}

/// A word, or the end of one, typed just before the press.
const WORDS: [&[i64]; 4] = [&[-1], &[-60], &[-430, -310, -220, -90, -20], &[-499, -250]];

#[test]
fn a_word_typed_just_before_a_hold_loses_nothing_at_any_phase() {
    let mut told = 0;
    let mut runs = 0;
    for word in WORDS {
        for phase in 0..500 {
            for held_for in [800, 2000] {
                let mut mac = Mac::new(phase, word);
                mac.press(0);
                mac.release(held_for);
                mac.advance(held_for + 1000);
                let case = format!("phase {phase}, {word:?}, held {held_for}");
                assert_eq!((mac.stopped.len(), mac.cancelled.len()), (1, 0), "{case}");
                assert!(!mac.said_cancelled(), "{case}");
                runs += 1;
                told += usize::from(mac.told_typed());
            }
        }
    }
    // Not for nothing: mostly the count rose only after the press, and the machine was told.
    assert!(told > runs / 2, "{told} of {runs}");
}

#[test]
fn a_double_tap_right_after_a_word_starts_hands_free_at_any_phase() {
    for word in WORDS {
        for phase in 0..500 {
            let mut mac = Mac::new(phase, word);
            mac.press(0);
            mac.release(100);
            mac.press(250);
            mac.release(330);
            mac.advance(3000);
            let case = format!("phase {phase}, {word:?}");
            // The first tap's recording gave way to the second's.
            assert_eq!((mac.recordings(), mac.cancelled.len()), (1, 1), "{case}");
            assert!(mac.said_hands_free() && !mac.said_cancelled(), "{case}");
            mac.press(3000);
            mac.release(3100);
            mac.advance(4000);
            assert_eq!(mac.stopped.len(), 1, "{case}");
        }
    }
}

#[test]
fn a_key_typed_well_into_the_hold_ends_it_without_a_word_at_any_phase() {
    for phase in 0..500 {
        for key in [600, 800, 1000] {
            // macOS shows it by 1.5 s; let go then, before a second has passed since.
            let mut mac = Mac::new(phase, &[key]);
            mac.press(0);
            mac.release(1550);
            mac.advance(2700);
            let case = format!("phase {phase}, key {key}");
            assert_eq!((mac.stopped.len(), mac.cancelled.len()), (0, 1), "{case}");
            assert!(!mac.said_cancelled(), "{case}: let go before it is said");

            // Still held a second later: somebody may be speaking to nothing.
            let mut mac = Mac::new(phase, &[key]);
            mac.press(0);
            mac.release(3000);
            mac.advance(4000);
            assert_eq!((mac.stopped.len(), mac.cancelled.len()), (0, 1), "{case}");
            assert!(mac.said_cancelled(), "{case}");
        }
    }
}

#[test]
fn a_key_typed_after_the_key_is_let_go_takes_nothing_back() {
    let mut told = 0;
    for phase in 0..500 {
        for key in [910, 1100] {
            let mut mac = Mac::new(phase, &[key]);
            mac.press(0);
            mac.release(900);
            mac.advance(2500);
            let case = format!("phase {phase}, key {key}");
            assert_eq!((mac.stopped.len(), mac.cancelled.len()), (1, 0), "{case}");
            assert!(!mac.said_cancelled(), "{case}");
            told += usize::from(mac.told_typed());
        }
    }
    assert!(told > 0, "a report after the release never happened");
}

#[test]
fn a_key_typed_before_a_press_that_waited_for_shift_loses_nothing() {
    let mut typed_first = 0;
    for phase in 0..500 {
        for shift_up in [100, 200, 290] {
            let mut mac = Mac::new(phase, &[-80]);
            mac.shift(-150, true);
            mac.press(0);
            mac.shift(shift_up, false);
            mac.release(2000);
            mac.advance(3000);
            let case = format!("phase {phase}, Shift up at {shift_up}");
            assert_eq!((mac.stopped.len(), mac.cancelled.len()), (1, 0), "{case}");
            assert!(!mac.said_cancelled(), "{case}");
            typed_first += usize::from(matches!(mac.told.first(), Some(Event::Typed { .. })));
        }
    }
    assert!(typed_first > 0, "a report before the press never happened");
}

#[test]
fn two_arrows_with_the_key_are_no_double_tap_with_the_beat_at_0_75() {
    // The brief's row: down 0, up 0.25, down 0.60, up 0.85, an arrow at 0.08 and at 0.70; the count is brought
    // up to date at 0.25 and 0.75.
    let mut mac = Mac::new(250, &[80, 700]);
    mac.press(0);
    mac.release(250);
    mac.press(600);
    mac.release(850);
    mac.advance(3000);
    assert_eq!((mac.recordings(), mac.stopped.len()), (0, 0));
    assert!(!mac.said_hands_free());
}

#[test]
fn a_return_at_1_s_leaves_a_double_tap_recording_on_at_any_phase() {
    for phase in 0..500 {
        let mut mac = Mac::new(phase, &[1000]);
        mac.press(0);
        mac.release(100);
        mac.press(250);
        mac.release(350);
        mac.advance(3000);
        assert_eq!(mac.recordings(), 1, "phase {phase}");
        assert!(!mac.said_cancelled(), "phase {phase}");
    }
}

#[test]
fn a_shortcut_made_with_the_key_ends_its_recording_without_a_word() {
    let mut mac = Mac::new(0, &[]);
    mac.press(0);
    mac.shift(400, true);
    mac.shift(450, false);
    mac.release(600);
    mac.advance(2000);
    assert_eq!((mac.stopped.len(), mac.cancelled.len()), (0, 1));
    assert!(mac.told.contains(&Event::Typed { since: None }));
}

/// Busy from 990 to 1550 ms, the four changes of a double-tap are heard at once.
#[test]
fn a_double_tap_heard_all_at_once_starts_hands_free_and_the_next_tap_ends_it() {
    for phase in [0, 125, 250, 375] {
        let finger = Finger {
            holds: vec![(1000, 1100), (1200, 1300), (4000, 4100)],
            letters: Vec::new(),
            stalls: vec![(990, 1550)],
        };
        let mut mac = Mac::new(phase, &[]);
        play(&mut mac, &finger, &mut Dice(1));
        assert!(mac.said_hands_free() && !mac.said_cancelled(), "{phase}");
        assert_eq!((mac.stopped.len(), mac.recordings()), (1, 0), "{phase}");
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The main thread waits
// ---------------------------------------------------------------------------------------------------------------

/// A main thread that does nothing for a while hears late of everything: the changes of the key queue up, the timer
/// fires once, and the machine is woken late. Longest wait tried, in ms.
const LONGEST: i64 = 2_500;
/// The longest of the short waits, which a busy app has as the key goes down or up and which no reading counts as late.
const SHORT: i64 = 125;
/// How late a press may be heard, with the key up again, before a long one is told as typing (`STALE` in the watcher).
const STALE_AFTER: i64 = 300;
/// The longest time between two readings that the watcher does not take for a wait (`STALL` there).
const NO_WAIT: i64 = 100;

/// The same run of numbers for the same seed: a failure can be looked at again.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i64::try_from(self.0 % u64::try_from(n).expect("more than nothing")).expect("small")
    }
}

/// What a finger does and what the Mac does meanwhile. Times in ms.
#[derive(Debug)]
struct Finger {
    /// Each time the key is down: from, to.
    holds: Vec<(i64, i64)>,
    letters: Vec<i64>,
    /// The main thread waits: from, to.
    stalls: Vec<(i64, i64)>,
}

impl Finger {
    /// Whether these two taps, each change heard when it is, are still a double-tap to the machine, which knows no
    /// other time than when it is told.
    fn heard_as_a_double_tap(&self, one: (i64, i64), two: (i64, i64)) -> bool {
        let ms = |time: Duration| i64::try_from(time.as_millis()).expect("short");
        let [down, up, again, over] = [one.0, one.1, two.0, two.1].map(|made| self.done_at(made));
        up - down < ms(TAP) && again - up <= ms(DOUBLE_TAP) && over - again < ms(TAP)
    }

    /// When something due at `ms` is done.
    fn done_at(&self, ms: i64) -> i64 {
        let stall = self
            .stalls
            .iter()
            .find(|&&(from, to)| from <= ms && ms < to);
        stall.map_or(ms, |&(_, to)| to)
    }

    fn down_at(&self, ms: i64) -> bool {
        self.holds.iter().any(|&(down, up)| down <= ms && ms < up)
    }

    /// A wait shrank one of the holds to a tap: the only way here to a double-tap nobody made, since every hold is
    /// [`TAP`] long or longer. A hold heard late with the key up is told as a hold, so it cannot be half of one.
    fn a_hold_looked_like_a_tap(&self) -> bool {
        let tap = i64::try_from(TAP.as_millis()).expect("short");
        self.holds.iter().any(|&(down, up)| {
            let heard = self.done_at(down);
            let told = heard - down <= STALE_AFTER || self.down_at(heard);
            told && self.done_at(up) - heard < tap
        })
    }

    /// Let go, a key typed and the key pressed again, all within the time the watcher does not count as a wait
    /// (`STALL`): the count's rise, with the key down again, looks like typing during the hold that ended.
    fn faster_than_a_wait(&self, hold: usize) -> bool {
        let (_, up) = self.holds[hold];
        self.holds.get(hold + 1).is_some_and(|&(next, _)| {
            next - up <= NO_WAIT && self.letters.iter().any(|&key| up <= key && key < next)
        })
    }

    /// One to three waits anywhere from `from` to `to`, and short ones at some of the key's changes after `from`.
    fn stall(&mut self, dice: &mut Dice, from: i64, to: i64) {
        let mut waits: Vec<(i64, i64)> = (0..=dice.below(3))
            .map(|_| {
                let start = from + dice.below(to - from);
                (start, start + dice.below(LONGEST + 1))
            })
            .collect();
        for &(down, up) in &self.holds {
            for change in [down, up] {
                if change - 30 >= from && dice.below(4) == 0 {
                    let start = change - dice.below(30);
                    waits.push((start, start + dice.below(SHORT + 1)));
                }
            }
        }
        // Waits that overlap are one.
        waits.sort_unstable();
        for (start, end) in waits {
            match self.stalls.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => self.stalls.push((start, end)),
            }
        }
    }
}

/// Which hold started each recording and when, and when each recording ended.
#[derive(Default)]
struct Played {
    started: BTreeMap<SessionId, (usize, i64)>,
    ended: BTreeMap<SessionId, i64>,
}

/// Plays it. What was due during a wait is done at its end: the changes of the key in their own order, and the late
/// look and the late wake anywhere among them.
fn play(mac: &mut Mac, finger: &Finger, dice: &mut Dice) -> Played {
    let changes: Vec<(i64, usize, bool)> = finger
        .holds
        .iter()
        .enumerate()
        .flat_map(|(hold, &(down, up))| [(down, hold, true), (up, hold, false)])
        .collect();
    let over = 10_000
        + finger
            .stalls
            .iter()
            .map(|&(_, to)| to)
            .chain(changes.iter().map(|c| c.0))
            .max()
            .unwrap_or(0);
    let mut played = Played::default();
    let mut next = 0;
    for _ in 0..10_000 {
        let change = changes
            .get(next)
            .map(|&(made, ..)| finger.done_at(made).max(mac.now));
        let look = mac.tick.map(|tick| finger.done_at(tick).max(mac.now));
        let wake = mac.wake_ms().map(|wake| finger.done_at(wake));
        let Some(now) = [change, look, wake]
            .into_iter()
            .flatten()
            .min()
            .filter(|&now| now <= over)
        else {
            return played;
        };
        let due: Vec<usize> = [change, look, wake]
            .into_iter()
            .enumerate()
            .filter(|&(_, at)| at == Some(now))
            .map(|(which, _)| which)
            .collect();
        let few = i64::try_from(due.len()).expect("three at most");
        let which = due[usize::try_from(dice.below(few)).expect("small")];
        mac.now = now;
        mac.held = finger.down_at(now);
        match which {
            0 => {
                let (made, hold, down) = changes[next];
                next += 1;
                let before = mac.started.len();
                mac.change(61, if down { OPTION } else { 0 }, made);
                for &id in &mac.started[before..] {
                    played.started.insert(id, (hold, now));
                }
            }
            1 => mac.look(now),
            _ => mac.on(Event::Wake),
        }
        for &id in mac.stopped.iter().chain(&mac.cancelled) {
            played.ended.entry(id).or_insert(now);
        }
    }
    panic!("never at rest: {finger:?}");
}

/// What the runs came to.
#[derive(Debug, Default)]
struct Tally {
    /// Holds with no key typed during them, of which the machine had [`TAP`] or more while the key was down.
    holds: u32,
    /// Of those: thrown away, or stopped while the key was still down.
    lost: u32,
    cut: u32,
    /// Thrown away by a hand faster than a wait, which nothing can tell from typing with the key.
    lost_to_a_fast_hand: u32,
    /// Runs that end in a hands-free recording nobody meant, which a tap ends, and runs that end with a recording
    /// still going in any other way.
    left_in_hands_free: u32,
    left_on: u32,
    /// Holds with a key typed during them, and how many of those were thrown away for it.
    shortcuts: u32,
    noticed: u32,
    /// Hands-free dictations: thrown away, or stopped before the tap that stops them; still going after it.
    hands_free: u32,
    hands_free_lost: u32,
    stop_tap_lost: u32,
    /// Double-taps made while the main thread waits. Of those whose changes are heard close enough to be one to the
    /// machine: no hands-free, or thrown away, and still recording after the tap that ends it.
    double_taps: u32,
    never_on: u32,
    left_on_after_taps: u32,
    /// The others, which only the events' own times could save: the wait drew the two taps apart. And those where it
    /// drew the second and the finishing tap together instead, so that the machine starts hands-free on them.
    drawn_apart: u32,
    drawn_together: u32,
}

/// One to three holds with letters typed before, between and in them.
fn holds(mac_phase: i64, dice: &mut Dice, tally: &mut Tally) {
    let mut finger = Finger {
        holds: Vec::new(),
        letters: Vec::new(),
        stalls: Vec::new(),
    };
    if dice.below(2) == 0 {
        let last = 1999 - dice.below(600);
        finger.letters.push(last);
        if dice.below(3) == 0 {
            finger.letters.push(last - 1 - dice.below(200));
        }
    }
    let mut at = 2000;
    for _ in 0..=dice.below(3) {
        let up = at + 300 + dice.below(2700);
        finger.holds.push((at, up));
        if up - at > 1050 && dice.below(4) == 0 {
            finger.letters.push(at + 600 + dice.below(400));
        }
        at = up + 60 + dice.below(1000);
        if dice.below(4) != 0 {
            finger.letters.push(up + 1 + dice.below(at - up - 20));
        }
        // And often at once.
        if dice.below(4) == 0 {
            finger.letters.push(up + 1 + dice.below(40));
        }
    }
    finger.stall(dice, 1500, at + 1000);

    let mut mac = Mac::new(mac_phase, &finger.letters);
    let played = play(&mut mac, &finger, dice);
    for (id, &(hold, started)) in &played.started {
        let (down, up) = finger.holds[hold];
        let tap = i64::try_from(TAP.as_millis()).expect("short");
        // A recording that began when the key was as good as up never had the words.
        if started < down || started + tap > up {
            continue;
        }
        let dropped = mac.cancelled.contains(id);
        if finger.letters.iter().any(|&key| down <= key && key < up) {
            tally.shortcuts += 1;
            tally.noticed += u32::from(dropped);
        } else {
            tally.holds += 1;
            let fast = dropped && finger.faster_than_a_wait(hold);
            tally.lost_to_a_fast_hand += u32::from(fast);
            tally.lost += u32::from(dropped && !fast);
            let early = played.ended.get(id).is_some_and(|&ended| ended < up);
            tally.cut += u32::from(!dropped && early);
        }
    }
    if mac.recordings() > 0 && mac.said_hands_free() && finger.a_hold_looked_like_a_tap() {
        tally.left_in_hands_free += 1;
        tap_after_the_waits(&mut mac);
    }
    tally.left_on += u32::from(mac.recordings() > 0);
}

/// What the person does on seeing that Dhvani still listens.
fn tap_after_the_waits(mac: &mut Mac) {
    let after = mac.now + 1000;
    mac.press(after);
    mac.release(after + 100);
    mac.advance(after + 3000);
}

/// A double-tap, speech with keys typed during it, and a tap that stops it. The waits begin after the double-tap.
fn hands_free(mac_phase: i64, dice: &mut Dice, tally: &mut Tally) {
    let stop = 4000 + dice.below(3000);
    let mut finger = Finger {
        holds: vec![(2000, 2100), (2250, 2330), (stop, stop + 100)],
        // A second or more after the double-tap: earlier, a key may end it (the brief's table).
        letters: (0..dice.below(4))
            .map(|_| 3330 + dice.below(stop - 2330))
            .collect(),
        stalls: Vec::new(),
    };
    finger.stall(dice, 2340, stop + 1000);

    let mut mac = Mac::new(mac_phase, &finger.letters);
    let played = play(&mut mac, &finger, dice);
    let second = played.started.iter().find(|(_, (hold, _))| *hold == 1);
    let Some((id, _)) = second else {
        panic!("the double-tap starts nothing: {finger:?}");
    };
    tally.hands_free += 1;
    let dropped = mac.cancelled.contains(id);
    let early = played.ended.get(id).is_some_and(|&ended| ended < stop);
    tally.hands_free_lost += u32::from(dropped || early);

    tally.stop_tap_lost += u32::from(mac.recordings() > 0);
}

/// A double-tap and the tap that ends it, with waits at any time: as the key is tapped as well as between.
fn taps(mac_phase: i64, dice: &mut Dice, tally: &mut Tally) {
    let first = (2000, 2040 + dice.below(161));
    let again = first.1 + 40 + dice.below(261);
    let second = (again, again + 40 + dice.below(161));
    let end = second.1 + 1500 + dice.below(3500);
    let stop = (end, end + 40 + dice.below(161));
    let mut finger = Finger {
        holds: vec![first, second, stop],
        letters: (0..dice.below(3)).map(|_| 1999 - dice.below(900)).collect(),
        stalls: Vec::new(),
    };
    finger.stall(dice, 1500, stop.1 + 500);

    let mut mac = Mac::new(mac_phase, &finger.letters);
    play(&mut mac, &finger, dice);
    let left = mac.recordings() > 0;
    tally.double_taps += 1;
    if finger.heard_as_a_double_tap(first, second) {
        tally.never_on += u32::from(!mac.said_hands_free() || mac.said_cancelled());
        tally.left_on_after_taps += u32::from(left);
    } else {
        tally.drawn_apart += 1;
        if left && finger.heard_as_a_double_tap(second, stop) {
            tally.drawn_together += 1;
            tap_after_the_waits(&mut mac);
        }
        tally.left_on_after_taps += u32::from(mac.recordings() > 0);
    }
}

/// Runs of both kinds, at every phase of the beat.
fn stalled(runs: i64) -> Tally {
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let mut for_taps = Dice(0xD134_2543_DE82_EF95);
    let mut tally = Tally::default();
    for run in 0..runs {
        holds(run % 500, &mut dice, &mut tally);
        taps(run % 500, &mut for_taps, &mut tally);
        if run % 4 == 0 {
            hands_free(run / 4 % 500, &mut dice, &mut tally);
        }
    }
    println!("{runs} runs: {tally:?}");
    tally
}

fn nothing_lost(tally: &Tally, runs: i64) {
    let wrong = (tally.lost, tally.cut, tally.left_on);
    assert_eq!(wrong, (0, 0, 0), "{tally:?}");
    let wrong = (tally.hands_free_lost, tally.stop_tap_lost);
    assert_eq!(wrong, (0, 0), "{tally:?}");
    let wrong = (tally.never_on, tally.left_on_after_taps);
    assert_eq!(wrong, (0, 0), "{tally:?}");
    // Not for want of holds or double-taps, nor by telling nothing of keys: most shortcuts are still noticed.
    assert!(i64::from(tally.holds) > runs, "{tally:?}");
    assert!(tally.drawn_apart * 4 < tally.double_taps, "{tally:?}");
    assert!(tally.noticed * 2 > tally.shortcuts, "{tally:?}");
}

#[test]
fn no_wait_of_the_main_thread_loses_cuts_or_leaves_a_dictation() {
    nothing_lost(&stalled(4_000), 4_000);
}

/// The same for longer: `cargo test -p dhvani-platform --release joined::long -- --ignored --nocapture`.
#[test]
#[ignore = "a long run"]
fn long_no_wait_of_the_main_thread_loses_a_dictation() {
    nothing_lost(&stalled(400_000), 400_000);
}
