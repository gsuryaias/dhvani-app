//! The setup window, as the app drives it: what opens it, what its buttons ask for and what it shows. The rig
//! and the helpers are `app_tests.rs`'s.

use dhvani_core::fakes::FakePaste;

use super::*;

#[test]
fn the_practice_box_takes_what_was_begun_in_it_and_nothing_else() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::CheckSetup));
    assert_eq!(
        rig.window.0.borrow().state.as_ref().map(|s| s.step),
        Some(SetupStep::FirstWords)
    );
    let practice = |rig: &Rig| {
        let window = rig.window.0.borrow();
        window.state.as_ref().and_then(|s| s.practice.clone())
    };
    // Begun in the box, and the user is elsewhere by the time the words are there.
    rig.dictate();
    rig.window.0.borrow_mut().front = false;
    rig.answer("hello");
    assert!(rig.inserted().is_empty(), "no paste");
    assert_eq!(practice(&rig).map(|text| text.char_count()), Some(6));

    // Begun elsewhere, and the window is in front by the time the words are there.
    rig.advance(10_000);
    rig.dictate();
    rig.window.0.borrow_mut().front = true;
    rig.answer("a much longer one");
    assert_eq!(rig.inserted().len(), 1, "it goes where it was meant to");
    assert_eq!(practice(&rig).map(|text| text.char_count()), Some(6));
}

#[test]
fn words_for_a_practice_box_that_was_closed_are_kept_and_not_typed() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.dictate();
    rig.send(Msg::Event(Event::Setup(SetupEvent::Closed)));
    rig.answer("hello");
    assert!(rig.inserted().is_empty(), "not into whatever is in front");
    assert_eq!(rig.inserter.0.borrow().copied.len(), 1);
    assert!(matches!(
        rig.overlay.0.borrow().current(),
        Some(OverlayState::PressToPaste)
    ));
    rig.advance(30_000);
    assert_eq!(rig.app.wake_at(), None, "idle again");
}

#[test]
fn the_setup_window_downloads_cancels_resumes_and_goes_on() {
    let mut rig = Rig::new(true);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Missing)));
    let state = rig
        .window
        .0
        .borrow()
        .state
        .clone()
        .expect("first run opens the window");
    assert_eq!(state.step, SetupStep::Languages);
    assert_eq!(state.download, SetupDownload::NotStarted);
    assert!(
        rig.app.status().0.contains("language"),
        "{}",
        rig.app.status().0
    );

    let event = |e: SetupEvent| Msg::Event(Event::Setup(e));
    rig.send(event(SetupEvent::Download));
    assert_eq!(rig.store.0.borrow().fetches.len(), 1);
    let file = catalog().files_for(&[Lang::ENGLISH]).expect("files")[2]
        .name
        .clone();
    rig.send(Msg::Fetched(
        1,
        report(&file, vec![Lang::ENGLISH], 40, DownloadStatus::Fetching),
    ));
    let download = rig
        .window
        .0
        .borrow()
        .state
        .as_ref()
        .map(|s| s.download.clone());
    assert!(
        matches!(download, Some(SetupDownload::Running { .. })),
        "{download:?}"
    );
    assert!(rig.app.status().0.contains('%'), "{}", rig.app.status().0);

    rig.send(event(SetupEvent::CancelDownload));
    assert_eq!(rig.store.0.borrow().cancels, 1);
    rig.send(event(SetupEvent::Download));
    assert_eq!(rig.store.0.borrow().fetches.len(), 2);
    // The cancelled one is still talking.
    rig.send(Msg::FetchEnded(1, None));
    let download = rig
        .window
        .0
        .borrow()
        .state
        .as_ref()
        .map(|s| s.download.clone());
    assert!(
        matches!(download, Some(SetupDownload::Running { .. })),
        "{download:?}"
    );

    let error = DownloadError::Network("could not connect".into());
    rig.send(Msg::FetchEnded(2, Some(error.clone())));
    let download = rig
        .window
        .0
        .borrow()
        .state
        .as_ref()
        .map(|s| s.download.clone());
    assert!(
        matches!(&download, Some(SetupDownload::Stopped { error: e, .. }) if *e == error),
        "{download:?}"
    );

    rig.send(event(SetupEvent::RetryDownload));
    assert_eq!(rig.store.0.borrow().fetches.len(), 3);
    for entry in catalog().files_for(&Lang::DEFAULTS).expect("files") {
        let languages = entry.languages.clone();
        rig.send(Msg::Fetched(
            3,
            report(&entry.name, languages, 100, DownloadStatus::Ready),
        ));
    }
    rig.send(Msg::FetchEnded(3, None));
    rig.loaded();
    rig.loaded();
    let state = rig.window.0.borrow().state.clone().expect("open");
    assert_eq!(state.download, SetupDownload::Finished);
    assert_eq!(state.step, SetupStep::FirstWords);
    assert!(state.languages.iter().filter(|l| l.ticked).all(|l| l.ready));

    rig.send(event(SetupEvent::Continue));
    rig.send(event(SetupEvent::Done));
    assert!(rig.window.0.borrow().state.is_none());
    rig.advance(5_000);
    assert_eq!(rig.app.wake_at(), None, "a closed window needs no looking");
}

#[test]
fn an_open_window_is_brought_up_to_date_when_it_comes_to_the_front_and_no_timer_runs() {
    let mut rig = Rig::ready();
    rig.permissions.0.borrow_mut().report.paste = Access::Denied;
    rig.send(Msg::Menu(Action::CheckSetup));
    let paste = |rig: &Rig| rig.window.0.borrow().state.as_ref().map(|s| s.paste);
    let state = rig.window.0.borrow().state.clone().expect("open");
    assert_eq!(state.step, SetupStep::Pasting);
    assert_eq!(paste(&rig), Some(Access::Denied));
    assert_eq!(rig.app.wake_at(), None, "nothing is polled");
    // Allowed in System Settings: nothing tells the app until its window is in front again.
    rig.permissions.0.borrow_mut().report.paste = Access::Allowed;
    rig.send(Msg::Look);
    assert_eq!(paste(&rig), Some(Access::Allowed));
    assert_eq!(rig.app.wake_at(), None);
}

#[test]
fn a_permission_button_asks_once_and_opens_the_settings_every_time() {
    let mut rig = Rig::ready();
    rig.permissions.0.borrow_mut().report.paste = Access::Denied;
    rig.send(Msg::Menu(Action::CheckSetup));
    for _ in 0..2 {
        rig.send(Msg::Event(Event::Setup(SetupEvent::OpenSettings(
            Permission::Paste,
        ))));
    }
    // macOS 27.3 shows nothing for asking, so the first click opens the page too.
    let fake = rig.permissions.0.borrow();
    assert_eq!(fake.asked.len(), 1);
    assert_eq!(
        *fake.opened.borrow(),
        vec![Permission::Paste, Permission::Paste]
    );
}

#[test]
fn while_quitting_no_window_opens_and_a_written_text_still_arrives() {
    let mut rig = Rig::ready();
    rig.dictate();
    rig.app.begin_quit(rig.now);
    rig.send(Msg::Menu(Action::CheckSetup));
    assert!(rig.window.0.borrow().state.is_none());
    rig.answer("still wanted");
    assert_eq!(rig.inserted().len(), 1);
}

