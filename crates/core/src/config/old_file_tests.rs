//! The file 0.1.0 wrote, as somebody may have left it: values chosen in the menu, a comment of their own and a key
//! Dhvani does not know. A later version reads it as it is, so that updating changes nothing.

use super::{NoteKind, parse, update};
use crate::{Lang, MicChoice, Mixing, Replacement, Settings};

const OLD: &str = include_str!("config-0.1.0.toml");

#[test]
fn the_file_of_0_1_0_keeps_its_values_and_what_was_added_to_it() {
    let loaded = parse(OLD);
    assert_eq!(
        loaded.settings,
        Settings {
            languages: vec![Lang::TELUGU, Lang::ENGLISH, Lang::HINDI],
            forced: Some(Lang::TELUGU),
            hotkey: "Ctrl+Alt+Shift+D".parse().expect("a hotkey"),
            microphone: MicChoice::Auto,
            mixing: Mixing::Off,
            dictionary: vec!["Kalamkari".into(), "Dhvani".into()],
            replacements: vec![Replacement {
                from: "git hub".into(),
                to: "GitHub".into(),
            }],
            remove_fillers: false,
            restore_clipboard: false,
            launch_at_login: true,
        }
    );
    let notes: Vec<_> = loaded
        .notes
        .iter()
        .map(|note| (note.key.as_str(), note.kind))
        .collect();
    assert_eq!(notes, [("pill_colour", NoteKind::Unknown)]);

    let mut changed = loaded.settings;
    changed.launch_at_login = false;
    // Only the line that changed differs: the comment and the unknown key stay where they were.
    assert_eq!(
        update(OLD, &changed),
        OLD.replace("launch_at_login = true", "launch_at_login = false")
    );
}

/// 0.1.0 also wrote the id of a microphone chosen in its menu.
#[test]
fn a_microphone_chosen_in_0_1_0_stays_chosen() {
    let old = OLD.replace(
        "microphone = \"auto\"",
        "microphone = \"coreaudio:made-up-microphone\"",
    );
    assert_ne!(old, OLD);
    let mut settings = parse(&old).settings;
    assert_eq!(
        settings.microphone,
        MicChoice::Device("coreaudio:made-up-microphone".into())
    );
    settings.launch_at_login = false;
    assert_eq!(
        update(&old, &settings),
        old.replace("launch_at_login = true", "launch_at_login = false")
    );
}

/// 0.2.0's file, as its `render` wrote it: the old default in words, which the app changes once (check
/// pipeline/97-old-key-once.sh).
#[test]
fn the_file_of_0_2_0_still_names_the_old_default() {
    let old = include_str!("config-0.2.0.toml");
    let loaded = parse(old);
    assert!(loaded.notes.is_empty(), "{:?}", loaded.notes);
    assert_eq!(loaded.settings.hotkey.to_string(), "Alt+Shift+Space");
    let mut changed = loaded.settings;
    changed.hotkey = "RightOption".parse().expect("a key");
    assert_eq!(
        update(old, &changed),
        old.replace("hotkey = \"Alt+Shift+Space\"", "hotkey = \"RightOption\"")
    );
}
