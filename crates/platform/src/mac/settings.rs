//! The settings window: one page. The left side says whether everything works and holds the box to try it in,
//! the right side holds every choice. The app decides the words and the ticks
//! (`crates/app/src/settings_window.rs`); this draws them and says what was clicked.
//!
//! The controls are drawn here, not AppKit's: its check boxes and pop-up buttons come in the system's accent
//! colour, which is blue by default, and the design has no blue. An unseen `NSButton` over each of them gives the
//! mouse, the keyboard and VoiceOver something to reach (see [`super::sheet`]).

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use dhvani_core::settings_view::{
    LanguageBox, Notice, Popup, PopupItem, SettingsClick, SettingsState, SettingsWindow,
};
use dhvani_core::{Access, Permission};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityAnnouncementKey,
    NSAccessibilityAnnouncementRequestedNotification, NSAccessibilityCheckBoxRole,
    NSAccessibilityGroupRole, NSAccessibilityPopUpButtonRole,
    NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityStaticTextRole, NSApplication,
    NSBackingStoreType, NSButton, NSColorSpace, NSControlStateValueOn, NSEvent,
    NSEventModifierFlags, NSEventType, NSFocusRingType, NSMenu, NSMenuItem, NSResponder, NSView,
    NSWindow, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{
    NSDictionary, NSInteger, NSNotification, NSNumber, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString,
};

mod words;

use super::art::{
    self, COTTON, CREAM, INK, MADDER, MUTED, PAPER, Place, RULE, TILE, WHITE, YELLOW,
};
use super::draw::{self, Canvas, Picture, SystemType};
use super::picture::{self, Backdrop};
use super::scene::{Font, Item, Measure, Rect, Scene, Weight, font, rect};
use super::sheet::{self, Drawn, HEIGHT, LEFT, PutBack, PutBackClick, Sheet, WIDTH, Wiring};

/// The words under the heading and in the calm rows.
const SOFT: u32 = 0xf6e6c8;
/// Around a closed list and a box that is not ticked.
const EDGE: u32 = 0xa8957a;
/// The empty part of a bar on the madder side.
const SUNK: u32 = 0x7d2118;

/// Where the right side's content starts and ends, and where its labels end and its values start.
const CONTENT: f64 = LEFT + 26.0;
const LABELS: f64 = 462.0;
const VALUES: f64 = 476.0;
const RIGHT: f64 = WIDTH - 34.0;
/// The line above the footer. Nothing of the page reaches below it.
const FOOT: f64 = 573.0;
/// The text of the rows and cards on the left.
const TEXT_X: f64 = 61.0;
const TEXT_W: f64 = 251.0;
/// The tree is drawn small at the foot of the left side: its top with and without flowers.
const TREE_TOP: f64 = 462.0;
const LEAF_TOP: f64 = 500.0;
const TRY_H: f64 = 82.0;
/// More boxes than this are listed under "More".
const BOXES: usize = 7;

/// What a click in the window does.
#[derive(Clone, Debug, PartialEq)]
enum Press {
    Say(SettingsClick),
    /// Opens a list under what was clicked.
    List(List),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Key,
    Microphone,
    Listen,
    /// The languages there was no room for.
    More,
}

/// What a screen reader is told a place is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Button,
    Check(bool),
    Pop,
}

/// A box sends the opposite of what it shows, so what it shows can be read from its click.
fn role(press: &Press) -> Role {
    match press {
        Press::List(_) => Role::Pop,
        Press::Say(
            SettingsClick::Language(_, on)
            | SettingsClick::FollowPause(on)
            | SettingsClick::PutBack(on)
            | SettingsClick::LeaveOutFillers(on)
            | SettingsClick::OpenAtLogin(on),
        ) => Role::Check(!on),
        Press::Say(SettingsClick::OpenSettings(Permission::ReadClipboard)) => Role::Check(false),
        Press::Say(_) => Role::Button,
    }
}

type Page<'a> = Sheet<'a, Press>;

// --- the pieces ----------------------------------------------------------------------------------------------

/// The end of `text` that fits in one line of `width`, or the start of it with "…" after.
fn clipped(sheet: &Page, text: &str, letters: Font, width: f64) -> String {
    if sheet.size(text, letters, 10_000.0).0 <= width {
        return text.to_owned();
    }
    let mut shown: String = text.to_owned();
    while shown.pop().is_some() {
        let with = format!("{}…", shown.trim_end());
        if sheet.size(&with, letters, 10_000.0).0 <= width {
            return with;
        }
    }
    "…".to_owned()
}

/// One line of text whose middle is at `mid`. Returns its width.
fn line(
    sheet: &mut Page,
    x: f64,
    mid: f64,
    width: f64,
    text: &str,
    letters: Font,
    colour: u32,
) -> f64 {
    let shown = clipped(sheet, text, letters, width);
    let (w, h) = sheet.size(&shown, letters, width + 2.0);
    sheet.item(Item::Text {
        rect: rect(x, mid - h / 2.0, w + 1.0, h),
        text: shown,
        font: letters,
        colour,
    });
    w
}

/// A label of the right side, ending where the labels end.
fn label(sheet: &mut Page, mid: f64, text: &str) {
    let letters = font(14.0, Weight::Regular);
    let w = sheet.size(text, letters, LABELS - CONTENT).0;
    line(sheet, LABELS - w, mid, w + 1.0, text, letters, MUTED);
}

/// Underlined words that are clicked. Returns their width and height.
#[allow(clippy::too_many_arguments)]
fn link(
    sheet: &mut Page,
    x: f64,
    y: f64,
    text: &str,
    size: f64,
    colour: u32,
    spoken: String,
    press: Press,
) -> (f64, f64) {
    let letters = font(size, Weight::Regular);
    let (w, h) = sheet.size(text, letters, 10_000.0);
    sheet.text(x, y, w + 1.0, text, letters, colour);
    sheet.panel(rect(x, y + h - 1.0, w, 1.0), 0.0, Some(colour), &[]);
    sheet.hit(rect(x - 2.0, y - 1.0, w + 4.0, h + 2.0), spoken, press);
    (w, h)
}

/// A button as wide as its words and `pad` on each side. Returns its width.
#[allow(clippy::too_many_arguments)]
fn button(
    sheet: &mut Page,
    x: f64,
    y: f64,
    height: f64,
    pad: f64,
    text: &str,
    primary: bool,
    spoken: String,
    press: Press,
) -> f64 {
    let letters = font(14.0, Weight::Medium);
    let (w, _) = sheet.size(text, letters, 10_000.0);
    let width = w + 2.0 * pad;
    let at = rect(x, y, width, height);
    let (fill, colour) = if primary {
        (MADDER, PAPER)
    } else {
        (COTTON, INK)
    };
    sheet.panel(at, 8.0, Some(fill), &[(0.0, 1.5, INK)]);
    line(
        sheet,
        x + pad,
        y + height / 2.0,
        w + 1.0,
        text,
        letters,
        colour,
    );
    sheet.hit(at, spoken, press);
    width
}

/// A closed list: what is chosen and the two arrowheads.
#[allow(clippy::too_many_arguments)]
fn closed_list(sheet: &mut Page, x: f64, y: f64, width: f64, list: &Popup, press: Press) {
    let at = rect(x, y, width, 30.0);
    sheet.panel(at, 8.0, Some(WHITE), &[(0.0, 1.0, EDGE)]);
    line(
        sheet,
        x + 13.0,
        y + 15.0,
        width - 42.0,
        &list.shown,
        font(14.0, Weight::Regular),
        INK,
    );
    let arrow = |d: &str| art::Shape {
        cmds: art::path(d),
        fill: None,
        stroke: Some((INK, 1.8)),
    };
    sheet.art(
        x + width - 20.0,
        y + 15.0,
        vec![arrow("M-4 -3L0 -7L4 -3"), arrow("M-4 3L0 7L4 3")],
    );
    sheet.hit(at, list.spoken.clone(), press);
}

