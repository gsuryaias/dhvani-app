//! The settings window's part of the app: what it shows, and what its controls do. More of [`App`], kept apart
//! as `app_guide.rs` is. Every sentence and tick is decided here, from the same facts the menu uses, and the
//! window only draws them.

use std::time::{Duration, Instant};

use dhvani_audio::pick;
use dhvani_core::settings_view::{
    LanguageBox, Notice, Popup, PopupItem, SettingsClick, SettingsState, TryBox,
};
use dhvani_core::{
    Access, Event, HotkeyError, KeySpec, Lang, MicChoice, Mixing, OverlayState, Permission,
    SetupEvent, SetupStep,
};

use super::{App, LOOK_EVERY, LanguageNow, LoginItem, hotkey_choices};
use crate::menu::Action;
use crate::messages as say;
use crate::names;
use crate::packs::Trouble;

/// Which box takes the words of a dictation begun with its window in front.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TryIn {
    Setup,
    Settings,
}

/// How long after logging in a start is still taken to be the login's own, while Open at Login is on. Whether
/// macOS marks such a start when the app registered itself has not been seen, and a window that came up and took
/// the keyboard at every login would be worse than one that stayed away from somebody quick to open it.
const JUST_LOGGED_IN: Duration = Duration::from_secs(120);

/// Whether a start with setup done is to show the settings: not when macOS started Dhvani because Open at Login
/// is on. Without that word from the system, Open at Login being on is taken to mean that it did.
pub(super) fn opens_at_start(
    started_at_login: Option<bool>,
    login: LoginItem,
    since_login: Option<Duration>,
) -> bool {
    if login == LoginItem::On && since_login.is_some_and(|age| age < JUST_LOGGED_IN) {
        return false;
    }
    match started_at_login {
        Some(at_login) => !at_login,
        None => login != LoginItem::On,
    }
}

/// What opening the app again shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reopen {
    Nothing,
    Setup,
    Settings,
}

/// `setup_due`: the setup was never finished. `setup_open`: a step of it, or a guide, is up.
pub(super) fn on_reopen(quitting: bool, setup_due: bool, setup_open: bool) -> Reopen {
    if quitting {
        Reopen::Nothing
    } else if setup_due || setup_open {
        Reopen::Setup
    } else {
        Reopen::Settings
    }
}

/// What is known about pasting, for its row or card.
pub(super) struct Pasting<'a> {
    /// The system allows one app at a time (macOS 27.3).
    pub per_app: bool,
    /// The system says that Dhvani may type.
    pub trusted: bool,
    /// The running apps it says Dhvani may type into.
    pub allowed: &'a [String],
    /// Apps a paste of Dhvani's own has arrived in, in this run.
    pub arrived: &'a [String],
    /// The app that the last paste nothing read was meant for.
    pub missed: Option<&'a str>,
}

/// The pasting card (true: it needs the person), or the pasting row. A choice not to let Dhvani type is not
/// something that needs anybody.
pub(super) fn pasting(known: &Pasting) -> (bool, Notice) {
    let notice = |body: String, button: (&str, bool)| Notice {
        title: say::PASTING_TITLE.to_owned(),
        body,
        button: Some((
            button.0.to_owned(),
            SettingsClick::ShowMeHow {
                what: Permission::Paste,
                adding: button.1,
            },
        )),
        bar: None,
    };
    // Before macOS 27.3 one switch covers every app, and the list of them would be every app.
    let allowed: &[String] = if known.per_app { known.allowed } else { &[] };
    // Not allowed comes first: nothing else about pasting holds then, not where it arrived before, and not that
    // one app is set wrong.
    if !known.trusted && allowed.is_empty() {
        let body = say::PRESS_TO_PASTE.to_owned();
        return (false, notice(body, (say::SHOW_ME_HOW, false)));
    }
    if let Some(app) = known.missed {
        let body = say::nothing_pasted(app, known.per_app);
        return (true, notice(body, (say::SHOW_ME_HOW, true)));
    }
    let apps: Vec<&str> = allowed.iter().map(String::as_str).collect();
    let line = |others: &[&str]| {
        if !known.per_app {
            say::LISTED_DHVANI.to_owned()
        } else if !others.is_empty() {
            say::listed(others)
        } else if known.arrived.is_empty() {
            say::LISTED_NONE.to_owned()
        } else {
            say::LISTED_NO_OTHER.to_owned()
        }
    };
    if known.arrived.is_empty() {
        return (false, notice(line(&apps), (say::ADD_APPS, true)));
    }
    let arrived: Vec<&str> = known.arrived.iter().map(String::as_str).collect();
    let others: Vec<&str> = apps
        .into_iter()
        .filter(|app| !arrived.contains(app))
        .collect();
    let body = format!("{} {}", say::pasted_into(&arrived), line(&others));
    (false, notice(body, (say::ADD_APPS, true)))
}

