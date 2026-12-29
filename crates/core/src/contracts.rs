//! What every part of Dhvani shares.
//!
//! # How the parts talk
//!
//! - The state machine is pure. It gets an [`Event`] and the time, and returns [`Effect`]s. The app carries them out.
//! - Every trait here is called on the main thread, except [`Recognizer`], which the speech thread calls.
//!   **No call waits.** What happens next comes back later as an event carrying the same [`SessionId`].
//! - An [`EventSender`] only queues. A part may call it from inside one of its own methods, and it never calls
//!   back into the part.
//! - Events that are already queued may arrive late, after a cancel or a quit. The machine drops them by id.
//! - Nothing here reads a clock. Time is passed to the machine.
//! - Spoken words travel as [`Spoken`], whose `Debug` shows only the length. [`Spoken::reveal`] is the one way
//!   to read them, and is easy to search for in a review.
//!
//! # The walks
//!
//! `E:` is what arrives, `M:` what the machine answers. `tests/walks.rs` runs them on the fakes.
//! Times in brackets are the plan's rules; the machine owns them.
//!
//! **One held dictation.**
//! E `KeyDown` M `StartMic(1)`, `ListenForCancel(true)`, `Show(Starting)`.
//! E `MicLive(1)`, then `MicLevel(1, …)` M `Show(Listening)` with the level and the time since the press.
//! E `KeyUp` (0.3 s or more after the press) M `StopMic(1)`, `ListenForCancel(false)`, `Show(Writing)`.
//! E `Heard` M `Recognize`. E `Transcribed(1, Ok)` M `Insert(1, text)` (no words: `Show(NothingHeard)`).
//! E `Inserted(1, Read)` M `Show(Done)`. E `Inserted(1, Pasted(Restored))` M nothing. Later `Wake` M `Show(Hidden)`.
//!
//! **One double-tap dictation.**
//! E `KeyDown` M the same as for a hold, because nobody can know yet that it is a tap. E `KeyUp` (under 0.3 s): a
//! tap. The machine waits up to 0.4 s from the release.
//! E `KeyDown` M `CancelMic(1)`, `StartMic(2)`: the dictation is the second recording. E `KeyUp` (under 0.3 s) M `Show(HandsFree)`,
//! which names the hotkey. No key is held, so no `CheckKey`. E `KeyDown` M `StopMic`, `ListenForCancel(false)`,
//! `Show(Writing)`. E `KeyUp` M nothing: it belongs to the press that finished. The rest is as above.
//! A second press held longer than 0.3 s is an ordinary held dictation. A tap with no second press is dropped,
//! at the latest when the 0.4 s are over:
//! `CancelMic`, `ListenForCancel(false)`, `Show(Hidden)`.
//!
//! **One cancel.** E `Cancel` while recording, held or hands-free: M `CancelMic`, `ListenForCancel(false)`,
//! `Show(Cancelled)`. No `Heard` follows. The `KeyUp` that may follow means nothing.
//!
//! **A lost key release, key state readable.** While a key is held the machine wakes every 0.25 s.
//! E `Wake` M `CheckKey` (the app calls [`Hotkeys::is_held`] and sends the answer). E `KeyHeld(Some(false))`
//! twice in a row M the same effects as a `KeyUp`. One `false` followed by `true` changes nothing.
//!
//! **A lost release, key state unreadable.** E `KeyHeld(None)` each time: nothing to decide on. At 4:30
//! M `Show(EndingSoon)`, at 5:00 M `StopMic`, `ListenForCancel(false)`, `Show(Writing)`, and the machine no
//! longer counts the key as held, so the text is not kept waiting and a later `KeyUp` is ignored.
//! The same 5 minutes end a hands-free recording.
//!
//! **A press whose release can never be seen** (Windows, an administrator's window in front):
//! `KeyDown { release_visible: false }` starts a hands-free dictation at once; no `KeyUp` follows and the key is
//! never checked; the next press finishes it.
//!
//! **A blocked paste.** E `Inserted(1, Waiting(NotAllowed))` M `Show(PressToPaste)`. Then either the user pastes
//! by hand (`Read`, then `Pasted`), or nobody does and `Inserted(1, OnClipboard(NotAllowed))` follows.
//!
//! **A paste whose old clipboard was not kept.** `Inserted(1, Read)`, then `Inserted(1, Pasted(NotKept))`
//! M `Show(EarlierCopyReplaced)`.
//!
//! **A microphone that disappears.** E `MicLost(1, Disconnected, Some(audio))` M `ListenForCancel(false)`,
//! `Show(MicLost)`, `Recognize(audio)`: what was caught is still written. With `None`, only the message.
//! A later `KeyUp` means nothing. `MicError::Denied` shows `MicDenied`, `NoDevice` shows a `Problem`.
//!
//! **An engine error.** E `Transcribed(1, Err)` M `Show(Problem(…))`. Later dictations carry on: a failed one
//! produces nothing to insert and so cannot hold up the order.
//!
//! **Quitting in the middle.** E `Quit` M `CancelMic` (a running recording), `ListenForCancel(false)`. From then
//! on the hotkey is ignored. A dictation that is stopped but not yet written is waited for, at most 15 s: the pill
//! says `Show(Writing)`, and the app goes on delivering events and wake-ups. When nothing is pending, or the time
//! is over, M `Insert` for each text in order, `Show(Hidden)`, `FinishInserting`. With nothing pending this is the
//! answer to `Quit` itself. `FinishInserting` is always the last effect: the app runs it and then exits.
//! [`Inserter::finish`] leaves a text nobody has read on the clipboard.
//!
//! **Order.** Texts are inserted in the order they were spoken. A text that is ready while the talk key is held
//! for the next dictation waits until the release; in hands-free mode it goes in at once. The inserter queues
//! a text that arrives while the previous paste is still settling.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// One dictation, from key press to inserted text. The machine hands the numbers out in rising order.
pub type SessionId = u64;

// ---------------------------------------------------------------------------------------------------------------
// Languages and words
// ---------------------------------------------------------------------------------------------------------------

/// A language code as TinyASR writes it: `en`, `te`, `hi`, also `hi-Deva` or `uz-Cyrl`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lang {
    len: u8,
    bytes: [u8; Lang::MAX],
}

impl Lang {
    /// Longest code in bytes (`uz-Latin-Russian`).
    pub const MAX: usize = 16;
    pub const ENGLISH: Lang = Lang::known("en");
    pub const TELUGU: Lang = Lang::known("te");
    pub const HINDI: Lang = Lang::known("hi");
    /// On from the start, in the order they are listed everywhere.
    pub const DEFAULTS: [Lang; 3] = [Lang::ENGLISH, Lang::TELUGU, Lang::HINDI];

