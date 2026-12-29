//! The setup window, as in design/screens/4 to 7 and design/next/guide-*: the tree on the left, one step on the
//! right, and while the person works in System Settings the narrow card of [`guide_card`]. It shows what
//! [`SetupState`] says and sends what the user clicks; it decides nothing.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use dhvani_core::{
    Access, Button, DownloadError, Event, EventSender, HotkeyError, KeySpec, KeyStyle, Lang,
    LanguageChoice, Permission, SetupDownload, SetupEvent, SetupState, SetupStep, SetupWindow,
    Spoken,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityGroupRole, NSApplication, NSBackingStoreType, NSButton,
    NSColorSpace, NSEvent, NSEventModifierFlags, NSEventType, NSMenu, NSNormalWindowLevel, NSPanel,
    NSScreen, NSView, NSWindow, NSWindowDelegate, NSWindowOrderingMode, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSInteger, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect,
    NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer,
};

use crate::{InTheWay, LanguageTrouble};

use super::art::{
    self, CREAM, INK, MADDER, MUTED, PAPER, Place, RULE, TILE, TRACK, VineLeaf, WHITE, YELLOW,
};
use super::draw::{self, Canvas, Picture, SystemType};
use super::guide_card::{
    self, Mark, Typing, app_icon, deaf, key_works, mark, may_type, ring, shown_refused, switch,
    typing, words,
};
use super::permissions;
use super::picture::{self, Backdrop};
use super::scene::{Font, Hit, Measure, Rect, Scene, Weight, font, rect};
use super::sheet::{
    self, Drawn, FOOT, HEIGHT, Kind, LEFT, PutBack, PutBackClick, SystemLook, TOP, W, WIDTH,
    Wiring, X, fitting, keycaps, list, megabytes, numbered,
};

/// Cards to a page when there are too many for the three big ones.
const PER_PAGE: usize = 18;

/// What the window shows that is not in [`SetupState`].
#[derive(Clone, Copy, Debug)]
struct Look {
    /// The system can allow one app at a time (macOS 27.3).
    per_app: bool,
    /// The three window buttons, for pictures: the real window brings its own.
    dots: bool,
    /// Which page of a long language list.
    list_page: usize,
}

impl Look {
    fn this_mac(dots: bool, list_page: usize) -> Look {
        Look {
            per_app: SystemLook::this_mac().per_app,
            dots,
            list_page,
        }
    }
}

/// What a click does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Click {
    Say(SetupEvent),
    /// Show the other hotkeys to pick from.
    ChooseKey,
    /// Turn to this page of the language list.
    Page(usize),
}

/// The setup window's drawing in the making.
type Sheet<'a> = sheet::Sheet<'a, Click>;

impl Sheet<'_> {
    /// The row at the bottom: the other choice on the left, the usual one on the right.
    fn footer(&mut self, secondary: Option<(&str, Click)>, primary: (&str, Option<Click>)) {
        if let Some((label, click)) = secondary {
            self.button(X, FOOT, 52.0, label, Kind::Secondary, Some(click));
        }
        let (label, click) = primary;
        let width = self.button_width(label, Kind::Primary, 20.0);
        self.button(X + W - width, FOOT, 52.0, label, Kind::Primary, click);
    }

    /// "Step n of N" where there is such a count, the heading and what it says below. Returns where the rest
    /// starts.
    fn heading(&mut self, count: Option<(usize, usize)>, title: &str, body: &str) -> f64 {
        let mut y = TOP;
        if let Some((n, of)) = count {
            let line = format!("Step {n} of {of}");
            y += self.text(X, y, W, &line, font(17.0, Weight::Regular), MUTED) + 8.0;
        }
        y += self.text(X, y, W, title, font(42.0, Weight::Semibold), INK) + 14.0;
        if body.is_empty() {
            return y;
        }
        let spaced = Font {
            spacing: 5.0,
            ..font(20.0, Weight::Regular)
        };
        y + self.text(X, y, W, body, spaced, MUTED)
    }

    /// A line with a mark beside it: done, waited for, or not done. Returns its height.
    fn marked(&mut self, y: f64, which: Mark, text: &str, size: f64, colour: u32) -> f64 {
        let letters = font(size, Weight::Regular);
        let height = self.size(text, letters, W - 40.0).1;
        mark(self, X, y + (height - 20.0).clamp(0.0, 2.0), 20.0, which);
        self.text(X + 34.0, y, W - 40.0, text, letters, colour);
        height.max(20.0)
    }
}

/// Which step of the window's steps this is, and how many there are. None where it is not counted.
fn count(state: &SetupState) -> Option<(usize, usize)> {
    let at = state.steps.iter().position(|&step| step == state.step)?;
    Some((at + 1, state.steps.len()))
}

// --- step 1 ----------------------------------------------------------------------------------------------

fn tick(sheet: &mut Sheet, card: &LanguageChoice, at: Rect) {
    let chosen = if card.ticked {
        "selected"
    } else {
        "not selected"
    };
    let label = format!(
        "{}, {} MB, {chosen}",
        card.lang.english_name(),
        megabytes(card.bytes)
    );
    sheet.hit(
        at,
        label,
        Click::Say(SetupEvent::Tick(card.lang, !card.ticked)),
    );
}

fn size_line(card: &LanguageChoice) -> String {
    if card.ready {
        "Downloaded".to_owned()
    } else {
        format!("{} MB", megabytes(card.bytes))
    }
}

/// The three tall cards of the design.
fn big_cards(sheet: &mut Sheet, cards: &[LanguageChoice], y: f64) {
    let gap = 14.0;
    let width = (W - 2.0 * gap) / 3.0;
    for (i, card) in cards.iter().enumerate() {
        let x = X + i as f64 * (width + gap);
        let at = rect(x, y, width, 212.0);
        let fill = if card.ticked { TILE } else { PAPER };
        sheet.panel(at, 18.0, Some(fill), &[(0.0, 2.0, INK), (6.0, 1.0, INK)]);
        sheet.checkbox(x + width - 43.0, y + 17.0, card.ticked);
        let big = font(76.0, Weight::Medium);
        let (_, letter_height) = sheet.size(&card.letter, big, width);
        // Centred in the design's box of 104 whatever the script's own height is.
        let letter_top = y + 32.0 + (104.0 - letter_height) / 2.0;
        sheet.text(x + 20.0, letter_top, width - 40.0, &card.letter, big, INK);
        let name = font(21.0, Weight::Semibold);
        let small = font(16.0, Weight::Regular);
        let size = size_line(card);
        let name_height = sheet.size(&card.name, name, width - 32.0).1;
        let small_height = sheet.size(&size, small, width - 40.0).1;
        let bottom = y + 212.0 - 16.0;
        sheet.text(
            x + 20.0,
            bottom - small_height,
            width - 40.0,
            &size,
            small,
            MUTED,
        );
        sheet.text(
            x + 20.0,
            bottom - small_height - name_height,
            width - 32.0,
            &card.name,
            name,
            INK,
        );
        tick(sheet, card, at);
    }
}

/// A long list, in pages of small cards.
fn small_cards(sheet: &mut Sheet, cards: &[LanguageChoice], y: f64, page: usize) {
    let pages = cards.len().div_ceil(PER_PAGE).max(1);
    let page = page.min(pages - 1);
    let gap = 8.0;
    let (width, height) = ((W - 2.0 * gap) / 3.0, 44.0);
    for (i, card) in cards
        .iter()
        .skip(page * PER_PAGE)
        .take(PER_PAGE)
        .enumerate()
    {
        let x = X + (i % 3) as f64 * (width + gap);
        let top = y + (i / 3) as f64 * (height + gap);
        let at = rect(x, top, width, height);
        let fill = if card.ticked { TILE } else { PAPER };
        sheet.panel(at, 10.0, Some(fill), &[(0.0, 1.5, INK)]);
        let letters = font(16.0, Weight::Semibold);
        let name_height = sheet.size(&card.name, letters, WIDTH).1;
        sheet.text(
            x + 12.0,
            top + (height - name_height) / 2.0,
            width - 48.0,
            &card.name,
            letters,
            INK,
        );
        sheet.checkbox(x + width - 36.0, top + 9.0, card.ticked);
        tick(sheet, card, at);
    }
    if pages > 1 {
        // Beside "Step 1 of 3".
        let small = font(17.0, Weight::Regular);
        let label = format!("{} of {pages}", page + 1);
        let (w, h) = sheet.size(&label, small, WIDTH);
        let right = X + W;
        sheet.text(right - 36.0 - w, TOP, w + 1.0, &label, small, MUTED);
        let arrows = [
            (
                "‹",
                "Earlier languages",
                right - 78.0 - w,
                page.checked_sub(1),
            ),
            (
                "›",
                "More of the list",
                right - 24.0,
                (page + 1 < pages).then_some(page + 1),
            ),
        ];
        for (sign, name, x, to) in arrows {
            let colour = if to.is_some() { INK } else { TRACK };
            sheet.text(
                x + 8.0,
                TOP - 4.0,
                20.0,
                sign,
                font(22.0, Weight::Semibold),
                colour,
            );
            if let Some(to) = to {
                sheet.hit(rect(x, TOP - 6.0, 26.0, h + 12.0), name, Click::Page(to));
            }
        }
    }
}

fn languages(sheet: &mut Sheet, state: &SetupState, look: Look) {
    let body = format!(
        "Each downloads once, plus {} MB to tell them apart. Nothing you say leaves this Mac.",
        megabytes(state.helper_bytes)
    );
    let y = sheet.heading(count(state), "What do you speak?", &body) + 24.0;
    if state.languages.len() <= 3 {
        big_cards(sheet, &state.languages, y);
    } else {
        small_cards(sheet, &state.languages, y, look.list_page);
    }
    let any = state.languages.iter().any(|card| card.ticked);
    let download = match (any, state.download_bytes) {
        (false, _) => "Download".to_owned(),
        (true, 0) => "Continue".to_owned(),
        (true, bytes) => format!("Download {} MB", megabytes(bytes)),
    };
    let more = (state.languages.len() <= 3)
        .then_some(("More languages", Click::Say(SetupEvent::MoreLanguages)));
    sheet.footer(
        more,
        (&download, any.then_some(Click::Say(SetupEvent::Download))),
    );
}

// --- the keys ----------------------------------------------------------------------------------------------

fn trouble(state: &SetupState, error: &HotkeyError) -> String {
    let name = |keys: &KeySpec| keys.label_for(KeyStyle::Mac);
    // A refusal of another key than the one shown: the one before it stayed, and is said to.
    let own = shown_refused(state);
    let why = match error {
        HotkeyError::Taken(keys) => format!("Another program holds {}.", name(keys)),
        HotkeyError::Unsupported(keys) => format!("This Mac cannot use {}.", name(keys)),
        HotkeyError::Failed(_) if own => "That key could not be set.".to_owned(),
        HotkeyError::Failed(_) => "The new key could not be set.".to_owned(),
    };
    if own {
        why
    } else {
        format!("{why} {} still works.", name(&state.hotkey))
    }
}

/// The same words as under Key in the menu (`crates/app/src/messages.rs`).
const SHARED_KEYS: &str = "Another app using the same keys stops getting them.";

/// The keys to hold, drawn. Returns how tall they are.
fn keys_row(sheet: &mut Sheet, spec: KeySpec, y: f64) -> f64 {
    let mut x = X;
    for (sign, name, width) in keycaps(spec) {
        // The dark edge under a key.
        sheet.panel(rect(x, y + 4.0, width, 58.0), 10.0, Some(INK), &[]);
        sheet.panel(
            rect(x, y, width, 58.0),
            10.0,
            Some(WHITE),
            &[(0.0, 2.0, INK)],
        );
        if !sign.is_empty() {
            sheet.text(
                x + 11.0,
                y + 7.0,
                width,
                sign,
                font(18.0, Weight::Regular),
                INK,
            );
        }
        let small = font(14.0, Weight::Regular);
        let height = sheet.size(&name, small, width).1;
        sheet.text(x + 11.0, y + 49.0 - height, width - 14.0, &name, small, INK);
        x += width + 8.0;
    }
    58.0
}

/// Why a key cannot be had, in madder. Returns how tall it is.
fn key_trouble(sheet: &mut Sheet, state: &SetupState, error: &HotkeyError, y: f64) -> f64 {
    let words = trouble(state, error);
    sheet.text(X, y, W, &words, font(16.0, Weight::Semibold), MADDER)
}

// --- letting it hear -------------------------------------------------------------------------------------

/// What macOS shows when Dhvani first asks for the microphone, with the words of `Dhvani-Info.plist`.
const MIC_ASK: &str =
    "Dhvani listens only when you use its key, and turns what you say into text on this Mac.";

/// Under the steps that switch something on: nothing has to be done for the window to see it.
fn waiting(sheet: &mut Sheet, y: f64, text: &str) {
    sheet.marked(y, Mark::Waiting, text, 16.0, MUTED);
}

/// The question as macOS asks it, with the button to choose ringed. Nothing on it can be clicked.
fn question(sheet: &mut Sheet, y: f64) -> f64 {
    let height = 147.0;
    sheet.panel(rect(X, y, W, height), 16.0, Some(WHITE), &[(0.0, 2.0, INK)]);
    app_icon(sheet, X + 24.0, y + 20.0, 46.0);
    let (text_x, text_w) = (X + 86.0, W - 100.0);
    let title = sheet.text(
        text_x,
        y + 20.0,
        text_w,
        "Allow “Dhvani” to access your microphone?",
        font(16.0, Weight::Semibold),
        INK,
    );
    sheet.text(
        text_x,
        y + 20.0 + title + 4.0,
        text_w,
        MIC_ASK,
        font(13.5, Weight::Regular),
        MUTED,
    );
    let allow = rect(X + W - 24.0 - 85.0, y + height - 46.0, 85.0, 30.0);
    let dont = rect(allow.x - 14.0 - 101.0, allow.y, 101.0, 30.0);
    for (at, label, bold) in [(dont, "Don’t Allow", false), (allow, "Allow", true)] {
        sheet.panel(at, 8.0, Some(art::COTTON), &[(0.0, 1.5, INK)]);
        let weight = if bold {
            Weight::Semibold
        } else {
            Weight::Regular
        };
        let letters = font(13.5, weight);
        let (w, h) = sheet.size(label, letters, at.w);
        sheet.text(
            at.x + (at.w - w) / 2.0,
            at.y + (at.h - h) / 2.0,
            w + 1.0,
            label,
            letters,
            INK,
        );
    }
    ring(sheet, allow.x, allow.y, allow.w, allow.h, 11.0);
    height
}

/// Dhvani's row on a page of Privacy & Security, its switch off and ringed, under the step that turns it on.
fn switch_row(sheet: &mut Sheet, y: f64, page: &str) -> f64 {
    let height = settings_row(sheet, y, page);
    switch(sheet, X + W - 56.0, y + 36.0, false, true);
    height
}

/// Dhvani's row on a page of System Settings, without the control beside it.
fn settings_row(sheet: &mut Sheet, y: f64, page: &str) -> f64 {
    let inside = X + 44.0;
    sheet.panel(
        rect(inside, y, W - 44.0, 68.0),
        12.0,
        Some(WHITE),
        &[(0.0, 2.0, INK)],
    );
    let path = format!("Privacy & Security › {page}");
    sheet.text(
        inside + 16.0,
        y + 10.0,
        W - 76.0,
        &path,
        font(13.0, Weight::Regular),
        MUTED,
    );
    app_icon(sheet, inside + 16.0, y + 33.0, 26.0);
    let letters = font(15.0, Weight::Regular);
    let (_, h) = sheet.size("Dhvani", letters, 100.0);
    sheet.text(
        inside + 52.0,
        y + 46.0 - h / 2.0,
        100.0,
        "Dhvani",
        letters,
        INK,
    );
    68.0
}

/// The microphone is off: who switched it off is not known, and only the switch gives it back.
fn microphone_off(sheet: &mut Sheet, state: &SetupState) {
    let mut y = sheet.heading(
        count(state),
        "Dhvani cannot hear yet",
        "The microphone is off for Dhvani, and macOS will not ask again. To switch it on:",
    ) + 20.0;
    y += numbered(
        sheet,
        1,
        X,
        y,
        W,
        &[
            ("Press ", false),
            ("Open Microphone Settings", true),
            (".", false),
        ],
    ) + 4.0;
    y += numbered(
        sheet,
        2,
        X,
        y,
        W,
        &[
            ("Turn on the switch beside ", false),
            ("Dhvani", true),
            (".", false),
        ],
    ) + 4.0;
    y += switch_row(sheet, y, "Microphone") + 12.0;
    y += numbered(
        sheet,
        3,
        X,
        y,
        W,
        &[
            ("If macOS offers ", false),
            ("Quit & Reopen", true),
            (", choose it.", false),
        ],
    ) + 10.0;
    waiting(
        sheet,
        y,
        "Waiting for the switch. This page notices by itself.",
    );
    sheet.footer(
        Some(("Not now", Click::Say(SetupEvent::Later))),
        (
            "Open Microphone Settings",
            Some(Click::Say(SetupEvent::OpenSettings(Permission::Microphone))),
        ),
    );
}

