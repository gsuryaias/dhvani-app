//! The setup window's part of the app: opening it, keeping it up to date, and doing what its buttons ask for.
//! More of [`App`], kept apart from `app.rs` so that the guide through the permissions can be built without
//! touching the rest.

use std::time::{Duration, Instant};

use dhvani_core::settings_view::SettingsClick;
use dhvani_core::{
    Access, AppId, DownloadError, HotkeyError, Inserted, KeySpec, KeyStyle, Lang, OldClipboard,
    Permission, Reason, SessionId, SetupEvent, SetupState, SetupStep,
};
use dhvani_platform::{InTheWay, LanguageTrouble};

use super::{App, LanguageNow, LoginItem, hotkey_choices};
use crate::messages as say;
use crate::packs::Trouble;
use crate::setup::{self, Facts, Phase, Progress};

/// The guide through the permissions is for the Mac: Windows asks nothing of the kind.
const GUIDE: bool = !cfg!(windows);
/// How often the running apps are asked about while a step that names them is up. A little under two looks of
/// the window, which come each second.
const APPS_EVERY: Duration = Duration::from_millis(1900);

/// A text with the inserter, until its last outcome is in.
pub(super) struct Meant {
    id: SessionId,
    /// The app in front when it was handed over. None: it could not be told, or it was Dhvani.
    app: Option<AppId>,
    /// It could not be pasted at once, so a read that follows may be of the person's own ⌘V.
    waited: bool,
}

impl App {
    /// A text is about to be handed to the inserter, with `app` in front.
    pub(super) fn note_meant(&mut self, id: SessionId, app: Option<AppId>) {
        self.meant.push(Meant {
            id,
            app,
            waited: false,
        });
    }

    /// What became of a text. A paste of Dhvani's own that arrives is the proof that it can type into that app,
    /// and keys it sent that nothing read say that it could not.
    pub(super) fn note_insert(&mut self, id: SessionId, outcome: &Inserted) {
        let Some(at) = self.meant.iter().position(|text| text.id == id) else {
            return;
        };
        let text = &mut self.meant[at];
        let waited = text.waited;
        text.waited |= matches!(outcome, Inserted::Waiting(_));
        let app = text.app.clone();
        if outcome.is_final() {
            self.meant.remove(at);
        }
        let Some(app) = app else {
            return;
        };
        match outcome {
            // The keys were sent and nothing read the text. An app that is not allowed gets no keys: that is
            // the person's choice, and not said here. Either way what an earlier paste proved holds no more.
            Inserted::Waiting(Reason::NotRead) => {
                self.unprove(&app);
                self.note_missed(app);
            }
            Inserted::Waiting(Reason::NotAllowed)
            | Inserted::OnClipboard(Reason::NotAllowed | Reason::NotRead) => self.unprove(&app),
            // One that waited does not count: it may have been read by the person's own ⌘V.
            Inserted::Pasted(old) if !waited && *old != OldClipboard::Untouched => {
                if self
                    .missed
                    .as_ref()
                    .is_some_and(|(missed, _)| *missed == app)
                {
                    self.missed = None;
                }
                if let Some(name) = self.parts.system.app_name(&app) {
                    if !self.paste_apps.contains(&name) {
                        self.paste_apps.push(name.clone());
                    }
                    if !self.setup.proven.iter().any(|(known, _)| *known == app) {
                        self.setup.proven.push((app, name));
                    }
                }
            }
            _ => {}
        }
    }

    /// Takes this app out of those a paste is said to have arrived in.
    fn unprove(&mut self, app: &AppId) {
        let Some(at) = self.setup.proven.iter().position(|(known, _)| known == app) else {
            return;
        };
        let (_, name) = self.setup.proven.remove(at);
        // Another app may go by the same name.
        if !self.setup.proven.iter().any(|(_, other)| *other == name) {
            self.paste_apps.retain(|known| *known != name);
        }
    }

