//! The narrow card the guide turns into while the person works in System Settings (design/next/guide-2-pasting
//! and guide-allowed): the way through the page macOS keeps, and what has been seen so far. It draws what
//! [`SetupState`] says and sends what is clicked, as the setup window does, and it never takes the focus.

use crate::InTheWay;
use dhvani_core::{Access, HotkeyError, KeyStyle, Permission, SetupEvent, SetupState};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSPanel, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::art::{
    self, COTTON, GREEN, INK, MADDER, MUTED, PAPER, Place, RULE, Shape, TRACK, WHITE, YELLOW,
};
use super::scene::{Font, Item, Measure, Weight, font, rect};
use super::sheet::{Drawn, Sheet, SystemLook, list};

pub(super) const WIDTH: f64 = 360.0;
pub(super) const HEIGHT: f64 = 738.0;

/// The space at the card's sides, and what is left between them.
const MARGIN: f64 = 20.0;
const INNER: f64 = WIDTH - 2.0 * MARGIN;
/// Where the words of a step start: its number is left of them.
const TEXT_X: f64 = MARGIN + 36.0;
const TEXT_W: f64 = WIDTH - MARGIN - TEXT_X;
const BUTTON_H: f64 = 41.0;
/// The window's close button, as macOS colours it.
const CLOSE: u32 = 0xff5f57;

type Card<'a> = Sheet<'a, SetupEvent>;

// --- what is true now ----------------------------------------------------------------------------------------
// A tick and a claim rest on what macOS and Dhvani say now. What was proven earlier counts only while they
// still say so.

/// Whether macOS says now that Dhvani may paste somewhere. A paste that arrived, and the apps named at an
/// earlier look, count only while it does.
pub(super) fn may_type(state: &SetupState) -> bool {
    state.paste == Access::Allowed
}

/// Whether the refusal the state carries is of the key shown, not of one asked for after it: the one before a
/// refused key stays.
pub(super) fn shown_refused(state: &SetupState) -> bool {
    match &state.hotkey_error {
        None => false,
        Some(HotkeyError::Taken(keys) | HotkeyError::Unsupported(keys)) => *keys == state.hotkey,
        // This one names no key. The app empties its words when the key shown still works.
        Some(HotkeyError::Failed(why)) => !why.is_empty(),
    }
}

/// Whether the key shown can be used now: no key needs a permission, so only a refusal stops it.
pub(super) fn key_works(state: &SetupState) -> bool {
    !shown_refused(state)
}

/// Why Dhvani cannot be spoken to just now. None: it can.
pub(super) fn deaf<'a>(state: &SetupState, way: &'a InTheWay) -> Option<&'a str> {
    // With no language that serves, nothing said would be written.
    let unwritten = way.language.as_ref().filter(|l| !l.writes);
    match state.microphone {
        Access::Denied => Some("The microphone is off for Dhvani, so it cannot hear you yet."),
        Access::NotAsked => Some("Dhvani cannot hear you yet: the microphone is not allowed."),
        Access::Allowed => way
            .microphone
            .as_deref()
            .or_else(|| (!key_works(state)).then_some("Your key does not work yet."))
            .or_else(|| unwritten.map(|l| l.words.as_str())),
    }
}

// --- what is known about typing ------------------------------------------------------------------------------