/// The keys with air between them, as the closed list shows them: "⌥ ⇧ Space".
pub(super) fn spaced(label: &str) -> String {
    let mut shown = String::new();
    for c in label.chars() {
        shown.push(c);
        if matches!(c, '⌃' | '⌥' | '⇧' | '⌘') {
            shown.push(' ');
        }
    }
    shown
}

/// The keys by their names, for a screen reader: "Option Shift Space".
pub(super) fn spoken_keys(label: &str) -> String {
    let mut shown = String::new();
    for c in label.chars() {
        match c {
            '⌃' => shown.push_str("Control "),
            '⌥' => shown.push_str("Option "),
            '⇧' => shown.push_str("Shift "),
            '⌘' => shown.push_str("Command "),
            other => shown.push(other),
        }
    }
    shown
}

impl App {
    /// The key is not the one asked for, or none is.
    pub(super) fn key_card(&self, error: &HotkeyError) -> Notice {
        let choose = (say::CHOOSE_KEY.to_owned(), SettingsClick::ChooseKey);
        let (body, button) = match error {
            HotkeyError::Taken(keys) => {
                let body = match self.bound {
                    Some(kept) if kept != *keys => say::still_using(&keys.label(), &kept.label()),
                    _ => say::uses_key(&keys.label()),
                };
                (body, choose)
            }
            HotkeyError::Unsupported(keys) => (say::cannot_use(&keys.label()), choose),
            HotkeyError::Failed(_) => (say::KEY_NOT_SET.to_owned(), choose),
        };
        Notice {
            title: say::KEY.to_owned(),
            body,
            button: Some(button),
            bar: None,
        }
    }

    /// The languages that can be switched: the first three, what is on, and what is already downloaded.
    pub(super) fn offered(&self) -> Vec<Lang> {
        let mut offered = Lang::DEFAULTS.to_vec();
        let downloaded = crate::setup::all_languages(&self.packs)
            .into_iter()
            .filter(|&l| self.packs.on_disk(l));
        for lang in self.settings().languages.iter().copied().chain(downloaded) {
            if !offered.contains(&lang) {
                offered.push(lang);
            }
        }
        offered
    }

