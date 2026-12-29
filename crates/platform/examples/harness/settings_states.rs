//! Invented states of the settings window: for `harness render-settings` and `harness settings-window`, and for
//! the tests of the drawing, which include this file too. The sentences are the app's own
//! (`crates/app/src/messages.rs`), copied here so that a picture shows them at their real length.

use dhvani_core::settings_view::{
    LanguageBox, Notice, Popup, PopupItem, SettingsClick, SettingsState, TryBox,
};
use dhvani_core::{Access, KeySpec, Lang, MicChoice, Permission, Spoken};

const MIC: &str = "Built-in Microphone";

/// The one key, written out: what the default is is not this file's business.
const KEY: &str = "RightOption";
/// A combination, for the pictures where both kinds of key are to be seen.
const COMBINATION: &str = "Alt+Shift+Space";

/// How the key of this text is read by people.
fn label(key: &str) -> String {
    key.parse::<KeySpec>()
        .map(|k| k.label())
        .unwrap_or_default()
}

fn keys() -> String {
    label(KEY)
}

fn choice(label: &str, on: bool, click: SettingsClick) -> PopupItem {
    PopupItem::Choice {
        label: label.to_owned(),
        on,
        click,
    }
}

/// The list under Key with `current` in use: the single keys first, then the combinations under their note.
fn key_list(current: &str, shown: &str, spoken: &str) -> Popup {
    let mut items = Vec::new();
    for (n, text) in [KEY, "Fn", COMBINATION, "Ctrl+Shift+Space", "Alt+Shift+D"]
        .into_iter()
        .enumerate()
    {
        if n == 2 {
            items.push(PopupItem::Separator);
            items.push(PopupItem::Note(
                "Another app using the same keys stops getting them".to_owned(),
            ));
        }
        if let Ok(key) = text.parse::<KeySpec>() {
            items.push(choice(
                &key.label(),
                text == current,
                SettingsClick::Key(key),
            ));
        }
    }
    Popup {
        shown: shown.to_owned(),
        spoken: format!("Key, {spoken}"),
        items,
    }
}

fn microphone_list() -> Popup {
    let shown = format!("Automatic ({MIC})");
    Popup {
        spoken: format!("Microphone, {shown}"),
        items: vec![
            choice(&shown, true, SettingsClick::Microphone(MicChoice::Auto)),
            choice(
                "Desk Microphone",
                false,
                SettingsClick::Microphone(MicChoice::Device("desk".to_owned())),
            ),
        ],
        shown,
    }
}

fn listen_list() -> Popup {
    let mut items = vec![choice("Automatic", true, SettingsClick::Listen(None))];
    for lang in Lang::DEFAULTS {
        items.push(choice(
            &format!("{} Only", lang.english_name()),
            false,
            SettingsClick::Listen(Some(lang)),
        ));
    }
    Popup {
        shown: "Automatic".to_owned(),
        spoken: "Listen for, Automatic".to_owned(),
        items,
    }
}

fn language(lang: Lang, name: &str) -> LanguageBox {
    LanguageBox {
        lang,
        name: name.to_owned(),
        on: true,
        ready: true,
    }
}

fn row(title: &str, body: &str) -> Notice {
    Notice {
        title: title.to_owned(),
        body: body.to_owned(),
        button: None,
        bar: None,
    }
}

fn with_button(title: &str, body: &str, words: &str, click: SettingsClick) -> Notice {
    Notice {
        button: Some((words.to_owned(), click)),
        ..row(title, body)
    }
}

fn guide(what: Permission, adding: bool) -> SettingsClick {
    SettingsClick::ShowMeHow { what, adding }
}

fn pasting_row() -> Notice {
    with_button(
        "Pasting",
        "macOS lists Mail, Notes and Safari as allowed, of the apps open now. Elsewhere press ⌘V.",
        "Add Apps…",
        guide(Permission::Paste, true),
    )
}

fn microphone_row() -> Notice {
    row("Microphone", &format!("Allowed. {MIC}."))
}

