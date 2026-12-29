//! The real state machine on the fakes: every walk of `src/contracts.rs`, and every rule of
//! plan/03-architecture.md, with invented times.

use std::time::{Duration, Instant};

use dhvani_core::fakes::{FakePaste, Rig, transcript};
use dhvani_core::machine::{KEY_CHECK, Machine, QUIT_WAIT};
use dhvani_core::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The machine wired to the fakes, and time.
struct Run {
    rig: Rig,
    machine: Machine,
    /// The recogniser does not answer by itself: the test sends `Transcribed`.
    deaf: bool,
    /// The microphone says nothing after `StartMic` and `StopMic`.
    mute: bool,
    asked: Vec<SessionId>,
}

impl Run {
    fn new() -> Run {
        Run::with(Settings::default())
    }

    fn with(settings: Settings) -> Run {
        Run {
            rig: Rig::new(),
            machine: Machine::new(settings),
            deaf: false,
            mute: false,
            asked: Vec::new(),
        }
    }

    /// Everything waiting in the queue, and everything it leads to.
    fn pump(&mut self) -> Vec<Effect> {
        let mut all = Vec::new();
        while let Some(event) = self.rig.events.pop() {
            let effects = self.machine.on(event, self.rig.clock.now());
            // One batch, so that the inserter has its turn after all of it, as in the app.
            let mut batch = Vec::new();
            for effect in &effects {
                match effect {
                    Effect::Recognize(audio, _) if self.deaf => self.asked.push(audio.id),
                    Effect::StartMic(_) | Effect::StopMic(_) if self.mute => {}
                    other => batch.push(other.clone()),
                }
            }
            self.rig.carry_out(batch);
            all.extend(effects);
        }
        all
    }

    fn send(&mut self, event: Event) -> Vec<Effect> {
        self.rig.events.push(event);
        self.pump()
    }

    /// Time passes, and the machine is woken when it asked to be.
    fn advance(&mut self, by: Duration) -> Vec<Effect> {
        let target = self.rig.clock.now() + by;
        let mut all = Vec::new();
        for _ in 0..100_000 {
            let Some(at) = self.machine.wake_at().filter(|&at| at <= target) else {
                break;
            };
            let now = self.rig.clock.now();
            self.rig.clock.advance(at.saturating_duration_since(now));
            all.extend(self.send(Event::Wake));
        }
        let now = self.rig.clock.now();
        self.rig.clock.advance(target - now);
        all
    }

    fn press(&mut self) -> Vec<Effect> {
        self.rig.hotkeys.press();
        self.pump()
    }

    fn release(&mut self) -> Vec<Effect> {
        self.rig.hotkeys.release();
        self.pump()
    }

    fn esc(&mut self) -> Vec<Effect> {
        self.rig.hotkeys.esc();
        self.pump()
    }

    /// Another key was typed; None: surely after the hotkey's last press.
    fn typed(&mut self, since: Option<Instant>) -> Vec<Effect> {
        self.rig.hotkeys.typed(since);
        self.pump()
    }

    fn now(&self) -> Instant {
        self.rig.clock.now()
    }

    fn hold(&mut self, time: Duration) -> Vec<Effect> {
        let mut all = self.press();
        all.extend(self.advance(time));
        all.extend(self.release());
        all
    }

    /// Two short presses, leaving the machine hands-free.
    fn double_tap(&mut self) -> Vec<Effect> {
        let mut all = self.hold(ms(100));
        all.extend(self.advance(ms(200)));
        all.extend(self.hold(ms(100)));
        all
    }

    fn says(&mut self, text: &str) {
        self.rig.recognizer.says(Lang::ENGLISH, text);
    }

    fn inserted(&self) -> Vec<(SessionId, &str)> {
        self.rig
            .inserter
            .inserted
            .iter()
            .map(|(id, text)| (*id, text.reveal()))
            .collect()
    }

    fn pill(&self) -> OverlayState {
        self.rig
            .overlay
            .current()
            .cloned()
            .unwrap_or(OverlayState::Hidden)
    }

    /// Waits long enough for every deadline and message, and checks that nothing is left.
    fn settle(&mut self) {
        self.advance(secs(600));
        self.assert_idle();
    }

    fn assert_idle(&self) {
        assert_eq!(self.machine.wake_at(), None, "still waiting for something");
        assert!(self.rig.mic.open.is_empty(), "the microphone is open");
        assert!(!self.rig.hotkeys.listening_for_cancel, "Esc is registered");
        assert_eq!(self.pill(), OverlayState::Hidden);
    }
}

fn shows(effects: &[Effect], state: &OverlayState) -> bool {
    effects.contains(&Effect::Show(state.clone()))
}

/// The pills asked for, without the clocks on them.
fn pills(effects: &[Effect]) -> Vec<&'static str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Show(state) => Some(name(state)),
            _ => None,
        })
        .collect()
}

fn name(state: &OverlayState) -> &'static str {
    use OverlayState::*;
    match state {
        Hidden => "hidden",
        Starting => "starting",
        Listening { .. } => "listening",
        HandsFree { .. } => "hands-free",
        EndingSoon { .. } => "ending-soon",
        Writing { .. } => "writing",
        Done { .. } => "done",
        Cancelled => "cancelled",
        NothingHeard => "nothing-heard",
        PressToPaste => "press-to-paste",
        EarlierCopyReplaced => "earlier-copy-replaced",
        Downloading { .. } => "downloading",
        MicDenied => "mic-denied",
        MicLost => "mic-lost",
        Problem(_) => "problem",
    }
}

fn done_in_english() -> OverlayState {
    OverlayState::Done {
        languages: vec![Lang::ENGLISH],
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The walks
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn an_idle_machine_asks_for_no_wake_up() {
    let machine = Machine::new(Settings::default());
    assert_eq!(machine.wake_at(), None);
    assert_eq!(machine.last_text(), None);
}

#[test]
fn one_held_dictation() {
    let mut run = Run::new();
    run.says("Send it tomorrow.");
    let down = run.press();
    assert_eq!(
        down,
        [
            Effect::StartMic(1),
            Effect::ListenForCancel(true),
            Effect::Show(OverlayState::Starting),
            Effect::Show(OverlayState::Listening {
                level: 0.0,
                elapsed: ms(0)
            }),
        ]
    );
    run.advance(ms(100));
    let loud = run.send(Event::MicLevel(1, 0.6));
    assert_eq!(
        loud,
        [Effect::Show(OverlayState::Listening {
            level: 0.6,
            elapsed: ms(100)
        })]
    );
    run.advance(ms(800));
    // The release: stop, stop listening for Esc, and the writing pill. Then the fakes answer at once.
    let up = run.release();
    assert_eq!(
        up[..3],
        [
            Effect::StopMic(1),
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::Writing { elapsed: ms(900) }),
        ]
    );
    assert!(matches!(up[3], Effect::Recognize(..)), "{up:?}");
    assert!(up.contains(&Effect::Insert(1, Spoken::new("Send it tomorrow. "))));
    assert!(shows(&up, &done_in_english()));
    assert_eq!(run.inserted(), [(1, "Send it tomorrow. ")]);
    let later = run.advance(secs(5));
    assert_eq!(later, [Effect::Show(OverlayState::Hidden)]);
    run.assert_idle();
}

#[test]
fn one_double_tap_dictation() {
    let mut run = Run::new();
    run.says("Hands free now.");
    let first = run.press();
    assert_eq!(first[0], Effect::StartMic(1));
    run.advance(ms(100));
    assert_eq!(run.release(), []);
    run.advance(ms(200));
    let second = run.press();
    assert_eq!(
        second[..3],
        [
            Effect::CancelMic(1),
            Effect::StartMic(2),
            Effect::Show(OverlayState::Starting)
        ]
    );
    run.advance(ms(100));
    let up = run.release();
    assert!(matches!(
        up[..],
        [Effect::Show(OverlayState::HandsFree { keys, .. })] if keys == KeySpec::default()
    ));
    // Nothing is held, so no key check: only the limit is waited for.
    assert!(!run.advance(secs(40)).contains(&Effect::CheckKey));
    let finish = run.press();
    assert_eq!(
        finish[..3],
        [
            Effect::StopMic(2),
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::Writing {
                elapsed: ms(100) + secs(40)
            }),
        ]
    );
    // The finishing keys are down, so the text waits. Their release inserts it and does nothing else.
    assert!(run.inserted().is_empty());
    run.advance(ms(100));
    let up = run.release();
    assert!(
        up.iter().all(|effect| !matches!(
            effect,
            Effect::StartMic(_) | Effect::StopMic(_) | Effect::CancelMic(_)
        )),
        "{up:?}"
    );
    assert_eq!(run.inserted(), [(2, "Hands free now. ")]);
    run.settle();
}

