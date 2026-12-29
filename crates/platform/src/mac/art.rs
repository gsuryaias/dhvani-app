//! The kalamkari drawings: creeper, flower, bud and tree, as plain geometry. A port of `design/kalam.py`, in
//! its coordinates (x right, y down), so that the app draws what the design shows.

use std::f64::consts::PI;

pub(crate) const INK: u32 = 0x231713;
pub(crate) const MADDER: u32 = 0x9b2a1f;
pub(crate) const YELLOW: u32 = 0xe2a32b;
pub(crate) const GREEN: u32 = 0x66703a;
pub(crate) const COTTON: u32 = 0xf1dfba;
pub(crate) const PAPER: u32 = 0xfcf5e4;
pub(crate) const BARK: u32 = 0xd3ac6a;
/// Text that matters less.
pub(crate) const MUTED: u32 = 0x5d4a40;
pub(crate) const WHITE: u32 = 0xffffff;
/// The ground of the setup window's right side.
pub(crate) const CREAM: u32 = 0xfdf8ec;
/// The language cards.
pub(crate) const TILE: u32 = 0xf3cf7c;
/// The empty part of a progress bar.
pub(crate) const TRACK: u32 = 0xead9b8;
/// A dividing line.
pub(crate) const RULE: u32 = 0xe2d2b1;

/// How much of a circle's radius the handles of a quarter curve take.
const ROUND: f64 = 0.5523;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pt(pub f64, pub f64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cmd {
    Move(Pt),
    Line(Pt),
    /// Two handles and the end.
    Curve(Pt, Pt, Pt),
    Close,
}

/// One pen stroke, filled or not.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    pub cmds: Vec<Cmd>,
    pub fill: Option<u32>,
    /// Colour and width. Lines and corners are round.
    pub stroke: Option<(u32, f64)>,
}

/// Where a drawing goes: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Place {
    /// Moved to `(x, y)` and then turned by `degrees`, clockwise on the screen.
    pub(crate) fn at(x: f64, y: f64, degrees: f64) -> Place {
        let (s, c) = degrees.to_radians().sin_cos();
        Place {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: x,
            f: y,
        }
    }

    /// Scaled by `sx` and `sy`, then moved to `(x, y)`.
    pub(crate) fn scaled(x: f64, y: f64, sx: f64, sy: f64) -> Place {
        Place {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            e: x,
            f: y,
        }
    }

    fn point(&self, p: Pt) -> Pt {
        Pt(
            self.a * p.0 + self.c * p.1 + self.e,
            self.b * p.0 + self.d * p.1 + self.f,
        )
    }

    /// The same shapes, moved there. Lines grow and shrink with them.
    pub(crate) fn all(&self, shapes: Vec<Shape>) -> Vec<Shape> {
        let growth = (self.a * self.d - self.b * self.c).abs().sqrt();
        shapes
            .into_iter()
            .map(|shape| Shape {
                cmds: shape
                    .cmds
                    .into_iter()
                    .map(|cmd| match cmd {
                        Cmd::Move(p) => Cmd::Move(self.point(p)),
                        Cmd::Line(p) => Cmd::Line(self.point(p)),
                        Cmd::Curve(a, b, c) => {
                            Cmd::Curve(self.point(a), self.point(b), self.point(c))
                        }
                        Cmd::Close => Cmd::Close,
                    })
                    .collect(),
                stroke: shape.stroke.map(|(colour, width)| (colour, width * growth)),
                ..shape
            })
            .collect()
    }
}

