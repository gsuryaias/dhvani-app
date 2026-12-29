//! The paste rules with a made-up clock, clipboard and app.
//!
//! The first part follows `mac/paste/flow_tests.rs` test by test. Not carried over: Command held a moment after
//! V (Windows gets all four key events in one call), and the tests of a clipboard copied over several turns
//! (Windows copies it in one call while holding it open; what a busy clipboard does instead is below).

use std::collections::HashMap;

use super::*;

/// What the pretend clipboard holds.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    Empty,
    /// Something the user copied.
    User(String),
    /// Our promise of this text.
    Promise(String),
    /// Our text, as ordinary text.
    Text(String),
}

struct Fake {
    held: Held,
    /// Nobody else has written it since we did.
    ours: bool,
    front: Front,
    app: Option<u64>,
    /// The user's modifier keys are down. Over an administrator's window Windows does not say so.
    modifiers: bool,
    takes_keys: bool,
    /// The clipboard is held by another program for this many calls.
    busy: u32,
    /// Saving what is there does not work (too big).
    cannot_copy: bool,
    /// A promise fails.
    refuses: bool,
    /// Writing ordinary text fails.
    breaks: bool,
    /// Another program takes the clipboard just as it is opened to restore.
    snatched: bool,
    /// Somebody copies between the promise and the keys.
    stolen: bool,
    /// A modifier key goes down while the old clipboard is copied.
    pressed_during_copy: bool,
    /// How often quitting waited.
    pauses: u32,
    /// Somebody copies while quitting waits.
    copied_during_pause: bool,
    read: Option<Instant>,
    /// How often the old clipboard was read.
    saves: u32,
    restores: u32,
    promises: u32,
    /// The text on the clipboard and the app in front, each time the keys were sent.
    pressed: Vec<(String, Option<u64>)>,
    reports: Vec<(SessionId, Inserted)>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            held: Held::User("theirs".into()),
            ours: false,
            front: Front::Ready,
            app: Some(1),
            modifiers: false,
            takes_keys: true,
            busy: 0,
            cannot_copy: false,
            refuses: false,
            breaks: false,
            snatched: false,
            stolen: false,
            pressed_during_copy: false,
            pauses: 0,
            copied_during_pause: false,
            read: None,
            saves: 0,
            restores: 0,
            promises: 0,
            pressed: Vec::new(),
            reports: Vec::new(),
        }
    }

    fn take_busy(&mut self) -> Result<(), ClipError> {
        if self.busy > 0 {
            self.busy -= 1;
            return Err(ClipError::Busy);
        }
        Ok(())
    }

    fn text(&self) -> &str {
        match &self.held {
            Held::Empty => "",
            Held::User(text) | Held::Promise(text) | Held::Text(text) => text,
        }
    }
}

impl PasteSystem for Fake {
    type Copy = Held;

    fn put(&mut self, text: &str, read_old: bool) -> Result<Option<Held>, ClipError> {
        self.take_busy()?;
        if self.refuses {
            // The real one puts its own copy back; without one the clipboard is left empty.
            if !read_old {
                self.held = Held::Empty;
                self.ours = true;
            }
            return Err(ClipError::Failed("no memory".into()));
        }
        let mut copy = None;
        if read_old {
            self.modifiers |= self.pressed_during_copy;
            self.saves += 1;
            copy = (!self.cannot_copy).then(|| self.held.clone());
        }
        self.held = Held::Promise(text.into());
        self.ours = true;
        self.read = None;
        self.promises += 1;
        if self.stolen {
            self.held = Held::User("stolen".into());
            self.ours = false;
        }
        Ok(copy)
    }

    fn read_at(&mut self) -> Option<Instant> {
        self.read
    }

    fn restore(&mut self, copy: &Held) -> Result<(), ClipError> {
        self.take_busy()?;
        if self.snatched || !self.ours {
            return Err(ClipError::NotOurs);
        }
        self.held = copy.clone();
        self.restores += 1;
        Ok(())
    }

    fn leave(&mut self, text: &str) -> Result<(), ClipError> {
        self.take_busy()?;
        if self.breaks {
            return Err(ClipError::Failed("no memory".into()));
        }
        self.held = Held::Text(text.into());
        self.ours = true;
        self.read = None;
        Ok(())
    }

    fn owns_clipboard(&mut self) -> bool {
        self.ours
    }

    fn front(&mut self) -> Front {
        self.front
    }

    fn app(&mut self) -> Option<u64> {
        self.app
    }

    fn modifiers_down(&mut self) -> bool {
        self.modifiers && self.front != Front::Refuses
    }

    fn send_paste_keys(&mut self) -> bool {
        if self.takes_keys {
            self.pressed.push((self.text().to_owned(), self.app));
        }
        self.takes_keys
    }

    fn report(&mut self, id: SessionId, outcome: Inserted) {
        self.reports.push((id, outcome));
    }

    fn pause(&mut self) {
        self.pauses += 1;
        if self.copied_during_pause {
            self.held = Held::User("new".into());
            self.ours = false;
        }
    }
}

/// A sequencer, a pretend system and a clock.
struct World {
    paste: Sequencer<Held>,
    system: Fake,
    start: Instant,
    now: u64,
}

impl World {
    fn new() -> World {
        World {
            paste: Sequencer::new(),
            system: Fake::new(),
            start: Instant::now(),
            now: 0,
        }
    }

    fn time(&self) -> Instant {
        self.start + Duration::from_millis(self.now)
    }

    /// Hands a text over, and lets the timer step that follows at once run.
    fn insert(&mut self, id: SessionId, text: &str) {
        self.hand_over(id, text);
        self.step();
    }

    /// Hands a text over with no timer step after it, as at a quit.
    fn hand_over(&mut self, id: SessionId, text: &str) {
        let now = self.time();
        self.paste
            .insert(id, Spoken::new(text), now, &mut self.system);
    }

    /// The timer: wakes the sequencer if it has asked to be by now.
    fn step(&mut self) {
        let now = self.time();
        if self.paste.wake_at().is_some_and(|at| at <= now) {
            self.paste.wake(now, &mut self.system);
        }
    }

    /// Lets the time pass in 10 ms steps, waking the sequencer when it has asked to be.
    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + 10).min(end);
            self.step();
        }
    }

    /// The app reads the clipboard now.
    fn read(&mut self) {
        self.system.read = Some(self.time());
        self.run(20);
    }

    fn user_copies(&mut self, text: &str) {
        self.system.held = Held::User(text.into());
        self.system.ours = false;
    }

    fn copy(&mut self, text: &str) {
        let now = self.time();
        self.paste.copy(Spoken::new(text), now, &mut self.system);
    }

    fn finish(&mut self) {
        self.paste.finish(&mut self.system);
    }

    fn go_to(&mut self, app: u64) {
        self.system.app = Some(app);
    }

    fn said_of(&self, id: SessionId) -> Vec<Inserted> {
        self.system
            .reports
            .iter()
            .filter(|(of, _)| *of == id)
            .map(|(_, what)| what.clone())
            .collect()
    }

    fn last_of(&self, id: SessionId) -> Option<Inserted> {
        self.said_of(id).pop()
    }

    fn clipboard(&self) -> &str {
        self.system.text()
    }

    fn typed(&self) -> Vec<&str> {
        self.system
            .pressed
            .iter()
            .map(|(text, _)| text.as_str())
            .collect()
    }

    fn busy(&self) -> bool {
        !self.paste.is_idle()
    }
}

const RESTORED: Inserted = Inserted::Pasted(OldClipboard::Restored);

fn waiting(reason: Reason) -> Inserted {
    Inserted::Waiting(reason)
}

