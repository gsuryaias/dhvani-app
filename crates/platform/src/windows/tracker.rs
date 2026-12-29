//! What key events mean for the hotkey. No Windows calls.
//!
//! [`Press`] turns "the talk key went down or up" into what the app is told, for both kinds of hotkey.
//! [`Tracker`] turns raw key events into that for a single button or Ctrl+Win, which the system cannot register
//! and a low-level keyboard hook has to watch.
//!
//! A button is a key that people also type with. So the tracker reports that another key was typed during a press,
//! and leaves it to the machine to decide what that press was.

use dhvani_core::Button;

use super::keys::{
    VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_RCONTROL, VK_RMENU, VK_RSHIFT,
    VK_RWIN, VK_UNASSIGNED,
};

/// What the app is told about the talk key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Talk {
    Down { release_visible: bool },
    Up,
}

/// One press at a time.
#[derive(Default)]
pub struct Press {
    down: bool,
    /// The release of this press cannot be seen, so nothing is said about it.
    blind: bool,
}

impl Press {
    /// The talk key went down. `closed_to_us`: the window in front is more privileged than we are.
    pub fn press(&mut self, closed_to_us: bool) -> [Option<Talk>; 2] {
        // A second press without a release means the release was lost.
        let lost = self.release();
        self.down = true;
        self.blind = closed_to_us;
        [
            lost,
            Some(Talk::Down {
                release_visible: !closed_to_us,
            }),
        ]
    }

    /// The talk key went up, or has to count as up (lock screen, the hotkey is being changed).
    pub fn release(&mut self) -> Option<Talk> {
        let seen = self.down && !self.blind;
        self.down = false;
        self.blind = false;
        seen.then_some(Talk::Up)
    }
}

/// What the hook does with a key event.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Step {
    pub talk: Option<Edge>,
    /// Esc while recording: send `Cancel`.
    pub cancel: bool,
    /// Another key went down during this press: send `Typed`. Once for each press.
    pub typed: bool,
    /// Keep the event from the app in front.
    pub swallow: bool,
    /// Press an unassigned key, so that letting go of Alt or Win does not open a menu.
    pub mask_menu: bool,
}

impl Step {
    /// Whether there is anything to pass on to the app.
    pub fn has_news(&self) -> bool {
        self.talk.is_some() || self.cancel || self.typed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Down,
    Up,
}

/// The modifier keys, one bit each.
const MODIFIER_KEYS: [u16; 8] = [
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LMENU,
    VK_RMENU,
    VK_LWIN,
    VK_RWIN,
];

fn bit(key: u16) -> u8 {
    MODIFIER_KEYS
        .iter()
        .position(|&k| k == key)
        .map_or(0, |i| 1 << i)
}

fn bits(keys: &[u16]) -> u8 {
    keys.iter().fold(0, |all, &key| all | bit(key))
}

/// The modifiers that may be down with the button: its own keys, and the Ctrl that comes with AltGr.
fn own_keys(button: Button) -> u8 {
    match button {
        Button::RightOption => bits(&[VK_RMENU, VK_LCONTROL]),
        Button::RightControl => bit(VK_RCONTROL),
        Button::ControlMeta => bits(&[VK_LCONTROL, VK_RCONTROL, VK_LWIN, VK_RWIN]),
        Button::Fn => 0,
    }
}

/// Longer than any pause between a key and its first repeat: Windows lets the user set about 1 s at most.
const LONGEST_REPEAT_MS: u32 = 1100;

/// How long the other modifiers may take to come up after the button went down, for the press still to count. After
/// a "?" the Shift is often still on its way up, and the whole hold would be lost.
const LEAVE_MS: u32 = 300;

/// Watches for one button.
#[derive(Default)]
pub struct Tracker {
    button: Option<Button>,
    /// Modifier keys down now, as far as we saw.
    held: u8,
    /// When each of them last went down, by the clock of the key events.
    last_down: [u32; 8],
    talking: bool,
    /// Another key was pressed during this press, and that has been reported.
    spoiled: bool,
    /// The button went down with other modifiers still down, at this time. It counts from when they are all up.
    waiting: Option<u32>,
    listening: bool,
    /// Esc went down and was kept, so its release is kept too.
    escape_taken: bool,
}

impl Tracker {
    /// Watches `button` from now on. Returns `Up` when the old one was held.
    pub fn watch(&mut self, button: Option<Button>) -> Option<Edge> {
        let was = std::mem::take(&mut self.talking);
        self.button = button;
        self.spoiled = false;
        self.waiting = None;
        was.then_some(Edge::Up)
    }