#[test]
fn until_done_has_been_pressed_the_window_opens_at_the_first_step_left() {
    let start = |files_found: Vec<(String, FileState)>, microphone: Access| {
        let mut rig = Rig::new(true);
        rig.permissions.0.borrow_mut().report.microphone = microphone;
        rig.app.start(rig.now);
        rig.pump();
        rig.send(Msg::Checked(files_found));
        rig
    };
    let missing = start(files(FileState::Missing), Access::NotAsked);
    assert_eq!(window_state(&missing).step, SetupStep::Languages);
    let no_microphone = start(files(FileState::Ok), Access::NotAsked);
    assert_eq!(window_state(&no_microphone).step, SetupStep::Microphone);
    let mut all_but_done = start(files(FileState::Ok), Access::Allowed);
    assert_eq!(window_state(&all_but_done).step, SetupStep::Ready);

    // Closed half way: it comes back at the next start.
    all_but_done.send(setup(SetupEvent::Closed));
    assert!(SettingsFile::open(all_but_done.config.clone()).setup_due);
    all_but_done.send(setup(SetupEvent::Done));
    assert!(!SettingsFile::open(all_but_done.config.clone()).setup_due);
}

#[test]
fn a_window_closed_by_its_own_button_is_let_go() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::CheckSetup));
    assert!(rig.window.0.borrow().state.is_some());
    // The window says it was closed. Until it is told to close, it keeps its windows and their pictures.
    rig.send(Msg::Event(Event::Setup(SetupEvent::Closed)));
    assert!(rig.window.0.borrow().state.is_none());
}

#[test]
fn a_first_run_that_is_quit_at_once_opens_no_window() {
    let mut rig = Rig::new(true);
    rig.app.start(rig.now);
    rig.pump();
    rig.app.begin_quit(rig.now);
    rig.send(Msg::Checked(files(FileState::Missing)));
    assert!(rig.window.0.borrow().state.is_none());
}

#[test]
fn the_guide_opens_at_what_is_to_be_allowed() {
    let mut rig = Rig::ready();
    for (what, step) in [
        (Permission::Microphone, SetupStep::Microphone),
        (Permission::Paste, SetupStep::Pasting),
        (Permission::ReadClipboard, SetupStep::Clipboard),
    ] {
        rig.app.open_guide(what, true);
        assert_eq!(window_state(&rig).step, step, "{what:?}");
        assert!(rig.app.setup.adding, "{what:?}");
    }
    rig.app.open_guide(Permission::Paste, false);
    assert!(!rig.app.setup.adding);
}

#[test]
fn check_setup_goes_to_the_key_when_the_key_is_the_trouble() {
    let mut rig = Rig::ready();
    rig.permissions.0.borrow_mut().report.paste = Access::Denied;
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(rig.app.settings().hotkey));
    rig.send(Msg::Menu(Action::Key(
        "RightOption".parse().expect("a key"),
    )));
    rig.send(Msg::Menu(Action::CheckSetup));
    let state = window_state(&rig);
    assert_eq!(state.step, SetupStep::FirstWords);
    assert!(state.hotkey_error.is_some());
}

/// Every file of the first three languages arrives, and the download ends.
fn download_arrives(rig: &mut Rig, number: u64) {
    for entry in catalog().files_for(&Lang::DEFAULTS).expect("files") {
        let languages = entry.languages.clone();
        rig.send(Msg::Fetched(
            number,
            report(&entry.name, languages, 100, DownloadStatus::Ready),
        ));
    }
    rig.send(Msg::FetchEnded(number, None));
}

#[test]
fn a_download_that_ends_behind_a_closed_window_is_not_shown_as_running_later() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files(FileState::Missing)));
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.send(setup(SetupEvent::Download));
    rig.send(setup(SetupEvent::Closed));
    download_arrives(&mut rig, 1);
    speech_answers(&mut rig, &Lang::DEFAULTS);
    rig.send(Msg::Menu(Action::AddLanguage));
    let state = window_state(&rig);
    assert_eq!(state.download, SetupDownload::NotStarted);
    assert_eq!(state.step, SetupStep::Languages, "asked for, so shown");
}

#[test]
fn a_download_that_arrives_and_will_not_load_offers_to_try_again() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files(FileState::Missing)));
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.send(setup(SetupEvent::Download));
    download_arrives(&mut rig, 1);
    speech_answers(&mut rig, &[Lang::ENGLISH]);
    let state = window_state(&rig);
    assert!(
        matches!(state.download, SetupDownload::Stopped { .. }),
        "{:?}",
        state.download
    );
}

#[test]
fn words_that_arrive_after_the_window_has_left_the_box_are_kept_for_the_user() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.dictate();
    rig.send(setup(SetupEvent::Continue));
    rig.answer("hello");
    assert!(rig.inserted().is_empty(), "not into whatever is in front");
    assert_eq!(rig.inserter.0.borrow().copied.len(), 1);
    assert_eq!(window_state(&rig).practice, None);
    assert_eq!(pill(&rig), Some(OverlayState::PressToPaste));
}

/// A dictation that lists a language which is missing, and ends without a "done".
fn a_dictation_that_fails(rig: &mut Rig) {
    rig.dictate();
    let failed = Err(dhvani_core::AsrError::Engine("no".into()));
    let answer = SpeechEvent::Transcribed(last_sent(rig), failed);
    rig.send(Msg::Speech(answer));
    rig.advance(10_000);
}

#[test]
fn a_notice_no_done_showed_is_not_kept_for_the_next_dictation() {
    let mut rig = without_telugu();
    a_dictation_that_fails(&mut rig);
    // Telugu is on its way now, so there is nothing to say about it.
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.send(setup(SetupEvent::Download));
    let pack = pack_of(Lang::TELUGU);
    let part = report(&pack, vec![Lang::TELUGU], 10, DownloadStatus::Fetching);
    rig.send(Msg::Fetched(1, part));
    rig.send(setup(SetupEvent::Closed));
    rig.dictate();
    rig.answer("hello");
    assert!(
        matches!(pill(&rig), Some(OverlayState::Done { .. })),
        "{:?}",
        pill(&rig)
    );
}

// --- what a paste proves ------------------------------------------------------------------------------------

/// Ready to dictate, with the window open where it says what pasting is proved.
fn at_pasting() -> Rig {
    let mut rig = Rig::ready();
    rig.app.open_guide(Permission::Paste, false);
    rig
}

/// One dictation with `app` in front as its words are ready, which the paste then treats as `paste` says.
fn dictate_into(rig: &mut Rig, app: &str, paste: FakePaste) -> SessionId {
    rig.system.0.borrow_mut().front = Some(AppId(app.into()));
    rig.inserter.0.borrow_mut().next = paste;
    rig.advance(10_000);
    rig.dictate();
    rig.answer("hello");
    let inserter = rig.inserter.0.borrow();
    inserter.inserted.last().expect("handed over").0
}

fn outcomes(rig: &mut Rig, id: SessionId, said: &[Inserted]) {
    for outcome in said {
        rig.inserter.0.borrow_mut().outcome(id, outcome.clone());
        rig.pump();
    }
}

/// The apps a paste is said to have arrived in, and the one nothing was pasted into.
fn proof(rig: &Rig) -> (Vec<String>, Option<String>) {
    let state = window_state(rig);
    (state.paste_apps, state.missed_app)
}

fn told(apps: &[&str], missed: Option<&str>) -> (Vec<String>, Option<String>) {
    let apps = apps.iter().map(|&app| app.to_owned()).collect();
    (apps, missed.map(str::to_owned))
}

const ARRIVES: FakePaste = FakePaste::Reads(OldClipboard::Restored);