fn left(reason: Reason) -> Inserted {
    Inserted::OnClipboard(reason)
}

#[test]
fn a_read_paste_puts_the_old_clipboard_back_a_second_later() {
    let mut w = World::new();
    w.insert(1, "words");
    assert_eq!(w.typed(), ["words"]);
    w.run(50);
    w.read();
    w.run(940);
    assert_eq!(w.clipboard(), "words", "too early to put it back");
    assert_eq!(w.said_of(1), [Inserted::Read]);
    w.run(100);
    assert_eq!(w.system.held, Held::User("theirs".into()));
    assert_eq!(w.said_of(1), [Inserted::Read, RESTORED]);
    assert!(!w.busy());
    assert_eq!(w.paste.wake_at(), None);
}

#[test]
fn something_the_user_copied_meanwhile_stays() {
    let mut w = World::new();
    w.insert(1, "words");
    w.read();
    w.run(500);
    w.user_copies("new");
    w.run(1000);
    assert_eq!(w.clipboard(), "new");
    assert_eq!(
        w.last_of(1),
        Some(Inserted::Pasted(OldClipboard::UserCopiedSince))
    );
}

#[test]
fn an_unread_paste_asks_for_ctrl_v_and_gives_up_after_eight_seconds() {
    let mut w = World::new();
    w.insert(1, "words");
    w.run(1490);
    assert_eq!(w.said_of(1), []);
    w.run(20);
    assert_eq!(w.said_of(1), [waiting(Reason::NotRead)]);
    w.run(6480);
    assert_eq!(w.said_of(1).len(), 1);
    assert_eq!(w.system.held, Held::Promise("words".into()));
    w.run(20);
    assert_eq!(w.last_of(1), Some(left(Reason::NotRead)));
    assert_eq!(w.system.held, Held::Text("words".into()));
    assert_eq!(w.system.restores, 0);
    assert!(!w.busy());
}

#[test]
fn a_late_read_after_the_keys_still_restores_after_one_second() {
    let mut w = World::new();
    w.insert(1, "words");
    w.run(2000);
    w.read();
    w.run(1000);
    assert_eq!(w.clipboard(), "theirs");
    assert_eq!(
        w.said_of(1),
        [waiting(Reason::NotRead), Inserted::Read, RESTORED]
    );
}

#[test]
fn nothing_is_typed_where_pasting_is_not_allowed() {
    for (front, reason) in [
        (Front::Refuses, Reason::NotAllowed),
        (Front::Nothing, Reason::NoTarget),
    ] {
        let mut w = World::new();
        w.system.front = front;
        w.insert(1, "words");
        assert_eq!(w.said_of(1), [waiting(reason)]);
        w.run(9000);
        assert!(w.typed().is_empty());
        assert_eq!(w.system.held, Held::Text("words".into()));
        assert_eq!(w.last_of(1), Some(left(reason)));
    }
}

#[test]
fn with_nothing_sent_a_paste_by_hand_restores_only_when_the_paste_would_be_given_up() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "words");
    w.run(1300);
    w.read();
    w.run(4000);
    assert_eq!(w.clipboard(), "words", "the user may still press Ctrl+V");
    w.run(2700);
    assert_eq!(w.clipboard(), "theirs");
    assert_eq!(w.last_of(1), Some(RESTORED));
}

#[test]
fn held_modifiers_delay_the_keys() {
    let mut w = World::new();
    w.system.modifiers = true;
    w.insert(1, "words");
    w.run(500);
    assert!(w.typed().is_empty());
    assert_eq!(w.clipboard(), "theirs", "nothing is written while waiting");
    w.system.modifiers = false;
    w.run(20);
    assert_eq!(w.typed(), ["words"]);
}

/// The user holds the modifiers of the hotkey for this long while "words" comes due.
fn held(ms: u64) -> World {
    let mut w = World::new();
    w.system.modifiers = true;
    w.insert(1, "words");
    w.run(ms);
    w
}

#[test]
fn modifiers_held_for_a_second_are_told_and_the_keys_still_come_when_they_go_up() {
    let mut w = held(990);
    assert_eq!(w.said_of(1), []);
    w.run(20);
    assert_eq!(w.said_of(1), [waiting(Reason::KeysHeld)]);
    w.system.modifiers = false;
    w.run(290);
    assert!(w.typed().is_empty(), "not yet: see what else the user does");
    w.run(40);
    assert_eq!(w.typed(), ["words"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "theirs");
    assert_eq!(w.system.saves, 1);
    assert_eq!(
        w.said_of(1),
        [waiting(Reason::KeysHeld), Inserted::Read, RESTORED]
    );
}

#[test]
fn a_hold_as_long_as_a_dictation_gives_nothing_up() {
    let mut w = held(200_000);
    assert_eq!(w.said_of(1).len(), 1);
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["words"]);
}

#[test]
fn a_modifier_going_down_again_starts_the_wait_over() {
    let mut w = held(2000);
    w.system.modifiers = false;
    w.run(200);
    w.system.modifiers = true;
    w.run(200);
    w.system.modifiers = false;
    w.run(200);
    assert!(w.typed().is_empty());
    w.run(200);
    assert_eq!(w.typed(), ["words"]);
}

#[test]
fn a_paste_by_hand_as_the_keys_come_up_is_not_followed_by_ours() {
    // At once after the message, and well after it.
    for hold in [1100, 5000] {
        let mut w = held(hold);
        w.system.modifiers = false;
        w.run(100);
        // Ctrl down again, V, and up.
        w.system.modifiers = true;
        w.run(30);
        w.read();
        w.run(80);
        w.system.modifiers = false;
        w.run(20_000);
        assert!(w.typed().is_empty(), "{hold}");
        assert!(w.last_of(1).is_some_and(|o| o.is_final()), "{hold}");
    }
}

#[test]
fn ctrl_still_down_holds_our_keys_back_until_the_read_is_seen() {
    let mut w = held(2000);
    w.run(2000);
    assert!(w.typed().is_empty());
    w.read();
    w.system.modifiers = false;
    w.run(20_000);
    assert!(w.typed().is_empty());
    assert_eq!(w.last_of(1), Some(RESTORED));
}

#[test]
fn a_text_something_has_read_gets_no_late_keys() {
    let mut w = World::new();
    w.system.modifiers = true;
    w.insert(1, "words");
    w.run(1100);
    // Read at once: a program that watches the clipboard.
    w.system.read = Some(w.start + Duration::from_millis(1010));
    w.system.modifiers = false;
    w.run(20_000);
    assert!(w.typed().is_empty());
    assert_eq!(w.clipboard(), "words");
    assert_eq!(w.last_of(1), Some(left(Reason::KeysHeld)));
}

#[test]
fn late_keys_go_into_no_other_app() {
    let mut w = held(2000);
    w.go_to(2);
    w.system.modifiers = false;
    w.run(400);
    // Coming back later does not bring them either: the chance has passed.
    w.go_to(1);
    w.run(20_000);
    assert!(w.typed().is_empty());
    assert_eq!(w.clipboard(), "words");
    assert_eq!(w.last_of(1), Some(left(Reason::KeysHeld)));
}

#[test]
fn what_the_user_copies_during_the_hold_stays_and_nothing_is_typed() {
    let mut w = held(2000);
    w.user_copies("new");
    w.system.modifiers = false;
    w.run(1000);
    assert!(w.typed().is_empty());
    assert_eq!(w.clipboard(), "new");
    assert_eq!(w.last_of(1), Some(left(Reason::ReplacedByNext)));
}