/// A check box of 18, grey where it cannot be clicked.
fn check(sheet: &mut Page, x: f64, y: f64, on: bool, enabled: bool) {
    let at = rect(x, y, 18.0, 18.0);
    if on && enabled {
        sheet.panel(at, 5.0, Some(MADDER), &[(0.0, 1.5, INK)]);
    } else if enabled {
        sheet.panel(at, 5.0, Some(WHITE), &[(0.0, 1.5, MUTED)]);
    } else {
        sheet.panel(at, 5.0, Some(art::TRACK), &[(0.0, 1.5, EDGE)]);
    }
    if on {
        let tick = art::Shape {
            cmds: art::path("M4.5 10.5L8.2 14.2L15.5 6.2"),
            fill: None,
            stroke: Some((PAPER, 3.2)),
        };
        sheet.item(Item::Shapes(
            Place::scaled(x + 2.0, y + 2.0, 0.7, 0.7).all(vec![tick]),
        ));
    }
}

/// A box with its words beside it, in a row of 22. `press` None: greyed, it only says something. Returns the
/// height, which is more than a row when the words wrap.
fn tick_row(
    sheet: &mut Page,
    y: f64,
    on: bool,
    words: &str,
    spoken: &str,
    press: Option<Press>,
) -> f64 {
    let letters = font(14.0, Weight::Regular);
    let room = RIGHT - VALUES - 27.0;
    let height = sheet.size(words, letters, room).1.max(22.0);
    check(sheet, VALUES, y + 2.0, on, press.is_some());
    let colour = if press.is_some() { INK } else { MUTED };
    let (w, h) = sheet.size(words, letters, room);
    let top = y + (22.0 - h.min(22.0)) / 2.0;
    sheet.text(VALUES + 27.0, top, w + 1.0, words, letters, colour);
    if let Some(press) = press {
        sheet.hit(rect(VALUES, y, 27.0 + w, height), spoken, press);
    }
    height
}

/// The round-cornered rectangle as dashes, for a language whose files are not here.
fn dashed(at: Rect, radius: f64) -> Vec<art::Shape> {
    let stroke = |cmds| art::Shape {
        cmds,
        fill: None,
        stroke: Some((INK, 1.5)),
    };
    let (left, top) = (at.x + 0.75, at.y + 0.75);
    let (right, bottom) = (at.x + at.w - 0.75, at.y + at.h - 0.75);
    let r = radius - 0.75;
    let mut shapes = Vec::new();
    let mut run = |from: (f64, f64), to: (f64, f64)| {
        let length = (to.0 - from.0).hypot(to.1 - from.1);
        let step = |at: f64| {
            let part = at / length;
            art::Pt(
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            )
        };
        let mut done = 2.0;
        while done + 3.0 <= length {
            shapes.push(stroke(vec![
                art::Cmd::Move(step(done)),
                art::Cmd::Line(step(done + 3.0)),
            ]));
            done += 6.5;
        }
    };
    run((left + r, top), (right - r, top));
    run((right, top + r), (right, bottom - r));
    run((right - r, bottom), (left + r, bottom));
    run((left, bottom - r), (left, top + r));
    // A short dash round each corner: the middle of its quarter circle.
    let k = r * 0.5523;
    for (cx, cy, sx, sy) in [
        (left + r, top + r, -1.0, -1.0),
        (right - r, top + r, 1.0, -1.0),
        (right - r, bottom - r, 1.0, 1.0),
        (left + r, bottom - r, -1.0, 1.0),
    ] {
        shapes.push(stroke(vec![
            art::Cmd::Move(art::Pt(cx + sx * r, cy)),
            art::Cmd::Curve(
                art::Pt(cx + sx * r, cy + sy * k),
                art::Pt(cx + sx * k, cy + sy * r),
                art::Pt(cx, cy + sy * r),
            ),
        ]));
    }
    shapes
}

fn chip_font(it: &LanguageBox) -> Font {
    let weight = if it.on && it.ready {
        Weight::Semibold
    } else {
        Weight::Medium
    };
    font(15.0, weight)
}

fn chip_width(sheet: &Page, it: &LanguageBox) -> f64 {
    50.0 + sheet.size(&it.name, chip_font(it), 10_000.0).0
}

fn chip(sheet: &mut Page, x: f64, y: f64, it: &LanguageBox) {
    let width = chip_width(sheet, it);
    let at = rect(x, y, width, 34.0);
    if !it.ready {
        sheet.panel(at, 9.0, Some(WHITE), &[]);
        sheet.item(Item::Shapes(dashed(at, 9.0)));
    } else if it.on {
        sheet.panel(at, 9.0, Some(TILE), &[(0.0, 1.5, INK)]);
    } else {
        sheet.panel(at, 9.0, Some(WHITE), &[(0.0, 1.5, EDGE)]);
    }
    check(sheet, x + 10.5, y + 8.0, it.on, true);
    line(
        sheet,
        x + 36.5,
        y + 17.0,
        width - 46.0,
        &it.name,
        chip_font(it),
        INK,
    );
    let mut spoken = it.lang.english_name().to_owned();
    if !it.ready {
        spoken.push_str(", not downloaded");
    }
    let press = Press::Say(SettingsClick::Language(it.lang, !it.on));
    sheet.hit(at, spoken, press);
}

/// Where each of these widths goes in rows of the values' width: the row and the left edge.
fn flow(widths: &[f64]) -> Vec<(usize, f64)> {
    let (mut row, mut x) = (0, VALUES);
    widths
        .iter()
        .map(|&width| {
            if x > VALUES && x + width > RIGHT {
                row += 1;
                x = VALUES;
            }
            let at = (row, x);
            x += width + 8.0;
            at
        })
        .collect()
}

const ADD: &str = "Add…";
const MORE: &str = "More…";

/// How many of the languages get a box: all of them when they and "Add" fit in two rows.
fn boxes_shown(sheet: &Page, languages: &[LanguageBox]) -> usize {
    let text = |words| sheet.size(words, font(15.0, Weight::Medium), 10_000.0).0 + 32.0;
    let fits = |count: usize, more: bool| {
        let mut widths: Vec<f64> = languages[..count]
            .iter()
            .map(|it| chip_width(sheet, it))
            .collect();
        if more {
            widths.push(text(MORE));
        }
        widths.push(text(ADD));
        flow(&widths).last().is_some_and(|&(row, _)| row < 2)
    };
    if languages.len() <= BOXES && fits(languages.len(), false) {
        return languages.len();
    }
    (0..=languages.len().min(BOXES))
        .rev()
        .find(|&count| fits(count, true))
        .unwrap_or(0)
}

/// The boxes of "I speak" from `y`. Returns their height.
fn languages(sheet: &mut Page, y: f64, state: &SettingsState) -> f64 {
    let shown = boxes_shown(sheet, &state.languages);
    let letters = font(15.0, Weight::Medium);
    let mut words: Vec<(&str, &str, Press)> = Vec::new();
    if shown < state.languages.len() {
        words.push((MORE, "More languages", Press::List(List::More)));
    }
    words.push((
        ADD,
        "Add a language",
        Press::Say(SettingsClick::AddLanguage),
    ));
    let mut widths: Vec<f64> = state.languages[..shown]
        .iter()
        .map(|it| chip_width(sheet, it))
        .collect();
    widths.extend(
        words
            .iter()
            .map(|(text, ..)| sheet.size(text, letters, 10_000.0).0 + 32.0),
    );
    let places = flow(&widths);
    for (it, &(row, x)) in state.languages[..shown].iter().zip(&places) {
        chip(sheet, x, y + row as f64 * 42.0, it);
    }
    let mut rows = 1;
    for ((text, spoken, press), (&(row, x), &width)) in words
        .into_iter()
        .zip(places.iter().zip(&widths).skip(shown))
    {
        let at = rect(x, y + row as f64 * 42.0, width, 34.0);
        sheet.panel(at, 9.0, Some(COTTON), &[(0.0, 1.5, INK)]);
        line(
            sheet,
            x + 16.0,
            at.y + 17.0,
            width - 30.0,
            text,
            letters,
            INK,
        );
        sheet.hit(at, spoken, press);
        rows = rows.max(row + 1);
    }
    let last = places.iter().map(|p| p.0 + 1).max().unwrap_or(1);
    34.0 + (rows.max(last) - 1) as f64 * 42.0
}