#[test]
fn an_outcome_counts_for_the_app_its_own_text_was_meant_for() {
    let mut rig = at_pasting();
    let first = dictate_into(&mut rig, "Notes", FakePaste::Silent);
    let second = dictate_into(&mut rig, "Mail", FakePaste::Silent);
    assert_ne!(first, second);
    // The first one's words come after the second has been handed over.
    let unread = Reason::NotRead;
    outcomes(
        &mut rig,
        first,
        &[Inserted::Waiting(unread), Inserted::OnClipboard(unread)],
    );
    let read = [Inserted::Read, Inserted::Pasted(OldClipboard::Restored)];
    outcomes(&mut rig, second, &read);
    assert_eq!(proof(&rig), told(&["Mail"], Some("Notes")));
    assert!(rig.app.meant.is_empty(), "both are settled");
}

#[test]
fn a_paste_that_is_read_at_once_proves_the_app() {
    let mut rig = at_pasting();
    dictate_into(&mut rig, "Notes", ARRIVES);
    assert_eq!(proof(&rig), told(&["Notes"], None));
    assert!(rig.app.meant.is_empty());
}

#[test]
fn a_paste_by_hand_proves_nothing() {
    for (reason, missed) in [(Reason::NotRead, Some("Notes")), (Reason::KeysHeld, None)] {
        let mut rig = at_pasting();
        dictate_into(&mut rig, "Notes", FakePaste::Blocked(reason));
        rig.inserter.0.borrow_mut().read_waiting();
        rig.pump();
        assert_eq!(proof(&rig), told(&[], missed), "{reason:?}");
        assert!(rig.app.meant.is_empty());
    }
}

#[test]
fn keys_that_nothing_read_say_the_app_missed_them() {
    let mut rig = at_pasting();
    dictate_into(&mut rig, "Notes", FakePaste::Blocked(Reason::NotRead));
    assert_eq!(proof(&rig), told(&[], Some("Notes")), "said at once");
    rig.inserter.0.borrow_mut().give_up();
    rig.pump();
    assert_eq!(proof(&rig), told(&[], Some("Notes")));
    assert!(rig.app.meant.is_empty());

    // Keys that had to wait for the person's own, and were then read by nothing either.
    let late = dictate_into(&mut rig, "Mail", FakePaste::Silent);
    outcomes(
        &mut rig,
        late,
        &[
            Inserted::Waiting(Reason::KeysHeld),
            Inserted::Waiting(Reason::NotRead),
        ],
    );
    assert_eq!(proof(&rig), told(&[], Some("Mail")));
}

#[test]
fn an_app_that_is_not_allowed_is_not_said_to_have_missed() {
    let mut rig = at_pasting();
    dictate_into(&mut rig, "Notes", FakePaste::Blocked(Reason::NotAllowed));
    rig.inserter.0.borrow_mut().give_up();
    rig.pump();
    assert_eq!(proof(&rig), told(&[], None));
    assert!(rig.app.meant.is_empty());
}

#[test]
fn the_next_paste_that_arrives_there_takes_the_miss_back() {
    let mut rig = at_pasting();
    dictate_into(&mut rig, "Notes", FakePaste::Blocked(Reason::NotRead));
    dictate_into(&mut rig, "Mail", ARRIVES);
    assert_eq!(
        proof(&rig),
        told(&["Mail"], Some("Notes")),
        "it arrived elsewhere"
    );
    dictate_into(&mut rig, "Notes", ARRIVES);
    assert_eq!(proof(&rig), told(&["Mail", "Notes"], None));
    assert!(rig.app.meant.is_empty());
}

#[test]
fn the_key_is_felt_from_a_press_until_it_is_changed() {
    let mut rig = Rig::ready();
    rig.app.open_setup(SetupStep::FirstWords, false);
    assert!(!window_state(&rig).key_felt);
    rig.press();
    assert!(window_state(&rig).key_felt, "said while it is held");
    rig.release();
    let other = Action::Key("Fn".parse().expect("a key"));
    // One that cannot be had leaves the old one in use.
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(rig.app.settings().hotkey));
    rig.send(Msg::Menu(other.clone()));
    assert!(window_state(&rig).key_felt);
    rig.hotkeys.0.borrow_mut().refuse = None;
    rig.send(Msg::Menu(other));
    assert!(!window_state(&rig).key_felt);
    rig.advance(10_000);
    rig.press();
    assert!(window_state(&rig).key_felt);
}

// --- the guide through the permissions -------------------------------------------------------------------------

/// A first run with nothing allowed yet and every file there: the window is open at the first step left.
fn first_run() -> Rig {
    let mut rig = Rig::new(true);
    rig.permissions.0.borrow_mut().report = PermissionReport::default();
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    rig.loaded();
    rig
}

fn allow(rig: &Rig, edit: impl FnOnce(&mut PermissionReport)) {
    edit(&mut rig.permissions.0.borrow_mut().report);
}

fn asked_and_opened(rig: &Rig) -> (Vec<Permission>, Vec<Permission>) {
    let fake = rig.permissions.0.borrow();
    let asked = fake.asked.iter().map(|(what, _)| *what).collect();
    (asked, fake.opened.borrow().clone())
}

/// The window's timer, two seconds on: long enough for the apps to be asked about again.
fn two_seconds_and_a_look(rig: &mut Rig) {
    rig.advance(2000);
    rig.send(setup(SetupEvent::Look));
}

#[test]
fn a_first_run_takes_each_step_only_when_told_to() {
    let mut rig = first_run();
    let state = window_state(&rig);
    assert_eq!(state.step, SetupStep::Microphone);
    assert_eq!(
        state.steps,
        vec![
            SetupStep::Languages,
            SetupStep::Microphone,
            SetupStep::FirstWords,
            SetupStep::Pasting,
            SetupStep::Clipboard,
        ]
    );
    assert_eq!(asked_and_opened(&rig), (vec![], vec![]), "no click yet");

    rig.send(setup(SetupEvent::OpenSettings(Permission::Microphone)));
    assert_eq!(
        asked_and_opened(&rig),
        (vec![Permission::Microphone], vec![])
    );
    // The answer is seen on the next look, and nothing moves on by itself.
    allow(&rig, |report| report.microphone = Access::Allowed);
    rig.send(setup(SetupEvent::Look));
    let state = window_state(&rig);
    assert_eq!(state.microphone, Access::Allowed);
    assert_eq!(state.step, SetupStep::Microphone);

    rig.send(setup(SetupEvent::Continue));
    assert_eq!(window_state(&rig).step, SetupStep::FirstWords);
    rig.send(setup(SetupEvent::Continue));
    assert_eq!(window_state(&rig).step, SetupStep::Pasting);
    rig.send(setup(SetupEvent::SkipPasting));
    assert_eq!(window_state(&rig).step, SetupStep::Clipboard);
    rig.send(setup(SetupEvent::Later));
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
    assert!(SettingsFile::open(rig.config.clone()).setup_due);
    rig.send(setup(SetupEvent::Done));
    assert!(rig.window.0.borrow().state.is_none());
    assert!(!SettingsFile::open(rig.config.clone()).setup_due);
}

#[test]
fn what_is_allowed_already_is_passed_over() {
    let mut rig = first_run();
    allow(&rig, |report| {
        report.microphone = Access::Allowed;
        report.paste = Access::Allowed;
        report.read_clipboard = Access::Allowed;
    });
    rig.send(setup(SetupEvent::Continue));
    assert_eq!(window_state(&rig).step, SetupStep::FirstWords);
    rig.send(setup(SetupEvent::Continue));
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
}