    /// Only for the constants above: a code that does not fit stops the compiler, not the program.
    const fn known(code: &str) -> Lang {
        let code = code.as_bytes();
        assert!(!code.is_empty() && code.len() <= Lang::MAX);
        let mut bytes = [0; Lang::MAX];
        let mut i = 0;
        while i < code.len() {
            bytes[i] = code[i];
            i += 1;
        }
        Lang {
            len: code.len() as u8,
            bytes,
        }
    }

    /// None if `code` is empty, longer than [`Lang::MAX`], or could not be one code (spaces, commas, lists).
    pub fn new(code: &str) -> Option<Lang> {
        let odd =
            |c: char| c.is_whitespace() || c.is_control() || matches!(c, ',' | ';' | '|' | '+');
        if code.is_empty() || code.len() > Lang::MAX || code.chars().any(odd) {
            return None;
        }
        let mut bytes = [0; Lang::MAX];
        bytes[..code.len()].copy_from_slice(code.as_bytes());
        Some(Lang {
            len: u8::try_from(code.len()).ok()?,
            bytes,
        })
    }

    pub fn code(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or_default()
    }

    /// The name used in the menu and on the pill. A variant (`hi-Deva`) has the name of its language. A code
    /// this list does not know is returned as it is.
    pub fn english_name(&self) -> &str {
        let code = self.code();
        match code.split(['-', '_']).next().unwrap_or(code) {
            "af" => "Afrikaans",
            "am" => "Amharic",
            "ar" => "Arabic",
            "as" => "Assamese",
            "az" => "Azerbaijani",
            "ba" => "Bashkir",
            "be" => "Belarusian",
            "bg" => "Bulgarian",
            "bn" => "Bengali",
            "bs" => "Bosnian",
            "cs" => "Czech",
            "da" => "Danish",
            "de" => "German",
            "el" => "Greek",
            "en" => "English",
            "es" => "Spanish",
            "et" => "Estonian",
            "fa" => "Persian",
            "fi" => "Finnish",
            "fr" => "French",
            "gu" => "Gujarati",
            "he" => "Hebrew",
            "hi" => "Hindi",
            "hr" => "Croatian",
            "hu" => "Hungarian",
            "hy" => "Armenian",
            "id" => "Indonesian",
            "is" => "Icelandic",
            "it" => "Italian",
            "ja" => "Japanese",
            "ka" => "Georgian",
            "kk" => "Kazakh",
            "km" => "Khmer",
            "kn" => "Kannada",
            "ko" => "Korean",
            "ku" => "Kurdish",
            "ky" => "Kyrgyz",
            "lo" => "Lao",
            "lt" => "Lithuanian",
            "lv" => "Latvian",
            "mk" => "Macedonian",
            "ml" => "Malayalam",
            "mn" => "Mongolian",
            "mr" => "Marathi",
            "ms" => "Malay",
            "my" => "Burmese",
            "nl" => "Dutch",
            "no" => "Norwegian",
            "or" => "Odia",
            "pa" => "Punjabi",
            "pl" => "Polish",
            "pt" => "Portuguese",
            "ro" => "Romanian",
            "ru" => "Russian",
            "si" => "Sinhala",
            "sk" => "Slovak",
            "sl" => "Slovenian",
            "sq" => "Albanian",
            "sr" => "Serbian",
            "sv" => "Swedish",
            "ta" => "Tamil",
            "te" => "Telugu",
            "tg" => "Tajik",
            "th" => "Thai",
            "tk" => "Turkmen",
            "tr" => "Turkish",
            "tt" => "Tatar",
            "uk" => "Ukrainian",
            "ur" => "Urdu",
            "uz" => "Uzbek",
            "vi" => "Vietnamese",
            "yue" => "Cantonese",
            "zh" => "Chinese",
            _ => code,
        }
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl fmt::Debug for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Lang({})", self.code())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("not a language code: {0:?}")]
pub struct LangError(pub String);

impl FromStr for Lang {
    type Err = LangError;

    fn from_str(code: &str) -> Result<Lang, LangError> {
        Lang::new(code).ok_or_else(|| LangError(code.to_owned()))
    }
}

impl Serialize for Lang {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for Lang {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Lang, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// What the user said, or a part of it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Spoken(String);

impl Spoken {
    pub fn new(text: impl Into<String>) -> Spoken {
        Spoken(text.into())
    }

    /// The words themselves. Never put the result in a log.
    pub fn reveal(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn char_count(&self) -> usize {
        self.0.chars().count()
    }
}

impl fmt::Debug for Spoken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Spoken({} chars)", self.char_count())
    }
}

/// The only audio that crosses a crate border: 16 kHz, mono, `f32` from -1 to 1.
#[derive(Clone, PartialEq)]
pub struct Utterance {
    pub id: SessionId,
    pub pcm: Arc<[f32]>,
}

impl Utterance {
    pub const SAMPLE_RATE: u32 = 16_000;

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.pcm.len() as f64 / f64::from(Utterance::SAMPLE_RATE))
    }
}

impl fmt::Debug for Utterance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Utterance(id {}, {:?})", self.id, self.duration())
    }
}

/// How every part reports back. Each part gets one when it is made. Calling it only queues the event.
pub type EventSender = Arc<dyn Fn(Event) + Send + Sync>;

// ---------------------------------------------------------------------------------------------------------------
// Microphone
// ---------------------------------------------------------------------------------------------------------------

/// The microphone.
///
/// Every id that was started ends in exactly one of `Heard` or `MicLost`, unless it was cancelled. Calls for
/// an id that has ended, or never started, are ignored.
pub trait Mic {
    /// Which device later calls to `start` open. Does not touch a recording that is running.
    fn choose(&mut self, choice: &MicChoice);

    /// Opens the microphone: `MicLive(id)` once sound arrives, then `MicLevel(id, 0.0..=1.0)` about 30 times a
    /// second. May be called while an earlier id is still in its 0.1 s after `stop`; both then deliver.
    /// If it cannot start: `MicLost(id, error, None)`.
    fn start(&mut self, id: SessionId);

    /// Records 0.1 s longer, then closes the microphone and sends `Heard` with everything since `start`.
    /// When every sample is exactly zero, the real microphone sends `MicLost(id, error, None)` instead. On a Mac
    /// the error is `MicError::Failed`: the app opens a microphone only when macOS allows it, so zeros mean muted
    /// or turned down. On Windows it is `MicError::Denied`, because a microphone that is not allowed may give
    /// silence there rather than an error.
    fn stop(&mut self, id: SessionId);

