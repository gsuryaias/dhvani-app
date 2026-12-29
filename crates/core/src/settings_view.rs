//! The settings window, as data: what it shows and what its controls ask for. The app decides every word and
//! every tick (`crates/app/src/settings_window.rs`), and each system's window only draws them and says what was
//! clicked. None of this is logged, and the state has no `Debug`: the words in it can be the names of microphones
//! and of apps.

use crate::contracts::{Access, KeySpec, Lang, MicChoice, Permission, Spoken};

/// What a control of the window asks for. A click is not an [`Event`](crate::contracts::Event), which is frozen,
/// so it reaches the app as a message of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsClick {
    /// A key from the Key list, which takes the place of the one in use.
    Key(KeySpec),
    /// A line of the Microphone list.
    Microphone(MicChoice),
    /// A language's box: have it on, or off.
    Language(Lang, bool),
    AddLanguage,
    /// The "Listen for" list. None: automatic.
    Listen(Option<Lang>),
    FollowPause(bool),
    PutBack(bool),
    LeaveOutFillers(bool),
    EditDictionary,
    OpenAtLogin(bool),
    WhatsNew,
    Licences,
    SettingsFile,
    Quit,
    /// "Show Me How" and "Add Apps": the guide, at what is to be allowed. `adding`: to add an app to those that
    /// may be typed into.
    ShowMeHow {
        what: Permission,
        adding: bool,
    },
    /// The box about the clipboard, refused by the system: only the system's own page can change that.
    OpenSettings(Permission),
    /// "Choose Another Key": the window opens the Key list under that button itself.
    ChooseKey,
    /// Setup's first step, to fetch what is not there.
    Download,
    RetryDownload,
    Update,
    /// The window became the one typed into.
    Front,
    /// The person closed the window.
    Closed,
}

/// A line of a pop-up list.
#[derive(Clone, PartialEq)]
pub enum PopupItem {
    Choice {
        label: String,
        on: bool,
        click: SettingsClick,
    },
    /// Words that cannot be chosen.
    Note(String),
    Separator,
}

/// A pop-up list, closed or open.
#[derive(Clone, Default, PartialEq)]
pub struct Popup {
    /// What the closed list reads.
    pub shown: String,
    /// The same for a screen reader.
    pub spoken: String,
    pub items: Vec<PopupItem>,
}

/// A card that needs the person, or a calm row, on the left side.
#[derive(Clone, Default, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// What can be done about it.
    pub button: Option<(String, SettingsClick)>,
    /// A bar under the words: done and total.
    pub bar: Option<(u64, u64)>,
}

/// One language under "I speak".
#[derive(Clone, PartialEq)]
pub struct LanguageBox {
    pub lang: Lang,
    /// In its own script.
    pub name: String,
    pub on: bool,
    /// Its files are here. A box of one that is not is drawn dashed.
    pub ready: bool,
}

/// The box to try it in.
#[derive(Clone, PartialEq)]
pub struct TryBox {
    pub prompt: String,
    pub words: Option<Spoken>,
}

/// Everything the window shows.
#[derive(Clone, PartialEq)]
pub struct SettingsState {
    pub heading: String,
    /// The line under the heading, when there is something true to say there.
    pub sentence: Option<String>,
    /// How many things need the person. A change to it is read out.
    pub needs: usize,
    /// What needs the person, the most urgent first.
    pub cards: Vec<Notice>,
    /// What is well, or under way, in the order it is shown.
    pub rows: Vec<Notice>,
    /// None: the microphone, the key or a language is not ready.
    pub try_box: Option<TryBox>,
    /// Everything is ready: the tree is in flower.
    pub ready: bool,
    /// A mistake in the settings file, or a choice that did not happen.
    pub note: Option<String>,
    pub key: Popup,
    /// Under the key, for a key that needs a permission.
    pub key_note: Option<Notice>,
    pub microphone: Popup,
    /// Those offered, the first three first. A window with no room for them all lists the last ones.
    pub languages: Vec<LanguageBox>,
    pub listen: Popup,
    pub follow_pause: bool,
    /// The person wants what was copied put back.
    pub restore_clipboard: bool,
    pub read_clipboard: Access,
    pub remove_fillers: bool,
    /// "2 words", or "No words yet".
    pub dictionary: String,
    pub ignored_words: Option<String>,
    /// None: this program cannot open at login.
    pub login: Option<bool>,
    /// Why the box is ticked and nothing happens.
    pub login_note: Option<String>,
    pub version: String,
    /// There is a list of what changed, to open.
    pub whats_new: bool,
    /// There is a list of credits, to open.
    pub licences: bool,
}

/// The window. The app drives it and it answers with [`SettingsClick`]s.
pub trait SettingsWindow {
    /// Shows the window in front, because the person asked for it.
    fn open(&mut self, state: &SettingsState);
    /// Shows the window without taking the keyboard, for what a start at login has to tell: nobody asked for it,
    /// and what they type must stay where it is.
    fn show_quietly(&mut self, state: &SettingsState);
    /// Redraws it if it is shown. Never opens it or takes the focus.
    fn update(&mut self, state: &SettingsState);
    fn close(&mut self);
    /// On the screen, perhaps behind other windows.
    fn is_shown(&self) -> bool;
    /// It is the window typed into: what is said then goes into its box.
    fn is_front(&self) -> bool;
}
