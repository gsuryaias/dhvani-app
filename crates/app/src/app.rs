//! The one place where events meet the state machine and its effects become calls. Everything here runs on the
//! main thread, one message at a time; the workers answer with messages. The time comes in with each message,
//! so every rule here is tested with invented times and fake parts.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dhvani_asr::SpeechEvent;
use dhvani_asr::store::FileState;
use dhvani_audio::{Microphone, Transport, pick};
use dhvani_core::machine::Machine;
use dhvani_core::settings_view::{SettingsClick, SettingsState, SettingsWindow};
use dhvani_core::{
    Access, AppId, DownloadError, DownloadState, DownloadStatus, Effect, Event, HotkeyError,
    Hotkeys, Inserted, Inserter, KeySpec, Lang, Mic, MicChoice, MicError, Mixing, OldClipboard,
    Overlay, OverlayState, Permission, PermissionReport, Permissions, Problem, Reason, SessionId,
    Settings, SetupState, SetupStep, SetupWindow, SpeechOptions, Spoken, Utterance,
};
use dhvani_platform::InTheWay;

use crate::icon::IconState;
use crate::menu::{Action, Menu, View};
use crate::messages as say;
use crate::packs::{Packs, Trouble};
use crate::settings::SettingsFile;
use crate::setup::{self, Phase, Setup};
use crate::timings::Records;

/// How long a finished recording waits for the language files to be looked at before the machine is given it
/// anyway. The machine gives up on a recording `MIC_STOP_TIMEOUT` (5 s) after it stopped the microphone, so
/// what is left over is for a device that is slow to stop.
const HOLD: Duration = Duration::from_secs(3);
/// How long after Quit the app waits for the machine to say it is done, before it goes anyway. The machine
/// itself waits less than this for a text that is still being written.
const QUIT_WAIT: Duration = Duration::from_secs(18);
/// How many dictations begun in the practice box are remembered until their text arrives.
const BOXED: usize = 8;
/// How often what only the system knows is asked again while the settings window is up: a microphone pulled out
/// or a permission taken away says nothing by itself.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// Everything that can happen to the app, in one queue.
#[derive(Debug)]
pub enum Msg {
    /// From the microphone, the hotkey, the inserter or the setup window.
    Event(Event),
    Speech(SpeechEvent),
    /// The files were looked at.
    Checked(Vec<(String, FileState)>),
    /// The download of this number reports a file.
    Fetched(u64, DownloadState),
    /// The download of this number ended. An error: it stopped. None: finished, or cancelled.
    FetchEnded(u64, Option<DownloadError>),
    Microphones(Vec<Microphone>),
    Menu(Action),
    /// From the settings window. Only a Mac has one.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Settings(SettingsClick),
    /// Something may have changed outside the app, for example the menu is about to be read.
    Look,
    /// The app was opened again while it runs, also as a second copy.
    OpenedAgain,
    /// From the test socket, in a test build.
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    Control(String, std::sync::mpsc::Sender<String>),
}

/// The speech thread, as the app asks things of it. It answers with [`Msg::Speech`].
pub trait Speech {
    fn transcribe(&self, audio: Utterance, want: SpeechOptions);
    fn set_languages(&self, languages: Vec<Lang>);
    fn check_dictionary(&self, entries: Vec<String>);
}

