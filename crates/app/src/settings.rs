//! The settings file as the app follows it: read at start, changed by the menu, and read again when somebody
//! else has changed it. There is no watcher and no timer: the app looks when something else wakes it (a key
//! press, the menu being opened, the setup window coming to the front, the app being opened again).

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use dhvani_core::config::{self, ConfigError, Note, NoteKind};
use dhvani_core::{Chord, Key, KeySpec, Modifiers, Settings};

use crate::messages as say;

/// Size and time: enough to see that the file was saved again.
type Stamp = Option<(u64, SystemTime)>;

pub struct SettingsFile {
    path: PathBuf,
    stamp: Stamp,
    /// What is wrong with the file, in words for the menu.
    note: Option<String>,
    /// This start changed the old default key to the new one.
    key_changed: bool,
}

/// The key 0.2 gave everybody: Option+Shift+Space. Version 0.3 changes it to one key alone, once.
pub fn old_default() -> KeySpec {
    KeySpec::Chord(Chord {
        mods: Modifiers {
            alt: true,
            shift: true,
            ..Modifiers::default()
        },
        key: Key::Space,
    })
}

/// The mark that the old key has been looked at. A mark beside the settings file, like `setup-done`, so that who
/// picks Option+Shift+Space again keeps it.
fn key_mark(settings: &Path) -> PathBuf {
    settings.with_file_name("single-key")
}

/// Changes Option+Shift+Space, the old default, to the new one, once. Gives the settings to go on with, and whether
/// the key was changed. Only the Mac does this: Windows has never been released. A file that could not be read is
/// left alone, with no mark, and looked at again at the next start.
fn move_off_the_old_default(path: &Path, settings: Settings) -> (Settings, bool) {
    let mark = key_mark(path);
    if mark.exists() {
        return (settings, false);
    }
    // The mark first: a change that could not be noted would be made again at every start, over whatever the
    // person chose.
    if let Err(error) = std::fs::write(&mark, []) {
        tracing::warn!(%error, "the change of key could not be noted");
        return (settings, false);
    }
    if settings.hotkey != old_default() {
        return (settings, false);
    }
    match config::change(path, |s| s.hotkey = KeySpec::default()) {
        Ok(changed) => (changed, true),
        Err(error) => {
            tracing::warn!(%error, "the key could not be changed");
            if let Err(error) = std::fs::remove_file(&mark) {
                tracing::warn!(%error, "the mark could not be taken back");
            }
            (settings, false)
        }
    }
}

