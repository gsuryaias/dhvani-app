//! Shapes and colours to draw, with no Windows calls. The pill and the setup window are built from these, so
//! that their layout and wording are tested on the Mac. [`super::draw`] puts them on the screen.
//!
//! All lengths are device-independent pixels: 96 to the inch, as at a screen scale of 100 %.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    const fn rgb(hex: u32) -> Color {
        Color {
            r: (hex >> 16) as u8,
            g: (hex >> 8) as u8,
            b: hex as u8,
            a: 255,
        }
    }

    pub const fn alpha(self, a: u8) -> Color {
        Color { a, ..self }
    }
}

// The dyes of design/README.md. There is no blue.
pub const INK: Color = Color::rgb(0x23_17_13);
pub const MADDER: Color = Color::rgb(0x9b_2a_1f);
pub const YELLOW: Color = Color::rgb(0xe2_a3_2b);
pub const GREEN: Color = Color::rgb(0x66_70_3a);
pub const COTTON: Color = Color::rgb(0xf1_df_ba);
pub const PAPER: Color = Color::rgb(0xfc_f5_e4);
pub const MUTED: Color = Color::rgb(0x5d_4a_40);
pub const SHADOW: Color = Color::rgb(0x23_0c_08);
// Further shades of the same cloth that the drawings use.
pub const BARK: Color = Color::rgb(0xd3_ac_6a);
pub const CARD: Color = Color::rgb(0xf3_cf_7c);
pub const SHEET: Color = Color::rgb(0xfd_f8_ec);
pub const RULE: Color = Color::rgb(0xe2_d2_b1);
pub const WHITE: Color = Color::rgb(0xff_ff_ff);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub const fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn inset(self, by: f32) -> Rect {
        Rect::new(
            self.x + by,
            self.y + by,
            self.w - 2.0 * by,
            self.h - 2.0 * by,
        )
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Line(Point),
    Cubic(Point, Point, Point),
}

/// One unbroken line of a path.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub color: Color,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Semibold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub size: f32,
    pub weight: Weight,
}

pub const fn regular(size: f32) -> Font {
    Font {
        size,
        weight: Weight::Regular,
    }
}

pub const fn semibold(size: f32) -> Font {
    Font {
        size,
        weight: Weight::Semibold,
    }
}

/// How wide a line of text is. On Windows DirectWrite answers; the tests estimate.
pub trait Measure {
    fn width(&self, text: &str, font: Font) -> f32;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Path {
        figures: Vec<Figure>,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    },
    Circle {
        center: Point,
        radius: f32,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    },
    Box {
        rect: Rect,
        radius: f32,
        fill: Option<Color>,
        stroke: Option<Stroke>,
    },
    /// Text in the system font. One line is centred from top to bottom of `rect`; wrapped text starts at its
    /// top. Telugu and Hindi letters are taller than English ones, so the rectangle leaves room above and below.
    Text {
        rect: Rect,
        text: String,
        font: Font,
        color: Color,
        align: Align,
        /// Break onto further lines when the text is wider than the rectangle.
        wrap: bool,
    },
}

/// Where a drawing made around the origin goes: scaled, turned by `angle` degrees (clockwise on screen), then
/// moved to `at`.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub at: Point,
    pub angle: f32,
    pub scale: f32,
}

impl Place {
    pub fn at(x: f32, y: f32) -> Place {
        Place {
            at: point(x, y),
            angle: 0.0,
            scale: 1.0,
        }
    }

    pub fn turned(self, angle: f32) -> Place {
        Place { angle, ..self }
    }

    pub fn scaled(self, scale: f32) -> Place {
        Place { scale, ..self }
    }

    pub fn point(&self, p: Point) -> Point {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        point(
            self.at.x + (p.x * cos - p.y * sin) * self.scale,
            self.at.y + (p.x * sin + p.y * cos) * self.scale,
        )
    }

    fn figure(&self, figure: &Figure) -> Figure {
        Figure {
            start: self.point(figure.start),
            segments: figure
                .segments
                .iter()
                .map(|segment| match *segment {
                    Segment::Line(p) => Segment::Line(self.point(p)),
                    Segment::Cubic(a, b, c) => {
                        Segment::Cubic(self.point(a), self.point(b), self.point(c))
                    }
                })
                .collect(),
            closed: figure.closed,
        }
    }

    /// Moves shapes. Boxes and text are not turned: only paths and circles are drawn turned.
    pub fn shapes(&self, shapes: Vec<Shape>) -> Vec<Shape> {
        let stroke = |s: Option<Stroke>| {
            s.map(|s| Stroke {
                width: s.width * self.scale,
                ..s
            })
        };
        let rect = |r: Rect| {
            let at = self.point(point(r.x, r.y));
            Rect::new(at.x, at.y, r.w * self.scale, r.h * self.scale)
        };
        shapes
            .into_iter()
            .map(|shape| match shape {
                Shape::Path {
                    figures,
                    fill,
                    stroke: s,
                } => Shape::Path {
                    figures: figures.iter().map(|f| self.figure(f)).collect(),
                    fill,
                    stroke: stroke(s),
                },
                Shape::Circle {
                    center,
                    radius,
                    fill,
                    stroke: s,
                } => Shape::Circle {
                    center: self.point(center),
                    radius: radius * self.scale,
                    fill,
                    stroke: stroke(s),
                },
                Shape::Box {
                    rect: r,
                    radius,
                    fill,
                    stroke: s,
                } => Shape::Box {
                    rect: rect(r),
                    radius: radius * self.scale,
                    fill,
                    stroke: stroke(s),
                },
                Shape::Text {
                    rect: r,
                    text,
                    font,
                    color,
                    align,
                    wrap,
                } => Shape::Text {
                    rect: rect(r),
                    text,
                    font: Font {
                        size: font.size * self.scale,
                        ..font
                    },
                    color,
                    align,
                    wrap,
                },
            })
            .collect()
    }
}