fn microphone(sheet: &mut Sheet, state: &SetupState, way: &InTheWay) {
    if state.microphone == Access::Denied {
        return microphone_off(sheet, state);
    }
    let y = sheet.heading(
        count(state),
        "Let it hear you",
        "Dhvani listens only when you use its key. What you say never leaves this Mac.",
    ) + 24.0;
    if state.microphone == Access::Allowed {
        // Allowed is not the same as heard: there may be no microphone, or the lid is shut.
        match &way.microphone {
            None => sheet.marked(y, Mark::Done, "Dhvani can hear you.", 20.0, INK),
            Some(why) => sheet.marked(y, Mark::Empty, why, 20.0, INK),
        };
        sheet.footer(None, ("Continue", Some(Click::Say(SetupEvent::Continue))));
        return;
    }
    let height = question(sheet, y);
    words(
        sheet,
        X,
        MUTED,
        y + height + 16.0,
        0.0,
        W,
        16.0,
        &[
            ("macOS shows this question. Choose ", false),
            ("Allow", true),
            (".", false),
        ],
    );
    sheet.footer(
        Some(("Not now", Click::Say(SetupEvent::Later))),
        (
            "Allow Microphone",
            Some(Click::Say(SetupEvent::OpenSettings(Permission::Microphone))),
        ),
    );
}

// --- the first words ---------------------------------------------------------------------------------------

/// Something to say, in a language that was chosen: one that can be heard already, if there is one.
fn try_saying(languages: &[LanguageChoice]) -> String {
    const SENTENCES: [(Lang, &str); 3] = [
        (Lang::TELUGU, "రేపు మాట్లాడదాం."),
        (Lang::HINDI, "कल बात करेंगे।"),
        (Lang::ENGLISH, "Let us talk tomorrow."),
    ];
    let chosen: Vec<&LanguageChoice> = languages.iter().filter(|it| it.ticked).collect();
    let ready: Vec<&LanguageChoice> = chosen.iter().copied().filter(|it| it.ready).collect();
    let from = if ready.is_empty() { chosen } else { ready };
    let written = SENTENCES
        .iter()
        .find(|(lang, _)| from.iter().any(|it| it.lang == *lang));
    match (written, from.first()) {
        (Some((_, sentence)), _) => format!("Try: {sentence}"),
        (None, Some(other)) => {
            format!("Try: a short sentence in {}.", other.lang.english_name())
        }
        (None, None) => "Try: a short sentence.".to_owned(),
    }
}

const PAUSE_TO_CHANGE: &str = "Changing language? Pause briefly in between.";
const NOTHING_HAPPENS: &str = "Nothing happens? Choose another key.";

fn first_words(sheet: &mut Sheet, state: &SetupState, way: &InTheWay) {
    if state.microphone == Access::Denied {
        return microphone_off(sheet, state);
    }
    // Nothing is asked to be said while nothing said would be heard and written.
    let why = deaf(state, way);
    // One button is one key to hold; a chord, or two buttons held together, are several.
    let one_key = matches!(state.hotkey, KeySpec::Button(b) if b != Button::ControlMeta);
    let hold = if one_key {
        "Hold this key, speak, let go."
    } else {
        "Hold these keys, speak, let go."
    };
    let said_first = why.unwrap_or(hold);
    let y = sheet.heading(count(state), "Say your first words", said_first) + 24.0;
    let mut y = y + keys_row(sheet, state.hotkey, y) + 10.0;
    let label = font(17.0, Weight::Regular);
    // Under the keys, what there is to know about them: why the last choice could not be had, or that macOS
    // gives a shortcut to Dhvani alone and tells the other app nothing. A single button is only watched, so
    // every app still gets it.
    y += match &state.hotkey_error {
        Some(error) => key_trouble(sheet, state, error, y),
        None if matches!(state.hotkey, KeySpec::Chord(_)) => {
            sheet.text(X, y, W, SHARED_KEYS, label, MUTED)
        }
        None => 0.0,
    } + 16.0;
    if let Some(trouble) = &way.language {
        y += language_line(sheet, y, trouble, why == Some(trouble.words.as_str()));
    }
    let said = state.practice.as_ref().filter(|p| !p.is_empty());
    if why.is_none() || said.is_some() {
        y = practice_box(sheet, state, said, y);
    }
    let several = state.languages.iter().filter(|it| it.ticked).count() > 1;
    let same = if one_key { "key" } else { "keys" };
    let hands_free = format!("For hands-free, double-tap the same {same}. Press once to finish.");
    let about_key = match state.hotkey {
        KeySpec::Button(Button::RightOption) => {
            Some("For letters such as é, use the left Option key.")
        }
        KeySpec::Button(Button::Fn) => Some("If macOS opens its emoji list, choose another key."),
        _ => None,
    };
    // A key that is never felt must still have a way out: the button below. Last, so that the first press
    // takes away this line and moves nothing.
    let unfelt = (!state.key_felt && !state.other_hotkeys.is_empty()).then_some(NOTHING_HAPPENS);
    for line in several
        .then_some(PAUSE_TO_CHANGE)
        .into_iter()
        .chain([hands_free.as_str()])
        .chain(about_key)
        .chain(unfelt)
        .filter(|_| why.is_none())
    {
        y += sheet.text(X, y, W, line, label, MUTED) + 3.0;
    }

    let other =
        (!state.other_hotkeys.is_empty()).then_some(("Choose another key", Click::ChooseKey));
    sheet.footer(other, ("Continue", Some(Click::Say(SetupEvent::Continue))));
}

/// The box the first words appear in, under `y`. Returns where it ends.
fn practice_box(sheet: &mut Sheet, state: &SetupState, said: Option<&Spoken>, mut y: f64) -> f64 {
    let label = font(17.0, Weight::Regular);
    y += sheet.text(X, y, W, "Your words appear here", label, MUTED) + 8.0;
    sheet.panel(rect(X, y, W, 88.0), 12.0, Some(WHITE), &[(0.0, 2.0, INK)]);
    match said {
        Some(said) => {
            let (shown, letters) = fitting(sheet, said.reveal(), W - 36.0, 72.0);
            let height = sheet.size(&shown, letters, W - 36.0).1;
            let top = y + ((88.0 - height) / 2.0).clamp(4.0, 14.0);
            sheet.text(X + 18.0, top, W - 36.0, &shown, letters, INK);
        }
        None => {
            sheet.text(
                X + 18.0,
                y + 14.0,
                W - 36.0,
                &try_saying(&state.languages),
                font(24.0, Weight::Regular),
                MUTED,
            );
        }
    }
    y + 88.0 + 10.0
}

/// Why a chosen language cannot be heard, with the settings window's button for it. `said`: the words stand
/// above already.
fn language_line(sheet: &mut Sheet, y: f64, trouble: &LanguageTrouble, said: bool) -> f64 {
    let words = (!said).then_some(trouble.words.as_str());
    let text = match (&trouble.button, words) {
        (Some((label, _)), Some(words)) => format!("{words} {label}"),
        (Some((label, _)), None) => label.clone(),
        (None, Some(words)) => words.to_owned(),
        (None, None) => return 0.0,
    };
    let letters = font(16.0, Weight::Semibold);
    let height = sheet.text(X, y, W, &text, letters, MADDER);
    if let Some((_, event)) = &trouble.button {
        let at = rect(X, y - 2.0, W, height + 4.0);
        sheet.hit(at, text, Click::Say(*event));
    }
    height + 10.0
}

// --- typing ------------------------------------------------------------------------------------------------

/// What is known about typing, in the big window's words, with its mark. None: nothing yet.
fn typing_line(state: &SetupState, way: &InTheWay, per_app: bool) -> Option<(Mark, String)> {
    Some(match typing(state, per_app) {
        Typing::Missed(app) if per_app => (
            Mark::Empty,
            format!("Nothing was pasted into {app}. Is it set to Always?"),
        ),
        Typing::Missed(app) => (Mark::Empty, format!("Nothing was pasted into {app}.")),
        Typing::Pasted(apps) => (
            Mark::Done,
            format!("Pasted into {}.", guide_card::named(apps)),
        ),
        Typing::Listed(apps) => (
            Mark::Done,
            format!("macOS lists {} as allowed.", guide_card::named(apps)),
        ),
        Typing::Nearly => (
            Mark::Waiting,
            match deaf(state, way) {
                None => "Nearly there. Open an app you added and say a word.".to_owned(),
                Some(why) => format!("Nearly there. {why}"),
            },
        ),
        Typing::Everywhere => (Mark::Done, "macOS lists Dhvani as allowed.".to_owned()),
        Typing::Nothing => return None,
    })
}

fn pasting(sheet: &mut Sheet, state: &SetupState, way: &InTheWay, look: Look) {
    let need = if look.per_app {
        "To put your words at the cursor, Dhvani needs your OK in System Settings, only for the apps you pick."
    } else {
        "To put your words at the cursor, Dhvani needs your OK in System Settings."
    };
    let y = sheet.heading(count(state), "Let it type for you", need) + 24.0;
    let open = Click::Say(SetupEvent::OpenSettings(Permission::Paste));
    let skip = ("I will press ⌘V", Click::Say(SetupEvent::SkipPasting));
    let allowed = may_type(state);
    match typing_line(state, way, look.per_app) {
        Some((which, text)) => {
            sheet.marked(y, which, &text, 20.0, INK);
            if allowed {
                sheet.footer(
                    Some(("Open System Settings", open)),
                    ("Continue", Some(Click::Say(SetupEvent::Continue))),
                );
            } else {
                sheet.footer(Some(skip), ("Open System Settings", Some(open)));
            }
        }
        None => {
            let height = 92.0;
            sheet.panel(rect(X, y, W, height), 16.0, Some(WHITE), &[(0.0, 2.0, INK)]);
            sheet.art(X + 20.0, y + 18.0, art::bloom(56.0));
            let letters = font(17.0, Weight::Regular);
            let text = "A small card will stay beside System Settings and show each click.";
            let h = sheet.size(text, letters, W - 112.0).1;
            sheet.text(
                X + 92.0,
                y + (height - h) / 2.0,
                W - 112.0,
                text,
                letters,
                INK,
            );
            sheet.text(
                X,
                y + height + 16.0,
                W,
                "Or skip it: your words wait on the clipboard and you press ⌘V.",
                font(16.0, Weight::Regular),
                MUTED,
            );
            sheet.footer(Some(skip), ("Open System Settings", Some(open)));
        }
    }
}

// --- the clipboard -----------------------------------------------------------------------------------------

fn clipboard(sheet: &mut Sheet, state: &SetupState) {
    let put_back = PutBack::of(state.restore_clipboard, state.read_clipboard);
    let not_now = Some(("Not now", Click::Say(SetupEvent::Later)));
    if state.read_clipboard == Access::Denied {
        let mut y = sheet.heading(
            count(state),
            "Dhvani cannot read the clipboard",
            "macOS does not let Dhvani read it by itself. To change that:",
        ) + 20.0;
        y += numbered(
            sheet,
            1,
            X,
            y,
            W,
            &[
                ("Press ", false),
                ("Open Clipboard Settings", true),
                (".", false),
            ],
        ) + 4.0;
        y += numbered(
            sheet,
            2,
            X,
            y,
            W,
            &[
                ("Allow ", false),
                ("Dhvani", true),
                (" there, by its switch or its menu.", false),
            ],
        ) + 4.0;
        // macOS has three answers here, so what stands beside the name may be a menu: none is drawn.
        let height = settings_row(sheet, y, "Paste from Other Apps");
        ring(sheet, X + 52.0, y + 32.0, W - 60.0, 28.0, 8.0);
        y += height + 12.0;
        y += numbered(
            sheet,
            3,
            X,
            y,
            W,
            &[
                ("If macOS offers ", false),
                ("Quit & Reopen", true),
                (", choose it.", false),
            ],
        ) + 10.0;
        waiting(sheet, y, "Waiting for macOS to say yes.");
        sheet.footer(
            not_now,
            (
                "Open Clipboard Settings",
                Some(Click::Say(SetupEvent::OpenSettings(
                    Permission::ReadClipboard,
                ))),
            ),
        );
        return;
    }
    let y = sheet.heading(
        count(state),
        "Keep what you had copied",
        "Your words pass through the clipboard. Dhvani can put your own copy back.",
    ) + 24.0;
    if put_back.on {
        sheet.marked(y, Mark::Done, "It will be put back.", 20.0, INK);
        sheet.footer(None, ("Continue", Some(Click::Say(SetupEvent::Continue))));
        return;
    }
    if state.read_clipboard == Access::NotAsked {
        sheet.text(
            X,
            y,
            W,
            put_back.explain,
            font(17.0, Weight::Regular),
            MUTED,
        );
    }
    let keep = match put_back.click {
        PutBackClick::Set(_) => SetupEvent::PutBackClipboard(true),
        PutBackClick::OpenSettings => SetupEvent::OpenSettings(Permission::ReadClipboard),
    };
    sheet.footer(not_now, ("Keep My Copy", Some(Click::Say(keep))));
}

// --- the last page -----------------------------------------------------------------------------------------

/// A line of the last page: its mark, what it is about, and what is known. Returns its height.
fn line(sheet: &mut Sheet, y: f64, which: Mark, title: &str, detail: &str) -> f64 {
    mark(sheet, X, y + 8.0, 28.0, which);
    let (x, width) = (X + 42.0, W - 42.0);
    let top = sheet.text(x, y, width, title, font(19.0, Weight::Semibold), INK);
    let below = sheet.text(
        x,
        y + top,
        width,
        detail,
        font(15.5, Weight::Regular),
        MUTED,
    );
    (top + below).max(44.0)
}

/// The line about typing on the last page. Only a paste that arrived is ticked.
fn typing_summary(
    sheet: &mut Sheet,
    state: &SetupState,
    way: &InTheWay,
    look: Look,
    y: f64,
) -> f64 {
    match typing(state, look.per_app) {
        Typing::Pasted(apps) => {
            let apps = guide_card::named(apps);
            let detail = if look.per_app {
                format!("Pasted into {apps}. In apps you did not add, press ⌘V.")
            } else {
                format!("Pasted into {apps}.")
            };
            line(sheet, y, Mark::Done, "It types for you", &detail)
        }
        _ => {
            let detail = typing_line(state, way, look.per_app)
                .map_or_else(|| "You paste with ⌘V.".to_owned(), |(_, text)| text);
            line(sheet, y, Mark::Empty, "Typing", &detail)
        }
    }
}

/// "Open Dhvani when I log in", and at the end where all of this is changed.
fn login_and_later(sheet: &mut Sheet, state: &SetupState, mut y: f64, mark_in_menu_bar: bool) {
    sheet.panel(rect(X, y, W, 1.0), 0.0, Some(RULE), &[]);
    y += 14.0;
    let open = "Dhvani must be open for its key to work.";
    if let Some(on) = state.login {
        let title = "Open Dhvani when I log in";
        sheet.checkbox(X, y + 2.0, on);
        let x = X + 40.0;
        let top = sheet.text(
            x,
            y + 1.0,
            W - 40.0,
            title,
            font(18.0, Weight::Regular),
            INK,
        );
        let below = sheet.text(
            x,
            y + 1.0 + top,
            W - 40.0,
            open,
            font(14.0, Weight::Regular),
            MUTED,
        );
        let chosen = if on { "selected" } else { "not selected" };
        sheet.hit(
            rect(X, y, W, top + below + 2.0),
            format!("{title}, {chosen}. {open}"),
            Click::Say(SetupEvent::OpenAtLogin(!on)),
        );
        y += top + below + 12.0;
    } else {
        y += sheet.text(X, y, W, open, font(15.5, Weight::Regular), MUTED) + 8.0;
    }
    let letters = font(15.5, Weight::Regular);
    if mark_in_menu_bar {
        let text =
            "While Dhvani types, macOS shows a small mark in the menu bar. That is expected.";
        y += sheet.text(X, y, W, text, letters, MUTED) + 2.0;
    }
    let later = "To change any of this later, open Dhvani again.";
    sheet.text(X, y, W, later, letters, MUTED);
}

/// Whether nothing stands in the way of talking: what the last page says depends on it.
fn all_well(state: &SetupState, way: &InTheWay) -> bool {
    deaf(state, way).is_none() && way.language.is_none()
}