    /// What needs the person and what is well, about the languages.
    fn language_notices(&self, cards: &mut Vec<Notice>, rows: &mut Vec<Notice>) {
        // Nothing is known until the files have been looked at.
        if !self.files_checked {
            return;
        }
        let spoken = self.spoken();
        let update_failed = self.action_note.as_deref() == Some(say::UPDATE_FAILED);
        let notice = |title: &str, body: String, button: Option<(String, SettingsClick)>| Notice {
            title: title.to_owned(),
            body,
            button,
            bar: None,
        };
        let updating = self.downloading && self.updating;
        if updating {
            let (done, total) = self.packs.progress();
            rows.push(Notice {
                bar: Some((done, total)),
                ..notice(say::FILES_TITLE, say::UPDATING.to_owned(), None)
            });
        }
        let trouble = match self.language_now() {
            Some(LanguageNow::Downloading(lang, percent)) if !updating => {
                let (done, total) = self.packs.progress();
                rows.push(Notice {
                    bar: Some((done, total)),
                    ..notice(
                        say::LANGUAGES_TITLE,
                        say::downloading_percent(lang, percent),
                        None,
                    )
                });
                return;
            }
            Some(LanguageNow::Trouble(trouble)) => Some(trouble),
            _ => None,
        };
        match trouble {
            Some(trouble) => {
                let (body, button) = self.language_words(trouble);
                // A download that stopped names no language in its words, so the card is headed by it.
                let title = match trouble {
                    Trouble::DownloadStopped(lang) => lang.english_name().to_owned(),
                    _ => say::LANGUAGES_TITLE.to_owned(),
                };
                cards.push(notice(&title, body, button));
            }
            None => {
                let here: Vec<&str> = spoken
                    .iter()
                    .filter(|&&l| self.packs.on_disk(l))
                    .map(|l| l.english_name())
                    .collect();
                if !here.is_empty() {
                    rows.push(notice(say::LANGUAGES_TITLE, say::downloaded(&here), None));
                }
            }
        }
        if self.downloading {
            return;
        }
        let renew = self.update_languages();
        if update_failed {
            rows.push(notice(
                say::FILES_TITLE,
                say::UPDATE_FAILED.to_owned(),
                None,
            ));
        } else if self.packs.outdated_bytes(&renew) > 0 {
            let link = say::update_link(self.packs.bytes_to_fetch(&renew));
            rows.push(notice(
                say::FILES_TITLE,
                say::NEWER_FILES.to_owned(),
                Some((link, SettingsClick::Update)),
            ));
        }
    }

    fn microphone_list(&self) -> Popup {
        let settings = self.settings();
        let using = pick(&self.microphones, &settings.microphone).map(|m| m.name.as_str());
        let automatic = pick(&self.microphones, &MicChoice::Auto).map(|m| m.name.as_str());
        let shown = match &settings.microphone {
            MicChoice::Auto => say::automatic_with(automatic),
            MicChoice::Device(id) => self
                .microphones
                .iter()
                .find(|mic| mic.id == *id)
                .map_or_else(|| say::not_connected(using), |mic| mic.name.clone()),
        };
        let choice = |label: String, choice: MicChoice| PopupItem::Choice {
            label,
            on: settings.microphone == choice,
            click: SettingsClick::Microphone(choice),
        };
        let mut items = vec![choice(say::automatic_with(automatic), MicChoice::Auto)];
        items.extend(
            self.microphones
                .iter()
                .map(|mic| choice(mic.name.clone(), MicChoice::Device(mic.id.clone()))),
        );
        Popup {
            spoken: format!("{}, {shown}", say::MICROPHONE),
            shown,
            items,
        }
    }

    fn key_list(&self) -> Popup {
        let current = self.settings().hotkey;
        let (buttons, chords): (Vec<KeySpec>, Vec<KeySpec>) = hotkey_choices(current)
            .into_iter()
            .partition(|key| matches!(key, KeySpec::Button(_)));
        let choice = |key: KeySpec| PopupItem::Choice {
            label: key.label(),
            on: key == current,
            click: SettingsClick::Key(key),
        };
        // The single keys first. What the others share with other apps is said above them.
        let mut items: Vec<PopupItem> = buttons.into_iter().map(choice).collect();
        items.push(PopupItem::Separator);
        items.push(PopupItem::Note(say::KEY_SHARED.to_owned()));
        items.extend(chords.into_iter().map(choice));
        Popup {
            shown: spaced(&current.label()),
            spoken: format!("{}, {}", say::KEY, spoken_keys(&current.label())),
            items,
        }
    }

    fn listen_list(&self) -> Popup {
        let forced = self.settings().forced;
        let shown = forced.map_or_else(|| say::AUTOMATIC.to_owned(), say::only);
        let mut items = vec![PopupItem::Choice {
            label: say::AUTOMATIC.to_owned(),
            on: forced.is_none(),
            click: SettingsClick::Listen(None),
        }];
        items.extend(self.spoken().into_iter().map(|lang| PopupItem::Choice {
            label: say::only(lang),
            on: forced == Some(lang),
            click: SettingsClick::Listen(Some(lang)),
        }));
        Popup {
            spoken: format!("{}, {shown}", say::LISTEN_FOR),
            shown,
            items,
        }
    }