#[test]
fn keys_that_never_come_up_are_given_up_on() {
    let mut w = held(359_000);
    assert!(w.busy());
    w.run(20_000);
    assert!(!w.busy());
    assert_eq!(w.clipboard(), "words");
    assert_eq!(w.last_of(1), Some(left(Reason::KeysHeld)));
}

#[test]
fn a_second_text_during_the_hold_joins_the_first_and_both_arrive_in_one_paste() {
    let mut w = held(2000);
    w.insert(2, "more");
    w.run(20);
    assert_eq!(w.clipboard(), "words more");
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["words more"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "theirs");
    for id in [1, 2] {
        assert_eq!(w.last_of(id), Some(RESTORED), "{id}");
    }
}

#[test]
fn a_text_is_typed_only_into_the_app_it_was_ready_for() {
    // The app changes within the second the keys are waited for.
    let mut w = held(500);
    w.go_to(2);
    w.system.modifiers = false;
    w.run(100);
    assert!(w.typed().is_empty());
    assert_eq!(
        w.said_of(1),
        [waiting(Reason::NoTarget), left(Reason::NoTarget)]
    );
}

/// What else is going on in one run of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trouble {
    None,
    /// The app switched to runs as administrator.
    Administrator,
    /// Another program keeps opening the clipboard.
    Busy,
    /// Another program holds it for longer than a new text is tried.
    LongBusy,
}

/// One run of the grid below: what the user and the other programs do, and when, in milliseconds.
#[derive(Clone, Copy, Debug)]
struct Mix {
    /// The hotkey's modifiers are down until then.
    hold: u64,
    second_at: u64,
    third_after: Option<u64>,
    /// A paste by hand, so long after the pill asked for it and the keys are up; with Ctrl+V, or else a menu.
    hand: Option<(u64, bool)>,
    /// When another app comes to the front.
    switch_at: Option<u64>,
    /// A program reads every promise at once, so that Windows asks us for nothing after it.
    watched: bool,
    restore: bool,
    trouble: Trouble,
}

/// Every word is typed once, pasted by hand once or left on the clipboard, and typed only into the app that was
/// in front when it was ready. The app reads what our keys send it.
fn check(mix: Mix) {
    let mut w = World::new();
    let third_at = mix.third_after.map(|after| mix.second_at + after);
    // What the user pasted; what each word was meant for.
    let mut by_hand = String::new();
    let mut meant = vec![("one", 1, Some(1))];
    let (mut promises, mut told, mut ctrl_at, mut typed) = (0, None, None, 0);
    w.system.modifiers = mix.hold > 0;
    w.paste.restore_clipboard(mix.restore);
    w.insert(1, "one");
    for now in (20..50_000).step_by(20) {
        if mix.trouble == Trouble::Busy && now % 500 == 0 {
            w.system.busy = 3;
        }
        // 400 ms of tries, over and over.
        if mix.trouble == Trouble::LongBusy && now % 1000 == 0 {
            w.system.busy = 20;
        }
        for (at, id, word) in [(Some(mix.second_at), 2, "two"), (third_at, 3, "six")] {
            if at == Some(now) {
                meant.push((word, id, w.system.app));
                w.insert(id, word);
            }
        }
        if now == mix.hold {
            w.system.modifiers = false;
        }
        if mix.switch_at == Some(now) {
            w.go_to(2);
            if mix.trouble == Trouble::Administrator {
                w.system.front = Front::Refuses;
            }
        }
        if told.is_none()
            && w.system
                .reports
                .iter()
                .any(|(_, o)| matches!(o, Inserted::Waiting(_)))
        {
            told = Some(now);
        }
        if let (Some((after, keys)), Some(told)) = (mix.hand, told) {
            // Nobody pastes by hand what they have just seen typed.
            if now == told.max(mix.hold) + after && w.system.pressed.is_empty() {
                by_hand = w.clipboard().to_owned();
                if keys {
                    w.system.modifiers = true;
                    ctrl_at = Some(now);
                }
                let at = w.time();
                w.system.read.get_or_insert(at);
            }
        }
        if ctrl_at.is_some_and(|at| now == at + 80) {
            w.system.modifiers = false;
        }
        w.run(20);
        let at = w.time();
        if mix.watched && w.system.promises > promises {
            w.system.read.get_or_insert(at);
        }
        promises = w.system.promises;
        if w.system.pressed.len() > typed {
            typed = w.system.pressed.len();
            w.system.read.get_or_insert(at);
        }
    }
    let typed = &w.system.pressed;
    let left = w.clipboard().to_owned();
    // A text that could not get onto the clipboard at all says so, and is then not the grid's to keep.
    let failed = |id| matches!(w.last_of(id), Some(Inserted::Failed(_)));
    let seen = format!("{mix:?}: typed {typed:?}, by hand {by_hand:?}, left {left:?}");
    // What is dictated once the keys are up is typed where the user is, whatever waits or was given up on.
    let newest = third_at.unwrap_or(mix.second_at);
    let there_takes_keys = mix.trouble != Trouble::Administrator || mix.switch_at.is_none();
    if newest > mix.hold
        && mix.switch_at.is_none_or(|at| at <= newest)
        && there_takes_keys
        && mix.trouble != Trouble::LongBusy
    {
        let word = if third_at.is_some() { "six" } else { "two" };
        assert!(
            typed.iter().any(|(t, _)| t.contains(word)),
            "newest not typed: {seen}"
        );
    }
    // With every word typed, nothing of ours has to stay.
    let all_typed = meant
        .iter()
        .all(|(word, ..)| typed.iter().any(|(t, _)| t.contains(word)));
    if mix.restore && all_typed {
        assert_eq!(left, "theirs", "{seen}");
    }
    for (word, id, app) in meant {
        let ours: Vec<_> = typed.iter().filter(|(t, _)| t.contains(word)).collect();
        let theirs = by_hand.contains(word);
        assert!(
            ours.len() + usize::from(theirs) <= 1,
            "{word} twice: {seen}"
        );
        assert!(
            !ours.is_empty() || theirs || left.contains(word) || failed(id),
            "{word} lost: {seen}"
        );
        assert!(
            ours.iter().all(|(_, into)| *into == app),
            "{word} in the wrong app: {seen}"
        );
        let ends = w.said_of(id).iter().filter(|o| o.is_final()).count();
        assert_eq!(ends, 1, "{word}: {seen}");
    }
    assert!(!w.busy(), "{seen}");
}