// --- the left side -------------------------------------------------------------------------------------------

/// How a button or link of a card or row is read out: its words, and what it is about.
fn spoken_of(button: &str, notice: &Notice) -> String {
    format!("{}, {}", button.trim_end_matches('…'), notice.title)
}

fn press_of(click: &SettingsClick) -> Press {
    match click {
        SettingsClick::ChooseKey => Press::List(List::Key),
        click => Press::Say(click.clone()),
    }
}

fn body_font() -> Font {
    Font {
        spacing: 2.0,
        ..font(13.0, Weight::Regular)
    }
}

/// The room inside a card above and below its content: less when there is much to fit.
fn card_pads(tight: bool) -> (f64, f64, f64) {
    if tight {
        (8.0, 6.0, 9.0)
    } else {
        (12.0, 8.0, 13.0)
    }
}

fn card_height(sheet: &Page, card: &Notice, tight: bool) -> f64 {
    let (above, between, below) = card_pads(tight);
    let body = sheet.size(&card.body, body_font(), TEXT_W).1;
    let button = if card.button.is_some() {
        between + 28.0
    } else {
        0.0
    };
    above + 21.0 + body + button + below
}

fn card(sheet: &mut Page, y: f64, card: &Notice, tight: bool) -> f64 {
    let height = card_height(sheet, card, tight);
    let (above, between, _) = card_pads(tight);
    sheet.panel(
        rect(15.0, y, LEFT - 30.0, height),
        12.0,
        Some(PAPER),
        &[(0.0, 2.0, INK), (5.0, 1.0, YELLOW)],
    );
    let stem = art::Shape {
        cmds: art::path("M39 0L39 9"),
        fill: None,
        stroke: Some((INK, 2.0)),
    };
    sheet.art(0.0, y + above + 16.0, vec![stem]);
    sheet.item(Item::Shapes(art::bud(
        39.0,
        y + above + 17.0,
        -90.0,
        16.0,
        YELLOW,
        1.4,
    )));
    let title = font(15.0, Weight::Semibold);
    line(
        sheet,
        TEXT_X,
        y + above + 9.0,
        TEXT_W,
        &card.title,
        title,
        INK,
    );
    let top = y + above + 21.0;
    let body = sheet.text(TEXT_X, top, TEXT_W, &card.body, body_font(), MUTED);
    if let Some((words, click)) = &card.button {
        button(
            sheet,
            TEXT_X,
            top + body + between,
            28.0,
            15.0,
            words,
            true,
            spoken_of(words, card),
            press_of(click),
        );
    }
    height
}

fn row_height(sheet: &Page, row: &Notice) -> f64 {
    let body = sheet.size(&row.body, body_font(), TEXT_W).1;
    let bar = if row.bar.is_some() { 14.0 } else { 0.0 };
    let link = if row.button.is_some() { 20.0 } else { 0.0 };
    21.0 + body + bar + link
}

fn calm_row(sheet: &mut Page, y: f64, row: &Notice) -> f64 {
    sheet.art(28.0, y - 1.0, art::bloom(22.0));
    let title = font(15.0, Weight::Semibold);
    line(sheet, TEXT_X, y + 9.0, TEXT_W, &row.title, title, PAPER);
    let mut below = y + 21.0;
    below += sheet.text(TEXT_X, below, TEXT_W, &row.body, body_font(), SOFT);
    if let Some((done, total)) = row.bar {
        sheet.panel(rect(TEXT_X, below + 5.0, TEXT_W, 7.0), 3.5, Some(SUNK), &[]);
        let part = if total == 0 {
            0.0
        } else {
            (done as f64 / total as f64).clamp(0.0, 1.0)
        };
        if part > 0.0 {
            sheet.panel(
                rect(TEXT_X, below + 5.0, TEXT_W * part, 7.0),
                3.5,
                Some(YELLOW),
                &[],
            );
        }
        below += 14.0;
    }
    if let Some((words, click)) = &row.button {
        link(
            sheet,
            TEXT_X,
            below + 3.0,
            words,
            13.0,
            PAPER,
            spoken_of(words, row),
            press_of(click),
        );
    }
    row_height(sheet, row)
}

/// Which of the calm rows are shown in `room`, by position. Those that offer something to do go in first; they are
/// shown in their own order.
fn rows_that_fit(heights: &[f64], offers: &[bool], room: f64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..heights.len()).collect();
    order.sort_by_key(|&i| !offers[i]);
    let mut used = 0.0;
    let mut shown: Vec<usize> = order
        .into_iter()
        .filter(|&i| {
            let fits = used + heights[i] + 14.0 <= room;
            if fits {
                used += heights[i] + 14.0;
            }
            fits
        })
        .collect();
    shown.sort_unstable();
    shown
}

fn left(sheet: &mut Page, state: &SettingsState) {
    sheet.panel(rect(0.0, 0.0, LEFT, HEIGHT), 0.0, Some(MADDER), &[]);
    let heading = font(28.0, Weight::Semibold);
    let mut y = 54.0;
    y += sheet.text(28.0, y, 296.0, &state.heading, heading, PAPER) + 4.0;
    if let Some(sentence) = &state.sentence {
        let letters = font(14.0, Weight::Regular);
        y += sheet.text(28.0, y, 292.0, sentence, letters, SOFT);
    }
    let top = (y + 20.0).max(134.0);

    // With three cards there is no room for the tree or for what is well.
    let mut tree = state.cards.len() < 3;
    let tree_top = if state.ready { TREE_TOP } else { LEAF_TOP };
    let box_room = if state.try_box.is_some() {
        TRY_H + 16.0
    } else {
        0.0
    };
    let cards_room = |sheet: &Page, tight: bool| {
        let gap = if tight { 8.0 } else { 16.0 };
        state
            .cards
            .iter()
            .map(|c| card_height(sheet, c, tight) + gap)
            .sum::<f64>()
    };
    let tight = top + cards_room(sheet, false) + box_room > HEIGHT - 4.0;
    let limit = if tree { tree_top - 6.0 } else { HEIGHT - 4.0 };
    tree &= top + cards_room(sheet, tight) + box_room <= limit + 8.0;

    let mut y = if tight { top.min(128.0) } else { top };
    for it in &state.cards {
        y += card(sheet, y, it, tight) + if tight { 8.0 } else { 16.0 };
    }
    if state.cards.len() < 3 {
        let heights: Vec<f64> = state.rows.iter().map(|r| row_height(sheet, r)).collect();
        let offers: Vec<bool> = state
            .rows
            .iter()
            .map(|r| r.button.is_some() || r.bar.is_some())
            .collect();
        let end = if tree { tree_top - 6.0 } else { HEIGHT - 8.0 };
        for i in rows_that_fit(&heights, &offers, end - y - box_room + 16.0) {
            y += calm_row(sheet, y, &state.rows[i]) + 14.0;
        }
    }
    words::try_box(sheet, y, state);
    if tree {
        let stage = if state.ready { 3 } else { 2 };
        let scale = 170.0 / 568.0;
        let shapes = art::tree(stage, LEFT, HEIGHT);
        sheet.item(Item::Shapes(
            Place::scaled(119.0, 462.0 - 58.0 * scale, scale, scale).all(shapes),
        ));
    }
}