/// The last page where something still stands in the way of talking. A missing permission or a key that does
/// not work is this window's to put right, and "Not now" leaves the setup unfinished. A microphone that is not
/// there, or a language, never keeps anybody here: "Done" ends the setup.
fn not_ready(sheet: &mut Sheet, state: &SetupState, way: &InTheWay, look: Look) {
    let blocked = state.microphone != Access::Allowed || !key_works(state);
    let language = way.language.as_ref();
    let writes = language.is_some_and(|l| l.writes);
    let still = language.and_then(|l| l.still.as_deref());
    let button = language.and_then(|l| l.button.as_ref());
    let title = if state.microphone != Access::Allowed {
        "Not ready yet: Dhvani cannot hear you"
    } else if !key_works(state) {
        "Not ready yet: Dhvani’s key does not work"
    } else if way.microphone.is_some() {
        "Not ready yet: Dhvani cannot hear you"
    } else if writes {
        "Not everything is ready"
    } else if button.is_some() {
        "Not ready yet: Dhvani cannot write what you say"
    } else {
        "Not ready yet"
    };
    let body = match (&state.microphone, &state.hotkey_error) {
        (Access::Denied, _) => {
            "The microphone is off for Dhvani. Switch it on, and then you can talk."
        }
        (Access::NotAsked, _) => {
            "macOS has not asked about the microphone yet. Allow it, and then you can talk."
        }
        _ if !blocked && way.microphone.is_none() => still.unwrap_or(""),
        _ => "",
    };
    let mut y = sheet.heading(None, title, body) + 30.0;
    if state.microphone == Access::Allowed
        && let Some(error) = &state.hotkey_error
    {
        y += key_trouble(sheet, state, error, y) + 16.0;
    }
    // The microphone and the languages, each in the settings window's own words.
    if let Some(why) = &way.microphone {
        y += line(sheet, y, Mark::Empty, "Microphone", why) + 8.0;
    }
    if let Some(language) = &way.language {
        y += line(sheet, y, Mark::Empty, "Languages", &language.words) + 8.0;
    }
    y += typing_summary(sheet, state, way, look, y) + 24.0;
    login_and_later(sheet, state, y, false);
    let not_now = Some(("Not now", Click::Say(SetupEvent::Later)));
    if !blocked {
        let done = Click::Say(SetupEvent::Done);
        match button {
            Some((label, event)) => {
                sheet.footer(Some(("Done", done)), (label, Some(Click::Say(*event))));
            }
            None => sheet.footer(add_more(look), ("Done", Some(done))),
        }
        return;
    }
    match state.microphone {
        Access::Denied => sheet.footer(
            not_now,
            (
                "Open Microphone Settings",
                Some(Click::Say(SetupEvent::OpenSettings(Permission::Microphone))),
            ),
        ),
        Access::NotAsked => sheet.footer(
            not_now,
            (
                "Allow Microphone",
                Some(Click::Say(SetupEvent::OpenSettings(Permission::Microphone))),
            ),
        ),
        Access::Allowed => sheet.footer(not_now, ("Choose another key", Some(Click::ChooseKey))),
    }
}

/// The last page's way back to the card, where one app at a time is allowed.
fn add_more(look: Look) -> Option<(&'static str, Click)> {
    look.per_app.then_some((
        "Add more apps",
        Click::Say(SetupEvent::OpenSettings(Permission::Paste)),
    ))
}

fn ready(sheet: &mut Sheet, state: &SetupState, way: &InTheWay, look: Look) {
    if !all_well(state, way) {
        return not_ready(sheet, state, way, look);
    }
    let button = matches!(state.hotkey, KeySpec::Button(_));
    let pasted = matches!(typing(state, look.per_app), Typing::Pasted(_));
    // "All steps done" only when every line below is ticked.
    let count = if pasted && (!button || state.key_felt) {
        sheet.text(
            X,
            TOP,
            W,
            "All steps done",
            font(17.0, Weight::Regular),
            MUTED,
        ) + 8.0
    } else {
        0.0
    };
    let mut y = TOP + count;
    y += sheet.text(X, y, W, "You are ready", font(42.0, Weight::Semibold), INK) + 8.0;
    let key = state.hotkey.label_for(KeyStyle::Mac);
    let how = format!("Hold {key} in any app, speak, and let go.");
    y += sheet.text(X, y, W, &how, font(19.0, Weight::Regular), MUTED) + 18.0;
    // A new key that could not be had: the one above stayed.
    if let Some(error) = &state.hotkey_error {
        y += key_trouble(sheet, state, error, y - 10.0);
    }
    y += line(
        sheet,
        y,
        Mark::Done,
        "It can hear you",
        "Microphone allowed.",
    ) + 8.0;
    y += typing_summary(sheet, state, way, look, y) + 8.0;
    if button {
        y += if state.key_felt {
            let felt = format!("Dhvani felt {key}.");
            line(sheet, y, Mark::Done, "It notices your key", &felt)
        } else {
            let try_it = format!("Press {key} once to try it.");
            line(sheet, y, Mark::Empty, "Your key", &try_it)
        } + 8.0;
    }
    let types = may_type(state);
    login_and_later(sheet, state, y + 4.0, look.per_app && types);
    sheet.footer(add_more(look), ("Done", Some(Click::Say(SetupEvent::Done))));
}

/// Said first where the app runs from a place it should not stay in: a disk image, or the folder macOS
/// makes for an app opened straight from a download. Quitting comes first: a copy opened from Applications
/// would only call this one to the front and end.
const MOVE_ME: &str = "Quit Dhvani, drag it to Applications, then open it there.";

fn move_me(sheet: &mut Sheet) {
    let at = rect(X, 12.0, W, 28.0);
    sheet.panel(at, 8.0, Some(TILE), &[(0.0, 1.5, INK)]);
    let letters = font(15.0, Weight::Semibold);
    let (w, h) = sheet.size(MOVE_ME, letters, W);
    sheet.text(
        X + (W - w) / 2.0,
        12.0 + (28.0 - h) / 2.0,
        w + 1.0,
        MOVE_ME,
        letters,
        INK,
    );
}

// --- waiting, and when it stops --------------------------------------------------------------------------

enum Motif {
    Creeper,
    Twig(f64),
}

struct Card {
    title: &'static str,
    body: String,
    bar: Option<(u64, u64)>,
    buttons: Vec<(&'static str, SetupEvent)>,
    picture: Motif,
}

fn downloading(done: u64, total: u64, ready: &[Lang], next: Option<Lang>) -> Card {
    let names: Vec<&str> = ready.iter().map(|l| l.english_name()).collect();
    let are = if names.len() == 1 { "is" } else { "are" };
    let body = match (names.is_empty(), next) {
        (false, Some(next)) => format!(
            "{} {are} ready. {} is next.",
            list(&names),
            next.english_name()
        ),
        (false, None) => format!("{} {are} ready.", list(&names)),
        (true, Some(next)) => format!("Starting with {}.", next.english_name()),
        (true, None) => "Getting ready.".to_owned(),
    };
    let mut buttons = vec![("Cancel", SetupEvent::CancelDownload)];
    // Starting now is of use only once something can be heard.
    if !ready.is_empty() {
        buttons.insert(0, ("Start Now", SetupEvent::StartNow));
    }
    Card {
        title: "Downloading",
        body,
        bar: Some((done, total)),
        buttons,
        picture: Motif::Creeper,
    }
}

/// Whether the download stopped because no connection was made at all. The contract carries no kind of
/// failure, only the words of `crates/asr/src/store.rs`, so these are read. Whatever is not known to mean this,
/// such as an answer like 404, is not blamed on the connection.
fn no_connection(message: &str) -> bool {
    // EADDRNOTAVAIL, ENETDOWN, ENETUNREACH and EHOSTUNREACH of errno(2), and the same three kinds as they are
    // named when the connection goes while the file arrives. The last is what a name that cannot be looked up
    // becomes on the way here: an error of no particular kind.
    const SAID: [&str; 10] = [
        "the server's name was not found",
        "could not connect",
        "(os error 49)",
        "(os error 50)",
        "(os error 51)",
        "(os error 65)",
        "(network down)",
        "(network unreachable)",
        "(host unreachable)",
        "uncategorized error",
    ];
    SAID.iter().any(|it| message.contains(it))
}

fn stopped(error: &DownloadError) -> Card {
    let body = match error {
        DownloadError::Network(said) if no_connection(said) => {
            "Check your internet connection. It carries on from where it was."
        }
        DownloadError::Network(_) => "The download did not work. Try again later.",
        DownloadError::WrongHash => {
            "The file that arrived was not the right one. Try again to fetch it once more."
        }
        DownloadError::Disk(_) => {
            "The file could not be saved. Make room on this Mac, then try again."
        }
    };
    Card {
        title: "The download stopped",
        body: body.to_owned(),
        bar: None,
        buttons: vec![("Try Again", SetupEvent::RetryDownload)],
        picture: Motif::Twig(104.0),
    }
}

/// The message that takes the place of the first step, if there is one.
fn message(state: &SetupState) -> Option<Card> {
    if state.step != SetupStep::Languages {
        return None;
    }
    match &state.download {
        SetupDownload::Running {
            done,
            total,
            ready,
            next,
        } => Some(downloading(*done, *total, ready, *next)),
        SetupDownload::Stopped { error, .. } => Some(stopped(error)),
        SetupDownload::NotStarted | SetupDownload::Finished => None,
    }
}

fn card(sheet: &mut Sheet, card: Card) {
    let (pad_x, pad_y) = (30.0, 28.0);
    let inner = W - 2.0 * pad_x;
    let title = font(26.0, Weight::Semibold);
    let body = Font {
        spacing: 3.0,
        ..font(18.0, Weight::Regular)
    };
    let title_height = sheet.size(card.title, title, inner).1;
    let body_height = sheet.size(&card.body, body, inner).1;
    let bar_height = if card.bar.is_some() { 44.0 } else { 0.0 };
    let height = (2.0 * pad_y + title_height + 8.0 + body_height + bar_height + 130.0).max(280.0);
    let at = rect(X, (HEIGHT - height) / 2.0, W, height);
    sheet.panel(
        at,
        18.0,
        Some(CREAM),
        &[(0.0, 2.0, INK), (6.0, 1.0, YELLOW)],
    );
    let x = X + pad_x;
    let mut y = at.y + pad_y;
    y += sheet.text(x, y, inner, card.title, title, INK) + 8.0;
    y += sheet.text(x, y, inner, &card.body, body, MUTED);
    if let Some((done, total)) = card.bar {
        y += 22.0;
        let small = font(18.0, Weight::Regular);
        // Whole megabytes, never more than there are.
        let amount = format!("{} of {} MB", done / 1_000_000, megabytes(total));
        let (w, h) = sheet.size(&amount, small, inner);
        sheet.bar(x, y + (h - 10.0) / 2.0, inner - w - 14.0, done, total);
        sheet.text(x + inner - w, y, w + 1.0, &amount, small, INK);
    }
    let bottom = at.y + height - pad_y;
    let mut button_x = x;
    for (i, (label, event)) in card.buttons.iter().enumerate() {
        let kind = if i == 0 && *label != "Cancel" {
            Kind::Primary
        } else {
            Kind::Secondary
        };
        button_x += sheet.button(
            button_x,
            bottom - 46.0,
            46.0,
            label,
            kind,
            Some(Click::Say(*event)),
        ) + 10.0;
    }
    let right = X + W - pad_x;
    match card.picture {
        Motif::Creeper => {
            let leaves = [18.0, 14.0, 9.0, 6.0].map(|length| VineLeaf {
                length,
                opening: 58.0,
            });
            let shapes = Place::scaled(0.0, 0.0, 0.95, 0.95).all(art::vine(&leaves));
            sheet.art(right - 76.0, bottom - 42.0, shapes);
        }
        Motif::Twig(width) => {
            sheet.art(
                right - width,
                bottom - width * 28.0 / 54.0,
                art::twig(width),
            );
        }
    }
}

/// Everything the window draws for this state.
fn scene(state: &SetupState, way: &InTheWay, measure: &dyn Measure, look: Look) -> Drawn<Click> {
    let mut sheet = Sheet::new(WIDTH, HEIGHT, measure);
    sheet.panel(rect(0.0, 0.0, WIDTH, HEIGHT), 0.0, Some(CREAM), &[]);
    sheet.panel(rect(0.0, 0.0, LEFT, HEIGHT), 0.0, Some(MADDER), &[]);
    // The plant grows as the steps are taken, and flowers once Dhvani can be spoken to.
    let stage = match state.step {
        SetupStep::Ready if all_well(state, way) => 3,
        SetupStep::Languages | SetupStep::Microphone | SetupStep::Ready => 1,
        SetupStep::FirstWords | SetupStep::Pasting | SetupStep::Clipboard => 2,
    };
    sheet.art(0.0, 0.0, art::tree(stage, LEFT, HEIGHT));
    if look.dots {
        for (i, colour) in [0xff5f57, 0xfebc2e, 0x28c840].into_iter().enumerate() {
            let x = 20.0 + i as f64 * 21.0;
            sheet.panel(rect(x, 20.0, 13.0, 13.0), 6.5, Some(colour), &[]);
        }
    }
    match message(state) {
        Some(message) => card(&mut sheet, message),
        None => match state.step {
            SetupStep::Languages => languages(&mut sheet, state, look),
            SetupStep::Microphone => microphone(&mut sheet, state, way),
            SetupStep::FirstWords => first_words(&mut sheet, state, way),
            SetupStep::Pasting => pasting(&mut sheet, state, way, look),
            SetupStep::Clipboard => clipboard(&mut sheet, state),
            SetupStep::Ready => ready(&mut sheet, state, way, look),
        },
    }
    if state.misplaced {
        move_me(&mut sheet);
    }
    sheet.finish()
}

/// Writes a picture of the window in this state, as this Mac would draw it: the card where the state says so.
pub fn render_png(
    mtm: MainThreadMarker,
    state: &SetupState,
    way: &InTheWay,
    to: &Path,
) -> Result<Picture, String> {
    render_as(
        mtm,
        state,
        way,
        permissions::macos_version(),
        guide_card::HEIGHT,
        to,
    )
}

/// The same as a Mac of this version would draw it, with `height` of room for the card.
pub fn render_as(
    mtm: MainThreadMarker,
    state: &SetupState,
    way: &InTheWay,
    version: (u32, u32, u32),
    height: f64,
    to: &Path,
) -> Result<Picture, String> {
    let system = system_of(version);
    let scene = if state.card {
        guide_card::draw(state, way, &SystemType, system, height).scene
    } else {
        let look = Look {
            per_app: system.per_app,
            dots: true,
            list_page: 0,
        };
        scene(state, way, &SystemType, look).scene
    };
    draw::render_png(mtm, scene, to)
}

/// Every text of the window, or of the card where the state says so, as macOS 27.3 has it. For a check that
/// the guide never says ready where the menu or the settings window says why not.
pub fn page_texts(state: &SetupState, way: &InTheWay) -> Vec<String> {
    let system = system_of((27, 3, 0));
    let look = Look {
        per_app: system.per_app,
        dots: false,
        list_page: 0,
    };
    if state.card {
        guide_card::draw(state, way, &SystemType, system, guide_card::HEIGHT)
            .scene
            .texts()
    } else {
        scene(state, way, &SystemType, look).scene.texts()
    }
}

/// What a Mac of this version calls things.
fn system_of(version: (u32, u32, u32)) -> SystemLook {
    SystemLook {
        page: permissions::paste_page_name(version),
        per_app: (version.0, version.1) >= (27, 3),
    }
}

// --- what is painted -------------------------------------------------------------------------------------

// Neither shape of the guide is drawn by a view of our own. A view that painted it was given buffers in graphics
// memory at every redraw: after twenty redraws the window weighed 225 MB more and the card 208 MB, and they did
// not give it back (check app/68). So each is painted into memory of our own and handed to a layer (see
// `picture`). The unseen buttons lie on the view that holds the layer, which paints nothing.

/// What is on a [`Surface`], and at how many pixels to the point it was painted.
struct Painted {
    picture: Retained<Backdrop>,
    shown: RefCell<Option<(Scene, f64)>>,
    /// Only for a check to be spoiled with: the view that paints itself, as the guide was first drawn.
    in_place: RefCell<Option<Retained<Canvas>>>,
}

define_class!(
    // SAFETY:
    // - NSView allows subclasses that override `isFlipped` and `viewDidChangeBackingProperties`.
    // - `Surface` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniSetupSurface"]
    #[ivars = Painted]
    struct Surface;

    impl Surface {
        // The buttons are laid out from the top, as the drawing is.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        // Moved to a screen with other pixels: painted again for them.
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            // SAFETY: NSView's own, which takes nothing and returns nothing.
            let () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            let last = self.ivars().shown.borrow().as_ref().map(|(scene, _)| scene.clone());
            if let Some(scene) = last {
                self.show(scene);
            }
        }
    }
);