#[test]
fn no_text_is_pasted_twice_and_none_is_lost() {
    let hands = [20, 200, 1500].map(|after| [Some((after, true)), Some((after, false))]);
    let hands: Vec<_> = [None]
        .into_iter()
        .chain(hands.into_iter().flatten())
        .collect();
    for hold in [0, 500, 1500, 5000, 30_000] {
        for second_at in [100, 700, 1200, 2500, 6000, 31_000] {
            for third_after in [None, Some(200), Some(3000)] {
                for &hand in &hands {
                    // Not at all, as the keys come up, or while they are still down.
                    for switch_at in [None, Some(hold), Some(1100)] {
                        for watched in [false, true] {
                            for restore in [false, true] {
                                for trouble in [
                                    Trouble::None,
                                    Trouble::Administrator,
                                    Trouble::Busy,
                                    Trouble::LongBusy,
                                ] {
                                    check(Mix {
                                        hold,
                                        second_at,
                                        third_after,
                                        hand,
                                        switch_at,
                                        watched,
                                        restore,
                                        trouble,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn two_pastes_within_a_second_both_arrive_and_the_clipboard_comes_back_once() {
    let mut w = World::new();
    w.insert(1, "one");
    w.run(700);
    w.read();
    w.insert(2, "two");
    w.run(900);
    assert_eq!(w.typed(), ["one"], "the app may still be reading");
    w.run(200);
    assert_eq!(w.typed(), ["one", "two"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "theirs");
    assert_eq!(w.system.saves, 1, "our own text was never saved");
    assert_eq!(w.system.restores, 1);
    for id in [1, 2] {
        assert_eq!(w.said_of(id), [Inserted::Read, RESTORED]);
    }
}

#[test]
fn a_text_waits_a_second_and_a_half_for_an_unread_one() {
    let mut w = World::new();
    w.insert(1, "one");
    w.run(200);
    w.insert(2, "two");
    w.run(1290);
    assert_eq!(w.typed(), ["one"]);
    w.run(30);
    assert_eq!(w.typed(), ["one", "two"]);
    assert_eq!(w.said_of(1), [left(Reason::ReplacedByNext)]);
    w.read();
    w.run(1010);
    // Nothing read the first, so its words stand where the user's copy would have come back.
    assert_eq!(w.system.held, Held::Text("one".into()));
    assert_eq!(w.system.saves, 1);
}

#[test]
fn a_new_text_joins_one_that_is_waiting_for_the_user() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one ");
    w.run(100);
    w.insert(2, "two ");
    w.run(20);
    assert_eq!(w.clipboard(), "one two ", "one space, not two");
    assert_eq!(w.system.saves, 1);
    w.run(9000);
    for id in [1, 2] {
        assert_eq!(w.last_of(id), Some(left(Reason::NotAllowed)), "{id}");
    }
    assert_eq!(w.clipboard(), "one two ");
}

#[test]
fn a_queued_text_that_comes_due_in_another_app_is_left_for_the_user() {
    let mut w = World::new();
    w.insert(1, "one");
    w.run(100);
    w.read();
    w.insert(2, "two");
    w.go_to(2);
    w.run(1200);
    assert_eq!(w.typed(), ["one"]);
    assert_eq!(
        w.said_of(2),
        [waiting(Reason::NoTarget), left(Reason::NoTarget)]
    );
    assert_eq!(w.clipboard(), "two");
}

#[test]
fn a_paste_after_one_that_gave_up_puts_the_unread_words_back_without_reading_them() {
    let mut w = World::new();
    w.insert(1, "one");
    w.run(9000);
    w.insert(2, "two");
    w.run(100);
    w.read();
    w.run(1010);
    assert_eq!(w.system.saves, 1);
    assert_eq!(w.clipboard(), "one", "the unread text is the user's now");
}

/// A dictation that could not be pasted where it was wanted, given up on: its words are on the clipboard, and
/// the user has gone to another app.
fn given_up(restore: bool) -> World {
    let mut w = World::new();
    w.paste.restore_clipboard(restore);
    w.system.front = Front::Refuses;
    w.insert(1, "one ");
    w.run(9000);
    assert_eq!(w.clipboard(), "one ");
    assert_eq!(w.last_of(1), Some(left(Reason::NotAllowed)));
    w.system.front = Front::Ready;
    w.go_to(2);
    w
}

/// Dictates `word` where the user is now, and the app reads it.
fn dictate(w: &mut World, id: SessionId, word: &str) {
    w.insert(id, word);
    w.run(100);
    w.read();
    w.run(1010);
}

#[test]
fn words_given_up_on_are_what_comes_back_after_each_later_paste() {
    for restore in [true, false] {
        let mut w = given_up(restore);
        dictate(&mut w, 2, "two ");
        assert_eq!(w.typed(), ["two "]);
        assert_eq!(w.clipboard(), "one ", "{restore}");
        w.go_to(1);
        dictate(&mut w, 3, "six ");
        assert_eq!(w.typed(), ["two ", "six "]);
        assert_eq!(w.clipboard(), "one ", "{restore}");
        assert_eq!(w.system.saves, u32::from(restore), "ours are not read");
        let old = if restore {
            OldClipboard::Restored
        } else {
            OldClipboard::NotWanted
        };
        for id in [2, 3] {
            assert_eq!(w.last_of(id), Some(Inserted::Pasted(old)), "{id}");
        }
    }
}

#[test]
fn more_texts_that_wait_join_the_ones_kept_in_order() {
    let mut w = given_up(true);
    w.system.front = Front::Refuses;
    w.insert(2, "two ");
    w.run(100);
    assert_eq!(w.clipboard(), "two ", "Ctrl+V gives the newest");
    w.run(9000);
    assert_eq!(w.clipboard(), "one two ");
    w.system.front = Front::Ready;
    w.go_to(1);
    dictate(&mut w, 3, "six ");
    assert_eq!(w.typed(), ["six "]);
    assert_eq!(w.clipboard(), "one two ");
}

#[test]
fn a_waiting_text_gives_way_to_one_for_another_app() {
    for front in [Front::Ready, Front::Refuses] {
        let mut w = World::new();
        w.system.front = Front::Refuses;
        w.insert(1, "one ");
        w.run(200);
        w.system.front = front;
        w.go_to(2);
        w.insert(2, "two ");
        w.run(100);
        assert_eq!(
            w.said_of(1),
            [waiting(Reason::NotAllowed), left(Reason::NotAllowed)],
        );
        assert_eq!(w.clipboard(), "two ", "{front:?}");
        if front == Front::Ready {
            assert_eq!(w.typed(), ["two "]);
        }
        // The keys' read, or the user's own paste.
        w.run(1000);
        w.read();
        w.run(9000);
        assert_eq!(w.clipboard(), "one ", "{front:?}");
    }
}

#[test]
fn going_to_another_app_reports_a_waiting_text_at_once_and_a_paste_by_hand_still_counts() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one");
    w.run(2000);
    assert_eq!(w.said_of(1), [waiting(Reason::NotAllowed)]);
    w.go_to(2);
    w.run(20);
    assert_eq!(w.last_of(1), Some(left(Reason::NotAllowed)));
    w.read();
    w.run(9000);
    assert_eq!(w.clipboard(), "theirs", "pasted, so theirs comes back");
    assert_eq!(w.said_of(1).len(), 2);
}

#[test]
fn words_reported_left_are_never_typed_with_a_later_text() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one ");
    w.run(200);
    w.go_to(2);
    w.run(20);
    // Back in the first app, which may be pasted into by now.
    w.go_to(1);
    w.system.front = Front::Ready;
    dictate(&mut w, 2, "two ");
    assert_eq!(w.typed(), ["two "]);
    assert_eq!(w.clipboard(), "one ");
}

#[test]
fn a_text_whose_keys_are_still_held_gives_way_to_one_for_another_app() {
    let mut w = held(1200);
    w.go_to(2);
    w.insert(2, "more");
    w.run(2000);
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["more"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "words");
}

#[test]
fn a_waiting_text_that_something_has_read_is_never_typed_and_the_next_one_is() {
    // A watcher's read, or the user's own paste from a menu: Windows asks us once and no more.
    let mut w = held(1200);
    w.system.read = Some(w.start + Duration::from_millis(1100));
    w.insert(2, "more");
    w.run(2000);
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["more"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "words");
}

#[test]
fn keys_that_went_out_unread_are_kept_for_after_the_next_text() {
    let mut w = World::new();
    w.insert(1, "one");
    w.run(1600);
    assert_eq!(w.said_of(1), [waiting(Reason::NotRead)]);
    dictate(&mut w, 2, "two");
    assert_eq!(w.typed(), ["one", "two"]);
    assert_eq!(w.clipboard(), "one");
    assert_eq!(w.last_of(1), Some(left(Reason::NotRead)));
}

#[test]
fn what_the_user_copies_after_words_were_left_there_wins() {
    let mut w = given_up(true);
    w.user_copies("new");
    dictate(&mut w, 2, "two ");
    assert_eq!(w.clipboard(), "new");
}

/// The state machine hands over one text at a time, and on quit sends what is still unread as one more text,
/// the older words included, before it says `finish`. Both in one turn: no timer runs between them.
#[test]
fn quitting_keeps_a_text_whose_words_the_next_one_repeats() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "ok ");
    w.hand_over(2, "ok then ");
    w.finish();
    assert_eq!(w.clipboard(), "ok ok then ");
}

#[test]
fn quitting_while_the_first_text_waits_leaves_every_word_once() {
    for (app, front) in [(1, Front::Refuses), (2, Front::Ready)] {
        let mut w = World::new();
        w.system.front = Front::Refuses;
        w.insert(1, "one ");
        w.run(200);
        w.go_to(app);
        w.system.front = front;
        w.hand_over(2, "two ");
        w.finish();
        assert_eq!(w.clipboard(), "one two ");
        assert!(w.typed().is_empty());
    }
}

#[test]
fn quitting_at_each_point_after_words_were_left_keeps_them() {
    let quit = |mut w: World| {
        w.finish();
        w.clipboard().to_owned()
    };

    // Nothing else under way, or the next one not begun.
    assert_eq!(quit(given_up(true)), "one ");

    // The next is ready as the user quits.
    let mut w = given_up(true);
    w.hand_over(2, "two ");
    assert_eq!(quit(w), "one two ");

    // Its keys waited for, sent and unread, and waiting for the user.
    for (modifiers, front) in [
        (true, Front::Ready),
        (false, Front::Ready),
        (false, Front::Refuses),
    ] {
        let mut w = given_up(true);
        w.system.modifiers = modifiers;
        w.system.front = front;
        w.insert(2, "two ");
        w.run(100);
        assert_eq!(quit(w), "one two ", "{modifiers} {front:?}");
    }

    // Read: the words it replaced come back.
    let mut w = given_up(true);
    w.insert(2, "two ");
    w.run(100);
    w.read();
    w.run(100);
    assert_eq!(quit(w), "one ");

    // The third, in the first app.
    let mut w = given_up(true);
    dictate(&mut w, 2, "two ");
    w.go_to(1);
    w.insert(3, "six ");
    w.run(100);
    assert_eq!(quit(w), "one six ");

    // The user's own copy.
    let mut w = given_up(true);
    w.user_copies("new");
    assert_eq!(quit(w), "new");
}

#[test]
fn with_putting_back_off_the_clipboard_is_never_read() {
    let mut w = World::new();
    w.paste.restore_clipboard(false);
    w.insert(1, "words");
    w.read();
    w.run(1010);
    assert_eq!(w.system.saves, 0);
    assert_eq!(w.system.restores, 0);
    assert_eq!(w.clipboard(), "words");
    assert_eq!(
        w.last_of(1),
        Some(Inserted::Pasted(OldClipboard::NotWanted))
    );
}

#[test]
fn a_change_of_that_choice_counts_from_the_next_paste() {
    let mut w = World::new();
    w.insert(1, "one");
    w.paste.restore_clipboard(false);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "theirs");
    w.insert(2, "two");
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "two");
}

#[test]
fn a_clipboard_that_could_not_be_saved_is_reported_as_gone() {
    let mut w = World::new();
    w.system.cannot_copy = true;
    w.insert(1, "words");
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "words");
    assert_eq!(w.last_of(1), Some(Inserted::Pasted(OldClipboard::NotKept)));
}

fn refused() -> Inserted {
    Inserted::Failed(InsertError::Clipboard("no memory".into()))
}

#[test]
fn a_refusing_clipboard_fails_the_text_and_keeps_what_was_there() {
    let mut w = World::new();
    w.system.refuses = true;
    w.insert(1, "words");
    assert_eq!(w.said_of(1), [refused()]);
    assert_eq!(w.clipboard(), "theirs");
    assert!(w.typed().is_empty());
    assert!(!w.busy());
}

#[test]
fn with_nothing_sent_a_read_at_once_is_a_watcher_and_the_words_stay() {
    for front in [Front::Refuses, Front::Nothing] {
        let mut w = World::new();
        w.system.front = front;
        w.insert(1, "words");
        w.run(300);
        w.read();
        w.run(20_000);
        assert_eq!(w.clipboard(), "words", "{front:?}");
        assert_eq!(w.system.restores, 0);
        assert!(matches!(
            w.said_of(1)[..],
            [Inserted::Waiting(_), Inserted::OnClipboard(_)]
        ));
    }
}

#[test]
fn after_the_keys_an_early_read_still_counts() {
    let mut w = World::new();
    w.insert(1, "words");
    w.read();
    w.run(2000);
    assert_eq!(w.clipboard(), "theirs");
}

#[test]
fn copy_leaves_ordinary_text_and_ends_a_waiting_paste() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one");
    w.copy("last");
    assert_eq!(w.last_of(1), Some(left(Reason::ReplacedByNext)));
    w.run(10_000);
    assert_eq!(w.system.held, Held::Text("last".into()));
    assert_eq!(w.system.restores, 0);
    assert_eq!(w.system.reports.len(), 2, "copy itself says nothing");
    assert!(!w.busy());
}

#[test]
fn copy_while_a_read_paste_settles_stops_the_restore() {
    let mut w = World::new();
    w.insert(1, "one");
    w.read();
    w.copy("last");
    w.run(2000);
    assert_eq!(w.clipboard(), "last");
    assert_eq!(
        w.last_of(1),
        Some(Inserted::Pasted(OldClipboard::UserCopiedSince))
    );
}

#[test]
fn quitting_keeps_an_unread_text() {
    let mut w = World::new();
    w.insert(1, "words");
    w.finish();
    assert_eq!(w.system.held, Held::Text("words".into()));
    assert!(!w.busy());
    assert_eq!(w.paste.wake_at(), None);
    w.insert(2, "two");
    assert_eq!(w.clipboard(), "words", "used after quitting");
}

#[test]
fn quitting_after_a_read_gives_the_old_clipboard_back() {
    let mut w = World::new();
    w.insert(1, "words");
    w.read();
    w.finish();
    assert_eq!(w.clipboard(), "theirs");
}

#[test]
fn quitting_leaves_every_unread_text_in_order() {
    let mut w = World::new();
    w.insert(1, "one");
    w.insert(2, "two");
    w.insert(3, "three");
    w.finish();
    assert_eq!(w.clipboard(), "one two three");
}

#[test]
fn quitting_while_a_text_is_waiting_keeps_it_and_those_behind_it() {
    let mut w = held(2000);
    w.system.modifiers = false;
    w.run(100);
    w.insert(2, "more");
    w.insert(3, "still");
    assert!(w.typed().is_empty(), "queued behind the waiting one");
    w.finish();
    assert_eq!(w.clipboard(), "words more still");
}

#[test]
fn quitting_leaves_what_the_user_copied_alone() {
    let mut w = World::new();
    w.insert(1, "words");
    w.user_copies("new");
    w.finish();
    assert_eq!(w.clipboard(), "new");
}

/// On quit the machine hands over the last text and says `finish` in the same turn: it is not typed.
#[test]
fn a_text_handed_over_as_the_app_quits_is_left_and_never_typed() {
    // Nothing else under way.
    for texts in [&["one "][..], &["one ", "two "]] {
        let mut w = World::new();
        for (id, text) in (1..).zip(texts) {
            w.hand_over(id, text);
        }
        assert!(w.typed().is_empty());
        assert_eq!(w.clipboard(), "theirs");
        w.finish();
        w.run(10_000);
        assert!(w.typed().is_empty());
        assert_eq!(w.system.held, Held::Text(texts.concat()));
    }

    // The one before has settled, is settling, or is still unread.
    for (read, wait, left) in [
        (true, 2000, "two"),
        (true, 500, "two"),
        (false, 500, "one two"),
    ] {
        let mut w = World::new();
        w.insert(1, "one");
        if read {
            w.read();
        }
        w.run(wait);
        w.hand_over(2, "two");
        w.finish();
        w.run(10_000);
        assert_eq!(w.typed(), ["one"], "{read} {wait}");
        assert_eq!(w.clipboard(), left, "{read} {wait}");
    }

    // A "Copy last text" in between starts nothing either.
    let mut w = World::new();
    w.hand_over(1, "words");
    w.copy("last");
    assert!(w.typed().is_empty());
    w.finish();
    assert_eq!(w.clipboard(), "words");
    assert!(w.typed().is_empty());
}

// Only on Windows: a clipboard another program holds open -------------------------------------------------------

/// "words" comes due while another program holds the clipboard.
fn busy_at_first() -> World {
    let mut w = World::new();
    w.system.busy = 4;
    w.insert(1, "words");
    assert!(w.typed().is_empty());
    assert_eq!(w.clipboard(), "theirs");
    w
}

#[test]
fn a_busy_clipboard_is_tried_again() {
    let mut w = busy_at_first();
    w.run(100);
    assert_eq!(w.typed(), ["words"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "theirs");
}

#[test]
fn something_copied_while_the_clipboard_is_busy_is_what_gets_saved() {
    let mut w = busy_at_first();
    w.user_copies("newer");
    w.run(200);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "newer");
}

#[test]
fn keys_pressed_while_the_clipboard_is_busy_are_waited_for() {
    let mut w = busy_at_first();
    w.system.modifiers = true;
    w.run(300);
    assert!(w.typed().is_empty());
    assert_eq!(w.system.promises, 0);
    w.system.modifiers = false;
    // The clipboard is still busy for a few tries.
    w.run(100);
    assert_eq!(w.typed(), ["words"]);
}

#[test]
fn quitting_or_copying_while_the_clipboard_is_busy_loses_nothing() {
    let mut w = busy_at_first();
    w.system.busy = 2;
    w.finish();
    assert_eq!(w.clipboard(), "words");

    let mut w = busy_at_first();
    w.copy("last");
    w.run(300);
    assert_eq!(w.typed(), ["words"]);
    w.read();
    w.run(1010);
    assert_eq!(w.clipboard(), "last", "the copy is kept and put back");
}

#[test]
fn quitting_while_the_clipboard_stays_busy_still_returns() {
    let mut w = World::new();
    w.system.busy = 1000;
    w.insert(1, "words");
    w.finish();
    assert!(w.system.busy < 1000 - 1);
}

#[test]
fn a_clipboard_that_stays_busy_fails_the_text_and_not_the_next_one() {
    let mut w = World::new();
    w.system.busy = 1000;
    w.insert(1, "one");
    w.insert(2, "two");
    w.run(190);
    assert_eq!(w.said_of(1), []);
    w.run(40);
    assert!(matches!(
        w.said_of(1)[..],
        [Inserted::Failed(InsertError::Clipboard(_))]
    ));
    w.system.busy = 0;
    w.run(40);
    assert_eq!(w.typed(), ["two"]);
    w.read();
    w.run(1010);
    assert_eq!(w.last_of(2), Some(RESTORED));
    assert_eq!(w.clipboard(), "theirs");
}

#[test]
fn a_busy_clipboard_delays_the_restore() {
    let mut w = World::new();
    w.insert(1, "words");
    w.read();
    w.run(960);
    w.system.busy = 4;
    w.run(40);
    assert_eq!(w.said_of(1), [Inserted::Read]);
    w.run(200);
    assert_eq!(w.last_of(1), Some(RESTORED));
    assert_eq!(w.clipboard(), "theirs");
}

#[test]
fn a_restore_that_never_gets_the_clipboard_gives_up() {
    let mut w = World::new();
    w.insert(1, "words");
    w.read();
    w.run(500);
    w.system.busy = 1000;
    w.run(3000);
    assert_eq!(w.last_of(1), Some(Inserted::Pasted(OldClipboard::NotKept)));
    assert!(!w.busy());
}

#[test]
fn a_restore_that_finds_the_clipboard_taken_leaves_it() {
    let mut w = World::new();
    w.insert(1, "words");
    w.read();
    w.system.snatched = true;
    w.run(1100);
    assert_eq!(
        w.last_of(1),
        Some(Inserted::Pasted(OldClipboard::UserCopiedSince))
    );
    assert_eq!(w.clipboard(), "words");
}

#[test]
fn words_that_go_back_wait_for_a_busy_clipboard_and_give_way_to_a_copy() {
    for copied in [false, true] {
        let mut w = given_up(true);
        w.insert(2, "two ");
        w.run(100);
        w.read();
        w.run(960);
        w.system.busy = 10;
        w.run(100);
        assert_eq!(w.clipboard(), "two ", "not yet written");
        if copied {
            w.user_copies("new");
        }
        w.run(300);
        assert_eq!(w.clipboard(), if copied { "new" } else { "one " });
        assert!(!w.busy());
    }
}

#[test]
fn giving_up_waits_for_a_busy_clipboard_and_still_sees_a_paste_by_hand() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "words");
    w.run(7900);
    w.system.busy = 1000;
    w.run(500);
    assert_eq!(w.said_of(1), [waiting(Reason::NotAllowed)]);
    w.read();
    assert_eq!(w.last_of(1), Some(Inserted::Read));
    w.system.busy = 0;
    w.run(1010);
    assert_eq!(w.last_of(1), Some(RESTORED));
}

#[test]
fn a_clipboard_busy_for_long_when_giving_up_keeps_the_promise() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one ");
    w.run(7900);
    w.system.busy = 1000;
    w.run(3000);
    assert_eq!(w.last_of(1), Some(left(Reason::NotAllowed)));
    assert_eq!(w.system.held, Held::Promise("one ".into()));
    assert!(!w.busy());
    // The words are still what comes back after the next paste.
    w.system.busy = 0;
    w.system.front = Front::Ready;
    dictate(&mut w, 2, "two ");
    assert_eq!(w.clipboard(), "one ");
}