/// What is known about whether Dhvani can type for this person, the strongest first. Only a paste that arrived
/// proves it: what macOS answers is said as macOS's answer and no more.
#[derive(Debug, PartialEq)]
pub(super) enum Typing<'a> {
    /// The last paste into this app did not arrive.
    Missed(&'a str),
    /// A paste of Dhvani's own arrived in these.
    Pasted(&'a [String]),
    /// macOS names these running apps as allowed.
    Listed(&'a [String]),
    /// macOS says yes and names none of the running apps (27.3).
    Nearly,
    /// Before macOS 27.3 one switch covers every app, and it is on.
    Everywhere,
    /// Nothing yet.
    Nothing,
}

pub(super) fn typing(state: &SetupState, per_app: bool) -> Typing<'_> {
    if let Some(app) = &state.missed_app {
        Typing::Missed(app)
    } else if !may_type(state) {
        Typing::Nothing
    } else if !state.paste_apps.is_empty() {
        Typing::Pasted(&state.paste_apps)
    } else if per_app && !state.listed_apps.is_empty() {
        Typing::Listed(&state.listed_apps)
    } else if per_app {
        Typing::Nearly
    } else {
        Typing::Everywhere
    }
}

/// Apps by name, short enough for one or two lines: "Notes and Mail", "Notes, Mail, Safari and 2 more".
pub(super) fn named(apps: &[String]) -> String {
    const LONGEST: usize = 24;
    let short = |name: &String| {
        if name.chars().count() > LONGEST {
            let head: String = name.chars().take(LONGEST - 1).collect();
            format!("{}…", head.trim_end())
        } else {
            name.clone()
        }
    };
    let names: Vec<String> = apps.iter().take(3).map(short).collect();
    let mut all: Vec<&str> = names.iter().map(String::as_str).collect();
    let more = format!("{} more", apps.len().saturating_sub(3));
    if apps.len() > 3 {
        all.push(&more);
    }
    list(&all)
}

// --- pieces shared with the setup window ----------------------------------------------------------------------

/// Dhvani's picture, `size` square: the sprout in a madder tile.
pub(super) fn app_icon<C>(sheet: &mut Sheet<'_, C>, x: f64, y: f64, size: f64) {
    sheet.panel(
        rect(x, y, size, size),
        size * 0.22,
        Some(MADDER),
        &[(0.0, 1.5, INK)],
    );
    let leaf = |d: &str| Shape {
        cmds: art::path(d),
        fill: Some(PAPER),
        stroke: None,
    };
    let shapes = vec![
        Shape {
            cmds: art::path("M12 22C12 17 12 14 12 10"),
            fill: None,
            stroke: Some((PAPER, 2.4)),
        },
        leaf("M12 15C6 15 3 11 3 5C9 5 12 9 12 15Z"),
        leaf("M12 11C12 6 15 3 21 3C21 9 18 12 12 11Z"),
    ];
    let scale = size * 0.7 / 24.0;
    sheet.item(Item::Shapes(
        Place::scaled(x + size * 0.15, y + size * 0.15, scale, scale).all(shapes),
    ));
}

/// A switch of macOS's kind, drawn, 36 by 20, with a ring around it when it is the thing to click.
pub(super) fn switch<C>(sheet: &mut Sheet<'_, C>, x: f64, y: f64, on: bool, ringed: bool) {
    let fill = if on { GREEN } else { TRACK };
    sheet.panel(rect(x, y, 36.0, 20.0), 10.0, Some(fill), &[(0.0, 1.5, INK)]);
    let knob = if on { x + 19.0 } else { x + 3.0 };
    sheet.panel(
        rect(knob, y + 3.0, 14.0, 14.0),
        7.0,
        Some(WHITE),
        &[(0.0, 1.0, INK)],
    );
    if ringed {
        ring(sheet, x, y, 36.0, 20.0, 14.0);
    }
}

/// The yellow ring around what is to be clicked in a drawing.
pub(super) fn ring<C>(sheet: &mut Sheet<'_, C>, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    sheet.panel(
        rect(x - 4.0, y - 4.0, w + 8.0, h + 8.0),
        radius,
        None,
        &[(0.0, 3.0, YELLOW)],
    );
}

/// The mark beside a line: done, or being waited for, or not done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mark {
    Done,
    Waiting,
    Empty,
}