impl Surface {
    fn new(mtm: MainThreadMarker, width: f64, height: f64) -> Retained<Surface> {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(width, height));
        let picture = Backdrop::new(mtm, frame);
        let this = Surface::alloc(mtm).set_ivars(Painted {
            picture: picture.clone(),
            shown: RefCell::new(None),
            in_place: RefCell::new(None),
        });
        // SAFETY: `initWithFrame:` is NSView's designated initialiser and takes a rectangle.
        let this: Retained<Surface> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.addSubview(&picture);
        this.setAccessibilityElement(true);
        // SAFETY: an immutable string exported by AppKit.
        this.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
        this
    }

    /// From now on a view that paints itself is under the buttons, where the picture was.
    fn draw_in_place(&self) {
        let canvas = Canvas::new(self.mtm(), Scene::default());
        self.addSubview_positioned_relativeTo(&canvas, NSWindowOrderingMode::Below, None);
        self.ivars().picture.removeFromSuperview();
        self.ivars().in_place.replace(Some(canvas));
    }

    /// Paints `scene` at the pixels of the screen it is on. What is there already is not painted again.
    fn show(&self, scene: Scene) {
        let size = NSSize::new(scene.width, scene.height);
        if let Some(canvas) = self.ivars().in_place.borrow().as_ref() {
            canvas.setFrame(NSRect::new(NSPoint::ZERO, size));
            canvas.show(scene);
            return;
        }
        let scale = self
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        let there = self
            .ivars()
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|(last, at)| *at == scale && *last == scene);
        if there {
            return;
        }
        match picture::painted(self.mtm(), scene.clone(), scale) {
            Ok(image) => {
                let picture = &self.ivars().picture;
                picture.setFrame(NSRect::new(NSPoint::ZERO, size));
                picture.show(image);
                self.ivars().shown.replace(Some((scene, scale)));
            }
            Err(error) => tracing::warn!(%error, "the setup guide could not be painted"),
        }
    }

    /// Lets the picture go: a shape that is not on the screen keeps none.
    fn clear(&self) {
        self.ivars().picture.clear();
        self.ivars().shown.replace(None);
    }
}

/// An unseen button over each thing that can be clicked, as `sheet::place_buttons` lays them on a view that
/// paints. Button `i` carries the tag `i`; the buttons of before, `old`, are taken away.
///
/// # Safety
///
/// `target` must have the method `action`, taking the button, and must live as long as `surface` does.
unsafe fn place_buttons(
    surface: &Surface,
    hits: &[Hit],
    target: &AnyObject,
    action: Sel,
    old: Vec<Retained<NSButton>>,
) -> Vec<Retained<NSButton>> {
    let mtm = surface.mtm();
    for button in old {
        button.removeFromSuperview();
    }
    hits.iter()
        .enumerate()
        .map(|(i, hit)| {
            let frame = NSRect::new(
                NSPoint::new(hit.rect.x, hit.rect.y),
                NSSize::new(hit.rect.w, hit.rect.h),
            );
            let button = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
            button.setTitle(&NSString::new());
            button.setBordered(false);
            button.setTag(isize::try_from(i).unwrap_or(-1));
            // SAFETY: the caller vouches that `target` has `action`, taking the button, and that it lives as
            // long as the view that holds the button.
            unsafe {
                button.setTarget(Some(target));
                button.setAction(Some(action));
            }
            button.setAccessibilityLabel(Some(&NSString::from_str(&hit.label)));
            surface.addSubview(&button);
            button
        })
        .collect()
}

// --- the window ------------------------------------------------------------------------------------------

/// Makes Dhvani the app in front, which the person asked for: by opening Dhvani, by a line of its menu, or by a
/// button on the card. Not `activate`, which is only a request: macOS 27.3 refused it to an app that `open` had
/// just started, and the guide stayed behind the other windows without the keyboard.
fn bring_forward(app: &NSApplication) {
    #[allow(deprecated)]
    app.activateIgnoringOtherApps(true);
}

/// The two shapes of the guide. Made when first needed and let go when it is closed.
struct Made {
    window: Retained<NSWindow>,
    canvas: Retained<Surface>,
    panel: Retained<NSPanel>,
    card_canvas: Retained<Surface>,
}

/// What the buttons, the clock and the window's delegate share with [`MacSetupWindow`].
struct Target {
    events: EventSender,
    made: RefCell<Option<Rc<Made>>>,
    wiring: RefCell<Wiring<Click>>,
    buttons: RefCell<Vec<Retained<NSButton>>>,
    card_wiring: RefCell<Wiring<SetupEvent>>,
    card_buttons: RefCell<Vec<Retained<NSButton>>>,
    card_words: RefCell<String>,
    others: RefCell<Vec<KeySpec>>,
    list_page: Cell<usize>,
    /// Opened and not closed since, whether it can be seen or is in the Dock.
    open: Cell<bool>,
    /// Which of the two shapes is on the screen.
    on_card: Cell<bool>,
    /// The window has been put in the middle once since it was opened: after that it stays where it was left.
    placed: Cell<bool>,
    /// Set while the program closes a window itself, which is not the user closing it.
    closing: Cell<bool>,
    /// Ticks while the window is open. None while it is closed: an app at rest has no timer.
    clock: RefCell<Option<Retained<NSTimer>>>,
    /// For a check that the clock matters.
    no_clock: Cell<bool>,
    /// For a check: the window is put up without asking for the keyboard.
    stay_behind: Cell<bool>,
    /// See [`MacSetupWindow::on_front`].
    front: RefCell<Option<Rc<dyn Fn()>>>,
    state: RefCell<Option<SetupState>>,
    way: RefCell<InTheWay>,
}

define_class!(
    // SAFETY:
    // - NSObject asks nothing of its subclasses.
    // - `Controller` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniSetupController"]
    #[ivars = Target]
    struct Controller;

    impl Controller {
        #[unsafe(method(clicked:))]
        fn clicked(&self, sender: &NSButton) {
            self.click(sender.tag(), sender);
        }

        #[unsafe(method(cardClicked:))]
        fn card_clicked(&self, sender: &NSButton) {
            self.card_click(sender.tag());
        }

        #[unsafe(method(picked:))]
        fn picked(&self, sender: &AnyObject) {
            // SAFETY: only the items of the key menu send this, and they have a tag.
            let tag: NSInteger = unsafe { msg_send![sender, tag] };
            let spec = usize::try_from(tag)
                .ok()
                .and_then(|i| self.ivars().others.borrow().get(i).copied());
            if let Some(spec) = spec {
                self.say(SetupEvent::UseHotkey(spec));
            }
        }

        /// Once a second while the window is up: macOS says nothing when something is allowed, so it is
        /// looked at.
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            if self.is_shown() {
                self.say(SetupEvent::Look);
            }
        }
    }

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSWindowDelegate for Controller {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if !self.ivars().closing.get() {
                self.put_away();
                self.say(SetupEvent::Closed);
            }
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            // Copied out, so that nothing is borrowed while it runs.
            let then = self.ivars().front.borrow().clone();
            if let Some(then) = then {
                then();
            }
        }
    }
);

impl Controller {
    fn new(mtm: MainThreadMarker, target: Target) -> Retained<Self> {
        let this = Controller::alloc(mtm).set_ivars(target);
        // SAFETY: `init` of NSObject, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    fn say(&self, event: SetupEvent) {
        (self.ivars().events)(Event::Setup(event));
    }

    /// The windows, if there are any.
    fn existing(&self) -> Option<Rc<Made>> {
        self.ivars().made.borrow().clone()
    }

    /// The windows, made now if there are none.
    fn made(&self) -> Rc<Made> {
        if let Some(made) = self.existing() {
            return made;
        }
        let mtm = self.mtm();
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, HEIGHT));
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::FullSizeContentView;
        // SAFETY: a new window with a frame, a style and a backing store, as this initialiser asks.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: the window is held here, so closing it must not release it as well.
        unsafe { window.setReleasedWhenClosed(false) };
        // The drawing has eight bits to a colour. Without this the window takes the screen's deeper kind and
        // holds twice the memory.
        window.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
        window.setTitle(&NSString::from_str("Dhvani setup"));
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarAppearsTransparent(true);
        window.setMovableByWindowBackground(true);
        let canvas = Surface::new(mtm, WIDTH, HEIGHT);
        window.setContentView(Some(&canvas));
        window.setDelegate(Some(ProtocolObject::from_ref(self)));
        let card_canvas = Surface::new(mtm, guide_card::WIDTH, guide_card::HEIGHT);
        let panel = guide_card::panel(mtm, &card_canvas);
        panel.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
        let made = Rc::new(Made {
            window,
            canvas,
            panel,
            card_canvas,
        });
        self.ivars().made.replace(Some(made.clone()));
        made
    }

    /// Whether either shape is on the screen.
    fn is_shown(&self) -> bool {
        self.existing()
            .is_some_and(|made| made.window.isVisible() || made.panel.isVisible())
    }

    fn click(&self, tag: NSInteger, sender: &NSButton) {
        // Copied out, so that nothing is borrowed while the click is acted on.
        let click = usize::try_from(tag)
            .ok()
            .and_then(|i| self.ivars().wiring.borrow().click(i));
        match click {
            Some(Click::Say(event)) => self.say(event),
            Some(Click::Page(page)) => {
                self.ivars().list_page.set(page);
                self.redraw();
            }
            Some(Click::ChooseKey) => self.choose_key(sender),
            None => {}
        }
    }

    fn card_click(&self, tag: NSInteger) {
        let click = usize::try_from(tag)
            .ok()
            .and_then(|i| self.ivars().card_wiring.borrow().click(i));
        let Some(event) = click else { return };
        // The card has no window button of its own: the dot drawn on it closes it.
        if event == SetupEvent::Closed {
            self.put_away();
        }
        self.say(event);
    }

    fn choose_key(&self, under: &NSButton) {
        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        let others = self.ivars().others.borrow().clone();
        for (i, spec) in others.iter().enumerate() {
            // SAFETY: `picked:` is a method of this object taking the sender.
            let item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(&spec.label_for(KeyStyle::Mac)),
                    Some(sel!(picked:)),
                    &NSString::new(),
                )
            };
            item.setTag(isize::try_from(i).unwrap_or(-1));
            // SAFETY: the target outlives the menu, which lives only until it is dismissed.
            unsafe { item.setTarget(Some(self)) };
        }
        let below = NSPoint::new(0.0, under.bounds().size.height + 4.0);
        menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(under));
    }

    fn redraw(&self) {
        let Some(state) = self.ivars().state.borrow().clone() else {
            return;
        };
        self.ivars().others.replace(state.other_hotkeys.clone());
        if state.card {
            self.redraw_card(&state);
            return;
        }
        let look = Look::this_mac(false, self.ivars().list_page.get());
        let way = self.ivars().way.borrow().clone();
        let Drawn { scene, clicks } = scene(&state, &way, &SystemType, look);
        let said = scene.texts().join(". ");
        let made = self.made();
        let canvas = &made.canvas;
        canvas.setAccessibilityLabel(Some(&NSString::from_str(&said)));
        let changed = self.ivars().wiring.borrow_mut().take(&scene.hits, clicks);
        if changed {
            let old = self.ivars().buttons.take();
            // SAFETY: `clicked:` is a method of this object taking the button, and this object lives as long
            // as the window that holds the canvas.
            let buttons = unsafe { place_buttons(canvas, &scene.hits, self, sel!(clicked:), old) };
            self.ivars().buttons.replace(buttons);
        }
        canvas.show(scene);
    }

    fn redraw_card(&self, state: &SetupState) {
        let made = self.made();
        let height = self.card_frame().size.height;
        let system = SystemLook::this_mac();
        let way = self.ivars().way.borrow().clone();
        let Drawn { scene, clicks } = guide_card::draw(state, &way, &SystemType, system, height);
        let said = scene.texts().join(". ");
        let canvas = &made.card_canvas;
        canvas.setAccessibilityLabel(Some(&NSString::from_str(&said)));
        self.ivars().card_words.replace(said);
        let changed = self
            .ivars()
            .card_wiring
            .borrow_mut()
            .take(&scene.hits, clicks);
        if changed {
            let old = self.ivars().card_buttons.take();
            // SAFETY: `cardClicked:` is a method of this object taking the button, and this object lives as
            // long as the panel that holds the canvas.
            let buttons =
                unsafe { place_buttons(canvas, &scene.hits, self, sel!(cardClicked:), old) };
            self.ivars().card_buttons.replace(buttons);
        }
        canvas.show(scene);
    }

    /// Where the card is, or where it will go: at the right of the screen the window is on.
    fn card_frame(&self) -> NSRect {
        let made = self.made();
        if made.panel.isVisible() {
            return made.panel.frame();
        }
        let screen = made
            .window
            .screen()
            .filter(|_| made.window.isVisible())
            .or_else(|| NSScreen::mainScreen(self.mtm()));
        let visible = screen.map_or_else(
            || NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, guide_card::HEIGHT)),
            |screen| screen.visibleFrame(),
        );
        guide_card::place(visible)
    }

    /// Puts the right shape on the screen and takes the other away.
    fn show(&self, card: bool) {
        let ivars = self.ivars();
        let made = self.made();
        if card {
            if !made.panel.isVisible() {
                made.panel.setFrame_display(self.card_frame(), true);
            }
            // Never made key and the app never activated: what is typed stays where it was.
            made.panel.orderFrontRegardless();
            made.window.orderOut(None);
            made.canvas.clear();
        } else {
            made.panel.orderOut(None);
            made.card_canvas.clear();
            if !made.window.isVisible() && !ivars.placed.replace(true) {
                made.window.center();
            }
            if !ivars.stay_behind.get() {
                bring_forward(&NSApplication::sharedApplication(self.mtm()));
                made.window.makeKeyAndOrderFront(None);
            }
            made.window.orderFrontRegardless();
        }
        ivars.on_card.set(card);
    }

    fn start_clock(&self) {
        let ivars = self.ivars();
        if ivars.clock.borrow().is_some() || ivars.no_clock.get() {
            return;
        }
        // SAFETY: `tick:` is a method of this object taking the timer. The timer keeps the object alive until it
        // is stopped, which `stop_clock` does when the window closes.
        let timer = unsafe {
            NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                1.0,
                self,
                sel!(tick:),
                None,
                true,
            )
        };
        timer.setTolerance(0.1);
        // SAFETY: an immutable string exported by Foundation. The common modes so that it ticks while the card
        // is dragged.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        ivars.clock.replace(Some(timer));
    }

    fn stop_clock(&self) {
        if let Some(timer) = self.ivars().clock.take() {
            timer.invalidate();
        }
    }

    /// Takes both shapes off the screen and stops the clock.
    fn put_away(&self) {
        let ivars = self.ivars();
        self.stop_clock();
        ivars.open.set(false);
        ivars.on_card.set(false);
        ivars.placed.set(false);
        if let Some(made) = self.existing() {
            let was = ivars.closing.replace(true);
            made.panel.orderOut(None);
            made.window.close();
            ivars.closing.set(was);
            // What is not on the screen keeps no picture.
            made.canvas.clear();
            made.card_canvas.clear();
        }
    }

    /// Puts both shapes away and lets them go, with their pictures and buttons. Never from inside a message of
    /// either, where macOS is still using them.
    fn let_go(&self) {
        self.put_away();
        let ivars = self.ivars();
        let Some(made) = ivars.made.take() else {
            return;
        };
        made.window.setDelegate(None);
        ivars.wiring.take();
        ivars.buttons.take();
        ivars.card_wiring.take();
        ivars.card_buttons.take();
        ivars.card_words.take();
        ivars.state.take();
    }
}

/// [`SetupWindow`] on a Mac. Main thread only.
pub struct MacSetupWindow {
    controller: Retained<Controller>,
    mtm: MainThreadMarker,
}

impl MacSetupWindow {
    pub fn new(mtm: MainThreadMarker, events: EventSender) -> MacSetupWindow {
        let controller = Controller::new(
            mtm,
            Target {
                events,
                made: RefCell::new(None),
                wiring: RefCell::default(),
                buttons: RefCell::new(Vec::new()),
                card_wiring: RefCell::default(),
                card_buttons: RefCell::new(Vec::new()),
                card_words: RefCell::default(),
                others: RefCell::new(Vec::new()),
                list_page: Cell::new(0),
                open: Cell::new(false),
                on_card: Cell::new(false),
                placed: Cell::new(false),
                closing: Cell::new(false),
                clock: RefCell::new(None),
                no_clock: Cell::new(false),
                stay_behind: Cell::new(false),
                front: RefCell::new(None),
                state: RefCell::new(None),
                way: RefCell::default(),
            },
        );
        MacSetupWindow { controller, mtm }
    }

    /// What stands in the way of talking. It is drawn with the state that is given next.
    pub fn set_in_the_way(&self, way: &InTheWay) {
        self.controller.ivars().way.replace(way.clone());
    }

    fn set(&self, state: &SetupState) {
        self.controller.ivars().state.replace(Some(state.clone()));
        self.controller.redraw();
    }
}

/// What a check asks about the card's window.
#[derive(Debug)]
pub struct CardWindow {
    /// The window level: above the ordinary windows of every app.
    pub level: isize,
    /// Left, bottom, width and height, and the same of the screen it is on.
    pub frame: [f64; 4],
    pub screen: [f64; 4],
    /// Whether it is the window typed into.
    pub key: bool,
    /// Whether it can be dragged by its background.
    pub drags: bool,
    /// Everything written on it.
    pub words: String,
}