#[test]
fn a_clipboard_that_breaks_when_giving_up_fails_the_text() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "words");
    w.system.breaks = true;
    w.run(9000);
    assert_eq!(w.last_of(1), Some(refused()));
    assert!(!w.busy());
}

#[test]
fn a_failed_promise_in_a_run_puts_back_what_was_kept() {
    // What the user had, kept through the run.
    let mut w = World::new();
    w.insert(1, "one");
    w.read();
    w.insert(2, "two");
    w.system.refuses = true;
    w.run(1200);
    assert_eq!(w.said_of(2), [refused()]);
    assert_eq!(w.clipboard(), "theirs");
    assert!(!w.busy());

    // Words nothing has read.
    let mut w = given_up(true);
    w.system.refuses = true;
    w.insert(2, "two ");
    w.run(100);
    assert_eq!(w.said_of(2), [refused()]);
    assert_eq!(w.clipboard(), "one ");
}

// Only on Windows: other differences ----------------------------------------------------------------------------

#[test]
fn a_copy_in_the_instant_before_the_keys_is_never_pasted() {
    let mut w = World::new();
    w.system.stolen = true;
    w.insert(1, "words");
    assert!(w.typed().is_empty());
    assert_eq!(w.said_of(1), [left(Reason::ReplacedByNext)]);
    assert_eq!(w.clipboard(), "stolen");
    assert!(!w.busy());
}