// --- the right side ------------------------------------------------------------------------------------------

fn rule(sheet: &mut Page, y: f64) {
    sheet.panel(rect(CONTENT, y, RIGHT - CONTENT, 1.0), 0.0, Some(RULE), &[]);
}

/// Every choice, with `gap` between the rows. Returns where it ends.
fn choices(sheet: &mut Page, state: &SettingsState, gap: f64) -> f64 {
    let small = font(12.5, Weight::Regular);
    let room = RIGHT - VALUES;
    let title = font(20.0, Weight::Semibold);
    line(sheet, VALUES, 47.0, room, "Settings", title, INK);
    let mut y: f64 = 78.0;
    if let Some(note) = &state.note {
        let letters = font(12.5, Weight::Medium);
        let h = sheet.size(note, letters, RIGHT - CONTENT).1.min(32.0);
        let top = if h > 16.0 { 60.0 } else { 64.0 };
        sheet.text(CONTENT, top, RIGHT - CONTENT, note, letters, MADDER);
        y = y.max(top + h + 6.0);
    }

    label(sheet, y + 15.0, "Key");
    closed_list(sheet, VALUES, y, 190.0, &state.key, Press::List(List::Key));
    y += 34.0;
    const HOLD: &str = "Hold to talk, double-tap for hands-free. One key for every language.";
    y += sheet.text(VALUES, y, room, HOLD, small, MUTED);
    if let Some(note) = &state.key_note {
        y += 2.0;
        let letters = font(12.5, Weight::Medium);
        let (w, h) = sheet.size(&note.body, letters, room);
        sheet.text(VALUES, y, room, &note.body, letters, MADDER);
        if let Some((words, click)) = &note.button {
            // After the words where there is room, else under them.
            let need = sheet.size(words, small, room).0;
            let (x, at) = if w + 8.0 + need <= room {
                (VALUES + w + 8.0, y)
            } else {
                (VALUES, y + h)
            };
            // The card on the left has a button of the same words: the two are told apart by where they are.
            let spoken = format!("{}, under Key", words.trim_end_matches('…'));
            let (_, high) = link(sheet, x, at, words, 12.5, MADDER, spoken, press_of(click));
            y = at + high;
        } else {
            y += h;
        }
    }
    y += gap;

    label(sheet, y + 15.0, "Microphone");
    closed_list(
        sheet,
        VALUES,
        y,
        330.0,
        &state.microphone,
        Press::List(List::Microphone),
    );
    y += 30.0 + gap;
    rule(sheet, y);
    y += 1.0 + gap;

    label(sheet, y + 17.0, "I speak");
    y += languages(sheet, y, state) + gap;
    label(sheet, y + 15.0, "Listen for");
    closed_list(
        sheet,
        VALUES,
        y,
        190.0,
        &state.listen,
        Press::List(List::Listen),
    );
    y += 30.0 + gap - 2.0;
    let follow = "Follow a change of language at a pause";
    y += tick_row(
        sheet,
        y,
        state.follow_pause,
        follow,
        follow,
        Some(Press::Say(SettingsClick::FollowPause(!state.follow_pause))),
    ) + gap;
    rule(sheet, y);
    y += 1.0 + gap + 1.0;

    label(sheet, y + 11.0, "Your text");
    let put_back = PutBack::of(state.restore_clipboard, state.read_clipboard);
    let press = Press::Say(match put_back.click {
        PutBackClick::Set(on) => SettingsClick::PutBack(on),
        PutBackClick::OpenSettings => SettingsClick::OpenSettings(Permission::ReadClipboard),
    });
    let denied = state.read_clipboard == Access::Denied;
    // Refused, the box says so in the line under it, and the way to the page is a link of its own.
    let explain = if denied {
        "macOS does not let Dhvani read your clipboard."
    } else {
        put_back.explain
    };
    let spoken = format!("{}. {explain}", PutBack::TITLE);
    y += tick_row(sheet, y, put_back.on, PutBack::TITLE, &spoken, Some(press));
    let under = VALUES + 27.0;
    let (w, h) = sheet.size(explain, small, RIGHT - under);
    sheet.text(under, y, RIGHT - under, explain, small, MUTED);
    if denied {
        let words = "Show Me How…";
        let need = sheet.size(words, small, room).0;
        let (x, at) = if w + 8.0 + need <= RIGHT - under {
            (under + w + 8.0, y)
        } else {
            (under, y + h)
        };
        let press = Press::Say(SettingsClick::ShowMeHow {
            what: Permission::ReadClipboard,
            adding: false,
        });
        let spoken = "Show Me How, Put back what I had copied".to_owned();
        let (_, high) = link(sheet, x, at, words, 12.5, MADDER, spoken, press);
        y = at + high;
    } else {
        y += h;
    }
    y += gap - 4.0;
    let fillers = "Leave out “um” and “uh” in English";
    y += tick_row(
        sheet,
        y,
        state.remove_fillers,
        fillers,
        fillers,
        Some(Press::Say(SettingsClick::LeaveOutFillers(
            !state.remove_fillers,
        ))),
    ) + gap
        - 4.0;

    label(sheet, y + 15.0, "Dictionary");
    let letters = font(14.0, Weight::Regular);
    let count = line(
        sheet,
        VALUES,
        y + 15.0,
        120.0,
        &state.dictionary,
        letters,
        INK,
    );
    let edit = VALUES + count + 24.0;
    let width = button(
        sheet,
        edit,
        y,
        30.0,
        14.0,
        "Edit…",
        false,
        "Edit dictionary".to_owned(),
        Press::Say(SettingsClick::EditDictionary),
    );
    let after = edit + width + 14.0;
    line(
        sheet,
        after,
        y + 15.0,
        RIGHT - after,
        "Names and terms to get right.",
        small,
        MUTED,
    );
    y += 30.0;
    if let Some(ignored) = &state.ignored_words {
        y += 3.0;
        let letters = font(12.5, Weight::Medium);
        y += sheet.text(VALUES, y, room, ignored, letters, MADDER);
    }
    y += gap;
    rule(sheet, y);
    y += 1.0 + gap;

    label(sheet, y + 11.0, "Startup");
    let login = "Open at login";
    let press = state
        .login
        .map(|on| Press::Say(SettingsClick::OpenAtLogin(!on)));
    y += tick_row(sheet, y, state.login.unwrap_or(false), login, login, press);
    if let Some(note) = &state.login_note {
        let letters = font(12.5, Weight::Medium);
        y += sheet.text(under, y + 1.0, RIGHT - under, note, letters, MADDER) + 1.0;
    }
    y
}

fn footer(sheet: &mut Page, state: &SettingsState) {
    rule(sheet, FOOT);
    let small = font(12.5, Weight::Regular);
    let mid = 603.0;
    let mut x = CONTENT + line(sheet, CONTENT, mid, 200.0, &state.version, small, MUTED) + 32.0;
    let links = [
        (
            state.whats_new,
            "What's New…",
            "What's new",
            SettingsClick::WhatsNew,
        ),
        (
            state.licences,
            "Licences…",
            "Licences",
            SettingsClick::Licences,
        ),
        (
            true,
            "Settings File…",
            "Settings file",
            SettingsClick::SettingsFile,
        ),
    ];
    for (there, words, spoken, click) in links {
        if !there {
            continue;
        }
        let h = sheet.size(words, small, 10_000.0).1;
        let (w, _) = link(
            sheet,
            x,
            mid - h / 2.0,
            words,
            12.5,
            MUTED,
            spoken.to_owned(),
            Press::Say(click),
        );
        x += w + 16.0;
    }
    const QUIT: &str = "Quit Dhvani";
    let width = sheet.size(QUIT, font(14.0, Weight::Medium), 10_000.0).0 + 30.0;
    button(
        sheet,
        RIGHT - width,
        mid - 15.0,
        30.0,
        15.0,
        QUIT,
        false,
        QUIT.to_owned(),
        Press::Say(SettingsClick::Quit),
    );
}