#[test]
fn a_second_press_held_longer_is_an_ordinary_dictation() {
    let mut run = Run::new();
    run.says("Held after a tap.");
    run.hold(ms(100));
    run.advance(ms(200));
    let effects = run.hold(secs(2));
    assert!(!pills(&effects).contains(&"hands-free"), "{effects:?}");
    assert!(effects.contains(&Effect::StopMic(2)));
    assert_eq!(run.inserted(), [(2, "Held after a tap. ")]);
    run.settle();
}

#[test]
fn a_tap_alone_is_dropped() {
    let mut run = Run::new();
    run.says("Never written.");
    run.hold(ms(200));
    // Until the window for a second press is over, nothing changes.
    assert_eq!(run.advance(ms(399)), []);
    let effects = run.advance(ms(10));
    assert_eq!(
        effects,
        [
            Effect::CancelMic(1),
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::Hidden),
        ]
    );
    assert!(run.rig.recognizer.calls().is_empty());
    run.settle();
    assert!(run.inserted().is_empty());
}

#[test]
fn a_tap_is_under_three_tenths_of_a_second_and_the_window_four() {
    // 299 ms is a tap, 300 ms is a hold.
    let mut run = Run::new();
    run.hold(ms(299));
    assert!(run.rig.recognizer.calls().is_empty());
    run.settle();
    let mut run = Run::new();
    let effects = run.hold(ms(300));
    assert!(effects.contains(&Effect::StopMic(1)));
    run.settle();

    // A press 400 ms after a tap's release still counts, one later does not.
    for (gap, second) in [(400, "hands-free"), (401, "listening")] {
        let mut run = Run::new();
        run.hold(ms(100));
        run.advance(ms(gap));
        let effects = run.hold(ms(100));
        assert_eq!(
            pills(&effects).contains(&"hands-free"),
            second == "hands-free",
            "{gap}: {effects:?}"
        );
        run.press();
        run.settle();
    }
}

#[test]
fn a_third_quick_press_finishes_a_hands_free_dictation() {
    let mut run = Run::new();
    run.says("Quick one.");
    run.double_tap();
    run.advance(ms(100));
    let effects = run.hold(ms(100));
    assert!(effects.contains(&Effect::StopMic(2)));
    assert_eq!(run.inserted(), [(2, "Quick one. ")]);
    run.settle();
}

#[test]
fn one_cancel_while_held() {
    let mut run = Run::new();
    run.press();
    run.advance(secs(1));
    let effects = run.esc();
    assert_eq!(
        effects,
        [
            Effect::CancelMic(1),
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::Cancelled),
        ]
    );
    // The release that follows means nothing.
    run.advance(ms(100));
    assert_eq!(run.release(), []);
    run.settle();
    assert!(run.inserted().is_empty());
}

#[test]
fn one_cancel_while_hands_free_and_while_a_tap_waits() {
    let mut run = Run::new();
    run.double_tap();
    run.advance(secs(3));
    assert!(run.esc().contains(&Effect::CancelMic(2)));
    run.settle();

    let mut run = Run::new();
    run.hold(ms(100));
    let effects = run.esc();
    assert!(effects.contains(&Effect::CancelMic(1)), "{effects:?}");
    run.settle();
}

#[test]
fn esc_cancels_only_the_recording_not_what_is_being_written() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.press();
    run.advance(secs(1));
    run.esc();
    run.release();
    run.send(Event::Transcribed(
        1,
        Ok(transcript(Lang::ENGLISH, "Earlier one.")),
    ));
    assert_eq!(run.inserted(), [(1, "Earlier one. ")]);
    run.settle();
}

#[test]
fn a_lost_release_with_a_readable_key_state() {
    let mut run = Run::new();
    run.says("Caught anyway.");
    run.press();
    run.advance(secs(1));
    // One "no" followed by "yes" changes nothing.
    run.rig.hotkeys.lose_release();
    assert_eq!(run.advance(ms(250)), [Effect::CheckKey]);
    run.rig.hotkeys.held = Some(true);
    assert_eq!(run.advance(ms(250)), [Effect::CheckKey]);
    run.rig.hotkeys.held = Some(false);
    assert_eq!(run.advance(ms(250)), [Effect::CheckKey]);
    assert_eq!(run.rig.inserter.inserted.len(), 0);
    // The second "no" in a row ends it, as a release would.
    let effects = run.advance(ms(250));
    assert!(effects.contains(&Effect::StopMic(1)), "{effects:?}");
    assert_eq!(run.inserted(), [(1, "Caught anyway. ")]);
    // A release that turns up afterwards is nothing.
    assert_eq!(run.send(Event::KeyUp), []);
    run.settle();
}

#[test]
fn an_answer_nobody_asked_for_does_not_count() {
    let mut run = Run::new();
    run.press();
    // Long enough that a release would end the dictation, not make it a tap.
    run.advance(secs(1));
    for _ in 0..3 {
        assert_eq!(run.send(Event::KeyHeld(Some(false))), []);
    }
    // Nor does an answer that arrives twice: one question, one "no".
    run.rig.hotkeys.held = Some(false);
    assert_eq!(run.advance(ms(250)), [Effect::CheckKey]);
    assert_eq!(run.send(Event::KeyHeld(Some(false))), []);
    assert!(!run.rig.mic.open.is_empty(), "the recording ended");
    run.release();
    run.settle();
}

#[test]
fn a_lost_release_with_an_unreadable_key_state_ends_at_five_minutes() {
    let mut run = Run::new();
    run.rig.hotkeys.held = None;
    run.says("After five minutes.");
    run.press();
    run.rig.hotkeys.lose_release();
    let checks = run.advance(secs(269));
    assert!(checks.len() > 1000 && !pills(&checks).contains(&"ending-soon"));
    let warned = run.advance(secs(1));
    assert!(warned.contains(&Effect::Show(OverlayState::EndingSoon {
        level: 0.0,
        left: secs(30)
    })));
    let end = run.advance(secs(30));
    let at = end
        .iter()
        .position(|effect| *effect == Effect::StopMic(1))
        .unwrap_or_else(|| panic!("{end:?}"));
    assert_eq!(
        end[at..at + 3],
        [
            Effect::StopMic(1),
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::Writing { elapsed: secs(300) }),
        ]
    );
    // The key no longer counts as held, so the text is not kept waiting, and a late release is ignored.
    assert_eq!(run.inserted(), [(1, "After five minutes. ")]);
    assert_eq!(run.send(Event::KeyUp), []);
    run.settle();
}

#[test]
fn a_hands_free_recording_ends_at_five_minutes() {
    let mut run = Run::new();
    run.says("Long one.");
    run.double_tap();
    let effects = run.advance(secs(301));
    assert!(pills(&effects).contains(&"ending-soon"));
    assert!(effects.contains(&Effect::StopMic(2)));
    assert_eq!(run.inserted(), [(2, "Long one. ")]);
    run.settle();
}