#[test]
fn keys_windows_does_not_take_count_as_refused() {
    let mut w = World::new();
    w.system.takes_keys = false;
    w.insert(1, "words");
    assert_eq!(w.said_of(1), [waiting(Reason::NotAllowed)]);
}

#[test]
fn an_administrators_window_ends_the_wait_for_late_keys() {
    let mut w = held(2000);
    // Its window hides the modifier keys: they read as up while the user may well still hold them.
    w.system.front = Front::Refuses;
    w.go_to(2);
    w.run(20);
    assert_eq!(w.last_of(1), Some(left(Reason::KeysHeld)));
    w.system.front = Front::Ready;
    w.go_to(1);
    w.system.modifiers = false;
    w.run(20_000);
    assert!(w.typed().is_empty());
    assert_eq!(w.clipboard(), "words");
}

#[test]
fn a_moment_with_nothing_in_front_says_nothing_about_the_app() {
    // While a text waits for a paste by hand.
    let mut w = World::new();
    w.insert(1, "one");
    w.run(1600);
    w.system.app = None;
    w.system.front = Front::Nothing;
    w.run(100);
    assert_eq!(w.said_of(1), [waiting(Reason::NotRead)]);

    // As the keys come up.
    let mut w = held(2000);
    w.system.app = None;
    w.system.front = Front::Nothing;
    w.system.modifiers = false;
    w.run(600);
    assert_eq!(w.said_of(1), [waiting(Reason::KeysHeld)]);
    w.go_to(1);
    w.system.front = Front::Ready;
    w.run(40);
    assert_eq!(w.typed(), ["words"]);

    // Not for ever.
    let mut w = held(2000);
    w.system.app = None;
    w.system.front = Front::Nothing;
    w.system.modifiers = false;
    w.run(1500);
    w.go_to(1);
    w.system.front = Front::Ready;
    w.run(2000);
    assert!(w.typed().is_empty());
}