fn stamp(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

fn done_mark(settings: &Path) -> PathBuf {
    settings.with_file_name("setup-done")
}

fn note_of(notes: &[Note]) -> Option<String> {
    let broken = notes.iter().find(|n| n.kind == NoteKind::Broken);
    if let Some(note) = broken {
        // The parser's words begin with the line; they never quote the file.
        let place = note.problem.split(':').next().unwrap_or_default();
        return Some(say::settings_broken(place));
    }
    notes
        .iter()
        .find(|n| n.kind == NoteKind::FellBack)
        .map(|note| say::setting_fell_back(&note.key))
}

/// What the file held when the app started.
pub struct Opened {
    pub file: SettingsFile,
    pub settings: Settings,
    /// The setup has not been finished with its last button yet, so its window opens by itself.
    pub setup_due: bool,
}

impl SettingsFile {
    /// Reads `path`, making a commented file when there is none.
    pub fn open(path: PathBuf) -> Opened {
        let (settings, note, readable) = match config::load(&path) {
            Ok(loaded) => {
                if loaded.missing
                    && let Err(error) = config::save(&path, &loaded.settings)
                {
                    tracing::warn!(%error, "the settings file could not be made");
                }
                let broken = loaded.notes.iter().any(|n| n.kind == NoteKind::Broken);
                (loaded.settings, note_of(&loaded.notes), !broken)
            }
            Err(error) => {
                tracing::warn!(%error, "the settings file could not be read");
                let note = Some(say::SETTINGS_UNREADABLE.into());
                (Settings::default(), note, false)
            }
        };
        let (settings, key_changed) = if cfg!(target_os = "macos") && readable {
            move_off_the_old_default(&path, settings)
        } else {
            (settings, false)
        };
        let stamp = stamp(&path);
        let setup_due = !done_mark(&path).exists();
        Opened {
            file: SettingsFile {
                path,
                stamp,
                note,
                key_changed,
            },
            settings,
            setup_due,
        }
    }

    /// This start moved the person off the old default key, which they are to be told.
    pub fn key_was_changed(&self) -> bool {
        self.key_changed
    }

    /// The setup window's last button was pressed: from now on it opens only when asked for. A mark beside the
    /// settings file, not a line in it, because it is not a choice to be edited.
    pub fn finish_setup(&self) {
        if let Err(error) = std::fs::write(done_mark(&self.path), []) {
            tracing::warn!(%error, "the end of the setup could not be noted");
        }
    }

    /// The setup has not been finished. Looked at anew each time, because it may have been since the start.
    pub fn setup_due(&self) -> bool {
        !done_mark(&self.path).exists()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// The settings, if the file was saved since it was last read and can be read. A file with a mistake is
    /// left alone and what is in use stays.
    pub fn reload(&mut self) -> Option<Settings> {
        let now = stamp(&self.path);
        if now == self.stamp {
            return None;
        }
        self.stamp = now;
        match config::load(&self.path) {
            Ok(loaded) => {
                self.note = note_of(&loaded.notes);
                let broken = loaded.notes.iter().any(|n| n.kind == NoteKind::Broken);
                // A file that is gone, say while an editor replaces it, changes nothing.
                (!broken && !loaded.missing).then_some(loaded.settings)
            }
            Err(error) => {
                tracing::warn!(%error, "the settings file could not be read");
                self.note = Some(say::SETTINGS_UNREADABLE.into());
                None
            }
        }
    }

    /// Writes one change into the file as it is now, and gives the settings to use from here on. Where it cannot
    /// be written, because of a mistake in the file or a disk that refuses, the file is left alone, the change
    /// still counts for `current` until Dhvani quits, and the note says so.
    pub fn change(&mut self, current: &Settings, edit: impl Fn(&mut Settings)) -> Settings {
        match config::change(&self.path, &edit) {
            Ok(settings) => {
                self.stamp = stamp(&self.path);
                self.note = None;
                return settings;
            }
            Err(ConfigError::Broken(problem)) => {
                let place = problem.split(':').next().unwrap_or_default();
                self.note = Some(say::settings_broken(place));
            }
            Err(error) => {
                tracing::warn!(%error, "the settings file could not be saved");
                self.note = Some(say::SETTINGS_UNWRITABLE.into());
            }
        }
        let mut settings = current.clone();
        edit(&mut settings);
        settings
    }

    /// Makes the file if somebody removed it, so that there is something to open.
    pub fn ensure(&mut self, settings: &Settings) {
        if !self.path.exists() {
            if let Err(error) = config::save(&self.path, settings) {
                tracing::warn!(%error, "the settings file could not be made");
            }
            self.stamp = stamp(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let path = std::env::temp_dir().join(format!("dhvani-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).expect("a folder");
            Dir(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_first_run_makes_the_file_and_later_changes_are_seen() {
        let dir = Dir::new("settings");
        let path = dir.0.join("config.toml");
        let opened = SettingsFile::open(path.clone());
        assert!(opened.setup_due && path.exists());
        let mut file = opened.file;
        assert_eq!(file.reload(), None, "nothing changed");

        std::fs::write(&path, "languages = [\"te\"]\n").expect("written");
        let settings = file.reload().expect("changed");
        assert_eq!(settings.languages, vec![dhvani_core::Lang::TELUGU]);
        assert_eq!(file.note(), None);

        std::fs::write(&path, "languages = [\"te\"\n").expect("written");
        assert_eq!(file.reload(), None, "a mistake changes nothing");
        assert!(
            file.note().is_some_and(|n| n.contains("line")),
            "{:?}",
            file.note()
        );
        let changed = file.change(&settings, |s| s.remove_fillers = false);
        assert!(!changed.remove_fillers, "the choice counts");
        assert_eq!(
            changed.languages, settings.languages,
            "and nothing else moved"
        );
        let kept = std::fs::read_to_string(&path).expect("there");
        assert_eq!(kept, "languages = [\"te\"\n");

        std::fs::write(&path, "languages = [\"hi\"]\nhotkey = 4\n").expect("written");
        assert!(file.reload().is_some());
        assert!(
            file.note().is_some_and(|n| n.contains("hotkey")),
            "{:?}",
            file.note()
        );
        assert!(
            SettingsFile::open(path.clone()).setup_due,
            "the file alone says nothing about the setup"
        );
        file.finish_setup();
        assert!(!SettingsFile::open(path).setup_due);
    }

    /// What 0.2.0 wrote, which holds the old default.
    #[cfg(target_os = "macos")]
    const FILE_0_2_0: &str = include_str!("../../core/src/config/config-0.2.0.toml");

    #[cfg(target_os = "macos")]
    fn with(name: &str, text: &str) -> (Dir, PathBuf, PathBuf) {
        let dir = Dir::new(name);
        let path = dir.0.join("config.toml");
        std::fs::write(&path, text).expect("written");
        let mark = dir.0.join("single-key");
        (dir, path, mark)
    }

    #[cfg(target_os = "macos")]
    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).expect("there")
    }

    #[cfg(target_os = "macos")]
    fn right_option() -> KeySpec {
        "RightOption".parse().expect("a key")
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_old_default_is_changed_once_and_only_its_line() {
        let (_dir, path, mark) = with("key-old", FILE_0_2_0);
        let opened = SettingsFile::open(path.clone());
        assert!(mark.exists() && opened.file.key_was_changed());
        assert_eq!(opened.settings.hotkey, right_option());
        let new = read(&path);
        let changed: Vec<(&str, &str)> = FILE_0_2_0
            .lines()
            .zip(new.lines())
            .filter(|(before, after)| before != after)
            .collect();
        assert_eq!(
            changed,
            [("hotkey = \"Alt+Shift+Space\"", "hotkey = \"RightOption\"")]
        );
        assert_eq!(new.lines().count(), FILE_0_2_0.lines().count());

        // The next start finds the mark: nothing is said, and whoever picks the old key again keeps it.
        assert!(!SettingsFile::open(path.clone()).file.key_was_changed());
        std::fs::write(&path, FILE_0_2_0).expect("written");
        let again = SettingsFile::open(path.clone());
        assert_eq!(again.settings.hotkey, old_default());
        assert!(!again.file.key_was_changed());
        assert_eq!(read(&path), FILE_0_2_0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn another_key_a_file_with_none_and_a_new_file_only_get_the_mark() {
        for (name, text, key) in [
            (
                "key-other",
                FILE_0_2_0.replace("Alt+Shift+Space", "Ctrl+Shift+Space"),
                "Ctrl+Shift+Space",
            ),
            (
                "key-none",
                "languages = [\"te\"]\n".to_owned(),
                "RightOption",
            ),
        ] {
            let (_dir, path, mark) = with(name, &text);
            let opened = SettingsFile::open(path.clone());
            assert!(mark.exists() && !opened.file.key_was_changed(), "{name}");
            assert_eq!(opened.settings.hotkey.to_string(), key, "{name}");
            assert_eq!(read(&path), text, "{name}");
        }
        let dir = Dir::new("key-new");
        let path = dir.0.join("config.toml");
        let opened = SettingsFile::open(path.clone());
        assert!(dir.0.join("single-key").exists() && !opened.file.key_was_changed());
        assert_eq!(opened.settings.hotkey, right_option());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_that_cannot_be_read_is_left_for_the_next_start() {
        let broken = format!("{FILE_0_2_0}languages = [\n");
        let (_dir, path, mark) = with("key-broken", &broken);
        let opened = SettingsFile::open(path.clone());
        assert!(!mark.exists() && !opened.file.key_was_changed());
        assert_eq!(read(&path), broken);

        // A folder where the file should be cannot be read at all.
        let dir = Dir::new("key-unreadable");
        let path = dir.0.join("config.toml");
        std::fs::create_dir(&path).expect("a folder");
        let opened = SettingsFile::open(path);
        assert!(!dir.0.join("single-key").exists() && !opened.file.key_was_changed());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_mark_that_cannot_be_made_leaves_the_key() {
        let (_dir, path, mark) = with("key-no-mark", FILE_0_2_0);
        // A link into a folder that is not there: nothing is at its end, and nothing can be put there.
        std::os::unix::fs::symlink("/nonexistent-dhvani-folder/single-key", &mark).expect("a link");
        let opened = SettingsFile::open(path.clone());
        assert!(!opened.file.key_was_changed());
        assert_eq!(opened.settings.hotkey, old_default());
        assert_eq!(read(&path), FILE_0_2_0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_change_that_cannot_be_saved_takes_the_mark_back() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, path, mark) = with("key-read-only", FILE_0_2_0);
        // The settings file is a link into a folder that may not be written to.
        let kept = dir.0.join("kept");
        std::fs::create_dir(&kept).expect("a folder");
        let real = kept.join("config.toml");
        std::fs::rename(&path, &real).expect("moved");
        std::os::unix::fs::symlink(&real, &path).expect("a link");
        let may = |mode| {
            std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(mode))
                .expect("permissions")
        };
        may(0o500);
        let opened = SettingsFile::open(path);
        may(0o700);
        assert!(!mark.exists() && !opened.file.key_was_changed());
        assert_eq!(opened.settings.hotkey, old_default());
        assert_eq!(read(&real), FILE_0_2_0);
    }
}
