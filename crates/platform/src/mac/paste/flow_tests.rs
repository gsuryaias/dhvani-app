//! The paste rules with a made-up clock, clipboard and app.

use std::collections::HashMap;

use super::*;

/// The clipboard holds one string here, and "the app" reads when a test says so.
struct FakeDesk {
    clipboard: String,
    count: isize,
    modifiers: bool,
    command: bool,
    front: Option<i32>,
    target: Target,
    read: Option<Instant>,
    saves: usize,
    /// How many times a save says it is not done, and how many of those are left.
    save_steps: (usize, usize),
    /// Copied by the user during the last read of a save, which then returns what was there before.
    copied_in_last_read: Option<String>,
    /// Another program rewrites the clipboard all the time.
    churns: bool,
    promises: usize,
    restores: usize,
    /// The clipboard as it was each time Command+V was sent.
    pressed: Vec<String>,
    releases: usize,
    can_save: bool,
    refuses: bool,
    /// How many lookups of what is in front there have been, and which of them get no answer.
    lookups: usize,
    blind: Box<dyn Fn(usize) -> bool>,
}

impl FakeDesk {
    fn lookup(&mut self) -> Result<(), Unclear> {
        self.lookups += 1;
        if (self.blind)(self.lookups) {
            return Err(Unclear("made up"));
        }
        Ok(())
    }
}

/// About one lookup in `of` fails, in no regular order.
fn now_and_then(of: u64) -> Box<dyn Fn(usize) -> bool> {
    Box::new(move |n| ((n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32).is_multiple_of(of))
}

impl Desk for FakeDesk {
    type Saved = String;

    fn front(&mut self) -> Result<i32, Unclear> {
        self.lookup()?;
        self.front.ok_or(Unclear("no app in front"))
    }

    fn target(&mut self, app: i32) -> Result<Target, Unclear> {
        self.lookup()?;
        assert_eq!(
            Some(app),
            self.front,
            "asked about an app that is not in front"
        );
        Ok(self.target)
    }

    fn modifiers_down(&mut self) -> bool {
        self.modifiers || self.command
    }

    fn change_count(&mut self) -> isize {
        self.count
    }

    fn begin_save(&mut self) {
        self.saves += 1;
        self.save_steps.1 = self.save_steps.0;
    }

    fn save_step(&mut self) -> Option<Option<String>> {
        self.count += isize::from(self.churns);
        if self.save_steps.1 > 0 {
            self.save_steps.1 -= 1;
            return None;
        }
        let kept = self.can_save.then(|| self.clipboard.clone());
        if let Some(newer) = self.copied_in_last_read.take() {
            self.clipboard = newer;
            self.count += 1;
        }
        Some(kept)
    }

    fn promise(&mut self, text: &str) -> Result<isize, String> {
        self.promises += 1;
        self.count += 1;
        self.read = None;
        if self.refuses {
            self.clipboard.clear();
            return Err("busy".into());
        }
        self.clipboard = text.to_owned();
        Ok(self.count)
    }

    fn read_at(&mut self) -> Option<Instant> {
        self.read
    }

    fn restore(&mut self, saved: &String) {
        self.count += 1;
        self.restores += 1;
        self.clipboard = saved.clone();
    }

    fn plain(&mut self, text: &str) -> Result<isize, String> {
        self.count += 1;
        self.read = None;
        self.clipboard = text.to_owned();
        Ok(self.count)
    }

    fn press_paste(&mut self) {
        self.pressed.push(self.clipboard.clone());
    }

    fn release_command(&mut self) {
        self.releases += 1;
    }
}

struct Rig {
    flow: Flow<FakeDesk>,
    start: Instant,
    now: u64,
    /// Everything that came out, in order.
    said: Vec<(SessionId, Inserted)>,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            flow: Flow::new(FakeDesk {
                clipboard: "theirs".into(),
                count: 1,
                modifiers: false,
                command: false,
                front: Some(1),
                target: Target::Allowed,
                read: None,
                saves: 0,
                save_steps: (0, 0),
                copied_in_last_read: None,
                churns: false,
                promises: 0,
                restores: 0,
                pressed: Vec::new(),
                releases: 0,
                can_save: true,
                refuses: false,
                lookups: 0,
                blind: Box::new(|_| false),
            }),
            start: Instant::now(),
            now: 0,
            said: Vec::new(),
        }
    }

    fn time(&self) -> Instant {
        self.start + Duration::from_millis(self.now)
    }

    /// Hands a text over, and gives the timer its next turn.
    fn insert(&mut self, id: SessionId, text: &str) {
        self.hand_over(id, text);
        let now = self.time();
        self.flow.step(now);
        self.said.extend(self.flow.take());
    }

    /// Only hands a text over. The timer has not had its turn yet.
    fn hand_over(&mut self, id: SessionId, text: &str) {
        self.flow.insert(id, Spoken::new(text));
        assert!(self.flow.busy(), "nothing would start the timer");
    }

    /// Moves the clock on in 10 ms steps, as the timer does.
    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + 10).min(end);
            let now = self.time();
            self.flow.step(now);
            self.said.extend(self.flow.take());
        }
    }

    /// The app reads the clipboard now.
    fn read(&mut self) {
        self.flow.desk.read = Some(self.time());
        self.run(10);
    }

    fn user_copies(&mut self, text: &str) {
        self.flow.desk.count += 1;
        self.flow.desk.clipboard = text.into();
    }

    fn said_of(&self, id: SessionId) -> Vec<Inserted> {
        self.said
            .iter()
            .filter(|(of, _)| *of == id)
            .map(|(_, what)| what.clone())
            .collect()
    }

    fn clipboard(&self) -> &str {
        &self.flow.desk.clipboard
    }
}