#[test]
fn switching_putting_back_on_in_the_middle_of_a_run_does_not_save_our_own_text() {
    let mut w = World::new();
    w.paste.restore_clipboard(false);
    w.insert(1, "one");
    w.read();
    w.paste.restore_clipboard(true);
    w.insert(2, "two");
    w.run(1100);
    w.read();
    w.run(1010);
    assert_eq!(w.system.saves, 0);
    assert_eq!(w.last_of(2), Some(Inserted::Pasted(OldClipboard::NotKept)));
}

#[test]
fn an_empty_clipboard_is_put_back_empty() {
    let mut w = World::new();
    w.system.held = Held::Empty;
    w.insert(1, "words");
    w.read();
    w.run(1010);
    assert_eq!(w.last_of(1), Some(RESTORED));
    assert_eq!(w.system.held, Held::Empty);
}

#[test]
fn a_busy_clipboard_delays_the_copy_and_one_never_reached_is_dropped() {
    let mut w = World::new();
    w.system.busy = 4;
    w.copy("last");
    assert_eq!(w.clipboard(), "theirs");
    w.run(200);
    assert_eq!(w.system.held, Held::Text("last".into()));

    let mut w = World::new();
    w.system.busy = 100_000;
    w.copy("last");
    w.run(3000);
    assert!(!w.busy());
    assert_eq!(w.paste.wake_at(), None);
}

#[test]
fn quitting_keeps_a_copy_that_was_still_waiting() {
    let mut w = World::new();
    w.system.busy = 1;
    w.copy("last");
    w.finish();
    assert_eq!(w.system.held, Held::Text("last".into()));
}

// Only on Windows: a write that has to wait must not lose what is already there --------------------------------

/// "one" is waiting for a paste by hand, because an administrator's window was in front.
fn waiting_one() -> World {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one");
    w.run(500);
    w
}

#[test]
fn joining_waits_for_a_busy_clipboard_with_the_waiting_words_untouched() {
    let mut w = waiting_one();
    w.system.busy = 20;
    w.insert(2, "two");
    w.run(300);
    assert_eq!(w.system.held, Held::Promise("one".into()));
    assert_eq!(w.said_of(1), [waiting(Reason::NotAllowed)]);
    w.run(300);
    assert_eq!(w.system.held, Held::Promise("one two".into()));
    w.run(9000);
    for id in [1, 2] {
        assert_eq!(w.last_of(id), Some(left(Reason::NotAllowed)), "{id}");
    }
    assert_eq!(w.clipboard(), "one two");
}

#[test]
fn a_clipboard_that_stays_busy_while_joining_loses_neither_text() {
    let mut w = waiting_one();
    w.system.busy = 100_000;
    w.insert(2, "two");
    w.run(5000);
    assert_eq!(w.last_of(1), Some(left(Reason::NotAllowed)));
    assert!(matches!(w.last_of(2), Some(Inserted::Failed(_))));
    assert_eq!(w.system.held, Held::Promise("one".into()));
    // Free again: the words that had given way are written.
    w.system.busy = 0;
    w.run(100);
    assert_eq!(w.system.held, Held::Text("one".into()));
    assert!(!w.busy());
}

#[test]
fn a_copy_made_while_joining_waits_is_the_users() {
    for restore in [true, false] {
        let mut w = World::new();
        w.paste.restore_clipboard(restore);
        w.system.front = Front::Refuses;
        w.insert(1, "one");
        w.run(500);
        w.system.busy = 10;
        w.insert(2, "two");
        w.run(100);
        w.user_copies("new");
        w.system.front = Front::Ready;
        w.run(1000);
        assert_eq!(w.last_of(1), Some(left(Reason::ReplacedByNext)));
        // The second text takes its turn; the first is not written again.
        assert_eq!(w.typed(), ["two"]);
        w.read();
        w.run(1010);
        assert_eq!(w.clipboard(), if restore { "new" } else { "two" });
        assert_eq!(w.system.saves, u32::from(restore) * 2);
    }
}

#[test]
fn late_keys_write_nothing_so_a_busy_clipboard_cannot_stop_them() {
    let mut w = held(2000);
    w.system.busy = 1000;
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["words"]);
    assert_eq!(w.system.promises, 1);
}

#[test]
fn a_paste_by_hand_as_late_keys_come_due_is_not_followed_by_ours() {
    let mut w = held(2000);
    w.system.busy = 1000;
    w.system.modifiers = false;
    w.run(200);
    w.read();
    w.system.busy = 0;
    w.run(10_000);
    assert!(w.typed().is_empty());
    assert_eq!(w.last_of(1), Some(RESTORED));
}

#[test]
fn a_modifier_pressed_while_the_old_clipboard_is_copied_holds_the_keys() {
    let mut w = World::new();
    w.system.pressed_during_copy = true;
    w.insert(1, "words");
    assert!(w.typed().is_empty());
    assert_eq!(w.said_of(1), [waiting(Reason::KeysHeld)]);
    w.system.pressed_during_copy = false;
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["words"]);
    assert_eq!(w.system.saves, 1, "not read twice");
}

#[test]
fn a_text_handed_over_with_nothing_in_front_is_not_typed_anywhere() {
    let mut w = World::new();
    w.system.app = None;
    w.hand_over(1, "words");
    w.go_to(2);
    w.run(100);
    assert!(w.typed().is_empty());
    assert_eq!(
        w.said_of(1),
        [waiting(Reason::NoTarget), left(Reason::NoTarget)]
    );
}