#[test]
fn without_a_microphone_there_is_nothing_to_practise_and_not_now_leaves_the_setup_unfinished() {
    let mut rig = first_run();
    allow(&rig, |report| {
        report.microphone = Access::Denied;
        report.paste = Access::Allowed;
        report.read_clipboard = Access::Allowed;
    });
    rig.send(setup(SetupEvent::Later));
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
    rig.send(setup(SetupEvent::Later));
    assert!(rig.window.0.borrow().state.is_none());
    assert!(SettingsFile::open(rig.config.clone()).setup_due);
    // Opened again, it is where it was left undone.
    rig.send(Msg::OpenedAgain);
    assert_eq!(window_state(&rig).step, SetupStep::Microphone);
}

#[test]
fn the_card_comes_with_the_click_and_follows_what_the_system_says() {
    let mut rig = Rig::ready();
    allow(&rig, |report| report.paste = Access::NotAsked);
    rig.app.open_guide(Permission::Paste, false);
    assert!(!window_state(&rig).card);
    assert_eq!(asked_and_opened(&rig), (vec![], vec![]), "no click yet");

    rig.send(setup(SetupEvent::OpenSettings(Permission::Paste)));
    assert!(window_state(&rig).card);
    assert_eq!(
        asked_and_opened(&rig),
        (vec![Permission::Paste], vec![Permission::Paste])
    );
    rig.send(setup(SetupEvent::Look));
    let state = window_state(&rig);
    assert_eq!((state.paste, state.listed_apps), (Access::NotAsked, vec![]));

    // Looked at again a second later: the apps are not asked about that often.
    rig.system.0.borrow_mut().allowed = vec!["Notes".into()];
    rig.advance(1000);
    rig.send(setup(SetupEvent::Look));
    assert_eq!(window_state(&rig).listed_apps, Vec::<String>::new());
    rig.advance(1000);
    rig.send(setup(SetupEvent::Look));
    let state = window_state(&rig);
    assert_eq!(state.listed_apps, vec!["Notes".to_owned()]);
    assert!(state.paste_apps.is_empty(), "an answer is not a paste");
    assert!(state.card, "nothing moves on by itself");

    allow(&rig, |report| report.paste = Access::Allowed);
    two_seconds_and_a_look(&mut rig);
    let state = window_state(&rig);
    assert_eq!(state.paste, Access::Allowed);
    assert!(state.paste_apps.is_empty(), "an answer is not a paste");

    rig.send(setup(SetupEvent::Continue));
    let state = window_state(&rig);
    assert_eq!((state.step, state.card), (SetupStep::Ready, false));
}

#[test]
fn apps_are_asked_about_only_on_the_steps_that_name_them() {
    let mut rig = first_run();
    rig.system.0.borrow_mut().allowed = vec!["Notes".into()];
    two_seconds_and_a_look(&mut rig);
    assert_eq!(window_state(&rig).listed_apps, Vec::<String>::new());
}

#[test]
fn the_last_page_names_the_apps_as_they_are_now() {
    let mut rig = Rig::ready();
    rig.system.0.borrow_mut().allowed = vec!["Notes".into(), "Mail".into()];
    rig.send(Msg::OpenedAgain);
    two_seconds_and_a_look(&mut rig);
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
    assert_eq!(window_state(&rig).listed_apps, ["Notes", "Mail"]);
    rig.system.0.borrow_mut().allowed = vec!["Mail".into()];
    two_seconds_and_a_look(&mut rig);
    assert_eq!(window_state(&rig).listed_apps, ["Mail"]);
}

#[test]
fn more_apps_are_added_from_the_last_page_and_done_leads_back() {
    let mut rig = Rig::ready();
    rig.send(Msg::OpenedAgain);
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
    rig.send(setup(SetupEvent::OpenSettings(Permission::Paste)));
    let state = window_state(&rig);
    assert_eq!(
        (state.step, state.card, state.adding),
        (SetupStep::Pasting, true, true)
    );
    assert_eq!(asked_and_opened(&rig), (vec![], vec![Permission::Paste]));
    rig.send(setup(SetupEvent::Done));
    let state = window_state(&rig);
    assert_eq!((state.step, state.card), (SetupStep::Ready, false));
    rig.send(setup(SetupEvent::Done));
    assert!(rig.window.0.borrow().state.is_none());
}

#[test]
fn a_card_opened_to_add_an_app_closes_with_done_and_finishes_nothing() {
    let mut rig = first_run();
    rig.app.open_guide(Permission::Paste, true);
    let state = window_state(&rig);
    assert_eq!(
        (state.step, state.card, state.adding),
        (SetupStep::Pasting, true, true)
    );
    assert_eq!(asked_and_opened(&rig), (vec![], vec![Permission::Paste]));
    rig.send(setup(SetupEvent::Done));
    assert!(rig.window.0.borrow().state.is_none());
    assert!(SettingsFile::open(rig.config.clone()).setup_due);
}

#[test]
fn a_closed_card_leaves_nothing_behind() {
    let mut rig = Rig::ready();
    rig.system.0.borrow_mut().allowed = vec!["Notes".into()];
    rig.app.open_guide(Permission::Paste, true);
    rig.send(setup(SetupEvent::Look));
    assert_eq!(window_state(&rig).listed_apps.len(), 1);
    rig.send(setup(SetupEvent::Closed));
    rig.window.0.borrow_mut().close();
    rig.app.open_guide(Permission::Paste, false);
    let state = window_state(&rig);
    assert_eq!(
        (state.card, state.adding, state.listed_apps.len()),
        (false, false, 0)
    );
}

#[test]
fn a_single_key_asks_for_nothing() {
    let mut rig = Rig::ready();
    rig.app.open_setup(SetupStep::FirstWords, false);
    let state = window_state(&rig);
    assert_eq!(state.step, SetupStep::FirstWords);
    assert_eq!(asked_and_opened(&rig), (vec![], vec![]));
    rig.press();
    assert!(window_state(&rig).key_felt);
    rig.release();
}

#[test]
fn the_login_box_shows_what_the_system_took() {
    let mut rig = Rig::ready();
    rig.send(Msg::OpenedAgain);
    assert_eq!(window_state(&rig).login, Some(false));
    rig.send(setup(SetupEvent::OpenAtLogin(true)));
    assert_eq!(window_state(&rig).login, Some(true));
    assert!(rig.app.settings().launch_at_login);
    rig.system.0.borrow_mut().login_fails = true;
    rig.send(setup(SetupEvent::OpenAtLogin(false)));
    assert_eq!(window_state(&rig).login, Some(true));
    assert!(rig.app.settings().launch_at_login);
}

/// Permissions where pasting into the apps named is off, while others stay allowed.
struct NotInto {
    report: Shared<FakePermissions>,
    off: std::rc::Rc<std::cell::RefCell<Vec<AppId>>>,
}

impl dhvani_core::Permissions for NotInto {
    fn check(&self, target: Option<&AppId>) -> PermissionReport {
        let mut report = self.report.check(target);
        if target.is_some_and(|app| self.off.borrow().contains(app)) {
            report.paste = Access::NotAsked;
        }
        report
    }

    fn ask(&mut self, what: Permission, target: Option<&AppId>) {
        self.report.ask(what, target);
    }

    fn open_settings(&self, what: Permission) {
        self.report.open_settings(what);
    }
}