#[test]
fn a_release_that_can_never_be_seen() {
    let mut run = Run::new();
    run.says("From an admin window.");
    let effects = run.send(Event::KeyDown {
        release_visible: false,
    });
    assert!(effects.contains(&Effect::StartMic(1)));
    assert!(pills(&effects).contains(&"hands-free"));
    assert!(!run.advance(secs(20)).contains(&Effect::CheckKey));
    // The next press finishes it, at once: nothing is held.
    let effects = run.send(Event::KeyDown {
        release_visible: false,
    });
    assert!(effects.contains(&Effect::StopMic(1)));
    assert_eq!(run.inserted(), [(1, "From an admin window. ")]);
    run.settle();
}

#[test]
fn a_finishing_release_nobody_can_see_does_not_keep_the_text_for_minutes() {
    let mut run = Run::new();
    run.rig.hotkeys.held = None;
    run.says("Typed soon after.");
    run.double_tap();
    run.advance(secs(2));
    run.press();
    run.rig.hotkeys.lose_release();
    // The key may still be down, as far as anyone knows.
    run.advance(secs(4));
    assert_eq!(run.inserted(), []);
    run.advance(secs(2));
    assert_eq!(run.inserted(), [(2, "Typed soon after. ")]);
    run.settle();
}

#[test]
fn a_problem_during_a_double_tap_is_still_said() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.advance(ms(200));
    run.hold(ms(100));
    // The first dictation fails while the tap waits for its second press.
    run.send(Event::Transcribed(1, Err(AsrError::Engine("x".into()))));
    run.advance(ms(100));
    run.hold(ms(100));
    run.advance(secs(1));
    let end = run.press();
    assert!(
        shows(&end, &OverlayState::Problem(Problem::Engine)),
        "{end:?}"
    );
}

#[test]
fn press_to_paste_comes_back_while_the_paste_still_waits() {
    let mut run = Run::new();
    run.says("Waiting to be pasted.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    run.hold(secs(1));
    // A press by mistake takes the message away for as long as it lasts.
    let tap = run.hold(ms(100));
    assert!(!shows(&tap, &OverlayState::PressToPaste));
    run.advance(secs(1));
    assert_eq!(run.pill(), OverlayState::PressToPaste);
    run.rig.inserter.read_waiting();
    run.pump();
    run.settle();
}

#[test]
fn a_dictation_behind_a_waiting_paste_is_shown_as_writing_and_keeps_its_capital() {
    let mut run = Run::new();
    run.says("We could meet");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    run.hold(secs(1));
    run.advance(secs(1));
    run.deaf = true;
    let end = run.hold(secs(1));
    assert_eq!(pills(&end).last(), Some(&"writing"), "{end:?}");
    run.rig.inserter.next = FakePaste::Reads(OldClipboard::Restored);
    let heard = transcript(Lang::ENGLISH, "The day after.");
    run.send(Event::Transcribed(2, Ok(heard)));
    assert_eq!(run.inserted()[1], (2, "The day after. "));
    run.settle();
}

#[test]
fn a_text_that_never_arrived_is_not_gone_on_from() {
    let mut run = Run::new();
    run.says("We could meet");
    run.says("The day after.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    run.hold(secs(1));
    run.rig.inserter.give_up();
    run.pump();
    run.rig.inserter.next = FakePaste::Reads(OldClipboard::Restored);
    run.advance(secs(1));
    run.hold(secs(1));
    assert_eq!(run.inserted()[1], (2, "The day after. "));
    run.settle();
}

#[test]
fn a_blocked_paste_pasted_by_hand() {
    let mut run = Run::new();
    run.says("Please paste me.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    let effects = run.hold(secs(1));
    assert!(shows(&effects, &OverlayState::PressToPaste));
    run.advance(secs(3));
    assert_eq!(run.pill(), OverlayState::PressToPaste);
    run.rig.inserter.read_waiting();
    let effects = run.pump();
    assert_eq!(effects, [Effect::Show(done_in_english())]);
    run.settle();
}

#[test]
fn a_blocked_paste_given_up() {
    let mut run = Run::new();
    run.says("Left on the clipboard.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    run.hold(secs(1));
    run.advance(secs(8));
    run.rig.inserter.give_up();
    run.pump();
    // It stays a while longer, then goes.
    run.advance(secs(3));
    assert_eq!(run.pill(), OverlayState::PressToPaste);
    run.advance(secs(2));
    assert_eq!(run.pill(), OverlayState::Hidden);
    run.settle();
}

#[test]
fn a_text_replaced_by_the_next_does_not_leave_its_message_behind() {
    let mut run = Run::new();
    run.says("First.");
    run.says("Second.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    run.hold(secs(1));
    run.advance(secs(1));
    // The second takes the clipboard. The first is not asked for any more.
    run.rig.inserter.next = FakePaste::Reads(OldClipboard::Restored);
    run.hold(secs(1));
    assert_eq!(run.pill(), done_in_english());
    run.settle();
}

#[test]
fn only_an_old_clipboard_that_was_not_kept_is_reported() {
    let mut run = Run::new();
    run.says("One.");
    run.rig.inserter.next = FakePaste::Reads(OldClipboard::NotKept);
    run.hold(secs(1));
    assert_eq!(run.pill(), OverlayState::EarlierCopyReplaced);
    run.settle();

    for old in [
        OldClipboard::Restored,
        OldClipboard::NotWanted,
        OldClipboard::UserCopiedSince,
        OldClipboard::Untouched,
    ] {
        let mut run = Run::new();
        run.says("One.");
        run.rig.inserter.next = FakePaste::Reads(old);
        let effects = run.hold(secs(1));
        assert!(
            !pills(&effects).contains(&"earlier-copy-replaced"),
            "{old:?}: {effects:?}"
        );
        assert_eq!(run.pill(), done_in_english(), "{old:?}");
        run.settle();
    }
}

#[test]
fn a_final_outcome_without_a_read_still_says_done() {
    let mut run = Run::new();
    run.says("One.");
    run.rig.inserter.next = FakePaste::Silent;
    run.hold(secs(1));
    let effects = run.send(Event::Inserted(1, Inserted::Pasted(OldClipboard::Restored)));
    assert_eq!(effects, [Effect::Show(done_in_english())]);
    run.settle();
}

#[test]
fn a_microphone_that_disappears_still_gives_what_it_caught() {
    let mut run = Run::new();
    run.says("Half a sentence.");
    run.press();
    run.advance(secs(2));
    run.rig.mic.lose(1, MicError::Disconnected);
    let effects = run.pump();
    assert_eq!(
        effects[..2],
        [
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::MicLost)
        ]
    );
    assert!(matches!(effects[2], Effect::Recognize(..)), "{effects:?}");
    // The key is still down, so the text waits. The release inserts it.
    assert!(run.inserted().is_empty());
    let up = run.release();
    assert!(up.contains(&Effect::Insert(1, Spoken::new("Half a sentence. "))));
    run.settle();
}

#[test]
fn a_microphone_that_cannot_start() {
    for (error, pill) in [
        (MicError::Denied, OverlayState::MicDenied),
        (
            MicError::NoDevice,
            OverlayState::Problem(Problem::NoMicrophone),
        ),
        (MicError::Disconnected, OverlayState::MicLost),
        (
            MicError::Failed("busy".into()),
            OverlayState::Problem(Problem::MicFailed),
        ),
    ] {
        let mut run = Run::new();
        run.rig.mic.fails = Some(error);
        let effects = run.press();
        assert!(shows(&effects, &pill), "{effects:?}");
        assert!(!run.rig.hotkeys.listening_for_cancel);
        run.advance(secs(1));
        assert_eq!(run.release(), []);
        run.settle();
        assert!(run.rig.recognizer.calls().is_empty());
    }
}

#[test]
fn a_recording_of_nothing_but_zeros_after_the_release_shows_the_permission() {
    let mut run = Run::new();
    run.mute = true;
    run.press();
    run.send(Event::MicLive(1));
    run.advance(secs(1));
    run.release();
    let effects = run.send(Event::MicLost(1, MicError::Denied, None));
    assert_eq!(effects, [Effect::Show(OverlayState::MicDenied)]);
    run.settle();
}

#[test]
fn an_engine_error_does_not_hold_up_the_next_text() {
    let mut run = Run::new();
    run.rig
        .recognizer
        .reply(Err(AsrError::Engine("panic".into())));
    run.says("The next one.");
    let effects = run.hold(secs(1));
    assert!(shows(&effects, &OverlayState::Problem(Problem::Engine)));
    run.advance(ms(500));
    run.hold(secs(1));
    assert_eq!(run.inserted(), [(2, "The next one. ")]);
    run.settle();
}

#[test]
fn a_missing_pack_reported_by_the_recogniser_is_named() {
    let mut run = Run::new();
    run.rig.recognizer.reply(Err(AsrError::NoPack(Lang::HINDI)));
    let effects = run.hold(secs(1));
    assert!(shows(
        &effects,
        &OverlayState::Problem(Problem::LanguageMissing(Lang::HINDI))
    ));
    run.settle();
}

#[test]
fn silence_says_that_no_words_were_heard() {
    let mut run = Run::new();
    let effects = run.hold(secs(2));
    assert!(shows(&effects, &OverlayState::NothingHeard));
    assert!(run.inserted().is_empty());
    run.settle();
}

#[test]
fn only_fillers_say_that_no_words_were_heard() {
    let mut run = Run::new();
    run.says("Um. Uh, um.");
    let effects = run.hold(secs(2));
    assert!(shows(&effects, &OverlayState::NothingHeard));
    assert!(run.inserted().is_empty());
    run.settle();
}

#[test]
fn quitting_in_the_middle() {
    // While recording, with an earlier text still waiting to be read.
    let mut run = Run::new();
    run.says("Unread.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotRead);
    run.hold(secs(1));
    run.press();
    let effects = run.send(Event::Quit);
    assert_eq!(
        effects,
        [
            Effect::CancelMic(2),
            Effect::ListenForCancel(false),
            Effect::Show(OverlayState::Hidden),
            Effect::FinishInserting,
        ]
    );
    assert!(run.rig.inserter.finished);
    // After Quit, nothing more, whatever happens.
    assert_eq!(run.press(), []);
    assert_eq!(run.send(Event::Wake), []);
    assert_eq!(run.send(Event::MicLive(2)), []);
    assert_eq!(run.machine.wake_at(), None);
}

#[test]
fn quitting_keeps_the_words_that_are_ready() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.press();
    run.send(Event::Transcribed(
        1,
        Ok(transcript(Lang::ENGLISH, "Not lost.")),
    ));
    // Held back by the key.
    assert!(run.inserted().is_empty());
    let effects = run.send(Event::Quit);
    assert!(
        effects.contains(&Effect::Insert(1, Spoken::new("Not lost. "))),
        "{effects:?}"
    );
    assert_eq!(effects.last(), Some(&Effect::FinishInserting));
}

/// The microphone has not delivered the audio yet. It is waited for like any dictation that is stopped, and closed
/// when the time is over.
#[test]
fn quitting_waits_for_a_microphone_that_is_still_finishing() {
    let mut run = Run::new();
    run.mute = true;
    run.hold(secs(1));
    assert_eq!(run.send(Event::Quit), [Effect::ListenForCancel(false)]);
    assert_eq!(
        run.advance(QUIT_WAIT),
        [
            Effect::CancelMic(1),
            Effect::Show(OverlayState::Hidden),
            Effect::FinishInserting,
        ]
    );
    assert_eq!(run.machine.wake_at(), None);
}

/// What was stopped before the quit is still written. The key means nothing by then, and `FinishInserting` comes
/// as soon as nothing is pending, as the last effect there ever is.
#[test]
fn quitting_waits_for_a_dictation_that_is_being_recognised() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    assert_eq!(run.send(Event::Quit), [Effect::ListenForCancel(false)]);
    assert!(matches!(run.pill(), OverlayState::Writing { .. }));
    assert_eq!(run.press(), []);
    assert_eq!(run.release(), []);
    assert_eq!(run.esc(), []);
    run.advance(secs(2));
    let effects = run.send(Event::Transcribed(
        1,
        Ok(transcript(Lang::ENGLISH, "Not lost.")),
    ));
    assert_eq!(
        effects,
        [
            Effect::Insert(1, Spoken::new("Not lost. ")),
            Effect::Show(OverlayState::Hidden),
            Effect::FinishInserting,
        ]
    );
    // Left on the clipboard, and typed nowhere.
    assert_eq!(run.rig.inserter.left, [1]);
    assert_eq!(run.machine.wake_at(), None);
    assert_eq!(run.send(Event::Wake), []);
    assert_eq!(run.send(Event::Inserted(1, Inserted::Read)), []);
    assert_eq!(run.press(), []);
}

/// The wait is `QUIT_WAIT` and no more, and a second `Quit` does not start it again.
#[test]
fn quitting_gives_up_after_its_wait() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.send(Event::Quit);
    assert_eq!(run.advance(QUIT_WAIT - ms(1)), []);
    assert_eq!(run.send(Event::Quit), []);
    assert_eq!(
        run.advance(ms(1)),
        [Effect::Show(OverlayState::Hidden), Effect::FinishInserting]
    );
    let late = Ok(transcript(Lang::ENGLISH, "Too late."));
    assert_eq!(run.send(Event::Transcribed(1, late)), []);
    assert!(run.inserted().is_empty());
}

/// A text that is written but stands behind one that is not goes out when the time is over.
#[test]
fn quitting_hands_over_what_stood_behind_a_text_that_never_came() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.hold(secs(1));
    run.send(Event::Quit);
    let second = Ok(transcript(Lang::ENGLISH, "Second."));
    run.send(Event::Transcribed(2, second));
    assert!(run.inserted().is_empty(), "it must not pass the first");
    let effects = run.advance(QUIT_WAIT);
    assert_eq!(
        effects,
        [
            Effect::Insert(2, Spoken::new("Second. ")),
            Effect::Show(OverlayState::Hidden),
            Effect::FinishInserting,
        ]
    );
}

#[test]
fn quitting_cancels_the_recording_and_still_writes_the_one_before() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.press();
    let effects = run.send(Event::Quit);
    assert_eq!(
        effects[..2],
        [Effect::CancelMic(2), Effect::ListenForCancel(false)]
    );
    assert!(matches!(
        effects[2..],
        [Effect::Show(OverlayState::Writing { .. })]
    ));
    let first = Ok(transcript(Lang::ENGLISH, "First."));
    let effects = run.send(Event::Transcribed(1, first));
    assert_eq!(effects[0], Effect::Insert(1, Spoken::new("First. ")));
    assert_eq!(effects.last(), Some(&Effect::FinishInserting));
}

