//! The menu as data: what is in it, what is ticked, and what each line does. The tray draws it and tests read it
//! as text. Labels can hold a microphone's name, which can hold a person's, so a [`Menu`] is never logged.

use dhvani_core::{KeySpec, Lang, MicChoice};

use crate::messages as say;

/// What a line of the menu does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    CopyLast,
    /// The setup window's box "Put back what I had copied", within reach at any time. The switches carry what
    /// the click is for, because the menu on screen can be older than what it switches.
    PutBack(bool),
    /// Whether a change of language at a pause is followed.
    FollowPause(bool),
    Force(Option<Lang>),
    /// Switches one language on or off.
    Toggle(Lang),
    AddLanguage,
    /// Fetches the newer speech files there are.
    Update,
    Mic(MicChoice),
    Key(KeySpec),
    EditDictionary,
    OpenSettingsFile,
    Login,
    CheckSetup,
    /// Opens the settings window.
    Settings,
    /// Whose work is inside, opened from the app bundle.
    Licences,
    Quit,
}

impl Action {
    /// The name the menu item carries, so that a click needs no table. A device's id is in it, so ids are not
    /// logged.
    pub fn id(&self) -> String {
        match self {
            Action::CopyLast => "copy".into(),
            Action::PutBack(on) => format!("put-back:{}", word(*on)),
            Action::FollowPause(on) => format!("pause:{}", word(*on)),
            Action::Force(None) => "force:auto".into(),
            Action::Force(Some(lang)) => format!("force:{}", lang.code()),
            Action::Toggle(lang) => format!("toggle:{}", lang.code()),
            Action::AddLanguage => "add-language".into(),
            Action::Update => "update".into(),
            Action::Mic(MicChoice::Auto) => "mic".into(),
            Action::Mic(MicChoice::Device(id)) => format!("mic:{id}"),
            Action::Key(key) => format!("key:{key}"),
            Action::EditDictionary => "dictionary".into(),
            Action::OpenSettingsFile => "settings-file".into(),
            Action::Login => "login".into(),
            Action::CheckSetup => "setup".into(),
            Action::Settings => "settings".into(),
            Action::Licences => "licences".into(),
            Action::Quit => "quit".into(),
        }
    }