    /// What a paste proved holds only while macOS still allows pasting into that app, so it is asked again.
    pub(super) fn recheck_proven(&mut self) {
        let permissions = &self.parts.permissions;
        let lost: Vec<AppId> = self
            .setup
            .proven
            .iter()
            .filter(|(app, _)| permissions.check(Some(app)).paste != Access::Allowed)
            .map(|(app, _)| app.clone())
            .collect();
        for app in lost {
            self.unprove(&app);
        }
    }

    fn note_missed(&mut self, app: AppId) {
        let name = self.parts.system.app_name(&app);
        self.missed = name.map(|name| (app, name));
    }

    /// The hotkey was pressed, so it reaches Dhvani.
    pub(super) fn note_press(&mut self) {
        self.key_felt = true;
    }

    /// The last refusal of a key, in words that stay true beside `shown`. The window takes a refusal that
    /// names another key, or none, to mean that the one shown still works.
    fn key_refusal(&self, shown: KeySpec) -> Option<HotkeyError> {
        let bound = self.bound == Some(shown);
        let unset = || HotkeyError::Failed("not bound".into());
        self.hotkey_error.clone().map(|error| match error {
            // It names no key: without its words it is about another one.
            HotkeyError::Failed(_) if bound => HotkeyError::Failed(String::new()),
            HotkeyError::Taken(keys) | HotkeyError::Unsupported(keys)
                if !bound && keys != shown =>
            {
                unset()
            }
            error => error,
        })
    }

    /// For the checks, which have no other way to ask the real window.
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    pub(crate) fn setup_is_open(&self) -> bool {
        self.setup.open
    }

    pub fn setup_state(&self) -> SetupState {
        let settings = self.settings();
        // The key given is the one that works, if any does.
        let hotkey = self.bound.unwrap_or(settings.hotkey);
        let keys = hotkey_choices(settings.hotkey);
        self.setup.state(&Facts {
            packs: &self.packs,
            report: self.report,
            hotkey,
            other_hotkeys: keys.into_iter().filter(|&k| k != hotkey).collect(),
            hotkey_error: self.key_refusal(hotkey),
            restore_clipboard: settings.restore_clipboard,
            paste_apps: &self.paste_apps,
            missed_app: self.missed.as_ref().map(|(_, name)| name.as_str()),
            key_felt: self.key_felt,
            login: match self.login {
                LoginItem::On | LoginItem::NeedsApproval => Some(true),
                LoginItem::Off => Some(false),
                LoginItem::Unavailable => None,
            },
        })
    }

    fn progress(&self) -> Progress {
        let settings = self.settings();
        Progress {
            guide: GUIDE,
            missing: self.packs.bytes_to_get(&self.spoken()) > 0,
            report: self.report,
            key_works: self.hotkey_error.is_none(),
            first_run: self.setup.first_run,
            restore_clipboard: settings.restore_clipboard,
        }
    }

    pub(super) fn first_unfinished(&mut self) -> SetupStep {
        self.refresh_report();
        setup::first_unfinished(&self.progress())
    }

    /// Where "Check Setup" begins: the first step with something to do, and with nothing left the practice box.
    pub(super) fn setup_step(&mut self) -> SetupStep {
        match self.first_unfinished() {
            SetupStep::Pasting if self.report.paste == Access::Allowed => SetupStep::FirstWords,
            SetupStep::Ready => SetupStep::FirstWords,
            step => step,
        }
    }

    /// Leaves this step for the next one with something to do.
    fn advance(&mut self) {
        let next = setup::next_step(&self.setup.steps, self.setup.step, &self.progress());
        self.go(next);
    }

    /// To a page of the big window.
    fn go(&mut self, step: SetupStep) {
        self.setup.step = step;
        self.setup.card = false;
        self.setup.adding = false;
        self.setup.back = None;
        if step == SetupStep::Ready {
            self.login = self.parts.system.login_item();
        }
    }

    /// Opening the app again shows the setup window: otherwise nothing would be seen to happen.
    pub(super) fn show_setup(&mut self) {
        if !self.files_checked {
            self.open_at_start = true;
        } else if self.setup.open {
            self.show_window();
        } else {
            // Closed before the step is chosen: a key refused there is not trouble with the one in use.
            if self.parts.settings.is_shown() {
                self.close_settings();
            }
            let step = self.first_unfinished();
            self.open_setup(step, false);
        }
    }