/// Everything the window draws for this state. `dots`: the three buttons of the title bar, for a picture, since
/// a window draws its own. The order of the hits is the order Tab goes in.
fn scene(state: &SettingsState, measure: &dyn Measure, dots: bool) -> Drawn<Press> {
    // How close the rows of the right side must be for the page to end above the footer.
    let gap = [13.0, 9.0, 6.0]
        .into_iter()
        .find(|&gap| choices(&mut Sheet::new(WIDTH, HEIGHT, measure), state, gap) <= FOOT - 8.0)
        .unwrap_or(4.0);
    let mut sheet = Sheet::new(WIDTH, HEIGHT, measure);
    sheet.panel(rect(0.0, 0.0, WIDTH, HEIGHT), 0.0, Some(CREAM), &[]);
    left(&mut sheet, state);
    if dots {
        // Close only: the window cannot be minimised or enlarged, and macOS shows the two greyed.
        for (i, colour) in [0xff5f57, 0xd9cfbc, 0xd9cfbc].into_iter().enumerate() {
            let x = 20.0 + i as f64 * 21.0;
            sheet.panel(rect(x, 18.0, 13.0, 13.0), 6.5, Some(colour), &[]);
        }
    }
    choices(&mut sheet, state, gap);
    footer(&mut sheet, state);
    sheet.finish()
}

/// Writes a picture of the window in this state.
pub fn render_png(
    mtm: MainThreadMarker,
    state: &SettingsState,
    to: &Path,
) -> Result<Picture, String> {
    draw::render_png(mtm, scene(state, &SystemType, true).scene, to)
}

// --- the window ----------------------------------------------------------------------------------------------

/// The lines of an open list: what the item with tag `i` asks for is at `i`.
fn lines_of(state: &SettingsState, list: List, shown: usize) -> Vec<PopupItem> {
    match list {
        List::Key => state.key.items.clone(),
        List::Microphone => state.microphone.items.clone(),
        List::Listen => state.listen.items.clone(),
        List::More => state
            .languages
            .iter()
            .skip(shown)
            .map(|it| PopupItem::Choice {
                label: it.name.clone(),
                on: it.on,
                click: SettingsClick::Language(it.lang, !it.on),
            })
            .collect(),
    }
}

/// What the buttons and the window's delegate share with [`MacSettingsWindow`].
struct Target {
    say: Rc<dyn Fn(SettingsClick)>,
    state: RefCell<Option<SettingsState>>,
    wiring: RefCell<Wiring<Press>>,
    /// The window's view: it holds the picture and, above it, the unseen buttons.
    surface: Retained<Surface>,
    picture: Retained<Backdrop>,
    buttons: RefCell<Vec<Retained<NSButton>>>,
    /// What the lines of the list that is open ask for.
    open: RefCell<Vec<SettingsClick>>,
    /// The button the keyboard is on.
    focused: Cell<Option<usize>>,
    /// What a screen reader finds where the box to try it is.
    tried: RefCell<Option<Retained<NSView>>>,
    /// Set while the program closes the window itself, which is not the person closing it.
    closing: Cell<bool>,
}