    /// Closes the microphone. Nothing more is sent for `id`.
    fn cancel(&mut self, id: SessionId);
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum MicError {
    #[error("the system does not let Dhvani use the microphone")]
    Denied,
    #[error("no microphone was found")]
    NoDevice,
    #[error("the microphone was disconnected")]
    Disconnected,
    /// Anything else the audio system reports.
    #[error("the microphone failed: {0}")]
    Failed(String),
}

/// Which microphone to use.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum MicChoice {
    /// The system's default, but the built-in one when the default is a Bluetooth headset or a phone.
    #[default]
    Auto,
    /// The id of a device, as the audio crate lists them.
    Device(String),
}

/// A device id can hold a person's name ("Somebody's AirPods"), so it is not printed.
impl fmt::Debug for MicChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MicChoice::Auto => f.write_str("Auto"),
            MicChoice::Device(_) => f.write_str("Device(hidden)"),
        }
    }
}

/// Written as `"auto"` or as the device id.
impl Serialize for MicChoice {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            MicChoice::Auto => serializer.serialize_str("auto"),
            MicChoice::Device(id) => serializer.serialize_str(id),
        }
    }
}

impl<'de> Deserialize<'de> for MicChoice {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<MicChoice, D::Error> {
        let id = String::deserialize(deserializer)?;
        Ok(if id.eq_ignore_ascii_case("auto") || id.trim().is_empty() {
            MicChoice::Auto
        } else {
            MicChoice::Device(id)
        })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Recognition
// ---------------------------------------------------------------------------------------------------------------

/// Speech to text. Called on the speech thread, so it may take its time.
pub trait Recognizer: Send + Sync {
    /// Silence is not an error: it gives a transcript without words.
    fn transcribe(&self, audio: &Utterance, want: &SpeechOptions) -> Result<Transcript, AsrError>;
}

/// What one dictation should be heard as.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SpeechOptions {
    /// The languages to choose among: enabled by the user, and downloaded.
    pub languages: Vec<Lang>,
    /// Set from the menu. Decode in this one and do not detect.
    pub forced: Option<Lang>,
    /// The language of the last dictation, used when detection is unsure.
    pub last: Option<Lang>,
    pub mixing: Mixing,
    /// Names and jargon to favour.
    pub dictionary: Vec<String>,
}

impl fmt::Debug for SpeechOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpeechOptions")
            .field("languages", &self.languages)
            .field("forced", &self.forced)
            .field("last", &self.last)
            .field("mixing", &self.mixing)
            .field("dictionary_entries", &self.dictionary.len())
            .finish()
    }
}

/// Whether one dictation may hold more than one language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mixing {
    /// One language per dictation.
    #[default]
    Off,
    /// A language for each stretch of speech between pauses.
    ByPause,
    /// Also English words inside a Telugu or Hindi sentence, only for the languages where that was good enough in tests.
    /// The other languages are mixed by pause.
    WithinSentence,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transcript {
    /// In time order. A segment has at least one word.
    pub segments: Vec<Segment>,
    pub timings: Timings,
}

impl Transcript {
    /// The one way to join words into text, used by everyone: a space before every word except the first and
    /// those marked `joined`.
    pub fn text(&self) -> Spoken {
        let mut text = String::new();
        for word in self.words() {
            if !text.is_empty() && !word.joined {
                text.push(' ');
            }
            text.push_str(word.text.reveal());
        }
        Spoken(text)
    }

    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.segments.iter().flat_map(|segment| &segment.words)
    }

    /// The languages heard, each once, in the order they first appear.
    pub fn languages(&self) -> Vec<Lang> {
        let mut heard = Vec::new();
        for segment in &self.segments {
            if !segment.words.is_empty() && !heard.contains(&segment.lang) {
                heard.push(segment.lang);
            }
        }
        heard
    }

    /// Nothing was heard.
    pub fn is_empty(&self) -> bool {
        self.words().next().is_none()
    }
}

/// A stretch decoded in one language.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub lang: Lang,
    /// How sure detection was, from 0 to 1. 1 when it was not asked (forced, or only one language).
    pub lang_score: f32,
    pub words: Vec<Word>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: Spoken,
    /// Seconds from the start of the utterance.
    pub start: f32,
    pub end: f32,
    /// How sure the engine was, when it says.
    pub score: Option<f32>,
    /// Written without a space before it.
    pub joined: bool,
}

/// How long recognition took, by stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timings {
    pub detect: Duration,
    pub decode: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AsrError {
    /// `file` is the name in `assets/models.toml` after unpacking.
    #[error("a language file is missing: {file}")]
    ModelMissing { file: String },
    #[error("a language file cannot be used: {file}: {detail}")]
    ModelBroken { file: String, detail: String },
    #[error("no language pack is loaded for {0}")]
    NoPack(Lang),
    #[error("recognition failed: {0}")]
    Engine(String),
}

// ---------------------------------------------------------------------------------------------------------------
// The one hotkey
// ---------------------------------------------------------------------------------------------------------------

/// The system's side of the one hotkey.
pub trait Hotkeys {
    /// Registers `keys` as the hotkey, in place of the one before. On an error the one before stays, and the app
    /// tells the user through `SetupState::hotkey_error` and the menu.
    /// If the old hotkey is down at that moment, its `KeyUp` is sent first, so a dictation cannot hang on it.
    ///
    /// A press sends one `KeyDown` and, when the keys are let go, one `KeyUp`, however often the keyboard
    /// repeats. With `release_visible: false` no `KeyUp` follows.
    fn bind(&mut self, keys: &KeySpec) -> Result<(), HotkeyError>;

    /// Sends `Cancel` for Esc, plain and with the hotkey's modifiers, while `on`. Only while recording.
    fn listen_for_cancel(&mut self, on: bool);

    /// Whether the talk key is physically down now. None: the system does not say.
    fn is_held(&self) -> Option<bool>;
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum HotkeyError {
    #[error("another program holds {0}")]
    Taken(KeySpec),
    #[error("this system cannot use {0}")]
    Unsupported(KeySpec),
    #[error("the hotkey could not be set: {0}")]
    Failed(String),
}

/// The one hotkey: keys pressed together, or a single button.
///
/// Its text form (`Display`, `FromStr`, and in `config.toml`) is `Alt+Shift+Space` or `RightOption`;
/// [`KeySpec::label`] is how people read it (`⌥⇧Space`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeySpec {
    Chord(Chord),
    Button(Button),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chord {
    pub mods: Modifiers,
    pub key: Key,
}

/// Held together with the key. `alt` is Option on a Mac; `meta` is Command or the Windows key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Space,
    /// `A` to `Z`.
    Letter(char),
    /// 0 to 9.
    Digit(u8),
    /// F1 to F24.
    Function(u8),
}

