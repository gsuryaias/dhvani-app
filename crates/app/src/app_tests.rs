//! The hub with fake parts and invented times: no thread, no clock, no window.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use dhvani_asr::store::FileState;
use dhvani_asr::{Catalog, NoEffect, SpeechEvent};
use dhvani_core::fakes::{
    EventQueue, FakeHotkeys, FakeInserter, FakeMic, FakeOverlay, FakePaste, FakePermissions,
    FakeSetupWindow, transcript,
};
use dhvani_core::settings_view::{Notice, PopupItem, SettingsClick, SettingsState};
use dhvani_core::{
    Access, DownloadError, DownloadState, DownloadStatus, HotkeyError, Lang, Mixing, OldClipboard,
    OverlayState, Permission, Problem, Reason, SessionId, SetupDownload, SetupEvent, SetupState,
    SetupStep, SpeechOptions, Spoken, Utterance,
};

use super::*;
use crate::shared::{FakeSettingsWindow, FakeSystem, Shared};

#[derive(Default)]
struct SpeechLog {
    transcribed: Vec<(SessionId, SpeechOptions)>,
    loads: Vec<Vec<Lang>>,
    dictionaries: usize,
    /// What the thread was asked, in order: it works in order.
    order: Vec<&'static str>,
}

impl Speech for Shared<SpeechLog> {
    fn transcribe(&self, audio: Utterance, want: SpeechOptions) {
        let mut log = self.0.borrow_mut();
        log.order.push("write");
        log.transcribed.push((audio.id, want));
    }

    fn set_languages(&self, languages: Vec<Lang>) {
        let mut log = self.0.borrow_mut();
        log.order.push("load");
        log.loads.push(languages);
    }

    fn check_dictionary(&self, _: Vec<String>) {
        self.0.borrow_mut().dictionaries += 1;
    }
}

#[derive(Default)]
struct StoreLog {
    checks: usize,
    fetches: Vec<(u64, Vec<Lang>)>,
    again: Vec<String>,
    cancels: usize,
}

impl Store for Shared<StoreLog> {
    fn check(&mut self, _: Vec<Lang>) {
        self.0.borrow_mut().checks += 1;
    }

    fn fetch(&mut self, number: u64, languages: Vec<Lang>, again: Vec<String>) {
        let mut log = self.0.borrow_mut();
        log.fetches.push((number, languages));
        log.again = again;
    }

    fn cancel(&mut self) {
        self.0.borrow_mut().cancels += 1;
    }
}

/// The stand-in window, keeping also what it was last told stands in the way.
struct Watched(Shared<FakeSetupWindow>, Shared<InTheWay>);

impl SetupWindow for Watched {
    fn open(&mut self, state: &SetupState) {
        self.0.open(state);
    }

    fn update(&mut self, state: &SetupState) {
        self.0.update(state);
    }

    fn close(&mut self) {
        self.0.close();
    }

    fn is_front(&self) -> bool {
        self.0.is_front()
    }
}

impl GuideWindow for Watched {
    fn in_the_way(&mut self, way: &InTheWay) {
        *self.1.0.borrow_mut() = way.clone();
    }
}

struct Rig {
    app: App,
    queue: EventQueue,
    mic: Shared<FakeMic>,
    hotkeys: Shared<FakeHotkeys>,
    inserter: Shared<FakeInserter>,
    overlay: Shared<FakeOverlay>,
    window: Shared<FakeSetupWindow>,
    told: Shared<InTheWay>,
    settings: Shared<FakeSettingsWindow>,
    permissions: Shared<FakePermissions>,
    system: Shared<FakeSystem>,
    speech: Shared<SpeechLog>,
    store: Shared<StoreLog>,
    now: Instant,
    config: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        if let Some(folder) = self.config.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

fn catalog() -> Arc<Catalog> {
    Arc::new(Catalog::built_in().expect("the built-in list"))
}

fn files(state: FileState) -> Vec<(String, FileState)> {
    catalog()
        .files_for(&Lang::DEFAULTS)
        .expect("packs for the three")
        .into_iter()
        .map(|entry| (entry.name.clone(), state))
        .collect()
}

impl Rig {
    /// Built, not started.
    fn new(first_run: bool) -> Rig {
        Rig::over(first_run, None)
    }

    /// Built over a settings file that is already there.
    fn over(first_run: bool, file: Option<&str>) -> Rig {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!(
            "dhvani-app-{}-{}",
            std::process::id(),
            NUMBER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        let config = folder.join("config.toml");
        if let Some(text) = file {
            std::fs::write(&config, text).expect("written");
        }
        let opened = SettingsFile::open(config.clone());

        let queue = EventQueue::new();
        let mic = Shared::new(FakeMic::new(queue.sender()));
        let hotkeys = Shared::new(FakeHotkeys::new(queue.sender()));
        let inserter = Shared::new(FakeInserter::new(queue.sender()));
        let overlay = Shared::new(FakeOverlay::new());
        let window = Shared::new(FakeSetupWindow::new());
        let told = Shared::new(InTheWay::default());
        let settings = Shared::new(FakeSettingsWindow::default());
        let mut allowed = FakePermissions::new();
        allowed.report.microphone = Access::Allowed;
        allowed.report.paste = Access::Allowed;
        allowed.report.read_clipboard = Access::Allowed;
        let permissions = Shared::new(allowed);
        let system = Shared::new(FakeSystem::default());
        // A first run is somebody opening Dhvani. A later start is the system's, so that it opens no window.
        system.0.borrow_mut().at_login = Some(!first_run);
        let speech = Shared::new(SpeechLog::default());
        let store = Shared::new(StoreLog::default());
        let parts = Parts {
            mic: Box::new(mic.clone()),
            hotkeys: Box::new(hotkeys.clone()),
            inserter: Box::new(inserter.clone()),
            overlay: Box::new(overlay.clone()),
            window: Box::new(Watched(window.clone(), told.clone())),
            settings: Box::new(settings.clone()),
            permissions: Box::new(permissions.clone()),
            speech: Box::new(speech.clone()),
            store: Box::new(store.clone()),
            system: Box::new(system.clone()),
        };
        let app = App::new(
            parts,
            Packs::new(catalog()),
            opened.file,
            opened.settings,
            first_run,
        );
        Rig {
            app,
            queue,
            mic,
            hotkeys,
            inserter,
            overlay,
            window,
            told,
            settings,
            permissions,
            system,
            speech,
            store,
            now: Instant::now(),
            config,
        }
    }

    /// Started, the files not yet looked at.
    fn looking() -> Rig {
        let mut rig = Rig::new(false);
        rig.app.start(rig.now);
        rig.pump();
        // The system answers the question the start asked.
        rig.send(Msg::Microphones(vec![built_in_mic("Built-in")]));
        rig.send(Msg::Speech(SpeechEvent::Loaded {
            languages: Vec::new(),
            error: None,
        }));
        rig
    }

    /// Started, with the files there and not yet loaded.
    fn started() -> Rig {
        let mut rig = Rig::looking();
        rig.send(Msg::Checked(files(FileState::Ok)));
        rig
    }

    /// Ready to dictate.
    fn ready() -> Rig {
        let mut rig = Rig::started();
        rig.loaded();
        rig
    }

    fn send(&mut self, msg: Msg) {
        self.app.handle(msg, self.now);
        self.pump();
    }

    fn pump(&mut self) {
        loop {
            while let Some(event) = self.queue.pop() {
                self.app.handle(Msg::Event(event), self.now);
            }
            // The inserter begins its paste on its next turn, as the real one does, and not while the key is
            // down.
            let keys_held = self.hotkeys.0.borrow().held == Some(true);
            let mut inserter = self.inserter.0.borrow_mut();
            inserter.keys_held = keys_held;
            inserter.turn();
            drop(inserter);
            match self.queue.pop() {
                Some(event) => self.app.handle(Msg::Event(event), self.now),
                None => break,
            }
        }
    }

    fn loaded(&mut self) {
        self.send(Msg::Speech(SpeechEvent::Loaded {
            languages: Lang::DEFAULTS.to_vec(),
            error: None,
        }));
    }

    /// Time goes on, and the app is woken whenever it asked to be.
    fn advance(&mut self, ms: u64) {
        let end = self.now + Duration::from_millis(ms);
        let mut wakes = 0;
        while let Some(at) = self.app.wake_at().filter(|&at| at <= end) {
            // A wake that does not clear what it was for would keep the real loop spinning.
            wakes += 1;
            assert!(wakes < 10_000, "still due after {wakes} wakes");
            self.now = self.now.max(at);
            self.app.wake(self.now);
            self.pump();
        }
        self.now = end;
    }

    fn press(&mut self) {
        self.hotkeys.0.borrow_mut().press();
        self.pump();
    }

    fn release(&mut self) {
        self.hotkeys.0.borrow_mut().release();
        self.pump();
    }

    fn dictate(&mut self) {
        self.press();
        self.advance(1000);
        self.release();
    }

    fn answer(&mut self, text: &str) {
        let id = self
            .speech
            .0
            .borrow()
            .transcribed
            .last()
            .expect("something was sent to be written")
            .0;
        self.send(Msg::Speech(SpeechEvent::Transcribed(
            id,
            Ok(transcript(Lang::ENGLISH, text)),
        )));
    }

    fn inserted(&self) -> Vec<String> {
        let inserter = self.inserter.0.borrow();
        inserter
            .inserted
            .iter()
            .map(|(_, text): &(SessionId, Spoken)| {
                // The words are not to be looked at here; the length is enough.
                format!("{}", text.char_count())
            })
            .collect()
    }
}

#[test]
fn it_starts_idle_with_no_timer() {
    let rig = Rig::ready();
    assert_eq!(rig.app.wake_at(), None);
    assert_eq!(rig.app.icon(), IconState::Ready);
    assert!(
        rig.app.status().0.starts_with("Ready."),
        "{}",
        rig.app.status().0
    );
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(KeySpec::default()));
    assert!(
        rig.window.0.borrow().state.is_none(),
        "no window without a reason"
    );
}

#[test]
fn a_dictation_reaches_the_inserter_and_ends_idle() {
    let mut rig = Rig::ready();
    rig.press();
    assert_eq!(rig.app.icon(), IconState::Listening);
    rig.advance(1000);
    rig.release();
    assert_eq!(rig.speech.0.borrow().transcribed.len(), 1);
    rig.answer("five words go in here");
    assert_eq!(rig.inserted().len(), 1);
    assert!(matches!(
        rig.overlay.0.borrow().current(),
        Some(OverlayState::Done { .. })
    ));
    rig.advance(10_000);
    assert_eq!(rig.app.wake_at(), None, "idle again");
    assert_eq!(rig.app.icon(), IconState::Ready);
    assert!(rig.mic.0.borrow().open.is_empty());
}

#[test]
fn a_recording_made_before_the_files_were_looked_at_is_written_once_they_are() {
    let mut rig = Rig::looking();
    rig.dictate();
    assert!(rig.speech.0.borrow().transcribed.is_empty(), "held");
    rig.advance(500);
    rig.send(Msg::Checked(files(FileState::Ok)));
    assert_eq!(rig.speech.0.borrow().order, vec!["load", "write"]);
    rig.answer("there it is");
    assert_eq!(rig.inserted().len(), 1);
}

#[test]
fn a_held_recording_of_a_microphone_that_was_slow_to_stop_is_not_lost() {
    let mut rig = Rig::looking();
    rig.press();
    rig.advance(1000);
    rig.hotkeys.0.borrow_mut().release();
    let up = rig.queue.pop().expect("the key went up");
    rig.app.handle(Msg::Event(up), rig.now);
    // The microphone takes 1.8 s to stop and hand the recording over.
    let heard = rig.queue.pop().expect("the recording");
    rig.advance(1_800);
    rig.send(Msg::Event(heard));
    rig.advance(3_100);
    assert_eq!(rig.speech.0.borrow().transcribed.len(), 1);
    rig.answer("still here");
    assert_eq!(rig.inserted().len(), 1);
}

#[test]
fn a_press_while_the_languages_load_is_taken() {
    let mut rig = Rig::started();
    rig.dictate();
    assert_eq!(rig.speech.0.borrow().order, vec!["load", "write"]);
    rig.loaded();
    rig.answer("there it is");
    assert_eq!(rig.inserted().len(), 1);
}

#[test]
fn a_press_with_nothing_downloaded_says_so_and_records_nothing() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files(FileState::Missing)));
    rig.press();
    assert!(rig.mic.0.borrow().open.is_empty());
    let shown = rig.overlay.0.borrow().shown.clone();
    assert!(
        shown
            .iter()
            .any(|pill| matches!(pill, OverlayState::Problem(_))),
        "{shown:?}"
    );
    rig.release();
    rig.advance(10_000);
    assert_eq!(rig.app.wake_at(), None);
}

