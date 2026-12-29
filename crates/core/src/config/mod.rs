//! Reading and writing `config.toml`. The type is [`crate::Settings`].
//!
//! The file is the user's: what they add, keys Dhvani does not know included, and their comments stay when
//! Dhvani writes a change. A value that cannot be read falls back to its default, on its own, and is reported.
//! A save writes a new file beside the old one and renames it over, so there is never half a file.
//!
//! The dictionary and the replacements hold names, so no message here repeats a value.

#[cfg(test)]
mod old_file_tests;
mod write;

use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use thiserror::Error;
use toml::de::{DeTable, DeValue};

pub use write::{render, update};

use crate::{KeySpec, Lang, MicChoice, Mixing, Replacement, Settings};

/// What a file gave: the settings to use, and what was wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub settings: Settings,
    pub notes: Vec<Note>,
    /// There was no file. [`save`] makes one.
    pub missing: bool,
}

/// Something in the file that Dhvani did not use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The setting, or the file's name when the whole file could not be read.
    pub key: String,
    pub kind: NoteKind,
    pub problem: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    /// Not a setting Dhvani knows. It is left in the file.
    Unknown,
    /// A value that cannot be used. The default is used instead.
    FellBack,
    /// The file is not TOML. All defaults are used; a save keeps a copy of it first.
    Broken,
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.key, self.problem)
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("the settings file could not be read: {0}")]
    Read(#[source] io::Error),
    #[error("the settings file could not be written: {0}")]
    Write(#[source] io::Error),
    /// The text says where, without quoting the file.
    #[error("the settings file has a mistake, so it was left alone: {0}")]
    Broken(String),
}

const FILE: &str = "config.toml";

/// Reads settings out of the text of a file.
pub fn parse(text: &str) -> Loaded {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let mut loaded = Loaded {
        settings: Settings::default(),
        notes: Vec::new(),
        missing: false,
    };
    let table = match DeTable::parse(text) {
        Ok(table) => table,
        Err(error) => {
            let line = error
                .span()
                .map(|span| 1 + text[..span.start.min(text.len())].matches('\n').count());
            let place = line
                .map(|line| format!("line {line}: "))
                .unwrap_or_default();
            loaded.notes.push(Note {
                key: FILE.into(),
                kind: NoteKind::Broken,
                // Only toml's own words: its long form quotes the line.
                problem: format!("{place}{}", error.message()),
            });
            return loaded;
        }
    };
    // In the order of the file, so that the notes read like it.
    let mut entries: Vec<_> = table.get_ref().iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    for (key, value) in entries {
        read_key(&mut loaded, key.get_ref(), value.get_ref());
    }
    loaded
}

fn read_key(loaded: &mut Loaded, key: &str, value: &DeValue<'_>) {
    let Loaded {
        settings, notes, ..
    } = loaded;
    let mut fell_back = |key: String, problem: &str| {
        notes.push(Note {
            key,
            kind: NoteKind::FellBack,
            problem: problem.into(),
        });
    };
    match key {
        "languages" => {
            let Some(entries) = value.as_array() else {
                return fell_back(key.into(), "needs a list, such as [\"en\", \"te\"]");
            };
            let mut languages = Vec::new();
            for (at, entry) in entries.iter().enumerate() {
                match text_of(entry.get_ref()).and_then(language) {
                    Some(lang) if !languages.contains(&lang) => languages.push(lang),
                    Some(_) => {}
                    None => fell_back(
                        format!("{key}[{}]", at + 1),
                        "is not a language code Dhvani knows, and is left out",
                    ),
                }
            }
            if languages.is_empty() {
                fell_back(key.into(), "has no language, so the usual ones are on");
            } else {
                settings.languages = languages;
            }
        }
        "forced" => match text_of(value) {
            Some(code) if code.eq_ignore_ascii_case("auto") => settings.forced = None,
            code => match code.and_then(language) {
                Some(lang) => settings.forced = Some(lang),
                None => fell_back(key.into(), "needs \"auto\" or a language code"),
            },
        },
        "hotkey" => match text_of(value).map(str::parse::<KeySpec>) {
            Some(Ok(hotkey)) => settings.hotkey = hotkey,
            Some(Err(error)) => fell_back(key.into(), &error.to_string()),
            None => fell_back(
                key.into(),
                "needs keys as text, such as \"Alt+Shift+Space\"",
            ),
        },
        "microphone" => match text_of(value) {
            Some(id) if id.eq_ignore_ascii_case("auto") || id.trim().is_empty() => {
                settings.microphone = MicChoice::Auto;
            }
            Some(id) => settings.microphone = MicChoice::Device(id.into()),
            None => fell_back(key.into(), "needs \"auto\" or a microphone's id as text"),
        },
        "mixing" => match text_of(value) {
            Some("off") => settings.mixing = Mixing::Off,
            Some("by_pause") => settings.mixing = Mixing::ByPause,
            Some("within_sentence") => settings.mixing = Mixing::WithinSentence,
            _ => fell_back(
                key.into(),
                "needs \"off\", \"by_pause\" or \"within_sentence\"",
            ),
        },
        "dictionary" => {
            let Some(entries) = value.as_array() else {
                return fell_back(key.into(), "needs a list of words");
            };
            settings.dictionary = Vec::new();
            for (at, entry) in entries.iter().enumerate() {
                match text_of(entry.get_ref()).filter(|word| !word.trim().is_empty()) {
                    Some(word) => settings.dictionary.push(word.into()),
                    None => fell_back(
                        format!("{key}[{}]", at + 1),
                        "is not a word, and is left out",
                    ),
                }
            }
        }
        "replacements" => {
            let Some(entries) = value.as_array() else {
                return fell_back(key.into(), "needs [[replacements]] blocks");
            };
            settings.replacements = Vec::new();
            for (at, entry) in entries.iter().enumerate() {
                let field = |name: &str| {
                    entry
                        .get_ref()
                        .as_table()
                        .and_then(|table| table.get(name))
                        .and_then(|value| text_of(value.get_ref()))
                };
                match (field("from"), field("to")) {
                    (Some(from), Some(to)) if !from.trim().is_empty() => {
                        settings.replacements.push(Replacement {
                            from: from.into(),
                            to: to.into(),
                        });
                    }
                    _ => fell_back(
                        format!("{key}[{}]", at + 1),
                        "needs \"from\" and \"to\" as text, and is left out",
                    ),
                }
            }
        }
        "remove_fillers" | "restore_clipboard" | "launch_at_login" => {
            let Some(on) = value.as_bool() else {
                return fell_back(key.into(), "needs true or false");
            };
            match key {
                "remove_fillers" => settings.remove_fillers = on,
                "restore_clipboard" => settings.restore_clipboard = on,
                _ => settings.launch_at_login = on,
            }
        }
        _ => notes.push(Note {
            key: key.into(),
            kind: NoteKind::Unknown,
            problem: "is not a setting of Dhvani; it is left as it is".into(),
        }),
    }
}

fn text_of<'a>(value: &'a DeValue<'_>) -> Option<&'a str> {
    value.as_str()
}

/// A code Dhvani has a name for.
fn language(code: &str) -> Option<Lang> {
    Lang::new(code).filter(|lang| lang.english_name() != lang.code())
}

/// Reads the file. A missing one gives the defaults.
pub fn load(path: &Path) -> Result<Loaded, ConfigError> {
    match read(path)? {
        Old::Text(text) => Ok(parse(&text)),
        Old::NotText => Ok(Loaded {
            settings: Settings::default(),
            notes: vec![Note {
                key: FILE.into(),
                kind: NoteKind::Broken,
                problem: "is not text".into(),
            }],
            missing: false,
        }),
        Old::None => Ok(Loaded {
            settings: Settings::default(),
            notes: Vec::new(),
            missing: true,
        }),
    }
}

/// Changes settings in the file as it is now, so that what the user typed there since it was last read stays.
/// This is what a menu item uses. Gives back what the file then holds, or [`ConfigError::Broken`] and no change
/// while the file has a mistake: one click must not put the defaults over a file the user is editing.
pub fn change(path: &Path, edit: impl FnOnce(&mut Settings)) -> Result<Settings, ConfigError> {
    let loaded = load(path)?;
    if let Some(note) = loaded.notes.iter().find(|n| n.kind == NoteKind::Broken) {
        return Err(ConfigError::Broken(note.problem.clone()));
    }
    let mut settings = loaded.settings;
    edit(&mut settings);
    save(path, &settings)?;
    Ok(settings)
}

/// Writes `settings` into the file, keeping what else it holds. Every setting that differs from the file is
/// written over, so `settings` must be newer than the file: to change one setting, use [`change`]. Makes the file and its folder when there is
/// none. A file that was not TOML is first copied to `config.toml.broken`.
pub fn save(path: &Path, settings: &Settings) -> Result<(), ConfigError> {
    // Through a link to the file it points at, so that the link stays one.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let old = read(&target)?;
    let new = match &old {
        Old::Text(text) if DeTable::parse(text.trim_start_matches('\u{FEFF}')).is_ok() => {
            let new = update(text, settings);
            if new == *text {
                return Ok(());
            }
            new
        }
        Old::None => render(settings),
        Old::Text(_) | Old::NotText => {
            fs::copy(&target, beside(&target, "broken")).map_err(ConfigError::Write)?;
            render(settings)
        }
    };
    replace_file(&target, new.as_bytes()).map_err(ConfigError::Write)
}

enum Old {
    None,
    Text(String),
    NotText,
}

fn read(path: &Path) -> Result<Old, ConfigError> {
    match fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8(bytes).map_or(Old::NotText, Old::Text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Old::None),
        Err(error) => Err(ConfigError::Read(error)),
    }
}

/// `config.toml` to `config.toml.<suffix>`.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(suffix);
    path.with_file_name(name)
}

fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    if let Some(folder) = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        fs::create_dir_all(folder)?;
    }
    let temporary = beside(
        path,
        &format!(
            "{}-{}.tmp",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ),
    );
    let written = (|| {
        let mut file = fs::File::options()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        // The user may have closed the file to others.
        if let Ok(old) = fs::metadata(path) {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        // The failure that matters is the one already in hand.
        let _ = fs::remove_file(&temporary);
    }
    written
}