/// A single button, or a pair of modifiers, watched with a key tap rather than registered as a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    /// Right Alt on Windows.
    RightOption,
    RightControl,
    Fn,
    /// Ctrl and the Windows key together, on Windows.
    ControlMeta,
}

/// Which system's names to write keys in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStyle {
    Mac,
    Windows,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum KeySpecError {
    #[error("no key is named in {0:?}")]
    NoKey(String),
    #[error("unknown key {0:?}")]
    UnknownKey(String),
    #[error("two keys in {0:?}; a hotkey has one key besides Ctrl, Alt, Shift and Meta")]
    TwoKeys(String),
    #[error("{0:?} would take that key away from typing; hold Ctrl, Alt or Meta with it")]
    NeedsModifier(String),
}

impl KeySpec {
    /// A chord that does not get in the way of typing: the key is F1 to F24, or Ctrl, Alt or Meta is held.
    pub fn chord(mods: Modifiers, key: Key) -> Result<KeySpec, KeySpecError> {
        let spec = KeySpec::Chord(Chord { mods, key });
        let real_key = match key {
            Key::Space => true,
            Key::Letter(c) => c.is_ascii_uppercase(),
            Key::Digit(d) => d <= 9,
            Key::Function(n) => (1..=24).contains(&n),
        };
        if !real_key {
            return Err(KeySpecError::UnknownKey(spec.to_string()));
        }
        if !(matches!(key, Key::Function(_)) || mods.ctrl || mods.alt || mods.meta) {
            return Err(KeySpecError::NeedsModifier(spec.to_string()));
        }
        Ok(spec)
    }

    /// The text for people, in the names of the system the program runs on.
    pub fn label(&self) -> String {
        self.label_for(if cfg!(windows) {
            KeyStyle::Windows
        } else {
            KeyStyle::Mac
        })
    }

    pub fn label_for(&self, style: KeyStyle) -> String {
        let mac = style == KeyStyle::Mac;
        match self {
            KeySpec::Button(Button::RightOption) => {
                if mac {
                    "Right Option".into()
                } else {
                    "Right Alt".into()
                }
            }
            KeySpec::Button(Button::RightControl) => {
                if mac {
                    "Right Control".into()
                } else {
                    "Right Ctrl".into()
                }
            }
            KeySpec::Button(Button::Fn) => "Fn".into(),
            KeySpec::Button(Button::ControlMeta) => {
                if mac {
                    "⌃⌘".into()
                } else {
                    "Ctrl+Win".into()
                }
            }
            KeySpec::Chord(Chord { mods, key }) => {
                // Apple's order for the symbols, which also reads well with Windows names.
                let held = [
                    (mods.ctrl, "⌃", "Ctrl+"),
                    (mods.alt, "⌥", "Alt+"),
                    (mods.shift, "⇧", "Shift+"),
                    (mods.meta, "⌘", "Win+"),
                ];
                let mut label: String = held
                    .iter()
                    .filter(|(on, _, _)| *on)
                    .map(|&(_, symbol, name)| if mac { symbol } else { name })
                    .collect();
                label.push_str(&key_name(*key));
                label
            }
        }
    }
}

fn key_name(key: Key) -> String {
    match key {
        Key::Space => "Space".into(),
        Key::Letter(c) => c.to_string(),
        Key::Digit(d) => d.to_string(),
        Key::Function(n) => format!("F{n}"),
    }
}

/// One key alone, on the right: `RightOption` on a Mac, `RightControl` on Windows, whose Right Alt types letters
/// on many keyboards.
impl Default for KeySpec {
    fn default() -> KeySpec {
        KeySpec::Button(if cfg!(windows) {
            Button::RightControl
        } else {
            Button::RightOption
        })
    }
}

impl fmt::Display for KeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeySpec::Button(Button::RightOption) => f.write_str("RightOption"),
            KeySpec::Button(Button::RightControl) => f.write_str("RightControl"),
            KeySpec::Button(Button::Fn) => f.write_str("Fn"),
            KeySpec::Button(Button::ControlMeta) => f.write_str("Ctrl+Meta"),
            KeySpec::Chord(Chord { mods, key }) => {
                for (on, name) in [
                    (mods.ctrl, "Ctrl+"),
                    (mods.alt, "Alt+"),
                    (mods.shift, "Shift+"),
                    (mods.meta, "Meta+"),
                ] {
                    if on {
                        f.write_str(name)?;
                    }
                }
                f.write_str(&key_name(*key))
            }
        }
    }
}

impl fmt::Debug for KeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "KeySpec({self})")
    }
}

impl FromStr for KeySpec {
    type Err = KeySpecError;

    fn from_str(text: &str) -> Result<KeySpec, KeySpecError> {
        let mut mods = Modifiers::default();
        let mut main = None;
        for part in text.split('+') {
            let name = part
                .trim()
                .to_ascii_lowercase()
                .replace([' ', '-', '_'], "");
            match name.as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "alt" | "option" | "opt" => mods.alt = true,
                "shift" => mods.shift = true,
                "meta" | "cmd" | "command" | "win" | "windows" | "super" => mods.meta = true,
                _ => {
                    let found = parse_main(&name)
                        .ok_or_else(|| KeySpecError::UnknownKey(part.trim().to_owned()))?;
                    if main.replace(found).is_some() {
                        return Err(KeySpecError::TwoKeys(text.to_owned()));
                    }
                }
            }
        }
        match main {
            Some(Main::Key(key)) => KeySpec::chord(mods, key),
            Some(Main::Button(button)) if mods == Modifiers::default() => {
                Ok(KeySpec::Button(button))
            }
            // A single button takes nothing with it.
            Some(Main::Button(_)) => Err(KeySpecError::TwoKeys(text.to_owned())),
            None if mods.ctrl && mods.meta && !mods.alt && !mods.shift => {
                Ok(KeySpec::Button(Button::ControlMeta))
            }
            None => Err(KeySpecError::NoKey(text.to_owned())),
        }
    }
}

/// The part of a hotkey's text that is not a modifier.
enum Main {
    Key(Key),
    Button(Button),
}