    /// What a language that cannot be heard is said with, and the button for it. The guide says the same.
    pub(super) fn language_words(
        &self,
        trouble: Trouble,
    ) -> (String, Option<(String, SettingsClick)>) {
        let download = (say::DOWNLOAD.to_owned(), SettingsClick::Download);
        let again = (say::TRY_AGAIN.to_owned(), SettingsClick::RetryDownload);
        match trouble {
            Trouble::NotDownloaded(lang) => {
                let any = self.spoken().iter().any(|&l| self.packs.on_disk(l));
                let body = if any {
                    say::missing_downloads(&[lang.english_name()])
                } else {
                    say::NO_LANGUAGE_CARD.to_owned()
                };
                (body, Some(download))
            }
            Trouble::DownloadStopped(lang) => {
                let body = match self.packs.progress() {
                    (_, 0) => say::download_stopped_here(lang),
                    (done, total) => say::stopped_at(done, total),
                };
                (body, Some(again))
            }
            Trouble::Unusable(lang) => (say::download_again(lang), Some(again)),
            Trouble::NoFiles(lang) => (say::no_files(lang), None),
        }
    }

    /// The pasting card (true) or row, as things stand. The menu's first line asks for the person on the same
    /// answer.
    pub(super) fn pasting_now(&self) -> (bool, Notice) {
        pasting(&Pasting {
            per_app: self.parts.system.per_app_pasting(),
            trusted: self.report.paste == Access::Allowed,
            allowed: &self.allowed,
            arrived: &self.paste_apps,
            missed: self.missed.as_ref().map(|(_, name)| name.as_str()),
        })
    }

    pub fn settings_state(&self) -> SettingsState {
        let settings = self.settings();
        let mut cards = Vec::new();
        let mut rows = Vec::new();

        // The cards in the order of the picture: the key, the microphone, pasting, then the languages. The menu's
        // first line asks for the person over the same facts, in the same order (`status`).
        let key_note = self.hotkey_error.as_ref().map(|error| {
            let card = self.key_card(error);
            cards.push(card.clone());
            card
        });
        let chosen = pick(&self.microphones, &settings.microphone).map(|m| m.name.as_str());
        let microphone_row = |body: String| Notice {
            title: say::MICROPHONE.to_owned(),
            body,
            button: None,
            bar: None,
        };
        let show_microphone = (
            say::SHOW_ME_HOW.to_owned(),
            SettingsClick::ShowMeHow {
                what: Permission::Microphone,
                adding: false,
            },
        );
        match self.report.microphone {
            Access::Allowed => match self.no_microphone() {
                None => rows.push(microphone_row(say::mic_allowed(chosen))),
                Some(why) => cards.push(microphone_row(why.to_owned())),
            },
            refused => {
                let body = if refused == Access::Denied {
                    say::MIC_REFUSED
                } else {
                    say::MIC_NOT_ASKED
                };
                cards.push(Notice {
                    button: Some(show_microphone),
                    ..microphone_row(body.to_owned())
                });
            }
        }
        let (needed, paste) = self.pasting_now();
        let mut language_cards = Vec::new();
        let mut language_rows = Vec::new();
        self.language_notices(&mut language_cards, &mut language_rows);
        if needed {
            cards.push(paste);
        } else {
            rows.push(paste);
        }
        cards.extend(language_cards);
        rows.extend(language_rows);

        // The key that works, which after a failed change is the one from before. Said only while what is spoken
        // into it would be heard and written.
        let heard = self.report.microphone == Access::Allowed
            && self.microphones_listed
            && self.no_microphone().is_none();
        let talk_with = (heard && self.can_write())
            .then_some(self.bound)
            .flatten()
            .map(|key| key.label());
        let needs = cards.len();
        let heading = if self.recording.is_some() {
            say::LISTENING.to_owned()
        } else if matches!(self.pill, OverlayState::Writing { .. }) {
            say::WRITING.to_owned()
        } else if needs > 0 {
            say::things_need_you(needs)
        } else if talk_with.is_none() {
            say::GETTING_READY.to_owned()
        } else {
            say::READY_TO_TALK.to_owned()
        };
        let sentence = talk_with.as_deref().map(|keys| {
            if needs == 0 {
                say::hold_to_talk(keys)
            } else {
                say::still_talk(keys)
            }
        });
        let try_box = talk_with.as_deref().map(|keys| TryBox {
            prompt: say::try_it(keys),
            words: self.tried.clone(),
        });

        let languages = self
            .offered()
            .into_iter()
            .map(|lang| LanguageBox {
                lang,
                name: names::own(lang).0,
                on: settings.languages.contains(&lang),
                // Before the files have been looked at nothing is claimed either way.
                ready: !self.files_checked || self.packs.on_disk(lang),
            })
            .collect();

        let ignored = self.words_without_effect();
        let note = self
            .action_note
            .as_deref()
            .filter(|&note| note != say::UPDATE_FAILED)
            // This is the window the other notes would send somebody to.
            .map(say::without_place)
            .or_else(|| self.file.note().map(say::without_place));
        // Why the key changed stands where the other notes do. When one of them is there, it goes under Key, unless
        // the key has trouble of its own to say there.
        let change = self.key_change_note(true);
        let (note, under_key) = match note {
            Some(note) => (Some(note), change),
            None => (change, None),
        };
        let key_note = key_note.or_else(|| {
            under_key.map(|body| Notice {
                title: say::KEY.to_owned(),
                body,
                button: None,
                bar: None,
            })
        });

        SettingsState {
            heading,
            sentence,
            needs,
            ready: needs == 0 && talk_with.is_some(),
            cards,
            rows,
            try_box,
            note,
            key: self.key_list(),
            key_note,
            microphone: self.microphone_list(),
            languages,
            listen: self.listen_list(),
            follow_pause: settings.mixing != Mixing::Off,
            restore_clipboard: settings.restore_clipboard,
            read_clipboard: self.report.read_clipboard,
            remove_fillers: settings.remove_fillers,
            dictionary: say::words(settings.dictionary.len() + settings.replacements.len()),
            ignored_words: (!ignored.is_empty()).then(|| say::ignored_words(&ignored)),
            login: match self.login {
                LoginItem::On | LoginItem::NeedsApproval => Some(true),
                LoginItem::Off => Some(false),
                LoginItem::Unavailable => None,
            },
            login_note: (self.login == LoginItem::NeedsApproval)
                .then(|| say::LOGIN_NEEDS_APPROVAL.to_owned()),
            version: say::version(env!("CARGO_PKG_VERSION")),
            whats_new: self.changelog.is_some(),
            licences: self.notices.is_some(),
        }
    }