#[test]
fn a_read_paste_puts_the_old_clipboard_back_a_second_later() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    assert_eq!(rig.flow.desk.pressed, ["words"]);
    rig.run(50);
    rig.read();
    rig.run(940);
    assert_eq!(rig.clipboard(), "words", "too early to put it back");
    assert_eq!(rig.said_of(1), [Inserted::Read]);
    rig.run(100);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(
        rig.said_of(1),
        [Inserted::Read, Inserted::Pasted(OldClipboard::Restored)]
    );
    assert!(!rig.flow.busy());
}

#[test]
fn command_is_held_a_moment_after_v() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.run(90);
    assert_eq!(rig.flow.desk.releases, 0);
    rig.run(20);
    assert_eq!(rig.flow.desk.releases, 1);
}

#[test]
fn something_the_user_copied_meanwhile_stays() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.read();
    rig.run(500);
    rig.user_copies("new");
    rig.run(1000);
    assert_eq!(rig.clipboard(), "new");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::Pasted(OldClipboard::UserCopiedSince))
    );
}

#[test]
fn an_unread_paste_asks_for_command_v_and_gives_up_after_eight_seconds() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.run(1490);
    assert_eq!(rig.said_of(1), []);
    rig.run(20);
    assert_eq!(rig.said_of(1), [Inserted::Waiting(Reason::NotRead)]);
    rig.run(6480);
    assert_eq!(rig.said_of(1).len(), 1);
    rig.run(20);
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::NotRead))
    );
    assert_eq!(rig.clipboard(), "words", "it stays for the user");
    assert_eq!(rig.flow.desk.restores, 0);
}

#[test]
fn a_late_read_after_the_keys_still_restores_after_one_second() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.run(2000);
    rig.read();
    rig.run(1000);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(
        rig.said_of(1),
        [
            Inserted::Waiting(Reason::NotRead),
            Inserted::Read,
            Inserted::Pasted(OldClipboard::Restored)
        ]
    );
}

#[test]
fn nothing_is_typed_where_pasting_is_not_allowed() {
    for (target, reason) in [
        (Target::NotAllowed, Reason::NotAllowed),
        (Target::Nowhere, Reason::NoTarget),
    ] {
        let mut rig = Rig::new();
        rig.flow.desk.target = target;
        rig.insert(1, "words");
        assert_eq!(rig.said_of(1), [Inserted::Waiting(reason)]);
        rig.run(9000);
        assert!(rig.flow.desk.pressed.is_empty());
        assert_eq!(rig.clipboard(), "words");
        assert_eq!(rig.said_of(1).last(), Some(&Inserted::OnClipboard(reason)));
    }
}

#[test]
fn with_nothing_sent_a_paste_by_hand_restores_only_when_the_paste_would_be_given_up() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "words");
    rig.run(1300);
    rig.read();
    rig.run(4000);
    assert_eq!(
        rig.clipboard(),
        "words",
        "the user may still press Command+V"
    );
    rig.run(2700);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::Pasted(OldClipboard::Restored))
    );
}

#[test]
fn held_modifiers_delay_the_keys() {
    let mut rig = Rig::new();
    rig.flow.desk.modifiers = true;
    rig.insert(1, "words");
    rig.run(500);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(
        rig.clipboard(),
        "theirs",
        "nothing is written while waiting"
    );
    rig.flow.desk.modifiers = false;
    rig.run(10);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
}

/// The user holds the modifiers of the hotkey for this long while "words" comes due.
fn held(ms: u64) -> Rig {
    let mut rig = Rig::new();
    rig.flow.desk.modifiers = true;
    rig.insert(1, "words");
    rig.run(ms);
    rig
}

#[test]
fn modifiers_held_for_a_second_are_told_and_the_keys_still_come_when_they_go_up() {
    let mut rig = held(990);
    assert_eq!(rig.said_of(1), []);
    rig.run(20);
    assert_eq!(rig.said_of(1), [Inserted::Waiting(Reason::KeysHeld)]);
    rig.flow.desk.modifiers = false;
    rig.run(290);
    assert!(
        rig.flow.desk.pressed.is_empty(),
        "not yet: see what else the user does"
    );
    rig.run(30);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(rig.flow.desk.saves, 1);
    assert_eq!(
        rig.said_of(1),
        [
            Inserted::Waiting(Reason::KeysHeld),
            Inserted::Read,
            Inserted::Pasted(OldClipboard::Restored)
        ]
    );
}

#[test]
fn a_hold_as_long_as_a_dictation_gives_nothing_up() {
    let mut rig = held(200_000);
    assert_eq!(rig.said_of(1).len(), 1);
    rig.flow.desk.modifiers = false;
    rig.run(400);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
}

#[test]
fn a_modifier_going_down_again_starts_the_wait_over() {
    let mut rig = held(2000);
    rig.flow.desk.modifiers = false;
    rig.run(200);
    rig.flow.desk.modifiers = true;
    rig.run(200);
    rig.flow.desk.modifiers = false;
    rig.run(200);
    assert!(rig.flow.desk.pressed.is_empty());
    rig.run(200);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
}

#[test]
fn a_paste_by_hand_as_the_keys_come_up_is_not_followed_by_ours() {
    // At once after the message, and well after it.
    for hold in [1100, 5000] {
        let mut rig = held(hold);
        rig.flow.desk.modifiers = false;
        rig.run(100);
        rig.flow.desk.command = true;
        rig.run(30);
        rig.read();
        rig.run(80);
        rig.flow.desk.command = false;
        rig.run(20_000);
        assert!(rig.flow.desk.pressed.is_empty(), "{hold}");
        assert!(
            rig.said_of(1).last().is_some_and(Inserted::is_final),
            "{hold}"
        );
    }
}

#[test]
fn command_still_down_holds_our_keys_back_until_the_read_is_seen() {
    let mut rig = held(2000);
    rig.flow.desk.modifiers = false;
    rig.flow.desk.command = true;
    rig.run(2000);
    assert!(rig.flow.desk.pressed.is_empty());
    rig.read();
    rig.flow.desk.command = false;
    rig.run(20_000);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::Pasted(OldClipboard::Restored))
    );
}