fn parse_main(name: &str) -> Option<Main> {
    let mut chars = name.chars();
    let key = match (name, chars.next(), chars.next()) {
        ("rightoption" | "rightalt", ..) => return Some(Main::Button(Button::RightOption)),
        ("rightcontrol" | "rightctrl", ..) => return Some(Main::Button(Button::RightControl)),
        ("fn", ..) => return Some(Main::Button(Button::Fn)),
        ("space", ..) => Key::Space,
        (_, Some(c), None) if c.is_ascii_alphabetic() => Key::Letter(c.to_ascii_uppercase()),
        (_, Some(c), None) => Key::Digit(u8::try_from(c.to_digit(10)?).ok()?),
        (_, Some('f'), Some(_)) => {
            Key::Function(name[1..].parse().ok().filter(|n| (1..=24).contains(n))?)
        }
        _ => return None,
    };
    Some(Main::Key(key))
}

impl Serialize for KeySpec {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeySpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<KeySpec, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Inserting the text
// ---------------------------------------------------------------------------------------------------------------

/// Puts text into the app in front.
pub trait Inserter {
    /// Inserts `text`. Texts go in in the order of the calls; one that has to wait for an earlier paste to
    /// settle is queued here.
    ///
    /// Every id gets exactly one final outcome ([`Inserted::is_final`]), after any number of `Waiting` and `Read`.
    ///
    /// An earlier paste has settled 1 s after it was read, or 1.5 s after the keys were sent and nothing read it.
    /// In the second case it ends as `OnClipboard(ReplacedByNext)`. An app that takes longer than that to read
    /// can then see the later text twice; "Copy last text" is the way back.
    fn insert(&mut self, id: SessionId, text: &Spoken);

    /// "Copy last text" from the menu: puts `text` on the clipboard as ordinary text and leaves it there. Nothing
    /// is pasted, nothing is put back later, and no outcome is sent. It has the same marks as `insert` for
    /// clipboard managers. A paste that is still waiting ends as `OnClipboard(ReplacedByNext)`.
    fn copy(&mut self, text: &Spoken);

    /// Whether to put back what the user had copied, from the next paste on (`Settings::restore_clipboard`).
    /// While off, the clipboard is never read and the text stays on it: `Pasted(NotWanted)`.
    fn restore_clipboard(&mut self, on: bool);

    /// The app is quitting. A text nobody has read becomes ordinary clipboard text, so it is not lost.
    /// Waits for nobody but a clipboard that another program holds open, and for that at most 0.2 s: nothing is
    /// on the screen any more that could stutter, and the words are nowhere else. No outcome needs to follow.
    fn finish(&mut self);
}

/// What happened to a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inserted {
    /// The app in front has read the text. Not final: the old clipboard is settled about a second later.
    /// May be left out when the final outcome is known at once.
    Read,
    /// Nobody has read it yet and the user is told to paste by hand. Not final.
    Waiting(Reason),
    /// It was read.
    Pasted(OldClipboard),
    /// It was not read; it is on the clipboard unless a later text took its place.
    OnClipboard(Reason),
    /// It could not even be put on the clipboard.
    Failed(InsertError),
}

impl Inserted {
    pub fn is_final(&self) -> bool {
        !matches!(self, Inserted::Read | Inserted::Waiting(_))
    }
}

/// What became of what the user had copied before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OldClipboard {
    /// It is back.
    Restored,
    /// It could not be saved (too big, or reading it is not allowed), so it is gone.
    NotKept,
    /// The user copied something else meanwhile, which stays.
    UserCopiedSince,
    /// The user switched putting back off, so the text stays on the clipboard. Nothing to report.
    NotWanted,
    /// The clipboard was never used (the practice box of the setup window).
    Untouched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Pasting into the app in front is not allowed, or the system would refuse it silently.
    NotAllowed,
    /// The keys were sent and nothing read the text.
    NotRead,
    /// The user's modifier keys stayed down.
    KeysHeld,
    /// No app to paste into: none in front, or it is Dhvani.
    NoTarget,
    /// A later text took the clipboard before this one was read. It is still in "Copy last text".
    ReplacedByNext,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum InsertError {
    #[error("the clipboard refused the text: {0}")]
    Clipboard(String),
}

// ---------------------------------------------------------------------------------------------------------------
// The pill
// ---------------------------------------------------------------------------------------------------------------

/// The pill near the bottom of the screen. It never takes focus and ignores the mouse.
pub trait Overlay {
    /// Shows `state` until the next call.
    fn show(&mut self, state: OverlayState);
}

/// One value for each pill in design/screens/2-pill-states.png, plus `Starting`, `Problem` and `Hidden`.
/// The machine decides how long a message stays, and then sends `Hidden`.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayState {
    Hidden,
    /// The key is down and the microphone is not live yet: do not speak.
    Starting,
    /// Leaves open with `level` (0 to 1), and the time since the press is shown.
    Listening {
        level: f32,
        elapsed: Duration,
    },
    /// Hands-free: also names the hotkey that finishes it.
    HandsFree {
        level: f32,
        elapsed: Duration,
        keys: KeySpec,
    },
    /// "Stops in 30 seconds".
    EndingSoon {
        level: f32,
        left: Duration,
    },
    /// The leaves fold while the text is being written.
    Writing {
        elapsed: Duration,
    },
    /// The flower, naming the languages heard.
    Done {
        languages: Vec<Lang>,
    },
    Cancelled,
    /// "No words heard".
    NothingHeard,
    /// "Press ⌘V to paste" (Ctrl+V on Windows).
    PressToPaste,
    /// "Earlier copy replaced".
    EarlierCopyReplaced,
    /// "Hindi 62%": a language is on its way.
    Downloading {
        lang: Lang,
        percent: u8,
    },
    /// "Open Dhvani to allow it": the microphone is not allowed.
    MicDenied,
    /// "Microphone lost".
    MicLost,
    /// Anything else that went wrong, said with [`Problem::sentence`].
    Problem(Problem),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NoMicrophone,
    /// The microphone did not start, or stopped answering.
    MicFailed,
    /// Recognition failed or took too long.
    Engine,
    /// The pack for this language is not there.
    LanguageMissing(Lang),
    /// The text could not be put on the clipboard.
    Insert,
}