#[test]
fn a_look_at_the_files_that_never_ends_still_leaves_the_app_idle() {
    let mut rig = Rig::looking();
    rig.dictate();
    rig.advance(3_500);
    assert_eq!(
        rig.speech.0.borrow().transcribed.len(),
        1,
        "given up waiting"
    );
    rig.advance(120_000);
    assert_eq!(rig.app.wake_at(), None);
    let last = rig.overlay.0.borrow().current().cloned();
    assert!(
        !matches!(last, Some(OverlayState::Writing { .. })),
        "stuck: {last:?}"
    );
}

#[test]
fn the_microphone_question_comes_from_a_press_and_records_nothing() {
    let mut rig = Rig::ready();
    rig.permissions.0.borrow_mut().report.microphone = Access::NotAsked;
    assert!(
        rig.permissions.0.borrow().asked.is_empty(),
        "not at the start"
    );
    rig.press();
    let asked = rig.permissions.0.borrow().asked.clone();
    assert_eq!(asked, vec![(Permission::Microphone, None)]);
    assert!(
        rig.mic.0.borrow().open.is_empty(),
        "no recording behind the question"
    );
    assert_eq!(
        rig.overlay.0.borrow().current(),
        Some(&OverlayState::Hidden),
        "nothing says Cancelled under the system's question"
    );
    rig.permissions.0.borrow_mut().report.microphone = Access::Allowed;
    rig.release();
    rig.advance(5_000);
    assert_eq!(rig.app.wake_at(), None);
    rig.dictate();
    assert_eq!(
        rig.speech.0.borrow().transcribed.len(),
        1,
        "the next press records"
    );
}

#[test]
fn the_last_language_stays_on() {
    let mut rig = Rig::ready();
    for lang in Lang::DEFAULTS {
        rig.send(Msg::Menu(Action::Toggle(lang)));
    }
    assert_eq!(rig.app.settings().languages, vec![Lang::HINDI]);
    rig.send(Msg::Menu(Action::Force(Some(Lang::HINDI))));
    assert_eq!(rig.app.settings().forced, Some(Lang::HINDI));
    rig.send(Msg::Menu(Action::Toggle(Lang::ENGLISH)));
    assert_eq!(
        rig.app.settings().languages,
        vec![Lang::ENGLISH, Lang::HINDI]
    );
    rig.send(Msg::Menu(Action::Toggle(Lang::HINDI)));
    assert_eq!(
        rig.app.settings().forced,
        None,
        "the forced one was switched off"
    );
    assert!(
        std::fs::read_to_string(&rig.config)
            .expect("saved")
            .contains("languages")
    );
}

#[test]
fn a_settings_file_saved_outside_takes_effect_in_the_middle_of_a_dictation() {
    let mut rig = Rig::ready();
    rig.press();
    let text = std::fs::read_to_string(&rig.config).expect("there");
    std::fs::write(
        &rig.config,
        text.replace("forced = \"auto\"", "forced = \"te\"")
            .replace("restore_clipboard = true", "restore_clipboard = false"),
    )
    .expect("written");
    rig.send(Msg::Look);
    assert_eq!(rig.app.settings().forced, Some(Lang::TELUGU));
    assert!(!rig.inserter.0.borrow().restores);
    rig.advance(1000);
    rig.release();
    let want = rig
        .speech
        .0
        .borrow()
        .transcribed
        .last()
        .expect("sent")
        .1
        .clone();
    assert_eq!(want.forced, Some(Lang::TELUGU));
}

#[test]
fn a_mistake_in_the_file_keeps_the_old_settings_and_says_so() {
    let mut rig = Rig::ready();
    std::fs::write(&rig.config, "languages = [\n").expect("written");
    rig.send(Msg::Look);
    assert_eq!(rig.app.settings().languages, Lang::DEFAULTS.to_vec());
    let menu = rig.app.menu().text();
    assert!(menu.contains("settings file"), "{menu}");
}

#[test]
fn quitting_in_the_middle_of_a_dictation_leaves_nothing_open() {
    let mut rig = Rig::ready();
    rig.press();
    rig.send(Msg::Menu(Action::Quit));
    assert!(rig.app.finished());
    assert_eq!(rig.app.wake_at(), None);
    assert!(rig.inserter.0.borrow().finished);
    assert!(rig.mic.0.borrow().open.is_empty());
    assert!(!rig.hotkeys.0.borrow().listening_for_cancel);
    assert!(rig.store.0.borrow().cancels >= 1);
}

#[test]
fn a_hotkey_that_is_taken_is_said_and_the_old_one_stays() {
    let mut rig = Rig::ready();
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    rig.send(Msg::Menu(Action::Key(other)));
    assert_eq!(rig.app.settings().hotkey, KeySpec::default());
    assert_eq!(rig.app.icon(), IconState::Attention);
    assert_eq!(
        rig.app.status().0,
        format!(
            "Another app uses {}. Still using {}.",
            other.label(),
            KeySpec::default().label()
        )
    );
    rig.hotkeys.0.borrow_mut().refuse = None;
    rig.send(Msg::Menu(Action::Key(other)));
    assert_eq!(rig.app.settings().hotkey, other);
    assert_eq!(rig.app.icon(), IconState::Ready);
}

#[test]
fn a_hotkey_that_is_taken_at_the_start_asks_for_another() {
    let mut rig = Rig::new(false);
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(KeySpec::default()));
    rig.app.start(rig.now);
    rig.pump();
    let says = |rig: &Rig, end: &str| {
        let status = rig.app.status().0;
        assert!(status.ends_with(end), "{status}");
    };
    says(&rig, "Pick another in Settings.");
    // Where there is no settings window, the menu has the list itself.
    rig.app.has_settings = false;
    says(&rig, "Pick another under Key.");
}

fn report(file: &str, languages: Vec<Lang>, done: u64, status: DownloadStatus) -> DownloadState {
    DownloadState {
        file: file.into(),
        languages,
        done,
        total: 100,
        status,
    }
}

#[test]
fn open_at_login_follows_the_choice_and_says_when_it_cannot() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::Login));
    assert_eq!(rig.system.0.borrow().login_set, vec![true]);
    assert!(rig.app.settings().launch_at_login);
    rig.system.0.borrow_mut().login_fails = true;
    rig.send(Msg::Menu(Action::Login));
    let menu = rig.app.menu().text();
    assert!(menu.contains(say::LOGIN_FAILED), "{menu}");
    assert!(
        rig.app.settings().launch_at_login,
        "what the system would not change is not saved as changed"
    );
}

#[test]
fn a_settings_file_saved_elsewhere_is_picked_up_when_something_happens_and_nothing_polls() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::EditDictionary));
    assert_eq!(rig.system.0.borrow().opened, vec![rig.config.clone()]);
    assert_eq!(rig.app.wake_at(), None, "nothing is polled");
    let text = std::fs::read_to_string(&rig.config).expect("there");
    std::fs::write(
        &rig.config,
        text.replace("dictionary = []", "dictionary = [\"Zyxxyqaug\"]"),
    )
    .expect("written");
    // The menu is opened.
    rig.send(Msg::Look);
    assert_eq!(rig.app.settings().dictionary.len(), 1);
    assert_eq!(rig.speech.0.borrow().dictionaries, 1);
}

#[test]
fn the_credits_are_in_the_menu_only_when_they_came_with_the_app() {
    let mut rig = Rig::ready();
    // The long menu is that of a system without a settings window; the window has its own tests.
    rig.app.has_settings = false;
    assert!(!rig.app.menu().text().contains(say::LICENCES));
    let notices = rig.config.with_file_name("THIRD-PARTY.md");
    rig.app.notices = Some(notices.clone());
    assert!(rig.app.menu().text().contains(say::LICENCES));
    rig.send(Msg::Menu(Action::Licences));
    assert_eq!(rig.system.0.borrow().opened, vec![notices]);
}

#[test]
fn copy_last_text_goes_to_the_inserter() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::CopyLast));
    assert!(
        rig.inserter.0.borrow().copied.is_empty(),
        "nothing to copy yet"
    );
    rig.dictate();
    rig.answer("keep this");
    rig.send(Msg::Menu(Action::CopyLast));
    assert_eq!(rig.inserter.0.borrow().copied.len(), 1);
}

/// Everything there but the packs of `missing`.
fn files_without(missing: &[Lang]) -> Vec<(String, FileState)> {
    let catalog = catalog();
    let gone: Vec<&str> = missing
        .iter()
        .filter_map(|&l| catalog.pack_for(l))
        .map(|e| e.name.as_str())
        .collect();
    files(FileState::Ok)
        .into_iter()
        .map(|(name, state)| {
            let lost = gone.contains(&name.as_str());
            (name, if lost { FileState::Missing } else { state })
        })
        .collect()
}

fn pack_of(lang: Lang) -> String {
    catalog().pack_for(lang).expect("a pack").name.clone()
}

fn setup(event: SetupEvent) -> Msg {
    Msg::Event(Event::Setup(event))
}

fn window_state(rig: &Rig) -> SetupState {
    rig.window.0.borrow().state.clone().expect("open")
}

#[test]
fn a_download_that_stops_is_said_and_nothing_is_left_at_nought() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files_without(&[Lang::TELUGU, Lang::HINDI])));
    rig.send(Msg::Speech(SpeechEvent::Loaded {
        languages: vec![Lang::ENGLISH],
        error: None,
    }));
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.send(setup(SetupEvent::Download));
    let error = DownloadError::Network("could not connect".into());
    rig.send(Msg::Fetched(
        1,
        report(
            &pack_of(Lang::TELUGU),
            vec![Lang::TELUGU],
            0,
            DownloadStatus::Stopped(error.clone()),
        ),
    ));
    rig.send(Msg::FetchEnded(1, Some(error)));
    rig.send(setup(SetupEvent::Closed));
    assert_eq!(
        rig.app.status().0,
        say::download_stopped(Lang::TELUGU, true)
    );

    // Hindi was queued and never reached: a press with it says it is not there, not that it is on its way.
    rig.send(Msg::Menu(Action::Force(Some(Lang::HINDI))));
    rig.press();
    rig.release();
    let pill = rig.overlay.0.borrow().current().cloned();
    assert!(
        matches!(pill, Some(OverlayState::Problem(_))),
        "not a download at nought: {pill:?}"
    );
}

#[test]
fn a_cancelled_download_leaves_nothing_on_its_way() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files(FileState::Missing)));
    rig.send(Msg::Menu(Action::CheckSetup));
    rig.send(setup(SetupEvent::Download));
    assert!(rig.app.status().0.starts_with("Downloading"));
    rig.send(setup(SetupEvent::CancelDownload));
    rig.send(Msg::FetchEnded(1, None));
    assert_eq!(rig.app.status().0, say::no_language(true));
}