/// Reads the path commands the design uses: M, L, H, V, C, Q and Z, all absolute.
pub(crate) fn path(text: &str) -> Vec<Cmd> {
    let mut cmds = Vec::new();
    let mut numbers = Vec::new();
    let mut letter = 'M';
    let mut here = Pt(0.0, 0.0);
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', ',']);
        let Some(first) = rest.chars().next() else {
            break;
        };
        if first.is_ascii_alphabetic() {
            letter = first;
            rest = &rest[1..];
            if letter == 'Z' {
                cmds.push(Cmd::Close);
            }
            continue;
        }
        let end = rest
            .char_indices()
            .skip(1)
            .find(|&(_, c)| !(c.is_ascii_digit() || c == '.'))
            .map_or(rest.len(), |(at, _)| at);
        let Ok(number) = rest[..end].parse::<f64>() else {
            break;
        };
        rest = &rest[end..];
        numbers.push(number);
        let wants = match letter {
            'M' | 'L' => 2,
            'H' | 'V' => 1,
            'Q' => 4,
            'C' => 6,
            _ => break,
        };
        if numbers.len() < wants {
            continue;
        }
        let n = std::mem::take(&mut numbers);
        match letter {
            'M' => {
                here = Pt(n[0], n[1]);
                cmds.push(Cmd::Move(here));
                // More pairs after an M are lines.
                letter = 'L';
            }
            'L' => {
                here = Pt(n[0], n[1]);
                cmds.push(Cmd::Line(here));
            }
            'H' => {
                here = Pt(n[0], here.1);
                cmds.push(Cmd::Line(here));
            }
            'V' => {
                here = Pt(here.0, n[0]);
                cmds.push(Cmd::Line(here));
            }
            'Q' => {
                let (handle, end) = (Pt(n[0], n[1]), Pt(n[2], n[3]));
                let toward = |from: Pt| {
                    Pt(
                        from.0 + (handle.0 - from.0) * 2.0 / 3.0,
                        from.1 + (handle.1 - from.1) * 2.0 / 3.0,
                    )
                };
                cmds.push(Cmd::Curve(toward(here), toward(end), end));
                here = end;
            }
            _ => {
                here = Pt(n[4], n[5]);
                cmds.push(Cmd::Curve(Pt(n[0], n[1]), Pt(n[2], n[3]), here));
            }
        }
    }
    cmds
}

fn pen(cmds: Vec<Cmd>, fill: Option<u32>, width: f64) -> Shape {
    Shape {
        cmds,
        fill,
        stroke: Some((INK, width)),
    }
}

pub(crate) fn circle(cx: f64, cy: f64, r: f64) -> Vec<Cmd> {
    let k = ROUND * r;
    vec![
        Cmd::Move(Pt(cx + r, cy)),
        Cmd::Curve(Pt(cx + r, cy + k), Pt(cx + k, cy + r), Pt(cx, cy + r)),
        Cmd::Curve(Pt(cx - k, cy + r), Pt(cx - r, cy + k), Pt(cx - r, cy)),
        Cmd::Curve(Pt(cx - r, cy - k), Pt(cx - k, cy - r), Pt(cx, cy - r)),
        Cmd::Curve(Pt(cx + k, cy - r), Pt(cx + r, cy - k), Pt(cx + r, cy)),
        Cmd::Close,
    ]
}

/// The upper half of a circle, from its left end to its right end.
fn dome(cx: f64, cy: f64, r: f64) -> Vec<Cmd> {
    let k = ROUND * r;
    vec![
        Cmd::Move(Pt(cx - r, cy)),
        Cmd::Curve(Pt(cx - r, cy - k), Pt(cx - k, cy - r), Pt(cx, cy - r)),
        Cmd::Curve(Pt(cx + k, cy - r), Pt(cx + r, cy - k), Pt(cx + r, cy)),
    ]
}

// --- leaves, flowers, buds -------------------------------------------------------------------------------

struct Leaf {
    at: Pt,
    degrees: f64,
    length: f64,
    fill: u32,
    /// Which side the leaf bulges: 1 or -1.
    side: f64,
}

fn leaf(leaf: Leaf) -> Vec<Shape> {
    const WIDE: f64 = 0.34;
    let q = |u: f64, v: f64| Pt(u * leaf.length, v * leaf.length * leaf.side);
    let outline = vec![
        Cmd::Move(Pt(0.0, 0.0)),
        Cmd::Curve(q(0.18, -WIDE), q(0.62, -WIDE * 1.15), q(1.0, -0.1)),
        Cmd::Curve(q(0.82, WIDE * 0.35), q(0.4, WIDE * 0.95), Pt(0.0, 0.0)),
        Cmd::Close,
    ];
    // The midrib, a curve with one handle, then the veins off it.
    let toward = |from: Pt| {
        let handle = q(0.5, -0.02);
        Pt(
            from.0 + (handle.0 - from.0) * 2.0 / 3.0,
            from.1 + (handle.1 - from.1) * 2.0 / 3.0,
        )
    };
    let tip = q(0.86, -0.09);
    let mut veins = vec![
        Cmd::Move(Pt(0.0, 0.0)),
        Cmd::Curve(toward(Pt(0.0, 0.0)), toward(tip), tip),
    ];
    for u in [0.26, 0.42, 0.58] {
        veins.extend([
            Cmd::Move(q(u, -0.03)),
            Cmd::Line(q(u + 0.12, -WIDE * 0.55)),
            Cmd::Move(q(u, -0.02)),
            Cmd::Line(q(u + 0.13, WIDE * 0.36)),
        ]);
    }
    Place::at(leaf.at.0, leaf.at.1, leaf.degrees).all(vec![
        pen(outline, Some(leaf.fill), 1.6),
        pen(veins, None, 1.6 * 0.62),
    ])
}