// The window is not drawn by a view of our own. A view that painted it was given drawing buffers in graphics
// memory at every redraw: the app went from 32 MB to 255 MB in twenty redraws, and to 455 MB with a long
// dictation. So the page is painted into memory of our own and handed to a layer (see `picture`).
define_class!(
    // SAFETY:
    // - NSView allows subclasses that override `isFlipped`.
    // - `Surface` does not implement `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniSettingsSurface"]
    struct Surface;

    impl Surface {
        // The buttons are laid out from the top, as the drawing is.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

define_class!(
    // SAFETY:
    // - NSObject asks nothing of its subclasses.
    // - `Controller` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniSettingsController"]
    #[ivars = Target]
    struct Controller;

    impl Controller {
        #[unsafe(method(clicked:))]
        fn clicked(&self, sender: &NSButton) {
            self.click(sender);
        }

        #[unsafe(method(picked:))]
        fn picked(&self, sender: &NSMenuItem) {
            let click = usize::try_from(sender.tag())
                .ok()
                .and_then(|i| self.ivars().open.borrow().get(i).cloned());
            if let Some(click) = click {
                (self.ivars().say)(click);
            }
        }
    }

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSWindowDelegate for Controller {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _notification: &NSNotification) {
            if !self.ivars().closing.get() {
                (self.ivars().say)(SettingsClick::Closed);
            }
        }

        // Moved to a screen with other pixels to the point.
        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn window_did_change_backing(&self, _notification: &NSNotification) {
            self.redraw();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _notification: &NSNotification) {
            (self.ivars().say)(SettingsClick::Front);
        }

        // Sent after every event: the only word there is of the keyboard moving to another button.
        #[unsafe(method(windowDidUpdate:))]
        fn window_did_update(&self, _notification: &NSNotification) {
            self.follow_focus();
        }
    }
);

impl Controller {
    fn new(
        mtm: MainThreadMarker,
        say: Rc<dyn Fn(SettingsClick)>,
        surface: Retained<Surface>,
        picture: Retained<Backdrop>,
    ) -> Retained<Self> {
        let this = Controller::alloc(mtm).set_ivars(Target {
            say,
            state: RefCell::new(None),
            wiring: RefCell::default(),
            surface,
            picture,
            buttons: RefCell::new(Vec::new()),
            open: RefCell::new(Vec::new()),
            focused: Cell::new(None),
            tried: RefCell::new(None),
            closing: Cell::new(false),
        });
        // SAFETY: `init` of NSObject, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }

    fn click(&self, sender: &NSButton) {
        // Copied out, so that nothing is borrowed while the click is acted on.
        let press = usize::try_from(sender.tag())
            .ok()
            .and_then(|i| self.ivars().wiring.borrow().click(i));
        match press {
            Some(Press::Say(click)) => (self.ivars().say)(click),
            Some(Press::List(list)) => {
                // Held on to: a redraw while the list is open may take the button away.
                let under = sender.retain();
                let menu = self.menu(list);
                let below = NSPoint::new(0.0, under.bounds().size.height + 4.0);
                menu.popUpMenuPositioningItem_atLocation_inView(None, below, Some(&under));
            }
            None => {}
        }
    }

    /// The list, built as it is opened.
    fn menu(&self, list: List) -> Retained<NSMenu> {
        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        let items = self.ivars().state.borrow().as_ref().map(|state| {
            let shown = boxes_shown(&Sheet::new(WIDTH, HEIGHT, &SystemType), &state.languages);
            lines_of(state, list, shown)
        });
        let mut asks = Vec::new();
        for item in items.unwrap_or_default() {
            match item {
                PopupItem::Separator => menu.addItem(&NSMenuItem::separatorItem(mtm)),
                PopupItem::Note(words) => {
                    // SAFETY: no action, so nothing is sent; such an item is greyed.
                    unsafe {
                        menu.addItemWithTitle_action_keyEquivalent(
                            &NSString::from_str(&words),
                            None,
                            &NSString::new(),
                        );
                    }
                }
                PopupItem::Choice { label, on, click } => {
                    // SAFETY: `picked:` is a method of this object taking the item.
                    let line = unsafe {
                        menu.addItemWithTitle_action_keyEquivalent(
                            &NSString::from_str(&label),
                            Some(sel!(picked:)),
                            &NSString::new(),
                        )
                    };
                    line.setTag(isize::try_from(asks.len()).unwrap_or(-1));
                    // SAFETY: the target outlives the menu, which lives only until it is dismissed.
                    unsafe { line.setTarget(Some(self)) };
                    if on {
                        line.setState(NSControlStateValueOn);
                    }
                    asks.push(click);
                }
            }
        }
        self.ivars().open.replace(asks);
        menu
    }

    /// The madder ring round the button the keyboard is on: AppKit's own would be in the accent colour.
    fn follow_focus(&self) {
        let Some(window) = self.ivars().surface.window() else {
            return;
        };
        let first: Option<Retained<NSResponder>> = window.firstResponder();
        let Ok(buttons) = self.ivars().buttons.try_borrow() else {
            return;
        };
        let at = first.and_then(|first| {
            buttons
                .iter()
                .position(|b| std::ptr::addr_eq(Retained::as_ptr(b), Retained::as_ptr(&first)))
        });
        drop(buttons);
        if at != self.ivars().focused.get() {
            self.ivars().focused.set(at);
            self.redraw();
        }
    }

    fn redraw(&self) {
        let Some(state) = self.ivars().state.borrow().clone() else {
            return;
        };
        let Drawn { mut scene, clicks } = scene(&state, &SystemType, false);
        let ivars = self.ivars();
        ivars
            .surface
            .setAccessibilityLabel(Some(&words::page_label(&scene)));
        let roles: Vec<Role> = clicks.iter().map(role).collect();
        let held = ivars
            .focused
            .get()
            .and_then(|i| words_of(&ivars.buttons.borrow(), i));
        let changed = ivars.wiring.borrow_mut().take(&scene.hits, clicks);
        if changed {
            let old = ivars.buttons.take();
            // The shared code lays the buttons on a canvas. This one is never shown: they are moved to the
            // surface, where the same places are the same places.
            let staging = Canvas::new(
                self.mtm(),
                Scene {
                    width: WIDTH,
                    height: HEIGHT,
                    ..Scene::default()
                },
            );
            // SAFETY: `clicked:` is a method of this object taking the button, and this object lives as long as
            // the window that holds the surface the buttons end up on.
            let buttons =
                unsafe { sheet::place_buttons(&staging, &scene.hits, self, sel!(clicked:), old) };
            for button in &buttons {
                ivars.surface.addSubview(button);
            }
            for (i, button) in buttons.iter().enumerate() {
                button.setFocusRingType(NSFocusRingType::None);
                // Tab goes round in the order the places were made.
                if let Some(next) = buttons.get((i + 1) % buttons.len()) {
                    // SAFETY: both are views of this window, and both are held in `buttons` until the next
                    // drawing takes them away together.
                    unsafe { button.setNextKeyView(Some(next)) };
                }
            }
            ivars.buttons.replace(buttons);
            // The keyboard stays on what it was on, though its button is new.
            if let Some(words) = held {
                let at = scene.hits.iter().position(|hit| hit.label == words);
                ivars.focused.set(at);
                let again = at.and_then(|i| ivars.buttons.borrow().get(i).cloned());
                if let (Some(window), Some(again)) = (ivars.surface.window(), again) {
                    window.makeFirstResponder(Some(&again));
                }
            }
        }
        for (button, role) in ivars.buttons.borrow().iter().zip(roles) {
            describe(button, role);
        }
        self.describe_box(&state, &scene);
        if let Some(hit) = ivars.focused.get().and_then(|i| scene.hits.get(i)) {
            let at = rect(
                hit.rect.x - 3.0,
                hit.rect.y - 3.0,
                hit.rect.w + 6.0,
                hit.rect.h + 6.0,
            );
            // Madder would not be seen on the madder side.
            let colour = if at.x + 3.0 < LEFT { WHITE } else { MADDER };
            scene.items.push(Item::Panel {
                rect: at,
                radius: 10.0,
                fill: None,
                rings: vec![super::scene::Ring {
                    inset: 0.0,
                    width: 2.5,
                    colour,
                }],
                shadow: false,
            });
        }
        self.paint(scene);
    }

    /// Paints the scene at the pixels of the screen the window is on.
    fn paint(&self, scene: Scene) {
        let ivars = self.ivars();
        let scale = ivars
            .surface
            .window()
            .map_or(2.0, |window| window.backingScaleFactor());
        objc2::rc::autoreleasepool(|_| match picture::painted(self.mtm(), scene, scale) {
            Ok(image) => ivars.picture.show(image),
            Err(error) => tracing::warn!(%error, "the settings window could not be painted"),
        });
    }

    /// The box to try it is not a button, so it has an element of its own for a screen reader.
    fn describe_box(&self, state: &SettingsState, scene: &Scene) {
        if let Some(old) = self.ivars().tried.take() {
            old.removeFromSuperview();
        }
        let Some(it) = &state.try_box else {
            return;
        };
        let at = scene.items.iter().find_map(|item| match item {
            Item::Panel { rect, .. } if rect.h == TRY_H && rect.w == 308.0 => Some(*rect),
            _ => None,
        });
        let Some(at) = at else {
            return;
        };
        let frame = NSRect::new(NSPoint::new(at.x, at.y), NSSize::new(at.w, at.h));
        let view = NSView::initWithFrame(NSView::alloc(self.mtm()), frame);
        view.setAccessibilityElement(true);
        // SAFETY: an immutable string exported by AppKit.
        view.setAccessibilityRole(Some(unsafe { NSAccessibilityStaticTextRole }));
        view.setAccessibilityLabel(Some(&words::box_label(it)));
        self.ivars().surface.addSubview(&view);
        self.ivars().tried.replace(Some(view));
    }
}

/// The words of the button at `i`.
fn words_of(buttons: &[Retained<NSButton>], i: usize) -> Option<String> {
    buttons
        .get(i)
        .and_then(|b| b.accessibilityLabel())
        .map(|words| words.to_string())
}

fn describe(button: &NSButton, role: Role) {
    // SAFETY: the role names are immutable strings exported by AppKit, and a check box takes a number.
    unsafe {
        match role {
            Role::Button => {}
            Role::Pop => button.setAccessibilityRole(Some(NSAccessibilityPopUpButtonRole)),
            Role::Check(on) => {
                button.setAccessibilityRole(Some(NSAccessibilityCheckBoxRole));
                button.setAccessibilityValue(Some(&NSNumber::new_bool(on)));
            }
        }
    }
}

/// Has VoiceOver say these words now.
fn announce(window: &NSWindow, words: &str) {
    let words = NSString::from_str(words);
    let value: &AnyObject = &words;
    // SAFETY: the keys and the notification are immutable strings exported by AppKit, and the announcement is a
    // string, which is what the key asks for.
    unsafe {
        let info = NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey], &[value]);
        NSAccessibilityPostNotificationWithUserInfo(
            window,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&info),
        );
    }
}

/// [`SettingsWindow`] on a Mac. Main thread only.
pub struct MacSettingsWindow {
    /// Made when the window is wanted and let go once it has closed: a window that lives holds its picture, and
    /// the app has 250 MB for everything (checks app/68 and app/92).
    made: Option<Made>,
    say: Rc<dyn Fn(SettingsClick)>,
    mtm: MainThreadMarker,
}

/// The window and what draws and answers for it.
struct Made {
    window: Retained<NSWindow>,
    controller: Retained<Controller>,
}

impl MacSettingsWindow {
    /// `say` gets what is clicked. It must only leave a message: it can run while [`SettingsWindow::open`] is
    /// still on the stack.
    pub fn new(mtm: MainThreadMarker, say: impl Fn(SettingsClick) + 'static) -> MacSettingsWindow {
        MacSettingsWindow {
            made: None,
            say: Rc::new(say),
            mtm,
        }
    }

    fn set(&mut self, state: &SettingsState) -> &Made {
        let (mtm, say) = (self.mtm, &self.say);
        let made = self.made.get_or_insert_with(|| Made::new(mtm, say.clone()));
        made.controller.ivars().state.replace(Some(state.clone()));
        made.controller.redraw();
        made
    }