#[test]
fn a_language_that_will_not_load_can_be_downloaded_again() {
    let mut rig = Rig::started();
    rig.send(Msg::Speech(SpeechEvent::Loaded {
        languages: vec![Lang::ENGLISH, Lang::TELUGU],
        error: None,
    }));
    assert_eq!(
        rig.app.status().0,
        say::needs_download_again(Lang::HINDI, true)
    );
    rig.send(Msg::Menu(Action::CheckSetup));
    let state = window_state(&rig);
    assert_eq!(state.step, SetupStep::Languages);
    let hindi = state.languages.iter().find(|c| c.lang == Lang::HINDI);
    assert!(hindi.is_some_and(|c| !c.ready && state.download_bytes == c.bytes));

    rig.send(setup(SetupEvent::Download));
    assert_eq!(rig.store.0.borrow().fetches.len(), 1);
    assert_eq!(rig.store.0.borrow().again, vec![pack_of(Lang::HINDI)]);
}

#[test]
fn after_the_first_run_no_window_opens_by_itself() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files(FileState::Missing)));
    assert!(rig.window.0.borrow().state.is_none(), "the menu says it");
    assert_eq!(rig.app.status().0, say::no_language(true));
    rig.press();
    rig.release();
    assert!(
        matches!(
            rig.overlay.0.borrow().current(),
            Some(OverlayState::Problem(Problem::LanguageMissing(_)))
        ),
        "and so does the pill"
    );
    rig.send(Msg::Menu(Action::CheckSetup));
    assert_eq!(window_state(&rig).step, SetupStep::Languages);
}

#[test]
fn a_mistake_in_the_settings_file_does_not_swallow_a_choice() {
    let mut rig = Rig::ready();
    let broken = "languages = [\"en\"\n";
    std::fs::write(&rig.config, broken).expect("written");
    rig.send(Msg::Menu(Action::CheckSetup));
    assert!(window_state(&rig).restore_clipboard);
    rig.send(setup(SetupEvent::PutBackClipboard(false)));
    assert!(!window_state(&rig).restore_clipboard, "the box moves");
    rig.send(setup(SetupEvent::Tick(Lang::TELUGU, false)));
    rig.send(setup(SetupEvent::Download));
    assert_eq!(
        rig.app.settings().languages,
        vec![Lang::ENGLISH, Lang::HINDI]
    );
    assert!(!rig.app.settings().restore_clipboard);
    let menu = rig.app.menu().text();
    assert!(menu.contains("not saved"), "{menu}");
    assert_eq!(
        std::fs::read_to_string(&rig.config).expect("there"),
        broken,
        "the file is the user's"
    );
}

#[test]
fn after_quit_the_app_goes_by_itself_when_nothing_says_it_may() {
    let mut rig = Rig::ready();
    rig.app.begin_quit(rig.now);
    assert!(rig.app.wake_at().is_some());
    rig.advance(17_900);
    assert!(!rig.app.finished());
    rig.advance(200);
    assert!(rig.app.finished());
    assert!(rig.inserter.0.borrow().finished, "the clipboard is settled");
    assert_eq!(rig.app.wake_at(), None);
}

#[test]
fn a_recording_waiting_for_its_language_is_still_written_after_quit() {
    let mut rig = Rig::looking();
    rig.dictate();
    assert!(rig.speech.0.borrow().transcribed.is_empty(), "held");
    rig.send(Msg::Menu(Action::Quit));
    assert!(!rig.app.finished(), "waited for");
    rig.send(Msg::Checked(files(FileState::Ok)));
    assert_eq!(rig.speech.0.borrow().order, vec!["load", "write"]);
    rig.answer("still wanted");
    assert!(rig.app.finished());
    assert_eq!(rig.inserted().len(), 1);
    assert!(rig.inserter.0.borrow().finished);
}

#[test]
fn quit_with_nothing_going_on_ends_at_once() {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::Quit));
    assert!(rig.app.finished());
    assert_eq!(rig.app.wake_at(), None);
}

#[test]
fn leaving_pasting_for_later_also_finishes_the_setup() {
    let mut rig = Rig::new(true);
    rig.permissions.0.borrow_mut().report.paste = Access::Denied;
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    assert_eq!(window_state(&rig).step, SetupStep::Pasting);
    rig.send(setup(SetupEvent::SkipPasting));
    assert_eq!(window_state(&rig).step, SetupStep::Ready);
    rig.send(setup(SetupEvent::Done));
    assert!(!SettingsFile::open(rig.config.clone()).setup_due);
}

#[test]
fn opening_the_app_again_shows_the_window() {
    let mut rig = Rig::ready();
    rig.permissions.0.borrow_mut().report.paste = Access::Denied;
    assert!(rig.window.0.borrow().state.is_none());
    rig.send(Msg::OpenedAgain);
    assert_eq!(window_state(&rig).step, SetupStep::Pasting);
    // Behind another window: it comes to the front, at the step it was left at.
    rig.window.0.borrow_mut().front = false;
    rig.send(Msg::OpenedAgain);
    assert!(rig.window.0.borrow().front);
    assert_eq!(window_state(&rig).step, SetupStep::Pasting);
    rig.send(setup(SetupEvent::Closed));
    rig.window.0.borrow_mut().close();
    rig.permissions.0.borrow_mut().report.microphone = Access::Denied;
    rig.send(Msg::OpenedAgain);
    assert_eq!(window_state(&rig).step, SetupStep::Microphone);
}

#[test]
fn opening_again_while_quitting_shows_nothing() {
    let mut rig = Rig::ready();
    rig.app.begin_quit(rig.now);
    rig.send(Msg::OpenedAgain);
    assert!(rig.window.0.borrow().state.is_none());
}

#[test]
fn opening_again_while_the_files_are_being_looked_at_shows_the_window_after() {
    let mut rig = Rig::looking();
    rig.send(Msg::OpenedAgain);
    assert!(rig.window.0.borrow().state.is_none(), "not known yet");
    rig.send(Msg::Checked(files(FileState::Missing)));
    assert_eq!(window_state(&rig).step, SetupStep::Languages);
}

#[test]
fn the_menu_switch_does_what_the_box_about_the_clipboard_does() {
    let mut rig = Rig::ready();
    // The long menu is that of a system without a settings window; the window has its own tests.
    rig.app.has_settings = false;
    let ticked = format!("[x] {}", say::PUT_BACK);
    let unticked = format!("[ ] {}", say::PUT_BACK);
    let asked = |rig: &Rig| rig.permissions.0.borrow().asked.clone();
    let choose = |rig: &mut Rig, on: bool| rig.send(Msg::Menu(Action::PutBack(on)));

    // Not asked yet: wanted, but not ticked, and a click asks.
    rig.permissions.0.borrow_mut().report.read_clipboard = Access::NotAsked;
    rig.send(Msg::Look);
    assert!(rig.app.menu().text().contains(&unticked));
    choose(&mut rig, true);
    assert_eq!(asked(&rig), vec![(Permission::ReadClipboard, None)]);
    assert!(rig.app.settings().restore_clipboard);

    // Answered, and the menu on screen still has no tick: choosing the line must not switch it off.
    rig.permissions.0.borrow_mut().report.read_clipboard = Access::Allowed;
    choose(&mut rig, true);
    assert!(rig.app.settings().restore_clipboard);
    assert!(rig.app.menu().text().contains(&ticked));
    assert_eq!(asked(&rig).len(), 1, "allowed already");

    choose(&mut rig, false);
    assert!(!rig.app.settings().restore_clipboard);
    assert!(rig.app.menu().text().contains(&unticked));
    choose(&mut rig, true);
    assert!(rig.app.settings().restore_clipboard);

    rig.permissions.0.borrow_mut().report.read_clipboard = Access::Denied;
    choose(&mut rig, true);
    assert_eq!(
        *rig.permissions.0.borrow().opened.borrow(),
        vec![Permission::ReadClipboard]
    );
}

#[test]
fn following_a_change_of_language_is_switched_in_the_menu() {
    let mut rig = Rig::ready();
    // The long menu is that of a system without a settings window; the window has its own tests.
    rig.app.has_settings = false;
    let line = say::FOLLOW_PAUSE;
    assert!(rig.app.menu().text().contains(&format!("[x] {line}")));
    let mixing = |rig: &mut Rig| {
        rig.dictate();
        let mixing = rig
            .speech
            .0
            .borrow()
            .transcribed
            .last()
            .expect("sent")
            .1
            .mixing;
        rig.answer("words");
        mixing
    };
    assert_eq!(mixing(&mut rig), Mixing::ByPause);
    rig.send(Msg::Menu(Action::FollowPause(false)));
    assert!(rig.app.menu().text().contains(&format!("[ ] {line}")));
    assert_eq!(mixing(&mut rig), Mixing::Off);
    rig.send(Msg::Menu(Action::FollowPause(true)));
    assert_eq!(mixing(&mut rig), Mixing::ByPause);
}

#[test]
fn dictionary_entries_that_do_nothing_are_named_in_the_menu() {
    let mut rig = Rig::ready();
    let text = std::fs::read_to_string(&rig.config).expect("the file");
    std::fs::write(
        &rig.config,
        text.replace("dictionary = []", "dictionary = [\"Zyxxyqaug\", \"the\"]"),
    )
    .expect("written");
    rig.send(Msg::Look);
    rig.send(Msg::Speech(SpeechEvent::Dictionary(vec![(
        1,
        NoEffect::KnownWord,
    )])));
    let menu = rig.app.menu().text();
    assert!(menu.contains("dictionary: \u{201c}the\u{201d}."), "{menu}");
    assert!(!menu.contains("Zyxxyqaug"), "that one works: {menu}");
}

#[test]
fn a_text_still_being_written_when_quit_is_chosen_is_not_lost() {
    let mut rig = Rig::ready();
    rig.dictate();
    rig.send(Msg::Menu(Action::Quit));
    assert!(!rig.app.finished(), "still being written");
    rig.answer("still wanted");
    rig.advance(1_000);
    assert!(rig.app.finished());
    assert_eq!(rig.inserted().len(), 1);
}

/// Writes the settings file with one line changed and has the app look at it.
fn edit_settings(rig: &mut Rig, from: &str, to: &str) {
    let text = std::fs::read_to_string(&rig.config).expect("there");
    assert!(text.contains(from), "{from} is not in {text}");
    std::fs::write(&rig.config, text.replace(from, to)).expect("written");
    rig.send(Msg::Look);
}

/// The speech thread answers all it was asked, loading `languages` and no more.
fn speech_answers(rig: &mut Rig, languages: &[Lang]) {
    let asked = rig.speech.0.borrow().loads.len();
    for _ in 0..asked {
        rig.send(Msg::Speech(SpeechEvent::Loaded {
            languages: languages.to_vec(),
            error: None,
        }));
    }
}

fn pill(rig: &Rig) -> Option<OverlayState> {
    rig.overlay.0.borrow().current().cloned()
}

#[test]
fn a_forced_language_typed_into_the_file_is_looked_for_and_loaded_like_any_other() {
    // Greek has a pack to itself; Tamil would share Telugu's.
    let greek = Lang::new("el").expect("a code");
    let mut rig = Rig::ready();
    edit_settings(&mut rig, "forced = \"auto\"", "forced = \"el\"");
    rig.send(Msg::Checked(vec![(pack_of(greek), FileState::Missing)]));
    assert_eq!(rig.app.status().0, say::not_downloaded(greek, true));
    rig.press();
    rig.release();
    assert!(rig.speech.0.borrow().transcribed.is_empty());
    assert_eq!(
        pill(&rig),
        Some(OverlayState::Problem(Problem::LanguageMissing(greek)))
    );
    rig.send(Msg::Checked(vec![(pack_of(greek), FileState::Ok)]));
    let loads = rig.speech.0.borrow().loads.clone();
    assert!(loads.last().expect("asked").contains(&greek), "{loads:?}");
}