    pub(super) fn open_setup(&mut self, step: SetupStep, more: bool) {
        self.begin_setup(step, more);
        self.show_window();
    }

    fn begin_setup(&mut self, step: SetupStep, more: bool) {
        // One window at a time.
        if self.parts.settings.is_shown() {
            self.close_settings();
        }
        self.setup_waits = false;
        // A language no file serves has no card: there is nothing to tick or fetch.
        let mut enabled = self.spoken();
        enabled.retain(|&lang| self.packs.has_files(lang));
        self.refresh_report();
        self.recheck_proven();
        self.login = self.parts.system.login_item();
        let steps = setup::steps(&self.progress(), step);
        self.setup.begin(step, &enabled, steps);
        self.setup.more = more;
        self.setup.misplaced =
            std::env::current_exe().is_ok_and(|program| setup::misplaced(&program));
    }

    fn show_window(&mut self) {
        let state = self.setup_state();
        let way = self.in_the_way();
        self.parts.window.in_the_way(&way);
        self.parts.window.open(&state);
        self.shown = Some((state, way));
    }

    /// What stands in the way of talking now that [`SetupState`] has no room for, from the facts the menu and
    /// the settings window go by, in the settings window's words.
    pub(crate) fn in_the_way(&self) -> InTheWay {
        // Refused, that is what there is to say, as on the menu. Not yet asked, a missing one is said too.
        let microphone = (self.report.microphone != Access::Denied)
            .then(|| self.no_microphone())
            .flatten()
            .map(str::to_owned);
        InTheWay {
            microphone,
            language: self.language_trouble(),
        }
    }

    fn language_trouble(&self) -> Option<LanguageTrouble> {
        let writes = self.can_write();
        let (words, button) = match self.language_now()? {
            // It is on its way and another serves meanwhile.
            LanguageNow::Downloading(..) if writes => return None,
            LanguageNow::Downloading(lang, percent) => (
                format!("{}.", say::downloading_percent(lang, percent)),
                None,
            ),
            LanguageNow::Loading => (say::GETTING_READY.to_owned(), None),
            LanguageNow::Trouble(trouble) => {
                let (body, button) = self.language_words(trouble);
                // A stopped download is headed by the language's name there, and its words have none.
                let words = match trouble {
                    Trouble::DownloadStopped(lang) => format!("{}: {body}", lang.english_name()),
                    _ => body,
                };
                let button = button.map(|(label, click)| {
                    let event = if click == SettingsClick::Download {
                        SetupEvent::Download
                    } else {
                        SetupEvent::RetryDownload
                    };
                    (label, event)
                });
                (words, button)
            }
        };
        let still = writes
            .then_some(self.bound)
            .flatten()
            // The settings window's sentence, with the key written as everywhere else in the guide.
            .map(|key| say::still_talk(&key.label_for(KeyStyle::Mac)));
        Some(LanguageTrouble {
            words,
            button,
            writes,
            still,
        })
    }

    /// Opens the window at what `what` needs, for whoever asks to be shown how to allow it. `adding`: to add
    /// an app to those that may be typed into, which is the card beside the page, opened with it.
    #[allow(dead_code, reason = "the settings window calls it")]
    pub(super) fn open_guide(&mut self, what: Permission, adding: bool) {
        let step = match what {
            Permission::Microphone if GUIDE => SetupStep::Microphone,
            Permission::Microphone => SetupStep::FirstWords,
            Permission::ReadClipboard if GUIDE => SetupStep::Clipboard,
            Permission::Paste | Permission::ReadClipboard => SetupStep::Pasting,
        };
        self.begin_setup(step, false);
        self.setup.adding = adding;
        if GUIDE && adding && what == Permission::Paste {
            self.setup.card = true;
            self.parts.permissions.open_settings(what);
        }
        self.show_window();
    }

    pub(super) fn close_setup(&mut self) {
        self.parts.window.close();
        self.forget_setup();
    }