/// Words that cannot be written do not keep the app open.
#[test]
fn quitting_does_not_wait_for_a_dictation_that_failed() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.send(Event::Quit);
    let error = Err(AsrError::Engine("broke".into()));
    let effects = run.send(Event::Transcribed(1, error));
    assert_eq!(effects.last(), Some(&Effect::FinishInserting));
    assert!(run.inserted().is_empty());
}

// ---------------------------------------------------------------------------------------------------------------
// Order, and holding back
// ---------------------------------------------------------------------------------------------------------------

/// Each text goes to the inserter as soon as it is ready, without waiting for what became of the one before: the
/// inserter notes the app in front when it gets a text, so one held back here could be typed into another app.
#[test]
fn texts_go_to_the_inserter_as_soon_as_they_are_ready() {
    let mut run = Run::new();
    run.says("One.");
    run.says("Two.");
    run.says("Three.");
    run.rig.inserter.next = FakePaste::Silent;
    run.hold(secs(1));
    run.send(Event::Inserted(1, Inserted::Read));
    run.hold(ms(600));
    assert_eq!(run.inserted(), [(1, "One. "), (2, "Two. ")]);
    run.press();
    run.advance(secs(1));
    assert_eq!(run.inserted().len(), 2);
    run.release();
    assert_eq!(run.inserted()[2..], [(3, "Three. ")]);
    assert_eq!(run.machine.last_text().map(Spoken::reveal), Some("Three."));
    for id in 1..=3 {
        run.send(Event::Inserted(
            id,
            Inserted::Pasted(OldClipboard::Restored),
        ));
    }
    run.settle();
}