#[test]
fn a_language_no_file_serves_is_said_and_not_waited_for() {
    let odd = Lang::new("en-IN").expect("the settings accept it");
    let mut rig = Rig::ready();
    edit_settings(
        &mut rig,
        "languages = [\"en\", \"te\", \"hi\"]",
        "languages = [\"en-IN\"]",
    );
    speech_answers(&mut rig, &[]);
    assert_eq!(rig.app.status().0, say::no_files(odd));
    assert_eq!(rig.app.icon(), IconState::Attention);
    rig.press();
    rig.release();
    assert!(rig.mic.0.borrow().open.is_empty(), "nothing is recorded");
    assert_eq!(
        pill(&rig),
        Some(OverlayState::Problem(Problem::LanguageMissing(odd)))
    );
    rig.send(Msg::Menu(Action::CheckSetup));
    assert!(window_state(&rig).languages.iter().all(|l| l.lang != odd));
    assert!(say::no_files(odd).contains("en-IN"), "the code as typed");

    // Next to one that works it is no missing download: the pill does not claim one.
    rig.send(setup(SetupEvent::Closed));
    edit_settings(
        &mut rig,
        "languages = [\"en-IN\"]",
        "languages = [\"en\", \"en-IN\"]",
    );
    speech_answers(&mut rig, &[Lang::ENGLISH]);
    rig.advance(10_000);
    rig.dictate();
    rig.answer("hello");
    assert!(
        matches!(pill(&rig), Some(OverlayState::Done { .. })),
        "{:?}",
        pill(&rig)
    );
}

#[test]
fn a_press_without_the_microphone_says_so_and_opens_nothing() {
    let mut rig = Rig::ready();
    rig.permissions.0.borrow_mut().report.microphone = Access::Denied;
    rig.press();
    assert!(rig.mic.0.borrow().open.is_empty());
    assert_eq!(pill(&rig), Some(OverlayState::MicDenied));
    rig.release();
    rig.advance(30_000);
    assert_eq!(rig.app.wake_at(), None, "idle again");
}

fn last_sent(rig: &Rig) -> SessionId {
    rig.speech.0.borrow().transcribed.last().expect("sent").0
}

#[test]
fn a_language_left_out_of_a_dictation_is_said_once_and_asked_for_again() {
    let mut rig = Rig::ready();
    let asked = rig.speech.0.borrow().loads.len();
    rig.dictate();
    let left = SpeechEvent::LeftOut(last_sent(&rig), vec![Lang::TELUGU]);
    rig.send(Msg::Speech(left));
    rig.answer("hello");
    assert_eq!(rig.inserted().len(), 1, "the rest is written");
    assert_eq!(
        pill(&rig),
        Some(OverlayState::Problem(Problem::LanguageMissing(
            Lang::TELUGU
        )))
    );
    let menu = rig.app.menu().text();
    assert!(menu.contains(&say::left_out(Lang::TELUGU, true)), "{menu}");
    assert_eq!(rig.speech.0.borrow().loads.len(), asked + 1);

    rig.advance(10_000);
    rig.dictate();
    let again = SpeechEvent::LeftOut(last_sent(&rig), vec![Lang::TELUGU]);
    rig.send(Msg::Speech(again));
    rig.answer("hello");
    assert!(
        matches!(pill(&rig), Some(OverlayState::Done { .. })),
        "{:?}",
        pill(&rig)
    );

    speech_answers(&mut rig, &Lang::DEFAULTS);
    let menu = rig.app.menu().text();
    assert!(!menu.contains(&say::left_out(Lang::TELUGU, true)), "{menu}");
}

/// The files of the first three, Telugu's pack from an older download.
fn with_telugu_outdated() -> Rig {
    let mut rig = Rig::looking();
    let mut found = files(FileState::Ok);
    for (name, state) in &mut found {
        if *name == pack_of(Lang::TELUGU) {
            *state = FileState::Outdated;
        }
    }
    rig.send(Msg::Checked(found));
    rig.loaded();
    rig
}

#[test]
fn an_outdated_pack_serves_until_the_user_has_fetched_the_new_one() {
    let mut rig = with_telugu_outdated();
    // The long menu is that of a system without a settings window; the window has its own tests.
    rig.app.has_settings = false;
    let pack = pack_of(Lang::TELUGU);
    let update = |rig: &Rig| rig.app.menu().text().contains("Update speech files");
    assert!(rig.app.status().0.starts_with("Ready."));
    assert!(
        rig.store.0.borrow().fetches.is_empty(),
        "only the user starts it"
    );
    assert!(update(&rig));

    rig.send(Msg::Menu(Action::Update));
    assert_eq!(rig.store.0.borrow().fetches.len(), 1);
    assert!(!update(&rig), "not offered while it runs");
    assert!(rig.app.menu().text().contains(say::UPDATING));
    let part = report(&pack, vec![Lang::TELUGU], 10, DownloadStatus::Fetching);
    rig.send(Msg::Fetched(1, part));
    rig.dictate();
    let heard = rig
        .speech
        .0
        .borrow()
        .transcribed
        .last()
        .expect("sent")
        .1
        .languages
        .clone();
    assert_eq!(heard, Lang::DEFAULTS.to_vec(), "the old one serves");
    rig.answer("hello");

    let asked = rig.speech.0.borrow().loads.len();
    let all = report(&pack, vec![Lang::TELUGU], 100, DownloadStatus::Ready);
    rig.send(Msg::Fetched(1, all));
    rig.send(Msg::FetchEnded(1, None));
    assert_eq!(
        rig.speech.0.borrow().loads[asked..],
        [vec![Lang::ENGLISH, Lang::HINDI], Lang::DEFAULTS.to_vec()],
        "dropped, then loaded from the new file"
    );
    speech_answers(&mut rig, &Lang::DEFAULTS);
    let menu = rig.app.menu().text();
    assert!(!update(&rig) && !menu.contains(say::UPDATING), "{menu}");
    assert!(!menu.contains(say::UPDATE_FAILED), "{menu}");
    assert!(rig.app.status().0.starts_with("Ready."));
}

#[test]
fn an_update_that_stops_leaves_the_old_pack_in_use() {
    let mut rig = with_telugu_outdated();
    // The long menu is that of a system without a settings window; the window has its own tests.
    rig.app.has_settings = false;
    edit_settings(
        &mut rig,
        "languages = [\"en\", \"te\", \"hi\"]",
        "languages = [\"te\", \"en-IN\"]",
    );
    rig.send(Msg::Menu(Action::Update));
    assert_eq!(
        rig.store.0.borrow().fetches,
        vec![(1, vec![Lang::TELUGU])],
        "a language no file serves would stop the download"
    );
    let error = DownloadError::Network("could not connect".into());
    let status = DownloadStatus::Stopped(error.clone());
    let part = report(&pack_of(Lang::TELUGU), vec![Lang::TELUGU], 10, status);
    rig.send(Msg::Fetched(1, part));
    rig.send(Msg::FetchEnded(1, Some(error)));
    let menu = rig.app.menu().text();
    assert!(menu.contains("Update speech files"), "{menu}");
    assert!(menu.contains(say::UPDATE_FAILED), "{menu}");
    assert!(
        !menu.contains(&say::download_stopped(Lang::TELUGU, true)),
        "{menu}"
    );
    rig.dictate();
    assert_eq!(rig.speech.0.borrow().transcribed.len(), 1);
}

#[test]
fn a_chosen_language_that_is_not_on_disk_is_named_once_and_the_rest_goes_on() {
    let mut rig = Rig::looking();
    let mut found = files(FileState::Ok);
    for (name, state) in &mut found {
        if *name == pack_of(Lang::TELUGU) {
            *state = FileState::Missing;
        }
    }
    rig.send(Msg::Checked(found));
    rig.loaded();
    let menu = rig.app.menu().text();
    assert!(
        menu.contains(&say::not_downloaded(Lang::TELUGU, true)),
        "{menu}"
    );

    rig.dictate();
    rig.answer("hello");
    assert_eq!(rig.inserted().len(), 1);
    assert_eq!(
        pill(&rig),
        Some(OverlayState::Problem(Problem::LanguageMissing(
            Lang::TELUGU
        )))
    );

    rig.advance(10_000);
    rig.dictate();
    rig.answer("hello");
    assert!(
        matches!(pill(&rig), Some(OverlayState::Done { .. })),
        "{:?}",
        pill(&rig)
    );
}

/// The first three, Telugu's file missing.
fn without_telugu() -> Rig {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files_without(&[Lang::TELUGU])));
    speech_answers(&mut rig, &[Lang::ENGLISH, Lang::HINDI]);
    rig
}

#[test]
fn a_language_that_has_arrived_meanwhile_is_not_called_missing() {
    let mut rig = without_telugu();
    rig.dictate();
    let answer = Ok(transcript(Lang::ENGLISH, "hello"));
    let written = SpeechEvent::Transcribed(last_sent(&rig), answer);
    // Telugu is loaded between the answer and the paste.
    rig.app.handle(Msg::Speech(written), rig.now);
    rig.loaded();
    assert!(
        matches!(pill(&rig), Some(OverlayState::Done { .. })),
        "{:?}",
        pill(&rig)
    );
}

#[test]
fn the_size_offered_is_the_size_fetched() {
    let mut rig = Rig::looking();
    // The long menu is that of a system without a settings window; the window has its own tests.
    rig.app.has_settings = false;
    let mut found = files_without(&[Lang::TELUGU]);
    for (name, state) in &mut found {
        if *name == pack_of(Lang::ENGLISH) {
            *state = FileState::Outdated;
        }
    }
    rig.send(Msg::Checked(found));
    speech_answers(&mut rig, &[Lang::ENGLISH, Lang::HINDI]);
    let size = |lang| catalog().pack_for(lang).expect("a pack").bytes;
    let (english, telugu) = (size(Lang::ENGLISH), size(Lang::TELUGU));

    // The setup window's download takes the newer English file along.
    rig.send(Msg::Menu(Action::CheckSetup));
    assert_eq!(rig.app.setup_state().download_bytes, english + telugu);
    rig.send(setup(SetupEvent::Closed));

    // The menu's update renews what is there and leaves Telugu to the setup window.
    let menu = rig.app.menu().text();
    assert!(menu.contains(&say::update_files(english)), "{menu}");
    rig.send(Msg::Menu(Action::Update));
    assert_eq!(
        rig.store.0.borrow().fetches,
        vec![(1, vec![Lang::ENGLISH, Lang::HINDI])]
    );
}

// --- the settings window ------------------------------------------------------------------------------------

/// A settings click, as the window sends it.
fn click(rig: &mut Rig, click: SettingsClick) {
    rig.send(Msg::Settings(click));
}

/// What the settings window shows.
fn shown(rig: &Rig) -> SettingsState {
    rig.settings.0.borrow().state.clone().expect("open")
}

/// Ready, with the settings window up and nothing typed into anything.
fn with_settings() -> Rig {
    let mut rig = Rig::ready();
    rig.send(Msg::Menu(Action::Settings));
    rig
}

fn titles(notices: &[Notice]) -> Vec<&str> {
    notices.iter().map(|n| n.title.as_str()).collect()
}

fn body<'a>(notices: &'a [Notice], title: &str) -> &'a str {
    let found = notices.iter().find(|n| n.title == title);
    &found.unwrap_or_else(|| panic!("no {title}")).body
}

fn button_of<'a>(notices: &'a [Notice], title: &str) -> (&'a str, &'a SettingsClick) {
    let found = notices.iter().find(|n| n.title == title);
    let (words, click) = found.and_then(|n| n.button.as_ref()).expect("a button");
    (words, click)
}