    /// The window is gone, and with it what was said of a key picked there and refused.
    fn forget_setup(&mut self) {
        self.forget_refused_pick();
        self.setup.open = false;
        self.setup.practice = None;
        self.setup.card = false;
        self.setup.adding = false;
        self.setup.back = None;
        self.setup.listed.clear();
        self.setup.listed_at = None;
        self.setup.mics_at = None;
        self.shown = None;
    }

    /// A download is over for the window once its files are fetched and loaded. Settled with the window closed
    /// too, or it would show a download that ended long ago when it is next opened.
    fn settle_download(&mut self) {
        if self.setup.phase != Phase::Running || self.downloading {
            return;
        }
        let spoken = self.spoken();
        let mut wanted = self.fetching.iter().filter(|l| spoken.contains(l));
        if !wanted.all(|&l| self.packs.is_ready(l)) {
            // It arrived and, with the speech thread's last answer in, could not be loaded. "Try Again" fetches
            // it anew.
            if !self.packs.loading() {
                self.setup.phase = Phase::Stopped(DownloadError::WrongHash);
            }
            return;
        }
        self.setup.phase = Phase::Finished;
        if self.setup.open && self.setup.step == SetupStep::Languages {
            self.advance();
        }
    }

    pub(super) fn refresh_setup(&mut self) {
        if self.quit_by.is_some() {
            return;
        }
        self.settle_download();
        if !self.setup.open {
            return;
        }
        let now = (self.setup_state(), self.in_the_way());
        if self.shown.as_ref() != Some(&now) {
            self.parts.window.in_the_way(&now.1);
            self.parts.window.update(&now.0);
            self.shown = Some(now);
        }
    }

    pub(super) fn start_download(&mut self, mut languages: Vec<Lang>) {
        // A language no file serves would stop the whole download.
        languages.retain(|&lang| self.packs.has_files(lang));
        self.download += 1;
        self.downloading = true;
        self.updating = false;
        self.fetching.clone_from(&languages);
        self.setup.phase = Phase::Running;
        let again = self.packs.begin_fetch(&languages);
        self.tell_downloads();
        self.parts.store.fetch(self.download, languages, again);
    }

    pub(super) fn setup_event(&mut self, event: SetupEvent, now: Instant) {
        // A click is a good time to see what was saved or allowed since: macOS says neither by itself.
        self.look(now);
        let was_open = self.setup.open;
        match event {
            SetupEvent::Tick(lang, on) => self.setup.tick(lang, on),
            SetupEvent::MoreLanguages => self.setup.more = true,
            // The button beside a missing language, on the first words or the last page: to the step that has
            // the cards.
            SetupEvent::Download
                if self.setup.step != SetupStep::Languages && self.language_trouble().is_some() =>
            {
                let mut spoken = self.spoken();
                spoken.retain(|&lang| self.packs.has_files(lang));
                self.setup.ticked = spoken;
                self.go(SetupStep::Languages);
            }
            SetupEvent::Download => {
                let ticked = setup::ordered(&self.setup.ticked);
                if ticked.is_empty() {
                    return;
                }
                let chosen = ticked.clone();
                self.change(
                    |s| {
                        s.forced = s.forced.filter(|f| chosen.contains(f));
                        s.languages.clone_from(&chosen);
                    },
                    now,
                );
                if self.packs.bytes_to_get(&ticked) > 0 {
                    self.start_download(ticked);
                } else {
                    self.advance();
                }
            }
            SetupEvent::CancelDownload => {
                self.parts.store.cancel();
                self.setup.phase = Phase::NotStarted;
            }
            SetupEvent::RetryDownload => {
                // Off the step with the cards it is what is spoken now, as in the settings window.
                let languages = if self.setup.step == SetupStep::Languages {
                    self.setup.ticked.clone()
                } else {
                    self.spoken()
                };
                self.start_download(languages);
            }
            SetupEvent::StartNow | SetupEvent::Continue => self.advance(),
            SetupEvent::UseHotkey(spec) => self.use_hotkey(spec, now),
            SetupEvent::OpenSettings(what) => self.ask_or_open(what),
            SetupEvent::PutBackClipboard(on) => {
                self.change(|s| s.restore_clipboard = on, now);
                if on && self.report.read_clipboard == Access::NotAsked {
                    self.parts.permissions.ask(Permission::ReadClipboard, None);
                }
            }
            SetupEvent::SkipPasting if GUIDE => self.advance(),
            SetupEvent::SkipPasting => self.finish_guide(),
            SetupEvent::Done => match self.setup.back.filter(|_| self.setup.card) {
                // The card was opened from the last page: back to it.
                Some(back) => self.go(back),
                // It was opened from elsewhere to add an app: closing is all.
                None if self.setup.card && self.setup.adding => self.close_setup(),
                None => self.finish_guide(),
            },
            // "Not now": on to the next step, and from the last page away, with the setup not finished.
            SetupEvent::Later if self.setup.step == SetupStep::Ready => self.close_setup(),
            SetupEvent::Later => self.advance(),
            SetupEvent::OpenAtLogin(on) => {
                if self.set_login(on) {
                    self.change(|s| s.launch_at_login = on, now);
                }
            }
            // Closed by its own button or dot: told to close as well, it lets its windows and pictures go.
            SetupEvent::Closed => self.close_setup(),
            SetupEvent::Look => self.guide_look(now),
        }
        self.refresh_report();
        // Closed by the person: back to where they came from.
        if was_open && !self.setup.open && std::mem::take(&mut self.back_to_settings) {
            self.open_settings(now);
        }
    }

