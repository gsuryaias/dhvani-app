//! `config.toml`: what is read, what is reported, and that a save keeps what the user wrote.

use std::fs;
use std::path::PathBuf;

use dhvani_core::config::{
    ConfigError, Loaded, NoteKind, change, load, parse, render, save, update,
};
use dhvani_core::*;

/// A folder of this test's own, removed when it is done.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("dhvani-config-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a test folder");
        Folder(path)
    }

    fn config(&self) -> PathBuf {
        self.0.join("config.toml")
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .expect("the folder")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("a name")
            })
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn notes(loaded: &Loaded) -> Vec<(&str, NoteKind)> {
    loaded
        .notes
        .iter()
        .map(|note| (note.key.as_str(), note.kind))
        .collect()
}

fn unusual() -> Settings {
    Settings {
        languages: vec![Lang::TELUGU, Lang::ENGLISH],
        forced: Some(Lang::TELUGU),
        hotkey: "RightOption".parse().expect("a hotkey"),
        microphone: MicChoice::Device("USB \"Mic\" \\ 2".into()),
        mixing: Mixing::WithinSentence,
        dictionary: vec!["కలంకారీ".into(), "a # b".into(), "[x]".into()],
        replacements: vec![
            Replacement {
                from: "git hub".into(),
                to: "GitHub".into(),
            },
            Replacement {
                from: "sign off".into(),
                to: "Regards,\nनमस्ते".into(),
            },
        ],
        remove_fillers: false,
        restore_clipboard: false,
        launch_at_login: true,
    }
}

#[test]
fn a_fresh_file_reads_back_as_the_settings_it_was_made_from() {
    for settings in [Settings::default(), unusual()] {
        let loaded = parse(&render(&settings));
        assert_eq!(loaded.settings, settings, "{}", render(&settings));
        assert_eq!(loaded.notes, []);
    }
}

#[test]
fn a_fresh_file_explains_itself_and_writes_the_hotkey_as_text() {
    let text = render(&Settings::default());
    for key in [
        "languages",
        "forced",
        "hotkey",
        "microphone",
        "mixing",
        "dictionary",
        "remove_fillers",
        "restore_clipboard",
        "launch_at_login",
    ] {
        let at = text.find(&format!("\n{key} = ")).expect(key);
        assert!(
            text[..at]
                .lines()
                .next_back()
                .is_some_and(|line| line.starts_with('#')),
            "no comment above {key}"
        );
    }
    let hotkey = format!("hotkey = \"{}\"", Settings::default().hotkey);
    assert!(text.contains(&hotkey), "{text}");
    assert!(text.contains("# [[replacements]]"));
}

#[test]
fn bad_values_fall_back_one_by_one_and_are_reported() {
    let loaded = parse(
        "languages = [\"te\", \"english\", 4]\n\
         forced = \"nobody\"\n\
         hotkey = \"Space\"\n\
         microphone = 3\n\
         mixing = \"sometimes\"\n\
         dictionary = [\"ok\", \"\", 1]\n\
         remove_fillers = \"no\"\n\
         restore_clipboard = false\n\
         launch_at_login = 1\n\
         colour = \"blue\"\n\
         [[replacements]]\n\
         from = \"a\"\n\
         to = \"b\"\n\
         [[replacements]]\n\
         from = \"\"\n\
         to = \"c\"\n\
         [[replacements]]\n\
         from = \"d\"\n",
    );
    let settings = Settings::default();
    assert_eq!(loaded.settings.languages, [Lang::TELUGU]);
    assert_eq!(loaded.settings.forced, None);
    assert_eq!(loaded.settings.hotkey, settings.hotkey);
    assert_eq!(loaded.settings.microphone, MicChoice::Auto);
    assert_eq!(loaded.settings.mixing, Mixing::ByPause);
    assert_eq!(loaded.settings.dictionary, ["ok"]);
    assert!(loaded.settings.remove_fillers);
    assert!(!loaded.settings.restore_clipboard, "the good one is kept");
    assert!(!loaded.settings.launch_at_login);
    assert_eq!(loaded.settings.replacements.len(), 1);
    use NoteKind::{FellBack, Unknown};
    assert_eq!(
        notes(&loaded),
        [
            ("languages[2]", FellBack),
            ("languages[3]", FellBack),
            ("forced", FellBack),
            ("hotkey", FellBack),
            ("microphone", FellBack),
            ("mixing", FellBack),
            ("dictionary[2]", FellBack),
            ("dictionary[3]", FellBack),
            ("remove_fillers", FellBack),
            ("launch_at_login", FellBack),
            ("colour", Unknown),
            ("replacements[2]", FellBack),
            ("replacements[3]", FellBack),
        ]
    );
}

