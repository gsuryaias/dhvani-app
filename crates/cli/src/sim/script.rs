//! The script of a simulation: settings, how the pretend parts behave, and what happens when.
//!
//! ```toml
//! [settings]                  # any key of config.toml
//! languages = ["en"]
//!
//! [sim]                       # all optional
//! mic_start_ms = 100          # from StartMic to the first sound
//! recognize_ms = 150          # how long recognition takes on the simulated clock
//! key_state = "readable"      # or "unreadable", "stuck" (says held for ever)
//! paste = "reads"             # or "blocked", "not_kept", "silent", "fails"
//! read_ms = 50                # how long the app in front takes to read a paste; under 1500
//! paste_from_insert = false   # true: the paste begins inside insert, as it once did. A quit then types the
//!                             # last text, which is how 63-quit is shown to fail
//!
//! [[step]]                    # one `do` or one `say`
//! at = 1.0                    # seconds from the start; or `after` the step before (the default, 0);
//! do = "press"                # or `after_speech`: after the last clip has been spoken
//!
//! [[step]]
//! say = "en-1"                # someone starts to speak the recording en-1.wav
//! ```
//!
//! `do` is one of press, press_unseen (its release will never be seen), release, lose_release (the key goes up
//! unnoticed), typed (another key goes down; `since` says how many seconds before now it went down after, and
//! without it the key is surely after the press), esc, quit, paste_by_hand, mic_lost, mic_denied and engine_fails
//! (both: the next time), and download (with file, languages, status and percent).

use std::time::Duration;

use dhvani_core::{DownloadError, DownloadState, DownloadStatus, Lang, Settings, config};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(default)]
    settings: toml::Table,
    #[serde(default)]
    sim: Parts,
    #[serde(default, rename = "step")]
    steps: Vec<RawStep>,
}

/// How the pretend parts behave.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Parts {
    pub mic_start_ms: u64,
    pub recognize_ms: u64,
    pub key_state: KeyState,
    pub paste: Paste,
    pub read_ms: u64,
    pub paste_from_insert: bool,
}