#[test]
fn a_refused_or_missed_paste_takes_back_what_an_earlier_one_proved() {
    for outcome in [
        Inserted::Waiting(Reason::NotRead),
        Inserted::Waiting(Reason::NotAllowed),
        Inserted::OnClipboard(Reason::NotAllowed),
        Inserted::OnClipboard(Reason::NotRead),
    ] {
        let mut rig = at_pasting();
        dictate_into(&mut rig, "Notes", ARRIVES);
        dictate_into(&mut rig, "Mail", ARRIVES);
        assert_eq!(proof(&rig).0, told(&["Notes", "Mail"], None).0);
        let next = dictate_into(&mut rig, "Notes", FakePaste::Silent);
        outcomes(&mut rig, next, std::slice::from_ref(&outcome));
        assert_eq!(proof(&rig).0, told(&["Mail"], None).0, "{outcome:?}");
        // The next paste that arrives proves it anew.
        dictate_into(&mut rig, "Notes", ARRIVES);
        assert_eq!(
            proof(&rig).0,
            told(&["Mail", "Notes"], None).0,
            "{outcome:?}"
        );
    }
}

#[test]
fn a_paste_that_waited_for_the_keys_takes_nothing_back() {
    let mut rig = at_pasting();
    dictate_into(&mut rig, "Notes", ARRIVES);
    let next = dictate_into(&mut rig, "Notes", FakePaste::Silent);
    outcomes(&mut rig, next, &[Inserted::Waiting(Reason::KeysHeld)]);
    assert_eq!(proof(&rig), told(&["Notes"], None));
}

#[test]
fn an_app_that_macos_no_longer_allows_is_no_longer_said_to_be_typed_into() {
    let mut rig = at_pasting();
    let off = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    rig.app.parts.permissions = Box::new(NotInto {
        report: rig.permissions.clone(),
        off: off.clone(),
    });
    dictate_into(&mut rig, "Notes", ARRIVES);
    dictate_into(&mut rig, "Mail", ARRIVES);
    off.borrow_mut().push(AppId("Notes".into()));
    rig.send(setup(SetupEvent::Look));
    assert_eq!(proof(&rig), told(&["Mail"], None));
    // Allowed again, that is still no paste.
    off.borrow_mut().clear();
    two_seconds_and_a_look(&mut rig);
    assert_eq!(proof(&rig), told(&["Mail"], None));
}

#[test]
fn the_settings_window_stops_saying_pasted_into_an_app_that_was_taken_away() {
    let mut rig = Rig::ready();
    let off = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    rig.app.parts.permissions = Box::new(NotInto {
        report: rig.permissions.clone(),
        off: off.clone(),
    });
    dictate_into(&mut rig, "Notes", ARRIVES);
    dictate_into(&mut rig, "Mail", ARRIVES);
    rig.send(Msg::Menu(Action::Settings));
    let pasting = |rig: &Rig| body(&shown(rig).rows, "Pasting").to_owned();
    let said = pasting(&rig);
    assert!(said.starts_with("Pasted into Notes and Mail."), "{said}");
    // One app taken away, and macOS still allows the others. The window's own look, two seconds on, sees it.
    off.borrow_mut().push(AppId("Notes".into()));
    rig.advance(2_100);
    let said = pasting(&rig);
    assert!(said.starts_with("Pasted into Mail."), "{said}");
    assert!(!said.contains("Notes"), "{said}");
}

#[test]
fn what_was_proven_is_asked_about_again_when_the_window_opens() {
    let mut rig = at_pasting();
    dictate_into(&mut rig, "Notes", ARRIVES);
    rig.send(setup(SetupEvent::Closed));
    allow(&rig, |report| report.paste = Access::NotAsked);
    rig.send(Msg::OpenedAgain);
    assert_eq!(proof(&rig), told(&[], None));
}

#[test]
fn the_window_is_given_the_key_that_works_with_what_was_refused() {
    let usual = KeySpec::default();
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    for refusal in [
        HotkeyError::Taken(other),
        HotkeyError::Unsupported(other),
        HotkeyError::Failed("no".into()),
    ] {
        let mut rig = Rig::ready();
        rig.hotkeys.0.borrow_mut().refuse = Some(refusal.clone());
        rig.send(Msg::Menu(Action::Key(other)));
        rig.send(Msg::OpenedAgain);
        let state = window_state(&rig);
        assert_eq!(state.hotkey, usual, "{refusal:?}");
        assert_eq!(
            state.hotkey_error,
            Some(match refusal {
                HotkeyError::Failed(_) => HotkeyError::Failed(String::new()),
                named => named,
            })
        );
    }
}

#[test]
fn a_key_from_the_file_that_is_refused_leaves_the_working_one_shown() {
    let mut rig = Rig::ready();
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    let text = std::fs::read_to_string(&rig.config).expect("there");
    let from = format!("hotkey = \"{}\"", KeySpec::default());
    assert!(text.contains(&from), "{text}");
    let to = format!("hotkey = \"{other}\"");
    std::fs::write(&rig.config, text.replace(&from, &to)).expect("written");
    rig.send(Msg::OpenedAgain);
    assert_eq!(rig.app.settings().hotkey, other);
    let state = window_state(&rig);
    assert_eq!(state.hotkey, KeySpec::default());
    assert_eq!(state.hotkey_error, Some(HotkeyError::Taken(other)));
}

#[test]
fn a_key_that_never_was_bound_is_not_said_to_work() {
    let mut rig = Rig::new(false);
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(KeySpec::default()));
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    rig.loaded();
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    rig.send(Msg::Menu(Action::Key(other)));
    rig.send(Msg::Menu(Action::CheckSetup));
    let state = window_state(&rig);
    assert_eq!(state.hotkey, KeySpec::default());
    assert_eq!(
        state.hotkey_error,
        Some(HotkeyError::Failed("not bound".into()))
    );
}

// --- the settings window and the setup window ----------------------------------------------------------------

/// Which of the two windows is up: (the setup window or its card, the settings window).
fn up(rig: &Rig) -> (bool, bool) {
    (
        rig.window.0.borrow().state.is_some(),
        rig.settings.0.borrow().shown,
    )
}

/// "Add Apps…": the card beside the page, with the page opened.
const ADD_APPS: SettingsClick = SettingsClick::ShowMeHow {
    what: Permission::Paste,
    adding: true,
};

#[test]
fn add_apps_leads_to_the_card_and_done_leads_back() {
    let mut rig = with_settings();
    click(&mut rig, ADD_APPS);
    assert_eq!(up(&rig), (true, false), "one window");
    let state = window_state(&rig);
    assert_eq!(
        (state.step, state.adding, state.card),
        (SetupStep::Pasting, true, true)
    );
    assert_eq!(
        *rig.permissions.0.borrow().opened.borrow(),
        vec![Permission::Paste]
    );
    rig.send(setup(SetupEvent::Done));
    assert_eq!(up(&rig), (false, true));
}

#[test]
fn each_way_from_the_settings_to_the_setup_window_leads_back_when_it_is_closed() {
    let show = |what| SettingsClick::ShowMeHow {
        what,
        adding: false,
    };
    for (control, step) in [
        (show(Permission::Paste), SetupStep::Pasting),
        (show(Permission::Microphone), SetupStep::Microphone),
        (SettingsClick::AddLanguage, SetupStep::Languages),
        (SettingsClick::Download, SetupStep::Languages),
        (ADD_APPS, SetupStep::Pasting),
    ] {
        let mut rig = with_settings();
        click(&mut rig, control.clone());
        assert_eq!(up(&rig), (true, false), "{control:?}");
        assert_eq!(window_state(&rig).step, step, "{control:?}");
        rig.send(setup(SetupEvent::Closed));
        assert_eq!(up(&rig), (false, true), "{control:?}");
    }
    // A setup window that was not opened from the settings leaves nothing behind.
    let mut rig = Rig::ready();
    rig.app.open_guide(Permission::Paste, true);
    rig.send(setup(SetupEvent::Closed));
    assert_eq!(up(&rig), (false, false));
}