#[test]
fn a_list_without_any_language_gives_the_usual_ones() {
    for text in [
        "languages = []",
        "languages = [\"xx\"]",
        "languages = \"te\"",
    ] {
        let loaded = parse(text);
        assert_eq!(loaded.settings.languages, Lang::DEFAULTS, "{text}");
        assert!(!loaded.notes.is_empty(), "{text}");
    }
    assert_eq!(parse("languages = [\"hi-Deva\", \"hi\"]").notes, []);
}

#[test]
fn a_file_that_is_not_toml_gives_the_defaults_and_names_the_line_without_quoting_it() {
    let loaded = parse("launch_at_login = true\ndictionary = [\"Secretname\"\nhotkey = \n");
    assert_eq!(loaded.settings, Settings::default());
    assert_eq!(notes(&loaded), [("config.toml", NoteKind::Broken)]);
    let said = loaded.notes[0].to_string();
    assert!(said.contains("line "), "{said}");
    assert!(!said.contains("Secretname"), "{said}");
}

const BY_HAND: &str = "\
# my file
languages = [\"en\", \"te\"] # the two I use
hotkey = 'Alt+Shift+Space'
colour = \"blue\" # not Dhvani's
mixing = \"sometimes\"

[[replacements]]
from = \"a\"
to = \"b\"

# about the next one
[[replacements]]
from = \"c\"
to = \"\"\"
[not a header]\"\"\"

# my own section
[mine]
kept = true
";

#[test]
fn a_change_touches_only_what_changed() {
    let mut settings = parse(BY_HAND).settings;
    assert_eq!(update(BY_HAND, &settings), BY_HAND);

    settings.languages = vec![Lang::HINDI];
    let new = update(BY_HAND, &settings);
    assert_eq!(
        new,
        BY_HAND.replace("[\"en\", \"te\"]", "[\"hi\"]"),
        "only the value"
    );

    // A key that is not there yet goes above the first table.
    settings.launch_at_login = true;
    let new = update(&new, &settings);
    let added = new.find("launch_at_login = true").expect("the key");
    assert!(
        added < new.find("[[replacements]]").expect("blocks"),
        "{new}"
    );
    assert_eq!(parse(&new).settings, settings, "{new}");
    for kept in [
        "# my file",
        "# the two I use",
        "colour = \"blue\" # not Dhvani's",
        "mixing = \"sometimes\"",
        "[mine]\nkept = true",
    ] {
        assert!(new.contains(kept), "lost {kept:?}:\n{new}");
    }
}

#[test]
fn changing_the_replacements_keeps_everything_around_them() {
    let mut settings = parse(BY_HAND).settings;
    settings.replacements = vec![Replacement {
        from: "x".into(),
        to: "y".into(),
    }];
    let new = update(BY_HAND, &settings);
    assert_eq!(parse(&new).settings, settings, "{new}");
    for kept in [
        "# my file",
        "colour = \"blue\"",
        "# about the next one",
        "# my own section\n[mine]\nkept = true",
    ] {
        assert!(new.contains(kept), "lost {kept:?}:\n{new}");
    }
    assert!(!new.contains("from = \"c\""), "{new}");
    // Saving again and again must not grow the file.
    let mut text = new.clone();
    for _ in 0..3 {
        settings.replacements[0].to.push('!');
        text = update(&text, &settings);
    }
    settings.replacements[0].to.truncate(1);
    assert_eq!(
        update(&text, &settings).lines().count(),
        new.lines().count()
    );
}

#[test]
fn an_inline_list_of_replacements_is_changed_in_place() {
    let old = "replacements = [{ from = \"a\", to = \"b\" }] # mine\n";
    let mut settings = parse(old).settings;
    settings.replacements[0].to = "c".into();
    let new = update(old, &settings);
    assert!(new.ends_with("# mine\n"), "{new}");
    assert_eq!(parse(&new).settings, settings, "{new}");
}

#[test]
fn a_file_from_windows_keeps_its_line_ends() {
    let old = BY_HAND.replace('\n', "\r\n");
    let mut settings = parse(&old).settings;
    settings.languages = vec![Lang::HINDI];
    settings.launch_at_login = true;
    let new = update(&old, &settings);
    assert_eq!(parse(&new).settings, settings);
    assert_eq!(
        new.matches('\n').count(),
        new.matches("\r\n").count(),
        "{new:?}"
    );
}

#[test]
fn odd_shapes_still_save() {
    // `dictionary` as a table cannot be changed in place; the rest of the file is kept.
    let old = "mine = 1\n[dictionary]\nx = 2\n";
    let settings = Settings {
        dictionary: vec!["word".into()],
        ..Settings::default()
    };
    let new = update(old, &settings);
    assert_eq!(parse(&new).settings, settings, "{new}");
    assert!(new.contains("mine = 1"), "{new}");
}

#[test]
fn save_makes_the_folder_and_leaves_no_temporary_file() {
    let folder = Folder::new("fresh");
    let path = folder.0.join("deeper/config.toml");
    let loaded = load(&path).expect("loads");
    assert!(loaded.missing);
    assert_eq!(loaded.settings, Settings::default());
    save(&path, &unusual()).expect("saves");
    assert_eq!(load(&path).expect("loads").settings, unusual());
    save(&path, &Settings::default()).expect("saves");
    assert_eq!(load(&path).expect("loads").settings, Settings::default());
    let names: Vec<_> = fs::read_dir(folder.0.join("deeper"))
        .expect("the folder")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    assert_eq!(names, ["config.toml"]);
}

#[test]
fn a_broken_file_is_copied_before_it_is_replaced() {
    for broken in [b"hotkey = [".to_vec(), vec![0xFF, 0xFE, 0x00]] {
        let folder = Folder::new("broken");
        fs::write(folder.config(), &broken).expect("write");
        let loaded = load(&folder.config()).expect("loads");
        assert_eq!(notes(&loaded), [("config.toml", NoteKind::Broken)]);
        save(&folder.config(), &loaded.settings).expect("saves");
        assert_eq!(folder.names(), ["config.toml", "config.toml.broken"]);
        assert_eq!(
            fs::read(folder.0.join("config.toml.broken")).expect("the copy"),
            broken
        );
        assert_eq!(load(&folder.config()).expect("loads").notes, []);
    }
}

#[test]
fn a_menu_choice_keeps_what_was_typed_since_the_file_was_read() {
    let folder = Folder::new("menu");
    let path = folder.config();
    save(&path, &Settings::default()).expect("saves");
    let mut typed = fs::read_to_string(&path).expect("reads");
    typed = typed.replace("dictionary = []", "dictionary = [\"Kalamkari\"] # mine");
    typed.push_str("\n[[replacements]]\nfrom = \"git hub\"\nto = \"GitHub\"\n");
    fs::write(&path, &typed).expect("writes");

    let now = change(&path, |settings| settings.launch_at_login = true).expect("changes");
    assert_eq!(now.dictionary, ["Kalamkari"]);
    assert_eq!(now.replacements.len(), 1);
    assert_eq!(
        fs::read_to_string(&path).expect("reads"),
        typed.replace("launch_at_login = false", "launch_at_login = true")
    );
}

#[test]
fn a_menu_choice_leaves_a_file_with_a_mistake_alone() {
    let folder = Folder::new("mistake");
    fs::write(folder.config(), "hotkey = [").expect("writes");
    let tried = change(&folder.config(), |settings| settings.launch_at_login = true);
    assert!(matches!(tried, Err(ConfigError::Broken(_))), "{tried:?}");
    assert_eq!(folder.names(), ["config.toml"]);
    assert_eq!(fs::read(folder.config()).expect("reads"), b"hotkey = [");
}

#[test]
fn a_rule_that_stays_keeps_its_comments_when_others_come_and_go() {
    let rule = |from: &str, to: &str| Replacement {
        from: from.into(),
        to: to.into(),
    };
    let old = "[[replacements]]\n# how we spell it\nfrom = \"git hub\"\nto = \"GitHub\"\nnote = 1\n\n\
               [[replacements]]\nfrom = \"a\"\nto = \"b\"\n\n[[replacements]]\nfrom = \"half written\"\n";
    let mut settings = parse(old).settings;
    settings.replacements = vec![rule("git hub", "GitHub"), rule("c", "d")];
    let new = update(old, &settings);
    assert_eq!(parse(&new).settings, settings, "{new}");
    for kept in ["# how we spell it", "note = 1", "from = \"half written\""] {
        assert!(new.contains(kept), "lost {kept:?} in {new}");
    }
    assert!(!new.contains("from = \"a\""), "{new}");
}

#[test]
fn an_unchanged_file_is_not_written_again() {
    let folder = Folder::new("same");
    fs::write(folder.config(), BY_HAND).expect("write");
    let before = fs::metadata(folder.config())
        .expect("there")
        .modified()
        .ok();
    std::thread::sleep(std::time::Duration::from_millis(20));
    save(&folder.config(), &parse(BY_HAND).settings).expect("saves");
    let after = fs::metadata(folder.config())
        .expect("there")
        .modified()
        .ok();
    assert_eq!(before, after);
}

#[cfg(unix)]
#[test]
fn a_link_stays_a_link_and_closed_permissions_stay_closed() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let folder = Folder::new("link");
    let real = folder.0.join("real.toml");
    fs::write(&real, "launch_at_login = false\n").expect("write");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("chmod");
    symlink(&real, folder.config()).expect("link");
    let settings = Settings {
        launch_at_login: true,
        ..Settings::default()
    };
    save(&folder.config(), &settings).expect("saves");
    assert!(folder.config().is_symlink());
    assert!(
        fs::read_to_string(&real)
            .expect("real")
            .contains("launch_at_login = true")
    );
    let mode = fs::metadata(&real).expect("there").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_save_that_cannot_happen_says_so() {
    let folder = Folder::new("blocked");
    fs::write(folder.0.join("file"), "x").expect("write");
    let under_a_file = folder.0.join("file/config.toml");
    let error = save(&under_a_file, &Settings::default()).expect_err("cannot");
    assert!(error.to_string().contains("settings file"), "{error}");
}

mod whatever_is_in_them {
    use super::*;
    use proptest::prelude::*;

    /// Any characters, with the ones TOML cares about often.
    fn text() -> impl Strategy<Value = String> {
        prop_oneof![
            "[a-z\"'#=\\[\\]\\\\\n\r\t ]{0,12}",
            "\\PC{0,8}",
            any::<String>(),
        ]
    }

    fn word() -> impl Strategy<Value = String> {
        text().prop_filter("needs a letter", |word| !word.trim().is_empty())
    }

    fn settings() -> impl Strategy<Value = Settings> {
        let rule = (word(), text()).prop_map(|(from, to)| Replacement { from, to });
        (
            prop::collection::vec(word(), 0..4),
            prop::collection::vec(rule, 0..4),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(dictionary, replacements, fillers, login)| Settings {
                dictionary,
                replacements,
                remove_fillers: fillers,
                launch_at_login: login,
                ..Settings::default()
            })
    }

    proptest! {
        #[test]
        fn a_change_from_any_settings_to_any_other_reads_back(a in settings(), b in settings()) {
            let first = render(&a);
            prop_assert_eq!(&parse(&first).settings, &a, "{}", first);
            let second = update(&first, &b);
            prop_assert_eq!(&parse(&second).settings, &b, "{}", second);
            // And with the user's own lines around it.
            let by_hand = format!("# mine\n{first}\n[mine]\nx = 1\n");
            let third = update(&by_hand, &b);
            prop_assert_eq!(&parse(&third).settings, &b, "{}", third);
            prop_assert!(third.contains("# mine\n") && third.contains("x = 1"), "{}", third);
        }

        #[test]
        fn no_text_stops_the_reader(file in any::<String>()) {
            let loaded = parse(&file);
            let _ = update(&file, &loaded.settings);
            let _ = update(&file, &Settings::default());
        }
    }
}