    /// For the checks: lays `state` out without showing the window, and clicks what is read out as `spoken`, or
    /// starts with it, as the mouse would. False: there is no such thing, or it opens a list
    /// ([`pick_unseen`](Self::pick_unseen) chooses from one).
    pub fn click_unseen(&mut self, state: &SettingsState, spoken: &str) -> bool {
        let ivars = self.set(state).controller.ivars();
        let found = ivars
            .wiring
            .borrow()
            .find(|words, press| words.starts_with(spoken) && !matches!(press, Press::List(_)));
        let Some(button) = found.and_then(|i| ivars.buttons.borrow().get(i).cloned()) else {
            return false;
        };
        // SAFETY: the button's target and action were set for it, and there is no sender to be wrong.
        unsafe { button.performClick(None) };
        true
    }

    /// For the checks: chooses the line reading `choice` in the list that is read out as `spoken`, without
    /// opening it on screen. False: there is no such list or line.
    pub fn pick_unseen(&mut self, state: &SettingsState, spoken: &str, choice: &str) -> bool {
        let controller = &self.set(state).controller;
        let list = {
            let wiring = controller.ivars().wiring.borrow();
            let found = wiring
                .find(|words, press| words.starts_with(spoken) && matches!(press, Press::List(_)));
            found.and_then(|i| wiring.click(i))
        };
        let Some(Press::List(list)) = list else {
            return false;
        };
        let menu = controller.menu(list);
        let at = menu.indexOfItemWithTitle(&NSString::from_str(choice));
        if at < 0 {
            return false;
        }
        menu.performActionForItemAtIndex(at);
        true
    }

    /// For a check: lays `state` out without showing the window, and holds what its layer would give the screen
    /// against the page of `against`, painted afresh. Gives how many pixels differ by more than a shade, and how
    /// many there are.
    pub fn held_against(
        &mut self,
        state: &SettingsState,
        against: &SettingsState,
    ) -> Result<(usize, usize), String> {
        let mtm = self.mtm;
        let made = self.set(state);
        let held = made.controller.ivars().picture.held();
        let held = picture::bytes_of(&*held.ok_or("the window holds no picture")?)?;
        let scale = made.window.backingScaleFactor();
        let page = scene(against, &SystemType, false).scene;
        let painted = draw::painted(mtm, page, scale)?;
        let painted = picture::bytes_of(&*painted.CGImage().ok_or("no image")?)?;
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

    /// For a check: the window stays up, behind, and is no longer the one typed into.
    pub fn order_back(&self) {
        if let Some(made) = &self.made {
            made.window.orderOut(None);
            made.window.orderBack(None);
        }
    }
}

impl Made {
    fn new(mtm: MainThreadMarker, say: Rc<dyn Fn(SettingsClick)>) -> Made {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(WIDTH, HEIGHT));
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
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
        // The drawing has eight bits for each colour. Without this the screen's own, deeper kind is used, and
        // the window holds twice the memory.
        window.setColorSpace(Some(&NSColorSpace::sRGBColorSpace()));
        window.setTitle(&NSString::from_str("Dhvani Settings"));
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitlebarAppearsTransparent(true);
        window.setMovableByWindowBackground(true);
        // Opened again from another desktop, it comes to that one, not the person to it.
        window.setCollectionBehavior(NSWindowCollectionBehavior::MoveToActiveSpace);
        let surface = Surface::alloc(mtm).set_ivars(());
        // SAFETY: `initWithFrame:` is NSView's designated initialiser and takes a rectangle.
        let surface: Retained<Surface> = unsafe { msg_send![super(surface), initWithFrame: frame] };
        surface.setAccessibilityElement(true);
        // SAFETY: an immutable string exported by AppKit.
        surface.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
        let picture = Backdrop::new(mtm, frame);
        surface.addSubview(&picture);
        window.setContentView(Some(&surface));
        let controller = Controller::new(mtm, say, surface, picture);
        window.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
        Made { window, controller }
    }
}

impl SettingsWindow for MacSettingsWindow {
    fn open(&mut self, state: &SettingsState) {
        let mtm = self.mtm;
        let window = &self.set(state).window;
        if !window.isVisible() {
            window.center();
        }
        // Not `activate`, which is only a request: on macOS 27.3 it was refused to an app that `open` had just
        // started, and the window stayed behind without the keyboard (check app/95). The window opens only
        // because the person asked for it, so taking the keyboard is what they expect.
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
        window.orderFrontRegardless();
    }

    fn show_quietly(&mut self, state: &SettingsState) {
        let window = &self.set(state).window;
        if !window.isVisible() {
            window.center();
        }
        // In front of the other windows, but not the one typed into: the app is not activated.
        window.orderFrontRegardless();
    }

    fn update(&mut self, state: &SettingsState) {
        if !self.is_shown() {
            return;
        }
        let before = self.made.as_ref().and_then(|made| {
            let held = made.controller.ivars().state.borrow();
            held.as_ref().map(|old| old.needs)
        });
        let window = &self.set(state).window;
        if before.is_some_and(|needs| needs != state.needs) {
            announce(window, &state.heading);
        }
    }

    fn close(&mut self) {
        // Taken, so that the window and its drawing are let go here. This is never called from inside one of
        // the window's own messages.
        if let Some(made) = self.made.take() {
            made.controller.ivars().closing.set(true);
            made.window.close();
            made.window.setDelegate(None);
        }
    }

    fn is_shown(&self) -> bool {
        self.made
            .as_ref()
            .is_some_and(|made| made.window.isVisible())
    }

    fn is_front(&self) -> bool {
        self.made.as_ref().is_some_and(|made| {
            made.window.isKeyWindow() && NSApplication::sharedApplication(self.mtm).isActive()
        })
    }
}

impl Drop for MacSettingsWindow {
    fn drop(&mut self) {
        self.close();
    }
}

/// For a check: presses Command and `key` (",", "w" or "q") as the main menu gets it, inside this app, with no
/// event sent to the system. False: no line of the menu took it.
pub fn press_in_main_menu(mtm: MainThreadMarker, key: &str) -> bool {
    let code = match key {
        "," => 43,
        "w" => 13,
        "q" => 12,
        _ => return false,
    };
    let app = NSApplication::sharedApplication(mtm);
    let Some(menu) = app.mainMenu() else {
        return false;
    };
    let characters = NSString::from_str(key);
    let window = app.keyWindow().map_or(0, |w| w.windowNumber());
    let event: Option<Retained<NSEvent>> =
        NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType::KeyDown,
            NSPoint::ZERO,
            NSEventModifierFlags::Command,
            0.0,
            window as NSInteger,
            None,
            &characters,
            &characters,
            false,
            code,
        );
    event.is_some_and(|event| menu.performKeyEquivalent(&event))
}

/// The harness draws these, and the tests below measure them.
#[cfg(test)]
#[path = "../../examples/harness/settings_states.rs"]
mod samples;

#[cfg(test)]
mod tests {
    use super::samples::{attention, ready, states};
    use super::*;
    use crate::mac::scene::Ruler;
    use dhvani_core::Lang;

    fn shown(state: &SettingsState) -> Drawn<Press> {
        scene(state, &Ruler, false)
    }

    fn sample(name: &str) -> SettingsState {
        let found = states().into_iter().find(|s| s.0 == name);
        found.expect("there").1
    }