/// Someone who has not yet allowed pasting dictates, and dictates again: the second does not wait, and one
/// paste by hand brings both.
#[test]
fn a_text_waiting_to_be_pasted_by_hand_holds_nothing_back() {
    let mut run = Run::new();
    run.says("First.");
    run.says("Second.");
    run.rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    run.hold(secs(1));
    run.hold(secs(1));
    assert_eq!(run.inserted(), [(1, "First. "), (2, "Second. ")]);
    assert_eq!(run.pill(), OverlayState::PressToPaste);
    run.rig.inserter.read_waiting();
    run.pump();
    run.settle();
}

#[test]
fn texts_go_in_in_the_order_spoken_not_the_order_recognised() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.advance(ms(500));
    run.hold(secs(1));
    assert_eq!(run.asked, [1, 2]);
    // The second is ready first, and waits for the first.
    run.send(Event::Transcribed(2, Ok(transcript(Lang::ENGLISH, "Two."))));
    assert!(run.inserted().is_empty());
    run.send(Event::Transcribed(1, Ok(transcript(Lang::ENGLISH, "One."))));
    assert_eq!(run.inserted(), [(1, "One. "), (2, "Two. ")]);
    run.settle();
}

#[test]
fn a_text_that_never_comes_does_not_hold_up_the_next() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.advance(ms(500));
    run.hold(secs(1));
    run.send(Event::Transcribed(2, Ok(transcript(Lang::ENGLISH, "Two."))));
    let effects = run.advance(secs(40));
    assert!(shows(&effects, &OverlayState::Problem(Problem::Engine)));
    assert_eq!(run.inserted(), [(2, "Two. ")]);
    run.settle();
}

#[test]
fn a_text_that_is_ready_while_the_next_key_is_held_waits_for_the_release() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.advance(ms(100));
    run.press();
    run.send(Event::Transcribed(1, Ok(transcript(Lang::ENGLISH, "One."))));
    assert!(run.inserted().is_empty());
    run.advance(secs(2));
    let effects = run.release();
    assert!(effects.contains(&Effect::Insert(1, Spoken::new("One. "))));
    assert_eq!(run.inserted(), [(1, "One. ")]);
    run.send(Event::Transcribed(2, Ok(transcript(Lang::ENGLISH, "Two."))));
    run.settle();
}

#[test]
fn hands_free_holds_nothing_back() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.advance(ms(100));
    run.double_tap();
    run.send(Event::Transcribed(1, Ok(transcript(Lang::ENGLISH, "One."))));
    assert_eq!(run.inserted(), [(1, "One. ")]);
    run.press();
    run.release();
    run.send(Event::Transcribed(3, Ok(transcript(Lang::ENGLISH, "Two."))));
    run.settle();
}

#[test]
fn an_answer_for_a_dictation_that_is_over_is_ignored() {
    let mut run = Run::new();
    run.says("Once.");
    run.hold(secs(1));
    let before = run.inserted().len();
    assert_eq!(
        run.send(Event::Transcribed(
            1,
            Ok(transcript(Lang::ENGLISH, "Twice."))
        )),
        []
    );
    assert_eq!(
        run.send(Event::Transcribed(
            99,
            Ok(transcript(Lang::ENGLISH, "Who?"))
        )),
        []
    );
    assert_eq!(
        run.send(Event::Heard(Utterance {
            id: 99,
            pcm: vec![0.1; 16].into()
        })),
        []
    );
    assert_eq!(run.send(Event::Inserted(99, Inserted::Read)), []);
    assert_eq!(run.send(Event::MicLost(99, MicError::Denied, None)), []);
    assert_eq!(run.inserted().len(), before);
    run.settle();
}

// ---------------------------------------------------------------------------------------------------------------
// Deadlines
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn a_microphone_that_never_answers_the_start() {
    let mut run = Run::new();
    run.mute = true;
    run.press();
    assert_eq!(run.pill(), OverlayState::Starting);
    let effects = run.advance(secs(5));
    assert!(effects.contains(&Effect::CancelMic(1)), "{effects:?}");
    assert!(shows(&effects, &OverlayState::Problem(Problem::MicFailed)));
    run.release();
    run.settle();
}

#[test]
fn a_microphone_that_never_answers_the_stop() {
    let mut run = Run::new();
    run.mute = true;
    run.press();
    run.send(Event::MicLive(1));
    run.advance(secs(1));
    run.release();
    let effects = run.advance(secs(5));
    assert!(effects.contains(&Effect::CancelMic(1)), "{effects:?}");
    assert!(shows(&effects, &OverlayState::Problem(Problem::MicFailed)));
    run.settle();
}

#[test]
fn a_recogniser_that_never_answers() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(2));
    assert_eq!(name(&run.pill()), "writing");
    let effects = run.advance(secs(32));
    assert!(shows(&effects, &OverlayState::Problem(Problem::Engine)));
    // A late answer is dropped.
    assert_eq!(
        run.send(Event::Transcribed(
            1,
            Ok(transcript(Lang::ENGLISH, "Late."))
        )),
        []
    );
    assert!(run.inserted().is_empty());
    run.settle();
}

#[test]
fn a_long_recording_gives_the_recogniser_longer() {
    let mut run = Run::new();
    run.deaf = true;
    run.rig.mic.audio = vec![0.1; 16_000 * 200].into();
    run.hold(secs(2));
    run.advance(secs(100));
    assert_eq!(name(&run.pill()), "writing");
    run.send(Event::Transcribed(
        1,
        Ok(transcript(Lang::ENGLISH, "In time.")),
    ));
    assert_eq!(run.inserted(), [(1, "In time. ")]);
    run.settle();
}

#[test]
fn an_inserter_that_says_nothing() {
    let mut run = Run::new();
    run.says("Silent paste.");
    run.rig.inserter.next = FakePaste::Silent;
    run.hold(secs(1));
    let effects = run.advance(secs(21));
    assert!(shows(&effects, &OverlayState::Problem(Problem::Insert)));
    run.settle();
}

// ---------------------------------------------------------------------------------------------------------------
// The pill
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn messages_leave_after_a_while() {
    let mut run = Run::new();
    run.says("Done soon.");
    run.hold(secs(1));
    run.advance(ms(1100));
    assert_eq!(run.pill(), done_in_english());
    run.advance(ms(200));
    assert_eq!(run.pill(), OverlayState::Hidden);
    run.assert_idle();
}

#[test]
fn a_message_never_hides_listening() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.press();
    run.advance(secs(1));
    let effects = run.send(Event::Transcribed(1, Ok(transcript(Lang::ENGLISH, "One."))));
    assert_eq!(pills(&effects), Vec::<&str>::new());
    assert_eq!(name(&run.pill()), "listening");
    // The first text is inserted at the release, and its "done" does not replace the new "writing".
    let effects = run.release();
    assert!(shows(&effects, &done_in_english()), "{effects:?}");
    run.send(Event::Transcribed(2, Ok(transcript(Lang::ENGLISH, "Two."))));
    run.settle();
}

#[test]
fn good_news_about_an_older_dictation_is_not_shown_while_recording() {
    let mut run = Run::new();
    run.says("One.");
    run.rig.inserter.next = FakePaste::Silent;
    run.hold(secs(1));
    run.double_tap();
    let effects = run.send(Event::Inserted(1, Inserted::Pasted(OldClipboard::Restored)));
    assert_eq!(pills(&effects), Vec::<&str>::new());
    run.settle();
}

#[test]
fn a_problem_during_a_recording_is_shown_when_it_ends() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.double_tap();
    let effects = run.send(Event::Transcribed(1, Err(AsrError::Engine("x".into()))));
    assert_eq!(pills(&effects), Vec::<&str>::new());
    run.press();
    run.release();
    assert_eq!(run.pill(), OverlayState::Problem(Problem::Engine));
    run.send(Event::Transcribed(3, Ok(transcript(Lang::ENGLISH, "Two."))));
    // "Done" does not replace the warning.
    assert_eq!(run.pill(), OverlayState::Problem(Problem::Engine));
    run.settle();
}