    /// For the checks: whether the window is up, whether it is the one typed into, and what it was last given (or,
    /// closed, would be given).
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    pub(crate) fn settings_for_check(&self) -> (bool, bool, SettingsState) {
        let open = self.parts.settings.is_shown();
        let shown = self.settings_shown.clone().filter(|_| open);
        let state = shown.unwrap_or_else(|| self.settings_state());
        (open, self.parts.settings.is_front(), state)
    }

    /// Shows the window in front, with the system asked afresh.
    pub(super) fn open_settings(&mut self, now: Instant) {
        self.raise_settings(now, false);
    }

    /// The same, for a start at login with something to tell: the window does not take the keyboard.
    pub(super) fn open_settings_quietly(&mut self, now: Instant) {
        self.raise_settings(now, true);
    }

    fn raise_settings(&mut self, now: Instant, quietly: bool) {
        // One window at a time: the guide goes, and its card with it. What was asked for last counts.
        if self.setup.open {
            self.close_setup();
        }
        self.open_at_start = false;
        self.back_to_settings = false;
        self.refresh_report();
        self.ask_the_system();
        // A key refused somewhere else is not brought into a window that was not up.
        if !self.parts.settings.is_shown() {
            self.forget_refused_pick();
        }
        self.try_the_key_again();
        let state = self.settings_state();
        if quietly {
            self.parts.settings.show_quietly(&state);
        } else {
            self.parts.settings.open(&state);
        }
        self.settings_shown = Some(state);
        self.settings_look_at = Some(now + LOOK_EVERY);
    }