/// How a check spoils the card, to see that it would notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spoil {
    /// An ordinary window's level.
    Level,
    /// Opened in the middle of the screen.
    Middle,
    /// The clock is never started.
    Clock,
    /// Painted by views of its own, as it was first built.
    InPlace,
}

fn parts(frame: NSRect) -> [f64; 4] {
    [
        frame.origin.x,
        frame.origin.y,
        frame.size.width,
        frame.size.height,
    ]
}

impl MacSetupWindow {
    /// For the checks: lays `state` out without showing the window, and clicks the button whose label starts
    /// with `label` as the mouse would. False: there is none. The list of other keys is not opened.
    pub fn click_unseen(&mut self, state: &SetupState, label: &str) -> bool {
        self.set(state);
        let ivars = self.controller.ivars();
        let button = if state.card {
            let found = ivars
                .card_wiring
                .borrow()
                .find(|words, _| words.starts_with(label));
            found.and_then(|i| ivars.card_buttons.borrow().get(i).cloned())
        } else {
            let found = ivars
                .wiring
                .borrow()
                .find(|words, click| words.starts_with(label) && *click != Click::ChooseKey);
            found.and_then(|i| ivars.buttons.borrow().get(i).cloned())
        };
        let Some(button) = button else {
            return false;
        };
        // SAFETY: the button's target and action were set for it, and there is no sender to be wrong.
        unsafe { button.performClick(None) };
        true
    }

    /// For the checks: lays `state` out in the window without asking to be in front, has the window's own idea of
    /// the order the Tab key takes worked out, and gives the labels in that order.
    pub fn tab_order(&mut self) -> Vec<String> {
        let made = self.controller.made();
        let (window, canvas): (&NSWindow, &NSView) = if self.controller.ivars().on_card.get() {
            (&made.panel, &made.card_canvas)
        } else {
            (&made.window, &made.canvas)
        };
        window.recalculateKeyViewLoop();
        // SAFETY: the views of the loop are subviews of the window's content view, which outlives this call.
        let mut next = unsafe { canvas.nextKeyView() };
        let mut seen: Vec<Retained<NSView>> = Vec::new();
        let mut labels = Vec::new();
        while let Some(view) = next {
            if seen.len() > 40 || seen.contains(&view) || *view == *canvas {
                break;
            }
            if let Some(button) = view.downcast_ref::<NSButton>() {
                let label = button.accessibilityLabel().map(|l| l.to_string());
                labels.push(label.unwrap_or_default());
            }
            // SAFETY: as above.
            next = unsafe { view.nextKeyView() };
            seen.push(view);
        }
        labels
    }

    /// For the checks: a press and release of the mouse on the card's button whose label starts with `label`,
    /// handed to the card's window as macOS would. False: there is none.
    pub fn click_card_by_mouse(&mut self, label: &str) -> bool {
        let ivars = self.controller.ivars();
        let found = ivars
            .card_wiring
            .borrow()
            .find(|words, _| words.starts_with(label));
        let Some(button) = found.and_then(|i| ivars.card_buttons.borrow().get(i).cloned()) else {
            return false;
        };
        let frame = button.frame();
        let middle = NSPoint::new(
            frame.origin.x + frame.size.width / 2.0,
            frame.origin.y + frame.size.height / 2.0,
        );
        let Some(made) = self.controller.existing() else {
            return false;
        };
        let at = made.card_canvas.convertPoint_toView(middle, None);
        let event = |kind| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind,
                at,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                made.panel.windowNumber(),
                None,
                0,
                1,
                1.0,
            )
        };
        let (Some(down), Some(up)) = (
            event(NSEventType::LeftMouseDown),
            event(NSEventType::LeftMouseUp),
        ) else {
            return false;
        };
        // The button waits for the release, so it has to be queued before the press is handed over.
        NSApplication::sharedApplication(self.mtm).postEvent_atStart(&up, false);
        made.panel.sendEvent(&down);
        true
    }

    /// For the checks: the card's window while it is on the screen.
    pub fn card_window(&self) -> Option<CardWindow> {
        let ivars = self.controller.ivars();
        let made = self.controller.existing()?;
        let panel = &made.panel;
        if !panel.isVisible() {
            return None;
        }
        Some(CardWindow {
            level: panel.level(),
            frame: parts(panel.frame()),
            screen: panel
                .screen()
                .map_or([0.0; 4], |screen| parts(screen.visibleFrame())),
            key: panel.isKeyWindow(),
            drags: panel.isMovableByWindowBackground() && made.card_canvas.mouseDownCanMoveWindow(),
            words: ivars.card_words.borrow().clone(),
        })
    }

    /// For the checks: makes the card wrong in one way, from now on.
    pub fn spoil(&mut self, spoil: Spoil) {
        match spoil {
            Spoil::Level => self.controller.made().panel.setLevel(NSNormalWindowLevel),
            Spoil::Middle => self.controller.made().panel.center(),
            Spoil::Clock => self.controller.ivars().no_clock.set(true),
            Spoil::InPlace => {
                let made = self.controller.made();
                made.canvas.draw_in_place();
                made.card_canvas.draw_in_place();
            }
        }
    }

    /// For the checks: does now what macOS would do at the end of this turn of the event loop, painting and handing
    /// the pictures over, so that it can be timed.
    pub fn settle(&self) {
        if let Some(made) = self.controller.existing() {
            made.window.displayIfNeeded();
            made.panel.displayIfNeeded();
        }
        // SAFETY: `+flush` of CATransaction, which AppKit's own classes use, takes and returns nothing.
        let () = unsafe { msg_send![objc2::class!(CATransaction), flush] };
    }

    /// For the checks: lays `state` out without showing anything, and holds what its layer would give the screen
    /// against the picture of `against`, painted afresh. Gives how many pixels differ by more than a shade, and
    /// how many there are.
    pub fn held_against(
        &mut self,
        state: &SetupState,
        against: &SetupState,
    ) -> Result<(usize, usize), String> {
        self.set(state);
        let made = self.controller.made();
        let surface = if state.card {
            &made.card_canvas
        } else {
            &made.canvas
        };
        let held = surface.ivars().picture.held().ok_or("nothing is held")?;
        let held = picture::bytes_of(&held)?;
        let scale = surface
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        let way = self.controller.ivars().way.borrow().clone();
        let page = if against.card {
            let height = self.controller.card_frame().size.height;
            guide_card::draw(against, &way, &SystemType, SystemLook::this_mac(), height).scene
        } else {
            scene(against, &way, &SystemType, Look::this_mac(false, 0)).scene
        };
        let painted = picture::painted(self.mtm, page, scale)?;
        let painted = picture::bytes_of(&painted)?;
        if held.len() != painted.len() {
            return Err(format!(
                "{} pixels are held, {} were painted",
                held.len() / 4,
                painted.len() / 4
            ));
        }
        let differ = held
            .as_chunks::<4>()
            .0
            .iter()
            .zip(painted.as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 24))
            .count();
        Ok((differ, held.len() / 4))
    }

    /// For the checks: from now on the window is put up without asking to be in front, so that the keyboard stays
    /// where it is while it is looked at.
    pub fn stay_behind(&mut self) {
        self.controller.ivars().stay_behind.set(true);
    }

    /// Whether the window is on the screen, in either shape.
    pub fn is_shown(&self) -> bool {
        self.controller.is_shown()
    }

    /// `then` runs each time the window becomes the one typed into, say when the user comes back to it from System
    /// Settings, which tells no program that something was allowed there. `then` must only leave a message: it can
    /// run while [`SetupWindow::open`] is still on the stack.
    pub fn on_front(&self, then: impl Fn() + 'static) {
        self.controller.ivars().front.replace(Some(Rc::new(then)));
    }
}

impl SetupWindow for MacSetupWindow {
    fn open(&mut self, state: &SetupState) {
        self.set(state);
        self.controller.ivars().open.set(true);
        self.controller.show(state.card);
        self.controller.start_clock();
    }

    fn update(&mut self, state: &SetupState) {
        let ivars = self.controller.ivars();
        if !ivars.open.get() {
            return;
        }
        self.set(state);
        if state.card != ivars.on_card.get() {
            self.controller.show(state.card);
        }
    }

    fn close(&mut self) {
        self.controller.let_go();
    }

    fn is_front(&self) -> bool {
        self.controller
            .existing()
            .is_some_and(|made| made.window.isKeyWindow())
            && NSApplication::sharedApplication(self.mtm).isActive()
    }
}

impl Drop for MacSetupWindow {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac::draw::SystemType;
    use crate::mac::scene::{Item, Measure, Ruler};

    const LOOK: Look = Look {
        per_app: true,
        dots: false,
        list_page: 0,
    };
    const BEFORE: Look = Look {
        per_app: false,
        ..LOOK
    };

    fn card_for(lang: Lang, name: &str, letter: &str, ticked: bool) -> LanguageChoice {
        LanguageChoice {
            lang,
            name: name.to_owned(),
            letter: letter.to_owned(),
            bytes: 33_200_000,
            ticked,
            ready: false,
        }
    }

    fn state() -> SetupState {
        SetupState {
            step: SetupStep::Languages,
            languages: vec![
                card_for(Lang::ENGLISH, "English", "A", true),
                card_for(Lang::TELUGU, "తెలుగు", "అ", true),
                card_for(Lang::HINDI, "हिन्दी", "अ", false),
            ],
            helper_bytes: 6_000_000,
            download_bytes: 110_400_000,
            download: SetupDownload::NotStarted,
            hotkey: "Alt+Shift+Space".parse().expect("a hotkey"),
            other_hotkeys: vec!["RightOption".parse().expect("a hotkey")],
            hotkey_error: None,
            microphone: Access::NotAsked,
            paste: Access::NotAsked,
            paste_apps: Vec::new(),
            read_clipboard: Access::NotAsked,
            restore_clipboard: true,
            practice: None,
            steps: Vec::new(),
            card: false,
            adding: false,
            listed_apps: Vec::new(),
            login: None,
            misplaced: false,
            missed_app: None,
            key_felt: false,
        }
    }

    fn shown(state: &SetupState) -> Drawn<Click> {
        scene(state, &InTheWay::default(), &Ruler, LOOK)
    }

    fn says(scene: &Scene, words: &str) -> bool {
        scene.texts().iter().any(|t| t == words)
    }

    /// The card as a system of this version draws it, `height` tall.
    fn card(
        state: &SetupState,
        measure: &dyn Measure,
        version: (u32, u32, u32),
        height: f64,
    ) -> Drawn<SetupEvent> {
        guide_card::draw(
            state,
            &InTheWay::default(),
            measure,
            system_of(version),
            height,
        )
    }

    /// The card on macOS 27.3 and a screen with room for it.
    fn beside(state: &SetupState) -> Drawn<SetupEvent> {
        card(state, &SystemType, (27, 3, 0), guide_card::HEIGHT)
    }

    fn pressed(scene: &Drawn<SetupEvent>, label: &str) -> Option<SetupEvent> {
        scene
            .hits
            .iter()
            .zip(&scene.clicks)
            .find(|(h, _)| h.label == label)
            .map(|(_, event)| *event)
    }

    /// The pasting step, which is reached once Dhvani can hear.
    fn pasting_with(edit: impl FnOnce(&mut SetupState)) -> SetupState {
        let mut state = SetupState {
            step: SetupStep::Pasting,
            card: true,
            microphone: Access::Allowed,
            ..state()
        };
        edit(&mut state);
        state
    }

    fn names(apps: &[&str]) -> Vec<String> {
        apps.iter().map(|&app| app.to_owned()).collect()
    }

