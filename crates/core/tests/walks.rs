//! The walks written at the top of `src/contracts.rs`, run on the fakes. The test plays the state machine: it
//! carries out what a correct machine would ask for and checks what the parts report back. This shows that the
//! interfaces can express every path. It does not test the machine: `tests/machine.rs` does.

use std::sync::Arc;
use std::time::Duration;

use dhvani_core::fakes::{FakePaste, Rig, transcript};
use dhvani_core::*;

const KEY_DOWN: Event = Event::KeyDown {
    release_visible: true,
};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The next event, which must be there.
fn next(rig: &Rig) -> Event {
    match rig.events.pop() {
        Some(event) => event,
        None => panic!("nothing came back"),
    }
}

fn expect(rig: &Rig, events: &[Event]) {
    assert_eq!(rig.events.take(), events);
}

fn options() -> SpeechOptions {
    let settings = Settings::default();
    SpeechOptions {
        languages: settings.languages,
        forced: settings.forced,
        last: None,
        mixing: settings.mixing,
        dictionary: settings.dictionary,
    }
}

/// Key down, and the effects that start a recording.
fn start_recording(rig: &mut Rig, id: SessionId) {
    rig.carry_out([
        Effect::StartMic(id),
        Effect::ListenForCancel(true),
        Effect::Show(OverlayState::Starting),
    ]);
    expect(rig, &[Event::MicLive(id)]);
}

/// The effects that end it, and the audio that arrives.
fn stop_recording(rig: &mut Rig, id: SessionId) -> Utterance {
    rig.carry_out([
        Effect::StopMic(id),
        Effect::ListenForCancel(false),
        Effect::Show(OverlayState::Writing { elapsed: ms(900) }),
    ]);
    match next(rig) {
        Event::Heard(audio) if audio.id == id => audio,
        other => panic!("{other:?}"),
    }
}

/// The recognizer's answer for `audio`.
fn recognize(rig: &mut Rig, audio: Utterance) -> Result<Transcript, AsrError> {
    let id = audio.id;
    rig.carry_out([Effect::Recognize(audio, options())]);
    match next(rig) {
        Event::Transcribed(answered, result) if answered == id => result,
        other => panic!("{other:?}"),
    }
}

fn inserted(id: SessionId, outcome: Inserted) -> Event {
    Event::Inserted(id, outcome)
}

#[test]
fn one_held_dictation() {
    let mut rig = Rig::new();
    rig.recognizer.says(Lang::ENGLISH, "Send it tomorrow.");

    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    start_recording(&mut rig, 1);
    assert!(rig.hotkeys.listening_for_cancel);

    rig.mic.level(1, 0.6);
    expect(&rig, &[Event::MicLevel(1, 0.6)]);
    rig.clock.advance(ms(900));
    rig.hotkeys.release();
    expect(&rig, &[Event::KeyUp]);

    let audio = stop_recording(&mut rig, 1);
    assert!(!rig.hotkeys.listening_for_cancel);
    assert_eq!(audio.duration(), Duration::from_secs(1));

    let heard = recognize(&mut rig, audio);
    let heard = heard.expect("the fake succeeds");
    assert_eq!(heard.languages(), [Lang::ENGLISH]);
    assert_eq!(rig.recognizer.calls()[0].1.languages, Lang::DEFAULTS);

    rig.carry_out([Effect::Insert(1, heard.text())]);
    expect(
        &rig,
        &[
            inserted(1, Inserted::Read),
            inserted(1, Inserted::Pasted(OldClipboard::Restored)),
        ],
    );
    assert_eq!(rig.inserter.inserted[0].1.reveal(), "Send it tomorrow.");
    rig.carry_out([Effect::Show(OverlayState::Done {
        languages: heard.languages(),
    })]);
    rig.carry_out([Effect::Show(OverlayState::Hidden)]);
    assert_eq!(rig.overlay.current(), Some(&OverlayState::Hidden));
}

#[test]
fn one_double_tap_dictation() {
    let mut rig = Rig::new();

    // A tap, then a second press that is also short: hands-free.
    rig.hotkeys.press();
    rig.clock.advance(ms(100));
    rig.hotkeys.release();
    expect(&rig, &[KEY_DOWN, Event::KeyUp]);
    rig.clock.advance(ms(200));
    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    start_recording(&mut rig, 1);
    rig.clock.advance(ms(100));
    rig.hotkeys.release();
    expect(&rig, &[Event::KeyUp]);
    rig.carry_out([Effect::Show(OverlayState::HandsFree {
        level: 0.0,
        elapsed: ms(100),
        keys: KeySpec::default(),
    })]);

    // The next press finishes, and its release means nothing.
    rig.clock.advance(Duration::from_secs(42));
    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    let audio = stop_recording(&mut rig, 1);
    rig.hotkeys.release();
    expect(&rig, &[Event::KeyUp]);
    assert_eq!(audio.id, 1);

    // A tap alone is dropped: the microphone is cancelled and nothing is heard.
    start_recording(&mut rig, 2);
    rig.carry_out([
        Effect::CancelMic(2),
        Effect::ListenForCancel(false),
        Effect::Show(OverlayState::Hidden),
    ]);
    expect(&rig, &[]);
    assert!(rig.mic.open.is_empty());
}