#[test]
fn a_text_something_has_read_gets_no_late_keys() {
    let mut rig = held(1100);
    rig.read();
    rig.flow.desk.modifiers = false;
    rig.run(20_000);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.clipboard(), "words");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::KeysHeld))
    );
}

#[test]
fn late_keys_go_into_no_other_app() {
    let mut rig = held(2000);
    rig.flow.desk.front = Some(2);
    rig.flow.desk.modifiers = false;
    rig.run(400);
    // Coming back later does not bring them either: the chance has passed.
    rig.flow.desk.front = Some(1);
    rig.run(20_000);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.clipboard(), "words");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::KeysHeld))
    );
}

#[test]
fn what_the_user_copies_during_the_hold_stays_and_nothing_is_typed() {
    let mut rig = held(2000);
    rig.user_copies("new");
    rig.flow.desk.modifiers = false;
    rig.run(1000);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.clipboard(), "new");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::ReplacedByNext))
    );
}

#[test]
fn keys_that_never_come_up_are_given_up_on() {
    let mut rig = held(359_000);
    assert!(rig.flow.busy());
    rig.run(20_000);
    assert!(!rig.flow.busy());
    assert_eq!(rig.clipboard(), "words");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::KeysHeld))
    );
}

#[test]
fn a_second_text_during_the_hold_joins_the_first_and_both_arrive_in_one_paste() {
    let mut rig = held(2000);
    rig.insert(2, "more");
    rig.run(10);
    assert_eq!(rig.clipboard(), "words more");
    rig.flow.desk.modifiers = false;
    rig.run(400);
    assert_eq!(rig.flow.desk.pressed, ["words more"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "theirs");
    for id in [1, 2] {
        assert_eq!(
            rig.said_of(id).last(),
            Some(&Inserted::Pasted(OldClipboard::Restored)),
            "{id}"
        );
    }
}

#[test]
fn a_text_is_typed_only_into_the_app_it_was_ready_for() {
    // The app changes within the second the keys are waited for.
    let mut rig = held(500);
    rig.flow.desk.front = Some(2);
    rig.flow.desk.modifiers = false;
    rig.run(100);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(
        rig.said_of(1),
        [
            Inserted::Waiting(Reason::NoTarget),
            Inserted::OnClipboard(Reason::NoTarget)
        ]
    );
}

/// One run of the grid below: what the user and the other programs do, and when, in milliseconds.
#[derive(Clone, Copy, Debug)]
struct Mix {
    /// The hotkey's modifiers are down until then.
    hold: u64,
    second_at: u64,
    third_after: Option<u64>,
    /// A paste by hand, so long after the pill asked for it and the keys are up; from the keyboard, or else a menu.
    hand: Option<(u64, bool)>,
    /// Lookups of what is in front fail now and then.
    blind: bool,
    /// When another app comes to the front.
    switch_at: Option<u64>,
    /// A program reads every promise at once, so that macOS reports nothing after it.
    watched: bool,
    restore: bool,
}

/// Every word is typed once, pasted by hand once or left on the clipboard, and typed only into the app that was
/// in front when it was ready. The app reads what our keys send it.
fn check(mix: Mix) {
    let mut rig = Rig::new();
    if mix.blind {
        rig.flow.desk.blind = now_and_then(5);
    }
    let third_at = mix.third_after.map(|after| mix.second_at + after);
    // What our keys sent, with the app each went into; what the user pasted; what each word was meant for.
    let mut typed: Vec<(String, Option<i32>)> = Vec::new();
    let mut by_hand = String::new();
    let mut meant = vec![("one", 1, Some(1))];
    let (mut promises, mut told, mut command_at) = (0, None, None);
    rig.flow.desk.modifiers = mix.hold > 0;
    rig.flow.set_restore(mix.restore);
    rig.insert(1, "one");
    for now in (20..50_000).step_by(20) {
        for (at, id, word) in [(Some(mix.second_at), 2, "two"), (third_at, 3, "six")] {
            if at == Some(now) {
                meant.push((word, id, rig.flow.desk.front));
                rig.insert(id, word);
            }
        }
        if now == mix.hold {
            rig.flow.desk.modifiers = false;
        }
        if mix.switch_at == Some(now) {
            rig.flow.desk.front = Some(2);
        }
        if told.is_none()
            && rig
                .said
                .iter()
                .any(|(_, o)| matches!(o, Inserted::Waiting(_)))
        {
            told = Some(now);
        }
        if let (Some((after, keys)), Some(told)) = (mix.hand, told) {
            // Nobody pastes by hand what they have just seen typed.
            if now == told.max(mix.hold) + after && typed.is_empty() {
                by_hand = rig.clipboard().to_owned();
                if keys {
                    rig.flow.desk.command = true;
                    command_at = Some(now);
                }
                let at = rig.time();
                rig.flow.desk.read.get_or_insert(at);
            }
        }
        if command_at.is_some_and(|at| now == at + 80) {
            rig.flow.desk.command = false;
        }
        rig.run(20);
        let at = rig.time();
        if mix.watched && rig.flow.desk.promises > promises {
            rig.flow.desk.read.get_or_insert(at);
        }
        promises = rig.flow.desk.promises;
        if rig.flow.desk.pressed.len() > typed.len() {
            let text = rig.flow.desk.pressed[typed.len()].clone();
            typed.push((text, rig.flow.desk.front));
            rig.flow.desk.read.get_or_insert(at);
        }
    }
    let left = rig.clipboard().to_owned();
    let seen = format!("{mix:?}: typed {typed:?}, by hand {by_hand:?}, left {left:?}");
    // What is dictated once the keys are up is typed where the user is, whatever waits or was given up on.
    let newest = third_at.unwrap_or(mix.second_at);
    if newest > mix.hold && mix.switch_at.is_none_or(|at| at <= newest) {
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
            !ours.is_empty() || theirs || left.contains(word),
            "{word} lost: {seen}"
        );
        assert!(
            ours.iter().all(|(_, into)| *into == app),
            "{word} in the wrong app: {seen}"
        );
        let ends = rig.said_of(id).iter().filter(|o| o.is_final()).count();
        assert_eq!(ends, 1, "{word}: {seen}");
    }
    assert!(!rig.flow.busy(), "{seen}");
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
                        for (watched, blind) in
                            [(false, false), (false, true), (true, false), (true, true)]
                        {
                            for restore in [false, true] {
                                check(Mix {
                                    blind,
                                    hold,
                                    second_at,
                                    third_after,
                                    hand,
                                    switch_at,
                                    watched,
                                    restore,
                                });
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
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.run(700);
    rig.read();
    rig.insert(2, "two");
    rig.run(900);
    assert_eq!(
        rig.flow.desk.pressed,
        ["one"],
        "the app may still be reading"
    );
    rig.run(200);
    assert_eq!(rig.flow.desk.pressed, ["one", "two"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(rig.flow.desk.saves, 1, "our own text was never saved");
    assert_eq!(rig.flow.desk.restores, 1);
    for id in [1, 2] {
        assert_eq!(
            rig.said_of(id),
            [Inserted::Read, Inserted::Pasted(OldClipboard::Restored)]
        );
    }
}

#[test]
fn a_text_waits_a_second_and_a_half_for_an_unread_one() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.run(200);
    rig.insert(2, "two");
    rig.run(1290);
    assert_eq!(rig.flow.desk.pressed, ["one"]);
    rig.run(30);
    assert_eq!(rig.flow.desk.pressed, ["one", "two"]);
    assert_eq!(
        rig.said_of(1),
        [Inserted::OnClipboard(Reason::ReplacedByNext)]
    );
    rig.read();
    rig.run(1010);
    // Nothing read the first, so its words stand where the user's copy would have come back.
    assert_eq!(rig.clipboard(), "one");
    assert_eq!(rig.flow.desk.saves, 1);
}

#[test]
fn a_new_text_joins_one_that_is_waiting_for_the_user() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "one ");
    rig.run(100);
    rig.insert(2, "two ");
    rig.run(10);
    assert_eq!(rig.clipboard(), "one two ", "one space, not two");
    assert_eq!(rig.flow.desk.saves, 1);
    rig.run(9000);
    for id in [1, 2] {
        assert_eq!(
            rig.said_of(id).last(),
            Some(&Inserted::OnClipboard(Reason::NotAllowed)),
            "{id}"
        );
    }
    assert_eq!(rig.clipboard(), "one two ");
}

#[test]
fn a_queued_text_that_comes_due_in_another_app_is_left_for_the_user() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.run(100);
    rig.read();
    rig.insert(2, "two");
    rig.flow.desk.front = Some(2);
    rig.run(1200);
    assert_eq!(rig.flow.desk.pressed, ["one"]);
    assert_eq!(
        rig.said_of(2),
        [
            Inserted::Waiting(Reason::NoTarget),
            Inserted::OnClipboard(Reason::NoTarget)
        ]
    );
    assert_eq!(rig.clipboard(), "two");
}