impl Problem {
    /// What the pill and the menu say: what happened, in a few words.
    pub fn sentence(&self) -> String {
        match self {
            Problem::NoMicrophone => "No microphone found".into(),
            Problem::MicFailed => "Microphone not working".into(),
            Problem::Engine => "Could not write that".into(),
            Problem::LanguageMissing(lang) => {
                format!("{} is not downloaded", lang.english_name())
            }
            Problem::Insert => "Could not copy your words".into(),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Permissions
// ---------------------------------------------------------------------------------------------------------------

/// An app: the bundle id on a Mac, the program's path on Windows.
#[derive(Clone, PartialEq, Eq)]
pub struct AppId(pub String);

/// A path can hold the user's name, so only its last part is printed.
impl fmt::Debug for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let last = self.0.rsplit(['/', '\\']).next().unwrap_or_default();
        write!(f, "AppId({last})")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Microphone,
    /// Sending the paste keys to another app (on macOS 27.3, "System & App Protection Override").
    Paste,
    /// Reading the clipboard, to put back what the user had.
    ReadClipboard,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    Allowed,
    /// Asking shows the system's own question.
    #[default]
    NotAsked,
    /// Only the settings can change it. Also "ask every time", which counts as no.
    Denied,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PermissionReport {
    pub microphone: Access,
    /// Into the app asked about; without one, into at least one app.
    pub paste: Access,
    pub read_clipboard: Access,
}

pub trait Permissions {
    /// Never waits and never shows a question.
    fn check(&self, target: Option<&AppId>) -> PermissionReport;

    /// Shows the system's question. Only after the user clicked something, never during a dictation.
    /// The answer shows up in a later `check`.
    fn ask(&mut self, what: Permission, target: Option<&AppId>);

    fn open_settings(&self, what: Permission);
}

// ---------------------------------------------------------------------------------------------------------------
// Downloads
// ---------------------------------------------------------------------------------------------------------------

/// Where one file of the model store is. The store sends one at every change, and the app sends one for every
/// enabled pack when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadState {
    /// The name in `assets/models.toml` after unpacking.
    pub file: String,
    /// The enabled languages this file serves. Empty for the two helpers that every language needs.
    pub languages: Vec<Lang>,
    /// Bytes of the download received, and its full size.
    pub done: u64,
    pub total: u64,
    pub status: DownloadStatus,
}

impl DownloadState {
    /// 0 to 100.
    pub fn percent(&self) -> u8 {
        let percent = self.done.saturating_mul(100) / self.total.max(1);
        u8::try_from(percent.min(100)).unwrap_or(100)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadStatus {
    Queued,
    Fetching,
    /// Checking the hash and unpacking.
    Checking,
    Ready,
    Cancelled,
    /// What arrived is kept, and a retry carries on from there.
    Stopped(DownloadError),
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DownloadError {
    #[error("the download stopped: {0}")]
    Network(String),
    #[error("the file that arrived is not the expected one")]
    WrongHash,
    #[error("the file could not be written: {0}")]
    Disk(String),
}

// ---------------------------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------------------------

/// The user's choices. `config` reads and writes them as `config.toml`.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    /// Enabled, in the order shown.
    pub languages: Vec<Lang>,
    /// "English only" and the like, from the menu. None: automatic.
    pub forced: Option<Lang>,
    pub hotkey: KeySpec,
    pub microphone: MicChoice,
    pub mixing: Mixing,
    /// Names and jargon to favour.
    pub dictionary: Vec<String>,
    pub replacements: Vec<Replacement>,
    /// Drop "um" and "uh" (English only).
    pub remove_fillers: bool,
    /// Put back what the user had copied. Works only while the system lets Dhvani read the clipboard.
    pub restore_clipboard: bool,
    pub launch_at_login: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            languages: Lang::DEFAULTS.to_vec(),
            forced: None,
            hotkey: KeySpec::default(),
            microphone: MicChoice::Auto,
            mixing: Mixing::ByPause,
            dictionary: Vec::new(),
            replacements: Vec::new(),
            remove_fillers: true,
            restore_clipboard: true,
            launch_at_login: false,
        }
    }
}

/// The dictionary and replacements hold names, so only their sizes are printed.
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings")
            .field("languages", &self.languages)
            .field("forced", &self.forced)
            .field("hotkey", &self.hotkey)
            .field("microphone", &self.microphone)
            .field("mixing", &self.mixing)
            .field("dictionary_entries", &self.dictionary.len())
            .field("replacements", &self.replacements.len())
            .field("remove_fillers", &self.remove_fillers)
            .field("restore_clipboard", &self.restore_clipboard)
            .field("launch_at_login", &self.launch_at_login)
            .finish()
    }
}

/// Words to write differently from how they were heard.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    pub from: String,
    pub to: String,
}

impl fmt::Debug for Replacement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Replacement(hidden)")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The setup window (first run, "Check Setup", "Add Language")
// ---------------------------------------------------------------------------------------------------------------

/// A small native window, built in `crates/platform`. The app gives it a state and gets the user's choices back
/// as `Event::Setup`. See design/screens/4 to 7.
pub trait SetupWindow {
    /// Shows the window in front, because it is the first run or the user asked for it.
    fn open(&mut self, state: &SetupState);
    /// Redraws the window if it is open. Never opens it or takes the focus.
    fn update(&mut self, state: &SetupState);
    fn close(&mut self);
    /// Whether it is the window in front, so that the app puts words straight into the practice box instead of
    /// pasting them.
    fn is_front(&self) -> bool;
}