fn petals(
    n: u32,
    r: f64,
    inner: f64,
    wide: f64,
    fill: u32,
    width: f64,
    hatched: bool,
) -> Vec<Shape> {
    let mut shapes = Vec::new();
    for i in 0..n {
        let shoulder = inner + (r - inner) * 0.3;
        let outline = vec![
            Cmd::Move(Pt(inner, 0.0)),
            Cmd::Curve(Pt(shoulder, -wide), Pt(r * 0.92, -wide), Pt(r, 0.0)),
            Cmd::Curve(Pt(r * 0.92, wide), Pt(shoulder, wide), Pt(inner, 0.0)),
            Cmd::Close,
        ];
        let mut petal = vec![pen(outline, Some(fill), width)];
        if hatched {
            let strokes = vec![
                Cmd::Move(Pt(r * 0.62, 0.0)),
                Cmd::Line(Pt(r * 0.9, 0.0)),
                Cmd::Move(Pt(r * 0.66, -wide * 0.35)),
                Cmd::Line(Pt(r * 0.84, -wide * 0.35)),
                Cmd::Move(Pt(r * 0.66, wide * 0.35)),
                Cmd::Line(Pt(r * 0.84, wide * 0.35)),
            ];
            petal.push(pen(strokes, None, width * 0.6));
        }
        let turn = 360.0 * f64::from(i) / f64::from(n);
        shapes.extend(Place::at(0.0, 0.0, turn).all(petal));
    }
    shapes
}

/// A composite flower of radius `r`; `colours` are the outer ring, the inner ring and the heart.
pub(crate) fn flower(
    x: f64,
    y: f64,
    r: f64,
    turn: f64,
    colours: [u32; 3],
    width: f64,
) -> Vec<Shape> {
    let mut shapes = petals(10, r, r * 0.3, r * 0.3, colours[0], width, r > 20.0);
    shapes.extend(petals(
        8,
        r * 0.62,
        r * 0.18,
        r * 0.22,
        colours[1],
        width,
        false,
    ));
    shapes.push(pen(circle(0.0, 0.0, r * 0.27), Some(colours[2]), width));
    if r > 14.0 {
        for k in 0..6 {
            let angle = f64::from(k) * PI / 3.0;
            let (at_x, at_y) = (r * 0.16 * angle.cos(), r * 0.16 * angle.sin());
            shapes.push(Shape {
                cmds: circle(at_x, at_y, r * 0.035),
                fill: Some(PAPER),
                stroke: None,
            });
        }
    }
    Place::at(x, y, turn).all(shapes)
}

/// A closed bud pointing at `degrees`.
pub(crate) fn bud(x: f64, y: f64, degrees: f64, length: f64, fill: u32, width: f64) -> Vec<Shape> {
    let p = |u: f64, v: f64| Pt(u * length, v * length);
    let start = Pt(0.0, 0.0);
    let petal = vec![
        Cmd::Move(start),
        Cmd::Curve(p(0.2, -0.42), p(0.7, -0.36), p(1.0, 0.0)),
        Cmd::Curve(p(0.7, 0.36), p(0.2, 0.42), start),
        Cmd::Close,
    ];
    let sheath = vec![
        Cmd::Move(start),
        Cmd::Curve(p(0.1, -0.34), p(0.34, -0.4), p(0.62, -0.3)),
        Cmd::Curve(p(0.4, -0.14), p(0.3, 0.14), p(0.62, 0.3)),
        Cmd::Curve(p(0.34, 0.4), p(0.1, 0.34), start),
        Cmd::Close,
    ];
    Place::at(x, y, degrees).all(vec![
        pen(petal, Some(fill), width),
        pen(sheath, Some(GREEN), width),
    ])
}