#[test]
fn the_level_of_an_older_recording_moves_nothing() {
    let mut run = Run::new();
    run.press();
    assert_eq!(run.send(Event::MicLevel(7, 0.9)), []);
    let effects = run.send(Event::MicLevel(1, f32::NAN));
    assert!(effects.contains(&Effect::Show(OverlayState::Listening {
        level: 0.0,
        elapsed: ms(0)
    })));
    run.release();
    run.settle();
}

// ---------------------------------------------------------------------------------------------------------------
// Settings and downloads
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn a_hotkey_change_in_the_middle_of_a_hold_ends_it_normally() {
    // `Hotkeys::bind` sends the old key's release, before or after the machine hears of the new settings.
    let new = Settings {
        hotkey: "Ctrl+Alt+F19".parse().expect("a hotkey"),
        ..Settings::default()
    };
    for release_first in [true, false] {
        let mut run = Run::new();
        run.says("Changed keys.");
        run.press();
        run.advance(secs(1));
        let mut effects = if release_first {
            run.release()
        } else {
            run.send(Event::Settings(new.clone()))
        };
        effects.extend(if release_first {
            run.send(Event::Settings(new.clone()))
        } else {
            run.release()
        });
        assert!(effects.contains(&Effect::StopMic(1)), "{effects:?}");
        assert_eq!(run.inserted(), [(1, "Changed keys. ")]);
        run.settle();
    }
}

#[test]
fn a_hotkey_change_while_hands_free_names_the_new_keys() {
    let mut run = Run::new();
    run.double_tap();
    let new = Settings {
        hotkey: "F13".parse().expect("a hotkey"),
        ..Settings::default()
    };
    let effects = run.send(Event::Settings(new.clone()));
    assert!(effects.iter().any(|effect| matches!(
        effect,
        Effect::Show(OverlayState::HandsFree { keys, .. }) if *keys == new.hotkey
    )));
    run.press();
    run.release();
    run.settle();
}

#[test]
fn settings_in_force_at_the_end_are_the_ones_used() {
    let mut run = Run::new();
    run.press();
    run.advance(secs(1));
    let forced = Settings {
        forced: Some(Lang::TELUGU),
        dictionary: vec!["Kalamkari".into()],
        ..Settings::default()
    };
    run.send(Event::Settings(forced));
    run.release();
    let calls = run.rig.recognizer.calls();
    assert_eq!(calls[0].1.forced, Some(Lang::TELUGU));
    assert_eq!(calls[0].1.dictionary, ["Kalamkari"]);
    run.settle();
}

#[test]
fn the_last_language_is_passed_on() {
    let mut run = Run::new();
    run.rig.recognizer.says(Lang::HINDI, "कल बात करेंगे।");
    run.hold(secs(1));
    run.advance(secs(2));
    run.hold(secs(1));
    let calls = run.rig.recognizer.calls();
    assert_eq!(calls[0].1.last, None);
    assert_eq!(calls[1].1.last, Some(Lang::HINDI));
    run.settle();
}

fn download(file: &str, languages: &[Lang], status: DownloadStatus, done: u64) -> Event {
    Event::Download(DownloadState {
        file: file.into(),
        languages: languages.to_vec(),
        done,
        total: 100,
        status,
    })
}

fn hindi_only() -> Settings {
    Settings {
        languages: vec![Lang::HINDI],
        ..Settings::default()
    }
}

#[test]
fn a_language_on_its_way_is_named_and_nothing_is_recorded() {
    let mut run = Run::with(hindi_only());
    run.send(download(
        "hi-mr-ur.tzf",
        &[Lang::HINDI],
        DownloadStatus::Fetching,
        62,
    ));
    let effects = run.press();
    assert_eq!(
        effects,
        [Effect::Show(OverlayState::Downloading {
            lang: Lang::HINDI,
            percent: 62
        })]
    );
    let effects = run.send(download(
        "hi-mr-ur.tzf",
        &[Lang::HINDI],
        DownloadStatus::Fetching,
        70,
    ));
    assert_eq!(
        effects,
        [Effect::Show(OverlayState::Downloading {
            lang: Lang::HINDI,
            percent: 70
        })]
    );
    let effects = run.send(download(
        "hi-mr-ur.tzf",
        &[Lang::HINDI],
        DownloadStatus::Ready,
        100,
    ));
    assert_eq!(effects, [Effect::Show(OverlayState::Hidden)]);
    run.release();
    run.says("अब ठीक है।");
    assert!(run.hold(secs(1)).contains(&Effect::StartMic(1)));
    run.settle();
}

#[test]
fn a_pack_that_stopped_is_said_to_be_missing() {
    let mut run = Run::with(hindi_only());
    run.send(download(
        "hi-mr-ur.tzf",
        &[Lang::HINDI],
        DownloadStatus::Stopped(DownloadError::WrongHash),
        100,
    ));
    let effects = run.hold(secs(1));
    assert!(!effects.contains(&Effect::StartMic(1)), "{effects:?}");
    assert!(shows(
        &effects,
        &OverlayState::Problem(Problem::LanguageMissing(Lang::HINDI))
    ));
    run.settle();
}

#[test]
fn a_missing_helper_stops_every_language() {
    let mut run = Run::new();
    run.send(download("tinylid.bin", &[], DownloadStatus::Fetching, 3));
    let effects = run.hold(secs(1));
    assert!(!effects.contains(&Effect::StartMic(1)));
    assert!(shows(
        &effects,
        &OverlayState::Downloading {
            lang: Lang::ENGLISH,
            percent: 3
        }
    ));
    run.settle();
}

#[test]
fn a_pack_still_to_come_is_left_out_and_the_rest_records() {
    let mut run = Run::new();
    run.send(download(
        "hi-mr-ur.tzf",
        &[Lang::HINDI],
        DownloadStatus::Queued,
        0,
    ));
    run.hold(secs(1));
    assert_eq!(
        run.rig.recognizer.calls()[0].1.languages,
        [Lang::ENGLISH, Lang::TELUGU]
    );
    run.settle();
}

#[test]
fn a_forced_language_without_its_pack_records_nothing() {
    let mut run = Run::with(Settings {
        forced: Some(Lang::TELUGU),
        ..Settings::default()
    });
    run.send(download(
        "ta-te-kn-ml.tzf",
        &[Lang::TELUGU],
        DownloadStatus::Cancelled,
        0,
    ));
    assert!(!run.hold(secs(1)).contains(&Effect::StartMic(1)));
    run.settle();
}

// ---------------------------------------------------------------------------------------------------------------
// Copy last text, and the text itself
// ---------------------------------------------------------------------------------------------------------------

#[test]
fn the_last_ten_texts_are_kept_newest_first() {
    let mut run = Run::new();
    for n in 1..=12 {
        run.says(&format!("Number {n}."));
        run.hold(secs(1));
        run.advance(secs(12));
    }
    let history: Vec<&str> = run.machine.history().map(Spoken::reveal).collect();
    assert_eq!(history.len(), 10);
    assert_eq!(history[0], "Number 12.");
    assert_eq!(history[9], "Number 3.");
    assert_eq!(
        run.machine.last_text().map(Spoken::reveal),
        Some("Number 12.")
    );
    // "Copy last text" is the app handing it to the inserter.
    let last = run.machine.last_text().expect("a text").clone();
    run.rig.inserter.copy(&last);
    assert_eq!(run.rig.inserter.copied, [last]);
    assert!(!format!("{:?}", run.machine).contains("Number"), "leaked");
    run.settle();
}

#[test]
fn a_text_that_could_not_be_pasted_can_still_be_copied() {
    let mut run = Run::new();
    run.says("Keep me.");
    run.rig.inserter.next = FakePaste::Fails;
    let effects = run.hold(secs(1));
    assert!(shows(&effects, &OverlayState::Problem(Problem::Insert)));
    assert_eq!(
        run.machine.last_text().map(Spoken::reveal),
        Some("Keep me.")
    );
    run.settle();
}