#[test]
fn quitting_half_way_through_the_guide_leaves_nothing_open() {
    let mut rig = with_settings();
    click(&mut rig, ADD_APPS);
    // With a dictation still being written the program stays for a while: the card goes at once all the same.
    rig.dictate();
    rig.send(Msg::Menu(Action::Quit));
    assert!(!rig.app.finished(), "the dictation is still being written");
    assert_eq!(up(&rig), (false, false));
    // What the window still says, or a second copy, brings nothing back.
    rig.send(setup(SetupEvent::Closed));
    rig.send(setup(SetupEvent::Done));
    rig.send(Msg::OpenedAgain);
    assert_eq!(up(&rig), (false, false));
    rig.answer("hello");
    rig.advance(20_000);
    assert!(rig.app.finished());
    assert_eq!(up(&rig), (false, false));
}

#[test]
fn the_settings_and_the_setup_window_are_never_both_up() {
    // The settings asked for while the guide, or its card, is up: the guide goes, and owes no way back.
    let mut rig = with_settings();
    click(&mut rig, ADD_APPS);
    rig.send(Msg::Menu(Action::Settings));
    assert_eq!(up(&rig), (false, true));
    click(&mut rig, SettingsClick::Closed);
    assert_eq!(up(&rig), (false, false));

    // Setup unfinished, the settings asked for from the menu, then Dhvani opened again.
    let mut rig = Rig::new(true);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    assert_eq!(up(&rig), (true, false));
    rig.send(Msg::Menu(Action::Settings));
    assert_eq!(up(&rig), (false, true));
    rig.send(Msg::OpenedAgain);
    assert_eq!(up(&rig), (true, false));
    rig.send(setup(SetupEvent::Closed));
    assert_eq!(up(&rig), (false, false), "it was not opened from there");

    // Asked for before the files have been looked at: the window that was due does not take its place afterwards.
    let mut rig = Rig::new(true);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Menu(Action::Settings));
    rig.send(Msg::Checked(files(FileState::Ok)));
    assert_eq!(up(&rig), (false, true));
}

#[test]
fn a_start_at_login_keeps_an_unfinished_setup_away_and_the_icon_says_so() {
    let mut rig = Rig::new(true);
    rig.system.0.borrow_mut().at_login = Some(true);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Microphones(vec![built_in_mic("Built-in")]));
    rig.send(Msg::Checked(files(FileState::Ok)));
    rig.loaded();
    assert_eq!(up(&rig), (false, false));
    assert_eq!(rig.app.icon(), IconState::Attention);
    assert_eq!(rig.app.status(), (say::SETUP_WAITS.to_owned(), true));
    // Opened by hand, it comes up where the setup was left, and the icon is at ease.
    rig.send(Msg::OpenedAgain);
    assert_eq!(up(&rig), (true, false));
    assert_eq!(rig.app.icon(), IconState::Ready);
    // Closed unfinished, it says no more than at any other time.
    rig.send(setup(SetupEvent::Closed));
    assert_eq!(rig.app.icon(), IconState::Ready);
}

#[test]
fn nothing_but_the_felt_key_changes_in_the_setup_window_while_the_key_is_held() {
    // The window is painted again only when what it shows changes, and the first painting of a change can take
    // longer than a frame. That the felt key is not drawn on this page is a test of the platform's.
    let mut rig = first_run();
    allow(&rig, |report| report.microphone = Access::Allowed);
    rig.send(setup(SetupEvent::Look));
    rig.send(setup(SetupEvent::Continue));
    let before = window_state(&rig);
    assert_eq!(before.step, SetupStep::FirstWords);
    rig.press();
    for _ in 0..5 {
        rig.advance(1000);
        rig.send(setup(SetupEvent::Look));
        let now = window_state(&rig);
        assert_eq!(
            SetupState {
                key_felt: before.key_felt,
                ..now
            },
            before
        );
    }
    rig.release();
    rig.answer("hello");
    // The words change it, once they are there.
    assert!(window_state(&rig).practice.is_some());
}

#[test]
fn a_key_refused_in_the_setup_window_is_not_said_once_the_window_is_gone() {
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    for leave in [SetupEvent::Closed, SetupEvent::Later, SetupEvent::Done] {
        let mut rig = Rig::ready();
        rig.send(Msg::OpenedAgain);
        let at_ease = rig.app.status();
        rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
        rig.send(setup(SetupEvent::UseHotkey(other)));
        assert_eq!(
            window_state(&rig).hotkey_error,
            Some(HotkeyError::Taken(other))
        );
        assert_ne!(rig.app.status(), at_ease);
        rig.send(setup(leave));
        assert!(rig.window.0.borrow().state.is_none(), "{leave:?}");
        assert_eq!(rig.app.status(), at_ease, "{leave:?}");
        assert_eq!(rig.app.icon(), IconState::Ready, "{leave:?}");
    }
}

#[test]
fn a_key_refused_in_the_settings_does_not_send_the_setup_back_to_the_key() {
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    let mut rig = with_settings();
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    click(&mut rig, SettingsClick::Key(other));
    rig.send(Msg::OpenedAgain);
    let state = window_state(&rig);
    assert_eq!(state.step, SetupStep::Ready, "the key in use works");
    assert_eq!(state.hotkey_error, None);
}

// --- the menu, the settings window and the guide say the same --------------------------------------------------

/// What the languages can be in. All but the first two and the last keep the words from being written.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tongues {
    Loaded,
    OneBroken,
    OneMissing,
    AllBroken,
    NoneThere,
    Loading,
    Coming,
    Stopped,
}

#[cfg(target_os = "macos")]
impl Tongues {
    const ALL: [Tongues; 8] = [
        Tongues::Loaded,
        Tongues::OneBroken,
        Tongues::OneMissing,
        Tongues::AllBroken,
        Tongues::NoneThere,
        Tongues::Loading,
        Tongues::Coming,
        Tongues::Stopped,
    ];