// --- the voice -------------------------------------------------------------------------------------------

/// One leaf of the creeper: how long it is and how far it stands off the stem, in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VineLeaf {
    pub length: f64,
    pub opening: f64,
}

/// The creeper, 20 wide for each leaf and 44 high.
pub(crate) fn vine(leaves: &[VineLeaf]) -> Vec<Shape> {
    let stem_y = |x: f64| 22.0 + 3.2 * (x / 20.0 * PI).sin();
    let end = 20 * leaves.len();
    let stem: Vec<Cmd> = (2..=end)
        .step_by(3)
        .map(|x| {
            let x = x as f64;
            let p = Pt(x, stem_y(x));
            if x < 3.0 { Cmd::Move(p) } else { Cmd::Line(p) }
        })
        .collect();
    let mut shapes = vec![pen(stem, None, 2.0)];
    for (i, leaf) in leaves.iter().enumerate() {
        let x = 20.0 * i as f64 + 7.0;
        let even = i % 2 == 0;
        let up = if even { 1.0 } else { -1.0 };
        let (s, c) = (-up * leaf.opening).to_radians().sin_cos();
        let a = leaf.length;
        let q = |u: f64, v: f64| Pt(x + (u * c - v * s) * a, stem_y(x) + (u * s + v * c) * a);
        const WIDE: f64 = 0.42;
        let outline = vec![
            Cmd::Move(q(0.0, 0.0)),
            Cmd::Curve(q(0.18, -WIDE), q(0.62, -WIDE * 1.1), q(1.0, 0.0)),
            Cmd::Curve(q(0.7, WIDE * 0.9), q(0.25, WIDE), q(0.0, 0.0)),
            Cmd::Close,
        ];
        let fill = if even { MADDER } else { YELLOW };
        shapes.push(pen(outline, Some(fill), 1.3));
        let midrib = vec![Cmd::Move(q(0.0, 0.0)), Cmd::Line(q(0.72, 0.0))];
        shapes.push(pen(midrib, None, 0.8));
    }
    shapes
}

// --- small signs -----------------------------------------------------------------------------------------

/// The flower of "written", in a square of side `size`.
pub(crate) fn bloom(size: f64) -> Vec<Shape> {
    let scale = size / 42.0;
    let shapes = flower(0.0, 0.0, 19.0, 0.0, [YELLOW, PAPER, MADDER], 1.6);
    Place::scaled(size / 2.0, size / 2.0, scale, scale).all(shapes)
}

/// A twig with a closed bud, `width` by 28/54 of it: nothing was typed.
pub(crate) fn twig(width: f64) -> Vec<Shape> {
    let mut shapes = vec![pen(path("M2 18C14 10 24 22 38 13"), None, 2.0)];
    shapes.extend(bud(37.0, 13.5, -24.0, 14.0, PAPER, 1.3));
    let scale = width / 54.0;
    Place::scaled(0.0, 0.0, scale, scale).all(shapes)
}

/// A crossed-out microphone in a square of 24.
pub(crate) fn microphone_off() -> Vec<Shape> {
    let body = "M12 3C13.66 3 15 4.34 15 6V11C15 12.66 13.66 14 12 14C10.34 14 9 12.66 9 11V6\
                C9 4.34 10.34 3 12 3Z";
    let cradle = "M5.5 11C5.5 14.59 8.41 17.5 12 17.5C15.59 17.5 18.5 14.59 18.5 11";
    [body, cradle, "M12 17.5V21", "M4 3L20 20"]
        .into_iter()
        .map(|d| Shape {
            cmds: path(d),
            fill: None,
            stroke: Some((MADDER, 2.4)),
        })
        .collect()
}

// --- the tree of life ------------------------------------------------------------------------------------

/// Points along a cubic curve, for branches.
fn along(p: [Pt; 4], n: usize) -> Vec<Pt> {
    (0..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let weight = [
                (1.0 - t).powi(3),
                3.0 * t * (1.0 - t).powi(2),
                3.0 * t * t * (1.0 - t),
                t.powi(3),
            ];
            let mix = |part: fn(Pt) -> f64| (0..4).map(|k| weight[k] * part(p[k])).sum::<f64>();
            Pt(mix(|p| p.0), mix(|p| p.1))
        })
        .collect()
}

