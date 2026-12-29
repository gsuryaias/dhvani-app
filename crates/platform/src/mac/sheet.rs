//! What the windows are drawn with: the pieces a step or a card is made of, the sizes they share, and the
//! unseen buttons over what can be clicked. Nothing here says what a click means: each window has its own type
//! for that, kept beside its [`Hit`].

use dhvani_core::{Access, Button, Key, KeySpec};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSAccessibility, NSApplication, NSButton};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

use super::art::{self, COTTON, INK, MADDER, MUTED, PAPER, Place, TRACK, WHITE, YELLOW};
use super::draw::Canvas;
use super::permissions;
use super::scene::{Font, Hit, Item, Measure, Rect, Ring, Scene, Weight, font, rect};

pub(super) const WIDTH: f64 = 960.0;
pub(super) const HEIGHT: f64 = 640.0;
/// The tree's side.
pub(super) const LEFT: f64 = 340.0;
/// The right side's content.
pub(super) const X: f64 = LEFT + 56.0;
pub(super) const W: f64 = WIDTH - LEFT - 112.0;
pub(super) const TOP: f64 = 50.0;
pub(super) const FOOT: f64 = HEIGHT - 44.0 - 52.0;

/// What this system calls things, for the words that send someone to its settings.
#[derive(Clone, Copy, Debug)]
pub(super) struct SystemLook {
    /// The settings page for pasting, by this system's name.
    pub(super) page: &'static str,
    /// The system can allow one app at a time (macOS 27.3).
    pub(super) per_app: bool,
}

impl SystemLook {
    pub(super) fn this_mac() -> SystemLook {
        let version = permissions::macos_version();
        SystemLook {
            page: permissions::paste_page_name(version),
            per_app: (version.0, version.1) >= (27, 3),
        }
    }
}

/// A drawing in the making. [`hit`](Sheet::hit) is the only way to add a place that can be clicked, so the click
/// of `scene.hits[i]` is `clicks[i]`.
pub(super) struct Sheet<'a, C> {
    scene: Scene,
    clicks: Vec<C>,
    measure: &'a dyn Measure,
}

/// A finished drawing: the scene, and what a click on each of its hits does, in the same order.
pub(super) struct Drawn<C> {
    pub(super) scene: Scene,
    pub(super) clicks: Vec<C>,
}

/// So that a drawing can be asked what a scene is asked.
impl<C> std::ops::Deref for Drawn<C> {
    type Target = Scene;