fn languages_row() -> Notice {
    row("Languages", "English, Telugu and Hindi are downloaded.")
}

/// Everything well, as in `design/next/settings-a.png`.
pub(crate) fn ready() -> SettingsState {
    SettingsState {
        heading: "Ready to talk".to_owned(),
        sentence: Some(format!("Hold {}, speak, let go.", keys())),
        needs: 0,
        cards: Vec::new(),
        rows: vec![microphone_row(), pasting_row(), languages_row()],
        try_box: Some(TryBox {
            prompt: format!("Try it: hold {} and speak", keys()),
            words: None,
        }),
        ready: true,
        note: None,
        key: key_list(KEY, &keys(), &keys()),
        key_note: None,
        microphone: microphone_list(),
        languages: vec![
            language(Lang::ENGLISH, "English"),
            language(Lang::TELUGU, "తెలుగు"),
            language(Lang::HINDI, "हिन्दी"),
        ],
        listen: listen_list(),
        follow_pause: true,
        restore_clipboard: true,
        read_clipboard: Access::Allowed,
        remove_fillers: true,
        dictionary: "2 words".to_owned(),
        ignored_words: None,
        login: Some(true),
        login_note: None,
        version: "Dhvani 0.3.0".to_owned(),
        whats_new: true,
        licences: true,
    }
}

fn pasting_card() -> Notice {
    with_button(
        "Pasting",
        "Nothing was pasted into Notes. Is it set to Always?",
        "Show Me How…",
        guide(Permission::Paste, true),
    )
}

fn stopped_card() -> Notice {
    with_button(
        "Hindi",
        "The download stopped at 14 of 32 MB. It carries on from there.",
        "Try Again",
        SettingsClick::RetryDownload,
    )
}

fn needing(mut state: SettingsState, cards: Vec<Notice>) -> SettingsState {
    state.needs = cards.len();
    state.heading = match cards.len() {
        1 => "One thing needs you",
        2 => "Two things need you",
        3 => "Three things need you",
        _ => "Four things need you",
    }
    .to_owned();
    state.sentence = Some(format!("You can still talk: hold {}.", keys()));
    state.ready = false;
    state.cards = cards;
    state
}

/// Two things need the person, as in `design/next/settings-attention.png`.
pub(crate) fn attention() -> SettingsState {
    let mut state = needing(ready(), vec![pasting_card(), stopped_card()]);
    state.rows = vec![microphone_row()];
    state.languages[2].ready = false;
    state
}

/// Only a combination can be had by another app.
fn taken_card() -> Notice {
    with_button(
        "Key",
        &format!("Another app uses {}.", label(COMBINATION)),
        "Choose Another Key",
        SettingsClick::ChooseKey,
    )
}

fn refused_card() -> Notice {
    with_button(
        "Microphone",
        "macOS does not let Dhvani use it. Nothing can be heard until it does.",
        "Show Me How…",
        guide(Permission::Microphone, false),
    )
}

fn no_language_card() -> Notice {
    with_button(
        "Languages",
        "No language is downloaded.",
        "Download…",
        SettingsClick::Download,
    )
}

fn nothing_to_talk_with(mut state: SettingsState) -> SettingsState {
    state.sentence = None;
    state.try_box = None;
    state
}

fn many_languages() -> Vec<LanguageBox> {
    let mut all = ready().languages;
    for (code, name) in [
        ("ta", "தமிழ்"),
        ("kn", "ಕನ್ನಡ"),
        ("ml", "മലയാളം"),
        ("mr", "मराठी"),
        ("bn", "বাংলা"),
        ("gu", "ગુજરાતી"),
        ("pa", "ਪੰਜਾਬੀ"),
        ("ur", "اردو"),
    ] {
        if let Some(lang) = Lang::new(code) {
            all.push(LanguageBox {
                on: false,
                ..language(lang, name)
            });
        }
    }
    all
}