#[test]
fn a_paste_after_one_that_gave_up_puts_the_unread_words_back_without_reading_them() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.run(9000);
    rig.insert(2, "two");
    rig.run(100);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.flow.desk.saves, 1);
    assert_eq!(rig.clipboard(), "one", "the unread text is the user's now");
}

/// A dictation that could not be pasted where it was wanted, given up on: its words are on the clipboard, and
/// the user has gone to another app.
fn given_up(restore: bool) -> Rig {
    let mut rig = Rig::new();
    rig.flow.set_restore(restore);
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "one ");
    rig.run(9000);
    assert_eq!(rig.clipboard(), "one ");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::NotAllowed))
    );
    rig.flow.desk.target = Target::Allowed;
    rig.flow.desk.front = Some(2);
    rig
}

/// Dictates `word` where the user is now, and the app reads it.
fn dictate(rig: &mut Rig, id: SessionId, word: &str) {
    rig.insert(id, word);
    rig.run(100);
    rig.read();
    rig.run(1010);
}

#[test]
fn words_given_up_on_are_what_comes_back_after_each_later_paste() {
    for restore in [true, false] {
        let mut rig = given_up(restore);
        dictate(&mut rig, 2, "two ");
        assert_eq!(rig.flow.desk.pressed, ["two "]);
        assert_eq!(rig.clipboard(), "one ", "{restore}");
        rig.flow.desk.front = Some(1);
        dictate(&mut rig, 3, "six ");
        assert_eq!(rig.flow.desk.pressed, ["two ", "six "]);
        assert_eq!(rig.clipboard(), "one ", "{restore}");
        assert_eq!(
            rig.flow.desk.saves,
            usize::from(restore),
            "ours are not read"
        );
        let old = if restore {
            OldClipboard::Restored
        } else {
            OldClipboard::NotWanted
        };
        for id in [2, 3] {
            assert_eq!(rig.said_of(id).last(), Some(&Inserted::Pasted(old)), "{id}");
        }
    }
}

#[test]
fn more_texts_that_wait_join_the_ones_kept_in_order() {
    let mut rig = given_up(true);
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(2, "two ");
    rig.run(100);
    assert_eq!(rig.clipboard(), "two ", "Command+V gives the newest");
    rig.run(9000);
    assert_eq!(rig.clipboard(), "one two ");
    rig.flow.desk.target = Target::Allowed;
    rig.flow.desk.front = Some(1);
    dictate(&mut rig, 3, "six ");
    assert_eq!(rig.flow.desk.pressed, ["six "]);
    assert_eq!(rig.clipboard(), "one two ");
}