/// The direction of the curve at point `i`, in degrees.
fn heading(points: &[Pt], i: usize) -> f64 {
    let a = points[i.saturating_sub(1)];
    let b = points[(i + 1).min(points.len() - 1)];
    (b.1 - a.1).atan2(b.0 - a.0).to_degrees()
}

/// A branch that thins from `from` to `to`, with bark strokes on the thick part if `bark`.
fn taper(points: &[Pt], from: f64, to: f64, bark: bool) -> Vec<Shape> {
    let n = (points.len() - 1) as f64;
    let (mut left, mut right, mut strokes) = (Vec::new(), Vec::new(), Vec::new());
    for (i, &Pt(x, y)) in points.iter().enumerate() {
        let (s, c) = (heading(points, i) + 90.0).to_radians().sin_cos();
        let w = (from + (to - from) * (i as f64 / n).powf(0.7)) / 2.0;
        left.push(Pt(x + c * w, y + s * w));
        right.push(Pt(x - c * w, y - s * w));
        if bark && w > 4.0 {
            let start = Pt(x + c * w, y + s * w);
            let handle = Pt(x + c * w * 0.5 + 3.0, y + s * w * 0.5 - 4.0);
            let end = Pt(x + c * w * 0.05, y + s * w * 0.05 - 5.0);
            let toward = |p: Pt| {
                Pt(
                    p.0 + (handle.0 - p.0) * 2.0 / 3.0,
                    p.1 + (handle.1 - p.1) * 2.0 / 3.0,
                )
            };
            strokes.extend([
                Cmd::Move(start),
                Cmd::Curve(toward(start), toward(end), end),
            ]);
        }
    }
    right.reverse();
    let mut outline: Vec<Cmd> = left.into_iter().chain(right).map(Cmd::Line).collect();
    if let Some(Cmd::Line(first)) = outline.first().copied() {
        outline[0] = Cmd::Move(first);
    }
    outline.push(Cmd::Close);
    let mut shapes = vec![pen(outline, Some(BARK), 1.6)];
    if !strokes.is_empty() {
        shapes.push(pen(strokes, None, 1.6 * 0.6));
    }
    shapes
}

/// The scalloped mound the tree stands on.
fn mound(cx: f64, bottom: f64, width: f64, rows: u32, r: f64) -> Vec<Shape> {
    let mut shapes = Vec::new();
    for k in (0..rows).rev() {
        let n = ((width / (2.0 * r)).round() as u32)
            .saturating_sub(k)
            .max(1);
        let y = bottom - f64::from(k) * r * 0.8;
        for i in 0..n {
            let x = cx + (f64::from(i) - f64::from(n - 1) / 2.0) * 2.0 * r;
            let fill = [YELLOW, PAPER, GREEN][((i + k) % 3) as usize];
            let mut scallop = dome(x, y, r);
            scallop.extend([
                Cmd::Line(Pt(x + r, y + r)),
                Cmd::Line(Pt(x - r, y + r)),
                Cmd::Close,
            ]);
            shapes.push(pen(scallop, Some(fill), 1.6));
            shapes.push(pen(dome(x, y, r * 0.55), None, 1.0));
        }
    }
    shapes
}

fn parrot(x: f64, y: f64, scale: f64) -> Vec<Shape> {
    let part = |d: &str, fill: Option<u32>, width: f64| pen(path(d), fill, width);
    let collar = Shape {
        cmds: path("M-9 -26C4 -20 22 -20 37 -26"),
        fill: None,
        stroke: Some((MADDER, 4.0)),
    };
    let mut shapes = vec![
        part(
            "M-26 18C-52 44 -70 78 -78 112C-54 92 -30 66 -10 36Z",
            Some(YELLOW),
            1.6,
        ),
        part(
            "M-22 26C-42 50 -58 78 -70 100M-16 32C-34 56 -50 78 -64 96",
            None,
            1.0,
        ),
        part(
            "M12 -50C34 -50 40 -26 34 -2C28 24 4 42 -32 32C-28 8 -14 -10 -8 -28C-6 -42 0 -50 12 -50Z",
            Some(GREEN),
            1.6,
        ),
        part(
            "M20 -14C16 14 -8 32 -46 36C-34 14 -24 -6 -4 -16C6 -20 16 -20 20 -14Z",
            Some(PAPER),
            1.6,
        ),
        part(
            "M10 -8C6 4 -4 12 -18 16M2 -10C-4 2 -12 10 -28 18M16 -6C14 10 2 22 -14 26",
            None,
            1.1,
        ),
        collar,
        part(
            "M29 -46C44 -46 47 -32 39 -23C36 -30 33 -33 28 -33Z",
            Some(MADDER),
            1.6,
        ),
        pen(circle(19.0, -37.0, 5.0), Some(PAPER), 1.6),
    ];
    shapes.push(Shape {
        cmds: circle(20.0, -37.0, 2.0),
        fill: Some(INK),
        stroke: None,
    });
    shapes.push(part("M4 34L2 48M12 30L12 44", None, 2.4));
    Place::scaled(x, y, scale, scale).all(shapes)
}