/// Every state that is drawn differently, with a name for its picture.
pub(crate) fn states() -> Vec<(&'static str, SettingsState)> {
    let base = ready();
    let mut list = vec![("ready", base.clone()), ("attention", attention())];

    let mut one = needing(base.clone(), vec![pasting_card()]);
    one.rows = vec![microphone_row(), languages_row()];
    list.push(("one-card", one));

    let mut three = nothing_to_talk_with(needing(
        base.clone(),
        vec![taken_card(), refused_card(), no_language_card()],
    ));
    three.key = key_list(COMBINATION, "⌥ ⇧ Space", "Option Shift Space");
    three.rows = vec![pasting_row()];
    for language in &mut three.languages {
        language.ready = false;
    }
    list.push(("three-cards", three.clone()));
    let mut four = three;
    four.cards.push(pasting_card());
    four.cards.swap(2, 3);
    four.needs = 4;
    four.heading = "Four things need you".to_owned();
    four.rows.clear();
    list.push(("four-cards", four));

    let mut getting = nothing_to_talk_with(base.clone());
    getting.heading = "Getting ready…".to_owned();
    getting.ready = false;
    getting.rows = vec![microphone_row(), pasting_row()];
    list.push(("getting-ready", getting));

    let words = SettingsState {
        try_box: base.try_box.clone().map(|it| TryBox {
            words: Some(Spoken::new(
                "This is a long try of the box, long enough that it does not fit in two lines, so that only \
                 the end of what was said is shown here.",
            )),
            ..it
        }),
        ..base.clone()
    };
    list.push(("words", words));

    let mut listening = base.clone();
    listening.heading = "Listening…".to_owned();
    list.push(("listening", listening));

    let mut downloading = base.clone();
    downloading.rows = vec![
        microphone_row(),
        pasting_row(),
        Notice {
            bar: Some((45, 100)),
            ..row("Languages", "Downloading Hindi, 45%")
        },
    ];
    downloading.languages[2].ready = false;
    list.push(("downloading", downloading));

    let mut update = base.clone();
    update.rows.push(with_button(
        "Speech files",
        "Newer speech files are available.",
        "Update, 34 MB",
        SettingsClick::Update,
    ));
    list.push(("newer-files", update));

    let mut refused = base.clone();
    refused.read_clipboard = Access::Denied;
    refused.restore_clipboard = true;
    list.push(("clipboard-refused", refused));

    // A combination was picked that another app has: the one key stays.
    let mut taken = needing(
        base.clone(),
        vec![with_button(
            "Key",
            &format!(
                "Another app uses {}. Still using {}.",
                label("Ctrl+Alt+Space"),
                keys()
            ),
            "Choose Another Key",
            SettingsClick::ChooseKey,
        )],
    );
    taken.key_note = taken.cards.first().cloned();
    taken.rows = vec![microphone_row(), pasting_row(), languages_row()];
    list.push(("key-taken", taken));

    let mut note = base.clone();
    note.note = Some(
        "The settings file has a mistake (line 12, column 7). Choices are not saved until it is mended."
            .to_owned(),
    );
    note.ignored_words = Some(
        "No effect from the dictionary: \u{201c}Ab\u{201d}, \u{201c}Cd\u{201d}, \u{201c}Ef\u{201d} and 4 \
         more."
            .to_owned(),
    );
    note.login_note = Some("Allow Dhvani under Login Items in System Settings.".to_owned());
    list.push(("notes", note));

    let mut many = base.clone();
    many.languages = many_languages();
    many.login = None;
    many.whats_new = false;
    many.licences = false;
    list.push(("many-languages", many));

    let mut choice_not_to = base;
    choice_not_to.rows = vec![
        microphone_row(),
        with_button(
            "Pasting",
            "You press ⌘V yourself after speaking.",
            "Show Me How…",
            guide(Permission::Paste, false),
        ),
        languages_row(),
    ];
    list.push(("press-to-paste", choice_not_to));
    list
}