#[test]
fn a_start_shows_the_settings_unless_the_system_started_it_at_login() {
    use app_settings::opens_at_start;
    let logins = [
        LoginItem::On,
        LoginItem::Off,
        LoginItem::NeedsApproval,
        LoginItem::Unavailable,
    ];
    for login in logins {
        assert!(!opens_at_start(Some(true), login, None), "{login:?}");
        assert!(opens_at_start(Some(false), login, None), "{login:?}");
        // Without a word from the system, only Open at Login being on keeps it quiet.
        assert_eq!(
            opens_at_start(None, login, None),
            login != LoginItem::On,
            "{login:?}"
        );
    }

    // Through the app: (what the system says, the login item, setup done) and whether the settings open.
    for (at_login, login, done, opens) in [
        (Some(true), LoginItem::Off, true, false),
        (Some(false), LoginItem::On, true, true),
        (None, LoginItem::On, true, false),
        (None, LoginItem::Off, true, true),
        (Some(false), LoginItem::Off, false, false),
    ] {
        let mut rig = Rig::new(!done);
        rig.system.0.borrow_mut().at_login = at_login;
        rig.system.0.borrow_mut().login = login;
        rig.app.start(rig.now);
        rig.pump();
        rig.send(Msg::Checked(files(FileState::Ok)));
        let what = (at_login, login, done);
        assert_eq!(rig.settings.0.borrow().shown, opens, "{what:?}");
        // Until the setup is finished it shows itself instead.
        assert_eq!(rig.window.0.borrow().state.is_some(), !done, "{what:?}");
    }
}

#[test]
fn a_start_just_after_logging_in_opens_nothing_while_open_at_login_is_on() {
    use app_settings::opens_at_start;
    let ago = |seconds| Some(Duration::from_secs(seconds));
    // (what the system says of the start, the login item, the age of the login) and whether the settings open.
    for (at_login, login, since, opens) in [
        // macOS may not mark a login item that an app registered itself.
        (Some(false), LoginItem::On, ago(0), false),
        (Some(false), LoginItem::On, ago(119), false),
        (None, LoginItem::On, ago(5), false),
        (Some(false), LoginItem::On, ago(120), true),
        (Some(false), LoginItem::On, ago(86_400), true),
        // Whoever opens it just after logging in, with nothing set to open it, asked for it.
        (Some(false), LoginItem::Off, ago(5), true),
        (Some(false), LoginItem::NeedsApproval, ago(5), true),
        // Without the age it is as before.
        (Some(false), LoginItem::On, None, true),
        // The mark is still believed, however long ago the login was.
        (Some(true), LoginItem::On, ago(86_400), false),
    ] {
        assert_eq!(
            opens_at_start(at_login, login, since),
            opens,
            "{at_login:?} {login:?} {since:?}"
        );
    }

    // Through the app.
    for (seconds, opens) in [(30, false), (3600, true)] {
        let mut rig = Rig::new(false);
        {
            let mut system = rig.system.0.borrow_mut();
            system.at_login = Some(false);
            system.login = LoginItem::On;
            system.since_login = ago(seconds);
        }
        rig.app.start(rig.now);
        rig.pump();
        assert_eq!(rig.settings.0.borrow().shown, opens, "{seconds}");
    }
}

#[test]
fn where_there_is_no_settings_window_a_start_opens_nothing() {
    let mut rig = Rig::new(false);
    rig.app.has_settings = false;
    rig.system.0.borrow_mut().at_login = Some(false);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    assert!(!rig.settings.0.borrow().shown);
    // And opening it again shows the setup window, as before.
    rig.app.file_finish_setup();
    rig.send(Msg::OpenedAgain);
    assert!(rig.window.0.borrow().state.is_some());
    assert!(!rig.settings.0.borrow().shown);
}

#[test]
fn opening_it_again_shows_what_there_is_to_show() {
    use app_settings::{Reopen, on_reopen};
    for (quitting, due, open, what) in [
        (false, false, false, Reopen::Settings),
        (false, true, false, Reopen::Setup),
        (false, false, true, Reopen::Setup),
        (false, true, true, Reopen::Setup),
        (true, false, false, Reopen::Nothing),
        (true, true, true, Reopen::Nothing),
    ] {
        assert_eq!(
            on_reopen(quitting, due, open),
            what,
            "{quitting} {due} {open}"
        );
    }

    // Setup finished: the settings, and again brought forward.
    let mut rig = Rig::ready();
    rig.app.file_finish_setup();
    rig.send(Msg::OpenedAgain);
    rig.send(Msg::OpenedAgain);
    assert_eq!(rig.settings.0.borrow().opened, 2);
    assert!(rig.window.0.borrow().state.is_none());

    // A guide is up: that comes forward.
    rig.app.open_guide(Permission::Paste, true);
    rig.send(Msg::OpenedAgain);
    assert_eq!(rig.settings.0.borrow().opened, 2);

    // Never finished: the setup.
    let mut rig = Rig::ready();
    rig.send(Msg::OpenedAgain);
    assert!(rig.window.0.borrow().state.is_some());
    assert!(!rig.settings.0.borrow().shown);

    // Quitting: nothing.
    let mut rig = Rig::ready();
    rig.app.file_finish_setup();
    rig.press();
    rig.advance(1000);
    rig.release();
    rig.send(Msg::Menu(Action::Quit));
    assert!(!rig.app.finished(), "a text is still being written");
    rig.send(Msg::OpenedAgain);
    assert!(!rig.settings.0.borrow().shown);
    rig.send(Msg::Settings(SettingsClick::ShowMeHow {
        what: Permission::Paste,
        adding: true,
    }));
    assert!(
        rig.window.0.borrow().state.is_none(),
        "no window while quitting"
    );
}

#[test]
fn quitting_closes_the_settings_window() {
    let mut rig = with_settings();
    click(&mut rig, SettingsClick::Quit);
    assert!(rig.app.finished());
    assert!(!rig.settings.0.borrow().shown);
}

#[test]
fn with_everything_well_it_says_ready_and_how_to_talk() {
    let mut rig = Rig::ready();
    rig.system.0.borrow_mut().allowed = vec!["Mail".into(), "Notes".into(), "Safari".into()];
    rig.send(Msg::Microphones(vec![built_in_mic("Desk Microphone")]));
    rig.send(Msg::Menu(Action::Settings));
    let state = shown(&rig);
    assert_eq!(state.heading, "Ready to talk");
    let keys = KeySpec::default().label();
    assert_eq!(
        state.sentence.as_deref(),
        Some(format!("Hold {keys}, speak, let go.").as_str())
    );
    assert_eq!((state.needs, state.ready), (0, true));
    assert!(state.cards.is_empty());
    assert_eq!(titles(&state.rows), ["Microphone", "Pasting", "Languages"]);
    assert_eq!(body(&state.rows, "Microphone"), "Allowed. Desk Microphone.");
    assert_eq!(
        body(&state.rows, "Pasting"),
        "macOS lists Mail, Notes and Safari as allowed, of the apps open now. Elsewhere press \u{2318}V."
    );
    assert_eq!(
        button_of(&state.rows, "Pasting"),
        (
            "Add Apps\u{2026}",
            &SettingsClick::ShowMeHow {
                what: Permission::Paste,
                adding: true
            }
        )
    );
    assert_eq!(
        body(&state.rows, "Languages"),
        "English, Telugu and Hindi are downloaded."
    );
    let box_ = state.try_box.as_ref().expect("a box");
    assert_eq!(box_.prompt, format!("Try it: hold {keys} and speak"));
    assert!(box_.words.is_none());
    assert_eq!(state.microphone.shown, "Automatic (Desk Microphone)");
    assert_eq!(state.listen.shown, "Automatic");
    assert_eq!(state.dictionary, "No words yet");
    assert_eq!(
        state.version,
        format!("Dhvani {}", env!("CARGO_PKG_VERSION"))
    );
    assert!(!state.whats_new && !state.licences);
}

fn built_in_mic(name: &str) -> Microphone {
    Microphone {
        id: "built-in".into(),
        name: name.into(),
        transport: dhvani_audio::Transport::BuiltIn,
        is_default: true,
    }
}

#[test]
fn pasting_says_only_what_has_been_seen_or_listed() {
    use app_settings::{Pasting, pasting};
    let apps = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
    let say_of = |per_app, trusted, allowed: &[&str], arrived: &[&str], missed| {
        let (allowed, arrived) = (apps(allowed), apps(arrived));
        let (needs, notice) = pasting(&Pasting {
            per_app,
            trusted,
            allowed: &allowed,
            arrived: &arrived,
            missed,
        });
        let button = notice.button.map(|b| b.0).unwrap_or_default();
        (needs, notice.body, button)
    };
    let row = |body: &str, button: &str| (false, body.to_owned(), button.to_owned());
    // Nothing allowed is a choice, and never needs anybody.
    assert_eq!(
        say_of(true, false, &[], &[], None),
        row(
            "You press \u{2318}V yourself after speaking.",
            "Show Me How\u{2026}"
        )
    );
    assert_eq!(
        say_of(true, true, &[], &[], None),
        row("macOS lists none of the apps open now.", "Add Apps\u{2026}")
    );
    // An app macOS names counts, whatever it says of them all.
    assert_eq!(
        say_of(true, false, &["Notes"], &[], None),
        row(
            "macOS lists Notes as allowed, of the apps open now. Elsewhere press \u{2318}V.",
            "Add Apps\u{2026}"
        )
    );
    // Before 27.3 one switch covers every app: no list of them.
    assert_eq!(
        say_of(false, true, &["Mail", "Notes"], &[], None),
        row("macOS lists Dhvani as allowed.", "Add Apps\u{2026}")
    );
    assert_eq!(
        say_of(false, false, &["Mail"], &[], None),
        row(
            "You press \u{2318}V yourself after speaking.",
            "Show Me How\u{2026}"
        )
    );
    // What has arrived comes first, and then the others.
    assert_eq!(
        say_of(true, true, &["Mail", "Notes"], &["Notes"], None),
        row(
            "Pasted into Notes. macOS lists Mail as allowed, of the apps open now. Elsewhere press \u{2318}V.",
            "Add Apps\u{2026}"
        )
    );
    assert_eq!(
        say_of(true, true, &["Notes"], &["Notes"], None),
        row(
            "Pasted into Notes. macOS lists none of the other apps open now.",
            "Add Apps\u{2026}"
        )
    );
    // A paste that did not arrive needs the person, whatever else did.
    assert_eq!(
        say_of(true, true, &["Mail"], &["Mail"], Some("Notes")),
        (
            true,
            "Nothing was pasted into Notes. Is it set to Always?".to_owned(),
            "Show Me How\u{2026}".to_owned()
        )
    );
    assert_eq!(
        say_of(false, true, &[], &[], Some("Notes")).1,
        "Nothing was pasted into Notes."
    );
    // Many names are counted, not listed.
    assert_eq!(
        say_of(true, true, &["A", "B", "C", "D", "E"], &[], None).1,
        "macOS lists A, B, C and 2 more as allowed, of the apps open now. Elsewhere press \u{2318}V."
    );
}

#[test]
fn a_paste_that_did_not_arrive_is_the_one_thing_that_needs_the_person() {
    let mut rig = with_settings();
    rig.system.0.borrow_mut().front = Some(AppId("Notes".into()));
    rig.settings.0.borrow_mut().front = false;
    rig.inserter.0.borrow_mut().next = FakePaste::Blocked(Reason::NotRead);
    rig.dictate();
    rig.answer("hello");
    let state = shown(&rig);
    assert_eq!(state.heading, "One thing needs you");
    assert_eq!(titles(&state.cards), ["Pasting"]);
    assert!(
        state
            .sentence
            .as_deref()
            .is_some_and(|s| s.starts_with("You can still talk"))
    );
    assert!(state.try_box.is_some());
    assert!(!state.ready);
}

#[test]
fn a_paste_by_hand_does_not_count_as_arrived() {
    let mut rig = with_settings();
    rig.system.0.borrow_mut().front = Some(AppId("Notes".into()));
    rig.settings.0.borrow_mut().front = false;
    rig.inserter.0.borrow_mut().next = FakePaste::Blocked(Reason::KeysHeld);
    rig.dictate();
    rig.answer("hello");
    rig.inserter.0.borrow_mut().read_waiting();
    rig.pump();
    let paste = body(&shown(&rig).rows, "Pasting").to_owned();
    assert!(!paste.contains("Pasted into"), "{paste}");

    rig.inserter.0.borrow_mut().next = FakePaste::Reads(OldClipboard::Restored);
    rig.advance(10_000);
    rig.dictate();
    rig.answer("hello");
    let paste = body(&shown(&rig).rows, "Pasting").to_owned();
    assert!(paste.starts_with("Pasted into Notes."), "{paste}");
}