/// `Mark` as a circle of `size`, its top left at `(x, y)`.
pub(super) fn mark<C>(sheet: &mut Sheet<'_, C>, x: f64, y: f64, size: f64, mark: Mark) {
    let at = rect(x, y, size, size);
    match mark {
        Mark::Done => {
            sheet.panel(at, size / 2.0, Some(GREEN), &[(0.0, 1.5, INK)]);
            let tick = Shape {
                cmds: art::path("M4.5 10.5L8.2 14.2L15.5 6.2"),
                fill: None,
                stroke: Some((PAPER, 2.4)),
            };
            let scale = size / 20.0;
            sheet.item(Item::Shapes(
                Place::scaled(x, y, scale, scale).all(vec![tick]),
            ));
        }
        Mark::Empty => sheet.panel(at, size / 2.0, None, &[(0.0, 2.0, MUTED)]),
        Mark::Waiting => {
            let (cx, cy, r) = (x + size / 2.0, y + size / 2.0, size / 2.0 - 1.0);
            let point = |degrees: f64| {
                let (s, c) = degrees.to_radians().sin_cos();
                art::Pt(cx + r * c, cy + r * s)
            };
            let dashes = (0..10)
                .map(|i| {
                    let from = f64::from(i) * 36.0;
                    Shape {
                        cmds: vec![
                            art::Cmd::Move(point(from)),
                            art::Cmd::Line(point(from + 9.0)),
                            art::Cmd::Line(point(from + 18.0)),
                        ],
                        fill: None,
                        stroke: Some((MUTED, 1.8)),
                    }
                })
                .collect();
            sheet.item(Item::Shapes(dashes));
        }
    }
}

/// A step's number in a circle of `size` with its words beside it, wrapped at `width`. Returns the height.
pub(super) fn step<C>(
    sheet: &mut Sheet<'_, C>,
    number: u32,
    (x, y): (f64, f64),
    width: f64,
    size: f64,
    letters: f64,
    parts: &[(&str, bool)],
) -> f64 {
    let circle = size + 11.0;
    sheet.panel(
        rect(x, y, circle, circle),
        circle / 2.0,
        Some(YELLOW),
        &[(0.0, 1.5, INK)],
    );
    let digit = number.to_string();
    let small = font(letters - 1.0, Weight::Semibold);
    let (w, h) = sheet.size(&digit, small, circle);
    sheet.text(
        x + (circle - w) / 2.0,
        y + (circle - h) / 2.0,
        w + 1.0,
        &digit,
        small,
        INK,
    );
    let text_x = x + circle + 9.0;
    let room = width - circle - 9.0;
    let height = words(sheet, text_x, INK, y, circle, room, letters, parts);
    height.max(circle)
}

/// Words with some of them bold, wrapped at `room`, beside a circle of `circle`: centred on it while they take
/// one line, and from its top when they take more.
#[allow(clippy::too_many_arguments)]
pub(super) fn words<C>(
    sheet: &mut Sheet<'_, C>,
    x: f64,
    colour: u32,
    y: f64,
    circle: f64,
    room: f64,
    letters: f64,
    parts: &[(&str, bool)],
) -> f64 {
    let whole: String = parts.iter().map(|p| p.0).collect();
    // Bold is wider, so the height is measured as if all of it were.
    let height = sheet.size(&whole, font(letters, Weight::Semibold), room).1;
    let one_line = sheet.size("Ag", font(letters, Weight::Semibold), room).1;
    let top = if circle > 0.0 && height <= one_line * 1.5 {
        y + (circle - height) / 2.0
    } else {
        y + 1.0
    };
    let parts: Vec<(String, Font)> = parts
        .iter()
        .map(|&(text, bold)| {
            let weight = if bold {
                Weight::Semibold
            } else {
                Weight::Regular
            };
            (text.to_owned(), font(letters, weight))
        })
        .collect();
    sheet.item(Item::Line {
        rect: rect(x, top, room, height),
        parts,
        colour,
    });
    height
}

// --- the foot of the card -------------------------------------------------------------------------------------

