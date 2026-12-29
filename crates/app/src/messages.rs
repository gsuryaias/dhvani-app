//! Every sentence and label the app shows itself. What happened, and what to do, in plain words. The pill's own
//! words are in the platform and core crates, and the setup window's in the platform crate.

use dhvani_core::{KeySpec, Lang};

pub const APP: &str = "Dhvani";

// The menu.
pub const COPY_LAST: &str = "Copy Last Text";
pub const PUT_BACK: &str = "Put Back What I Had Copied";
pub const FOLLOW_PAUSE: &str = "Follow a Change of Language at a Pause";
pub const LANGUAGE: &str = "Language";
pub const AUTOMATIC: &str = "Automatic";
pub const ADD_LANGUAGE: &str = "Add Language\u{2026}";
pub const LANGUAGES_IN_USE: &str = "Languages in Use";
pub const MICROPHONE: &str = "Microphone";
pub const AUTOMATIC_MIC: &str = "Automatic";
pub const KEY: &str = "Key";
// In the Key list: what choosing keys of several does to other apps.
pub const KEY_SHARED: &str = "Another app using the same keys stops getting them";
pub const EDIT_DICTIONARY: &str = "Edit Dictionary\u{2026}";
pub const OPEN_SETTINGS_FILE: &str = "Open Settings File\u{2026}";
pub const OPEN_AT_LOGIN: &str = "Open at Login";
pub const CHECK_SETUP: &str = "Check Setup\u{2026}";
/// Where there is a settings window, the line that opens it, in place of most of the menu.
pub const SETTINGS: &str = "Settings\u{2026}";
pub const LICENCES: &str = "Licences\u{2026}";
pub const QUIT: &str = "Quit Dhvani";

pub fn only(lang: Lang) -> String {
    format!("{} Only", lang.english_name())
}

// The first line of the menu: what Dhvani is doing, or what it needs.
pub const LISTENING: &str = "Listening\u{2026}";
pub const WRITING: &str = "Writing\u{2026}";
pub const GETTING_READY: &str = "Getting ready\u{2026}";

/// What to choose in the menu for help: the settings window where there is one (`window`), else the setup window.
fn choose(window: bool) -> &'static str {
    if window {
        "Choose Settings."
    } else {
        "Choose Check Setup."
    }
}

/// Where another key is picked.
fn under_key(window: bool) -> &'static str {
    if window { "in Settings" } else { "under Key" }
}

pub fn no_language(window: bool) -> String {
    format!("No language is downloaded. {}", choose(window))
}

pub fn mic_denied(window: bool) -> String {
    format!("Dhvani may not use the microphone. {}", choose(window))
}

pub fn mic_not_asked(window: bool) -> String {
    format!(
        "macOS has not asked about the microphone yet. {}",
        choose(window)
    )
}

/// The settings window's card says more: what to set, and where.
pub fn paste_missed(app: &str, window: bool) -> String {
    format!("Nothing was pasted into {app}. {}", choose(window))
}

pub fn key_failed(window: bool) -> String {
    format!(
        "The key could not be set. Pick another {}.",
        under_key(window)
    )
}

pub const LOGIN_NEEDS_APPROVAL: &str = "Allow Dhvani under Login Items in System Settings.";
pub const LOGIN_FAILED: &str = "Opening at login could not be changed. Try in System Settings.";
pub const SETTINGS_UNWRITABLE: &str = "The settings file could not be saved.";
pub const SETTINGS_UNREADABLE: &str = "The settings file could not be read.";

pub fn ready(keys: &str) -> String {
    format!("Ready. Hold {keys} to talk")
}

pub fn downloading(lang: Lang, percent: u8) -> String {
    format!("Downloading {}: {percent}%", lang.english_name())
}

pub fn download_stopped(lang: Lang, window: bool) -> String {
    format!(
        "The {} download stopped. {}",
        lang.english_name(),
        choose(window)
    )
}

pub fn left_out(lang: Lang, window: bool) -> String {
    format!(
        "{} was left out: it is not loaded. {}",
        lang.english_name(),
        choose(window)
    )
}