    fn deref(&self) -> &Scene {
        &self.scene
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Primary,
    Secondary,
}

impl<'a, C> Sheet<'a, C> {
    /// An empty drawing of this size.
    pub(super) fn new(width: f64, height: f64, measure: &'a dyn Measure) -> Sheet<'a, C> {
        Sheet {
            scene: Scene {
                width,
                height,
                ..Scene::default()
            },
            clicks: Vec::new(),
            measure,
        }
    }

    pub(super) fn finish(self) -> Drawn<C> {
        Drawn {
            scene: self.scene,
            clicks: self.clicks,
        }
    }

    /// For what the pieces below do not cover.
    pub(super) fn item(&mut self, item: Item) {
        self.scene.items.push(item);
    }

    pub(super) fn panel(
        &mut self,
        at: Rect,
        radius: f64,
        fill: Option<u32>,
        rings: &[(f64, f64, u32)],
    ) {
        self.scene.items.push(Item::Panel {
            rect: at,
            radius,
            fill,
            rings: rings
                .iter()
                .map(|&(inset, width, colour)| Ring {
                    inset,
                    width,
                    colour,
                })
                .collect(),
            shadow: false,
        });
    }

    pub(super) fn art(&mut self, x: f64, y: f64, shapes: Vec<art::Shape>) {
        self.scene
            .items
            .push(Item::Shapes(Place::scaled(x, y, 1.0, 1.0).all(shapes)));
    }

    pub(super) fn size(&self, text: &str, font: Font, width: f64) -> (f64, f64) {
        self.measure.measure(text, font, width)
    }

    /// Text at `(x, y)`, wrapped at `width`. Returns its height.
    pub(super) fn text(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        text: &str,
        font: Font,
        colour: u32,
    ) -> f64 {
        let (w, h) = self.size(text, font, width);
        self.scene.items.push(Item::Text {
            rect: rect(x, y, w, h),
            text: text.to_owned(),
            font,
            colour,
        });
        h
    }

    pub(super) fn hit(&mut self, at: Rect, label: impl Into<String>, click: C) {
        self.scene.hits.push(Hit {
            rect: at,
            label: label.into(),
        });
        self.clicks.push(click);
    }

    pub(super) fn button_width(&self, label: &str, kind: Kind, size: f64) -> f64 {
        let (letters, pad) = button_font(kind, size);
        self.size(label, letters, WIDTH).0 + 2.0 * pad
    }

    /// A button whose left edge is `x`. Without a click it is drawn pale and does nothing. Returns its width.
    pub(super) fn button(
        &mut self,
        x: f64,
        y: f64,
        height: f64,
        label: &str,
        kind: Kind,
        click: Option<C>,
    ) -> f64 {
        let size = if height < 50.0 { 18.0 } else { 20.0 };
        let (letters, _) = button_font(kind, size);
        let width = self.button_width(label, kind, size);
        let at = rect(x, y, width, height);
        let (fill, colour) = match (kind, click.is_some()) {
            (Kind::Primary, true) => (MADDER, PAPER),
            (Kind::Secondary, true) => (COTTON, INK),
            (_, false) => (TRACK, MUTED),
        };
        let ring = if click.is_some() { INK } else { MUTED };
        self.panel(at, 12.0, Some(fill), &[(0.0, 2.0, ring)]);
        let (w, h) = self.size(label, letters, WIDTH);
        self.text(
            x + (width - w) / 2.0,
            y + (height - h) / 2.0,
            w + 1.0,
            label,
            letters,
            colour,
        );
        if let Some(click) = click {
            self.hit(at, label, click);
        }
        width
    }

    pub(super) fn checkbox(&mut self, x: f64, y: f64, on: bool) {
        let at = rect(x, y, 26.0, 26.0);
        if on {
            self.panel(at, 7.0, Some(MADDER), &[(0.0, 2.0, INK)]);
            let tick = art::Shape {
                cmds: art::path("M4.5 10.5L8.2 14.2L15.5 6.2"),
                fill: None,
                stroke: Some((PAPER, 2.6)),
            };
            self.art(x + 3.0, y + 3.0, vec![tick]);
        } else {
            self.panel(at, 7.0, Some(WHITE), &[(0.0, 2.0, MUTED)]);
        }
    }

    pub(super) fn bar(&mut self, x: f64, y: f64, width: f64, done: u64, total: u64) {
        self.panel(rect(x, y, width, 10.0), 5.0, Some(TRACK), &[]);
        let part = if total == 0 {
            0.0
        } else {
            (done as f64 / total as f64).clamp(0.0, 1.0)
        };
        if part > 0.0 {
            self.panel(rect(x, y, width * part, 10.0), 5.0, Some(MADDER), &[]);
        }
    }
}

fn button_font(kind: Kind, size: f64) -> (Font, f64) {
    match (kind, size < 19.0) {
        (Kind::Primary, false) => (font(20.0, Weight::Semibold), 28.0),
        (Kind::Secondary, false) => (font(19.0, Weight::Medium), 22.0),
        (Kind::Primary, true) => (font(18.0, Weight::Semibold), 24.0),
        (Kind::Secondary, true) => (font(18.0, Weight::Medium), 20.0),
    }
}

/// Whole megabytes, to the nearest one, as the Finder counts them.
pub(super) fn megabytes(bytes: u64) -> u64 {
    bytes.saturating_add(500_000) / 1_000_000
}

pub(super) fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The keys to hold, each with its sign and its name, and how wide it is drawn.
pub(super) fn keycaps(spec: KeySpec) -> Vec<(&'static str, String, f64)> {
    let mut caps = Vec::new();
    match spec {
        KeySpec::Button(button) => {
            let (sign, name) = match button {
                Button::RightOption => ("⌥", "right option"),
                Button::RightControl => ("⌃", "right control"),
                Button::Fn => ("", "fn"),
                Button::ControlMeta => ("⌃⌘", "control command"),
            };
            caps.push((sign, name.to_owned(), 150.0));
        }
        KeySpec::Chord(chord) => {
            let mods = [
                (chord.mods.ctrl, "⌃", "control", 84.0),
                (chord.mods.alt, "⌥", "option", 76.0),
                (chord.mods.shift, "⇧", "shift", 92.0),
                (chord.mods.meta, "⌘", "command", 100.0),
            ];
            caps.extend(
                mods.iter()
                    .filter(|m| m.0)
                    .map(|&(_, sign, name, width)| (sign, name.to_owned(), width)),
            );
            let used: f64 = caps.iter().map(|c| c.2 + 8.0).sum();
            let (name, width) = match chord.key {
                Key::Space => ("space".to_owned(), (W - used).min(324.0)),
                Key::Letter(letter) => (letter.to_ascii_uppercase().to_string(), 58.0),
                Key::Digit(digit) => (digit.to_string(), 58.0),
                Key::Function(number) => (format!("F{number}"), 76.0),
            };
            caps.push(("", name, width));
        }
    }
    caps
}

/// The practice box holds four lines at most: of a longer text, the end.
pub(super) fn fitting<C>(
    sheet: &Sheet<'_, C>,
    text: &str,
    width: f64,
    height: f64,
) -> (String, Font) {
    let large = font(24.0, Weight::Regular);
    if sheet.size(text, large, width).1 <= height {
        return (text.to_owned(), large);
    }
    let small = font(17.0, Weight::Regular);
    let mut shown = text.to_owned();
    while sheet.size(&shown, small, width).1 > height {
        let from = shown.trim_start_matches('…').trim_start();
        let Some((_, rest)) = from.split_once(char::is_whitespace) else {
            break;
        };
        shown = format!("… {}", rest.trim_start());
    }
    (shown, small)
}

/// A step's number in its circle, with what to do beside it, `width` wide in all. It takes one line: a longer
/// text is not given more room.
pub(super) fn numbered<C>(
    sheet: &mut Sheet<'_, C>,
    number: u32,
    x: f64,
    y: f64,
    width: f64,
    parts: &[(&str, bool)],
) -> f64 {
    let circle = rect(x, y, 30.0, 30.0);
    sheet.panel(circle, 15.0, Some(YELLOW), &[(0.0, 1.5, INK)]);
    let digit = number.to_string();
    let small = font(16.0, Weight::Semibold);
    let (w, h) = sheet.size(&digit, small, 30.0);
    sheet.text(
        x + (30.0 - w) / 2.0,
        y + (30.0 - h) / 2.0,
        w + 1.0,
        &digit,
        small,
        INK,
    );
    let parts: Vec<(String, Font)> = parts
        .iter()
        .map(|&(text, bold)| {
            let weight = if bold {
                Weight::Semibold
            } else {
                Weight::Regular
            };
            (text.to_owned(), font(19.0, weight))
        })
        .collect();
    let whole: String = parts.iter().map(|p| p.0.as_str()).collect();
    let room = width - 44.0;
    let height = sheet.size(&whole, font(19.0, Weight::Semibold), room).1;
    let top = y + (30.0 - height) / 2.0;
    sheet.item(Item::Line {
        rect: rect(x + 44.0, top, room, height),
        parts,
        colour: INK,
    });
    40.0
}

/// What the box "Put back what I had copied" does when it is clicked. Each window says it in its own way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PutBackClick {
    /// Have the box ticked, or not.
    Set(bool),
    /// Open the system's page for reading the clipboard: it refused, so only a person can change that there.
    OpenSettings,
}

/// The box "Put back what I had copied". It is on step 3 and on the card that takes its place once pasting is
/// allowed, which is the last the setup window says about the clipboard.
pub(super) struct PutBack {
    pub(super) on: bool,
    pub(super) explain: &'static str,
    pub(super) click: PutBackClick,
}

impl PutBack {
    pub(super) const TITLE: &'static str = "Put back what I had copied";