/// The download worker. It answers with [`Msg::Checked`], [`Msg::Fetched`] and [`Msg::FetchEnded`].
pub trait Store {
    fn check(&mut self, languages: Vec<Lang>);
    /// `number` comes back with every report, so that a cancelled download cannot speak for the next one.
    /// The files of `again` are on disk and are fetched anew.
    fn fetch(&mut self, number: u64, languages: Vec<Lang>, again: Vec<String>);
    fn cancel(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItem {
    On,
    Off,
    /// Switched on, and the system still waits for the user to allow it.
    NeedsApproval,
    Unavailable,
}

/// The guide's window, told also what [`SetupState`] has no room for.
pub trait GuideWindow: SetupWindow {
    /// Given before the state it is drawn with.
    fn in_the_way(&mut self, way: &InTheWay);
}

/// What stands between a press and typed words where the key and the microphone are in order. The menu, the
/// settings window and the guide all ask [`App::language_now`], so that none says ready while another says why
/// not.
#[derive(Clone, Copy)]
enum LanguageNow {
    Downloading(Lang, u8),
    /// Not there, stopped, or would not load, whether or not another language still serves.
    Trouble(Trouble),
    /// Nothing is wrong and nothing can be written yet: the files are being looked at or loaded.
    Loading,
}

/// The rest of the system.
pub trait System {
    fn login_item(&self) -> LoginItem;
    fn set_login_item(&mut self, on: bool) -> Result<(), String>;
    /// In the user's editor.
    fn open_file(&mut self, path: &Path);
    /// Answers with [`Msg::Microphones`].
    fn list_microphones(&mut self);
    /// The app in front, when it is not Dhvani.
    fn front_app(&self) -> Option<AppId>;
    /// A name to show for it.
    fn app_name(&self, app: &AppId) -> Option<String>;
    /// The running apps the system says Dhvani may type into, by the names people know, in the order of the
    /// alphabet. Empty where the system has no such list.
    fn allowed_apps(&self) -> Vec<String>;
    /// The system allows typing into one app at a time (macOS 27.3).
    fn per_app_pasting(&self) -> bool;
    /// Whether the system started Dhvani because Open at Login is on. None: it did not say. Asked while the app
    /// is being started.
    fn started_at_login(&self) -> Option<bool>;
    /// How long ago the person logged in at the screen. None: it cannot be told.
    fn since_login(&self) -> Option<Duration>;
}

pub struct Parts {
    pub mic: Box<dyn Mic>,
    pub hotkeys: Box<dyn Hotkeys>,
    pub inserter: Box<dyn Inserter>,
    pub overlay: Box<dyn Overlay>,
    pub window: Box<dyn GuideWindow>,
    pub settings: Box<dyn SettingsWindow>,
    pub permissions: Box<dyn Permissions>,
    pub speech: Box<dyn Speech>,
    pub store: Box<dyn Store>,
    pub system: Box<dyn System>,
}

/// The keys offered, the single keys first, and the one in use if it is another one.
pub fn hotkey_choices(current: KeySpec) -> Vec<KeySpec> {
    let names: [&str; 5] = if cfg!(windows) {
        [
            "RightControl",
            "Ctrl+Meta",
            "Ctrl+Alt+Space",
            "Ctrl+Shift+Space",
            "Ctrl+Alt+D",
        ]
    } else {
        [
            "RightOption",
            "Fn",
            "Alt+Shift+Space",
            "Ctrl+Shift+Space",
            "Alt+Shift+D",
        ]
    };
    let mut keys: Vec<KeySpec> = names.iter().filter_map(|name| name.parse().ok()).collect();
    if !keys.contains(&current) {
        keys.push(current);
    }
    keys
}

pub struct App {
    machine: Machine,
    /// The list of credits, when it came with the app.
    pub notices: Option<PathBuf>,
    pub(crate) parts: Parts,
    pub(crate) packs: Packs,
    pub(crate) setup: Setup,
    file: SettingsFile,
    pub(crate) records: Records,
    /// Events the app made itself while carrying out effects, in order.
    local: VecDeque<Event>,
    /// Finished recordings waiting for the files to load.
    held: Vec<Event>,
    hold_until: Option<Instant>,
    /// The hotkey that is registered.
    bound: Option<KeySpec>,
    hotkey_error: Option<HotkeyError>,
    /// The same without any key picked since: why the key the settings hold could not be had.
    own_key_error: Option<HotkeyError>,
    pub(crate) recording: Option<SessionId>,
    pub(crate) pill: OverlayState,
    report: PermissionReport,
    microphones: Vec<Microphone>,
    /// The microphones have been listed at least once, so that "none" means none.
    microphones_listed: bool,
    /// When the settings window is next to ask the system again.
    settings_look_at: Option<Instant>,
    login: LoginItem,
    /// The number of the last download started.
    download: u64,
    downloading: bool,
    /// Why the last thing the user chose did not happen.
    action_note: Option<String>,
    /// The dictionary entries the engine was last asked about, and those of them that change nothing.
    asked_words: Vec<String>,
    ignored_words: Vec<String>,
    /// What the setup window was last given.
    shown: Option<(SetupState, InTheWay)>,
    /// The app that had the last dictation, for the question about pasting.
    last_target: Option<AppId>,
    /// The apps a paste of Dhvani's own has arrived in.
    pub(crate) paste_apps: Vec<String>,
    /// The texts with the inserter whose last outcome is not in yet.
    meant: Vec<app_guide::Meant>,
    /// The app that the last paste nothing read was meant for, and its name.
    missed: Option<(AppId, String)>,
    /// The hotkey in use has been pressed.
    key_felt: bool,
    /// The setup window is to be opened once the files have been looked at: at a start before Done was ever
    /// pressed, or because the app was opened again in the meantime.
    open_at_start: bool,
    /// The setup is not finished and its window was kept away, because the system started Dhvani: the icon says
    /// so until the window has been up.
    setup_waits: bool,
    /// The setup window was opened from the settings window, which comes back when the person closes it.
    back_to_settings: bool,
    files_checked: bool,
    /// The box in front at the last key down, if one was.
    press_in: Option<app_settings::TryIn>,
    /// Dictations begun that way: their words go into that box, wherever the user is by then.
    boxed: Vec<(SessionId, app_settings::TryIn)>,
    /// There is a settings window on this system, so that sentences and the menu send people there.
    pub(crate) has_settings: bool,
    /// What the settings window was last given.
    settings_shown: Option<SettingsState>,
    /// The words in its box.
    tried: Option<Spoken>,
    /// The apps the system lists as allowed, as long as the settings window is up.
    allowed: Vec<String>,
    /// The list of what changed, when it came with the app.
    changelog: Option<PathBuf>,
    /// Quit was asked for: the latest time to go.
    quit_by: Option<Instant>,
    /// The languages of the last download.
    fetching: Vec<Lang>,
    /// A recording is being given up for the microphone question, which is not the user cancelling.
    asking_mic: bool,
    /// Languages already said to have been left out of a dictation.
    told_left_out: Vec<Lang>,
    /// The one the pill has still to name, in place of "done".
    pill_left_out: Option<Lang>,
    /// The download under way was started by "Update speech files".
    updating: bool,
    finished: bool,
}

impl App {
    pub fn new(
        parts: Parts,
        packs: Packs,
        file: SettingsFile,
        settings: Settings,
        setup_due: bool,
    ) -> App {
        App {
            machine: Machine::new(settings),
            notices: None,
            parts,
            packs,
            setup: Setup::new(setup_due),
            file,
            records: Records::default(),
            local: VecDeque::new(),
            held: Vec::new(),
            hold_until: None,
            bound: None,
            hotkey_error: None,
            own_key_error: None,
            recording: None,
            pill: OverlayState::Hidden,
            report: PermissionReport::default(),
            microphones: Vec::new(),
            microphones_listed: false,
            settings_look_at: None,
            login: LoginItem::Unavailable,
            download: 0,
            downloading: false,
            action_note: None,
            asked_words: Vec::new(),
            ignored_words: Vec::new(),
            shown: None,
            last_target: None,
            paste_apps: Vec::new(),
            meant: Vec::new(),
            missed: None,
            key_felt: false,
            open_at_start: setup_due,
            setup_waits: false,
            back_to_settings: false,
            files_checked: false,
            press_in: None,
            boxed: Vec::new(),
            has_settings: cfg!(target_os = "macos"),
            settings_shown: None,
            tried: None,
            allowed: Vec::new(),
            changelog: None,
            quit_by: None,
            fetching: Vec::new(),
            asking_mic: false,
            told_left_out: Vec::new(),
            pill_left_out: None,
            updating: false,
            finished: false,
        }
    }

    /// For tests: the setup is finished, as its last button does it.
    #[cfg(test)]
    fn file_finish_setup(&self) {
        self.file.finish_setup();
    }

    pub fn settings(&self) -> &Settings {
        self.machine.settings()
    }

    /// Call once, when the event loop runs.
    pub fn start(&mut self, now: Instant) {
        let settings = self.settings().clone();
        self.parts
            .inserter
            .restore_clipboard(settings.restore_clipboard);
        self.parts.mic.choose(&settings.microphone);
        self.bind_own(settings.hotkey);
        self.login = self.parts.system.login_item();
        self.refresh_report();
        // "Also the first event after the app starts."
        self.step(Event::Settings(settings.clone()), now);
        self.tell_downloads();
        self.parts.store.check(self.spoken());
        self.parts.system.list_microphones();
        // Beside the list of credits, which the bundle carries in the same folder.
        self.changelog = self
            .notices
            .as_ref()
            .map(|notices| notices.with_file_name("CHANGELOG.md"))
            .filter(|path| path.is_file());
        // Opening Dhvani is seen to have done something: until the setup has been finished once its window shows
        // itself, and after that the settings do. A start the system made shows neither.
        let at_login = self.parts.system.started_at_login();
        let since_login = self.parts.system.since_login();
        tracing::info!("started at login: {at_login:?}");
        if self.has_settings {
            let by_hand = app_settings::opens_at_start(at_login, self.login, since_login);
            if self.open_at_start && !by_hand {
                self.open_at_start = false;
                self.setup_waits = true;
            } else if !self.open_at_start && by_hand {
                self.open_settings(now);
            } else if !self.open_at_start && self.file.key_was_changed() {
                // A key that stopped working without a word would look like a broken app: the window comes for
                // this one start at login too, but does not take the keyboard.
                self.open_settings_quietly(now);
            }
        }
        self.settle(now);
    }

    pub fn handle(&mut self, msg: Msg, now: Instant) {
        // While quitting, only what finishes a dictation still counts.
        let asks_for_more = matches!(
            msg,
            Msg::Menu(_)
                | Msg::Settings(_)
                | Msg::Look
                | Msg::OpenedAgain
                | Msg::Event(Event::Setup(_))
        );
        if self.finished || (self.quit_by.is_some() && asks_for_more) {
            return;
        }
        match msg {
            Msg::Event(Event::Setup(event)) => self.setup_event(event, now),
            Msg::Event(event) => {
                if matches!(event, Event::KeyDown { .. }) {
                    self.look(now);
                }
                self.deliver(event, now);
            }
            Msg::Speech(event) => self.speech(event, now),
            Msg::Checked(found) => self.checked(found),
            Msg::Fetched(number, state) => {
                if number == self.download {
                    let ready = state.status == DownloadStatus::Ready;
                    if let Some(file) = self.packs.fetched(state) {
                        self.reload(&file);
                    } else if ready {
                        self.load();
                    }
                    self.tell_downloads();
                }
            }
            Msg::FetchEnded(number, error) => {
                if number == self.download {
                    self.downloading = false;
                    if std::mem::take(&mut self.updating) && error.is_some() {
                        self.action_note = Some(say::UPDATE_FAILED.into());
                    }
                    self.packs.end_fetch(error.as_ref());
                    if let Some(error) = error
                        && self.setup.phase == Phase::Running
                    {
                        self.setup.phase = Phase::Stopped(error);
                    }
                    self.load();
                    self.tell_downloads();
                }
            }
            Msg::Microphones(found) => {
                self.microphones = found;
                self.microphones_listed = true;
            }
            Msg::Menu(action) => {
                self.look(now);
                self.menu_action(action, now);
            }
            #[cfg(all(feature = "e2e", target_os = "macos"))]
            Msg::Control(..) => {}
            Msg::OpenedAgain => {
                self.look(now);
                let what = app_settings::on_reopen(
                    self.quit_by.is_some(),
                    self.file.setup_due(),
                    self.setup.open,
                );
                match what {
                    app_settings::Reopen::Nothing => {}
                    app_settings::Reopen::Settings if self.has_settings => self.open_settings(now),
                    app_settings::Reopen::Setup | app_settings::Reopen::Settings => {
                        self.show_setup();
                    }
                }
            }
            Msg::Settings(click) => {
                self.look(now);
                self.settings_click(click, now);
            }
            Msg::Look => {
                self.parts.system.list_microphones();
                self.login = self.parts.system.login_item();
                self.look(now);
            }
        }
        self.settle(now);
    }

    /// When to call [`App::wake`]. None while there is nothing to wait for, so an idle app has no timer.
    pub fn wake_at(&self) -> Option<Instant> {
        if self.finished {
            return None;
        }
        let look = self
            .settings_look_at
            .filter(|_| self.quit_by.is_none() && self.parts.settings.is_shown());
        [self.machine.wake_at(), self.hold_until, self.quit_by, look]
            .into_iter()
            .flatten()
            .min()
    }

    pub fn wake(&mut self, now: Instant) {
        if self.finished {
            return;
        }
        if self.quit_by.is_some_and(|at| at <= now) {
            tracing::warn!("quitting without waiting any longer");
            self.end();
            return;
        }
        if self.quit_by.is_none() {
            self.look(now);
            if self.settings_look_at.is_some_and(|at| at <= now) && self.parts.settings.is_shown() {
                self.ask_the_system();
                self.settings_look_at = Some(now + LOOK_EVERY);
            }
        }
        if self.machine.wake_at().is_some_and(|at| at <= now) {
            self.deliver(Event::Wake, now);
        }
        self.settle(now);
    }

    /// The app has quit: end the event loop.
    pub fn finished(&self) -> bool {
        self.finished
    }

    // --- events and effects ------------------------------------------------------------------------------------

    fn wanted(&self) -> Vec<Lang> {
        let settings = self.settings();
        settings
            .forced
            .map_or_else(|| settings.languages.clone(), |lang| vec![lang])
    }

    /// The languages that have to be there: those switched on, and a forced one that is not among them, which
    /// only a settings file typed by hand can ask for.
    fn spoken(&self) -> Vec<Lang> {
        let settings = self.settings();
        let mut languages = settings.languages.clone();
        languages.extend(settings.forced.filter(|f| !settings.languages.contains(f)));
        languages
    }

    /// Gives the machine an event, or keeps a finished recording back while its language loads.
    fn deliver(&mut self, event: Event, now: Instant) {
        match event {
            Event::Quit => return self.quit(now),
            Event::KeyDown { .. } => {
                // The key that stayed bound after a failed change is not the one shown as chosen.
                if self.bound == Some(self.settings().hotkey) {
                    self.note_press();
                }
                let in_setup = self.setup.open
                    && self.setup.step == SetupStep::FirstWords
                    && self.parts.window.is_front();
                self.press_in = if in_setup {
                    Some(app_settings::TryIn::Setup)
                } else {
                    self.parts
                        .settings
                        .is_front()
                        .then_some(app_settings::TryIn::Settings)
                };
            }
            _ => {}
        }
        let recording_done = matches!(event, Event::Heard(_) | Event::MicLost(_, _, Some(_)));
        if recording_done && (!self.held.is_empty() || self.packs.holds(&self.wanted())) {
            self.observe(&event, now);
            self.held.push(event);
            self.hold_until.get_or_insert(now + HOLD);
            return;
        }
        self.observe(&event, now);
        self.step(event, now);
    }

    /// The window and the downloads end at once; a text that is still being written is the machine's to wait
    /// for. [`Effect::FinishInserting`] says it is done with that. A recording kept back while the language files
    /// are looked at stays kept: the machine waits for it too, and it is written if its language is asked for in
    /// time.
    fn quit(&mut self, now: Instant) {
        if self.quit_by.is_some() {
            return;
        }
        self.begin_quit(now);
        self.step(Event::Quit, now);
    }

    fn begin_quit(&mut self, now: Instant) {
        self.quit_by = Some(now + QUIT_WAIT);
        self.close_setup();
        self.close_settings();
        self.parts.store.cancel();
    }

    /// The last thing: the clipboard is settled and the loop may end.
    fn end(&mut self) {
        if !self.finished {
            let lost = self.records.unanswered() + self.held.len();
            if lost > 0 {
                tracing::warn!("quitting before {lost} recording(s) could be written");
            }
            self.parts.inserter.finish();
            self.parts.store.cancel();
            self.parts.window.close();
            self.parts.settings.close();
            self.finished = true;
        }
    }

    /// The system is closing the program and will not wait.
    pub fn stop_now(&mut self) {
        self.end();
    }

    fn step(&mut self, event: Event, now: Instant) {
        if let Event::Settings(new) = &event {
            let new = new.clone();
            let old = self.settings().clone();
            let effects = self.machine.on(event, now);
            self.carry_out(effects, now);
            self.apply(&old, &new);
        } else {
            let effects = self.machine.on(event, now);
            self.carry_out(effects, now);
        }
    }

    /// Works off what the app queued itself, then gives back what was held if it may go.
    fn settle(&mut self, now: Instant) {
        while !self.finished {
            while let Some(event) = self.local.pop_front() {
                self.deliver(event, now);
            }
            let free = !self.held.is_empty()
                && (!self.packs.holds(&self.wanted())
                    || self.hold_until.is_some_and(|at| at <= now));
            if free {
                self.hold_until = None;
                for event in std::mem::take(&mut self.held) {
                    self.step(event, now);
                }
            }
            if self.local.is_empty() {
                break;
            }
        }
        self.refresh_setup();
        self.refresh_settings();
    }

    fn observe(&mut self, event: &Event, now: Instant) {
        match event {
            Event::Heard(audio) => {
                self.records.heard(audio.id, now, audio.duration());
                self.ended(audio.id);
            }
            Event::MicLost(id, error, _) => {
                let kind = match error {
                    MicError::Denied => "not allowed",
                    MicError::NoDevice => "none found",
                    MicError::Disconnected => "disconnected",
                    MicError::Failed(_) => "failed",
                };
                tracing::warn!("dictation {id}: the microphone was {kind}");
                self.ended(*id);
            }
            Event::Transcribed(id, result) => {
                let engine = result.as_ref().ok().map(|t| t.timings);
                let silent = result.as_ref().is_ok_and(|t| t.is_empty());
                self.records.transcribed(*id, now, engine, silent);
                match result {
                    Ok(t) if t.is_empty() => tracing::info!("dictation {id}: nothing heard"),
                    Ok(t) => {
                        let found = t.languages();
                        let languages: Vec<&str> = found.iter().map(|l| l.code()).collect();
                        tracing::debug!(
                            "dictation {id}: heard {languages:?}, {} ms",
                            (t.timings.detect + t.timings.decode).as_millis()
                        );
                    }
                    Err(error) => tracing::warn!("dictation {id}: {error}"),
                }
            }
            Event::Inserted(id, outcome) => {
                if let Some(done) = self.records.inserted(*id, now, outcome) {
                    let after = done.read.or(done.done).map_or(0, |at| {
                        at.saturating_duration_since(done.stopped).as_millis()
                    });
                    tracing::info!(
                        "dictation {id}: {} ms of sound, {after} ms from release, {}",
                        done.sound.as_millis(),
                        done.outcome.unwrap_or_default()
                    );
                }
                self.note_insert(*id, outcome);
            }
            _ => {}
        }
    }

    fn ended(&mut self, id: SessionId) {
        if self.recording == Some(id) {
            self.recording = None;
        }
    }

    fn carry_out(&mut self, effects: Vec<Effect>, now: Instant) {
        for effect in effects {
            match effect {
                Effect::StartMic(id) => self.start_mic(id),
                Effect::StopMic(id) => {
                    self.records.stopped(id, now);
                    self.ended(id);
                    self.parts.mic.stop(id);
                }
                Effect::CancelMic(id) => {
                    self.ended(id);
                    self.parts.mic.cancel(id);
                }
                Effect::ListenForCancel(on) => self.parts.hotkeys.listen_for_cancel(on),
                Effect::CheckKey => {
                    let held = self.parts.hotkeys.is_held();
                    self.local.push_back(Event::KeyHeld(held));
                }
                Effect::Recognize(audio, options) => {
                    // A notice that no "done" showed belongs to that dictation, not to this one.
                    if let Some(lang) = self.pill_left_out.take() {
                        self.told_left_out.retain(|&l| l != lang);
                    }
                    if options.forced.is_none() {
                        self.say_absent(&options.languages);
                    }
                    self.records.sent(audio.id, now);
                    self.parts.speech.transcribe(audio, options);
                }
                Effect::Insert(id, text) => self.insert(id, &text, now),
                Effect::Show(mut state) => {
                    // "Cancelled" under the system's question would read as if the user had said no.
                    if self.asking_mic && state == OverlayState::Cancelled {
                        self.asking_mic = false;
                        state = OverlayState::Hidden;
                    }
                    if matches!(state, OverlayState::Done { .. })
                        && let Some(lang) = self.pill_left_out.take()
                    {
                        state = OverlayState::Problem(Problem::LanguageMissing(lang));
                    }
                    self.pill = state.clone();
                    self.parts.overlay.show(state);
                }
                Effect::FinishInserting => self.end(),
            }
        }
    }

    fn start_mic(&mut self, id: SessionId) {
        // The system's question comes up once, at the first press. The recording behind it would be silence,
        // so it is thrown away and the user holds the key again after answering.
        self.asking_mic = false;
        if self.report.microphone != Access::Allowed {
            self.refresh_report();
        }
        match self.report.microphone {
            Access::Allowed => {}
            Access::NotAsked => {
                self.parts.permissions.ask(Permission::Microphone, None);
                self.asking_mic = true;
                self.local.push_back(Event::Cancel);
                return;
            }
            // Opening it would give silence or an error that says less than this.
            Access::Denied => {
                self.local
                    .push_back(Event::MicLost(id, MicError::Denied, None));
                return;
            }
        }
        self.recording = Some(id);
        if let Some(into) = self.press_in {
            self.boxed.push((id, into));
            if self.boxed.len() > BOXED {
                self.boxed.remove(0);
            }
        }
        self.parts.mic.start(id);
    }

    fn insert(&mut self, id: SessionId, text: &Spoken, now: Instant) {
        self.records.insert(id, now, text.char_count());
        if let Some(at) = self.boxed.iter().position(|&(boxed, _)| boxed == id) {
            let (_, into) = self.boxed.remove(at);
            let in_sight = match into {
                app_settings::TryIn::Setup => {
                    self.setup.open && self.setup.step == SetupStep::FirstWords
                }
                app_settings::TryIn::Settings => self.parts.settings.is_shown(),
            };
            let outcome = if in_sight {
                match into {
                    app_settings::TryIn::Setup => self.setup.practice = Some(text.clone()),
                    app_settings::TryIn::Settings => self.tried = Some(text.clone()),
                }
                Inserted::Pasted(OldClipboard::Untouched)
            } else {
                // The box is out of sight: the window was closed or has gone on. Not into whatever is in front
                // now: kept for the user to paste.
                self.parts.inserter.copy(text);
                Inserted::OnClipboard(Reason::NoTarget)
            };
            self.local.push_back(Event::Inserted(id, outcome));
            return;
        }
        let front = self.parts.system.front_app();
        self.note_meant(id, front.clone());
        if let Some(app) = front {
            self.last_target = Some(app);
        }
        self.parts.inserter.insert(id, text);
    }

    // --- settings and files -------------------------------------------------------------------------------------

    /// Picks up a settings file somebody else saved, and what the system allows now.
    fn look(&mut self, now: Instant) {
        if let Some(settings) = self.file.reload() {
            tracing::info!("the settings file changed");
            self.forget_refused_pick();
            self.deliver(Event::Settings(settings), now);
        }
        self.refresh_report();
    }

    /// Makes the parts follow settings that changed.
    fn apply(&mut self, old: &Settings, new: &Settings) {
        if old.hotkey != new.hotkey && self.bound == Some(new.hotkey) {
            // Back to the key in use: the one refused is no longer asked for.
            self.hotkey_error = None;
            self.own_key_error = None;
        } else if self.bound != Some(new.hotkey)
            && !self.bind_own(new.hotkey)
            && old.hotkey != new.hotkey
        {
            // A key from a settings file somebody saved, which cannot be had: what was felt is not the key it
            // names.
            self.key_felt = false;
        }
        if old.microphone != new.microphone {
            self.parts.mic.choose(&new.microphone);
        }
        if old.restore_clipboard != new.restore_clipboard {
            self.parts.inserter.restore_clipboard(new.restore_clipboard);
        }
        if old.languages != new.languages || old.forced != new.forced {
            self.parts.store.check(self.spoken());
            self.load();
            self.tell_downloads();
        }
        if old.dictionary != new.dictionary {
            self.ask_about_words(new.dictionary.clone());
        }
        if old.launch_at_login != new.launch_at_login {
            self.set_login(new.launch_at_login);
        }
    }

    fn change(&mut self, edit: impl Fn(&mut Settings), now: Instant) {
        let settings = self.file.change(self.machine.settings(), edit);
        self.deliver(Event::Settings(settings), now);
    }

    /// Which of these entries change nothing comes back as [`SpeechEvent::Dictionary`], by position.
    fn ask_about_words(&mut self, entries: Vec<String>) {
        self.asked_words.clone_from(&entries);
        self.parts.speech.check_dictionary(entries);
    }

    /// A newer file has arrived for a pack that is loaded.
    fn reload(&mut self, file: &str) {
        let spoken = self.spoken();
        if let Some((without, with)) = self.packs.reload_request(file, &spoken) {
            self.parts.speech.set_languages(without);
            self.parts.speech.set_languages(with);
        }
    }

    /// The speech thread is writing a dictation without some of its languages: it does not have them. Said once,
    /// in the menu now and on the pill in place of "done", and they are asked for again.
    fn left_out(&mut self, languages: &[Lang]) {
        if let Some(first) = self.tell_left_out(languages) {
            self.action_note = Some(say::left_out(first, self.has_settings));
            self.packs.ask_again();
            self.load();
        }
    }

    /// A chosen language that is not there is left out before the speech thread hears of it. The menu's first line
    /// says so already, so only the pill is told.
    fn say_absent(&mut self, heard: &[Lang]) {
        let absent: Vec<Lang> = self
            .spoken()
            .into_iter()
            // One no file serves is not missing a download, and the menu names it.
            .filter(|&l| !heard.contains(&l) && self.packs.has_files(l))
            .filter(|&l| self.packs.trouble(&[l]).is_some())
            .collect();
        self.tell_left_out(&absent);
    }

    /// Has the pill name the first of `languages` not yet said to be left out, and gives it.
    fn tell_left_out(&mut self, languages: &[Lang]) -> Option<Lang> {
        let new: Vec<Lang> = languages
            .iter()
            .copied()
            .filter(|l| !self.told_left_out.contains(l))
            .collect();
        let first = *new.first()?;
        tracing::warn!(
            "writing without {} language(s) that are not there",
            new.len()
        );
        self.told_left_out.extend(new);
        self.pill_left_out = Some(first);
        Some(first)
    }

    /// "Update speech files" renews what is on disk. A language that is not there is the setup window's to fetch.
    fn update_languages(&self) -> Vec<Lang> {
        self.packs.loadable(&self.spoken())
    }

    fn load(&mut self) {
        let enabled = self.spoken();
        if let Some(languages) = self.packs.load_request(&enabled) {
            self.parts.speech.set_languages(languages);
        }
    }

    fn tell_downloads(&mut self) {
        let enabled = self.spoken();
        for state in self.packs.reports(&enabled) {
            self.local.push_back(Event::Download(state));
        }
    }

    fn checked(&mut self, found: Vec<(String, FileState)>) {
        self.packs.checked(found);
        self.load();
        self.tell_downloads();
        self.files_checked = true;
        // By itself at every start until the setup has been finished once, at the first step with something left.
        if std::mem::take(&mut self.open_at_start) && self.quit_by.is_none() && !self.setup.open {
            let step = self.first_unfinished();
            self.open_setup(step, false);
        }
    }

    fn speech(&mut self, event: SpeechEvent, now: Instant) {
        match event {
            SpeechEvent::Transcribed(id, result) => {
                self.deliver(Event::Transcribed(id, result), now);
            }
            SpeechEvent::Loaded { languages, error } => {
                // Before the first download there is nothing to load, and that is not worth a warning.
                let expected = !languages.is_empty()
                    || self
                        .settings()
                        .languages
                        .iter()
                        .any(|&l| self.packs.on_disk(l));
                if let Some(error) = error
                    && expected
                {
                    tracing::warn!("loading the languages: {error}");
                }
                let codes: Vec<String> = languages.iter().map(|l| l.code().to_owned()).collect();
                tracing::info!("loaded {codes:?}");
                self.told_left_out.retain(|l| !languages.contains(l));
                // What was said to be missing is here now.
                if self.pill_left_out.is_some_and(|l| languages.contains(&l)) {
                    self.pill_left_out = None;
                }
                if languages
                    .iter()
                    .any(|&l| self.action_note == Some(say::left_out(l, self.has_settings)))
                {
                    self.action_note = None;
                }
                self.packs.loaded(languages);
                self.tell_downloads();
                self.load();
                let dictionary = self.settings().dictionary.clone();
                if !dictionary.is_empty() && !codes.is_empty() {
                    self.ask_about_words(dictionary);
                }
            }
            SpeechEvent::LeftOut(_, languages) => self.left_out(&languages),
            SpeechEvent::Dictionary(ignored) => {
                self.ignored_words = ignored
                    .iter()
                    .filter_map(|&(at, _)| self.asked_words.get(at))
                    .filter(|word| !word.trim().is_empty())
                    .cloned()
                    .collect();
                if !ignored.is_empty() {
                    // How many only: the entries are names.
                    tracing::info!("{} dictionary entries change nothing", ignored.len());
                }
            }
        }
    }

    // --- the hotkey and the login item --------------------------------------------------------------------------

    fn bind(&mut self, spec: KeySpec) -> bool {
        match self.parts.hotkeys.bind(&spec) {
            Ok(()) => {
                // Another key has not been felt yet.
                if self.bound != Some(spec) {
                    self.key_felt = false;
                }
                self.bound = Some(spec);
                self.hotkey_error = None;
                self.own_key_error = None;
                true
            }
            Err(error) => {
                tracing::warn!("the hotkey was not set: {error}");
                self.hotkey_error = Some(error);
                false
            }
        }
    }

    /// Binds the key the settings hold. A refusal of that one outlasts any key picked since.
    fn bind_own(&mut self, spec: KeySpec) -> bool {
        let bound = self.bind(spec);
        self.own_key_error = self.hotkey_error.clone();
        bound
    }

    /// A key that was picked and refused is said only while the window it was picked in is up, until another is
    /// picked or the file is read again.
    fn forget_refused_pick(&mut self) {
        self.hotkey_error = self.own_key_error.clone();
    }

    /// The person picked this key just now. Refused, it is not tried again: a key changes only when somebody
    /// chooses it at that moment.
    fn use_hotkey(&mut self, spec: KeySpec, now: Instant) {
        if self.bind(spec) {
            self.change(|s| s.hotkey = spec, now);
        }
    }

    /// False when the system would not do it.
    fn set_login(&mut self, on: bool) -> bool {
        let is_on = matches!(
            self.parts.system.login_item(),
            LoginItem::On | LoginItem::NeedsApproval
        );
        let mut done = true;
        if is_on != on
            && let Err(error) = self.parts.system.set_login_item(on)
        {
            tracing::warn!("opening at login could not be changed: {error}");
            self.action_note = Some(say::LOGIN_FAILED.into());
            done = false;
        }
        self.login = self.parts.system.login_item();
        done
    }

    // --- the menu ------------------------------------------------------------------------------------------------

    fn menu_action(&mut self, action: Action, now: Instant) {
        self.action_note = None;
        match action {
            Action::CopyLast => {
                if let Some(text) = self.machine.last_text().cloned() {
                    self.parts.inserter.copy(&text);
                }
            }
            Action::PutBack(on) => {
                self.look(now);
                let click = setup::put_back_click(on, self.report.read_clipboard);
                self.setup_event(click, now);
            }
            Action::FollowPause(on) => {
                // Another way of mixing, written in the file by hand, counts as on.
                if on == (self.settings().mixing == Mixing::Off) {
                    let mixing = if on { Mixing::ByPause } else { Mixing::Off };
                    self.change(|s| s.mixing = mixing, now);
                }
            }
            Action::Force(lang) => self.change(|s| s.forced = lang, now),
            Action::Toggle(lang) => self.toggle(lang, now),
            Action::AddLanguage => self.open_setup(SetupStep::Languages, true),
            Action::Update => {
                if !self.downloading {
                    self.start_download(self.update_languages());
                    self.updating = true;
                }
            }
            Action::Mic(choice) => self.change(|s| s.microphone = choice.clone(), now),
            Action::Key(spec) => self.use_hotkey(spec, now),
            Action::EditDictionary | Action::OpenSettingsFile => {
                let settings = self.settings().clone();
                self.file.ensure(&settings);
                self.parts.system.open_file(self.file.path());
            }
            Action::Login => {
                let on = !matches!(self.login, LoginItem::On | LoginItem::NeedsApproval);
                if self.set_login(on) {
                    self.change(|s| s.launch_at_login = on, now);
                }
            }
            Action::Settings => self.open_settings(now),
            Action::CheckSetup => {
                let step = self.setup_step();
                self.open_setup(step, false);
            }
            Action::Licences => {
                if let Some(path) = &self.notices {
                    self.parts.system.open_file(path);
                }
            }
            Action::Quit => self.deliver(Event::Quit, now),
        }
    }

    fn toggle(&mut self, lang: Lang, now: Instant) {
        let on = self.settings().languages.contains(&lang);
        // One language always stays on.
        if on && self.settings().languages.len() == 1 {
            return;
        }
        self.change(
            |s| {
                if on {
                    s.languages.retain(|&l| l != lang);
                    s.forced = s.forced.filter(|&f| f != lang);
                } else {
                    s.languages.push(lang);
                    s.languages = setup::ordered(&s.languages);
                }
            },
            now,
        );
        // Switched on and not there: the window that fetches it.
        if !on && self.packs.bytes_to_get(&[lang]) > 0 && !self.downloading {
            self.open_setup(SetupStep::Languages, false);
        }
    }

    // --- the setup window ----------------------------------------------------------------------------------------

    fn refresh_report(&mut self) {
        self.report = self.parts.permissions.check(None);
    }

    // --- what is shown ---------------------------------------------------------------------------------------

    /// The menu's first line, and whether it needs the user.
    pub(crate) fn status(&self) -> (String, bool) {
        let settings = self.settings();
        let spoken = self.spoken();
        let label = settings.hotkey.label();
        if let Some(error) = &self.hotkey_error {
            let text = match error {
                HotkeyError::Taken(keys) => match self.bound {
                    Some(kept) if kept != *keys => say::key_kept(&keys.label(), &kept.label()),
                    _ => say::key_taken(&keys.label(), self.has_settings),
                },
                HotkeyError::Unsupported(keys) => {
                    say::key_unsupported(&keys.label(), self.has_settings)
                }
                HotkeyError::Failed(_) => say::key_failed(self.has_settings),
            };
            return (text, true);
        }
        // From here on, what needs the person comes in the order of the settings window's cards.
        match self.report.microphone {
            Access::Allowed => {}
            Access::NotAsked => return (say::mic_not_asked(self.has_settings), true),
            Access::Denied => return (say::mic_denied(self.has_settings), true),
        }
        if let Some(why) = self.no_microphone() {
            return (why.into(), true);
        }
        if self.recording.is_some() {
            return (say::LISTENING.into(), false);
        }
        if matches!(self.pill, OverlayState::Writing { .. }) {
            return (say::WRITING.into(), false);
        }
        if let Some((_, app)) = &self.missed
            && self.pasting_now().0
        {
            return (say::paste_missed(app, self.has_settings), true);
        }
        let language = self.language_now();
        if let Some(LanguageNow::Downloading(lang, percent)) = language {
            return (say::downloading(lang, percent), false);
        }
        if let Some(LanguageNow::Trouble(trouble)) = language {
            let any = spoken.iter().any(|&l| self.packs.on_disk(l));
            let text = match trouble {
                Trouble::NotDownloaded(_) if !any => say::no_language(self.has_settings),
                Trouble::NotDownloaded(lang) => say::not_downloaded(lang, self.has_settings),
                Trouble::DownloadStopped(lang) => say::download_stopped(lang, self.has_settings),
                Trouble::Unusable(lang) => say::needs_download_again(lang, self.has_settings),
                Trouble::NoFiles(lang) => say::no_files(lang),
            };
            return (text, true);
        }
        if self.setup_waits {
            return (say::SETUP_WAITS.into(), true);
        }
        if matches!(language, Some(LanguageNow::Loading)) {
            return (say::GETTING_READY.into(), false);
        }
        (say::ready(&label), false)
    }

    // --- whether what is shown is so ------------------------------------------------------------------------------

    /// What a start that moved the person off the old default key has to say, while the new key is the one set.
    fn key_change_note(&self, in_window: bool) -> Option<String> {
        (self.file.key_was_changed() && self.settings().hotkey == KeySpec::default())
            .then(|| say::key_changed(in_window))
    }

    /// Why no microphone can hear, whatever the system allows. None also while they have not been listed.
    fn no_microphone(&self) -> Option<&'static str> {
        if !self.microphones_listed {
            return None;
        }
        match pick(&self.microphones, &self.settings().microphone) {
            None => Some(say::NO_MICROPHONE),
            Some(mic) if mic.transport == Transport::LidClosed => Some(say::LID_SHUT),
            Some(_) => None,
        }
    }

    /// The one answer about the languages. None: what is said now would be written, and nothing is amiss.
    fn language_now(&self) -> Option<LanguageNow> {
        let spoken = self.spoken();
        if let Some((lang, percent)) = self.packs.downloading(&spoken) {
            return Some(LanguageNow::Downloading(lang, percent));
        }
        let trouble = self.packs.trouble(&spoken).map(LanguageNow::Trouble);
        trouble.or_else(|| (!self.can_write()).then_some(LanguageNow::Loading))
    }

    /// Whether what is said now would be written: in the language listened for, or with none set, in one of those
    /// switched on.
    fn can_write(&self) -> bool {
        match self.settings().forced {
            Some(lang) => self.packs.is_ready(lang),
            None => self.spoken().iter().any(|&l| self.packs.is_ready(l)),
        }
    }

    /// Those of the entries the engine found to change nothing that are still in the dictionary.
    fn words_without_effect(&self) -> Vec<String> {
        let dictionary = &self.settings().dictionary;
        let ignored = self.ignored_words.iter();
        ignored
            .filter(|&w| dictionary.contains(w))
            .cloned()
            .collect()
    }

    pub fn icon(&self) -> IconState {
        if self.recording.is_some() {
            IconState::Listening
        } else if self.status().1 {
            IconState::Attention
        } else {
            IconState::Ready
        }
    }

    pub fn menu(&self) -> Menu {
        let settings = self.settings();
        let chosen = pick(&self.microphones, &settings.microphone);
        let ignored = self.words_without_effect();
        let note = self
            .action_note
            .clone()
            .or_else(|| self.file.note().map(str::to_owned))
            .or_else(|| {
                (self.login == LoginItem::NeedsApproval).then(|| say::LOGIN_NEEDS_APPROVAL.into())
            })
            .or_else(|| (!ignored.is_empty()).then(|| say::ignored_words(&ignored)));
        Menu::build(&View {
            settings_window: self.has_settings,
            status: self.status().0,
            note,
            key_note: self.key_change_note(false),
            has_last: self.machine.last_text().is_some(),
            put_back: settings.restore_clipboard && self.report.read_clipboard == Access::Allowed,
            follow_pause: settings.mixing != Mixing::Off,
            languages: settings.languages.clone(),
            offered: self.offered(),
            update: Some(self.update_languages())
                .filter(|langs| !self.downloading && self.packs.outdated_bytes(langs) > 0)
                .map(|langs| self.packs.bytes_to_fetch(&langs)),
            updating: self.downloading && self.updating,
            forced: settings.forced,
            microphones: self
                .microphones
                .iter()
                .map(|m| (m.name.clone(), MicChoice::Device(m.id.clone())))
                .collect(),
            microphone: settings.microphone.clone(),
            microphone_name: chosen.map(|m| m.name.clone()),
            hotkey: settings.hotkey,
            keys: hotkey_choices(settings.hotkey),
            login: match self.login {
                LoginItem::On | LoginItem::NeedsApproval => Some(true),
                LoginItem::Off => Some(false),
                LoginItem::Unavailable => None,
            },
            licences: self.notices.is_some(),
        })
    }
}

#[path = "app_guide.rs"]
mod app_guide;

#[path = "settings_window.rs"]
mod app_settings;

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
