//! Everything in the settings window that handles what the person said.
//!
//! It is kept in this one small file so that the check that no transcript reaches a log (quick/50) lets only this
//! file call `reveal`. The words are then part of the drawn page, so in the whole of the window's files nothing
//! may log, print or panic with anything but fixed words and an error.

use dhvani_core::settings_view::{SettingsState, TryBox};
use objc2::rc::Retained;
use objc2_foundation::NSString;

use super::super::art::{INK, MUTED, WHITE};
use super::super::scene::Scene;
use super::{Font, Page, TRY_H, Weight, font, line, rect};

/// The box to try the key in, with the end of what was said.
pub(super) fn try_box(sheet: &mut Page, y: f64, state: &SettingsState) {
    let Some(it) = &state.try_box else {
        return;
    };
    sheet.panel(
        rect(16.0, y, 308.0, TRY_H),
        12.0,
        Some(WHITE),
        &[(0.0, 2.0, INK)],
    );
    let small: Font = font(12.5, Weight::Regular);
    line(sheet, 32.0, y + 19.0, 276.0, &it.prompt, small, MUTED);
    let Some(said) = it.words.as_ref().filter(|w| !w.is_empty()) else {
        return;
    };
    // Two lines: of more, the end.
    let letters = font(17.0, Weight::Regular);
    let mut shown = said.reveal().to_owned();
    while sheet.size(&shown, letters, 276.0).1 > 44.0 {
        let from = shown.trim_start_matches('…').trim_start();
        let Some((_, rest)) = from.split_once(char::is_whitespace) else {
            break;
        };
        shown = format!("… {}", rest.trim_start());
    }
    sheet.text(32.0, y + 30.0, 276.0, &shown, letters, INK);
}

/// What a screen reader is told the box holds.
pub(super) fn box_label(it: &TryBox) -> Retained<NSString> {
    let words = it.words.as_ref().map_or("", |w| w.reveal());
    NSString::from_str(&format!("Try it. {words}"))
}

/// Every line of the page, the box's words among them, for a screen reader that reads the window as one.
pub(super) fn page_label(scene: &Scene) -> Retained<NSString> {
    NSString::from_str(&scene.texts().join(". "))
}