pub fn update_files(bytes: u64) -> String {
    format!(
        "Update speech files, {} MB",
        bytes.saturating_add(500_000) / 1_000_000
    )
}

pub fn no_files(lang: Lang) -> String {
    // The code as it was typed: the name alone would hide which one, "en-IN" being English too.
    format!(
        "Dhvani has no files for \"{}\". Check the settings file.",
        lang.code()
    )
}

pub const UPDATING: &str = "Updating speech files…";
pub const UPDATE_FAILED: &str = "The update did not finish. The old speech files are still in use.";

pub fn needs_download_again(lang: Lang, window: bool) -> String {
    format!(
        "{} needs downloading again. {}",
        lang.english_name(),
        choose(window)
    )
}

pub fn not_downloaded(lang: Lang, window: bool) -> String {
    format!(
        "{} is not downloaded. {}",
        lang.english_name(),
        choose(window)
    )
}

pub fn key_taken(keys: &str, window: bool) -> String {
    format!(
        "Another app uses {keys}. Pick another {}.",
        under_key(window)
    )
}

/// A newly chosen key was refused: the one before still works.
pub fn key_kept(refused: &str, kept: &str) -> String {
    format!("Another app uses {refused}. Still using {kept}.")
}

/// After the start that moved somebody off the old default key. The one thing that tells them why it stopped
/// working, so it names both keys. `in_window`: it stands in the settings window, not in the menu.
pub fn key_changed(in_window: bool) -> String {
    format!(
        "Your key is now {}. To go back, choose {} {}.",
        KeySpec::default().label(),
        crate::settings::old_default().label(),
        if in_window {
            "under Key"
        } else {
            "under Key in Settings"
        }
    )
}

pub fn key_unsupported(keys: &str, window: bool) -> String {
    format!(
        "This computer cannot use {keys}. Pick another {}.",
        under_key(window)
    )
}

/// `place` is where in the file, in the parser's words, which never quote the file.
pub fn settings_broken(place: &str) -> String {
    format!("The settings file has a mistake ({place}). Choices are not saved until it is mended.")
}

/// The entries that change nothing, by name, so that they can be found in the file. A long list and a long entry
/// are cut: this is one line of a menu.
pub fn ignored_words(words: &[String]) -> String {
    const NAMED: usize = 3;
    const LONGEST: usize = 24;
    let mut named: Vec<String> = words
        .iter()
        .take(NAMED)
        .map(|word| match word.char_indices().nth(LONGEST) {
            Some((end, _)) => format!("\u{201c}{}\u{2026}\u{201d}", &word[..end]),
            None => format!("\u{201c}{word}\u{201d}"),
        })
        .collect();
    if words.len() > NAMED {
        named.push(format!("{} more", words.len() - NAMED));
    }
    let (last, rest) = named
        .split_last()
        .map_or(("", &[][..]), |(l, r)| (l.as_str(), r));
    let list = if rest.is_empty() {
        last.to_owned()
    } else {
        format!("{} and {last}", rest.join(", "))
    };
    format!("No effect from the dictionary: {list}.")
}

pub fn setting_fell_back(key: &str) -> String {
    format!("Settings file: \u{201c}{key}\u{201d} was not understood, so the usual value is used.")
}

// The settings window: the left side, which says whether everything works.
pub const READY_TO_TALK: &str = "Ready to talk";
pub const PASTING_TITLE: &str = "Pasting";
pub const LANGUAGES_TITLE: &str = "Languages";
pub const FILES_TITLE: &str = "Speech files";
pub const SHOW_ME_HOW: &str = "Show Me How\u{2026}";
pub const ADD_APPS: &str = "Add Apps\u{2026}";
pub const CHOOSE_KEY: &str = "Choose Another Key";
pub const DOWNLOAD: &str = "Download\u{2026}";
pub const TRY_AGAIN: &str = "Try Again";
pub const MIC_NOT_ASKED: &str = "macOS has not asked yet.";
pub const MIC_REFUSED: &str =
    "macOS does not let Dhvani use it. Nothing can be heard until it does.";