#[test]
fn one_cancel() {
    let mut rig = Rig::new();
    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    start_recording(&mut rig, 1);
    rig.hotkeys.esc();
    expect(&rig, &[Event::Cancel]);
    rig.carry_out([
        Effect::CancelMic(1),
        Effect::ListenForCancel(false),
        Effect::Show(OverlayState::Cancelled),
    ]);
    // Neither audio nor an outcome follows, and Esc is free again.
    rig.carry_out([Effect::StopMic(1)]);
    rig.hotkeys.esc();
    expect(&rig, &[]);
    assert!(rig.inserter.inserted.is_empty());
}

#[test]
fn a_lost_release_with_a_readable_key_state() {
    let mut rig = Rig::new();
    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    start_recording(&mut rig, 1);

    // Still held after 0.25 s.
    rig.clock.advance(ms(250));
    rig.carry_out([Effect::CheckKey]);
    expect(&rig, &[Event::KeyHeld(Some(true))]);

    // The lock screen takes the keys: two "no" answers and the recording ends.
    rig.hotkeys.lose_release();
    expect(&rig, &[]);
    for _ in 0..2 {
        rig.clock.advance(ms(250));
        rig.carry_out([Effect::CheckKey]);
        expect(&rig, &[Event::KeyHeld(Some(false))]);
    }
    assert_eq!(stop_recording(&mut rig, 1).id, 1);
}

#[test]
fn a_lost_release_with_an_unreadable_key_state_ends_at_five_minutes() {
    let mut rig = Rig::new();
    rig.hotkeys.held = None;
    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    start_recording(&mut rig, 1);
    rig.hotkeys.lose_release();
    for _ in 0..3 {
        rig.clock.advance(ms(250));
        rig.carry_out([Effect::CheckKey]);
        expect(&rig, &[Event::KeyHeld(None)]);
    }
    rig.clock.advance(Duration::from_secs(270));
    rig.carry_out([Effect::Show(OverlayState::EndingSoon {
        level: 0.2,
        left: Duration::from_secs(30),
    })]);
    rig.clock.advance(Duration::from_secs(30));
    assert!(rig.clock.elapsed() >= Duration::from_secs(300));
    assert_eq!(stop_recording(&mut rig, 1).id, 1);
}

#[test]
fn a_release_that_can_never_be_seen() {
    // An administrator's window is in front: one event, no release, no key check.
    let mut rig = Rig::new();
    rig.events.push(Event::KeyDown {
        release_visible: false,
    });
    assert_eq!(
        next(&rig),
        Event::KeyDown {
            release_visible: false
        }
    );
    start_recording(&mut rig, 1);
    rig.events.push(KEY_DOWN);
    assert_eq!(next(&rig), KEY_DOWN);
    assert_eq!(stop_recording(&mut rig, 1).id, 1);
}

#[test]
fn a_blocked_paste_pasted_by_hand_and_given_up() {
    let mut rig = Rig::new();
    rig.inserter.next = FakePaste::Blocked(Reason::NotAllowed);
    rig.carry_out([Effect::Insert(1, Spoken::new("one"))]);
    expect(&rig, &[inserted(1, Inserted::Waiting(Reason::NotAllowed))]);
    rig.carry_out([Effect::Show(OverlayState::PressToPaste)]);
    rig.inserter.read_waiting();
    expect(
        &rig,
        &[
            inserted(1, Inserted::Read),
            inserted(1, Inserted::Pasted(OldClipboard::Restored)),
        ],
    );

    rig.carry_out([Effect::Insert(2, Spoken::new("two"))]);
    expect(&rig, &[inserted(2, Inserted::Waiting(Reason::NotAllowed))]);
    // A later text takes the earlier one along: one paste, and nothing is dropped.
    rig.carry_out([Effect::Insert(3, Spoken::new("three"))]);
    expect(
        &rig,
        &[
            inserted(2, Inserted::Waiting(Reason::NotAllowed)),
            inserted(3, Inserted::Waiting(Reason::NotAllowed)),
        ],
    );
    rig.inserter.give_up();
    expect(
        &rig,
        &[
            inserted(2, Inserted::OnClipboard(Reason::NotAllowed)),
            inserted(3, Inserted::OnClipboard(Reason::NotAllowed)),
        ],
    );
}