impl Default for Parts {
    fn default() -> Parts {
        Parts {
            mic_start_ms: 100,
            recognize_ms: 150,
            key_state: KeyState::Readable,
            paste: Paste::Reads,
            read_ms: 50,
            paste_from_insert: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    Readable,
    Unreadable,
    Stuck,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Paste {
    Reads,
    Blocked,
    NotKept,
    Silent,
    Fails,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    at: Option<f64>,
    after: Option<f64>,
    after_speech: Option<f64>,
    say: Option<String>,
    since: Option<f64>,
    #[serde(rename = "do")]
    action: Option<String>,
    file: Option<String>,
    languages: Option<Vec<Lang>>,
    status: Option<String>,
    percent: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Say(String),
    Press,
    PressUnseen,
    Release,
    LoseRelease,
    /// Another key, which went down after this long ago; None: after the hotkey's press.
    Typed(Option<Duration>),
    Esc,
    Quit,
    PasteByHand,
    MicLost,
    MicDenied,
    EngineFails,
    Download(DownloadState),
}

/// When a step happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    At(Duration),
    After(Duration),
    AfterSpeech(Duration),
}

#[derive(Debug)]
pub struct Step {
    pub when: When,
    pub action: Action,
}

pub struct Script {
    pub settings: Settings,
    pub parts: Parts,
    pub steps: Vec<Step>,
}

/// The messages name the step, counted from 1.
pub fn parse(source: &str) -> Result<Script, String> {
    let raw: Raw = toml::from_str(source).map_err(|e| e.message().to_owned())?;
    let settings = toml::to_string(&raw.settings).map_err(|e| e.to_string())?;
    let loaded = config::parse(&settings);
    if let Some(note) = loaded.notes.first() {
        return Err(format!("[settings] {note}"));
    }
    let steps = raw
        .steps
        .into_iter()
        .enumerate()
        .map(|(at, step)| read_step(step).map_err(|e| format!("step {}: {e}", at + 1)))
        .collect::<Result<_, _>>()?;
    Ok(Script {
        settings: loaded.settings,
        parts: raw.sim,
        steps,
    })
}

fn seconds(value: f64) -> Result<Duration, String> {
    Duration::try_from_secs_f64(value).map_err(|_| format!("{value} is not a time"))
}

fn read_step(step: RawStep) -> Result<Step, String> {
    let when = match (step.at, step.after, step.after_speech) {
        (Some(at), None, None) => When::At(seconds(at)?),
        (None, after, None) => When::After(seconds(after.unwrap_or(0.0))?),
        (None, None, Some(after)) => When::AfterSpeech(seconds(after)?),
        _ => return Err("only one of at, after and after_speech".into()),
    };
    let download_keys = step.file.is_some()
        || step.languages.is_some()
        || step.status.is_some()
        || step.percent.is_some();
    let since = step.since.map(seconds).transpose()?;
    let action = match (step.say, step.action.as_deref()) {
        (Some(clip), None) => Action::Say(clip),
        (None, Some(name)) => match name {
            "press" => Action::Press,
            "press_unseen" => Action::PressUnseen,
            "release" => Action::Release,
            "lose_release" => Action::LoseRelease,
            "typed" => Action::Typed(since),
            "esc" => Action::Esc,
            "quit" => Action::Quit,
            "paste_by_hand" => Action::PasteByHand,
            "mic_lost" => Action::MicLost,
            "mic_denied" => Action::MicDenied,
            "engine_fails" => Action::EngineFails,
            "download" => {
                let status = match step.status.as_deref() {
                    Some("queued") => DownloadStatus::Queued,
                    Some("fetching") => DownloadStatus::Fetching,
                    Some("ready") => DownloadStatus::Ready,
                    Some("stopped") => {
                        DownloadStatus::Stopped(DownloadError::Network("simulated".into()))
                    }
                    _ => {
                        return Err(
                            "download needs status queued, fetching, ready or stopped".into()
                        );
                    }
                };
                Action::Download(DownloadState {
                    file: step.file.ok_or("download needs a file")?,
                    languages: step.languages.unwrap_or_default(),
                    done: step.percent.unwrap_or(0),
                    total: 100,
                    status,
                })
            }
            other => return Err(format!("there is no step called {other}")),
        },
        _ => return Err("a step has either say or do".into()),
    };
    if download_keys && !matches!(action, Action::Download(_)) {
        return Err("file, languages, status and percent belong to download".into());
    }
    if since.is_some() && !matches!(action, Action::Typed(_)) {
        return Err("since belongs to typed".into());
    }
    Ok(Step { when, action })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_is_read() {
        let script = parse(
            "[settings]\nlanguages = [\"te\"]\n[sim]\nkey_state = \"stuck\"\n\
             [[step]]\nat = 1.5\ndo = \"press\"\n[[step]]\nsay = \"te-1\"\n\
             [[step]]\nafter_speech = 0.25\ndo = \"release\"\n\
             [[step]]\nafter = 2\ndo = \"download\"\nfile = \"a.tzf\"\nstatus = \"ready\"\n",
        )
        .expect("reads");
        assert_eq!(script.settings.languages, [Lang::TELUGU]);
        assert_eq!(script.parts.key_state, KeyState::Stuck);
        assert_eq!(script.parts.recognize_ms, 150);
        assert_eq!(script.steps[0].when, When::At(Duration::from_millis(1500)));
        assert_eq!(script.steps[1].action, Action::Say("te-1".into()));
        assert_eq!(script.steps[1].when, When::After(Duration::ZERO));
        assert_eq!(
            script.steps[2].when,
            When::AfterSpeech(Duration::from_millis(250))
        );
    }

    #[test]
    fn a_typed_key_says_when_it_went_down_after_or_nothing() {
        let script = parse("[[step]]\ndo = \"typed\"\n[[step]]\ndo = \"typed\"\nsince = 0.55\n")
            .expect("reads");
        assert_eq!(script.steps[0].action, Action::Typed(None));
        assert_eq!(
            script.steps[1].action,
            Action::Typed(Some(Duration::from_millis(550)))
        );
        assert!(parse("[[step]]\ndo = \"press\"\nsince = 1\n").is_err());
    }

    #[test]
    fn mistakes_are_refused_and_named() {
        for (source, said) in [
            ("[[step]]\ndo = \"jump\"\n", "step 1"),
            (
                "[[step]]\ndo = \"press\"\nsay = \"x\"\n",
                "either say or do",
            ),
            (
                "[[step]]\nat = 1\nafter = 1\ndo = \"press\"\n",
                "only one of",
            ),
            ("[[step]]\nat = -1\ndo = \"press\"\n", "not a time"),
            (
                "[[step]]\ndo = \"press\"\nfile = \"x\"\n",
                "belong to download",
            ),
            (
                "[[step]]\ndo = \"download\"\nstatus = \"ready\"\n",
                "needs a file",
            ),
            ("[settings]\nmixing = \"no\"\n", "[settings] mixing"),
            ("[sim]\nrecognise_ms = 1\n", "recognise_ms"),
        ] {
            let error = parse(source).err().expect(source);
            assert!(error.contains(said), "{source}: {error}");
        }
    }
}