    /// `restore`: the person wants it. `access`: whether the system lets Dhvani read the clipboard.
    pub(super) fn of(restore: bool, access: Access) -> PutBack {
        let on = restore && access == Access::Allowed;
        PutBack {
            on,
            explain: match access {
                // Not wanted: nothing is read, and the words stay where the paste left them. Where macOS has yet
                // to be asked, or refused, the line says instead what a click leads to.
                Access::Allowed if !restore => "Your words stay on the clipboard after pasting.",
                Access::Allowed => "Dhvani reads your clipboard, and puts it back after pasting.",
                Access::NotAsked => "macOS will ask if Dhvani may read your clipboard.",
                Access::Denied => {
                    "macOS does not let Dhvani read your clipboard. Click to allow it."
                }
            },
            click: if access == Access::Denied {
                PutBackClick::OpenSettings
            } else {
                PutBackClick::Set(!on)
            },
        }
    }

    /// The words, above each other with the box beside them.
    fn words(&self) -> [(&'static str, Font, u32); 2] {
        [
            (Self::TITLE, font(20.0, Weight::Semibold), INK),
            (self.explain, font(17.0, Weight::Regular), MUTED),
        ]
    }

    pub(super) fn height<C>(&self, sheet: &Sheet<'_, C>, width: f64) -> f64 {
        let [title, explain] = self
            .words()
            .map(|(text, letters, _)| sheet.size(text, letters, width - 50.0).1);
        title + 2.0 + explain
    }

    pub(super) fn draw<C>(&self, sheet: &mut Sheet<'_, C>, x: f64, y: f64, width: f64, click: C) {
        let mut below = y;
        for (text, letters, colour) in self.words() {
            below += sheet.text(x, below, width - 50.0, text, letters, colour) + 2.0;
        }
        let height = below - 2.0 - y;
        sheet.checkbox(x + width - 26.0, y + height / 2.0 - 13.0, self.on);
        let chosen = if self.on { "selected" } else { "not selected" };
        sheet.hit(
            rect(x, y, width, height),
            format!("{}, {chosen}. {}", Self::TITLE, self.explain),
            click,
        );
    }
}

/// Brings the app forward, which the user asked for by opening this window.
pub(super) fn activate(app: &NSApplication) {
    // `activate` exists from macOS 14, and the app starts on 13.
    if app.respondsToSelector(sel!(activate)) {
        app.activate();
    } else {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

// --- the unseen buttons ----------------------------------------------------------------------------------

/// What the unseen buttons of a window stand for. They are laid again only when a place or its words change,
/// but what a click does can change under the same place and words, so that is kept at every drawing.
pub(super) struct Wiring<C> {
    hits: Vec<Hit>,
    clicks: Vec<C>,
}

impl<C> Default for Wiring<C> {
    fn default() -> Self {
        Wiring {
            hits: Vec::new(),
            clicks: Vec::new(),
        }
    }
}

impl<C: Clone> Wiring<C> {
    /// Takes the places and clicks of a new drawing. True: the buttons have to be laid again.
    pub(super) fn take(&mut self, hits: &[Hit], clicks: Vec<C>) -> bool {
        self.clicks = clicks;
        let changed = self.hits != hits;
        if changed {
            self.hits = hits.to_vec();
        }
        changed
    }

    /// What the button with this tag does.
    pub(super) fn click(&self, tag: usize) -> Option<C> {
        self.clicks.get(tag).cloned()
    }

    /// The tag of the first button that is `wanted`, judged by its words and its click.
    pub(super) fn find(&self, wanted: impl Fn(&str, &C) -> bool) -> Option<usize> {
        self.hits
            .iter()
            .zip(&self.clicks)
            .position(|(hit, click)| wanted(&hit.label, click))
    }
}

/// An unseen button over each thing that can be clicked, so that the keyboard and VoiceOver reach it. The
/// buttons of before, `old`, are taken away. Button `i` carries the tag `i`.
///
/// # Safety
///
/// `target` must have the method `action`, taking the button, and must live as long as `canvas` does.
pub(super) unsafe fn place_buttons(
    canvas: &Canvas,
    hits: &[Hit],
    target: &AnyObject,
    action: Sel,
    old: Vec<Retained<NSButton>>,
) -> Vec<Retained<NSButton>> {
    let mtm = canvas.mtm();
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
            // long as the canvas that holds the button.
            unsafe {
                button.setTarget(Some(target));
                button.setAction(Some(action));
            }
            button.setAccessibilityLabel(Some(&NSString::from_str(&hit.label)));
            canvas.addSubview(&button);
            button
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mac::scene::Ruler;

    #[test]
    fn every_place_has_its_click_in_the_same_order() {
        let mut sheet: Sheet<'_, u8> = Sheet::new(WIDTH, HEIGHT, &Ruler);
        sheet.button(0.0, 0.0, 46.0, "One", Kind::Primary, Some(1));
        sheet.button(0.0, 60.0, 46.0, "Pale", Kind::Secondary, None);
        sheet.hit(rect(0.0, 120.0, 10.0, 10.0), "Two", 2);
        PutBack::of(true, Access::Allowed).draw(&mut sheet, 0.0, 140.0, W, 3);
        let drawn = sheet.finish();
        assert_eq!(drawn.hits.len(), drawn.clicks.len());
        assert_eq!(drawn.clicks, [1, 2, 3]);
        assert_eq!(drawn.hits[1].label, "Two");
    }

    #[test]
    fn the_newest_click_is_what_arrives() {
        let hit = |label: &str| Hit {
            rect: rect(0.0, 0.0, 10.0, 10.0),
            label: label.into(),
        };
        let mut wiring = Wiring::default();
        assert!(wiring.take(&[hit("Continue")], vec![1]));
        // The same place and words with another click: the buttons stay, and the click is the new one.
        assert!(!wiring.take(&[hit("Continue")], vec![2]));
        assert_eq!(wiring.click(0), Some(2));
        assert!(wiring.take(&[hit("Done")], vec![2]));
        assert_eq!(wiring.find(|words, _| words == "Done"), Some(0));
    }
}