    /// Whether to keep Esc and send `Cancel` for it.
    pub fn listen_for_cancel(&mut self, on: bool) {
        self.listening = on;
    }

    /// Forgets what is held: after sleep, lock or unlock, when releases may have gone unseen.
    pub fn reset(&mut self) -> Option<Edge> {
        self.held = 0;
        self.escape_taken = false;
        self.watch(self.button)
    }

    /// One key event, at `at` milliseconds. `injected`: made by a program, which includes our own Ctrl+V.
    /// `up_now(key)`: the system says that this key is up. Windows tells the hook before it updates that answer, so
    /// for the key of this event it means "was up until now".
    /// <https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc>
    pub fn key(
        &mut self,
        key: u16,
        down: bool,
        injected: bool,
        at: u32,
        up_now: impl Fn(u16) -> bool,
    ) -> Step {
        let mut step = Step::default();
        if injected || key == VK_UNASSIGNED {
            return step;
        }
        if key == VK_ESCAPE {
            if down {
                self.waiting = None;
            }
            return self.escape(down);
        }
        // Right Alt is AltGr on many layouts, and Windows puts a Left Ctrl of its own before it.
        if self.button == Some(Button::RightOption) && key == VK_LCONTROL {
            return step;
        }
        let own = bit(key);
        let mut repeated = own != 0 && self.held & own != 0;
        // Set when this press shows that the release of the one before was never seen.
        let mut lost = false;
        if down && own != 0 {
            let last = &mut self.last_down[own.trailing_zeros() as usize];
            let pause = at.wrapping_sub(*last);
            *last = at;
            // Pressed again long after any repeat could come, and it was up: it was let go where the hook cannot
            // look, such as on the screen that asks for an administrator's consent.
            if repeated && pause > LONGEST_REPEAT_MS && up_now(key) {
                repeated = false;
                lost = self.talking && self.button.is_some_and(|b| self.belongs(b, key));
                self.talking &= !lost;
            }
            // Forget keys whose release we never saw, so that they cannot complete a combination.
            for other in MODIFIER_KEYS {
                if other != key && self.held & bit(other) != 0 && up_now(other) {
                    self.held &= !bit(other);
                }
            }
            self.held |= own;
        } else if !down {
            self.held &= !own;
        }
        let Some(button) = self.button else {
            return step;
        };

        if self.talking {
            if !self.is_down(button) {
                self.talking = false;
                step.talk = Some(Edge::Up);
            } else if down && !self.belongs(button, key) && !self.spoiled {
                // Another key: the user may be typing a shortcut, not dictating.
                self.spoiled = true;
                step.typed = true;
            }
            return step;
        }
        if lost {
            // Unless this press starts anew below, the old one still has to end.
            step.talk = Some(Edge::Up);
        }

        if let Some(since) = self.waiting {
            let typed = down && !repeated && !self.belongs(button, key);
            if typed || !self.is_down(button) || at.wrapping_sub(since) > LEAVE_MS {
                self.waiting = None;
            } else {
                if self.alone(button) {
                    self.start(button, &mut step);
                }
                return step;
            }
        }

        if !down || repeated || !self.belongs(button, key) || !self.is_down(button) {
            return step;
        }
        if self.alone(button) {
            self.start(button, &mut step);
        } else {
            self.waiting = Some(at);
        }
        step
    }

    fn start(&mut self, button: Button, step: &mut Step) {
        self.waiting = None;
        self.talking = true;
        self.spoiled = false;
        step.talk = Some(Edge::Down);
        step.mask_menu = matches!(button, Button::RightOption | Button::ControlMeta);
    }

    /// Whether the button's own keys are down, whatever else is.
    fn is_down(&self, button: Button) -> bool {
        match button {
            Button::RightOption => self.held & bit(VK_RMENU) != 0,
            Button::RightControl => self.held & bit(VK_RCONTROL) != 0,
            Button::ControlMeta => self.both_control_and_win(),
            // The keyboard itself handles Fn; Windows never sees it.
            Button::Fn => false,
        }
    }

    /// Whether no other modifier is down: with one, the press is part of a shortcut.
    fn alone(&self, button: Button) -> bool {
        self.held & !own_keys(button) == 0
    }