#[test]
fn a_dictation_that_goes_on_loses_the_capital() {
    let mut run = Run::new();
    // "..." is taken off, and what follows soon after goes on in small letters.
    run.says("I went to the...");
    run.says("Then we left.");
    run.says("Then we left.");
    run.hold(secs(1));
    run.advance(secs(3));
    run.hold(secs(1));
    run.advance(secs(20));
    run.hold(secs(1));
    assert_eq!(
        run.inserted(),
        [
            (1, "I went to the "),
            (2, "then we left. "),
            // The sentence had ended, and this is long after.
            (3, "Then we left. "),
        ]
    );
    run.settle();
}

#[test]
fn a_dictation_that_goes_on_much_later_keeps_its_capital() {
    let mut run = Run::new();
    run.says("I went to the...");
    run.says("Then we left.");
    run.hold(secs(1));
    run.advance(secs(30));
    run.hold(secs(1));
    assert_eq!(run.inserted()[1], (2, "Then we left. "));
    run.settle();
}

// ---------------------------------------------------------------------------------------------------------------
// Typing with the key, the rows of plan/sessions/N8-single-key.md under "False starts"
// ---------------------------------------------------------------------------------------------------------------

/// Nothing was said or written, and the microphone was closed.
fn ended_silently(run: &Run, effects: &[Effect], id: SessionId) {
    assert!(effects.contains(&Effect::CancelMic(id)), "{effects:?}");
    assert_eq!(pills(effects), ["hidden"], "{effects:?}");
    assert!(run.rig.mic.open.is_empty());
    assert!(!run.rig.hotkeys.listening_for_cancel);
}

#[test]
fn typing_soon_after_a_press_ends_its_recording_without_a_word() {
    // Surely after the press, and a `since` that is not before it.
    for since_after in [None, Some(ms(0)), Some(ms(200))] {
        let mut run = Run::new();
        run.says("Never written.");
        run.press();
        let pressed = run.now();
        run.advance(ms(800));
        let effects = run.typed(since_after.map(|after| pressed + after));
        ended_silently(&run, &effects, 1);
        let effects = run.release();
        assert!(!pills(&effects).contains(&"writing"), "{effects:?}");
        run.advance(secs(1));
        assert!(run.inserted().is_empty());
        run.settle();
    }
}

#[test]
fn a_key_typed_before_the_press_or_long_after_it_loses_nothing() {
    for (held_for, since) in [
        // Typed just before the press.
        (ms(800), -100i64),
        (ms(800), -1),
        // Typed after it, by a press too old to be typing.
        (ms(1600), 0),
        (secs(3), 500),
    ] {
        let mut run = Run::new();
        run.says("Kept.");
        run.advance(secs(1));
        run.press();
        let pressed = run.now();
        run.advance(held_for);
        let since = if since < 0 {
            pressed - ms(since.unsigned_abs())
        } else {
            pressed + ms(since.unsigned_abs())
        };
        let effects = run.typed(Some(since));
        assert_eq!(effects, [], "{held_for:?}");
        run.release();
        assert_eq!(run.inserted(), [(1, "Kept. ")], "{held_for:?}");
        run.settle();
    }
}

#[test]
fn a_press_is_young_enough_to_be_typing_for_one_and_a_half_seconds() {
    for (age, ends) in [(1500, true), (1501, false)] {
        let mut run = Run::new();
        run.press();
        run.advance(ms(age));
        let effects = run.typed(None);
        assert_eq!(effects.contains(&Effect::CancelMic(1)), ends, "{age} ms");
        run.release();
        run.settle();
    }
}

#[test]
fn a_key_still_held_a_second_after_typing_ended_it_is_told_it_was_cancelled() {
    let mut run = Run::new();
    run.press();
    run.advance(ms(500));
    let effects = run.typed(None);
    ended_silently(&run, &effects, 1);
    assert_eq!(run.machine.wake_at(), Some(run.now() + KEY_CHECK));
    let effects = run.advance(ms(999));
    assert!(!pills(&effects).contains(&"cancelled"), "{effects:?}");
    let effects = run.advance(ms(1));
    assert_eq!(pills(&effects), ["cancelled"], "{effects:?}");
    run.release();
    run.settle();

    // Let go before then: nothing is said.
    let mut run = Run::new();
    run.press();
    run.advance(ms(500));
    run.typed(None);
    run.advance(ms(600));
    run.release();
    let effects = run.advance(secs(2));
    assert!(!pills(&effects).contains(&"cancelled"), "{effects:?}");
    run.settle();

    // A new press: what the old one had to say is gone with it.
    let mut run = Run::new();
    run.says("The next one.");
    run.press();
    run.advance(ms(500));
    run.typed(None);
    run.advance(ms(100));
    run.release();
    run.advance(ms(100));
    run.press();
    let effects = run.advance(secs(2));
    assert!(!pills(&effects).contains(&"cancelled"), "{effects:?}");
    run.release();
    assert_eq!(run.inserted(), [(2, "The next one. ")]);
    run.settle();
}

/// A recording hides the old press's word anyway, so it is looked for where it would show: after Esc, on a
/// "Cancelled" that would stay longer than its time.
#[test]
fn a_new_press_takes_the_old_press_word_of_cancelling_with_it() {
    for release_seen in [true, false] {
        let mut run = Run::new();
        run.press();
        run.advance(ms(500));
        run.typed(None);
        run.advance(ms(100));
        if release_seen {
            run.release();
        }
        run.advance(ms(100));
        run.press();
        run.advance(ms(50));
        assert_eq!(pills(&run.esc()), ["cancelled"]);
        let effects = run.advance(ms(900));
        assert!(
            shows(&effects, &OverlayState::Hidden),
            "release seen: {release_seen}, {effects:?}"
        );
        run.release();
        run.settle();
    }
}

#[test]
fn no_earlier_text_is_pasted_under_a_key_that_typing_left_down() {
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    run.advance(secs(1));
    run.press();
    run.advance(ms(400));
    run.typed(None);
    let effects = run.send(Event::Transcribed(
        1,
        Ok(transcript(Lang::ENGLISH, "Wait.")),
    ));
    assert!(
        !effects.iter().any(|e| matches!(e, Effect::Insert(..))),
        "{effects:?}"
    );
    run.release();
    assert_eq!(run.inserted(), [(1, "Wait. ")]);
    run.settle();
}

#[test]
fn no_double_tap_grows_out_of_a_recording_typing_ended() {
    let mut run = Run::new();
    run.says("A second dictation.");
    run.press();
    run.advance(ms(80));
    run.typed(None);
    run.advance(ms(50));
    run.release();
    run.advance(ms(100));
    // This is a first press, not the second of a double-tap: let go as a tap it waits, and does not listen on.
    run.press();
    run.advance(ms(100));
    let effects = run.release();
    assert!(!pills(&effects).contains(&"hands-free"), "{effects:?}");
    run.advance(secs(1));
    assert_eq!(run.machine.wake_at(), None);
    run.settle();
}

#[test]
fn a_tap_that_waits_is_forgotten_when_typing_follows_it() {
    for since_after in [None, Some(ms(0)), Some(ms(120))] {
        let mut run = Run::new();
        run.press();
        let pressed = run.now();
        run.advance(ms(100));
        run.release();
        run.advance(ms(100));
        let effects = run.typed(since_after.map(|after| pressed + after));
        ended_silently(&run, &effects, 1);
        // The next press is a first one.
        run.press();
        run.advance(ms(100));
        let effects = run.release();
        assert!(!pills(&effects).contains(&"hands-free"), "{effects:?}");
        run.settle();
    }
}