#[test]
fn the_microphone_that_is_refused_or_not_asked_is_a_card_and_stops_the_try_box() {
    for (access, words) in [
        (Access::Denied, "macOS does not let Dhvani use it."),
        (Access::NotAsked, "macOS has not asked yet."),
    ] {
        let mut rig = with_settings();
        rig.permissions.0.borrow_mut().report.microphone = access;
        rig.send(Msg::Look);
        let state = shown(&rig);
        assert_eq!(state.heading, "One thing needs you", "{access:?}");
        assert!(body(&state.cards, "Microphone").starts_with(words));
        assert_eq!(
            button_of(&state.cards, "Microphone").1,
            &SettingsClick::ShowMeHow {
                what: Permission::Microphone,
                adding: false
            }
        );
        assert!(state.try_box.is_none(), "{access:?}");
        assert!(state.sentence.is_none(), "{access:?}");
        assert!(!titles(&state.rows).contains(&"Microphone"));
    }
}

#[test]
fn a_taken_key_is_named_and_the_one_that_works_is_the_one_to_hold() {
    let mut rig = with_settings();
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    click(&mut rig, SettingsClick::Key(other));
    let state = shown(&rig);
    let (new, old) = (other.label(), KeySpec::default().label());
    assert_eq!(state.heading, "One thing needs you");
    assert_eq!(
        body(&state.cards, "Key"),
        format!("Another app uses {new}. Still using {old}.")
    );
    assert_eq!(
        button_of(&state.cards, "Key"),
        ("Choose Another Key", &SettingsClick::ChooseKey)
    );
    // One key is named to hold, and it is the one that works.
    assert_eq!(
        state.sentence.as_deref(),
        Some(format!("You can still talk: hold {old}.").as_str())
    );
    assert_eq!(
        state.try_box.expect("a box").prompt,
        format!("Try it: hold {old} and speak")
    );
    assert_eq!(rig.app.settings().hotkey, KeySpec::default());

    // With none bound at all there is nothing to hold.
    let mut rig = Rig::new(false);
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(KeySpec::default()));
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    rig.loaded();
    rig.send(Msg::Menu(Action::Settings));
    let state = shown(&rig);
    assert_eq!(
        body(&state.cards, "Key"),
        format!("Another app uses {old}.")
    );
    assert!(state.sentence.is_none() && state.try_box.is_none());
}

#[test]
fn a_single_button_needs_no_permission() {
    let mut rig = with_settings();
    let button: KeySpec = "Fn".parse().expect("a key");
    click(&mut rig, SettingsClick::Key(button));
    click(&mut rig, SettingsClick::Front);
    let state = shown(&rig);
    assert!(
        state.cards.is_empty() && state.key_note.is_none(),
        "{}",
        state.heading
    );
    assert_eq!(state.heading, "Ready to talk");
    assert_eq!(rig.app.status(), (say::ready(&button.label()), false));
}

#[test]
fn a_key_from_the_file_that_cannot_be_had_has_not_been_felt() {
    let mut rig = Rig::ready();
    rig.press();
    rig.release();
    rig.advance(10_000);
    assert!(rig.app.setup_state().key_felt);
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    edit_settings(&mut rig, "RightOption", "Ctrl+Shift+Space");
    assert!(!rig.app.setup_state().key_felt);
    // The key still bound is not the one the file names, so pressing it proves nothing about that one.
    rig.press();
    rig.release();
    assert!(!rig.app.setup_state().key_felt);
}

// --- every sentence rests on what is so now ------------------------------------------------------------------

/// Nothing on the left side offers to be spoken to.
fn says_no_talking(state: &SettingsState) {
    assert!(state.sentence.is_none(), "{:?}", state.sentence);
    assert!(state.try_box.is_none() && !state.ready, "{}", state.heading);
    assert_ne!(state.heading, "Ready to talk");
}

#[test]
fn with_no_microphone_that_can_hear_nothing_says_to_talk() {
    let mut rig = with_settings();
    assert_eq!(shown(&rig).heading, "Ready to talk");
    rig.send(Msg::Microphones(Vec::new()));
    let state = shown(&rig);
    says_no_talking(&state);
    assert_eq!(state.heading, "One thing needs you");
    assert_eq!(
        body(&state.cards, "Microphone"),
        "No microphone is connected."
    );
    assert!(!titles(&state.rows).contains(&"Microphone"));
    // The menu's first line says the same.
    assert_eq!(rig.app.status(), (say::NO_MICROPHONE.to_owned(), true));
    assert_eq!(rig.app.icon(), IconState::Attention);

    // The one inside a shut Mac is listed and hears nothing.
    let mut shut = built_in_mic("Built-in");
    shut.transport = dhvani_audio::Transport::LidClosed;
    rig.send(Msg::Microphones(vec![shut]));
    let state = shown(&rig);
    says_no_talking(&state);
    assert_eq!(body(&state.cards, "Microphone"), say::LID_SHUT);

    rig.send(Msg::Microphones(vec![built_in_mic("Desk Microphone")]));
    assert_eq!(shown(&rig).heading, "Ready to talk");
}

#[test]
fn before_the_microphones_are_listed_nothing_is_said_of_them() {
    let mut rig = Rig::new(false);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Checked(files(FileState::Ok)));
    rig.loaded();
    rig.send(Msg::Menu(Action::Settings));
    let state = shown(&rig);
    says_no_talking(&state);
    assert_eq!(state.heading, "Getting ready\u{2026}");
    assert!(state.cards.is_empty(), "none is not known to be none");
    rig.send(Msg::Microphones(vec![built_in_mic("Desk Microphone")]));
    assert_eq!(shown(&rig).heading, "Ready to talk");
}

#[test]
fn the_key_put_back_in_the_file_takes_the_complaint_with_it() {
    let mut rig = with_settings();
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(other));
    edit_settings(&mut rig, "RightOption", "Ctrl+Shift+Space");
    assert_eq!(shown(&rig).heading, "One thing needs you");
    edit_settings(&mut rig, "Ctrl+Shift+Space", "RightOption");
    let state = shown(&rig);
    assert!(state.cards.is_empty() && state.key_note.is_none());
    assert_eq!(state.heading, "Ready to talk");
    assert_eq!(rig.app.icon(), IconState::Ready);
}

fn taken(rig: &mut Rig, keys: KeySpec) {
    rig.hotkeys.0.borrow_mut().refuse = Some(HotkeyError::Taken(keys));
}

fn let_go(rig: &mut Rig) {
    rig.hotkeys.0.borrow_mut().refuse = None;
}

#[test]
fn only_the_key_the_settings_hold_is_tried_again() {
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    // Picked in the window and refused: it is not taken up later, however free it has become.
    let mut rig = with_settings();
    taken(&mut rig, other);
    click(&mut rig, SettingsClick::Key(other));
    assert_eq!(shown(&rig).needs, 1);
    let_go(&mut rig);
    click(&mut rig, SettingsClick::Front);
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(KeySpec::default()));
    click(&mut rig, SettingsClick::Closed);
    rig.send(Msg::Menu(Action::Settings));
    assert_eq!(shown(&rig).needs, 0, "{}", shown(&rig).heading);
    assert_eq!(rig.app.settings().hotkey, KeySpec::default());
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(KeySpec::default()));

    // Named by the file: that one the person chose, and the window coming to the front is enough.
    let mut rig = with_settings();
    taken(&mut rig, other);
    edit_settings(&mut rig, "RightOption", "Ctrl+Shift+Space");
    click(&mut rig, SettingsClick::Front);
    assert_eq!(shown(&rig).needs, 1, "still taken");
    let_go(&mut rig);
    click(&mut rig, SettingsClick::Front);
    assert_eq!(shown(&rig).needs, 0, "{}", shown(&rig).heading);
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(other));

    // Not while the key is being held to talk.
    let mut rig = with_settings();
    taken(&mut rig, other);
    edit_settings(&mut rig, "RightOption", "Ctrl+Shift+Space");
    rig.press();
    let_go(&mut rig);
    click(&mut rig, SettingsClick::Front);
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(KeySpec::default()));
}

#[test]
fn a_key_picked_and_refused_is_forgotten_with_the_window() {
    let other: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    let third: KeySpec = "Ctrl+Alt+Space".parse().expect("a key");
    let refused = |rig: &mut Rig| {
        taken(rig, other);
        click(rig, SettingsClick::Key(other));
        assert!(!body(&shown(rig).cards, "Key").is_empty());
    };
    // It stays while the window is up, and goes with it, from the menu too.
    let mut rig = with_settings();
    refused(&mut rig);
    click(&mut rig, SettingsClick::Front);
    assert_eq!(shown(&rig).needs, 1);
    assert!(rig.app.status().1);
    click(&mut rig, SettingsClick::Closed);
    assert!(!rig.app.status().1, "{}", rig.app.status().0);

    // Another key picked takes its place.
    let mut rig = with_settings();
    refused(&mut rig);
    let_go(&mut rig);
    click(&mut rig, SettingsClick::Key(third));
    assert_eq!(shown(&rig).needs, 0, "{}", shown(&rig).heading);
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(third));

    // The file read again.
    let mut rig = with_settings();
    refused(&mut rig);
    edit_settings(&mut rig, "remove_fillers = true", "remove_fillers = false");
    assert_eq!(shown(&rig).needs, 0, "{}", shown(&rig).heading);

    // One picked somewhere else, with this window closed, is not brought into it.
    let mut rig = Rig::ready();
    taken(&mut rig, other);
    rig.send(Msg::Menu(Action::Key(other)));
    rig.send(Msg::Menu(Action::Settings));
    assert_eq!(shown(&rig).needs, 0, "{}", shown(&rig).heading);
}

#[test]
fn the_settings_own_key_is_still_said_to_be_taken_once_a_picked_one_is_forgotten() {
    let own: KeySpec = "Ctrl+Shift+Space".parse().expect("a key");
    let picked: KeySpec = "Ctrl+Alt+Space".parse().expect("a key");
    let mut rig = with_settings();
    taken(&mut rig, own);
    edit_settings(&mut rig, "RightOption", "Ctrl+Shift+Space");
    taken(&mut rig, picked);
    click(&mut rig, SettingsClick::Key(picked));
    let says = |rig: &Rig, keys: KeySpec| body(&shown(rig).cards, "Key").contains(&keys.label());
    assert!(says(&rig, picked), "{}", body(&shown(&rig).cards, "Key"));
    // A second try of the file's key that fails leaves what is said alone while the window is up.
    taken(&mut rig, own);
    click(&mut rig, SettingsClick::Front);
    assert!(says(&rig, picked), "{}", body(&shown(&rig).cards, "Key"));
    click(&mut rig, SettingsClick::Closed);
    // The menu names the key in the settings whatever its state, so the whole line is asked for.
    let kept = say::key_kept(&own.label(), &KeySpec::default().label());
    assert_eq!(rig.app.status(), (kept, true));
    rig.send(Msg::Menu(Action::Settings));
    assert!(says(&rig, own), "{}", body(&shown(&rig).cards, "Key"));
}

#[test]
fn nothing_about_pasting_outlives_the_permission() {
    use app_settings::{Pasting, pasting};
    let notes = ["Notes".to_owned()];
    for (arrived, missed) in [
        (&notes[..0], Some("Notes")),
        (&notes[..], None),
        (&notes[..], Some("Mail")),
    ] {
        let (needs, notice) = pasting(&Pasting {
            per_app: true,
            trusted: false,
            allowed: &[],
            arrived,
            missed,
        });
        assert!(!needs, "{}", notice.body);
        assert_eq!(notice.body, "You press \u{2318}V yourself after speaking.");
    }
}