/// Everything the window shows. It decides nothing itself.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupState {
    pub step: SetupStep,
    /// Step 1: the cards, in order.
    pub languages: Vec<LanguageChoice>,
    /// Bytes every choice needs on top ("plus 6 MB to tell them apart").
    pub helper_bytes: u64,
    /// Bytes still to fetch for what is ticked ("Download 110 MB"). A pack that serves two languages counts once.
    pub download_bytes: u64,
    pub download: SetupDownload,
    /// Step 2: the one hotkey, drawn as keys.
    pub hotkey: KeySpec,
    /// Offered when the user wants another key. Choosing one replaces the hotkey.
    pub other_hotkeys: Vec<KeySpec>,
    /// Why the hotkey last asked for could not be set. `hotkey` is still the one that works, if any does.
    pub hotkey_error: Option<HotkeyError>,
    pub microphone: Access,
    /// Step 3, or the message "Dhvani can now paste".
    pub paste: Access,
    /// Names of apps it is known to be allowed to paste into.
    pub paste_apps: Vec<String>,
    pub read_clipboard: Access,
    /// The box "Put back what I had copied" (`Settings::restore_clipboard`). It takes effect only while
    /// `read_clipboard` is allowed.
    pub restore_clipboard: bool,
    /// The words last said into the practice box.
    pub practice: Option<Spoken>,
    /// The steps of the guide that apply to this computer and these settings, in order, as they were when the
    /// window opened ("Step 2 of 4"). The app fills it. Empty where there is no such count.
    pub steps: Vec<SetupStep>,
    /// Whether the guide is the narrow card beside the system's settings, not the big window. The app decides.
    pub card: bool,
    /// The window was opened to add an app to those that may be typed into. The app takes it from whoever
    /// opened it.
    pub adding: bool,
    /// The running apps the system says Dhvani may type into, as people know them. The app fills it, asking
    /// only while a step that names them is shown.
    pub listed_apps: Vec<String>,
    /// Whether Dhvani opens at login, for the box that asks. None: it cannot be chosen here. The app fills it.
    pub login: Option<bool>,
    /// The app runs from a place it should be moved out of, such as Downloads. The app fills it.
    pub misplaced: bool,
    /// The app a paste did not arrive in: Dhvani sent the keys and nothing read the text. The app fills it, and
    /// empties it at the next paste that arrives in that app.
    pub missed_app: Option<String>,
    /// A press of the hotkey has been felt since the hotkey was last changed. The app fills it.
    pub key_felt: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SetupStep {
    #[default]
    Languages,
    /// Allowing the microphone.
    Microphone,
    FirstWords,
    Pasting,
    /// Allowing the clipboard to be read, to put back what the user had.
    Clipboard,
    /// The last page.
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageChoice {
    pub lang: Lang,
    /// In its own script: "తెలుగు".
    pub name: String,
    /// The big letter on the card: "అ".
    pub letter: String,
    /// Size of its pack.
    pub bytes: u64,
    pub ticked: bool,
    /// Downloaded already.
    pub ready: bool,
}

/// Step 1 after "Download".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupDownload {
    NotStarted,
    /// "English and Telugu are ready. Hindi is next." with "90 of 110 MB".
    Running {
        done: u64,
        total: u64,
        ready: Vec<Lang>,
        next: Option<Lang>,
    },
    Stopped {
        done: u64,
        total: u64,
        error: DownloadError,
    },
    Finished,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupEvent {
    /// A language card was ticked or unticked.
    Tick(Lang, bool),
    MoreLanguages,
    Download,
    CancelDownload,
    RetryDownload,
    /// "Start Now": go on while the rest downloads.
    StartNow,
    /// From the first words to pasting.
    Continue,
    UseHotkey(KeySpec),
    OpenSettings(Permission),
    /// "Put back what I had copied". Sets `Settings::restore_clipboard`. Switching it on also asks for
    /// `Permission::ReadClipboard` if that was never asked, which shows the system's clipboard question.
    PutBackClipboard(bool),
    /// "I will press ⌘V".
    SkipPasting,
    Done,
    /// The window was closed.
    Closed,
    /// Ask the system again what it allows, which it does not announce. The window sends it while it is open.
    Look,
    /// "Not now": go on without what this step asks for.
    Later,
    /// The box "Open Dhvani when I log in".
    OpenAtLogin(bool),
}

// ---------------------------------------------------------------------------------------------------------------
// The queue
// ---------------------------------------------------------------------------------------------------------------

/// Everything that can happen, in one queue.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The hotkey went down. `release_visible: false` means the release will never be seen, so press again to
    /// stop.
    KeyDown {
        release_visible: bool,
    },
    KeyUp,
    /// Another key went down after `since`, and nobody knows which. `None`: surely after the hotkey's last press. The
    /// platform only reports it; the machine decides whether the hotkey was a part of typing. macOS counts typed keys
    /// only every half second, so `since` can lie before the press, and then nothing may be lost.
    Typed {
        since: Option<Instant>,
    },
    /// Esc, while recording.
    Cancel,
    /// The app is to end. It goes on running until [`Effect::FinishInserting`].
    Quit,
    /// The time the machine asked to be woken at (`wake_at`) has come.
    Wake,
    /// The answer to `Effect::CheckKey`.
    KeyHeld(Option<bool>),
    MicLive(SessionId),
    MicLevel(SessionId, f32),
    Heard(Utterance),
    /// The microphone could not start or was lost, with what was recorded until then.
    MicLost(SessionId, MicError, Option<Utterance>),
    Transcribed(SessionId, Result<Transcript, AsrError>),
    Inserted(SessionId, Inserted),
    /// `Ready` for a language pack is passed on only once the engine has loaded it, so the machine never asks for
    /// a language that is not there yet.
    Download(DownloadState),
    /// The settings changed; also the first event after the app starts.
    Settings(Settings),
    /// Something the user did in the setup window.
    Setup(SetupEvent),
}