    fn rig(self) -> Rig {
        let answers = |rig: &mut Rig, languages: &[Lang]| {
            rig.send(Msg::Speech(SpeechEvent::Loaded {
                languages: languages.to_vec(),
                error: None,
            }));
        };
        let two = [Lang::ENGLISH, Lang::TELUGU];
        match self {
            Tongues::Loaded => Rig::ready(),
            Tongues::OneBroken => {
                let mut rig = Rig::started();
                answers(&mut rig, &two);
                rig
            }
            Tongues::OneMissing => {
                let mut rig = Rig::looking();
                rig.send(Msg::Checked(files_without(&[Lang::HINDI])));
                answers(&mut rig, &two);
                rig
            }
            Tongues::AllBroken => {
                let mut rig = Rig::started();
                answers(&mut rig, &[]);
                rig
            }
            Tongues::NoneThere => {
                let mut rig = Rig::looking();
                rig.send(Msg::Checked(files(FileState::Missing)));
                rig
            }
            Tongues::Loading => Rig::started(),
            Tongues::Coming | Tongues::Stopped => {
                let mut rig = Rig::looking();
                rig.send(Msg::Checked(files(FileState::Missing)));
                rig.send(Msg::Menu(Action::CheckSetup));
                rig.send(setup(SetupEvent::Download));
                if self == Tongues::Stopped {
                    let error = DownloadError::Network("could not connect".into());
                    rig.send(Msg::Fetched(
                        1,
                        report(
                            &pack_of(Lang::ENGLISH),
                            vec![Lang::ENGLISH],
                            0,
                            DownloadStatus::Stopped(error.clone()),
                        ),
                    ));
                    rig.send(Msg::FetchEnded(1, Some(error)));
                }
                rig.send(setup(SetupEvent::Closed));
                rig
            }
        }
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Keys {
    Works,
    RefusedAtStart,
    /// Another one was picked and could not be had: the old one stayed.
    PickRefused,
    Button,
}

#[cfg(target_os = "macos")]
impl Keys {
    const ALL: [Keys; 4] = [
        Keys::Works,
        Keys::RefusedAtStart,
        Keys::PickRefused,
        Keys::Button,
    ];

    fn set(self, rig: &mut Rig) {
        let button: KeySpec = "RightOption".parse().expect("a key");
        match self {
            Keys::Works => {}
            Keys::RefusedAtStart => {
                let own = rig.app.settings().hotkey;
                rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(own));
                rig.app.bound = None;
                rig.app.bind_own(own);
            }
            Keys::PickRefused => {
                let other: KeySpec = "Control+Shift+Space".parse().expect("keys");
                rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
                rig.send(Msg::Menu(Action::Key(other)));
            }
            Keys::Button => {
                rig.send(Msg::Menu(Action::Key(button)));
            }
        }
    }
}

/// One moment, as each of the three puts it.
#[cfg(target_os = "macos")]
struct Said {
    menu: String,
    /// The menu's line asks for the person, and the icon with it.
    asks: bool,
    settings: SettingsState,
    last: Vec<String>,
    first_words: Vec<String>,
    microphone: Vec<String>,
    card: Vec<String>,
}

#[cfg(target_os = "macos")]
fn said(rig: &mut Rig) -> Said {
    let (menu, asks) = rig.app.status();
    let settings = rig.app.settings_state();
    let way = rig.app.in_the_way();
    let mut page = |step: SetupStep, card: bool| {
        rig.app.setup.step = step;
        rig.app.setup.card = card;
        dhvani_platform::mac::setup::page_texts(&rig.app.setup_state(), &way)
    };
    Said {
        menu,
        asks,
        settings,
        last: page(SetupStep::Ready, false),
        first_words: page(SetupStep::FirstWords, false),
        microphone: page(SetupStep::Microphone, false),
        card: page(SetupStep::Pasting, true),
    }
}

/// Whether this line of the menu is about what this card of the settings window is about.
#[cfg(target_os = "macos")]
fn names(menu: &str, card: &Notice) -> bool {
    let of_the_key = [
        "Another app uses",
        "cannot use",
        "That key",
        "The key could not",
    ];
    match (card.title.as_str(), card.body.as_str()) {
        (say::KEY, _) => of_the_key.iter().any(|part| menu.contains(part)),
        (say::MICROPHONE, say::MIC_NOT_ASKED) => menu == say::mic_not_asked(true),
        (say::MICROPHONE, say::MIC_REFUSED) => menu == say::mic_denied(true),
        (say::MICROPHONE, why) => menu == why,
        (say::PASTING_TITLE, _) => menu == say::paste_missed("Notes", true),
        _ => menu.contains("download") || menu.contains("has no files"),
    }
}

/// What must hold between them, whatever the facts are. Every breach is returned.
#[cfg(target_os = "macos")]
fn contradictions(said: &Said) -> Vec<String> {
    let mut breaches = Vec::new();
    let mut must = |holds: bool, what: &str| {
        if !holds {
            breaches.push(what.to_owned());
        }
    };
    let has = |page: &[String], part: &str| page.iter().any(|t| t.contains(part));
    let settings = &said.settings;
    let talk = settings.sentence.is_some();
    let card = |title: &str| settings.cards.iter().find(|c| c.title == title);
    // The cards that keep talking, or part of it, from being had: every one but those of pasting and the key.
    let in_the_way: Vec<_> = settings
        .cards
        .iter()
        .filter(|c| c.title != say::PASTING_TITLE && c.title != say::KEY)
        .collect();
    // Also ready, the menu says, where another key was picked and the old one stayed, and where only a paste was
    // missed: talking is to be had in both.
    let menu_ready = said.menu.starts_with("Ready")
        || said.menu.contains("Still using")
        || said.menu == say::paste_missed("Notes", true);

    // The menu asks for the person exactly when the settings window does, and names first what it names first.
    must(
        !said.menu.starts_with("Ready") || settings.needs == 0,
        "the menu says Ready over a card of the settings window",
    );
    must(
        said.asks == (settings.needs > 0),
        "one of the menu and the settings window asks for the person, and the other does not",
    );
    if let Some(first) = settings.cards.first() {
        must(
            names(&said.menu, first),
            &format!(
                "the settings window names {:?} first and the menu says {:?}",
                first.body, said.menu
            ),
        );
    }

    let ready = has(&said.last, "You are ready");
    if ready {
        must(
            talk,
            "the guide is ready and the settings window says no talking",
        );
        must(menu_ready, "the guide is ready and the menu says otherwise");
        must(
            in_the_way.is_empty(),
            "the guide is ready over a card of the settings window",
        );
        if card(say::KEY).is_some() {
            must(
                has(&said.last, "⌃⇧Space"),
                "the guide is ready and keeps back the refused key",
            );
        }
    } else {
        let all_well = menu_ready && talk && in_the_way.is_empty();
        must(
            !all_well,
            "all is well and the guide's last page is not ready",
        );
    }
    // The settings window's words for the microphone and the languages are on the last page.
    for notice in &in_the_way {
        let mic_permission = notice.body == say::MIC_REFUSED || notice.body == say::MIC_NOT_ASKED;
        if !mic_permission {
            must(
                has(&said.last, &notice.body),
                &format!("not on the last page: {}", notice.body),
            );
        }
    }
    if said.menu == say::NO_MICROPHONE || said.menu == say::LID_SHUT {
        must(
            has(&said.last, &said.menu),
            "the menu's microphone line is not on the last page",
        );
    }
    if card(say::MICROPHONE).is_some() {
        must(
            !has(&said.microphone, "Dhvani can hear you."),
            "the microphone page says it hears",
        );
    }
    // Nobody is asked to speak while the settings window has no talking to offer.
    if !talk {
        for (name, page) in [
            ("last page", &said.last),
            ("first words", &said.first_words),
            ("card", &said.card),
        ] {
            for words in [
                "say a word",
                "Try: ",
                "speak, and let go",
                "speak, let go",
                "You can still talk",
            ] {
                must(
                    !has(page, words),
                    &format!("the {name} asks to speak: {words:?}"),
                );
            }
        }
    }
    // Pasting: ticked only where the settings window does not say that the person pastes.
    let by_hand = settings
        .rows
        .iter()
        .chain(&settings.cards)
        .any(|n| n.body == say::PRESS_TO_PASTE);
    if by_hand {
        for page in [&said.last, &said.card] {
            for words in ["Pasted into", "as allowed", "It types for you"] {
                must(
                    !has(page, words),
                    &format!("typing is claimed where ⌘V is said: {words:?}"),
                );
            }
        }
    }
    // A paste that did not arrive is said on the last page where the settings window has its card for it.
    let missed = settings
        .cards
        .iter()
        .any(|c| c.body.starts_with("Nothing was pasted into Notes"));
    if missed && ready {
        must(
            has(&said.last, "Nothing was pasted into Notes"),
            "the settings window says a paste was missed and the guide does not",
        );
    }
    breaches
}

/// What has become of pastes, and which apps macOS names.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pastes {
    None,
    Arrived,
    Missed,
    Listed,
}

#[cfg(target_os = "macos")]
impl Pastes {
    const ALL: [Pastes; 4] = [
        Pastes::None,
        Pastes::Arrived,
        Pastes::Missed,
        Pastes::Listed,
    ];