#[test]
fn words_owed_to_the_clipboard_wait_as_long_as_nothing_else_does() {
    let mut w = given_up(true);
    w.insert(2, "two ");
    w.run(100);
    w.read();
    w.run(960);
    w.system.busy = 100_000;
    w.run(10_000);
    assert!(w.busy(), "still owed");
    w.system.busy = 0;
    w.run(40);
    assert_eq!(w.clipboard(), "one ");
    assert!(!w.busy());
}

#[test]
fn words_owed_when_another_text_comes_are_kept_for_after_it() {
    let mut w = given_up(true);
    w.insert(2, "two ");
    w.run(100);
    w.read();
    w.run(960);
    w.system.busy = 100_000;
    w.run(3000);
    w.insert(3, "six ");
    w.system.busy = 0;
    w.run(100);
    w.read();
    w.run(1010);
    assert_eq!(w.typed(), ["two ", "six "]);
    assert_eq!(w.clipboard(), "one ");
}

#[test]
fn the_users_copy_owed_back_is_restored_whenever_the_clipboard_frees_up() {
    let mut w = World::new();
    w.insert(1, "one");
    w.run(100);
    w.read();
    w.insert(2, "two");
    w.system.busy = 100_000;
    w.run(10_000);
    assert!(matches!(w.last_of(2), Some(Inserted::Failed(_))));
    assert_eq!(w.clipboard(), "one");
    w.system.busy = 0;
    w.run(40);
    assert_eq!(w.clipboard(), "theirs");
}

#[test]
fn quitting_tries_a_busy_clipboard_for_a_while() {
    let mut w = World::new();
    w.insert(1, "one");
    w.system.busy = 4;
    w.hand_over(2, "two");
    w.finish();
    assert_eq!(w.clipboard(), "one two");
    assert_eq!(w.system.pauses, 4);

    let mut w = World::new();
    w.system.busy = 1000;
    w.hand_over(1, "words");
    w.finish();
    assert_eq!(w.system.pauses, 100, "0.2 s, and no longer");
}

#[test]
fn a_copy_made_while_quitting_waits_for_the_clipboard_wins() {
    let mut w = waiting_one();
    w.system.busy = 5;
    w.system.copied_during_pause = true;
    w.finish();
    assert_eq!(w.clipboard(), "new");
}

#[test]
fn joined_texts_go_by_the_choice_made_when_they_are_pasted() {
    let mut w = World::new();
    w.system.front = Front::Refuses;
    w.insert(1, "one");
    w.run(100);
    w.paste.restore_clipboard(false);
    w.insert(2, "two");
    w.run(100);
    w.run(BY_HAND_AFTER.as_millis() as u64);
    w.read();
    w.run(GIVE_UP.as_millis() as u64);
    for id in [1, 2] {
        assert_eq!(
            w.last_of(id),
            Some(Inserted::Pasted(OldClipboard::NotWanted)),
            "{id}"
        );
    }
}

#[test]
fn a_join_with_a_key_down_waits_for_it_even_with_nothing_in_front_for_a_moment() {
    let mut w = held(2000);
    w.hand_over(2, "more");
    w.system.app = None;
    w.run(20);
    w.go_to(1);
    w.run(20);
    w.system.modifiers = false;
    w.run(400);
    assert_eq!(w.typed(), ["words more"]);
}

// Anything in any order ----------------------------------------------------------------------------------------

#[test]
fn every_text_ends_exactly_once_however_the_app_behaves() {
    // Every mix of: allowed or not, read after some time or never, and the gap to the next text.
    for front in [Front::Ready, Front::Refuses] {
        for reads_after in [None, Some(0), Some(700), Some(2000)] {
            for gap in [0, 100, 800, 1600, 3000, 9000] {
                let mut w = World::new();
                w.system.front = front;
                for id in 1..=3 {
                    w.insert(id, "words");
                    if let Some(after) = reads_after {
                        w.run(after);
                        w.read();
                    }
                    w.run(gap);
                }
                w.run(30_000);
                let mut finals: HashMap<SessionId, usize> = HashMap::new();
                for (id, what) in &w.system.reports {
                    if what.is_final() {
                        *finals.entry(*id).or_default() += 1;
                    } else {
                        assert!(!finals.contains_key(id), "news after the end of {id}");
                    }
                }
                let case = format!("{front:?} {reads_after:?} {gap}");
                assert_eq!(finals, HashMap::from([(1, 1), (2, 1), (3, 1)]), "{case}");
                assert!(!w.busy(), "{case}");
            }
        }
    }
}

/// A small repeatable random number generator, so that no test library is needed.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        // Numerical Recipes' constants.
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) % sides
    }
}

#[test]
fn no_word_is_typed_twice_or_elsewhere_and_every_text_ends_once_in_order() {
    for seed in 0..4000 {
        let mut dice = Dice(seed);
        let mut w = World::new();
        // The app each word was handed over in.
        let mut meant: Vec<(String, Option<u64>)> = Vec::new();
        for _ in 0..40 {
            let sent = w.system.pressed.len();
            match dice.roll(14) {
                0 | 1 => {
                    let id = meant.len() as u64 + 1;
                    let word = format!("w{id:03}");
                    meant.push((word.clone(), w.system.app));
                    w.insert(id, &word);
                }
                13 => {
                    let id = meant.len() as u64 + 1;
                    let word = format!("w{id:03}");
                    meant.push((word.clone(), w.system.app));
                    w.hand_over(id, &word);
                    assert_eq!(w.system.pressed.len(), sent, "seed {seed}: typed at once");
                }
                2 => w.read(),
                3 => w.user_copies("x"),
                4 => w.system.modifiers = !w.system.modifiers,
                5 => {
                    w.system.front = match dice.roll(3) {
                        0 => Front::Refuses,
                        1 => Front::Nothing,
                        _ => Front::Ready,
                    }
                }
                6 => w.system.app = [None, Some(1), Some(1), Some(2)][dice.roll(4) as usize],
                7 => w.system.busy = dice.roll(20) as u32,
                8 => w.paste.restore_clipboard(dice.roll(2) == 0),
                9 => {
                    w.system.cannot_copy = dice.roll(2) == 0;
                    w.system.refuses = dice.roll(8) == 0;
                    w.system.breaks = dice.roll(8) == 0;
                    w.system.takes_keys = dice.roll(8) != 0;
                }
                10 => {
                    w.copy("copy");
                    assert_eq!(w.system.pressed.len(), sent, "seed {seed}: typed at once");
                }
                11 => w.run(dice.roll(3000)),
                _ => w.run(dice.roll(100)),
            }
        }
        // Everything that waits has a deadline: let them all pass.
        w.system.busy = 0;
        w.system.modifiers = false;
        w.run(30_000);
        assert!(!w.busy(), "seed {seed}: not idle");
        assert_eq!(w.paste.wake_at(), None, "seed {seed}");
        for (word, app) in &meant {
            let typed: Vec<_> = w
                .system
                .pressed
                .iter()
                .filter(|(text, _)| text.contains(word))
                .collect();
            assert!(typed.len() <= 1, "seed {seed}: {word} twice");
            // With nothing in front at the time, there is no app it may be typed into.
            assert!(
                typed.iter().all(|(_, into)| app.is_some() && into == app),
                "seed {seed}: {word} elsewhere"
            );
        }
        let reports = &w.system.reports;
        let finals: Vec<SessionId> = reports
            .iter()
            .filter(|(_, outcome)| outcome.is_final())
            .map(|&(id, _)| id)
            .collect();
        assert_eq!(
            finals,
            (1..=meant.len() as u64).collect::<Vec<_>>(),
            "seed {seed}: {reports:?}"
        );
    }
}