/// The tree of life in a panel of `width` by `height`: 1 a sapling, 2 in leaf, 3 in flower with a parrot.
pub(crate) fn tree(stage: u32, width: f64, height: f64) -> Vec<Shape> {
    let base = height - 92.0;
    let tall = match stage {
        1 => 190.0,
        2 => 330.0,
        _ => 430.0,
    };
    let cx = width / 2.0;
    let trunk = along(
        [
            Pt(cx, base + 8.0),
            Pt(cx - 54.0, base - tall * 0.36),
            Pt(cx + 58.0, base - tall * 0.62),
            Pt(cx - 4.0, base - tall),
        ],
        40,
    );
    // How high each branch leaves the trunk, to which side, how long, and what it ends in.
    let branches: &[(f64, f64, f64, Option<f64>)] = match stage {
        1 => &[],
        2 => &[
            (120.0, 1.0, 104.0, None),
            (196.0, -1.0, 112.0, Some(31.0)),
            (262.0, 1.0, 86.0, None),
        ],
        _ => &[
            (112.0, 1.0, 118.0, Some(31.0)),
            (176.0, -1.0, 126.0, Some(38.0)),
            (250.0, 1.0, 116.0, Some(38.0)),
            (318.0, -1.0, 100.0, Some(31.0)),
            (376.0, 1.0, 80.0, None),
        ],
    };
    let colours = [YELLOW, PAPER, GREEN];
    let (mut behind, mut front) = (Vec::new(), Vec::new());
    for (n, &(up, side, length, bloom_of)) in branches.iter().enumerate() {
        let level = base - up;
        let from = trunk
            .iter()
            .copied()
            .min_by(|a, b| (a.1 - level).abs().total_cmp(&(b.1 - level).abs()))
            .unwrap_or(Pt(cx, level));
        let Pt(x, y) = from;
        let points = along(
            [
                from,
                Pt(x + side * length * 0.45, y + 10.0),
                Pt(x + side * length * 1.02, y - 6.0),
                Pt(x + side * length * 0.96, y - length * 0.44),
            ],
            20,
        );
        behind.extend(taper(&points, 9.0, 3.5, false));
        for (k, (j, lean)) in [(5, -1.0), (8, 1.0), (11, -1.0), (14, 1.0), (17, side)]
            .into_iter()
            .enumerate()
        {
            behind.extend(leaf(Leaf {
                at: points[j],
                degrees: heading(&points, j) + lean * 58.0,
                length: 26.0 + 4.0 * (k % 2) as f64,
                fill: colours[(k + n) % 3],
                side: lean,
            }));
        }
        let Pt(ex, ey) = points[20];
        match bloom_of {
            None => front.extend(bud(ex, ey, heading(&points, 20), 34.0, PAPER, 1.6)),
            Some(r) => {
                let ring = if n % 2 == 0 {
                    [PAPER, YELLOW, MADDER]
                } else {
                    [YELLOW, PAPER, MADDER]
                };
                front.extend(flower(ex, ey - 8.0, r, n as f64 * 17.0, ring, 1.6));
            }
        }
    }

    let mut shapes = Vec::new();
    let first = if stage == 1 { 8 } else { 6 };
    for (k, i) in (first..39).step_by(4).enumerate() {
        let near_a_branch = branches
            .iter()
            .any(|&(up, ..)| (trunk[i].1 - (base - up)).abs() < 16.0);
        if stage > 1 && near_a_branch {
            continue;
        }
        let lean = if k % 2 == 1 { 1.0 } else { -1.0 };
        shapes.extend(leaf(Leaf {
            at: trunk[i],
            degrees: heading(&trunk, i) + lean * 54.0,
            length: if stage == 1 { 40.0 } else { 28.0 },
            fill: colours[k % 3],
            side: lean,
        }));
    }
    shapes.extend(behind);
    let thick = match stage {
        1 => 13.0,
        2 => 21.0,
        _ => 27.0,
    };
    shapes.extend(taper(&trunk, thick, 4.0, true));
    shapes.extend(mound(cx, base + 34.0, 232.0, 3, 21.0));
    shapes.extend(front);
    let Pt(tx, ty) = trunk[40];
    shapes.extend(match stage {
        1 => bud(tx, ty + 2.0, -92.0, 44.0, PAPER, 1.6),
        2 => flower(tx, ty - 8.0, 34.0, 8.0, [PAPER, YELLOW, MADDER], 1.6),
        _ => flower(tx, ty - 8.0, 44.0, 8.0, [PAPER, YELLOW, MADDER], 1.6),
    });
    if stage >= 3 {
        shapes.extend(parrot(cx - 58.0, base - 201.0, 0.6));
    }
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(shapes: &[Shape]) -> impl Iterator<Item = Pt> + '_ {
        shapes
            .iter()
            .flat_map(|s| &s.cmds)
            .filter_map(|cmd| match *cmd {
                Cmd::Move(p) | Cmd::Line(p) | Cmd::Curve(_, _, p) => Some(p),
                Cmd::Close => None,
            })
    }

    #[test]
    fn paths_of_the_design_are_read() {
        assert_eq!(
            path("M1 2L3-4V6H7Z"),
            [
                Cmd::Move(Pt(1.0, 2.0)),
                Cmd::Line(Pt(3.0, -4.0)),
                Cmd::Line(Pt(3.0, 6.0)),
                Cmd::Line(Pt(7.0, 6.0)),
                Cmd::Close,
            ]
        );
        assert_eq!(
            path("M0 0C.5 1 2 3 4 5")[1],
            Cmd::Curve(Pt(0.5, 1.0), Pt(2.0, 3.0), Pt(4.0, 5.0))
        );
        assert!(matches!(path("M0 0Q3 3 6 0")[1], Cmd::Curve(a, b, _) if a.0 == 2.0 && b.0 == 4.0));
    }

    #[test]
    fn a_turn_goes_clockwise_on_the_screen() {
        let p = Place::at(10.0, 0.0, 90.0).point(Pt(1.0, 0.0));
        assert!((p.0 - 10.0).abs() < 1e-9 && (p.1 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn the_creeper_has_a_stem_and_two_strokes_for_each_leaf() {
        let leaves = [VineLeaf {
            length: 15.0,
            opening: 58.0,
        }; 9];
        let shapes = vine(&leaves);
        assert_eq!(shapes.len(), 1 + 2 * 9);
        for p in ends(&shapes) {
            assert!((0.0..=200.0).contains(&p.0), "{p:?}");
            assert!((0.0..=44.0).contains(&p.1), "{p:?}");
        }
    }

    #[test]
    fn every_stage_of_the_tree_fits_its_panel() {
        for stage in 1..=3 {
            let shapes = tree(stage, 340.0, 640.0);
            for p in ends(&shapes) {
                assert!((0.0..=340.0).contains(&p.0), "stage {stage} {p:?}");
                assert!((0.0..=640.0).contains(&p.1), "stage {stage} {p:?}");
            }
        }
        assert!(tree(3, 340.0, 640.0).len() > tree(1, 340.0, 640.0).len());
    }

    #[test]
    fn small_signs_stay_in_their_boxes() {
        for p in ends(&bloom(56.0)) {
            assert!(
                (0.0..=56.0).contains(&p.0) && (0.0..=56.0).contains(&p.1),
                "{p:?}"
            );
        }
        for p in ends(&twig(54.0)) {
            assert!(
                (0.0..=54.0).contains(&p.0) && (0.0..=28.0).contains(&p.1),
                "{p:?}"
            );
        }
        for p in ends(&microphone_off()) {
            assert!(
                (0.0..=24.0).contains(&p.0) && (0.0..=24.0).contains(&p.1),
                "{p:?}"
            );
        }
    }
}