    fn inside(r: Rect) -> bool {
        r.x >= -0.5 && r.y >= -0.5 && r.x + r.w <= WIDTH + 0.5 && r.y + r.h <= HEIGHT + 0.5
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    /// Where the words of a picture are, the ring of focus and the tree's drawing left out.
    fn places(drawn: &Drawn<Press>) -> Vec<(String, Rect)> {
        drawn
            .scene
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Text { rect, text, .. } => Some((text.clone(), *rect)),
                Item::Panel { rect, .. } => Some(("panel".to_owned(), *rect)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn every_state_stays_in_the_window_with_no_two_places_on_each_other() {
        for (name, state) in states() {
            let drawn = shown(&state);
            for (what, at) in places(&drawn) {
                assert!(inside(at), "{name}: {what} at {at:?}");
            }
            for (i, a) in drawn.scene.hits.iter().enumerate() {
                assert!(inside(a.rect), "{name}: {} at {:?}", a.label, a.rect);
                for b in &drawn.scene.hits[i + 1..] {
                    assert!(
                        !overlap(a.rect, b.rect),
                        "{name}: {} and {}",
                        a.label,
                        b.label
                    );
                }
            }
        }
    }

    #[test]
    fn every_click_is_named_and_no_two_alike() {
        for (name, state) in states() {
            let drawn = shown(&state);
            assert_eq!(drawn.scene.hits.len(), drawn.clicks.len(), "{name}");
            let mut seen = Vec::new();
            for hit in &drawn.scene.hits {
                assert!(!hit.label.trim().is_empty(), "{name}: {:?}", hit.rect);
                assert!(!seen.contains(&hit.label), "{name}: {} twice", hit.label);
                seen.push(hit.label.clone());
            }
        }
    }

    #[test]
    fn the_right_side_ends_above_the_footer() {
        for (name, state) in states() {
            let drawn = shown(&state);
            for (what, at) in places(&drawn) {
                let right = at.x >= LEFT && at.w < WIDTH - LEFT;
                // The footer is what starts below its line.
                assert!(
                    !right || at.y + at.h <= FOOT + 1.0 || at.y >= FOOT,
                    "{name}: {what} at {at:?}"
                );
            }
        }
    }

    /// The click of the place read out as `words`.
    fn press<'a>(drawn: &'a Drawn<Press>, words: &str) -> Option<&'a Press> {
        let at = drawn
            .scene
            .hits
            .iter()
            .position(|hit| hit.label.starts_with(words))?;
        drawn.clicks.get(at)
    }

    #[test]
    fn a_box_sends_the_opposite_of_what_it_shows() {
        let mut state = ready();
        for on in [true, false] {
            state.follow_pause = on;
            state.remove_fillers = on;
            state.restore_clipboard = on;
            state.login = Some(on);
            for language in &mut state.languages {
                language.on = on;
            }
            let drawn = shown(&state);
            for (words, click) in [
                ("Follow a change", SettingsClick::FollowPause(!on)),
                ("Leave out", SettingsClick::LeaveOutFillers(!on)),
                ("Put back", SettingsClick::PutBack(!on)),
                ("Open at login", SettingsClick::OpenAtLogin(!on)),
                ("Telugu", SettingsClick::Language(Lang::TELUGU, !on)),
            ] {
                assert_eq!(press(&drawn, words), Some(&Press::Say(click)), "{words}");
            }
            for words in [
                "Follow a change",
                "Leave out",
                "Put back",
                "Open at login",
                "Telugu",
            ] {
                let click = press(&drawn, words).expect("there");
                assert_eq!(role(click), Role::Check(on), "{words}");
            }
        }
        // Refused by the system: the box is not ticked and only the system's page can change that.
        state.read_clipboard = Access::Denied;
        state.restore_clipboard = true;
        let drawn = shown(&state);
        let page = Press::Say(SettingsClick::OpenSettings(Permission::ReadClipboard));
        assert_eq!(press(&drawn, "Put back"), Some(&page));
        assert_eq!(role(&page), Role::Check(false));
        assert!(press(&drawn, "Show Me How, Put back").is_some());
    }

    #[test]
    fn under_the_clipboard_box_stands_what_will_happen() {
        let kept = "Your words stay on the clipboard after pasting.";
        let put_back = "Dhvani reads your clipboard, and puts it back after pasting.";
        for on in [true, false] {
            let mut state = ready();
            state.restore_clipboard = on;
            let words = shown(&state).scene.texts().join(" ");
            assert_eq!(words.contains(put_back), on, "{words}");
            assert_eq!(words.contains(kept), !on, "{words}");
        }
    }

    #[test]
    fn what_cannot_be_had_is_not_a_button() {
        let mut state = ready();
        state.login = None;
        assert!(press(&shown(&state), "Open at login").is_none());
        state.whats_new = false;
        state.licences = false;
        let drawn = shown(&state);
        assert!(press(&drawn, "What's new").is_none());
        assert!(press(&drawn, "Licences").is_none());
        assert!(press(&drawn, "Settings file").is_some());
    }

    #[test]
    fn every_card_and_row_that_offers_something_can_be_clicked() {
        for (name, state) in states() {
            let drawn = shown(&state);
            for card in &state.cards {
                let Some((words, click)) = &card.button else {
                    continue;
                };
                let spoken = spoken_of(words, card);
                assert_eq!(
                    press(&drawn, &spoken),
                    Some(&press_of(click)),
                    "{name}: {spoken}"
                );
            }
            // A row is dropped only for room, and those with something to do go in first.
            for row in &state.rows {
                if let Some((words, _)) = &row.button
                    && state.cards.len() < 2
                {
                    assert!(
                        press(&drawn, &spoken_of(words, row)).is_some(),
                        "{name}: {words}"
                    );
                }
            }
        }
    }

    #[test]
    fn with_three_cards_there_is_no_tree_and_no_calm_row() {
        let drawn = shown(&sample("three-cards"));
        assert!(
            !drawn
                .scene
                .items
                .iter()
                .any(|i| matches!(i, Item::Shapes(s) if s.len() > 40))
        );
        assert!(
            !drawn
                .scene
                .texts()
                .iter()
                .any(|t| t.starts_with("macOS lists"))
        );
        let well = shown(&ready());
        assert!(
            well.scene
                .items
                .iter()
                .any(|i| matches!(i, Item::Shapes(s) if s.len() > 40))
        );
    }

    #[test]
    fn the_key_card_opens_the_list_and_the_others_say_their_click() {
        assert_eq!(press_of(&SettingsClick::ChooseKey), Press::List(List::Key));
        assert_eq!(
            press_of(&SettingsClick::Download),
            Press::Say(SettingsClick::Download)
        );
        assert_eq!(role(&Press::List(List::Key)), Role::Pop);
        assert_eq!(role(&Press::Say(SettingsClick::Quit)), Role::Button);
    }

    #[test]
    fn the_languages_with_no_room_are_in_a_list() {
        let many = &sample("many-languages");
        let drawn = shown(many);
        let boxes = boxes_shown(&Sheet::new(WIDTH, HEIGHT, &Ruler), &many.languages);
        assert!(boxes < many.languages.len());
        assert_eq!(
            press(&drawn, "More languages"),
            Some(&Press::List(List::More))
        );
        let listed = lines_of(many, List::More, boxes);
        assert_eq!(listed.len(), many.languages.len() - boxes);
        // The first of them, switched on by its line.
        let first = &many.languages[boxes];
        assert!(matches!(
            listed.first(),
            Some(PopupItem::Choice { click: SettingsClick::Language(lang, true), .. })
                if *lang == first.lang
        ));
        // Few enough, and there is no such box.
        assert!(press(&shown(&attention()), "More languages").is_none());
    }

    #[test]
    fn rows_that_offer_something_go_in_first() {
        assert_eq!(
            rows_that_fit(&[40.0, 40.0, 40.0], &[false, true, false], 120.0),
            [0, 1]
        );
        assert_eq!(
            rows_that_fit(&[40.0, 40.0, 40.0], &[false, true, false], 60.0),
            [1]
        );
        assert_eq!(
            rows_that_fit(&[40.0, 40.0], &[false, false], 10.0),
            Vec::<usize>::new()
        );
    }
}