    fn both_control_and_win(&self) -> bool {
        self.held & bits(&[VK_LCONTROL, VK_RCONTROL]) != 0
            && self.held & bits(&[VK_LWIN, VK_RWIN]) != 0
    }

    /// Whether `key` is one of the button's own keys.
    fn belongs(&self, button: Button, key: u16) -> bool {
        match button {
            Button::RightOption => key == VK_RMENU,
            Button::RightControl => key == VK_RCONTROL,
            Button::ControlMeta => [VK_LCONTROL, VK_RCONTROL, VK_LWIN, VK_RWIN].contains(&key),
            Button::Fn => false,
        }
    }

    /// Esc is ours while recording, alone or with the button's own modifiers. With others (Ctrl+Shift+Esc opens
    /// Task Manager) it stays the system's.
    fn escape(&mut self, down: bool) -> Step {
        let mut step = Step::default();
        if !down {
            step.swallow = std::mem::take(&mut self.escape_taken);
            return step;
        }
        if self.escape_taken {
            // Auto-repeat.
            step.swallow = true;
            return step;
        }
        let allowed = self.button.map_or(0, own_keys);
        if self.listening && self.held & !allowed == 0 {
            self.escape_taken = true;
            step.swallow = true;
            step.cancel = true;
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u16 = 0x41;

    fn nothing_up(_: u16) -> bool {
        false
    }

    fn watching(button: Button) -> Tracker {
        let mut tracker = Tracker::default();
        assert_eq!(tracker.watch(Some(button)), None);
        tracker
    }

    fn down(tracker: &mut Tracker, key: u16) -> Step {
        tracker.key(key, true, false, 0, nothing_up)
    }

    fn up(tracker: &mut Tracker, key: u16) -> Step {
        tracker.key(key, false, false, 0, nothing_up)
    }

    fn talk(edge: Edge) -> Step {
        Step {
            talk: Some(edge),
            ..Step::default()
        }
    }

    fn typed() -> Step {
        Step {
            typed: true,
            ..Step::default()
        }
    }

    /// A key event at a given time, with the system agreeing with what was seen.
    fn at(tracker: &mut Tracker, key: u16, down: bool, ms: u32) -> Step {
        tracker.key(key, down, false, ms, nothing_up)
    }

    #[test]
    fn one_down_and_one_up_however_often_the_key_repeats() {
        let mut t = watching(Button::RightControl);
        assert_eq!(down(&mut t, VK_RCONTROL), talk(Edge::Down));
        for _ in 0..5 {
            assert_eq!(down(&mut t, VK_RCONTROL), Step::default());
        }
        assert_eq!(up(&mut t, VK_RCONTROL), talk(Edge::Up));
        assert_eq!(up(&mut t, VK_RCONTROL), Step::default());
    }

    #[test]
    fn the_left_key_is_not_the_right_one() {
        let mut t = watching(Button::RightControl);
        assert_eq!(down(&mut t, VK_LCONTROL), Step::default());
        assert_eq!(up(&mut t, VK_LCONTROL), Step::default());
    }

    #[test]
    fn our_own_keys_do_nothing() {
        let mut t = watching(Button::RightControl);
        assert_eq!(
            t.key(VK_RCONTROL, true, true, 0, nothing_up),
            Step::default()
        );
        assert_eq!(down(&mut t, VK_UNASSIGNED), Step::default());
    }

    #[test]
    fn a_button_with_another_modifier_already_down_is_a_shortcut() {
        let mut t = watching(Button::RightControl);
        down(&mut t, VK_LSHIFT);
        assert_eq!(down(&mut t, VK_RCONTROL), Step::default());
    }

    #[test]
    fn typing_during_the_press_is_told_once_and_still_releases() {
        let mut t = watching(Button::RightControl);
        down(&mut t, VK_RCONTROL);
        // Not Cancel, and not kept: the shortcut must still work.
        assert_eq!(down(&mut t, A), typed());
        assert_eq!(down(&mut t, 0x42), Step::default());
        assert_eq!(up(&mut t, A), Step::default());
        assert_eq!(up(&mut t, VK_RCONTROL), talk(Edge::Up));
        // The next press is clean again.
        down(&mut t, VK_RCONTROL);
        assert_eq!(down(&mut t, A), typed());
    }

    #[test]
    fn another_modifier_going_down_counts_as_typing_and_one_going_up_does_not() {
        for other in [VK_LCONTROL, VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_LWIN] {
            let mut t = watching(Button::RightControl);
            down(&mut t, VK_RCONTROL);
            assert_eq!(down(&mut t, other), typed(), "{other:#x}");
            assert_eq!(up(&mut t, other), Step::default());
        }
    }

    #[test]
    fn a_shift_still_on_its_way_up_does_not_spoil_the_press() {
        // "?" then the key at once: Shift comes up 0.25 s later, and the press counts from there.
        let mut t = watching(Button::RightControl);
        at(&mut t, VK_RSHIFT, true, 1_000);
        assert_eq!(at(&mut t, VK_RCONTROL, true, 1_100), Step::default());
        // Repeats of the key while it waits change nothing.
        assert_eq!(at(&mut t, VK_RCONTROL, true, 1_130), Step::default());
        assert_eq!(at(&mut t, VK_RSHIFT, false, 1_350), talk(Edge::Down));
        assert_eq!(at(&mut t, VK_RCONTROL, false, 4_000), talk(Edge::Up));
    }

    #[test]
    fn the_others_have_three_tenths_of_a_second_to_come_up() {
        for (after, counts) in [(300, true), (301, false), (900, false)] {
            let mut t = watching(Button::RightControl);
            at(&mut t, VK_LSHIFT, true, 0);
            at(&mut t, VK_RCONTROL, true, 1_000);
            let step = at(&mut t, VK_LSHIFT, false, 1_000 + after);
            assert_eq!(step.talk.is_some(), counts, "{after} ms");
            let step = at(&mut t, VK_RCONTROL, false, 5_000);
            assert_eq!(step.talk.is_some(), counts, "{after} ms, release");
        }
    }

    #[test]
    fn all_the_others_must_be_up() {
        let mut t = watching(Button::RightControl);
        at(&mut t, VK_LSHIFT, true, 0);
        at(&mut t, VK_LWIN, true, 0);
        at(&mut t, VK_RCONTROL, true, 100);
        assert_eq!(at(&mut t, VK_LSHIFT, false, 150), Step::default());
        assert_eq!(at(&mut t, VK_LWIN, false, 200), talk(Edge::Down));
    }

    #[test]
    fn a_waiting_press_is_given_up_when_something_is_typed() {
        // A letter, Esc and one more modifier: each is typing.
        for typed_key in [A, VK_ESCAPE, VK_LMENU] {
            let mut t = watching(Button::RightControl);
            at(&mut t, VK_LSHIFT, true, 0);
            at(&mut t, VK_RCONTROL, true, 100);
            assert_eq!(at(&mut t, typed_key, true, 150), Step::default());
            at(&mut t, typed_key, false, 160);
            assert_eq!(
                at(&mut t, VK_LSHIFT, false, 200),
                Step::default(),
                "{typed_key:#x}"
            );
            assert_eq!(at(&mut t, VK_RCONTROL, false, 900), Step::default());
        }
    }

    #[test]
    fn a_key_let_go_while_it_waits_is_no_press() {
        let mut t = watching(Button::RightControl);
        at(&mut t, VK_LSHIFT, true, 0);
        at(&mut t, VK_RCONTROL, true, 100);
        assert_eq!(at(&mut t, VK_RCONTROL, false, 150), Step::default());
        assert_eq!(at(&mut t, VK_LSHIFT, false, 200), Step::default());
        // Nothing is left over for the next press.
        assert_eq!(at(&mut t, VK_RCONTROL, true, 250), talk(Edge::Down));
    }

    #[test]
    fn a_new_button_or_a_fresh_start_forgets_a_waiting_press() {
        for forget in [
            |t: &mut Tracker| {
                t.watch(Some(Button::RightControl));
            },
            |t: &mut Tracker| {
                t.reset();
            },
        ] {
            let mut t = watching(Button::RightControl);
            at(&mut t, VK_LSHIFT, true, 0);
            at(&mut t, VK_RCONTROL, true, 100);
            forget(&mut t);
            // The key is still down as far as anyone knows; an unrelated release must not start a dictation.
            t.held = bit(VK_RCONTROL) | bit(VK_LSHIFT);
            assert_eq!(at(&mut t, VK_LSHIFT, false, 200), Step::default());
        }
    }

    #[test]
    fn a_waiting_press_survives_the_clock_wrapping_round() {
        let mut t = watching(Button::RightControl);
        at(&mut t, VK_LSHIFT, true, u32::MAX - 200);
        at(&mut t, VK_RCONTROL, true, u32::MAX - 100);
        assert_eq!(at(&mut t, VK_LSHIFT, false, 100), talk(Edge::Down));
    }

    #[test]
    fn right_alt_and_ctrl_win_wait_for_shift_too_and_hide_their_release_from_menus() {
        let masked = Step {
            talk: Some(Edge::Down),
            mask_menu: true,
            ..Step::default()
        };
        let mut t = watching(Button::RightOption);
        at(&mut t, VK_LSHIFT, true, 0);
        at(&mut t, VK_LCONTROL, true, 90);
        assert_eq!(at(&mut t, VK_RMENU, true, 100), Step::default());
        assert_eq!(at(&mut t, VK_LSHIFT, false, 200), masked);

        let mut t = watching(Button::ControlMeta);
        at(&mut t, VK_LSHIFT, true, 0);
        at(&mut t, VK_LCONTROL, true, 90);
        assert_eq!(at(&mut t, VK_LWIN, true, 100), Step::default());
        assert_eq!(at(&mut t, VK_LSHIFT, false, 200), masked);
    }

    #[test]
    fn every_kind_of_news_reaches_the_app() {
        assert!(!Step::default().has_news());
        assert!(
            !Step {
                swallow: true,
                mask_menu: true,
                ..Step::default()
            }
            .has_news()
        );
        assert!(talk(Edge::Up).has_news());
        assert!(typed().has_news());
        assert!(
            Step {
                cancel: true,
                ..Step::default()
            }
            .has_news()
        );
    }

    #[test]
    fn right_alt_ignores_the_left_ctrl_that_altgr_brings() {
        let mut t = watching(Button::RightOption);
        assert_eq!(down(&mut t, VK_LCONTROL), Step::default());
        assert_eq!(
            down(&mut t, VK_RMENU),
            Step {
                talk: Some(Edge::Down),
                mask_menu: true,
                ..Step::default()
            }
        );
        assert!(!down(&mut t, VK_LCONTROL).typed);
        assert_eq!(up(&mut t, VK_LCONTROL), Step::default());
        assert_eq!(up(&mut t, VK_RMENU), talk(Edge::Up));
        // AltGr+E types a letter: the app is told, and decides about the dictation it started.
        down(&mut t, VK_RMENU);
        assert!(down(&mut t, 0x45).typed);
    }

    #[test]
    fn ctrl_and_win_in_either_order_and_either_side() {
        for (first, second) in [
            (VK_LCONTROL, VK_LWIN),
            (VK_RWIN, VK_RCONTROL),
            (VK_LWIN, VK_RCONTROL),
        ] {
            let mut t = watching(Button::ControlMeta);
            assert_eq!(down(&mut t, first), Step::default());
            let step = down(&mut t, second);
            assert_eq!(step.talk, Some(Edge::Down));
            assert!(step.mask_menu, "the Start menu must not open");
            assert_eq!(up(&mut t, first), talk(Edge::Up));
            assert_eq!(up(&mut t, second), Step::default());
        }
    }

    #[test]
    fn ctrl_win_arrow_switches_desktops_and_counts_as_typing() {
        let mut t = watching(Button::ControlMeta);
        down(&mut t, VK_LCONTROL);
        down(&mut t, VK_LWIN);
        assert_eq!(down(&mut t, 0x25), typed());
    }

    #[test]
    fn ctrl_shift_win_is_not_ctrl_win() {
        let mut t = watching(Button::ControlMeta);
        down(&mut t, VK_LSHIFT);
        down(&mut t, VK_LCONTROL);
        assert_eq!(down(&mut t, VK_LWIN), Step::default());
    }

    #[test]
    fn a_missed_release_does_not_complete_a_later_combination() {
        let mut t = watching(Button::ControlMeta);
        down(&mut t, VK_LWIN);
        // Win+L locked the screen: the release of Win never came. Later Ctrl alone is pressed.
        let step = t.key(VK_LCONTROL, true, false, 0, |key| key == VK_LWIN);
        assert_eq!(step, Step::default());
    }

    #[test]
    fn a_press_after_an_unseen_release_is_heard() {
        let mut t = watching(Button::RightControl);
        down(&mut t, VK_RCONTROL);
        // Let go on the consent screen: no release arrives. The next press, seconds later, finds the key up.
        let step = t.key(VK_RCONTROL, true, false, 9_000, |key| key == VK_RCONTROL);
        assert_eq!(step, talk(Edge::Down));
        assert_eq!(up(&mut t, VK_RCONTROL), talk(Edge::Up));
    }

    #[test]
    fn a_repeat_is_not_taken_for_a_new_press() {
        let mut t = watching(Button::RightControl);
        down(&mut t, VK_RCONTROL);
        // Soon after the press, even if the system calls the key up (another program's hook keeps it).
        // A long hold as well: each pause is short, however long the key has been down.
        for at in (500..3_000).step_by(33) {
            let step = t.key(VK_RCONTROL, true, false, at, |_| true);
            assert_eq!(step, Step::default());
        }
        // Long after, but the system says it is down.
        let step = t.key(VK_RCONTROL, true, false, 60_000, nothing_up);
        assert_eq!(step, Step::default());
    }

    #[test]
    fn an_unseen_release_of_a_pair_ends_the_old_press() {
        let mut t = watching(Button::ControlMeta);
        down(&mut t, VK_LCONTROL);
        down(&mut t, VK_LWIN);
        // Both were let go unseen. Ctrl alone, later: the old press is over and no new one begins.
        let step = t.key(VK_LCONTROL, true, false, 9_000, |_| true);
        assert_eq!(step, talk(Edge::Up));
    }

    #[test]
    fn escape_is_kept_only_while_listening() {
        let mut t = watching(Button::RightControl);
        assert_eq!(down(&mut t, VK_ESCAPE), Step::default());
        assert_eq!(up(&mut t, VK_ESCAPE), Step::default());
        t.listen_for_cancel(true);
        down(&mut t, VK_RCONTROL);
        // Esc stays Cancel: it is not told as typing.
        let step = down(&mut t, VK_ESCAPE);
        assert!(step.cancel && step.swallow && !step.typed);
        // Repeats are kept and say nothing more; the release is kept even after listening ended.
        assert_eq!(
            down(&mut t, VK_ESCAPE),
            Step {
                swallow: true,
                ..Step::default()
            }
        );
        t.listen_for_cancel(false);
        assert!(up(&mut t, VK_ESCAPE).swallow);
        assert!(!up(&mut t, VK_ESCAPE).swallow);
    }

    #[test]
    fn task_manager_keys_are_left_alone() {
        let mut t = watching(Button::RightControl);
        t.listen_for_cancel(true);
        down(&mut t, VK_LCONTROL);
        down(&mut t, VK_LSHIFT);
        assert_eq!(down(&mut t, VK_ESCAPE), Step::default());
    }

    #[test]
    fn changing_the_button_releases_a_held_one() {
        let mut t = watching(Button::RightControl);
        down(&mut t, VK_RCONTROL);
        assert_eq!(t.watch(Some(Button::ControlMeta)), Some(Edge::Up));
        assert_eq!(t.watch(None), None);
        assert_eq!(down(&mut t, VK_RCONTROL), Step::default());
    }

    #[test]
    fn after_sleep_nothing_counts_as_held() {
        let mut t = watching(Button::ControlMeta);
        down(&mut t, VK_LCONTROL);
        down(&mut t, VK_LWIN);
        assert_eq!(t.reset(), Some(Edge::Up));
        assert_eq!(down(&mut t, VK_LWIN), Step::default());
    }

    #[test]
    fn a_blind_press_sends_no_release() {
        let mut press = Press::default();
        assert_eq!(
            press.press(true),
            [
                None,
                Some(Talk::Down {
                    release_visible: false
                })
            ]
        );
        assert_eq!(press.release(), None);
        // The next press can be seen again.
        assert_eq!(
            press.press(false)[1],
            Some(Talk::Down {
                release_visible: true
            })
        );
        assert_eq!(press.release(), Some(Talk::Up));
        assert_eq!(press.release(), None);
    }

    #[test]
    fn a_lost_release_is_made_up_for_at_the_next_press() {
        let mut press = Press::default();
        press.press(false);
        assert_eq!(
            press.press(false),
            [
                Some(Talk::Up),
                Some(Talk::Down {
                    release_visible: true
                })
            ]
        );
    }
}