    /// The setup window opened by a control of the settings window, which it takes the place of.
    pub(super) fn then_back_to_settings(&mut self) {
        self.back_to_settings = true;
    }

    fn finish_guide(&mut self) {
        self.file.finish_setup();
        self.setup.first_run = false;
        self.close_setup();
    }

    /// The window's look, each second while it is up. The system has been asked what it allows already.
    fn guide_look(&mut self, now: Instant) {
        if !self.setup.open {
            return;
        }
        self.recheck_proven();
        // A microphone plugged in, or the lid opened, is not announced: asked as the settings window asks.
        let asked = self.setup.mics_at;
        if asked.is_none_or(|at| now.saturating_duration_since(at) >= APPS_EVERY) {
            self.parts.system.list_microphones();
            self.setup.mics_at = Some(now);
        }
        if self.setup.step == SetupStep::Ready {
            self.login = self.parts.system.login_item();
        }
        // Which apps may be typed into, only on the two steps that name them: pasting, and the last page,
        // which would else name what was true when pasting was left. The first question of a run takes about
        // 20 ms and the later ones almost none, so it is asked a second after the page is up, when nothing is
        // waiting for it.
        let due = self
            .setup
            .listed_at
            .is_none_or(|at| now.saturating_duration_since(at) >= APPS_EVERY);
        if matches!(self.setup.step, SetupStep::Pasting | SetupStep::Ready) && due {
            self.setup.listed = self.parts.system.allowed_apps();
            self.setup.listed_at = Some(now);
        }
    }

    /// The user clicked a button about a permission. The system's question where it still has one to show, and
    /// its settings page where only that can change the answer. Nothing here runs without a click.
    fn ask_or_open(&mut self, what: Permission) {
        let report = self.report;
        let first = !self.setup.asked.contains(&what);
        self.setup.asked.push(what);
        match what {
            Permission::Paste => {
                // "Add more apps" on the last page: the card, and back there after it.
                if self.setup.step == SetupStep::Ready {
                    self.setup.back = Some(SetupStep::Ready);
                    self.setup.step = SetupStep::Pasting;
                    self.setup.adding = true;
                }
                // macOS 27.3 shows no question and lists nothing for asking, so the page is opened as well.
                if first && !self.setup.adding {
                    let target = self.last_target.clone();
                    self.parts.permissions.ask(what, target.as_ref());
                }
                self.parts.permissions.open_settings(what);
                self.setup.card = GUIDE && self.setup.step == SetupStep::Pasting;
            }
            Permission::Microphone | Permission::ReadClipboard => {
                let access = if what == Permission::Microphone {
                    report.microphone
                } else {
                    report.read_clipboard
                };
                if access == Access::NotAsked {
                    self.parts.permissions.ask(what, None);
                } else {
                    self.parts.permissions.open_settings(what);
                }
            }
        }
    }
}