    fn set(self, rig: &mut Rig) {
        let names = |on: bool| {
            if on {
                vec!["Notes".to_owned()]
            } else {
                Vec::new()
            }
        };
        rig.app.paste_apps = names(self == Pastes::Arrived);
        rig.app.missed =
            (self == Pastes::Missed).then(|| (AppId("notes".into()), "Notes".to_owned()));
        rig.app.setup.listed = names(self == Pastes::Listed);
        rig.app.allowed = names(self == Pastes::Listed);
    }
}

/// Every fact that can stand in the way, each in every state with every other.
#[cfg(target_os = "macos")]
#[test]
fn the_menu_the_settings_window_and_the_guide_never_contradict_each_other() {
    let mut shut = built_in_mic("Built-in");
    shut.transport = dhvani_audio::Transport::LidClosed;
    let microphones = [vec![built_in_mic("Built-in")], Vec::new(), vec![shut]];
    let asked = [Access::Allowed, Access::NotAsked, Access::Denied];
    let (mut seen, mut ready, mut breaches) = (0, 0, Vec::new());
    for tongues in Tongues::ALL {
        for keys in Keys::ALL {
            let mut rig = tongues.rig();
            keys.set(&mut rig);
            rig.app.open_guide(Permission::Paste, false);
            for microphone in asked {
                for (there, list) in microphones.iter().enumerate() {
                    for paste in [Access::Allowed, Access::NotAsked] {
                        // The clipboard changes nothing that is said here, so it is turned once.
                        let cases = Pastes::ALL
                            .map(|pastes| (pastes, Access::Allowed))
                            .into_iter()
                            .chain([(Pastes::None, Access::Denied)]);
                        for (pastes, clipboard) in cases {
                            allow(&rig, |report| {
                                report.microphone = microphone;
                                report.paste = paste;
                                report.read_clipboard = clipboard;
                            });
                            rig.send(Msg::Microphones(list.clone()));
                            rig.send(Msg::Look);
                            pastes.set(&mut rig);
                            let now = said(&mut rig);
                            seen += 1;
                            ready += usize::from(now.last.iter().any(|t| t == "You are ready"));
                            for breach in contradictions(&now) {
                                breaches.push(format!(
                                    "{tongues:?} {keys:?} mic {microphone:?}/{there} paste {paste:?} {pastes:?} clipboard {clipboard:?}: {breach}"
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        breaches.is_empty(),
        "{} of them:\n{}",
        breaches.len(),
        breaches[..breaches.len().min(25)].join("\n")
    );
    assert_eq!(seen, 8 * 4 * 3 * 3 * 2 * 5);
    // Loaded, a microphone that is there and allowed, and a key that works (the usual one, the old one after a
    // refused pick, or a button): the guide is ready in those, whatever became of pastes, and nowhere else.
    assert_eq!(ready, 3 * 2 * 5, "how often the guide says ready");
}

/// The guide on its last page, as the window has been told it.
fn at_the_last_page(mut rig: Rig) -> Rig {
    rig.app.open_guide(Permission::Paste, false);
    rig.app.setup.step = SetupStep::Ready;
    rig.app.setup.card = false;
    rig.send(Msg::Look);
    rig
}

fn way(rig: &Rig) -> InTheWay {
    rig.told.0.borrow().clone()
}

#[test]
fn a_microphone_that_goes_and_comes_back_is_said_while_the_guide_is_up() {
    let mut rig = first_run();
    allow(&rig, |report| report.microphone = Access::Allowed);
    rig.send(Msg::Microphones(vec![built_in_mic("Built-in")]));
    rig = at_the_last_page(rig);
    assert_eq!(way(&rig), InTheWay::default());

    // Nothing but the list changes: the window is told all the same.
    rig.send(Msg::Microphones(Vec::new()));
    assert_eq!(way(&rig).microphone.as_deref(), Some(say::NO_MICROPHONE));
    let mut shut = built_in_mic("Built-in");
    shut.transport = dhvani_audio::Transport::LidClosed;
    rig.send(Msg::Microphones(vec![shut]));
    assert_eq!(way(&rig).microphone.as_deref(), Some(say::LID_SHUT));

    // Nothing announces a microphone plugged in or a lid opened, so the guide asks while it is up.
    let asked = rig.system.0.borrow().listed;
    two_seconds_and_a_look(&mut rig);
    assert!(rig.system.0.borrow().listed > asked, "asked for again");
    rig.send(Msg::Microphones(vec![built_in_mic("Built-in")]));
    assert_eq!(way(&rig).microphone, None);

    // A missing microphone is not a missing permission: "Done" ends the setup.
    rig.send(Msg::Microphones(Vec::new()));
    assert!(rig.app.file.setup_due());
    rig.send(setup(SetupEvent::Done));
    assert!(!up(&rig).0, "closed");
    assert!(!rig.app.file.setup_due(), "finished");
}

#[test]
fn a_language_that_would_not_load_is_fetched_again_from_the_last_page() {
    let mut rig = Rig::started();
    rig.send(Msg::Speech(SpeechEvent::Loaded {
        languages: vec![Lang::ENGLISH, Lang::TELUGU],
        error: None,
    }));
    let mut rig = at_the_last_page(rig);
    let trouble = way(&rig).language.expect("Hindi would not load");
    assert_eq!(trouble.words, say::download_again(Lang::HINDI));
    assert_eq!(
        trouble.button,
        Some((say::TRY_AGAIN.to_owned(), SetupEvent::RetryDownload))
    );
    assert!(trouble.writes);
    assert_eq!(
        trouble.still,
        Some(say::still_talk(
            &KeySpec::default().label_for(dhvani_core::KeyStyle::Mac)
        ))
    );
    rig.send(setup(SetupEvent::RetryDownload));
    let fetched = rig.store.0.borrow().fetches.clone();
    assert_eq!(fetched.len(), 1);
    assert_eq!(fetched[0].1, Lang::DEFAULTS.to_vec());
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
    // On its way, another serving meanwhile: nothing stands in the way.
    assert_eq!(way(&rig).language, None);
}

#[test]
fn a_language_that_is_not_there_is_led_to_from_the_last_page() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files_without(&[Lang::HINDI])));
    rig.send(Msg::Speech(SpeechEvent::Loaded {
        languages: vec![Lang::ENGLISH, Lang::TELUGU],
        error: None,
    }));
    let mut rig = at_the_last_page(rig);
    let trouble = way(&rig).language.expect("Hindi is not there");
    assert_eq!(trouble.words, say::missing_downloads(&["Hindi"]));
    assert_eq!(
        trouble.button,
        Some((say::DOWNLOAD.to_owned(), SetupEvent::Download))
    );
    rig.send(setup(SetupEvent::Download));
    let state = window_state(&rig);
    assert_eq!(state.step, SetupStep::Languages);
    assert!(
        state
            .languages
            .iter()
            .all(|card| card.ticked || !Lang::DEFAULTS.contains(&card.lang))
    );
    assert!(
        rig.store.0.borrow().fetches.is_empty(),
        "its own button fetches"
    );
    rig.send(setup(SetupEvent::Download));
    assert_eq!(rig.store.0.borrow().fetches.len(), 1);
}

#[test]
fn a_download_is_waited_for_only_while_nothing_else_serves() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files(FileState::Missing)));
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.send(setup(SetupEvent::Download));
    let trouble = way(&rig).language.expect("nothing is there yet");
    assert_eq!(
        trouble.words,
        format!("{}.", say::downloading_percent(Lang::ENGLISH, 0))
    );
    assert!(!trouble.writes && trouble.button.is_none());
}