/// The colours a shape uses, for the check that all of them are dyes of the design.
#[cfg(test)]
pub fn colors(shape: &Shape) -> Vec<Color> {
    match shape {
        Shape::Path { fill, stroke, .. }
        | Shape::Circle { fill, stroke, .. }
        | Shape::Box { fill, stroke, .. } => fill
            .iter()
            .copied()
            .chain(stroke.map(|s| s.color))
            .collect(),
        Shape::Text { color, .. } => vec![*color],
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;

    /// Half an em for Latin letters, a whole one for others: close enough to check that things fit.
    pub struct Estimate;

    impl Measure for Estimate {
        fn width(&self, text: &str, font: Font) -> f32 {
            text.chars()
                .map(|c| if c.is_ascii() { 0.55 } else { 0.9 })
                .sum::<f32>()
                * font.size
        }
    }

    pub const DYES: [Color; 13] = [
        INK, MADDER, YELLOW, GREEN, COTTON, PAPER, MUTED, SHADOW, BARK, CARD, SHEET, RULE, WHITE,
    ];

    /// The texts of a picture, in drawing order.
    pub fn texts(shapes: &[Shape]) -> Vec<&str> {
        shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn hex(c: Color) -> String {
        format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
    }

    fn paint(fill: Option<Color>, stroke: Option<Stroke>) -> String {
        let fill = fill.map_or("fill=\"none\"".to_owned(), |c| {
            format!(
                "fill=\"{}\" fill-opacity=\"{}\"",
                hex(c),
                f32::from(c.a) / 255.0
            )
        });
        let stroke = stroke.map_or(String::new(), |s| {
            format!(" stroke=\"{}\" stroke-width=\"{}\"", hex(s.color), s.width)
        });
        format!("{fill}{stroke} stroke-linecap=\"round\" stroke-linejoin=\"round\"")
    }

    /// Greedy line breaking, close to what DirectWrite does.
    fn lines(text: &str, font: Font, width: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for part in text.split('\n') {
            let mut line = String::new();
            for word in part.split_whitespace() {
                let longer = format!("{line} {word}");
                if !line.is_empty() && Estimate.width(&longer, font) * 0.93 > width {
                    lines.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(word);
            }
            lines.push(line);
        }
        lines
    }

    /// The picture as SVG, to look at on a computer that cannot run the Windows drawing.
    pub fn svg(width: f32, height: f32, shapes: &[Shape]) -> String {
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\">"
        );
        for shape in shapes {
            match shape {
                Shape::Path {
                    figures,
                    fill,
                    stroke,
                } => {
                    let mut d = String::new();
                    for figure in figures {
                        d += &format!("M{} {}", figure.start.x, figure.start.y);
                        for segment in &figure.segments {
                            d += &match segment {
                                Segment::Line(p) => format!("L{} {}", p.x, p.y),
                                Segment::Cubic(a, b, c) => {
                                    format!("C{} {} {} {} {} {}", a.x, a.y, b.x, b.y, c.x, c.y)
                                }
                            };
                        }
                        if figure.closed {
                            d.push('Z');
                        }
                    }
                    out += &format!("<path d=\"{d}\" {}/>", paint(*fill, *stroke));
                }
                Shape::Circle {
                    center,
                    radius,
                    fill,
                    stroke,
                } => {
                    out += &format!(
                        "<circle cx=\"{}\" cy=\"{}\" r=\"{radius}\" {}/>",
                        center.x,
                        center.y,
                        paint(*fill, *stroke)
                    );
                }
                Shape::Box {
                    rect,
                    radius,
                    fill,
                    stroke,
                } => {
                    out += &format!(
                        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{radius}\" {}/>",
                        rect.x,
                        rect.y,
                        rect.w,
                        rect.h,
                        paint(*fill, *stroke)
                    );
                }
                Shape::Text {
                    rect,
                    text,
                    font,
                    color,
                    align,
                    wrap,
                } => {
                    let (x, anchor) = match align {
                        Align::Left => (rect.x, "start"),
                        Align::Center => (rect.x + rect.w / 2.0, "middle"),
                    };
                    let weight = match font.weight {
                        Weight::Regular => 400,
                        Weight::Semibold => 600,
                    };
                    let lines = if *wrap {
                        lines(text, *font, rect.w)
                    } else {
                        vec![text.clone()]
                    };
                    for (i, line) in lines.iter().enumerate() {
                        let y = if *wrap {
                            rect.y + font.size * (0.7 + 1.4 * i as f32)
                        } else {
                            rect.y + rect.h / 2.0
                        };
                        let line = line.replace('&', "&amp;").replace('<', "&lt;");
                        out += &format!(
                            "<text x=\"{x}\" y=\"{y}\" font-family=\"system-ui, sans-serif\" font-size=\"{}\" \
                             font-weight=\"{weight}\" fill=\"{}\" text-anchor=\"{anchor}\" \
                             dominant-baseline=\"central\">{line}</text>",
                            font.size,
                            hex(*color)
                        );
                    }
                }
            }
        }
        out + "</svg>"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_drawing_is_scaled_then_turned_then_moved() {
        let place = Place::at(10.0, 20.0).turned(90.0).scaled(2.0);
        let p = place.point(point(1.0, 0.0));
        assert!((p.x - 10.0).abs() < 1e-4 && (p.y - 22.0).abs() < 1e-4);
    }

    #[test]
    fn no_dye_is_blue() {
        for c in testing::DYES {
            assert!(c.b <= c.r.max(c.g), "{c:?} leans to blue");
        }
    }
}