    /// The window has just come up or to the front: the key the settings hold, if another app had it or it could
    /// not be set, may be had by now. Only that one is tried.
    fn try_the_key_again(&mut self) {
        let own = self.settings().hotkey;
        if self.recording.is_some() || self.bound == Some(own) {
            return;
        }
        // What is said of a key picked since stays said, unless this one is had.
        let said = self.hotkey_error.clone();
        if !self.bind_own(own) {
            self.hotkey_error = said.or_else(|| self.own_key_error.clone());
        }
    }

    /// What only the system knows and can change without saying so. The names of the apps are held while the
    /// window is up, and never logged.
    pub(super) fn ask_the_system(&mut self) {
        self.login = self.parts.system.login_item();
        self.allowed = self.parts.system.allowed_apps();
        // "Pasted into X." holds only while macOS still allows X.
        self.recheck_proven();
        self.parts.system.list_microphones();
    }

    pub(super) fn refresh_settings(&mut self) {
        if self.quit_by.is_some() || !self.parts.settings.is_shown() {
            return;
        }
        let state = self.settings_state();
        if self.settings_shown.as_ref() != Some(&state) {
            self.parts.settings.update(&state);
            self.settings_shown = Some(state);
        }
    }

    pub(super) fn close_settings(&mut self) {
        self.parts.settings.close();
        self.forget_settings();
    }

    /// What was held only for the window that was up.
    fn forget_settings(&mut self) {
        self.forget_refused_pick();
        self.tried = None;
        self.allowed.clear();
        self.settings_shown = None;
        self.settings_look_at = None;
    }

    pub(super) fn settings_click(&mut self, click: SettingsClick, now: Instant) {
        // What the window reports of itself is no choice of the person's: a note stays.
        if !matches!(click, SettingsClick::Front | SettingsClick::Closed) {
            self.action_note = None;
        }
        match click {
            SettingsClick::Front => {
                self.ask_the_system();
                self.try_the_key_again();
            }
            // Closing it from here too lets go of the window and of what was held only for it.
            SettingsClick::Closed => self.close_settings(),
            SettingsClick::Key(key) => self.use_hotkey(key, now),
            SettingsClick::Microphone(choice) => {
                self.change(|s| s.microphone = choice.clone(), now);
            }
            SettingsClick::Language(lang, on) => {
                if self.settings().languages.contains(&lang) != on {
                    self.toggle(lang, now);
                }
            }
            SettingsClick::AddLanguage => {
                self.open_setup(SetupStep::Languages, true);
                self.then_back_to_settings();
            }
            SettingsClick::Listen(lang) => self.change(|s| s.forced = lang, now),
            SettingsClick::FollowPause(on) => self.menu_action(Action::FollowPause(on), now),
            SettingsClick::PutBack(on) => self.menu_action(Action::PutBack(on), now),
            SettingsClick::LeaveOutFillers(on) => self.change(|s| s.remove_fillers = on, now),
            SettingsClick::EditDictionary => self.menu_action(Action::EditDictionary, now),
            SettingsClick::SettingsFile => self.menu_action(Action::OpenSettingsFile, now),
            SettingsClick::OpenAtLogin(on) => {
                if self.set_login(on) {
                    self.change(|s| s.launch_at_login = on, now);
                }
            }
            SettingsClick::WhatsNew => {
                if let Some(path) = &self.changelog {
                    self.parts.system.open_file(path);
                }
            }
            SettingsClick::Licences => self.menu_action(Action::Licences, now),
            SettingsClick::Quit => self.deliver(Event::Quit, now),
            SettingsClick::ShowMeHow { what, adding } => {
                self.open_guide(what, adding);
                self.then_back_to_settings();
            }
            SettingsClick::OpenSettings(what) => {
                self.setup_event(SetupEvent::OpenSettings(what), now);
            }
            // The window opens the list itself.
            SettingsClick::ChooseKey => {}
            SettingsClick::Download => {
                self.open_setup(SetupStep::Languages, false);
                self.then_back_to_settings();
            }
            SettingsClick::RetryDownload => {
                if !self.downloading {
                    self.start_download(self.spoken());
                }
            }
            SettingsClick::Update => self.menu_action(Action::Update, now),
        }
    }
}