#[test]
fn a_waiting_text_gives_way_to_one_for_another_app() {
    for target in [Target::Allowed, Target::NotAllowed] {
        let mut rig = Rig::new();
        rig.flow.desk.target = Target::NotAllowed;
        rig.insert(1, "one ");
        rig.run(200);
        rig.flow.desk.target = target;
        rig.flow.desk.front = Some(2);
        rig.insert(2, "two ");
        rig.run(100);
        assert_eq!(
            rig.said_of(1),
            [
                Inserted::Waiting(Reason::NotAllowed),
                Inserted::OnClipboard(Reason::NotAllowed)
            ],
        );
        assert_eq!(rig.clipboard(), "two ", "{target:?}");
        if target == Target::Allowed {
            assert_eq!(rig.flow.desk.pressed, ["two "]);
        }
        // The keys' read, or the user's own paste.
        rig.run(1000);
        rig.read();
        rig.run(9000);
        assert_eq!(rig.clipboard(), "one ", "{target:?}");
    }
}

#[test]
fn going_to_another_app_reports_a_waiting_text_at_once_and_a_paste_by_hand_still_counts() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "one");
    rig.run(2000);
    assert_eq!(rig.said_of(1), [Inserted::Waiting(Reason::NotAllowed)]);
    rig.flow.desk.front = Some(2);
    rig.run(20);
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::NotAllowed))
    );
    rig.read();
    rig.run(9000);
    assert_eq!(rig.clipboard(), "theirs", "pasted, so theirs comes back");
    assert_eq!(rig.said_of(1).len(), 2);
}

#[test]
fn words_reported_left_are_never_typed_with_a_later_text() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "one ");
    rig.run(200);
    rig.flow.desk.front = Some(2);
    rig.run(20);
    // Back in the first app, which may be pasted into by now.
    rig.flow.desk.front = Some(1);
    rig.flow.desk.target = Target::Allowed;
    dictate(&mut rig, 2, "two ");
    assert_eq!(rig.flow.desk.pressed, ["two "]);
    assert_eq!(rig.clipboard(), "one ");
}

#[test]
fn a_text_whose_keys_are_still_held_gives_way_to_one_for_another_app() {
    let mut rig = held(1200);
    rig.flow.desk.front = Some(2);
    rig.insert(2, "more");
    rig.run(2000);
    rig.flow.desk.modifiers = false;
    rig.run(400);
    assert_eq!(rig.flow.desk.pressed, ["more"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "words");
}

#[test]
fn a_waiting_text_that_something_has_read_is_never_typed_and_the_next_one_is() {
    // A watcher's read, or the user's own paste from a menu: macOS says the same, and nothing more after it.
    let mut rig = held(1200);
    rig.read();
    rig.insert(2, "more");
    rig.run(2000);
    rig.flow.desk.modifiers = false;
    rig.run(400);
    assert_eq!(rig.flow.desk.pressed, ["more"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "words");
}

#[test]
fn keys_that_went_out_unread_are_kept_for_after_the_next_text() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.run(1600);
    assert_eq!(rig.said_of(1), [Inserted::Waiting(Reason::NotRead)]);
    dictate(&mut rig, 2, "two");
    assert_eq!(rig.flow.desk.pressed, ["one", "two"]);
    assert_eq!(rig.clipboard(), "one");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::NotRead))
    );
}

#[test]
fn what_the_user_copies_after_words_were_left_there_wins() {
    let mut rig = given_up(true);
    rig.user_copies("new");
    dictate(&mut rig, 2, "two ");
    assert_eq!(rig.clipboard(), "new");
}

/// The state machine's last two effects of a quit: one more text, and `finish` with no turn of the timer between.
#[test]
fn the_last_text_of_a_quit_is_left_on_the_clipboard_and_not_typed() {
    for texts in [&["one "][..], &["one ", "two "]] {
        let mut rig = Rig::new();
        for (id, text) in (1..).zip(texts) {
            rig.hand_over(id, text);
        }
        rig.flow.finish();
        rig.run(2_000);
        assert_eq!(rig.clipboard(), texts.concat());
        assert!(rig.flow.desk.pressed.is_empty());
    }
}

/// The state machine sends every text once, so both stay, though the second begins with the words of the first.
#[test]
fn quitting_keeps_a_text_whose_words_the_next_one_repeats() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "ok ");
    rig.insert(2, "ok then ");
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "ok ok then ");
}

#[test]
fn quitting_while_the_first_text_waits_leaves_every_word_once() {
    for (app, target) in [(1, Target::NotAllowed), (2, Target::Allowed)] {
        let mut rig = Rig::new();
        rig.flow.desk.target = Target::NotAllowed;
        rig.insert(1, "one ");
        rig.run(200);
        rig.flow.desk.front = Some(app);
        rig.flow.desk.target = target;
        rig.hand_over(2, "two ");
        rig.flow.finish();
        assert_eq!(rig.clipboard(), "one two ");
        assert!(rig.flow.desk.pressed.is_empty());
    }
}

#[test]
fn quitting_at_each_point_after_words_were_left_keeps_them() {
    let quit = |mut rig: Rig| {
        rig.flow.finish();
        rig.clipboard().to_owned()
    };

    // Nothing else under way, or the next one not begun.
    assert_eq!(quit(given_up(true)), "one ");

    // The next is ready as the user quits.
    let mut rig = given_up(true);
    rig.insert(2, "two ");
    assert_eq!(quit(rig), "one two ");

    // Its keys waited for, sent and unread, and waiting for the user.
    for (modifiers, target) in [
        (true, Target::Allowed),
        (false, Target::Allowed),
        (false, Target::NotAllowed),
    ] {
        let mut rig = given_up(true);
        rig.flow.desk.modifiers = modifiers;
        rig.flow.desk.target = target;
        rig.insert(2, "two ");
        rig.run(100);
        assert_eq!(quit(rig), "one two ", "{modifiers} {target:?}");
    }

    // Read: the words it replaced come back.
    let mut rig = given_up(true);
    rig.insert(2, "two ");
    rig.run(100);
    rig.read();
    rig.run(100);
    assert_eq!(quit(rig), "one ");

    // The third, in the first app.
    let mut rig = given_up(true);
    dictate(&mut rig, 2, "two ");
    rig.flow.desk.front = Some(1);
    rig.insert(3, "six ");
    rig.run(100);
    assert_eq!(quit(rig), "one six ");

    // The user's own copy.
    let mut rig = given_up(true);
    rig.user_copies("new");
    assert_eq!(quit(rig), "new");
}