    pub fn from_id(id: &str) -> Option<Action> {
        let (name, rest) = match id.split_once(':') {
            Some((name, rest)) => (name, Some(rest)),
            None => (id, None),
        };
        Some(match (name, rest) {
            ("copy", None) => Action::CopyLast,
            ("put-back", Some("on")) => Action::PutBack(true),
            ("put-back", Some("off")) => Action::PutBack(false),
            ("pause", Some("on")) => Action::FollowPause(true),
            ("pause", Some("off")) => Action::FollowPause(false),
            ("force", Some("auto")) => Action::Force(None),
            ("force", Some(code)) => Action::Force(Some(Lang::new(code)?)),
            ("toggle", Some(code)) => Action::Toggle(Lang::new(code)?),
            ("add-language", None) => Action::AddLanguage,
            ("update", None) => Action::Update,
            ("mic", None) => Action::Mic(MicChoice::Auto),
            ("mic", Some(device)) => Action::Mic(MicChoice::Device(device.to_owned())),
            ("key", Some(key)) => Action::Key(key.parse().ok()?),
            ("dictionary", None) => Action::EditDictionary,
            ("settings-file", None) => Action::OpenSettingsFile,
            ("login", None) => Action::Login,
            ("setup", None) => Action::CheckSetup,
            ("settings", None) => Action::Settings,
            ("licences", None) => Action::Licences,
            ("quit", None) => Action::Quit,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq)]
pub enum Item {
    Line {
        label: String,
        /// None: greyed, it only says something.
        action: Option<Action>,
        /// Some: a line with a tick.
        checked: Option<bool>,
    },
    Submenu {
        label: String,
        items: Vec<Item>,
    },
    Separator,
}

#[derive(Clone, Default, PartialEq)]
pub struct Menu(pub Vec<Item>);

fn word(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// Everything the menu is made from.
pub struct View {
    /// There is a settings window, so most of what was in the menu is there.
    pub settings_window: bool,
    /// The first line.
    pub status: String,
    /// Something that went wrong with what the user last did, or with the settings file.
    pub note: Option<String>,
    /// Why the key is not the one it was, for as long as Dhvani runs. A line of its own, after the note: it must not
    /// stand in the way of one.
    pub key_note: Option<String>,
    pub has_last: bool,
    /// What had been copied is put back after a paste: wanted, and the system lets it be read.
    pub put_back: bool,
    /// A change of language at a pause is followed.
    pub follow_pause: bool,
    /// Switched on, in order.
    pub languages: Vec<Lang>,
    /// The languages that can be switched here.
    pub offered: Vec<Lang>,
    /// Bytes of newer speech files, when there are some and nothing is being fetched.
    pub update: Option<u64>,
    /// An update is being fetched.
    pub updating: bool,
    pub forced: Option<Lang>,
    /// Name and choice of each microphone there is.
    pub microphones: Vec<(String, MicChoice)>,
    pub microphone: MicChoice,
    /// The name of the one that would be used.
    pub microphone_name: Option<String>,
    pub hotkey: KeySpec,
    pub keys: Vec<KeySpec>,
    /// A button held by itself is read only once the system allows it, and it has not.
    /// None: this program cannot open at login.
    pub login: Option<bool>,
    /// The list of credits came with the app and can be opened.
    pub licences: bool,
}

fn text(label: impl Into<String>) -> Item {
    Item::Line {
        label: label.into(),
        action: None,
        checked: None,
    }
}

fn line(label: impl Into<String>, action: Action) -> Item {
    Item::Line {
        label: label.into(),
        action: Some(action),
        checked: None,
    }
}

fn ticked(label: impl Into<String>, on: bool, action: Action) -> Item {
    Item::Line {
        label: label.into(),
        action: Some(action),
        checked: Some(on),
    }
}

/// "Language": listen to all that are in use, or to one.
fn language(items: &mut Vec<Item>, view: &View) {
    items.push(text(say::LANGUAGE));
    items.push(ticked(
        say::AUTOMATIC,
        view.forced.is_none(),
        Action::Force(None),
    ));
    for &lang in &view.languages {
        let on = view.forced == Some(lang);
        items.push(ticked(say::only(lang), on, Action::Force(Some(lang))));
    }
}

impl Menu {
    pub fn build(view: &View) -> Menu {
        let mut items = vec![text(&view.status)];
        for note in [&view.note, &view.key_note].into_iter().flatten() {
            items.push(text(note));
        }
        items.push(if view.has_last {
            line(say::COPY_LAST, Action::CopyLast)
        } else {
            text(say::COPY_LAST)
        });
        // Where there is a settings window, the menu keeps only what is wanted in the middle of work.
        if view.settings_window {
            items.push(Item::Separator);
            language(&mut items, view);
            items.push(Item::Separator);
            items.push(line(say::SETTINGS, Action::Settings));
            items.push(Item::Separator);
            items.push(line(say::QUIT, Action::Quit));
            return Menu(items);
        }
        items.push(ticked(
            say::PUT_BACK,
            view.put_back,
            Action::PutBack(!view.put_back),
        ));
        items.push(Item::Separator);

        language(&mut items, view);
        items.push(Item::Submenu {
            label: say::LANGUAGES_IN_USE.into(),
            items: view
                .offered
                .iter()
                .map(|&lang| {
                    let on = view.languages.contains(&lang);
                    ticked(lang.english_name(), on, Action::Toggle(lang))
                })
                .collect(),
        });
        items.push(line(say::ADD_LANGUAGE, Action::AddLanguage));
        if view.updating {
            items.push(Item::Line {
                label: say::UPDATING.into(),
                action: None,
                checked: None,
            });
        } else if let Some(bytes) = view.update {
            items.push(line(say::update_files(bytes), Action::Update));
        }
        items.push(ticked(
            say::FOLLOW_PAUSE,
            view.follow_pause,
            Action::FollowPause(!view.follow_pause),
        ));
        items.push(Item::Separator);

        let mut microphones = vec![ticked(
            say::AUTOMATIC_MIC,
            view.microphone == MicChoice::Auto,
            Action::Mic(MicChoice::Auto),
        )];
        microphones.extend(view.microphones.iter().map(|(name, choice)| {
            ticked(
                name,
                view.microphone == *choice,
                Action::Mic(choice.clone()),
            )
        }));
        items.push(Item::Submenu {
            label: match &view.microphone_name {
                Some(name) => format!("{}: {name}", say::MICROPHONE),
                None => say::MICROPHONE.into(),
            },
            items: microphones,
        });
        let choice = |key: KeySpec| ticked(key.label(), key == view.hotkey, Action::Key(key));
        let (buttons, chords): (Vec<KeySpec>, Vec<KeySpec>) = view
            .keys
            .iter()
            .partition(|key| matches!(key, KeySpec::Button(_)));
        // The single keys first. What the others share with other apps is said above them.
        let mut keys: Vec<Item> = buttons.into_iter().map(choice).collect();
        keys.push(Item::Separator);
        keys.push(text(say::KEY_SHARED));
        keys.extend(chords.into_iter().map(choice));
        items.push(Item::Submenu {
            label: format!("{}: {}", say::KEY, view.hotkey.label()),
            items: keys,
        });
        items.push(line(say::EDIT_DICTIONARY, Action::EditDictionary));
        items.push(line(say::OPEN_SETTINGS_FILE, Action::OpenSettingsFile));
        items.push(Item::Separator);

        items.push(match view.login {
            Some(on) => ticked(say::OPEN_AT_LOGIN, on, Action::Login),
            None => text(say::OPEN_AT_LOGIN),
        });
        items.push(line(say::CHECK_SETUP, Action::CheckSetup));
        if view.licences {
            items.push(line(say::LICENCES, Action::Licences));
        }
        items.push(Item::Separator);
        items.push(line(say::QUIT, Action::Quit));
        Menu(items)
    }

    /// The menu as text, one line each, submenus indented.
    #[cfg(test)]
    pub fn text(&self) -> String {
        fn write(items: &[Item], indent: usize, into: &mut String) {
            let pad = "  ".repeat(indent);
            for item in items {
                match item {
                    Item::Separator => {
                        into.push_str(&pad);
                        into.push_str("---\n");
                    }
                    Item::Submenu { label, items } => {
                        into.push_str(&format!("{pad}{label} >\n"));
                        write(items, indent + 1, into);
                    }
                    Item::Line {
                        label,
                        action,
                        checked,
                    } => {
                        let tick = match checked {
                            Some(true) => "[x] ",
                            Some(false) => "[ ] ",
                            None => "",
                        };
                        let off = if action.is_none() { " (off)" } else { "" };
                        into.push_str(&format!("{pad}{tick}{label}{off}\n"));
                    }
                }
            }
        }
        let mut into = String::new();
        write(&self.0, 0, &mut into);
        into
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            settings_window: false,
            status: say::ready("Right Option"),
            note: None,
            key_note: None,
            has_last: false,
            put_back: true,
            follow_pause: true,
            languages: Lang::DEFAULTS.to_vec(),
            offered: Lang::DEFAULTS.to_vec(),
            update: None,
            updating: false,
            forced: None,
            microphones: vec![("Desk Mic".into(), MicChoice::Device("a".into()))],
            microphone: MicChoice::Auto,
            microphone_name: Some("Desk Mic".into()),
            hotkey: key("RightOption"),
            keys: vec![key("RightOption")],
            login: Some(false),
            licences: false,
        }
    }

    fn key(name: &str) -> KeySpec {
        name.parse().expect("a key")
    }

    #[test]
    fn every_action_comes_back_from_its_id() {
        let actions = [
            Action::CopyLast,
            Action::PutBack(true),
            Action::PutBack(false),
            Action::FollowPause(true),
            Action::FollowPause(false),
            Action::Force(None),
            Action::Force(Some(Lang::TELUGU)),
            Action::Toggle(Lang::HINDI),
            Action::AddLanguage,
            Action::Mic(MicChoice::Auto),
            Action::Mic(MicChoice::Device("AA-BB:input".into())),
            Action::Key("Alt+Shift+Space".parse().expect("a key")),
            Action::Key("RightOption".parse().expect("a key")),
            Action::EditDictionary,
            Action::OpenSettingsFile,
            Action::Login,
            Action::CheckSetup,
            Action::Settings,
            Action::Licences,
            Action::Quit,
        ];
        for action in actions {
            assert_eq!(
                Action::from_id(&action.id()),
                Some(action.clone()),
                "{action:?}"
            );
        }
        assert_eq!(Action::from_id("nonsense"), None);
    }

    #[test]
    fn the_menu_reads_as_in_the_design() {
        let text = Menu::build(&view()).text();
        let want = [
            "Ready. Hold",
            "Copy Last Text (off)",
            "[x] Put Back What I Had Copied",
            "Language (off)",
            "[x] Automatic",
            "[ ] English Only",
            "[ ] Telugu Only",
            "[ ] Hindi Only",
            "Languages in Use >",
            "  [x] Telugu",
            "Add Language",
            "[x] Follow a Change of Language at a Pause",
            "Microphone: Desk Mic >",
            "  [x] Automatic",
            "  [ ] Desk Mic",
            "Key: ",
            "Edit Dictionary",
            "Open Settings File",
            "[ ] Open at Login",
            "Check Setup",
            "Quit Dhvani",
        ];
        let mut rest = text.as_str();
        for line in want {
            let at = rest
                .find(line)
                .unwrap_or_else(|| panic!("{line} in order:\n{text}"));
            rest = &rest[at + line.len()..];
        }
    }

    #[test]
    fn where_there_is_a_settings_window_the_menu_keeps_what_is_wanted_in_the_middle_of_work() {
        let menu = Menu::build(&View {
            settings_window: true,
            note: Some("The file has a mistake.".into()),
            has_last: true,
            ..view()
        });
        let ready = say::ready("Right Option");
        assert_eq!(
            menu.text(),
            format!(
                "{ready} (off)\nThe file has a mistake. (off)\nCopy Last Text\n---\nLanguage (off)\n\
                 [x] Automatic\n[ ] English Only\n[ ] Telugu Only\n[ ] Hindi Only\n---\n\
                 Settings\u{2026}\n---\nQuit Dhvani\n"
            )
        );
    }

    #[test]
    fn what_is_chosen_is_ticked_and_nothing_else() {
        let mut view = view();
        view.forced = Some(Lang::TELUGU);
        view.languages = vec![Lang::TELUGU];
        view.microphone = MicChoice::Device("a".into());
        view.has_last = true;
        view.note = Some("Something".into());
        view.login = None;
        let text = Menu::build(&view).text();
        for line in [
            "[x] Telugu Only",
            "[ ] Automatic\n",
            "  [ ] English\n",
            "  [x] Desk Mic",
            "Something (off)",
            "Copy Last Text\n",
            "Open at Login (off)",
        ] {
            assert!(text.contains(line), "{line} in:\n{text}");
        }
        assert!(!text.contains("English Only"), "only those switched on");
    }

    #[test]
    fn the_key_list_offers_the_single_keys_first_and_warns_above_the_others() {
        let mut view = view();
        // Given in any order: the keys that are one button go first.
        view.keys = ["Alt+Shift+Space", "RightOption", "Ctrl+Shift+Space", "Fn"]
            .map(key)
            .to_vec();
        let label = |name| key(name).label();
        let want = format!(
            "Key: {right} >\n  [x] {right}\n  [ ] {function}\n  ---\n  {shared} (off)\n  [ ] {first}\n  \
             [ ] {second}\n",
            right = label("RightOption"),
            function = label("Fn"),
            shared = say::KEY_SHARED,
            first = label("Alt+Shift+Space"),
            second = label("Ctrl+Shift+Space"),
        );
        let text = Menu::build(&view).text();
        assert!(text.contains(&want), "{want}\nin:\n{text}");
    }
}