/// Everything the machine can ask for. The app carries it out, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    StartMic(SessionId),
    StopMic(SessionId),
    CancelMic(SessionId),
    ListenForCancel(bool),
    /// Ask `Hotkeys::is_held` and send the answer as `KeyHeld`.
    CheckKey,
    /// Give to the speech thread; the answer comes back as `Transcribed` with the utterance's id.
    Recognize(Utterance, SpeechOptions),
    Insert(SessionId, Spoken),
    Show(OverlayState),
    /// The end of a quit, and the last effect there ever is: calls `Inserter::finish`, then the app exits.
    FinishInserting,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, joined: bool) -> Word {
        Word {
            text: Spoken::new(text),
            start: 0.0,
            end: 0.1,
            score: None,
            joined,
        }
    }

    fn segment(lang: Lang, words: &[Word]) -> Segment {
        Segment {
            lang,
            lang_score: 1.0,
            words: words.to_vec(),
        }
    }

    #[test]
    fn an_app_path_does_not_print_the_user_name() {
        let app = AppId(r"D:\Home\somebody\Apps\editor.exe".into());
        assert_eq!(format!("{app:?}"), "AppId(editor.exe)");
        assert_eq!(
            format!("{:?}", AppId("com.example.notes".into())),
            "AppId(com.example.notes)"
        );
    }

    #[test]
    fn words_are_joined_with_spaces_except_where_marked() {
        let transcript = Transcript {
            segments: vec![
                segment(Lang::ENGLISH, &[word("Send", false), word("it.", false)]),
                segment(Lang::TELUGU, &[word("tools", false), word("తో", true)]),
            ],
            timings: Timings::default(),
        };
        assert_eq!(transcript.text().reveal(), "Send it. toolsతో");
        assert_eq!(transcript.languages(), [Lang::ENGLISH, Lang::TELUGU]);
    }

    #[test]
    fn nothing_said_is_empty_text() {
        let transcript = Transcript::default();
        assert!(transcript.is_empty());
        assert_eq!(transcript.text(), Spoken::default());
        assert!(transcript.languages().is_empty());
    }

    #[test]
    fn spoken_words_never_reach_debug_output() {
        let secret = "zyzzyva";
        let transcript = Transcript {
            segments: vec![segment(Lang::ENGLISH, &[word(secret, false)])],
            timings: Timings::default(),
        };
        let audio = Utterance {
            id: 3,
            pcm: vec![0.25; 16_000].into(),
        };
        let shown = [
            format!("{:?}", Spoken::new(secret)),
            format!("{:?}", Event::Transcribed(3, Ok(transcript.clone()))),
            format!("{:?}", Effect::Insert(3, transcript.text())),
            format!(
                "{:?}",
                Effect::Recognize(
                    audio.clone(),
                    SpeechOptions {
                        dictionary: vec![secret.into()],
                        ..SpeechOptions::default()
                    }
                )
            ),
            format!(
                "{:?}",
                Event::Settings(Settings {
                    dictionary: vec![secret.into()],
                    replacements: vec![Replacement {
                        from: secret.into(),
                        to: secret.into()
                    }],
                    microphone: MicChoice::Device(secret.into()),
                    ..Settings::default()
                })
            ),
        ];
        for text in shown {
            assert!(!text.contains(secret), "leaked: {text}");
        }
        // The samples of a recording are private too, and would flood a log.
        assert_eq!(format!("{audio:?}"), "Utterance(id 3, 1s)");
    }

    #[test]
    fn language_codes() {
        assert_eq!(
            Lang::new("uz-Latin-Russian").map(|l| l.code().to_owned()),
            Some("uz-Latin-Russian".into())
        );
        for bad in ["", "en,te", "en te", "a-code-that-is-too-long"] {
            assert_eq!(Lang::new(bad), None, "{bad:?}");
        }
        assert_eq!(Lang::HINDI.english_name(), "Hindi");
        assert_eq!(
            Lang::new("hi-Deva").map(|l| l.english_name().to_owned()),
            Some("Hindi".into())
        );
        assert_eq!(
            Lang::new("xx").map(|l| l.english_name().to_owned()),
            Some("xx".into())
        );
    }

    fn spec(text: &str) -> KeySpec {
        match text.parse() {
            Ok(spec) => spec,
            Err(e) => panic!("{text}: {e}"),
        }
    }

    #[test]
    fn hotkeys_read_back_what_they_write_and_read_well() {
        for (text, mac, windows) in [
            ("Alt+Shift+Space", "⌥⇧Space", "Alt+Shift+Space"),
            ("Ctrl+Alt+Space", "⌃⌥Space", "Ctrl+Alt+Space"),
            ("Ctrl+Alt+F19", "⌃⌥F19", "Ctrl+Alt+F19"),
            ("Ctrl+Shift+Meta+K", "⌃⇧⌘K", "Ctrl+Shift+Win+K"),
            ("F13", "F13", "F13"),
            ("RightOption", "Right Option", "Right Alt"),
            ("RightControl", "Right Control", "Right Ctrl"),
            ("Fn", "Fn", "Fn"),
            ("Ctrl+Meta", "⌃⌘", "Ctrl+Win"),
        ] {
            let parsed = spec(text);
            assert_eq!(parsed.to_string(), text);
            assert_eq!(parsed.label_for(KeyStyle::Mac), mac, "{text}");
            assert_eq!(parsed.label_for(KeyStyle::Windows), windows, "{text}");
        }
        // Other spellings of the same keys.
        assert_eq!(spec("option + shift + space"), spec("Alt+Shift+Space"));
        assert_eq!(spec("Control+Win"), spec("Ctrl+Meta"));
        assert_eq!(spec("right alt"), spec("RightOption"));
    }

    #[test]
    fn hotkeys_that_cannot_work_are_refused() {
        for (text, why) in [
            ("", "unknown key"),
            ("Alt+Shift", "no key"),
            ("Alt+Q+W", "two keys"),
            ("Alt+Fn", "two keys"),
            ("Alt+Escape", "unknown key"),
            ("Alt+F25", "unknown key"),
            ("Space", "typing"),
            ("Shift+A", "typing"),
        ] {
            match text.parse::<KeySpec>() {
                Ok(spec) => panic!("{text:?} was accepted as {spec}"),
                Err(e) => assert!(e.to_string().contains(why), "{text:?}: {e}"),
            }
        }
    }

    #[test]
    fn the_default_hotkey_is_the_plans() {
        let expected = if cfg!(windows) {
            "RightControl"
        } else {
            "RightOption"
        };
        assert_eq!(KeySpec::default().to_string(), expected);
        assert_eq!(Settings::default().hotkey, KeySpec::default());
        assert_eq!(Settings::default().languages, Lang::DEFAULTS);
    }

    #[test]
    fn download_percent_stays_in_range() {
        let mut state = DownloadState {
            file: "hi-mr-ur.tzf".into(),
            languages: vec![Lang::HINDI],
            done: 620,
            total: 1000,
            status: DownloadStatus::Fetching,
        };
        assert_eq!(state.percent(), 62);
        state.done = 2000;
        assert_eq!(state.percent(), 100);
        state.total = 0;
        assert_eq!(state.percent(), 100);
    }

    #[test]
    fn every_problem_has_something_to_say() {
        let problems = [
            Problem::NoMicrophone,
            Problem::MicFailed,
            Problem::Engine,
            Problem::LanguageMissing(Lang::HINDI),
            Problem::Insert,
        ];
        let said: Vec<String> = problems.iter().map(Problem::sentence).collect();
        assert!(
            said.iter().all(|s| !s.is_empty() && s.len() < 40),
            "{said:?}"
        );
        assert_eq!(said[3], "Hindi is not downloaded");
    }

    #[test]
    fn only_read_and_waiting_are_not_final() {
        assert!(!Inserted::Read.is_final());
        assert!(!Inserted::Waiting(Reason::NotAllowed).is_final());
        assert!(Inserted::Pasted(OldClipboard::Restored).is_final());
        assert!(Inserted::OnClipboard(Reason::NotRead).is_final());
        assert!(Inserted::Failed(InsertError::Clipboard("busy".into())).is_final());
    }

    /// The app keeps the parts behind these.
    #[test]
    fn every_interface_can_be_boxed() {
        fn boxed<T: ?Sized>() {}
        boxed::<Box<dyn Mic>>();
        boxed::<Arc<dyn Recognizer>>();
        boxed::<Box<dyn Hotkeys>>();
        boxed::<Box<dyn Inserter>>();
        boxed::<Box<dyn Overlay>>();
        boxed::<Box<dyn Permissions>>();
        boxed::<Box<dyn SetupWindow>>();
    }
}