/// The menu's first line after a start at login that kept the unfinished setup's window away.
pub const SETUP_WAITS: &str = "Setup is not finished. Open Dhvani again.";
pub const NO_MICROPHONE: &str = "No microphone is connected.";
pub const LID_SHUT: &str = "The lid is shut, so this Mac\u{2019}s own microphone is off.";
pub const PRESS_TO_PASTE: &str = "You press \u{2318}V yourself after speaking.";
pub const LISTED_DHVANI: &str = "macOS lists Dhvani as allowed.";
pub const LISTED_NONE: &str = "macOS lists none of the apps open now.";
pub const LISTED_NO_OTHER: &str = "macOS lists none of the other apps open now.";
pub const NEWER_FILES: &str = "Newer speech files are available.";
pub const NO_LANGUAGE_CARD: &str = "No language is downloaded.";
pub const NO_WORDS: &str = "No words yet";

/// The heading when nothing needs the person, and when some things do.
pub fn things_need_you(count: usize) -> String {
    match count {
        1 => "One thing needs you".to_owned(),
        2 => "Two things need you".to_owned(),
        3 => "Three things need you".to_owned(),
        4 => "Four things need you".to_owned(),
        _ => format!("{count} things need you"),
    }
}

pub fn hold_to_talk(keys: &str) -> String {
    format!("Hold {keys}, speak, let go.")
}

pub fn still_talk(keys: &str) -> String {
    format!("You can still talk: hold {keys}.")
}

pub fn try_it(keys: &str) -> String {
    format!("Try it: hold {keys} and speak")
}

pub fn mic_allowed(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("Allowed. {name}."),
        None => "Allowed.".to_owned(),
    }
}