#[test]
fn a_key_typed_before_a_tap_leaves_it_waiting() {
    let mut run = Run::new();
    run.says("Hands free.");
    run.advance(secs(1));
    run.press();
    let pressed = run.now();
    run.advance(ms(100));
    run.release();
    run.advance(ms(100));
    assert_eq!(run.typed(Some(pressed - ms(20))), []);
    run.press();
    run.advance(ms(100));
    let effects = run.release();
    assert!(pills(&effects).contains(&"hands-free"), "{effects:?}");
    run.esc();
    run.settle();
}

#[test]
fn typing_after_the_second_press_ends_it_like_a_first_one() {
    let mut run = Run::new();
    run.hold(ms(100));
    run.advance(ms(100));
    run.press();
    let second = run.now();
    run.advance(ms(500));
    let effects = run.typed(Some(second + ms(20)));
    ended_silently(&run, &effects, 2);
    let effects = run.advance(secs(1));
    assert_eq!(pills(&effects), ["cancelled"], "{effects:?}");
    run.release();
    run.settle();
}

#[test]
fn a_second_press_held_long_is_not_ended_by_typing() {
    let mut run = Run::new();
    run.says("Kept.");
    run.hold(ms(100));
    run.advance(ms(100));
    run.press();
    run.advance(secs(2));
    assert_eq!(run.typed(None), []);
    run.release();
    assert_eq!(run.inserted(), [(2, "Kept. ")]);
    run.settle();
}

/// Presses at 0 and 200 ms after a tap of 100 ms, the second held for `held`; the reports of `typed`, each a
/// `since` in ms after the first press, come during it.
fn second_press(typed: &[i64], held: Duration) -> Run {
    let mut run = Run::new();
    run.says("Second.");
    run.advance(secs(1));
    let first = run.now();
    run.hold(ms(100));
    run.advance(ms(100));
    run.press();
    run.advance(ms(20));
    for &since in typed {
        let since = if since < 0 {
            first - ms(since.unsigned_abs())
        } else {
            first + ms(since.unsigned_abs())
        };
        assert_eq!(run.typed(Some(since)), []);
    }
    run.advance(held - ms(20));
    run.release();
    run
}

#[test]
fn typing_between_the_two_presses_stops_hands_free_from_starting() {
    // `since` not before the first press; of two reports, the later one counts, whatever order they came in.
    for typed in [&[0][..], &[150], &[-300, 50], &[50, -300]] {
        let mut run = second_press(typed, ms(100));
        assert_eq!(run.machine.wake_at(), None, "{typed:?}");
        assert!(run.rig.mic.open.is_empty());
        run.advance(secs(2));
        assert!(run.inserted().is_empty(), "{typed:?}");
        run.settle();
    }
}

#[test]
fn a_key_typed_before_the_double_tap_or_a_second_press_held_loses_nothing() {
    for typed in [&[-1][..], &[-400, -20]] {
        let mut run = second_press(typed, ms(100));
        assert!(pills_now(&run).contains(&"hands-free"), "{typed:?}");
        run.esc();
        run.settle();
    }
    // Between the two presses, but the second is no tap: it was held and spoken into.
    let mut run = second_press(&[50], ms(800));
    assert_eq!(run.inserted(), [(2, "Second. ")]);
    run.settle();
}

/// The name of the pill that shows now.
fn pills_now(run: &Run) -> Vec<&'static str> {
    vec![name(&run.pill())]
}

#[test]
fn two_arrows_with_the_key_are_no_double_tap() {
    // Option+Arrow twice, quickly. macOS shows a typed key only every half second, here at 0.25 and at 0.75, so a
    // report says "after the reading before, less 550 ms". The first arrow may be older than the first press: it
    // does nothing. The second is known to be after it.
    let mut run = Run::new();
    run.says("Never.");
    run.advance(secs(2));
    let start = run.now();
    run.press(); // 0.00
    run.advance(ms(250));
    assert_eq!(run.typed(Some(start - ms(325))), []); // the arrow at 0.08
    run.release(); // 0.25
    run.advance(ms(350));
    run.press(); // 0.60
    run.advance(ms(150));
    assert_eq!(run.typed(Some(start + ms(175))), []); // the arrow at 0.70
    run.advance(ms(100));
    let effects = run.release(); // 0.85
    assert!(!pills(&effects).contains(&"hands-free"), "{effects:?}");
    assert!(run.rig.mic.open.is_empty());
    run.settle();
    assert!(run.inserted().is_empty());
}

/// Hands-free, started by a double-tap: first press at 0, second release at 400 ms.
fn hands_free() -> (Run, Instant) {
    let mut run = Run::new();
    run.says("Spoken into hands-free.");
    run.advance(secs(1));
    let first = run.now();
    run.double_tap();
    (run, first)
}

#[test]
fn typing_that_was_between_the_two_taps_ends_hands_free_and_says_so() {
    for since in [0, 200, 399] {
        let (mut run, first) = hands_free();
        run.advance(ms(300));
        let effects = run.typed(Some(first + ms(since)));
        assert!(effects.contains(&Effect::CancelMic(2)), "{effects:?}");
        assert_eq!(pills(&effects), ["cancelled"], "{since}: {effects:?}");
        run.settle();
        assert!(run.inserted().is_empty());
    }
}

#[test]
fn a_return_after_the_double_tap_leaves_hands_free_alone() {
    // Return 1.0 s after it: whenever macOS shows it, `since` is after the second release.
    for since in [None, Some(400), Some(825), Some(1400)] {
        let (mut run, first) = hands_free();
        run.advance(secs(1));
        assert_eq!(
            run.typed(since.map(|since| first + ms(since))),
            [],
            "{since:?}"
        );
        run.hold(ms(100));
        assert_eq!(run.inserted(), [(2, "Spoken into hands-free. ")]);
        run.settle();
    }
    // Before the first tap: nobody can say, and what somebody may be saying stays.
    let (mut run, first) = hands_free();
    assert_eq!(run.typed(Some(first - ms(1))), []);
    assert!(pills_now(&run).contains(&"hands-free"));
    run.esc();
    run.settle();
}

#[test]
fn hands_free_without_a_double_tap_is_not_ended_by_typing() {
    let mut run = Run::new();
    run.says("From an admin window.");
    run.send(Event::KeyDown {
        release_visible: false,
    });
    assert_eq!(run.typed(None), []);
    run.send(Event::KeyDown {
        release_visible: false,
    });
    assert_eq!(run.inserted(), [(1, "From an admin window. ")]);
    run.settle();
}

#[test]
fn typing_while_nothing_records_changes_nothing() {
    // Idle.
    let mut run = Run::new();
    assert_eq!(run.typed(None), []);
    run.settle();

    // Being written.
    let mut run = Run::new();
    run.deaf = true;
    run.hold(secs(1));
    assert_eq!(run.typed(None), []);
    run.send(Event::Transcribed(
        1,
        Ok(transcript(Lang::ENGLISH, "Written anyway.")),
    ));
    assert_eq!(run.inserted(), [(1, "Written anyway. ")]);
    run.settle();

    // Quitting.
    let mut run = Run::new();
    run.press();
    run.send(Event::Quit);
    assert_eq!(run.typed(None), []);
}

#[test]
fn a_short_hold_without_words_says_nothing() {
    for (held_for, says) in [
        (ms(300), false),
        (ms(450), false),
        (ms(599), false),
        (ms(600), true),
    ] {
        let mut run = Run::new();
        let effects = run.hold(held_for);
        assert_eq!(
            shows(&effects, &OverlayState::NothingHeard),
            says,
            "{held_for:?}: {effects:?}"
        );
        assert!(run.inserted().is_empty());
        run.settle();
    }
    // Words are never dropped, however short the hold.
    let mut run = Run::new();
    run.says("Yes.");
    run.hold(ms(350));
    assert_eq!(run.inserted(), [(1, "Yes. ")]);
    run.settle();
    // Hands-free is not a hold.
    let mut run = Run::new();
    run.send(Event::KeyDown {
        release_visible: false,
    });
    run.advance(ms(400));
    let effects = run.send(Event::KeyDown {
        release_visible: false,
    });
    assert!(shows(&effects, &OverlayState::NothingHeard), "{effects:?}");
    run.settle();
}