#[test]
fn with_putting_back_off_the_clipboard_is_never_read() {
    let mut rig = Rig::new();
    rig.flow.set_restore(false);
    rig.insert(1, "words");
    rig.read();
    rig.run(1010);
    assert_eq!(rig.flow.desk.saves, 0);
    assert_eq!(rig.flow.desk.restores, 0);
    assert_eq!(rig.clipboard(), "words");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::Pasted(OldClipboard::NotWanted))
    );
}

#[test]
fn a_change_of_that_choice_counts_from_the_next_paste() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.flow.set_restore(false);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "theirs");
    rig.insert(2, "two");
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "two");
}

#[test]
fn a_clipboard_that_could_not_be_saved_is_reported_as_gone() {
    let mut rig = Rig::new();
    rig.flow.desk.can_save = false;
    rig.insert(1, "words");
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "words");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::Pasted(OldClipboard::NotKept))
    );
}

#[test]
fn a_refusing_clipboard_fails_the_text_and_keeps_what_was_there() {
    let mut rig = Rig::new();
    rig.flow.desk.refuses = true;
    rig.insert(1, "words");
    assert_eq!(
        rig.said_of(1),
        [Inserted::Failed(InsertError::Clipboard("busy".into()))]
    );
    assert_eq!(rig.clipboard(), "theirs");
    assert!(rig.flow.desk.pressed.is_empty());
    assert!(!rig.flow.busy());
}

#[test]
fn with_nothing_sent_a_read_at_once_is_a_watcher_and_the_words_stay() {
    for target in [Target::NotAllowed, Target::Nowhere] {
        let mut rig = Rig::new();
        rig.flow.desk.target = target;
        rig.insert(1, "words");
        rig.run(300);
        rig.read();
        rig.run(20_000);
        assert_eq!(rig.clipboard(), "words", "{target:?}");
        assert_eq!(rig.flow.desk.restores, 0);
        assert!(matches!(
            rig.said_of(1)[..],
            [Inserted::Waiting(_), Inserted::OnClipboard(_)]
        ));
    }
}

#[test]
fn after_the_keys_an_early_read_still_counts() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.read();
    rig.run(2000);
    assert_eq!(rig.clipboard(), "theirs");
}

#[test]
fn copy_leaves_ordinary_text_and_ends_a_waiting_paste() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "one");
    let now = rig.time();
    rig.flow.copy(now, &Spoken::new("last"));
    rig.said.extend(rig.flow.take());
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::OnClipboard(Reason::ReplacedByNext))
    );
    rig.run(10_000);
    assert_eq!(rig.clipboard(), "last");
    assert_eq!(rig.flow.desk.restores, 0);
    assert_eq!(rig.said.len(), 2, "copy itself says nothing");
}

#[test]
fn copy_while_a_read_paste_settles_stops_the_restore() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.read();
    let now = rig.time();
    rig.flow.copy(now, &Spoken::new("last"));
    rig.said.extend(rig.flow.take());
    rig.run(2000);
    assert_eq!(rig.clipboard(), "last");
    assert_eq!(
        rig.said_of(1).last(),
        Some(&Inserted::Pasted(OldClipboard::UserCopiedSince))
    );
}

#[test]
fn quitting_keeps_an_unread_text() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "words");
    assert_eq!(rig.flow.desk.releases, 1, "Command is let go");
    assert!(!rig.flow.busy());
}

#[test]
fn quitting_after_a_read_gives_the_old_clipboard_back() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.read();
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "theirs");
}

#[test]
fn quitting_leaves_every_unread_text_in_order() {
    let mut rig = Rig::new();
    rig.insert(1, "one");
    rig.insert(2, "two");
    rig.insert(3, "three");
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "one two three");
}

#[test]
fn quitting_while_a_text_is_waiting_keeps_it_and_those_behind_it() {
    let mut rig = held(2000);
    rig.flow.desk.modifiers = false;
    rig.run(100);
    rig.insert(2, "more");
    rig.insert(3, "still");
    assert!(
        rig.flow.desk.pressed.is_empty(),
        "queued behind the waiting one"
    );
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "words more still");
}

#[test]
fn quitting_leaves_what_the_user_copied_alone() {
    let mut rig = Rig::new();
    rig.insert(1, "words");
    rig.user_copies("new");
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "new");
}

/// A clipboard that takes several turns to copy.
fn slow_to_save() -> Rig {
    let mut rig = Rig::new();
    rig.flow.desk.save_steps = (5, 0);
    rig.insert(1, "words");
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.clipboard(), "theirs", "untouched until it is copied");
    rig
}

#[test]
fn a_clipboard_is_copied_over_several_turns_before_the_keys() {
    let mut rig = slow_to_save();
    rig.run(100);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(rig.flow.desk.saves, 1);
}

#[test]
fn something_copied_while_the_save_runs_is_what_gets_saved() {
    let mut rig = slow_to_save();
    rig.run(20);
    rig.user_copies("newer");
    rig.run(200);
    assert_eq!(rig.flow.desk.saves, 2);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "newer");
}

#[test]
fn something_copied_during_the_last_read_is_what_gets_saved() {
    let mut rig = Rig::new();
    rig.flow.desk.copied_in_last_read = Some("newer".into());
    rig.insert(1, "words");
    rig.run(100);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "newer");
}