#[test]
fn a_text_is_not_pasted_from_insert_nor_under_a_held_key() {
    let mut rig = Rig::new();
    rig.inserter.insert(1, &Spoken::new("one"));
    expect(&rig, &[]);
    rig.hotkeys.press();
    expect(&rig, &[KEY_DOWN]);
    rig.carry_out([]);
    expect(&rig, &[inserted(1, Inserted::Waiting(Reason::KeysHeld))]);
}

#[test]
fn a_paste_whose_old_clipboard_was_not_kept() {
    let mut rig = Rig::new();
    rig.inserter.next = FakePaste::Reads(OldClipboard::NotKept);
    rig.carry_out([Effect::Insert(1, Spoken::new("one"))]);
    expect(
        &rig,
        &[
            inserted(1, Inserted::Read),
            inserted(1, Inserted::Pasted(OldClipboard::NotKept)),
        ],
    );
    rig.carry_out([Effect::Show(OverlayState::EarlierCopyReplaced)]);
}

#[test]
fn a_microphone_that_disappears_still_gives_what_it_caught() {
    let mut rig = Rig::new();
    start_recording(&mut rig, 1);
    rig.mic.lose(1, MicError::Disconnected);
    let audio = match next(&rig) {
        Event::MicLost(1, MicError::Disconnected, Some(audio)) => audio,
        other => panic!("{other:?}"),
    };
    rig.carry_out([
        Effect::ListenForCancel(false),
        Effect::Show(OverlayState::MicLost),
    ]);
    rig.recognizer.says(Lang::HINDI, "कल बात करेंगे।");
    assert!(!recognize(&mut rig, audio).expect("heard").is_empty());
    // Nothing else comes from that id.
    rig.carry_out([Effect::StopMic(1)]);
    expect(&rig, &[]);
}

#[test]
fn a_microphone_that_cannot_start() {
    let mut rig = Rig::new();
    rig.mic.fails = Some(MicError::Denied);
    rig.carry_out([Effect::StartMic(1)]);
    expect(&rig, &[Event::MicLost(1, MicError::Denied, None)]);
    rig.carry_out([Effect::Show(OverlayState::MicDenied)]);
}

#[test]
fn an_engine_error_does_not_hold_up_the_next_text() {
    let mut rig = Rig::new();
    start_recording(&mut rig, 1);
    let audio = stop_recording(&mut rig, 1);
    let error = AsrError::Engine("panic".into());
    rig.recognizer.reply(Err(error.clone()));
    assert_eq!(recognize(&mut rig, audio), Err(error));
    rig.carry_out([Effect::Show(OverlayState::Problem(Problem::Engine))]);

    rig.recognizer
        .reply(Ok(transcript(Lang::TELUGU, "రేపు మాట్లాడదాం.")));
    start_recording(&mut rig, 2);
    let audio = stop_recording(&mut rig, 2);
    let text = recognize(&mut rig, audio).expect("heard").text();
    rig.carry_out([Effect::Insert(2, text)]);
    assert_eq!(rig.events.take().len(), 2);
}

#[test]
fn silence_gives_a_transcript_without_words() {
    let mut rig = Rig::new();
    start_recording(&mut rig, 1);
    let audio = stop_recording(&mut rig, 1);
    let heard = recognize(&mut rig, audio).expect("silence is not an error");
    assert!(heard.is_empty());
    rig.carry_out([Effect::Show(OverlayState::NothingHeard)]);
}

#[test]
fn quitting_in_the_middle() {
    // While recording, with an earlier text still waiting on the clipboard.
    let mut rig = Rig::new();
    rig.inserter.next = FakePaste::Blocked(Reason::NotRead);
    rig.carry_out([Effect::Insert(1, Spoken::new("one"))]);
    expect(&rig, &[inserted(1, Inserted::Waiting(Reason::NotRead))]);
    start_recording(&mut rig, 2);
    rig.events.push(Event::Quit);
    assert_eq!(next(&rig), Event::Quit);
    rig.carry_out([
        Effect::CancelMic(2),
        Effect::ListenForCancel(false),
        Effect::Show(OverlayState::Hidden),
        Effect::FinishInserting,
    ]);
    expect(&rig, &[]);
    assert!(rig.inserter.finished);
    assert!(rig.mic.open.is_empty());
    assert!(!rig.hotkeys.listening_for_cancel);
}

#[test]
fn the_fakes_can_be_shared_with_a_speech_thread() {
    fn send_and_sync<T: Send + Sync>() {}
    send_and_sync::<Arc<dhvani_core::fakes::FakeRecognizer>>();
    send_and_sync::<EventSender>();
}