/// What the foot of the card says and offers.
#[derive(Debug, PartialEq)]
struct Foot {
    mark: Mark,
    words: String,
    small: Option<String>,
    secondary: (&'static str, SetupEvent),
    primary: (&'static str, SetupEvent),
}

/// "Hold ⌥⇧Space to talk.", or why that cannot be done yet.
fn talk(state: &SetupState, way: &InTheWay) -> String {
    match deaf(state, way) {
        Some(why) => why.to_owned(),
        None => format!("Hold {} to talk.", state.hotkey.label_for(KeyStyle::Mac)),
    }
}

fn foot(state: &SetupState, way: &InTheWay, per_app: bool) -> Foot {
    let again = (
        "Open the page again",
        SetupEvent::OpenSettings(Permission::Paste),
    );
    let skip = ("I will press ⌘V", SetupEvent::SkipPasting);
    let go = if state.adding {
        ("Done", SetupEvent::Done)
    } else {
        ("Continue", SetupEvent::Continue)
    };
    let allowed = may_type(state);
    let why = deaf(state, way);
    let steps = if state.adding { "2 and 3" } else { "3 and 4" };
    let known = typing(state, per_app);
    let (mark, words, small) = match &known {
        Typing::Missed(app) => {
            let lost = format!("Nothing was pasted into {app}.");
            let fix = "take Dhvani out with − and add it again with +.";
            match (per_app, state.adding) {
                // The top of the card has said which app; what is left to say is what to look at.
                (true, true) => (
                    Mark::Empty,
                    "Is it set to Always?".to_owned(),
                    Some(format!("If it is, {fix}")),
                ),
                (true, false) => (
                    Mark::Empty,
                    format!("{lost} Is it set to Always?"),
                    Some(format!("If it is, {fix}")),
                ),
                (false, true) => (
                    Mark::Empty,
                    "Try taking Dhvani out with − and adding it again with +.".to_owned(),
                    None,
                ),
                (false, false) => (Mark::Empty, lost, Some(format!("If it stays, {fix}"))),
            }
        }
        Typing::Pasted(apps) => (Mark::Done, format!("Pasted into {}.", named(apps)), None),
        // Nothing is asked to be said while nothing said would be heard.
        Typing::Listed(apps) => (
            Mark::Done,
            match why {
                None => "Allowed. Open an app you added and say a word.".to_owned(),
                Some(_) => "Allowed.".to_owned(),
            },
            Some(format!(
                "macOS lists {} as allowed. {}",
                named(apps),
                talk(state, way)
            )),
        ),
        Typing::Everywhere => (
            Mark::Done,
            match why {
                None => "Allowed. Click where you write and say a word.".to_owned(),
                Some(_) => "Allowed.".to_owned(),
            },
            why.map(str::to_owned),
        ),
        Typing::Nearly => (
            Mark::Waiting,
            match why {
                None => "Nearly there. Open an app you added and say a word.".to_owned(),
                Some(_) => "Nearly there.".to_owned(),
            },
            Some(match why {
                None => format!("Added none yet? Do steps {steps}."),
                Some(why) => format!("{why} Added none yet? Do steps {steps}."),
            }),
        ),
        Typing::Nothing => (
            Mark::Waiting,
            "Waiting. This card notices by itself.".to_owned(),
            Some(if per_app {
                "Added an app that is closed? Open it.".to_owned()
            } else if let Some(why) = why {
                why.to_owned()
            } else {
                format!(
                    "Then click where you write, hold {} and say a word.",
                    state.hotkey.label_for(KeyStyle::Mac)
                )
            }),
        ),
    };
    // Once macOS has said yes, in either way, ⌘V is never the only way on.
    let (secondary, primary) = match known {
        _ if state.adding => (again, go),
        Typing::Nothing => (skip, again),
        Typing::Missed(_) if !allowed => (again, skip),
        _ => (again, go),
    };
    Foot {
        mark,
        words,
        small,
        secondary,
        primary,
    }
}

/// The foot's height, from the rule above it to the bottom of the card.
fn foot_height(sheet: &Card, foot: &Foot) -> f64 {
    let first = sheet
        .size(&foot.words, font(14.0, Weight::Regular), TEXT_W)
        .1;
    let second = foot.small.as_ref().map_or(0.0, |small| {
        4.0 + sheet.size(small, font(12.5, Weight::Regular), TEXT_W).1
    });
    1.0 + 12.0 + first.max(18.0) + second + 14.0 + BUTTON_H + 20.0
}

fn draw_foot(sheet: &mut Card, foot: &Foot, height: f64) -> f64 {
    let top = height - foot_height(sheet, foot);
    sheet.panel(rect(MARGIN, top, INNER, 1.0), 0.0, Some(RULE), &[]);
    let mut y = top + 13.0;
    mark(sheet, MARGIN, y, 18.0, foot.mark);
    y += sheet.text(
        TEXT_X,
        y,
        TEXT_W,
        &foot.words,
        font(14.0, Weight::Regular),
        INK,
    );
    if let Some(small) = &foot.small {
        sheet.text(
            TEXT_X,
            y + 4.0,
            TEXT_W,
            small,
            font(12.5, Weight::Regular),
            MUTED,
        );
    }
    buttons(
        sheet,
        height - 20.0 - BUTTON_H,
        foot.secondary,
        foot.primary,
    );
    top
}

/// The two buttons, the usual one on the right. A little smaller than the setup window's, and where the two
/// words are long, narrower at their sides, so that they fit beside each other.
fn buttons(
    sheet: &mut Card,
    y: f64,
    secondary: (&'static str, SetupEvent),
    primary: (&'static str, SetupEvent),
) {
    const GAP: f64 = 8.0;
    let mut size = 15.0;
    let words = |sheet: &Card, size| {
        sheet.size(secondary.0, font(size, Weight::Medium), WIDTH).0
            + sheet.size(primary.0, font(size, Weight::Semibold), WIDTH).0
    };
    let room = |sheet: &Card, size| (INNER - GAP - words(sheet, size)) / 4.0;
    if room(sheet, size) < 9.0 {
        size = 14.0;
    }
    let pad = room(sheet, size).min(17.0);
    for (label, click, main) in [
        (secondary.0, secondary.1, false),
        (primary.0, primary.1, true),
    ] {
        let weight = if main {
            Weight::Semibold
        } else {
            Weight::Medium
        };
        let letters = font(size, weight);
        let w = sheet.size(label, letters, WIDTH).0 + 2.0 * pad;
        let x = if main { WIDTH - MARGIN - w } else { MARGIN };
        let (fill, colour) = if main { (MADDER, PAPER) } else { (COTTON, INK) };
        let at = rect(x, y, w, BUTTON_H);
        sheet.panel(at, 10.0, Some(fill), &[(0.0, 2.0, INK)]);
        let (tw, th) = sheet.size(label, letters, WIDTH);
        sheet.text(
            x + (w - tw) / 2.0,
            y + (BUTTON_H - th) / 2.0,
            tw + 1.0,
            label,
            letters,
            colour,
        );
        sheet.hit(at, label, click);
    }
}

// --- the card -------------------------------------------------------------------------------------------------

fn header(sheet: &mut Card, height: f64, title: &str) {
    sheet.panel(
        rect(0.0, 0.0, WIDTH, height),
        16.0,
        Some(PAPER),
        &[(0.0, 2.0, INK)],
    );
    // The band follows the card's two round corners and ends straight.
    let band = Shape {
        cmds: art::path(&format!(
            "M2 60L2 16Q2 2 16 2L{r} 2Q{e} 2 {e} 16L{e} 60Z",
            r = WIDTH - 16.0,
            e = WIDTH - 2.0
        )),
        fill: Some(MADDER),
        stroke: None,
    };
    sheet.item(Item::Shapes(vec![band]));
    sheet.panel(rect(2.0, 60.0, WIDTH - 4.0, 2.0), 0.0, Some(INK), &[]);
    let close = rect(18.0, 24.0, 14.0, 14.0);
    sheet.panel(close, 7.0, Some(CLOSE), &[]);
    sheet.hit(rect(12.0, 18.0, 26.0, 26.0), "Close", SetupEvent::Closed);
    sheet.art(44.0, 17.0, art::bloom(28.0));
    let letters = font(20.0, Weight::Semibold);
    let (_, h) = sheet.size(title, letters, WIDTH);
    sheet.text(82.0, 31.0 - h / 2.0, WIDTH - 90.0, title, letters, PAPER);
}

/// Where the page is, by the names this system uses: the address may open nothing, so the way is printed.
fn path(sheet: &mut Card, y: f64, page: &str) -> f64 {
    let first = font(13.0, Weight::Regular);
    let second = font(13.0, Weight::Semibold);
    let start = "System Settings › Privacy & Security ›";
    let top = sheet.size(start, first, INNER - 24.0).1;
    let bottom = sheet.size(page, second, INNER - 24.0).1;
    let height = top + bottom + 16.0;
    sheet.panel(rect(MARGIN, y, INNER, height), 8.0, Some(COTTON), &[]);
    sheet.text(MARGIN + 12.0, y + 8.0, INNER - 24.0, start, first, INK);
    sheet.text(
        MARGIN + 12.0,
        y + 8.0 + top,
        INNER - 24.0,
        page,
        second,
        INK,
    );
    height
}

/// A note below the words of a step, small and quiet.
fn note(sheet: &mut Card, y: f64, text: &str) -> f64 {
    sheet.text(TEXT_X, y, TEXT_W, text, font(12.5, Weight::Regular), MUTED)
}

fn white_box(sheet: &mut Card, y: f64, height: f64) {
    sheet.panel(
        rect(TEXT_X, y, TEXT_W, height),
        10.0,
        Some(WHITE),
        &[(0.0, 1.5, INK)],
    );
}

/// The + under the list, and what it offers.
fn draw_add(sheet: &mut Card, y: f64) -> f64 {
    white_box(sheet, y, 58.0);
    let plus = rect(TEXT_X + 10.0, y + 17.0, 26.0, 24.0);
    sheet.panel(plus, 6.0, Some(COTTON), &[(0.0, 1.5, INK)]);
    ring(sheet, plus.x, plus.y, plus.w, plus.h, 9.0);
    sheet.text(
        plus.x + 8.0,
        plus.y + 2.0,
        16.0,
        "+",
        font(16.0, Weight::Semibold),
        INK,
    );
    sheet.text(
        TEXT_X + 44.0,
        y + 20.0,
        16.0,
        "→",
        font(14.0, Weight::Regular),
        MUTED,
    );
    sheet.panel(
        rect(TEXT_X + 62.0, y + 8.0, 118.0, 42.0),
        8.0,
        Some(WHITE),
        &[(0.0, 1.5, INK)],
    );
    sheet.text(
        TEXT_X + 68.0,
        y + 12.0,
        110.0,
        "Recently Requested",
        font(10.5, Weight::Regular),
        MUTED,
    );
    sheet.text(
        TEXT_X + 68.0,
        y + 28.0,
        110.0,
        "Dhvani",
        font(12.5, Weight::Semibold),
        INK,
    );
    let x = TEXT_X + 190.0;
    sheet.text(x, y + 13.0, 40.0, "or", font(11.0, Weight::Regular), MUTED);
    sheet.text(
        x,
        y + 29.0,
        TEXT_X + TEXT_W - x - 4.0,
        "Choose App…",
        font(11.5, Weight::Semibold),
        MUTED,
    );
    58.0
}

/// The two ways on the sheet that opens: not the one that covers everything, and the one for chosen apps.
fn draw_choose(sheet: &mut Card, y: f64) -> f64 {
    white_box(sheet, y, 52.0);
    let grey = rect(TEXT_X + 10.0, y + 8.0, 118.0, 36.0);
    sheet.panel(grey, 7.0, Some(COTTON), &[(0.0, 1.5, MUTED)]);
    let small = font(10.5, Weight::Regular);
    for (line, at) in [("Override System", 3.0), ("Protections", 18.0)] {
        let w = sheet.size(line, small, grey.w).0;
        sheet.text(
            grey.x + (grey.w - w) / 2.0,
            grey.y + at,
            w + 1.0,
            line,
            small,
            MUTED,
        );
    }
    let choose = rect(TEXT_X + TEXT_W - 112.0, y + 13.0, 100.0, 26.0);
    sheet.panel(choose, 7.0, Some(MADDER), &[(0.0, 1.5, INK)]);
    ring(sheet, choose.x, choose.y, choose.w, choose.h, 10.0);
    let label = font(12.0, Weight::Semibold);
    let (w, h) = sheet.size("Choose Apps", label, choose.w);
    sheet.text(
        choose.x + (choose.w - w) / 2.0,
        choose.y + (choose.h - h) / 2.0,
        w + 1.0,
        "Choose Apps",
        label,
        PAPER,
    );
    52.0
}

/// Dhvani's row in the list of before macOS 27.3, with its switch.
fn draw_row(sheet: &mut Card, y: f64, ring_row: bool) -> f64 {
    white_box(sheet, y, 46.0);
    app_icon(sheet, TEXT_X + 12.0, y + 12.0, 22.0);
    let letters = font(13.5, Weight::Regular);
    let (_, h) = sheet.size("Dhvani", letters, 100.0);
    sheet.text(
        TEXT_X + 42.0,
        y + 23.0 - h / 2.0,
        100.0,
        "Dhvani",
        letters,
        INK,
    );
    switch(sheet, TEXT_X + TEXT_W - 52.0, y + 13.0, false, !ring_row);
    if ring_row {
        ring(sheet, TEXT_X + 8.0, y + 8.0, TEXT_W - 16.0, 30.0, 9.0);
    }
    46.0
}

/// A step of the card, its drawing and its notes. Returns where the next one starts.
struct Steps<'a, 'b> {
    sheet: &'a mut Card<'b>,
    y: f64,
    number: u32,
}

impl Steps<'_, '_> {
    fn say(&mut self, parts: &[(&str, bool)]) {
        self.number += 1;
        let height = step(
            self.sheet,
            self.number,
            (MARGIN, self.y),
            WIDTH - 2.0 * MARGIN,
            15.0,
            14.5,
            parts,
        );
        self.y += height + 6.0;
    }

    fn picture(&mut self, draw: impl FnOnce(&mut Card, f64) -> f64) {
        self.y += draw(self.sheet, self.y + 2.0) + 8.0;
    }

    fn note(&mut self, text: &str) {
        self.y += note(self.sheet, self.y, text) + 6.0;
    }

    fn gap(&mut self) {
        self.y += 6.0;
    }
}

/// What a low screen leaves out, in this order, until the rest fits: first what only reassures.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Spare {
    Nothing,
    /// That a password goes to macOS.
    Password,
    /// And the question macOS may ask.
    Question,
    /// And why "Choose Apps" is the button to press.
    Reason,
}

/// The steps for this system, the first time or to add an app.
fn steps(
    sheet: &mut Card,
    y: f64,
    state: &SetupState,
    per_app: bool,
    pictures: bool,
    spare: Spare,
) -> f64 {
    let mut steps = Steps {
        sheet,
        y,
        number: 0,
    };
    if !per_app {
        if state.adding && state.paste == Access::Allowed {
            let text = "Dhvani can already type into every app.";
            let h = steps.sheet.text(
                MARGIN,
                steps.y,
                INNER,
                text,
                font(14.5, Weight::Regular),
                INK,
            );
            return steps.y + h;
        }
        steps.say(&[("Find ", false), ("Dhvani", true), (" in the list.", false)]);
        if pictures {
            steps.picture(|sheet, y| draw_row(sheet, y, true));
        }
        steps.gap();
        steps.say(&[("Turn its switch on.", false)]);
        if pictures {
            steps.picture(|sheet, y| draw_row(sheet, y, false));
        }
        steps.note(if spare < Spare::Password {
            "Not in the list? Press + and choose Dhvani in Applications. macOS may ask for your Mac password."
        } else {
            "Not in the list? Press + and choose Dhvani in Applications."
        });
        return steps.y;
    }
    if state.adding {
        steps.say(&[("Press ⓘ beside ", false), ("Dhvani", true), (".", false)]);
    } else {
        steps.say(&[
            ("Press ", false),
            ("+", true),
            (" under the list and pick ", false),
            ("Dhvani", true),
            (".", false),
        ]);
        if pictures {
            steps.picture(draw_add);
        }
        steps.note("Already in the list? Press ⓘ beside it.");
        steps.gap();
        steps.say(&[("Press ", false), ("Choose Apps", true), (".", false)]);
        if pictures {
            steps.picture(draw_choose);
        }
    }
    steps.gap();
    steps.say(&[
        ("Press ", false),
        ("+", true),
        (" and add the apps you write in.", false),
    ]);
    steps.gap();
    steps.say(&[
        ("Change each from ", false),
        ("Ask First", true),
        (" to ", false),
        ("Always", true),
        (", then ", false),
        ("Done", true),
        (".", false),
    ]);
    if spare < Spare::Question {
        steps.note(
            "macOS may ask: Allow “Dhvani” to override system protections so it can control “Mail” at any time?",
        );
    }
    if spare < Spare::Password {
        steps.note("A Mac password, if asked, goes to macOS. Dhvani never sees it.");
    }
    steps.y
}

/// The card for this state, `height` tall, with the drawings where they are wanted. Returns it with where its
/// words end and where the foot begins.
fn lay(
    state: &SetupState,
    way: &InTheWay,
    measure: &dyn Measure,
    system: SystemLook,
    height: f64,
    pictures: bool,
    spare: Spare,
) -> (Drawn<SetupEvent>, f64, f64) {
    let mut sheet: Card = Sheet::new(WIDTH, height, measure);
    let title = if state.adding {
        "Add an app"
    } else {
        "Let it type for you"
    };
    header(&mut sheet, height, title);
    let foot = foot(state, way, system.per_app);
    let mut y = 72.0;
    y += path(&mut sheet, y, system.page) + 10.0;
    if state.adding
        && let Some(app) = &state.missed_app
    {
        let text = match deaf(state, way) {
            None => format!("Nothing was pasted into {app}. Click where you write and say a word."),
            Some(why) => format!("Nothing was pasted into {app}. {why}"),
        };
        y += sheet.text(MARGIN, y, INNER, &text, font(14.0, Weight::Semibold), INK) + 10.0;
    }
    if !state.adding && spare < Spare::Reason {
        if system.per_app {
            y += words(
                &mut sheet,
                MARGIN,
                MUTED,
                y - 1.0,
                0.0,
                INNER,
                13.5,
                &[
                    ("Choose Apps", true),
                    (
                        " keeps Dhvani to the apps you pick. macOS uses strong words on this page.",
                        false,
                    ),
                ],
            ) + 12.0;
        } else {
            y += sheet.text(
                MARGIN,
                y,
                INNER,
                "You do the clicks; this card only shows them.",
                font(13.5, Weight::Regular),
                MUTED,
            ) + 12.0;
        }
    }
    let end = steps(&mut sheet, y, state, system.per_app, pictures, spare);
    let top = draw_foot(&mut sheet, &foot, height);
    (sheet.finish(), end, top)
}

/// The card for this state, on a screen that leaves it `height`. Drawings go before words: they are left out
/// once macOS has said yes, on a short screen, and where the words would not fit beside them. Where the words
/// alone do not fit, the least needed go.
pub(super) fn draw(
    state: &SetupState,
    way: &InTheWay,
    measure: &dyn Measure,
    system: SystemLook,
    height: f64,
) -> Drawn<SetupEvent> {
    let pictures = !may_type(state) && height >= HEIGHT;
    let tries = [
        (pictures, Spare::Nothing),
        (false, Spare::Nothing),
        (false, Spare::Password),
        (false, Spare::Question),
    ];
    for (pictures, spare) in tries {
        let (drawn, end, top) = lay(state, way, measure, system, height, pictures, spare);
        if end <= top - 4.0 {
            return drawn;
        }
    }
    lay(state, way, measure, system, height, false, Spare::Reason).0
}

// --- the window -----------------------------------------------------------------------------------------------

/// A panel that floats above other apps' windows, is dragged by its background, and never becomes the window
/// typed into or makes Dhvani the app in front.
pub(super) fn panel(mtm: MainThreadMarker, content: &NSView) -> Retained<NSPanel> {
    let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, HEIGHT)),
        style,
        NSBackingStoreType::Buffered,
        false,
    );
    // SAFETY: the panel is held by its owner, so closing it must not release it as well.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setTitle(&NSString::from_str("Dhvani: let it type for you"));
    panel.setLevel(NSFloatingWindowLevel);
    // System Settings may open on another Space, or the person may be in a full-screen app.
    panel.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary,
    );
    // It is there while another app is in front: that is what it is for.
    panel.setHidesOnDeactivate(false);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setMovableByWindowBackground(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setContentView(Some(content));
    panel
}

/// Where the card goes on a screen with this much room, in AppKit's coordinates: at the right edge, below the
/// top, as tall as the design or as the room.
pub(super) fn place(visible: NSRect) -> NSRect {
    let height = HEIGHT.min(visible.size.height);
    let below = (visible.size.height - height).min(18.0);
    let right = (visible.size.width - WIDTH).clamp(0.0, 24.0);
    NSRect::new(
        NSPoint::new(
            visible.origin.x + visible.size.width - WIDTH - right,
            visible.origin.y + visible.size.height - below - height,
        ),
        NSSize::new(WIDTH, height),
    )
}