#[test]
fn a_clipboard_that_will_not_hold_still_does_not_hold_the_words_back() {
    let mut rig = Rig::new();
    rig.flow.desk.churns = true;
    rig.insert(1, "words");
    rig.run(100);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
    assert_eq!(rig.flow.desk.saves, 4);
    rig.flow.desk.churns = false;
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "words", "nothing was kept to put back");
}

#[test]
fn keys_pressed_while_the_save_runs_are_waited_for_and_it_is_not_read_twice() {
    let mut rig = slow_to_save();
    rig.flow.desk.modifiers = true;
    rig.run(300);
    assert!(rig.flow.desk.pressed.is_empty());
    rig.flow.desk.modifiers = false;
    rig.run(20);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
    assert_eq!(rig.flow.desk.saves, 1);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "theirs");
}

#[test]
fn quitting_or_copying_during_a_save_loses_nothing() {
    let mut rig = slow_to_save();
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "words");

    let mut rig = slow_to_save();
    let now = rig.time();
    rig.flow.copy(now, &Spoken::new("last"));
    rig.run(200);
    assert_eq!(rig.flow.desk.pressed, ["words"]);
    rig.read();
    rig.run(1010);
    assert_eq!(rig.clipboard(), "last", "the copy is kept and put back");
}

#[test]
fn every_text_ends_exactly_once_however_the_app_behaves() {
    // Every mix of: allowed or not, read after some time or never, and the gap to the next text.
    for target in [Target::Allowed, Target::NotAllowed] {
        for reads_after in [None, Some(0), Some(700), Some(2000)] {
            for gap in [0, 100, 800, 1600, 3000, 9000] {
                let mut rig = Rig::new();
                rig.flow.desk.target = target;
                for id in 1..=3 {
                    rig.insert(id, "words");
                    if let Some(after) = reads_after {
                        rig.run(after);
                        rig.read();
                    }
                    rig.run(gap);
                }
                rig.run(30_000);
                let mut finals: HashMap<SessionId, usize> = HashMap::new();
                for (id, what) in &rig.said {
                    if what.is_final() {
                        *finals.entry(*id).or_default() += 1;
                    } else {
                        assert!(!finals.contains_key(id), "news after the end of {id}");
                    }
                }
                let case = format!("{target:?} {reads_after:?} {gap}");
                assert_eq!(finals, HashMap::from([(1, 1), (2, 1), (3, 1)]), "{case}");
                assert!(!rig.flow.busy(), "{case}");
            }
        }
    }
}

/// A lookup without an answer, at any one place where there is a lookup, costs a turn of the timer and no more.
#[test]
fn one_lookup_without_an_answer_never_costs_a_text() {
    for restore in [false, true] {
        for blind_at in 1..=8 {
            let mut rig = Rig::new();
            rig.flow.set_restore(restore);
            rig.flow.desk.blind = Box::new(move |n| n == blind_at);
            dictate(&mut rig, 1, "one");
            assert_eq!(rig.flow.desk.pressed, ["one"], "{blind_at} {restore}");
            assert!(
                matches!(
                    rig.said_of(1).as_slice(),
                    [Inserted::Read, Inserted::Pasted(_)]
                ),
                "{blind_at} {restore}: {:?}",
                rig.said_of(1)
            );
        }
    }
}

#[test]
fn hundreds_of_texts_with_lookups_failing_now_and_then_are_all_typed() {
    let mut rig = Rig::new();
    rig.flow.desk.blind = now_and_then(3);
    for id in 1..=500 {
        dictate(&mut rig, id, "word");
    }
    assert_eq!(rig.flow.desk.pressed.len(), 500);
    assert_eq!(rig.clipboard(), "theirs");
    // Waiting for an answer touches nothing: the clipboard is copied once for each text.
    assert_eq!(rig.flow.desk.saves, 500);
    assert!(
        rig.said
            .iter()
            .all(|(_, o)| !matches!(o, Inserted::Waiting(_) | Inserted::OnClipboard(_)))
    );
}

#[test]
fn with_never_an_answer_the_words_are_left_after_half_a_second_and_nothing_is_written_before() {
    let mut rig = Rig::new();
    rig.flow.desk.blind = Box::new(|_| true);
    rig.insert(1, "one");
    rig.run(480);
    assert_eq!(rig.clipboard(), "theirs");
    assert_eq!(rig.said_of(1), []);
    rig.run(60);
    assert_eq!(rig.said_of(1), [Inserted::Waiting(Reason::NoTarget)]);
    rig.run(8100);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.clipboard(), "one");
    assert!(!rig.flow.busy());
}

#[test]
fn an_app_switched_to_while_nobody_could_say_what_was_in_front_gets_nothing() {
    let mut rig = Rig::new();
    rig.hand_over(1, "one");
    rig.flow.desk.blind = Box::new(|_| true);
    rig.run(100);
    rig.flow.desk.front = Some(2);
    rig.flow.desk.blind = Box::new(|_| false);
    rig.run(100);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.said_of(1)[0], Inserted::Waiting(Reason::NoTarget));
}

/// Unknown as the text came: the app seen at the next turn is the one it is for.
#[test]
fn an_app_unknown_as_the_text_came_is_named_at_the_next_turn() {
    for switch in [false, true] {
        let mut rig = Rig::new();
        rig.flow.desk.modifiers = true;
        rig.flow.desk.blind = Box::new(|n| n == 1);
        rig.hand_over(1, "one");
        rig.run(1100);
        if switch {
            rig.flow.desk.front = Some(2);
        }
        rig.flow.desk.modifiers = false;
        rig.run(1000);
        let expected: &[&str] = if switch { &[] } else { &["one"] };
        assert_eq!(rig.flow.desk.pressed, expected, "{switch}");
    }
}

#[test]
fn late_keys_wait_for_an_answer_and_go_once() {
    let mut rig = Rig::new();
    rig.flow.desk.modifiers = true;
    rig.insert(1, "one");
    rig.run(1100);
    rig.flow.desk.modifiers = false;
    rig.flow.desk.blind = Box::new(|_| true);
    rig.run(500);
    assert!(rig.flow.desk.pressed.is_empty());
    rig.flow.desk.blind = Box::new(|_| false);
    rig.run(1000);
    assert_eq!(rig.flow.desk.pressed, ["one"]);
}