/// The names of the apps, short enough for a row: the first three and how many more.
pub fn names(list: &[&str]) -> String {
    const NAMED: usize = 3;
    let more = list.len().saturating_sub(NAMED);
    let mut shown: Vec<String> = list.iter().take(NAMED).map(|&n| n.to_owned()).collect();
    if more > 0 {
        shown.push(format!("{more} more"));
    }
    match shown.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

pub fn listed(list: &[&str]) -> String {
    format!(
        "macOS lists {} as allowed, of the apps open now. Elsewhere press \u{2318}V.",
        names(list)
    )
}

pub fn pasted_into(list: &[&str]) -> String {
    format!("Pasted into {}.", names(list))
}

pub fn nothing_pasted(app: &str, per_app: bool) -> String {
    // "Always" is the system's word for the choice beside each app (macOS 27.3).
    if per_app {
        format!("Nothing was pasted into {app}. Is it set to Always?")
    } else {
        format!("Nothing was pasted into {app}.")
    }
}

pub fn uses_key(keys: &str) -> String {
    format!("Another app uses {keys}.")
}

pub fn still_using(refused: &str, kept: &str) -> String {
    format!("Another app uses {refused}. Still using {kept}.")
}

pub fn cannot_use(keys: &str) -> String {
    format!("This Mac cannot use {keys}.")
}

pub const KEY_NOT_SET: &str = "The key could not be set.";
pub const LISTEN_FOR: &str = "Listen for";

pub fn download_stopped_here(lang: Lang) -> String {
    format!("The {} download stopped.", lang.english_name())
}

/// A sentence made for the menu, shown in the settings window itself: without the part that sends somebody
/// there.
pub fn without_place(note: &str) -> String {
    let choose = format!(" {}", choose(true));
    note.strip_suffix(choose.as_str())
        .unwrap_or(note)
        .to_owned()
}

pub fn downloaded(list: &[&str]) -> String {
    match list.len() {
        1 => format!("{} is downloaded.", list.join("")),
        _ => format!("{} are downloaded.", join_all(list)),
    }
}

pub fn missing_downloads(list: &[&str]) -> String {
    match list.len() {
        1 => format!("{} is not downloaded.", list.join("")),
        _ => format!("{} are not downloaded.", join_all(list)),
    }
}

fn join_all(list: &[&str]) -> String {
    match list.split_last() {
        None => String::new(),
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

pub fn downloading_percent(lang: Lang, percent: u8) -> String {
    format!("Downloading {}, {percent}%", lang.english_name())
}

pub fn stopped_at(done: u64, total: u64) -> String {
    // Whole megabytes, and never more than there are: as the setup window counts them.
    format!(
        "The download stopped at {} of {} MB. It carries on from there.",
        done / 1_000_000,
        total.saturating_add(500_000) / 1_000_000
    )
}

pub fn download_again(lang: Lang) -> String {
    format!("{} needs downloading again.", lang.english_name())
}

pub fn update_link(bytes: u64) -> String {
    format!("Update, {} MB", bytes.saturating_add(500_000) / 1_000_000)
}

pub fn words(count: usize) -> String {
    match count {
        0 => NO_WORDS.to_owned(),
        1 => "1 word".to_owned(),
        _ => format!("{count} words"),
    }
}

pub fn automatic_with(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{AUTOMATIC} ({name})"),
        None => AUTOMATIC.to_owned(),
    }
}

/// The microphone that was chosen is not there, so another is used.
pub fn not_connected(using: Option<&str>) -> String {
    match using {
        Some(name) => format!("Not connected (using {name})"),
        None => "Not connected".to_owned(),
    }
}

pub fn version(number: &str) -> String {
    format!("Dhvani {number}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names macOS uses for its own pages appear only where they name those pages.
    #[test]
    fn no_jargon() {
        let all = [
            ready("keys"),
            downloading(Lang::HINDI, 3),
            download_stopped(Lang::HINDI, true),
            needs_download_again(Lang::HINDI, true),
            no_files(Lang::HINDI),
            left_out(Lang::HINDI, true),
            update_files(34_000_000),
            UPDATING.into(),
            UPDATE_FAILED.into(),
            not_downloaded(Lang::HINDI, true),
            key_taken("keys", true),
            key_unsupported("keys", true),
            settings_broken("line 1"),
            ignored_words(&["Ab".to_owned(), "Cd".to_owned()]),
            setting_fell_back("hotkey"),
            GETTING_READY.into(),
            no_language(true),
            mic_denied(true),
            key_failed(true),
            mic_denied(false),
            mic_not_asked(true),
            paste_missed("Notes", true),
            things_need_you(2),
            hold_to_talk("keys"),
            MIC_NOT_ASKED.into(),
            MIC_REFUSED.into(),
            NO_MICROPHONE.into(),
            LID_SHUT.into(),
            PRESS_TO_PASTE.into(),
            listed(&["Mail", "Notes"]),
            pasted_into(&["Notes"]),
            nothing_pasted("Notes", true),
            downloaded(&["English"]),
            missing_downloads(&["Telugu", "Hindi"]),
            stopped_at(14_000_000, 32_000_000),
            downloading_percent(Lang::HINDI, 45),
            update_link(34_000_000),
            words(2),
            KEY_SHARED.into(),
            key_changed(true),
            key_changed(false),
            LOGIN_NEEDS_APPROVAL.into(),
            LOGIN_FAILED.into(),
            SETTINGS_UNWRITABLE.into(),
            SETTINGS_UNREADABLE.into(),
        ];
        for text in all {
            for word in [
                "Accessibility",
                // No key needs a permission any more.
                "Input Monitoring",
                "TCC",
                "IPC",
                "error",
                "pack",
                "model",
                "engine",
            ] {
                assert!(!text.contains(word), "{word} in {text}");
            }
        }
    }

    /// The note after the change of key is the one thing that says why the old key stopped working.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_note_after_the_change_of_key_names_both_keys() {
        assert_eq!(
            key_changed(true),
            "Your key is now Right Option. To go back, choose \u{2325}\u{21E7}Space under Key."
        );
        assert_eq!(
            key_changed(false),
            "Your key is now Right Option. To go back, choose \u{2325}\u{21E7}Space under Key in \
             Settings."
        );
    }
}