#[test]
fn with_one_language_listened_for_it_is_that_one_that_must_be_ready() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files_without(&[Lang::TELUGU])));
    speech_answers(&mut rig, &[Lang::ENGLISH, Lang::HINDI]);
    rig.send(Msg::Menu(Action::Settings));
    // English and Hindi still serve while any language is listened for.
    assert!(shown(&rig).sentence.is_some(), "{}", shown(&rig).heading);
    click(&mut rig, SettingsClick::Listen(Some(Lang::TELUGU)));
    says_no_talking(&shown(&rig));
}

#[test]
fn an_entry_taken_out_of_the_dictionary_is_not_named_any_more() {
    let mut rig = with_settings();
    edit_settings(&mut rig, "dictionary = []", "dictionary = [\"the\"]");
    rig.send(Msg::Speech(SpeechEvent::Dictionary(vec![(
        0,
        NoEffect::KnownWord,
    )])));
    assert!(shown(&rig).ignored_words.is_some());
    // The engine has not answered for the new list yet.
    edit_settings(&mut rig, "dictionary = [\"the\"]", "dictionary = []");
    assert_eq!(shown(&rig).ignored_words, None);
    assert!(!rig.app.menu().text().contains("dictionary:"));
}

#[test]
fn what_only_the_system_knows_is_asked_again_while_the_window_is_up() {
    let mut rig = with_settings();
    let listed = rig.system.0.borrow().listed;
    // Allowed since the window came up, with nothing to say so.
    rig.system.0.borrow_mut().allowed = vec!["Notes".to_owned()];
    rig.advance(2_100);
    assert!(rig.system.0.borrow().listed > listed, "the microphones");
    assert!(body(&shown(&rig).rows, "Pasting").contains("Notes"));
    rig.permissions.0.borrow_mut().report.microphone = Access::Denied;
    rig.advance(2_100);
    assert_eq!(shown(&rig).heading, "One thing needs you");

    // And not once it is closed: an idle app has no timer.
    click(&mut rig, SettingsClick::Closed);
    assert_eq!(rig.app.wake_at(), None);
    let listed = rig.system.0.borrow().listed;
    rig.advance(10_000);
    assert_eq!(rig.system.0.borrow().listed, listed);
}

#[test]
fn the_languages_say_what_is_wrong_with_them_and_what_can_be_done() {
    let settings_for = |found| {
        let mut rig = Rig::looking();
        rig.send(Msg::Checked(found));
        speech_answers(&mut rig, &[Lang::ENGLISH, Lang::TELUGU]);
        rig.send(Msg::Menu(Action::Settings));
        rig
    };
    // Nothing downloaded at all.
    let rig = settings_for(files_without(&Lang::DEFAULTS));
    let state = shown(&rig);
    assert_eq!(
        body(&state.cards, "Languages"),
        "No language is downloaded."
    );
    assert_eq!(
        button_of(&state.cards, "Languages"),
        ("Download\u{2026}", &SettingsClick::Download)
    );
    assert!(state.languages.iter().all(|l| !l.ready));

    // One of them is not.
    let mut rig = settings_for(files_without(&[Lang::HINDI]));
    let state = shown(&rig);
    assert_eq!(body(&state.cards, "Languages"), "Hindi is not downloaded.");
    assert!(state.try_box.is_some(), "the others can be tried");
    let ready: Vec<bool> = state.languages.iter().take(3).map(|l| l.ready).collect();
    assert_eq!(ready, [true, true, false]);

    // Its download opens the first step of the setup.
    click(&mut rig, SettingsClick::Download);
    assert_eq!(window_state(&rig).step, SetupStep::Languages);
}

#[test]
fn a_download_is_shown_with_a_bar_and_one_that_stops_can_be_tried_again() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files_without(&[Lang::HINDI])));
    speech_answers(&mut rig, &[Lang::ENGLISH, Lang::TELUGU]);
    rig.send(Msg::Menu(Action::Settings));
    click(&mut rig, SettingsClick::RetryDownload);
    assert_eq!(rig.store.0.borrow().fetches.len(), 1);
    let pack = pack_of(Lang::HINDI);
    let size = catalog().pack_for(Lang::HINDI).expect("a pack").bytes;
    let part = DownloadState {
        file: pack.clone(),
        languages: vec![Lang::HINDI],
        done: size / 2,
        total: size,
        status: DownloadStatus::Fetching,
    };
    rig.send(Msg::Fetched(1, part.clone()));
    let state = shown(&rig);
    assert_eq!(body(&state.rows, "Languages"), "Downloading Hindi, 50%");
    assert!(state.rows.iter().any(|r| r.bar.is_some()));
    assert!(state.cards.is_empty(), "nothing to do while it runs");
    click(&mut rig, SettingsClick::RetryDownload);
    assert_eq!(rig.store.0.borrow().fetches.len(), 1, "one at a time");

    let error = DownloadError::Network("could not connect".into());
    let status = DownloadStatus::Stopped(error.clone());
    rig.send(Msg::Fetched(1, DownloadState { status, ..part }));
    rig.send(Msg::FetchEnded(1, Some(error)));
    let state = shown(&rig);
    let whole = size.saturating_add(500_000) / 1_000_000;
    assert_eq!(
        body(&state.cards, "Hindi"),
        format!(
            "The download stopped at {} of {whole} MB. It carries on from there.",
            size / 2 / 1_000_000
        )
    );
    assert_eq!(
        button_of(&state.cards, "Hindi"),
        ("Try Again", &SettingsClick::RetryDownload)
    );
    click(&mut rig, SettingsClick::RetryDownload);
    assert_eq!(rig.store.0.borrow().fetches.len(), 2);
}

#[test]
fn newer_files_are_offered_and_an_update_that_stops_is_said() {
    let mut rig = with_telugu_outdated();
    rig.send(Msg::Menu(Action::Settings));
    let state = shown(&rig);
    assert_eq!(
        body(&state.rows, "Speech files"),
        "Newer speech files are available."
    );
    let (words, click_) = button_of(&state.rows, "Speech files");
    assert!(
        words.starts_with("Update, ") && words.ends_with(" MB"),
        "{words}"
    );
    assert_eq!(click_, &SettingsClick::Update);
    assert_eq!(state.cards.len(), 0, "the old one serves");

    click(&mut rig, SettingsClick::Update);
    assert_eq!(rig.store.0.borrow().fetches.len(), 1);
    assert_eq!(body(&shown(&rig).rows, "Speech files"), say::UPDATING);

    let error = DownloadError::Network("could not connect".into());
    rig.send(Msg::FetchEnded(1, Some(error)));
    let state = shown(&rig);
    assert_eq!(body(&state.rows, "Speech files"), say::UPDATE_FAILED);
    assert!(state.note.is_none(), "said once");
    // Coming back to the window does not take the sentence away.
    click(&mut rig, SettingsClick::Front);
    assert_eq!(body(&shown(&rig).rows, "Speech files"), say::UPDATE_FAILED);
}

#[test]
fn what_is_said_into_the_window_goes_into_its_box() {
    let mut rig = with_settings();
    rig.system.0.borrow_mut().front = Some(AppId("Notes".into()));
    rig.dictate();
    // Wherever the person is by then.
    rig.settings.0.borrow_mut().front = false;
    rig.answer("into the box");
    let words = shown(&rig).try_box.expect("a box").words;
    // With the space that ends every dictation.
    assert_eq!(words.expect("words").char_count(), "into the box ".len());
    assert!(rig.inserter.0.borrow().inserted.is_empty(), "typed nowhere");

    // Closed before the words arrive: kept for the person to paste, and forgotten by the window.
    let mut rig = with_settings();
    rig.dictate();
    rig.settings.0.borrow_mut().shown = false;
    click(&mut rig, SettingsClick::Closed);
    rig.answer("too late");
    assert!(rig.inserter.0.borrow().inserted.is_empty());
    assert_eq!(rig.inserter.0.borrow().copied.len(), 1);
    rig.send(Msg::Menu(Action::Settings));
    assert!(shown(&rig).try_box.expect("a box").words.is_none());

    // With the window behind others, words go where they always go.
    let mut rig = with_settings();
    rig.settings.0.borrow_mut().front = false;
    rig.dictate();
    rig.answer("elsewhere");
    assert_eq!(rig.inserter.0.borrow().inserted.len(), 1);
    assert!(shown(&rig).try_box.expect("a box").words.is_none());
}

#[test]
fn each_control_changes_what_it_names() {
    let mut rig = with_settings();
    click(&mut rig, SettingsClick::Language(Lang::HINDI, false));
    assert_eq!(rig.app.settings().languages, [Lang::ENGLISH, Lang::TELUGU]);
    // A click from a picture older than the settings does not switch it back.
    click(&mut rig, SettingsClick::Language(Lang::HINDI, false));
    assert_eq!(rig.app.settings().languages.len(), 2);
    click(&mut rig, SettingsClick::Listen(Some(Lang::TELUGU)));
    assert_eq!(rig.app.settings().forced, Some(Lang::TELUGU));
    assert_eq!(shown(&rig).listen.shown, "Telugu Only");
    click(&mut rig, SettingsClick::FollowPause(false));
    assert_eq!(rig.app.settings().mixing, Mixing::Off);
    click(&mut rig, SettingsClick::LeaveOutFillers(false));
    assert!(!rig.app.settings().remove_fillers);
    assert!(!shown(&rig).remove_fillers);
    click(&mut rig, SettingsClick::PutBack(false));
    assert!(!rig.app.settings().restore_clipboard);
    click(&mut rig, SettingsClick::OpenAtLogin(true));
    assert!(rig.app.settings().launch_at_login);
    assert_eq!(shown(&rig).login, Some(true));
    let device = MicChoice::Device("built-in".into());
    rig.send(Msg::Microphones(vec![built_in_mic("Desk Microphone")]));
    click(&mut rig, SettingsClick::Microphone(device.clone()));
    assert_eq!(rig.app.settings().microphone, device);
    assert_eq!(shown(&rig).microphone.shown, "Desk Microphone");
    // Unplugged: it says which one is used instead.
    rig.send(Msg::Microphones(Vec::new()));
    assert_eq!(shown(&rig).microphone.shown, "Not connected");
    let key: KeySpec = "Alt+Shift+D".parse().expect("a key");
    click(&mut rig, SettingsClick::Key(key));
    assert_eq!(rig.app.settings().hotkey, key);
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(key));

    click(&mut rig, SettingsClick::SettingsFile);
    click(&mut rig, SettingsClick::EditDictionary);
    assert_eq!(rig.system.0.borrow().opened, vec![rig.config.clone(); 2]);
    click(&mut rig, SettingsClick::Update);
    assert!(rig.store.0.borrow().fetches.is_empty() || rig.app.downloading);

    click(&mut rig, SettingsClick::AddLanguage);
    let setup = window_state(&rig);
    assert_eq!(setup.step, SetupStep::Languages);
    assert!(setup.languages.len() > 3, "every language there is");
}

#[test]
fn a_show_me_how_opens_the_guide_at_what_it_is_about() {
    // The guide has a page of its own for the microphone and one for the clipboard. Windows has no guide.
    let (microphone, clipboard) = if cfg!(windows) {
        (SetupStep::FirstWords, SetupStep::Pasting)
    } else {
        (SetupStep::Microphone, SetupStep::Clipboard)
    };
    for (what, adding, step) in [
        (Permission::Paste, true, SetupStep::Pasting),
        (Permission::ReadClipboard, false, clipboard),
        (Permission::Microphone, false, microphone),
    ] {
        let mut rig = with_settings();
        click(&mut rig, SettingsClick::ShowMeHow { what, adding });
        let state = window_state(&rig);
        assert_eq!((state.step, state.adding), (step, adding), "{what:?}");
    }
}