    /// Every footer of the card, the first time and to add an app, with names as long as they come.
    fn every_card() -> Vec<SetupState> {
        let long = names(&["A Rather Long Application Name Indeed"; 9]);
        /// What macOS says, the apps it names, those a paste arrived in, and the one a paste missed.
        type Answer<'a> = (Access, Vec<String>, Vec<String>, Option<&'a str>);
        let answers: [Answer<'_>; 8] = [
            (Access::NotAsked, Vec::new(), Vec::new(), None),
            (Access::NotAsked, long.clone(), Vec::new(), None),
            (Access::Allowed, long.clone(), Vec::new(), None),
            (Access::Allowed, Vec::new(), Vec::new(), None),
            (Access::Allowed, Vec::new(), long.clone(), None),
            (
                Access::Allowed,
                long.clone(),
                Vec::new(),
                Some("A Rather Long Application Name"),
            ),
            (
                Access::NotAsked,
                Vec::new(),
                Vec::new(),
                Some("A Rather Long Application Name"),
            ),
            (Access::Allowed, long.clone(), long.clone(), None),
        ];
        let mut cards = Vec::new();
        for (paste, listed, pasted, missed) in answers {
            for adding in [false, true] {
                for hotkey_error in [None, Some(HotkeyError::Failed("no".into()))] {
                    cards.push(pasting_with(|s| {
                        s.paste = paste;
                        s.listed_apps.clone_from(&listed);
                        s.paste_apps.clone_from(&pasted);
                        s.missed_app = missed.map(str::to_owned);
                        s.adding = adding;
                        s.hotkey = "Ctrl+Alt+Shift+Meta+Space".parse().expect("a hotkey");
                        s.hotkey_error = hotkey_error.clone();
                    }));
                }
            }
        }
        cards
    }

    fn click(scene: &Drawn<Click>, label_starts: &str) -> Option<Click> {
        scene
            .hits
            .iter()
            .zip(&scene.clicks)
            .find(|(h, _)| h.label.starts_with(label_starts))
            .map(|(_, click)| *click)
    }

    fn every_view() -> Vec<SetupState> {
        let mut views = vec![state()];
        let running = SetupDownload::Running {
            done: 90_700_000,
            total: 110_000_000,
            ready: vec![Lang::ENGLISH, Lang::TELUGU],
            next: Some(Lang::HINDI),
        };
        views.push(SetupState {
            download: running,
            ..state()
        });
        views.push(SetupState {
            download: SetupDownload::Stopped {
                done: 1,
                total: 2,
                error: DownloadError::Network("offline".into()),
            },
            ..state()
        });
        views.push(SetupState {
            misplaced: true,
            ..state()
        });
        views.push(SetupState {
            languages: vec![card_for(Lang::ENGLISH, "English", "A", true); 40],
            ..state()
        });
        let four = vec![
            SetupStep::Languages,
            SetupStep::Microphone,
            SetupStep::FirstWords,
            SetupStep::Pasting,
        ];
        let button: KeySpec = "RightOption".parse().expect("a key");
        let mut at = |step: SetupStep, edit: &dyn Fn(&mut SetupState)| {
            let mut view = SetupState {
                step,
                steps: four.clone(),
                login: Some(false),
                ..state()
            };
            edit(&mut view);
            views.push(view);
        };
        for microphone in [Access::NotAsked, Access::Allowed, Access::Denied] {
            at(SetupStep::Microphone, &|s| s.microphone = microphone);
        }
        // The one key alone: never felt and felt, with the longest words that can stand under it, and each of the
        // two buttons that has a line of its own. The step that had its own page draws the same.
        let long: KeySpec = "Ctrl+Alt+Shift+Meta+F24".parse().expect("a hotkey");
        for key in [button, fn_key(), "RightControl".parse().expect("a key")] {
            for felt in [false, true] {
                at(SetupStep::FirstWords, &|s| {
                    s.hotkey = key;
                    s.key_felt = felt;
                    s.microphone = Access::Allowed;
                    s.practice = Some(Spoken::new("word ".repeat(200)));
                    s.hotkey_error = Some(HotkeyError::Taken(long));
                });
                at(SetupStep::FirstWords, &|s| {
                    s.hotkey = key;
                    s.key_felt = felt;
                    s.microphone = Access::Allowed;
                });
            }
        }
        for error in [
            HotkeyError::Unsupported(button),
            HotkeyError::Failed("why".into()),
        ] {
            at(SetupStep::FirstWords, &|s| {
                s.hotkey = button;
                s.microphone = Access::Allowed;
                s.hotkey_error = Some(error.clone());
            });
        }
        at(SetupStep::FirstWords, &|_| {});
        at(SetupStep::FirstWords, &|s| {
            s.hotkey_error = Some(HotkeyError::Failed(String::new()));
            s.practice = Some(Spoken::new("word ".repeat(200)));
        });
        at(SetupStep::FirstWords, &|s| s.hotkey = button);
        at(SetupStep::FirstWords, &|s| s.microphone = Access::Denied);
        at(SetupStep::Pasting, &|_| {});
        at(SetupStep::Pasting, &|s| {
            s.paste = Access::Allowed;
        });
        at(SetupStep::Pasting, &|s| {
            s.listed_apps = names(&["Mail", "Notes", "Safari", "Slack"]);
        });
        at(SetupStep::Pasting, &|s| {
            s.missed_app = Some("A Rather Long Application Name".into());
        });
        for read in [Access::NotAsked, Access::Allowed, Access::Denied] {
            for restore in [false, true] {
                at(SetupStep::Clipboard, &|s| {
                    s.read_clipboard = read;
                    s.restore_clipboard = restore;
                });
            }
        }
        for (microphone, login) in [
            (Access::Allowed, Some(false)),
            (Access::Allowed, None),
            (Access::Denied, Some(true)),
            (Access::NotAsked, Some(false)),
        ] {
            at(SetupStep::Ready, &|s| {
                s.microphone = microphone;
                s.login = login;
                s.paste = Access::Allowed;
                s.listed_apps = names(&["Mail", "Notes"]);
            });
        }
        at(SetupStep::Ready, &|s| {
            s.microphone = Access::Allowed;
            s.hotkey = button;
            s.paste = Access::Allowed;
            s.paste_apps = names(&["Mail", "Notes"]);
        });
        at(SetupStep::Ready, &|s| {
            s.microphone = Access::Allowed;
            s.hotkey = button;
            s.hotkey_error = Some(HotkeyError::Unsupported(button));
            s.misplaced = true;
        });
        // The longest words about a key: one refused beside keys that stay, on each page that says it.
        for step in [SetupStep::FirstWords, SetupStep::Ready] {
            at(step, &|s| {
                s.microphone = Access::Allowed;
                s.paste = Access::Allowed;
                s.paste_apps = names(&["A Rather Long Application Name Indeed"; 3]);
                s.hotkey = "Ctrl+Alt+Shift+Meta+Space".parse().expect("a hotkey");
                s.hotkey_error = Some(HotkeyError::Taken(long));
                s.misplaced = true;
            });
        }
        at(SetupStep::Ready, &|s| {
            s.microphone = Access::Allowed;
            s.paste = Access::Allowed;
            s.paste_apps = names(&["A Rather Long Application Name Indeed"; 3]);
            s.hotkey = button;
            s.misplaced = true;
        });
        views
    }

    const LID: &str = "The lid is shut, so this Mac\u{2019}s own microphone is off.";

    fn language(words: &str, writes: bool, button: Option<SetupEvent>) -> LanguageTrouble {
        LanguageTrouble {
            words: words.to_owned(),
            button: button.map(|event| ("Try Again".to_owned(), event)),
            writes,
            still: writes.then(|| "You can still talk: hold Ctrl+Alt+Shift+Meta+Space.".to_owned()),
        }
    }

    /// Everything that can stand in the way, with the longest words for it.
    fn every_way() -> Vec<InTheWay> {
        let stopped = language(
            "Telugu: The download stopped at 100 of 110 MB. It carries on from there.",
            false,
            Some(SetupEvent::RetryDownload),
        );
        let partial = language(
            "Hindi needs downloading again.",
            true,
            Some(SetupEvent::RetryDownload),
        );
        let loading = language("Getting ready\u{2026}", false, None);
        let microphone = |language| InTheWay {
            microphone: Some(LID.to_owned()),
            language,
        };
        let languages = |language| InTheWay {
            microphone: None,
            language: Some(language),
        };
        vec![
            microphone(None),
            microphone(Some(stopped.clone())),
            microphone(Some(partial.clone())),
            languages(stopped),
            languages(partial),
            languages(loading),
        ]
    }

    /// The pages that say what is in the way, at their fullest.
    fn pages_that_say_it() -> Vec<SetupState> {
        let mut pages = Vec::new();
        for step in [
            SetupStep::Microphone,
            SetupStep::FirstWords,
            SetupStep::Pasting,
            SetupStep::Ready,
        ] {
            let allowed = SetupState {
                step,
                microphone: Access::Allowed,
                paste: Access::Allowed,
                paste_apps: names(&["A Rather Long Application Name Indeed"; 3]),
                login: Some(false),
                ..state()
            };
            pages.push(allowed.clone());
            pages.push(SetupState {
                hotkey: "Ctrl+Alt+Shift+Meta+Space".parse().expect("a hotkey"),
                hotkey_error: Some(HotkeyError::Taken(
                    "Ctrl+Alt+Shift+Meta+F24".parse().expect("a hotkey"),
                )),
                practice: Some(Spoken::new("word ".repeat(200))),
                misplaced: true,
                ..allowed.clone()
            });
            // One button, never felt, with all that is said under it.
            for key in [one_button_key(), fn_key()] {
                pages.push(SetupState {
                    hotkey: key,
                    practice: Some(Spoken::new("word ".repeat(200))),
                    misplaced: true,
                    ..allowed.clone()
                });
            }
            pages.push(SetupState {
                microphone: Access::NotAsked,
                ..allowed
            });
        }
        pages
    }

    #[test]
    fn what_is_in_the_way_fits_and_lies_on_nothing() {
        let window = rect(0.0, 0.0, WIDTH, HEIGHT);
        for state in pages_that_say_it() {
            for way in every_way() {
                for look in [LOOK, BEFORE] {
                    let scene = scene(&state, &way, &SystemType, look);
                    for (at, text) in words_of(&scene) {
                        assert!(window.holds(at), "{text} sticks out");
                    }
                    for hit in &scene.hits {
                        assert!(window.holds(hit.rect), "{} sticks out", hit.label);
                    }
                    assert_nothing_lies_on_anything(&scene);
                }
            }
        }
        for state in every_card() {
            for way in every_way() {
                for measure in [&Ruler as &dyn Measure, &SystemType] {
                    let look = system_of((27, 3, 0));
                    let drawn = guide_card::draw(&state, &way, measure, look, guide_card::HEIGHT);
                    assert_nothing_lies_on_anything(&drawn);
                }
            }
        }
    }

    #[test]
    fn a_microphone_or_a_language_in_the_way_is_said_and_never_keeps_anybody_here() {
        let ready = SetupState {
            step: SetupStep::Ready,
            microphone: Access::Allowed,
            paste: Access::Allowed,
            paste_apps: names(&["Notes"]),
            ..state()
        };
        let done = Some(Click::Say(SetupEvent::Done));
        let again = Some(Click::Say(SetupEvent::RetryDownload));
        for (way, title) in every_way().into_iter().zip([
            "Not ready yet: Dhvani cannot hear you",
            "Not ready yet: Dhvani cannot hear you",
            "Not ready yet: Dhvani cannot hear you",
            "Not ready yet: Dhvani cannot write what you say",
            "Not everything is ready",
            "Not ready yet",
        ]) {
            let scene = scene(&ready, &way, &SystemType, LOOK);
            let texts = scene.texts();
            assert!(says(&scene, title), "{title}: {texts:?}");
            assert!(!says(&scene, "You are ready") && !says(&scene, "All steps done"));
            assert!(!texts.iter().any(|t| t.contains("speak, and let go")));
            if let Some(why) = &way.microphone {
                assert!(says(&scene, why), "{texts:?}");
            }
            if let Some(trouble) = &way.language {
                assert!(says(&scene, &trouble.words), "{texts:?}");
                if trouble.button.is_some() {
                    assert_eq!(click(&scene, "Try Again"), again, "{texts:?}");
                }
            }
            // "Done" ends the setup whatever of these it is.
            assert_eq!(click(&scene, "Done"), done, "{texts:?}");
            assert_eq!(click(&scene, "Not now"), None);
        }
        // A permission that is missing still has its own way on, and leaves the setup unfinished.
        let refused = SetupState {
            microphone: Access::NotAsked,
            ..ready
        };
        let scene = scene(&refused, &every_way()[0], &SystemType, LOOK);
        assert!(says(&scene, LID), "{:?}", scene.texts());
        assert_eq!(
            click(&scene, "Not now"),
            Some(Click::Say(SetupEvent::Later))
        );
        assert_eq!(click(&scene, "Done"), None);
    }

    #[test]
    fn nobody_is_asked_to_speak_over_what_is_in_the_way() {
        let at = |step, card, way: &InTheWay| {
            let state = SetupState {
                step,
                card,
                microphone: Access::Allowed,
                paste: Access::Allowed,
                ..state()
            };
            page_texts(&state, way)
        };
        let has = |texts: &[String], part: &str| texts.iter().any(|t| t.contains(part));
        for way in every_way() {
            let heard = way.microphone.is_none() && way.language.as_ref().is_some_and(|l| l.writes);
            let first = at(SetupStep::FirstWords, false, &way);
            assert_eq!(has(&first, "Try: "), heard, "{first:?}");
            assert_eq!(has(&first, "speak, let go"), heard, "{first:?}");
            let card = at(SetupStep::Pasting, true, &way);
            assert_eq!(has(&card, "say a word"), heard, "{card:?}");
            let microphone = at(SetupStep::Microphone, false, &way);
            assert_eq!(
                has(&microphone, "Dhvani can hear you."),
                way.microphone.is_none(),
                "{microphone:?}"
            );
        }
        let well = InTheWay::default();
        assert!(has(&at(SetupStep::FirstWords, false, &well), "Try: "));
        assert!(has(&at(SetupStep::Pasting, true, &well), "say a word"));
    }

    #[test]
    fn everything_stays_inside_the_window() {
        let window = rect(0.0, 0.0, WIDTH, HEIGHT);
        for state in every_view() {
            for look in [LOOK, BEFORE] {
                for measure in [&Ruler as &dyn Measure, &SystemType] {
                    let scene = scene(&state, &InTheWay::default(), measure, look);
                    for item in &scene.items {
                        if let Item::Text { rect, text, .. } = item {
                            assert!(window.holds(*rect), "{text} sticks out");
                            assert!(rect.x >= X - 1.0, "{text} runs into the tree");
                        }
                    }
                    for hit in &scene.hits {
                        assert!(window.holds(hit.rect), "{} sticks out", hit.label);
                        assert!(!hit.label.is_empty());
                    }
                    assert_eq!(scene.hits.len(), scene.clicks.len());
                }
            }
        }
    }

    #[test]
    fn nothing_in_the_window_lies_on_anything() {
        for state in every_view() {
            for look in [LOOK, BEFORE] {
                assert_nothing_lies_on_anything(&scene(
                    &state,
                    &InTheWay::default(),
                    &SystemType,
                    look,
                ));
            }
        }
    }

    #[test]
    fn the_second_step_has_room_for_the_warning_about_shared_keys() {
        let views = every_view()
            .into_iter()
            .filter(|s| s.step == SetupStep::FirstWords && s.microphone != Access::Denied);
        for state in views {
            let scene = shown(&state);
            let shared = state.hotkey_error.is_none() && matches!(state.hotkey, KeySpec::Chord(_));
            assert_eq!(says(&scene, SHARED_KEYS), shared);
            assert_nothing_lies_on_anything(&scene);
        }
    }

    /// Every piece of text and where it is.
    fn words_of(scene: &Scene) -> Vec<(Rect, String)> {
        scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text { rect, text, .. } => Some((*rect, text.clone())),
                Item::Line { rect, parts, .. } => {
                    Some((*rect, parts.iter().map(|p| p.0.as_str()).collect()))
                }
                _ => None,
            })
            .collect()
    }

    fn assert_nothing_lies_on_anything(scene: &Scene) {
        let apart = |a: &Rect, b: &Rect| {
            a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
        };
        let texts = words_of(scene);
        for (i, (a, one)) in texts.iter().enumerate() {
            for (b, other) in &texts[i + 1..] {
                assert!(apart(a, b), "{one} runs into {other}");
            }
        }
        for (i, one) in scene.hits.iter().enumerate() {
            for other in &scene.hits[i + 1..] {
                let (a, b) = (&one.rect, &other.rect);
                assert!(apart(a, b), "{} lies on {}", one.label, other.label);
            }
        }
    }

    #[test]
    fn the_card_fits_and_nothing_on_it_lies_on_anything() {
        let window = rect(0.0, 0.0, guide_card::WIDTH, guide_card::HEIGHT);
        for state in every_card() {
            for version in [(27, 3, 0), (27, 0, 0), (13, 6, 0)] {
                for measure in [&Ruler as &dyn Measure, &SystemType] {
                    let scene = card(&state, measure, version, guide_card::HEIGHT);
                    for (at, text) in words_of(&scene) {
                        assert!(window.holds(at), "{text} sticks out");
                    }
                    for hit in &scene.hits {
                        assert!(window.holds(hit.rect), "{} sticks out", hit.label);
                        assert!(!hit.label.is_empty());
                    }
                    assert_nothing_lies_on_anything(&scene);
                    // The steps end above the foot of the card: its rule is crossed by no words.
                    let rule = scene
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            Item::Panel { rect, .. } if rect.h == 1.0 => Some(rect.y),
                            _ => None,
                        })
                        .next_back()
                        .expect("a rule above the foot");
                    for (at, text) in words_of(&scene) {
                        assert!(
                            at.y + at.h <= rule || at.y >= rule,
                            "{text} crosses the foot"
                        );
                    }
                }
                // On a screen with less room the drawings go, and the words still fit.
                for height in [650.0, 560.0] {
                    for measure in [&Ruler as &dyn Measure, &SystemType] {
                        let short = card(&state, measure, version, height);
                        assert_nothing_lies_on_anything(&short);
                        for hit in &short.hits {
                            assert!(hit.rect.y + hit.rect.h <= height, "{}", hit.label);
                            assert!(!hit.label.is_empty());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_sentence_to_try_is_in_a_language_that_was_chosen() {
        let card = |lang, ticked| card_for(lang, "name", "a", ticked);
        let with = |languages: Vec<LanguageChoice>| {
            shown(&SetupState {
                step: SetupStep::FirstWords,
                // Nothing is asked to be said before Dhvani may hear.
                microphone: Access::Allowed,
                languages,
                ..state()
            })
        };
        let english = card(Lang::ENGLISH, true);
        let telugu = card(Lang::TELUGU, true);
        let hindi = card(Lang::HINDI, true);
        let tamil = card(Lang::new("ta").expect("a code"), true);
        let not = |lang| card(lang, false);
        let ready = |it: &LanguageChoice| LanguageChoice {
            ready: true,
            ..it.clone()
        };

        for (languages, sentence, several) in [
            (
                vec![english.clone(), not(Lang::TELUGU), not(Lang::HINDI)],
                "Try: Let us talk tomorrow.",
                false,
            ),
            (
                vec![not(Lang::ENGLISH), not(Lang::TELUGU), hindi.clone()],
                "Try: कल बात करेंगे।",
                false,
            ),
            (
                vec![english.clone(), telugu.clone(), hindi.clone()],
                "Try: రేపు మాట్లాడదాం.",
                true,
            ),
            (vec![english.clone(), hindi], "Try: कल बात करेंगे।", true),
            // One that is still on its way is passed over.
            (
                vec![ready(&english), telugu],
                "Try: Let us talk tomorrow.",
                true,
            ),
            (vec![tamil], "Try: a short sentence in Tamil.", false),
        ] {
            let scene = with(languages);
            assert!(says(&scene, sentence), "{sentence}: {:?}", scene.texts());
            assert_eq!(says(&scene, PAUSE_TO_CHANGE), several, "{sentence}");
        }
    }

    #[test]
    fn the_connection_is_blamed_only_when_there_was_none() {
        let check = "Check your internet connection. It carries on from where it was.";
        let later = "The download did not work. Try again later.";
        let body = |said: &str| {
            let scene = shown(&SetupState {
                download: SetupDownload::Stopped {
                    done: 1,
                    total: 2,
                    error: DownloadError::Network(said.into()),
                },
                ..state()
            });
            (says(&scene, check), says(&scene, later))
        };
        for said in [
            "the server's name was not found",
            "could not connect",
            "uncategorized error",
            "Network is down (os error 50)",
            "Network is unreachable (os error 51)",
            "No route to host (os error 65)",
            "the connection broke off (network down)",
        ] {
            assert_eq!(body(said), (true, false), "{said}");
        }
        for said in [
            "the server answered 404",
            "the server answered 503",
            "the server did not answer in time",
            "Connection refused (os error 61)",
            "nothing arrived for 30 seconds",
            "the connection broke off (unexpected end of file)",
            "the server stopped at 5 of 9 bytes",
            "the request failed",
        ] {
            assert_eq!(body(said), (false, true), "{said}");
        }
    }

    #[test]
    fn step_one_is_the_designs() {
        let scene = shown(&state());
        assert!(says(&scene, "What do you speak?"));
        assert!(says(&scene, "Download 110 MB"));
        assert!(says(&scene, "33 MB"));
        assert_eq!(
            click(&scene, "English"),
            Some(Click::Say(SetupEvent::Tick(Lang::ENGLISH, false)))
        );
        assert_eq!(
            click(&scene, "Hindi"),
            Some(Click::Say(SetupEvent::Tick(Lang::HINDI, true)))
        );
        assert_eq!(
            click(&scene, "More languages"),
            Some(Click::Say(SetupEvent::MoreLanguages))
        );
    }

    #[test]
    fn nothing_ticked_cannot_be_downloaded() {
        let mut none = state();
        none.languages.iter_mut().for_each(|c| c.ticked = false);
        let scene = shown(&none);
        assert!(says(&scene, "Download"));
        assert_eq!(click(&scene, "Download"), None);
    }

    #[test]
    fn a_long_list_comes_in_pages() {
        let many = SetupState {
            languages: vec![card_for(Lang::ENGLISH, "English", "A", true); 40],
            ..state()
        };
        let first = shown(&many);
        assert!(says(&first, "1 of 3"));
        assert_eq!(click(&first, "More of the list"), Some(Click::Page(1)));
        assert_eq!(click(&first, "Earlier languages"), None);
        let last = scene(
            &many,
            &InTheWay::default(),
            &Ruler,
            Look {
                list_page: 99,
                ..LOOK
            },
        );
        assert!(says(&last, "3 of 3"));
        assert_eq!(click(&last, "More of the list"), None);
    }

    #[test]
    fn start_now_waits_for_something_to_be_ready() {
        let running = |ready: Vec<Lang>| SetupState {
            download: SetupDownload::Running {
                done: 90_700_000,
                total: 110_000_000,
                ready,
                next: Some(Lang::HINDI),
            },
            ..state()
        };
        let some = shown(&running(vec![Lang::ENGLISH, Lang::TELUGU]));
        assert!(says(&some, "English and Telugu are ready. Hindi is next."));
        assert!(says(&some, "90 of 110 MB"));
        assert_eq!(
            click(&some, "Start Now"),
            Some(Click::Say(SetupEvent::StartNow))
        );
        let none = shown(&running(Vec::new()));
        assert_eq!(click(&none, "Start Now"), None);
        assert_eq!(
            click(&none, "Cancel"),
            Some(Click::Say(SetupEvent::CancelDownload))
        );
    }

    #[test]
    fn a_refused_hotkey_is_said_beside_the_choice() {
        let refused = SetupState {
            step: SetupStep::FirstWords,
            hotkey_error: Some(HotkeyError::Taken(
                "Control+Alt+Space".parse().expect("a hotkey"),
            )),
            ..state()
        };
        let scene = shown(&refused);
        let kept = "Another program holds ⌃⌥Space. ⌥⇧Space still works.";
        assert!(says(&scene, kept), "{:?}", scene.texts());
        assert_eq!(click(&scene, "Choose another key"), Some(Click::ChooseKey));
        let shown_key = SetupState {
            hotkey_error: Some(HotkeyError::Taken(refused.hotkey)),
            ..refused.clone()
        };
        assert!(says(&shown(&shown_key), "Another program holds ⌥⇧Space."));
        // A key that failed for no known reason says only that it was not set, and offers no page.
        let needs = words_page(one_button_key(), |s| {
            s.hotkey_error = Some(HotkeyError::Failed("why".into()));
        });
        assert!(
            says(&needs, "That key could not be set."),
            "{:?}",
            needs.texts()
        );
        assert!(!needs.hits.iter().any(|h| h.label.contains("could not")));
    }

    #[test]
    fn a_long_practice_text_shows_its_end() {
        let long: String = (0..100).map(|i| format!("w{i} ")).collect();
        let practice = SetupState {
            step: SetupStep::FirstWords,
            practice: Some(Spoken::new(long)),
            ..state()
        };
        let texts = shown(&practice).texts();
        let said = texts.iter().find(|t| t.contains("w99")).expect("the end");
        assert!(said.starts_with('…') && !said.contains("w0 "), "{said}");
    }

    #[test]
    fn a_refused_microphone_takes_the_steps_place() {
        for (step, title) in [
            (SetupStep::Microphone, "Let it hear you"),
            (SetupStep::FirstWords, "Say your first words"),
        ] {
            let scene = shown(&SetupState {
                step,
                microphone: Access::Denied,
                ..state()
            });
            assert!(says(&scene, "Dhvani cannot hear yet"), "{step:?}");
            assert!(!says(&scene, title), "{step:?}");
            assert_eq!(
                click(&scene, "Open Microphone Settings"),
                Some(Click::Say(SetupEvent::OpenSettings(Permission::Microphone)))
            );
            assert_eq!(
                click(&scene, "Not now"),
                Some(Click::Say(SetupEvent::Later))
            );
        }
    }

    #[test]
    fn the_microphone_is_asked_for_only_by_a_click_and_said_to_work_only_once_allowed() {
        let at = |microphone| {
            shown(&SetupState {
                step: SetupStep::Microphone,
                microphone,
                ..state()
            })
        };
        let asking = at(Access::NotAsked);
        assert_eq!(
            click(&asking, "Allow Microphone"),
            Some(Click::Say(SetupEvent::OpenSettings(Permission::Microphone)))
        );
        assert!(!says(&asking, "Dhvani can hear you."));
        let done = at(Access::Allowed);
        assert!(says(&done, "Dhvani can hear you."));
        assert_eq!(click(&done, "Allow Microphone"), None);
        assert_eq!(
            click(&done, "Continue"),
            Some(Click::Say(SetupEvent::Continue))
        );
    }

    /// The words macOS shows under its question are Dhvani's own, from the app's `Info.plist`.
    #[test]
    fn the_drawn_question_has_the_words_macos_will_show() {
        let plist = include_str!("../../../../assets/mac/Dhvani-Info.plist");
        assert!(plist.contains(MIC_ASK), "{MIC_ASK}");
    }

    #[test]
    fn a_one_button_key_is_ticked_only_once_it_was_felt() {
        let button = |felt: bool| {
            move |s: &mut SetupState| {
                s.hotkey = one_button_key();
                s.key_felt = felt;
            }
        };
        let said = "Dhvani felt Right Option.";
        let try_it = "Press Right Option once to try it.";
        let waiting = last_page(button(false));
        assert!(says(&waiting, try_it) && !says(&waiting, said));
        assert!(!says(&waiting, "All steps done"));
        let felt = last_page(button(true));
        assert!(says(&felt, said) && !says(&felt, try_it));
        assert!(says(&felt, "All steps done"));
        // A press of an earlier key proves nothing of one that cannot be had: that is said first.
        let broken = last_page(|s| {
            button(true)(s);
            s.hotkey_error = Some(HotkeyError::Unsupported(one_button_key()));
        });
        assert!(!says(&broken, said) && says(&broken, "This Mac cannot use Right Option."));
    }

    /// The first words with the key `spec`, the microphone allowed.
    fn words_page(spec: KeySpec, edit: impl FnOnce(&mut SetupState)) -> Drawn<Click> {
        let mut view = SetupState {
            step: SetupStep::FirstWords,
            hotkey: spec,
            microphone: Access::Allowed,
            ..state()
        };
        edit(&mut view);
        shown(&view)
    }

    #[test]
    fn hands_free_names_one_key_or_several_and_a_button_has_its_own_line() {
        let one = "For hands-free, double-tap the same key. Press once to finish.";
        let several = "For hands-free, double-tap the same keys. Press once to finish.";
        let letters = "For letters such as é, use the left Option key.";
        let emoji = "If macOS opens its emoji list, choose another key.";
        for (spec, hands_free, about) in [
            ("RightOption", one, Some(letters)),
            ("Fn", one, Some(emoji)),
            ("RightControl", one, None),
            ("Ctrl+Meta", several, None),
            ("Alt+Shift+Space", several, None),
        ] {
            let page = words_page(spec.parse().expect("a key"), |_| {});
            assert!(says(&page, hands_free), "{spec}: {:?}", page.texts());
            for line in [letters, emoji] {
                assert_eq!(says(&page, line), about == Some(line), "{spec}: {line}");
            }
            let one_key = hands_free == one;
            assert_eq!(
                says(&page, "Hold this key, speak, let go."),
                one_key,
                "{spec}"
            );
            assert_eq!(
                says(&page, "Hold these keys, speak, let go."),
                !one_key,
                "{spec}"
            );
        }
        // Nothing is said of the key while nothing said would be heard.
        let deaf = words_page(one_button_key(), |s| s.microphone = Access::NotAsked);
        for line in [one, letters, NOTHING_HAPPENS] {
            assert!(!says(&deaf, line), "{line}: {:?}", deaf.texts());
        }
    }

    #[test]
    fn a_key_never_felt_has_a_way_out_until_it_is_felt() {
        for spec in ["RightOption", "Fn", "Alt+Shift+Space"] {
            let spec: KeySpec = spec.parse().expect("a key");
            let never = words_page(spec, |_| {});
            assert!(says(&never, NOTHING_HAPPENS), "{:?}", never.texts());
            assert_eq!(click(&never, "Choose another key"), Some(Click::ChooseKey));
            let felt = words_page(spec, |s| s.key_felt = true);
            assert!(!says(&felt, NOTHING_HAPPENS), "{:?}", felt.texts());
            // With no other key to choose there is no button to name.
            let only = words_page(spec, |s| s.other_hotkeys.clear());
            assert!(!says(&only, NOTHING_HAPPENS), "{:?}", only.texts());
        }
    }

    /// The words under the keys end above the footer's buttons, at their fullest.
    #[test]
    fn what_is_said_of_the_key_ends_above_the_footer() {
        let views =
            every_view()
                .into_iter()
                .map(|state| (state, InTheWay::default()))
                .chain(pages_that_say_it().into_iter().flat_map(|state| {
                    every_way().into_iter().map(move |way| (state.clone(), way))
                }));
        // A refused microphone takes the page's place, with buttons of its own.
        let words = views
            .filter(|(s, _)| s.step == SetupStep::FirstWords && s.microphone != Access::Denied);
        for (state, way) in words {
            let scene = scene(&state, &way, &SystemType, LOOK);
            for (at, text) in words_of(&scene) {
                // The buttons' own words are all that may stand lower.
                assert!(
                    at.y + at.h <= FOOT || text == "Continue" || text == "Choose another key",
                    "{text} runs into the foot: {at:?}"
                );
            }
        }
    }

    /// Whatever a page is given, it speaks of no permission for a key: none is asked for.
    #[test]
    fn no_page_speaks_of_a_permission_for_the_key() {
        let mut views = every_view();
        views.extend(every_card());
        views.extend(pages_that_say_it());
        for state in views {
            for error in [
                state.hotkey_error.clone(),
                Some(HotkeyError::Failed("why".into())),
            ] {
                let state = SetupState {
                    hotkey_error: error,
                    ..state.clone()
                };
                let texts = page_texts(&state, &InTheWay::default());
                assert!(
                    !texts.iter().any(|t| {
                        let t = t.to_lowercase();
                        t.contains("input monitoring") || t.contains("that button")
                    }),
                    "{texts:?}"
                );
            }
        }
    }

    #[test]
    fn the_clipboard_page_says_it_will_be_put_back_only_when_it_will() {
        let at = |read, restore| {
            shown(&SetupState {
                step: SetupStep::Clipboard,
                read_clipboard: read,
                restore_clipboard: restore,
                ..state()
            })
        };
        let will = "It will be put back.";
        for restore in [false, true] {
            assert_eq!(
                says(&at(Access::Allowed, restore), will),
                restore,
                "{restore}"
            );
            assert!(!says(&at(Access::NotAsked, restore), will));
            assert!(!says(&at(Access::Denied, restore), will));
            assert_eq!(
                click(&at(Access::NotAsked, restore), "Keep My Copy"),
                Some(Click::Say(SetupEvent::PutBackClipboard(true)))
            );
            assert_eq!(
                click(&at(Access::Denied, restore), "Open Clipboard Settings"),
                Some(Click::Say(SetupEvent::OpenSettings(
                    Permission::ReadClipboard
                )))
            );
        }
        assert_eq!(
            click(&at(Access::Allowed, false), "Keep My Copy"),
            Some(Click::Say(SetupEvent::PutBackClipboard(true)))
        );
        assert_eq!(
            click(&at(Access::NotAsked, true), "Not now"),
            Some(Click::Say(SetupEvent::Later))
        );
    }

    #[test]
    fn the_steps_name_this_systems_settings_page() {
        for (version, page, row) in [
            ((13, 6, 0), "Accessibility", true),
            ((27, 0, 0), "Device Control and Data Access", true),
            ((27, 3, 0), "System & App Protection Override", false),
        ] {
            let scene = card(&pasting_with(|_| {}), &SystemType, version, 738.0);
            assert!(says(&scene, page), "{version:?}: {:?}", scene.texts());
            assert_eq!(says(&scene, "Find Dhvani in the list."), row, "{version:?}");
            assert_eq!(says(&scene, "Press Choose Apps."), !row, "{version:?}");
        }
        // The words for the newest must not be drawn for the one before it, and the other way round.
        let old = card(&pasting_with(|_| {}), &SystemType, (27, 2, 0), 738.0);
        assert!(!says(&old, "System & App Protection Override"));
    }

    #[test]
    fn nobody_is_told_to_choose_dhvani() {
        let banned = "Choose Dhvani";
        for state in every_view().into_iter().chain(every_card()) {
            for version in [(13, 6, 0), (27, 0, 0), (27, 3, 0)] {
                let texts = if state.card {
                    card(&state, &SystemType, version, 738.0).texts()
                } else {
                    let look = Look {
                        per_app: version >= (27, 3, 0),
                        ..LOOK
                    };
                    scene(&state, &InTheWay::default(), &SystemType, look).texts()
                };
                // Before 27.3 a person may really have to choose Dhvani in Applications.
                assert!(
                    !texts.iter().any(|t| t.contains(banned)
                        && !t.contains("choose Dhvani in Applications")),
                    "{version:?}: {texts:?}"
                );
                if version >= (27, 3, 0) {
                    assert!(
                        !texts.iter().any(|t| t.contains("choose Dhvani")),
                        "{texts:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_press_of_the_key_changes_nothing_on_the_pages_people_speak_beside() {
        // A window is painted again only when its drawing changes, and painting can take longer than a frame
        // the first time: not while somebody is speaking.
        let felt = |state: &SetupState| SetupState {
            key_felt: true,
            ..state.clone()
        };
        let mut words = state();
        words.step = SetupStep::FirstWords;
        words.microphone = Access::Allowed;
        // The line for a key that is never felt goes at the first press, and it stands last: nothing else moves.
        for key in [words.hotkey, one_button_key()] {
            words.hotkey = key;
            let mut never = shown(&words).scene.clone();
            let before = never.items.len();
            never
                .items
                .retain(|item| !matches!(item, Item::Text { text, .. } if text == NOTHING_HAPPENS));
            assert_eq!(never.items.len() + 1, before);
            assert_eq!(never, shown(&felt(&words)).scene);
        }
        let beside_settings = pasting_with(|s| s.paste = Access::Allowed);
        assert_eq!(
            beside(&beside_settings).scene,
            beside(&felt(&beside_settings)).scene
        );
    }

    #[test]
    fn the_card_says_no_more_than_is_known() {
        let allowed = "Allowed. Open an app you added and say a word.";
        let nearly = "Nearly there. Open an app you added and say a word.";
        let waiting = "Waiting. This card notices by itself.";
        let none = beside(&pasting_with(|_| {}));
        assert!(says(&none, waiting) && !says(&none, allowed));
        // macOS says yes and names no app: that is not "Allowed".
        let unnamed = beside(&pasting_with(|s| s.paste = Access::Allowed));
        assert!(says(&unnamed, nearly), "{:?}", unnamed.texts());
        assert!(says(&unnamed, "Added none yet? Do steps 3 and 4."));
        assert!(!unnamed.texts().iter().any(|t| t.starts_with("Allowed")));
        let named = beside(&pasting_with(|s| {
            s.paste = Access::Allowed;
            s.listed_apps = names(&["Notes", "Mail"]);
        }));
        assert!(says(&named, allowed));
        assert!(says(
            &named,
            "macOS lists Notes and Mail as allowed. Hold ⌥⇧Space to talk."
        ));
        assert!(!named.texts().iter().any(|t| t.starts_with("Pasted")));
        let pasted = beside(&pasting_with(|s| {
            s.paste = Access::Allowed;
            s.paste_apps = names(&["Notes"]);
        }));
        assert!(says(&pasted, "Pasted into Notes."));
        let missed = beside(&pasting_with(|s| {
            s.listed_apps = names(&["Notes"]);
            s.missed_app = Some("Notes".into());
        }));
        assert!(says(
            &missed,
            "Nothing was pasted into Notes. Is it set to Always?"
        ));
    }

    #[test]
    fn once_macos_says_yes_typing_by_hand_is_not_the_only_way_on() {
        let go = |edit: &dyn Fn(&mut SetupState)| {
            let scene = beside(&pasting_with(edit));
            (
                pressed(&scene, "Continue"),
                pressed(&scene, "I will press ⌘V"),
            )
        };
        let on = (Some(SetupEvent::Continue), None);
        assert_eq!(
            go(&|s| {
                s.listed_apps = names(&["Notes"]);
                s.paste = Access::Allowed;
            }),
            on
        );
        assert_eq!(go(&|s| s.paste = Access::Allowed), on);
        // Apps named at an earlier look, and macOS says no now.
        assert_eq!(
            go(&|s| s.listed_apps = names(&["Notes"])),
            (None, Some(SetupEvent::SkipPasting))
        );
        assert_eq!(go(&|_| {}), (None, Some(SetupEvent::SkipPasting)));
        // A paste did not arrive: on if macOS says yes, else by hand.
        let missed = Some("Notes".to_owned());
        assert_eq!(
            go(&|s| {
                s.missed_app.clone_from(&missed);
                s.paste = Access::Allowed;
            }),
            on
        );
        assert_eq!(
            go(&|s| s.missed_app.clone_from(&missed)),
            (None, Some(SetupEvent::SkipPasting))
        );
    }

    /// The last page with the microphone allowed and a paste that arrived earlier.
    fn last_page(edit: impl FnOnce(&mut SetupState)) -> Drawn<Click> {
        let mut view = SetupState {
            step: SetupStep::Ready,
            microphone: Access::Allowed,
            paste: Access::Allowed,
            paste_apps: names(&["Notes"]),
            login: Some(false),
            ..state()
        };
        edit(&mut view);
        shown(&view)
    }

    fn one_button_key() -> KeySpec {
        "RightOption".parse().expect("a key")
    }

    fn fn_key() -> KeySpec {
        "Fn".parse().expect("a key")
    }

    #[test]
    fn a_paste_counts_only_while_macos_still_says_yes() {
        let gone = |s: &mut SetupState| s.paste = Access::NotAsked;
        let page = last_page(gone);
        assert!(!says(&page, "All steps done") && !says(&page, "It types for you"));
        assert!(says(&page, "You paste with ⌘V."), "{:?}", page.texts());
        assert!(!page.texts().iter().any(|t| t.contains("Pasted")));
        assert!(!page.texts().iter().any(|t| t.contains("in the menu bar")));
        let card = beside(&pasting_with(|s| {
            s.paste_apps = names(&["Notes"]);
            s.listed_apps = names(&["Notes"]);
        }));
        assert!(says(&card, "Waiting. This card notices by itself."));
        assert!(!card.texts().iter().any(|t| t.contains("Pasted")));
        assert!(!card.texts().iter().any(|t| t.starts_with("Allowed")));
        let big = shown(&SetupState {
            step: SetupStep::Pasting,
            microphone: Access::Allowed,
            paste_apps: names(&["Notes"]),
            listed_apps: names(&["Notes"]),
            ..state()
        });
        assert!(!big.texts().iter().any(|t| t.contains("Notes")));
        assert_eq!(click(&big, "Continue"), None);
    }

    #[test]
    fn a_card_asks_for_no_word_that_would_not_be_heard() {
        let cards: [fn(&mut SetupState); 5] = [
            |_| {},
            |s| s.paste = Access::Allowed,
            |s| {
                s.paste = Access::Allowed;
                s.listed_apps = names(&["Notes"]);
            },
            |s| s.missed_app = Some("Notes".into()),
            |s| {
                s.adding = true;
                s.missed_app = Some("Notes".into());
            },
        ];
        for (microphone, why) in [
            (
                Access::Denied,
                "The microphone is off for Dhvani, so it cannot hear you yet.",
            ),
            (
                Access::NotAsked,
                "Dhvani cannot hear you yet: the microphone is not allowed.",
            ),
        ] {
            for edit in cards {
                for version in [(27, 3, 0), (26, 0, 0)] {
                    let state = pasting_with(|s| {
                        s.microphone = microphone;
                        edit(s);
                    });
                    let scene = card(&state, &SystemType, version, guide_card::HEIGHT);
                    let asks = scene.texts().iter().any(|t| {
                        t.contains("say a word") || (t.contains("Hold ") && t.contains("to talk"))
                    });
                    assert!(!asks, "{:?}", scene.texts());
                    // Where the card would have asked for a word, it says why none would be heard. Waiting
                    // beside macOS 27.3 asks for none, and nor does a miss that is not being added to.
                    let would_ask = state.paste == Access::Allowed
                        || (state.adding && state.missed_app.is_some())
                        || (version < (27, 3, 0) && state.missed_app.is_none());
                    if would_ask {
                        assert!(
                            scene.texts().iter().any(|t| t.contains(why)),
                            "{version:?} {:?}",
                            scene.texts()
                        );
                    }
                }
            }
        }
        // The same on the big page, where macOS says yes and names no app.
        let big = shown(&SetupState {
            step: SetupStep::Pasting,
            paste: Access::Allowed,
            microphone: Access::Denied,
            ..state()
        });
        assert!(!big.texts().iter().any(|t| t.contains("say a word")));
    }

    #[test]
    fn a_new_key_that_could_not_be_had_leaves_the_old_one_ready() {
        let new: KeySpec = "Control+Alt+Space".parse().expect("a key");
        for (error, said) in [
            (
                HotkeyError::Taken(new),
                "Another program holds ⌃⌥Space. ⌥⇧Space still works.",
            ),
            (
                HotkeyError::Unsupported(new),
                "This Mac cannot use ⌃⌥Space. ⌥⇧Space still works.",
            ),
            (
                HotkeyError::Failed(String::new()),
                "The new key could not be set. ⌥⇧Space still works.",
            ),
        ] {
            let page = last_page(|s| s.hotkey_error = Some(error.clone()));
            assert!(says(&page, "You are ready"), "{error:?} {:?}", page.texts());
            assert!(says(&page, "Hold ⌥⇧Space in any app, speak, and let go."));
            assert!(says(&page, said), "{error:?} {:?}", page.texts());
            assert_eq!(click(&page, "Done"), Some(Click::Say(SetupEvent::Done)));
            let card = beside(&pasting_with(|s| {
                s.paste = Access::Allowed;
                s.listed_apps = names(&["Notes"]);
                s.hotkey_error = Some(error.clone());
            }));
            assert!(
                says(&card, "macOS lists Notes as allowed. Hold ⌥⇧Space to talk."),
                "{error:?} {:?}",
                card.texts()
            );
        }
        // The key shown is the one refused: that one does not work.
        let page = last_page(|s| s.hotkey_error = Some(HotkeyError::Taken(s.hotkey)));
        assert!(says(&page, "Not ready yet: Dhvani’s key does not work"));
        assert!(says(&page, "Another program holds ⌥⇧Space."));
    }

    #[test]
    fn no_switch_is_drawn_where_nobody_has_seen_one() {
        let refused = shown(&SetupState {
            step: SetupStep::Clipboard,
            read_clipboard: Access::Denied,
            ..state()
        });
        assert!(
            says(&refused, "Paste from Other Apps")
                || refused
                    .texts()
                    .iter()
                    .any(|t| t.ends_with("Paste from Other Apps"))
        );
        assert!(
            refused
                .texts()
                .iter()
                .any(|t| t.contains("by its switch or its menu")),
            "{:?}",
            refused.texts()
        );
        let switches = |scene: &Scene| {
            scene
                .items
                .iter()
                .filter(|item| matches!(item, Item::Panel { rect, .. } if rect.w == 36.0 && rect.h == 20.0))
                .count()
        };
        assert_eq!(switches(&refused), 0);
        let microphone = shown(&SetupState {
            step: SetupStep::Microphone,
            microphone: Access::Denied,
            ..state()
        });
        assert_eq!(switches(&microphone), 1, "the count finds a switch");
    }

    #[test]
    fn every_click_on_a_card_is_named_and_sends_its_event() {
        for state in every_card() {
            let scene = beside(&state);
            assert_eq!(pressed(&scene, "Close"), Some(SetupEvent::Closed));
            let again = pressed(&scene, "Open the page again");
            if again.is_some() {
                assert_eq!(again, Some(SetupEvent::OpenSettings(Permission::Paste)));
            }
            assert!(scene.hits.iter().all(|hit| !hit.label.is_empty()));
            assert_eq!(scene.hits.len(), scene.clicks.len());
            assert_eq!(scene.hits.len(), 3, "close and two buttons");
            if state.adding {
                assert_eq!(pressed(&scene, "Done"), Some(SetupEvent::Done));
                assert_eq!(pressed(&scene, "Continue"), None);
            }
        }
    }

    #[test]
    fn adding_an_app_says_so_and_names_what_missed() {
        let adding = |edit: &dyn Fn(&mut SetupState)| {
            beside(&pasting_with(|s| {
                s.adding = true;
                edit(s);
            }))
        };
        let scene = adding(&|_| {});
        assert!(says(&scene, "Add an app") && says(&scene, "Press ⓘ beside Dhvani."));
        assert!(!says(&scene, "Press Choose Apps."));
        let missed = adding(&|s| s.missed_app = Some("Notes".into()));
        assert!(says(
            &missed,
            "Nothing was pasted into Notes. Click where you write and say a word."
        ));
        // Before 27.3 one switch covers every app.
        let old = card(
            &pasting_with(|s| {
                s.adding = true;
                s.paste = Access::Allowed;
            }),
            &SystemType,
            (26, 0, 0),
            738.0,
        );
        assert!(says(&old, "Dhvani can already type into every app."));
    }

    #[test]
    fn drawings_go_once_macos_says_yes_and_on_a_short_screen() {
        let drawn = |state: &SetupState, height| {
            card(state, &SystemType, (27, 3, 0), height)
                .texts()
                .iter()
                .any(|t| t == "Recently Requested")
        };
        assert!(drawn(&pasting_with(|_| {}), 738.0));
        assert!(!drawn(&pasting_with(|_| {}), 737.0));
        let yes = pasting_with(|s| s.paste = Access::Allowed);
        assert!(!drawn(&yes, 738.0));
    }

    #[test]
    fn a_low_card_leaves_out_what_is_needed_least() {
        let password = "A Mac password, if asked, goes to macOS. Dhvani never sees it.";
        let question = "macOS may ask: Allow “Dhvani” to override system protections so it can control \
                        “Mail” at any time?";
        let listed = pasting_with(|s| {
            s.paste = Access::Allowed;
            s.listed_apps = names(&["Mail", "Notes"]);
        });
        let at = |height| card(&listed, &SystemType, (27, 3, 0), height);
        for height in [738.0, 650.0] {
            let whole = at(height);
            assert!(says(&whole, password) && says(&whole, question), "{height}");
        }
        let low = at(560.0);
        assert!(!says(&low, password), "{:?}", low.texts());
        assert!(says(&low, question), "no more goes than has to");
        assert!(says(&low, "Allowed. Open an app you added and say a word."));
        assert!(says(
            &low,
            "Change each from Ask First to Always, then Done."
        ));
    }

    #[test]
    fn the_big_page_says_no_more_than_is_known() {
        let at = |edit: &dyn Fn(&mut SetupState)| {
            let mut view = SetupState {
                step: SetupStep::Pasting,
                ..state()
            };
            edit(&mut view);
            shown(&view)
        };
        let fresh = at(&|_| {});
        assert_eq!(
            click(&fresh, "I will press ⌘V"),
            Some(Click::Say(SetupEvent::SkipPasting))
        );
        assert_eq!(
            click(&fresh, "Open System Settings"),
            Some(Click::Say(SetupEvent::OpenSettings(Permission::Paste)))
        );
        let pasted = at(&|s| {
            s.paste = Access::Allowed;
            s.paste_apps = names(&["Mail", "Notes"]);
        });
        assert!(says(&pasted, "Pasted into Mail and Notes."));
        let many = at(&|s| {
            s.paste = Access::Allowed;
            s.paste_apps = names(&["Mail", "Notes", "Slack", "Pages", "Word"]);
        });
        assert!(says(&many, "Pasted into Mail, Notes, Slack and 2 more."));
        let listed = at(&|s| {
            s.paste = Access::Allowed;
            s.listed_apps = names(&["Notes"]);
        });
        assert!(says(&listed, "macOS lists Notes as allowed."));
    }

    #[test]
    fn the_last_page_says_ready_only_when_it_can_be_spoken_to() {
        let at = |edit: &dyn Fn(&mut SetupState)| {
            let mut view = SetupState {
                step: SetupStep::Ready,
                microphone: Access::Allowed,
                login: Some(false),
                ..state()
            };
            edit(&mut view);
            shown(&view)
        };
        let ready = at(&|_| {});
        assert!(says(&ready, "You are ready"));
        assert!(says(&ready, "Hold ⌥⇧Space in any app, speak, and let go."));
        assert!(says(&ready, "You paste with ⌘V."));
        assert!(!says(&ready, "All steps done"), "typing is not proved");
        assert_eq!(click(&ready, "Done"), Some(Click::Say(SetupEvent::Done)));
        assert_eq!(
            click(&ready, "Add more apps"),
            Some(Click::Say(SetupEvent::OpenSettings(Permission::Paste)))
        );
        let typed = at(&|s| {
            s.paste = Access::Allowed;
            s.paste_apps = names(&["Notes"]);
        });
        assert!(says(&typed, "All steps done") && says(&typed, "It types for you"));
        let listed = at(&|s| {
            s.paste = Access::Allowed;
            s.listed_apps = names(&["Notes"]);
        });
        assert!(
            !says(&listed, "It types for you"),
            "an answer is not a paste"
        );
        assert!(says(&listed, "macOS lists Notes as allowed."));

        for (edit, title) in [
            (
                Box::new(|s: &mut SetupState| s.microphone = Access::Denied)
                    as Box<dyn Fn(&mut SetupState)>,
                "Not ready yet: Dhvani cannot hear you",
            ),
            (
                Box::new(|s: &mut SetupState| s.microphone = Access::NotAsked),
                "Not ready yet: Dhvani cannot hear you",
            ),
            (
                Box::new(|s: &mut SetupState| {
                    s.hotkey_error = Some(HotkeyError::Failed("no".into()));
                }),
                "Not ready yet: Dhvani’s key does not work",
            ),
        ] {
            let scene = at(edit.as_ref());
            assert!(says(&scene, title), "{:?}", scene.texts());
            assert!(!says(&scene, "You are ready"));
            assert_eq!(
                click(&scene, "Not now"),
                Some(Click::Say(SetupEvent::Later))
            );
            assert_eq!(click(&scene, "Done"), None);
        }
    }

    #[test]
    fn the_login_box_is_where_it_can_be_had_and_unticked() {
        let at = |login| {
            shown(&SetupState {
                step: SetupStep::Ready,
                microphone: Access::Allowed,
                login,
                ..state()
            })
        };
        let title = "Open Dhvani when I log in";
        assert_eq!(
            click(&at(Some(false)), title),
            Some(Click::Say(SetupEvent::OpenAtLogin(true)))
        );
        assert_eq!(
            click(&at(Some(true)), title),
            Some(Click::Say(SetupEvent::OpenAtLogin(false)))
        );
        assert_eq!(click(&at(None), title), None);
        assert!(says(&at(None), "Dhvani must be open for its key to work."));
    }

    #[test]
    fn an_app_that_must_be_moved_is_told_to_be() {
        for step in [
            SetupStep::Languages,
            SetupStep::Microphone,
            SetupStep::Ready,
        ] {
            let scene = shown(&SetupState {
                step,
                misplaced: true,
                ..state()
            });
            assert!(says(&scene, MOVE_ME), "{step:?}");
            let kept = shown(&SetupState { step, ..state() });
            assert!(!says(&kept, MOVE_ME), "{step:?}");
        }
    }

    #[test]
    fn the_move_says_to_quit_first_and_stays_within_its_strip() {
        assert!(MOVE_ME.starts_with("Quit Dhvani, "), "{MOVE_ME}");
        // Measured with the system's own type: a sentence too long for one line would spill out of the strip.
        let state = SetupState {
            misplaced: true,
            ..state()
        };
        let scene = scene(&state, &InTheWay::default(), &SystemType, LOOK);
        let at = scene
            .items
            .iter()
            .position(|item| matches!(item, Item::Text { text, .. } if text == MOVE_ME))
            .expect("the sentence");
        let (Item::Text { rect: words, .. }, Some(Item::Panel { rect: strip, .. })) =
            (&scene.items[at], at.checked_sub(1).map(|i| &scene.items[i]))
        else {
            panic!("the sentence is not on a strip");
        };
        assert!(strip.holds(*words), "{words:?} sticks out of {strip:?}");
    }

    #[test]
    fn the_steps_are_counted_as_they_were_fixed() {
        let steps = vec![
            SetupStep::Languages,
            SetupStep::Microphone,
            SetupStep::Pasting,
        ];
        let at = |step| {
            shown(&SetupState {
                step,
                steps: steps.clone(),
                ..state()
            })
        };
        assert!(says(&at(SetupStep::Microphone), "Step 2 of 3"));
        assert!(says(&at(SetupStep::Pasting), "Step 3 of 3"));
        let last = at(SetupStep::Ready);
        assert!(!last.texts().iter().any(|t| t.starts_with("Step ")));
    }

    #[test]
    fn keys_are_drawn_within_the_row() {
        for text in [
            "Alt+Shift+Space",
            "Ctrl+Alt+Shift+Meta+Space",
            "RightOption",
            "Ctrl+Alt+F19",
        ] {
            let caps = keycaps(text.parse().expect("a hotkey"));
            let width: f64 = caps.iter().map(|c| c.2 + 8.0).sum::<f64>() - 8.0;
            assert!(
                width <= W && caps.iter().all(|c| c.2 >= 50.0),
                "{text}: {width}"
            );
        }
    }
}