#[test]
fn a_waiting_text_is_not_reported_left_because_a_lookup_failed() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::NotAllowed;
    rig.insert(1, "one");
    rig.run(100);
    rig.flow.desk.blind = Box::new(|_| true);
    rig.run(1000);
    assert_eq!(rig.said_of(1), [Inserted::Waiting(Reason::NotAllowed)]);
}

#[test]
fn quitting_or_copying_while_nobody_can_say_what_is_in_front_loses_nothing() {
    let mut rig = Rig::new();
    rig.flow.desk.blind = Box::new(|_| true);
    rig.insert(1, "one");
    rig.run(100);
    rig.flow.finish();
    assert_eq!(rig.clipboard(), "one");

    let mut rig = Rig::new();
    rig.flow.desk.blind = Box::new(|_| true);
    rig.insert(1, "one");
    rig.run(100);
    rig.flow.copy(rig.time(), &Spoken::new("copied"));
    rig.flow.desk.blind = Box::new(|_| false);
    rig.run(100);
    rig.read();
    rig.run(1100);
    assert_eq!(rig.flow.desk.pressed, ["one"]);
    assert_eq!(rig.clipboard(), "copied");
}

/// The text is on the clipboard, the modifiers have just come up, and the keys are due.
fn keys_due_late() -> Rig {
    let mut rig = Rig::new();
    rig.flow.desk.modifiers = true;
    rig.insert(1, "one");
    rig.run(1100);
    rig.flow.desk.modifiers = false;
    rig
}

fn fail_the_lookup(rig: &mut Rig, after: usize) {
    let at = rig.flow.desk.lookups + after;
    rig.flow.desk.blind = Box::new(move |n| n == at);
}

/// Whichever lookup of the late keys gets no answer, they go, once. A paste by hand or a copy of the user's at
/// any moment until then is never typed over and never followed by the same words.
#[test]
fn late_keys_and_one_unanswered_lookup_at_any_moment() {
    for blind in 1..=8 {
        let mut rig = keys_due_late();
        fail_the_lookup(&mut rig, blind);
        rig.run(3000);
        assert_eq!(rig.flow.desk.pressed, ["one"], "{blind}");

        for moment in (10..=600).step_by(10) {
            let mut rig = keys_due_late();
            fail_the_lookup(&mut rig, blind);
            rig.run(moment);
            if rig.flow.desk.pressed.is_empty() {
                rig.read();
                rig.run(3000);
                assert!(rig.flow.desk.pressed.is_empty(), "twice: {blind} {moment}");
            }

            let mut rig = keys_due_late();
            fail_the_lookup(&mut rig, blind);
            rig.run(moment);
            rig.user_copies("their copy");
            rig.flow.finish();
            assert_eq!(rig.clipboard(), "their copy", "{blind} {moment}");
        }
    }
}

/// A wait for an answer that is over does not eat into the next one.
#[test]
fn an_old_unanswered_lookup_does_not_shorten_a_later_wait() {
    let mut rig = Rig::new();
    // The second lookup is the first that asks before writing.
    rig.flow.desk.blind = Box::new(|n| n == 2);
    rig.insert(1, "one");
    rig.flow.desk.modifiers = true;
    rig.run(1500);
    fail_the_lookup(&mut rig, 1);
    rig.flow.desk.modifiers = false;
    rig.run(3000);
    assert_eq!(rig.flow.desk.pressed, ["one"]);
}

/// Two waiting texts are about to become one paste and there is no answer: the first stays where it is, so a
/// paste of it by hand is seen and it is not typed again.
#[test]
fn a_paste_by_hand_is_seen_while_two_texts_wait_for_an_answer_to_join() {
    let mut rig = Rig::new();
    rig.flow.desk.target = Target::Nowhere;
    rig.insert(1, "one ");
    rig.run(1100);
    rig.flow.desk.target = Target::Allowed;
    rig.hand_over(2, "two");
    rig.flow.desk.blind = Box::new(|_| true);
    rig.run(50);
    assert_eq!(rig.clipboard(), "one ");
    rig.read();
    rig.flow.desk.blind = Box::new(|_| false);
    rig.run(3000);
    assert_eq!(rig.flow.desk.pressed, ["two"]);
    assert!(rig.said_of(1).contains(&Inserted::Read));
}

#[test]
fn two_waiting_texts_join_once_there_is_an_answer_or_wait_no_longer() {
    for answers in [true, false] {
        let mut rig = Rig::new();
        rig.flow.desk.target = Target::Nowhere;
        rig.insert(1, "one ");
        rig.run(1100);
        rig.flow.desk.target = Target::Allowed;
        rig.hand_over(2, "two");
        rig.flow.desk.blind = Box::new(|_| true);
        rig.run(200);
        if answers {
            rig.flow.desk.blind = Box::new(|_| false);
        }
        rig.run(600);
        if answers {
            assert_eq!(rig.flow.desk.pressed, ["one two"]);
        } else {
            assert!(rig.flow.desk.pressed.is_empty());
            assert_eq!(rig.clipboard(), "one two");
        }
    }
}

#[test]
fn an_app_is_named_while_the_clipboard_is_still_being_copied() {
    let mut rig = Rig::new();
    rig.flow.desk.save_steps = (30, 0);
    // Neither as the text comes nor at the first turn.
    rig.flow.desk.blind = Box::new(|n| n <= 2);
    rig.insert(1, "one");
    rig.run(50);
    rig.flow.desk.front = Some(2);
    rig.run(1000);
    assert!(rig.flow.desk.pressed.is_empty());
    assert_eq!(rig.said_of(1)[0], Inserted::Waiting(Reason::NoTarget));
}