#[test]
fn the_box_about_the_clipboard_asks_once_and_then_opens_the_page() {
    let mut rig = with_settings();
    rig.permissions.0.borrow_mut().report.read_clipboard = Access::NotAsked;
    click(&mut rig, SettingsClick::PutBack(true));
    assert_eq!(
        rig.permissions.0.borrow().asked,
        vec![(Permission::ReadClipboard, None)]
    );
    rig.permissions.0.borrow_mut().report.read_clipboard = Access::Denied;
    click(
        &mut rig,
        SettingsClick::OpenSettings(Permission::ReadClipboard),
    );
    assert_eq!(
        *rig.permissions.0.borrow().opened.borrow(),
        vec![Permission::ReadClipboard]
    );
    assert_eq!(shown(&rig).read_clipboard, Access::Denied);
}

#[test]
fn the_files_beside_the_app_are_linked_only_when_they_are_there() {
    let mut rig = Rig::new(false);
    let notices = rig.config.with_file_name("THIRD-PARTY.md");
    let changes = rig.config.with_file_name("CHANGELOG.md");
    std::fs::write(&changes, "# Changes").expect("written");
    rig.app.notices = Some(notices.clone());
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Menu(Action::Settings));
    let state = shown(&rig);
    assert!(state.whats_new && state.licences);
    click(&mut rig, SettingsClick::WhatsNew);
    click(&mut rig, SettingsClick::Licences);
    assert_eq!(rig.system.0.borrow().opened, vec![changes, notices]);
}

#[test]
fn the_apps_are_asked_about_when_the_window_opens_or_comes_to_the_front_and_not_kept() {
    let mut rig = Rig::ready();
    rig.system.0.borrow_mut().allowed = vec!["Mail".into()];
    rig.send(Msg::Menu(Action::Settings));
    assert!(body(&shown(&rig).rows, "Pasting").contains("Mail"));
    rig.system.0.borrow_mut().allowed = vec!["Notes".into()];
    rig.send(Msg::Look);
    assert!(
        body(&shown(&rig).rows, "Pasting").contains("Mail"),
        "not asked again"
    );
    click(&mut rig, SettingsClick::Front);
    assert!(body(&shown(&rig).rows, "Pasting").contains("Notes"));
    click(&mut rig, SettingsClick::Closed);
    assert!(rig.app.allowed.is_empty());
}

#[test]
fn a_missed_paste_stands_above_a_language_that_needs_help() {
    let mut rig = Rig::looking();
    rig.send(Msg::Checked(files_without(&[Lang::HINDI])));
    speech_answers(&mut rig, &[Lang::ENGLISH, Lang::TELUGU]);
    rig.send(Msg::Menu(Action::Settings));
    assert_eq!(titles(&shown(&rig).cards), ["Languages"]);
    rig.system.0.borrow_mut().front = Some(AppId("Notes".into()));
    rig.settings.0.borrow_mut().front = false;
    rig.inserter.0.borrow_mut().next = FakePaste::Blocked(Reason::NotRead);
    rig.dictate();
    rig.answer("hello");
    assert_eq!(titles(&shown(&rig).cards), ["Pasting", "Languages"]);
}

#[test]
fn a_window_the_person_closed_is_let_go() {
    let mut rig = with_settings();
    rig.send(Msg::Menu(Action::Settings));
    // As macOS reports it: the window is still there and says it is closing.
    click(&mut rig, SettingsClick::Closed);
    assert_eq!(
        rig.settings.0.borrow().closed,
        1,
        "closed by the app as well"
    );
    rig.send(Msg::Menu(Action::Settings));
    assert!(
        rig.settings.0.borrow().shown,
        "and made again when asked for"
    );
}

#[test]
fn a_note_stays_until_something_is_chosen() {
    let mut rig = with_settings();
    rig.system.0.borrow_mut().login_fails = true;
    click(&mut rig, SettingsClick::OpenAtLogin(true));
    let note = shown(&rig).note.expect("said");
    click(&mut rig, SettingsClick::Front);
    assert_eq!(shown(&rig).note.as_deref(), Some(note.as_str()));
    click(&mut rig, SettingsClick::LeaveOutFillers(false));
    assert!(shown(&rig).note.is_none());
    assert_eq!(
        say::without_place(&say::left_out(Lang::TELUGU, true)),
        "Telugu was left out: it is not loaded."
    );
}

#[path = "guide_tests.rs"]
mod guide_tests;

// --- the old default key, changed once (N8) ------------------------------------------------------------------

#[test]
fn the_single_keys_are_offered_first() {
    let labels: Vec<String> = hotkey_choices(KeySpec::default())
        .iter()
        .map(KeySpec::label)
        .collect();
    #[cfg(target_os = "macos")]
    assert_eq!(
        labels,
        [
            "Right Option",
            "Fn",
            "\u{2325}\u{21e7}Space",
            "\u{2303}\u{21e7}Space",
            "\u{2325}\u{21e7}D"
        ]
    );
    let rig = with_settings();
    let items = shown(&rig).key.items;
    let want = [
        format!("{} true", labels[0]),
        format!("{} false", labels[1]),
        "---".to_owned(),
        say::KEY_SHARED.to_owned(),
        format!("{} false", labels[2]),
        format!("{} false", labels[3]),
        format!("{} false", labels[4]),
    ];
    let got: Vec<String> = items
        .iter()
        .map(|item| match item {
            PopupItem::Choice { label, on, .. } => format!("{label} {on}"),
            PopupItem::Separator => "---".to_owned(),
            PopupItem::Note(note) => note.clone(),
        })
        .collect();
    assert_eq!(got, want);
}

/// What 0.2.0 wrote, with the old default in it.
#[cfg(target_os = "macos")]
const FILE_0_2_0: &str = include_str!("../../core/src/config/config-0.2.0.toml");

/// Started over that file, the files of the languages there and loaded.
#[cfg(target_os = "macos")]
fn started_over_0_2_0(first_run: bool, at_login: bool) -> Rig {
    let mut rig = Rig::over(first_run, Some(FILE_0_2_0));
    rig.system.0.borrow_mut().at_login = Some(at_login);
    rig.app.start(rig.now);
    rig.pump();
    rig.send(Msg::Microphones(vec![built_in_mic("Built-in")]));
    rig.send(Msg::Speech(SpeechEvent::Loaded {
        languages: Vec::new(),
        error: None,
    }));
    rig.send(Msg::Checked(files(FileState::Ok)));
    rig.loaded();
    rig
}

#[cfg(target_os = "macos")]
const IN_THE_WINDOW: &str =
    "Your key is now Right Option. To go back, choose \u{2325}\u{21e7}Space under Key.";

#[cfg(target_os = "macos")]
const IN_THE_MENU: &str = "Your key is now Right Option. To go back, choose \u{2325}\u{21e7}Space \
                           under Key in Settings.";

#[cfg(target_os = "macos")]
#[test]
fn a_start_at_login_that_changes_the_key_says_so_without_taking_the_keyboard() {
    let rig = started_over_0_2_0(false, true);
    {
        let window = rig.settings.0.borrow();
        assert_eq!((window.shown_quietly, window.opened), (1, 0));
    }
    assert_eq!(shown(&rig).note.as_deref(), Some(IN_THE_WINDOW));
    let right: KeySpec = "RightOption".parse().expect("a key");
    assert_eq!(rig.app.settings().hotkey, right);
    assert_eq!(rig.hotkeys.0.borrow().bound, Some(right));
    assert_eq!(
        rig.app.status(),
        (say::ready("Right Option"), false),
        "{}",
        rig.app.status().0
    );
    let menu = rig.app.menu().text();
    assert!(menu.contains(&format!("{IN_THE_MENU} (off)")), "{menu}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_start_by_hand_that_changes_the_key_brings_the_window_to_the_front() {
    let rig = started_over_0_2_0(false, false);
    let window = rig.settings.0.borrow();
    assert_eq!((window.shown_quietly, window.opened), (0, 1));
    let note = window
        .state
        .as_ref()
        .and_then(|state| state.note.as_deref());
    assert_eq!(note, Some(IN_THE_WINDOW));
}

#[cfg(target_os = "macos")]
#[test]
fn the_note_about_the_key_goes_once_another_key_is_picked() {
    let mut rig = started_over_0_2_0(false, true);
    let old: KeySpec = "Alt+Shift+Space".parse().expect("a key");
    click(&mut rig, SettingsClick::Key(old));
    assert_eq!(rig.app.settings().hotkey, old);
    assert_eq!(shown(&rig).note, None);
    let menu = rig.app.menu().text();
    assert!(!menu.contains("Your key is now"), "{menu}");
    // Picked again, it is kept at the next start.
    let text = std::fs::read_to_string(&rig.config).expect("there");
    let opened = SettingsFile::open(rig.config.clone());
    assert_eq!(opened.settings.hotkey, old);
    assert!(!opened.file.key_was_changed());
    assert_eq!(std::fs::read_to_string(&rig.config).expect("there"), text);
}

/// The note about the key stays for the whole session, so it must not stand in the way of what is wrong now: the
/// file's own warning comes first, and the key's note is still said after it.
#[cfg(target_os = "macos")]
#[test]
fn a_mistake_put_into_the_file_is_said_before_the_note_about_the_key() {
    for (mistake, warning) in [
        ("remove_fillers = ", "The settings file has a mistake"),
        ("remove_fillers = \"maybe\"", "Settings file: \u{201c}"),
    ] {
        let mut rig = started_over_0_2_0(false, true);
        edit_settings(&mut rig, "remove_fillers = true", mistake);

        let menu = rig.app.menu().text();
        let lines: Vec<&str> = menu.lines().collect();
        assert!(lines[1].starts_with(warning), "{menu}");
        assert_eq!(lines[2], format!("{IN_THE_MENU} (off)"), "{menu}");

        click(&mut rig, SettingsClick::Front);
        let state = shown(&rig);
        let top = state.note.expect("a warning");
        assert!(top.starts_with(warning), "{top}");
        let under_key = state.key_note.expect("the note about the key");
        assert_eq!(under_key.body, IN_THE_WINDOW);
        assert!(under_key.button.is_none());
        assert!(state.cards.is_empty(), "nothing is amiss with the key");

        // Mended: the key's note is back where it was.
        edit_settings(&mut rig, mistake, "remove_fillers = true");
        click(&mut rig, SettingsClick::Front);
        let state = shown(&rig);
        assert_eq!(state.note.as_deref(), Some(IN_THE_WINDOW));
        assert!(state.key_note.is_none());
    }
}

/// Nor in the way of the menu's other notes.
#[cfg(target_os = "macos")]
#[test]
fn the_note_about_the_key_leaves_room_for_the_menus_other_notes() {
    let mut rig = started_over_0_2_0(false, true);
    rig.system.0.borrow_mut().login = LoginItem::NeedsApproval;
    rig.send(Msg::Look);
    let menu = rig.app.menu().text();
    assert!(menu.contains(say::LOGIN_NEEDS_APPROVAL), "{menu}");
    assert!(menu.contains(IN_THE_MENU), "{menu}");
}

/// With the setup not finished the guide opens or waits, as at any start: no settings window.
#[cfg(target_os = "macos")]
#[test]
fn an_unfinished_setup_keeps_the_settings_window_away() {
    for at_login in [true, false] {
        let rig = started_over_0_2_0(true, at_login);
        let window = rig.settings.0.borrow();
        assert_eq!((window.shown_quietly, window.opened), (0, 0), "{at_login}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_start_that_changes_nothing_shows_nothing_at_login() {
    let other = FILE_0_2_0.replace("Alt+Shift+Space", "Ctrl+Shift+Space");
    let mut rig = Rig::over(false, Some(&other));
    rig.system.0.borrow_mut().at_login = Some(true);
    rig.app.start(rig.now);
    rig.pump();
    let window = rig.settings.0.borrow();
    assert_eq!((window.shown_quietly, window.opened), (0, 0));
    let menu = rig.app.menu().text();
    assert!(!menu.contains("Your key is now"), "{menu}");
}
