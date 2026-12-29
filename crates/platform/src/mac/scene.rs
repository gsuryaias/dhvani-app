//! What the pill and the windows show, as data: where each thing goes, and where it can be clicked.
//! Plain code makes it, so that it can be tested, and [`super::draw`] paints it.

use super::art::Shape;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    #[cfg(test)]
    pub(crate) fn holds(&self, other: Rect) -> bool {
        const SLACK: f64 = 0.01;
        other.x >= self.x - SLACK
            && other.y >= self.y - SLACK
            && other.x + other.w <= self.x + self.w + SLACK
            && other.y + other.h <= self.y + self.h + SLACK
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weight {
    Regular,
    Medium,
    Semibold,
}

/// The system font, at one of its normal weights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Font {
    pub size: f64,
    pub weight: Weight,
    /// Every digit as wide as the next, so that a running time does not move about.
    pub even_digits: bool,
    /// Extra room between wrapped lines.
    pub spacing: f64,
}

pub(crate) fn font(size: f64, weight: Weight) -> Font {
    Font {
        size,
        weight,
        even_digits: false,
        spacing: 0.0,
    }
}

/// How much room a text takes. Telugu and Hindi are taller than English, so heights are always asked for.
pub(crate) trait Measure {
    /// Width and height of `text`, wrapped at `width`.
    fn measure(&self, text: &str, font: Font, width: f64) -> (f64, f64);
}

/// A line inside the edge of a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ring {
    pub inset: f64,
    pub width: f64,
    pub colour: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    /// A rounded rectangle.
    Panel {
        rect: Rect,
        radius: f64,
        fill: Option<u32>,
        rings: Vec<Ring>,
        shadow: bool,
    },
    Shapes(Vec<Shape>),
    /// Shapes that cast one soft shadow together, as one cut-out.
    Shadowed(Vec<Shape>),
    Text {
        rect: Rect,
        text: String,
        font: Font,
        colour: u32,
    },
    /// One line in more than one weight, as for a name to look for in the settings.
    Line {
        rect: Rect,
        parts: Vec<(String, Font)>,
        colour: u32,
    },
}

/// A place that can be clicked, and what a screen reader calls it. What a click there does is the window's to
/// say: [`super::sheet`] keeps that beside this.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hit {
    pub rect: Rect,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scene {
    pub width: f64,
    pub height: f64,
    pub items: Vec<Item>,
    pub hits: Vec<Hit>,
}

impl Scene {
    /// The texts, for tests and for reading aloud.
    pub(crate) fn texts(&self) -> Vec<String> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Text { text, .. } => Some(text.clone()),
                Item::Line { parts, .. } => Some(parts.iter().map(|p| p.0.as_str()).collect()),
                _ => None,
            })
            .collect()
    }
}

/// A made-up font for tests: every letter half as wide as the font is high, and lines 1.2 of it.
#[cfg(test)]
pub(crate) struct Ruler;

#[cfg(test)]
impl Measure for Ruler {
    fn measure(&self, text: &str, font: Font, width: f64) -> (f64, f64) {
        let full = text.chars().count() as f64 * font.size * 0.5;
        let lines = (full / width).ceil().max(1.0);
        let height = lines * font.size * 1.2 + (lines - 1.0) * font.spacing;
        (full.min(width), height)
    }
}
