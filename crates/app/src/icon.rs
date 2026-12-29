//! The menu-bar icon (the tray icon on Windows), drawn from the paths of `design/kalam.py` (`sprig`): two leaves
//! when ready, the same on a red tile while listening, a bud when something needs the user. Drawn here so that the
//! app carries no image.

/// What the icon says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IconState {
    #[default]
    Ready,
    Listening,
    Attention,
}

/// Where the picture goes, which decides its colour and the tile's width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// A Mac's menu bar: black, which the system turns into the bar's own colour.
    MenuBar,
    /// Windows' taskbar, which recolours nothing: cream on a dark one.
    DarkTaskbar,
    /// And dark on a light one.
    LightTaskbar,
}

impl Look {
    pub fn of(windows: bool, light_taskbar: bool) -> Look {
        match (windows, light_taskbar) {
            (false, _) => Look::MenuBar,
            (true, false) => Look::DarkTaskbar,
            (true, true) => Look::LightTaskbar,
        }
    }
}

/// Pixels, straight alpha, row by row.
pub struct Picture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl IconState {
    /// Whether the system may recolour it for a dark menu bar. The listening tile keeps its red.
    #[cfg(any(test, target_os = "macos"))]
    pub fn is_template(self) -> bool {
        self != IconState::Listening
    }
}

/// Twice the 18 points a Mac gives an icon. Windows scales it to the size of its tray.
const SIDE: u32 = 36;
/// On a Mac the tile is wider than the glyph, as in the design. A Windows tray icon is always square.
const TILE_WIDTH: u32 = 44;
const MADDER: [u8; 3] = [0x9b, 0x2a, 0x1f];
const CREAM: [u8; 3] = [0xfc, 0xf5, 0xe4];
/// The design's ink, for a light taskbar.
const INK: [u8; 3] = [0x23, 0x17, 0x13];
/// Sub-pixels each way, for smooth edges.
const SAMPLES: u32 = 4;

type Point = (f32, f32);

/// The paths of one glyph on a 24 by 24 field.
struct Glyph {
    filled: Vec<Vec<Point>>,
    /// Lines and their width.
    stroked: Vec<(Vec<Point>, f32)>,
}

fn curve(from: Point, a: Point, b: Point, to: Point, into: &mut Vec<Point>) {
    const STEPS: u32 = 24;
    if into.is_empty() {
        into.push(from);
    }
    for step in 1..=STEPS {
        let t = step as f32 / STEPS as f32;
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let points = [from, a, b, to];
        let at = |pick: fn(Point) -> f32| -> f32 {
            weights.iter().zip(points).map(|(w, p)| w * pick(p)).sum()
        };
        into.push((at(|p| p.0), at(|p| p.1)));
    }
}

/// `M start C .. C .. Z`, closed.
fn closed(start: Point, curves: &[[Point; 3]]) -> Vec<Point> {
    let mut points = Vec::new();
    let mut from = start;
    for [a, b, to] in curves {
        curve(from, *a, *b, *to, &mut points);
        from = *to;
    }
    points.push(start);
    points
}

fn glyph(state: IconState) -> Glyph {
    if state == IconState::Attention {
        let bud = closed(
            (12.0, 3.0),
            &[
                [(8.0, 6.0), (8.0, 11.0), (12.0, 13.0)],
                [(16.0, 11.0), (16.0, 6.0), (12.0, 3.0)],
            ],
        );
        return Glyph {
            filled: Vec::new(),
            stroked: vec![(vec![(12.0, 22.0), (12.0, 13.0)], 2.0), (bud, 2.0)],
        };
    }
    let left = closed(
        (12.0, 15.0),
        &[
            [(6.0, 15.0), (3.0, 11.0), (3.0, 5.0)],
            [(9.0, 5.0), (12.0, 9.0), (12.0, 15.0)],
        ],
    );
    let right = closed(
        (12.0, 11.0),
        &[
            [(12.0, 6.0), (15.0, 3.0), (21.0, 3.0)],
            [(21.0, 9.0), (18.0, 12.0), (12.0, 11.0)],
        ],
    );
    Glyph {
        stroked: vec![
            (vec![(12.0, 22.0), (12.0, 10.0)], 2.0),
            (left.clone(), 1.2),
            (right.clone(), 1.2),
        ],
        filled: vec![left, right],
    }
}

fn inside(polygon: &[Point], (x, y): Point) -> bool {
    let mut odd = false;
    for pair in polygon.windows(2) {
        let ((x1, y1), (x2, y2)) = (pair[0], pair[1]);
        if (y1 > y) != (y2 > y) && x < (x2 - x1) * (y - y1) / (y2 - y1) + x1 {
            odd = !odd;
        }
    }
    odd
}

/// Distance from `p` to the line from `a` to `b`, so that ends and joins come out round.
fn distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    let along = if length == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0)
    };
    let (x, y) = (a.0 + along * dx - p.0, a.1 + along * dy - p.1);
    (x * x + y * y).sqrt()
}

impl Glyph {
    fn covers(&self, p: Point) -> bool {
        self.filled.iter().any(|polygon| inside(polygon, p))
            || self.stroked.iter().any(|(line, width)| {
                line.windows(2)
                    .any(|pair| distance(p, pair[0], pair[1]) <= width / 2.0)
            })
    }
}

/// Whether `p` is in a rectangle of `size` with corners of `radius`.
fn rounded((x, y): Point, size: Point, radius: f32) -> bool {
    let near = |v: f32, max: f32| v.clamp(radius, max - radius);
    let (dx, dy) = (x - near(x, size.0), y - near(y, size.1));
    dx * dx + dy * dy <= radius * radius
}

/// How much of the pixel at (`x`, `y`) `covers`, from 0 to 1.
fn share(x: u32, y: u32, covers: impl Fn(Point) -> bool) -> f32 {
    let step = 1.0 / SAMPLES as f32;
    let hit = (0..SAMPLES * SAMPLES)
        .filter(|i| {
            let (i, j) = (i % SAMPLES, i / SAMPLES);
            covers((
                x as f32 + (i as f32 + 0.5) * step,
                y as f32 + (j as f32 + 0.5) * step,
            ))
        })
        .count();
    hit as f32 / (SAMPLES * SAMPLES) as f32
}

pub fn draw(state: IconState, look: Look) -> Picture {
    let glyph = glyph(state);
    let listening = state == IconState::Listening;
    let width = if listening && look == Look::MenuBar {
        TILE_WIDTH
    } else {
        SIDE
    };
    // The glyph fills the field, or sits smaller in the middle of the tile.
    let scale = if listening { 1.25 } else { SIDE as f32 / 24.0 };
    let left = (width as f32 - 24.0 * scale) / 2.0;
    let top = (SIDE as f32 - 24.0 * scale) / 2.0;
    let to_glyph = |(x, y): Point| ((x - left) / scale, (y - top) / scale);
    let mut rgba = Vec::with_capacity((width * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..width {
            let ink = share(x, y, |p| glyph.covers(to_glyph(p)));
            let (colour, alpha) = if listening {
                let tile = share(x, y, |p| rounded(p, (width as f32, SIDE as f32), 9.0));
                let mix = |a: u8, b: u8| (f32::from(a) * (1.0 - ink) + f32::from(b) * ink) as u8;
                let colour = [
                    mix(MADDER[0], CREAM[0]),
                    mix(MADDER[1], CREAM[1]),
                    mix(MADDER[2], CREAM[2]),
                ];
                (colour, tile)
            } else {
                let colour = match look {
                    // Black with alpha: the system gives it the menu bar's colour.
                    Look::MenuBar => [0, 0, 0],
                    Look::DarkTaskbar => CREAM,
                    Look::LightTaskbar => INK,
                };
                (colour, ink)
            };
            rgba.extend_from_slice(&[colour[0], colour[1], colour[2], (alpha * 255.0) as u8]);
        }
    }
    Picture {
        rgba,
        width,
        height: SIDE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(p: &Picture, x: u32, y: u32) -> u8 {
        p.rgba[((y * p.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn each_state_has_its_own_picture_of_the_right_size() {
        let states = [IconState::Ready, IconState::Listening, IconState::Attention];
        for state in states {
            let picture = draw(state, Look::MenuBar);
            assert_eq!(
                picture.rgba.len(),
                (picture.width * picture.height * 4) as usize
            );
            assert_eq!(picture.height, SIDE);
        }
        assert_eq!(draw(IconState::Listening, Look::MenuBar).width, TILE_WIDTH);
        assert!(
            draw(IconState::Ready, Look::MenuBar).rgba
                != draw(IconState::Attention, Look::MenuBar).rgba
        );
        assert!(!IconState::Listening.is_template() && IconState::Ready.is_template());
    }

    #[test]
    fn the_stem_and_the_leaves_are_inked_and_the_corners_are_not() {
        let ready = draw(IconState::Ready, Look::MenuBar);
        // The stem runs down the middle; the corners stay empty.
        assert_eq!(alpha(&ready, 18, 30), 255);
        assert_eq!(alpha(&ready, 0, 0), 0);
        assert_eq!(alpha(&ready, 35, 35), 0);
        // Inside the left leaf.
        assert_eq!(alpha(&ready, 10, 14), 255);
        // The bud is an outline: its middle is empty.
        assert_eq!(alpha(&draw(IconState::Attention, Look::MenuBar), 18, 12), 0);
        // The tile is solid red in its middle edge and clear at its corner.
        let tile = draw(IconState::Listening, Look::MenuBar);
        assert_eq!(alpha(&tile, 4, 18), 255);
        assert_eq!(alpha(&tile, 0, 0), 0);
    }

    /// The colour of a pixel of the stem.
    fn stem(p: &Picture) -> [u8; 3] {
        let at = ((30 * p.width + p.width / 2) * 4) as usize;
        [p.rgba[at], p.rgba[at + 1], p.rgba[at + 2]]
    }

    #[test]
    fn on_windows_the_sprout_has_the_colour_the_taskbar_leaves_to_be_seen() {
        assert_eq!(Look::of(false, true), Look::MenuBar);
        assert_eq!(Look::of(false, false), Look::MenuBar);
        assert_eq!(Look::of(true, false), Look::DarkTaskbar);
        assert_eq!(Look::of(true, true), Look::LightTaskbar);
        for state in [IconState::Ready, IconState::Attention] {
            assert_eq!(stem(&draw(state, Look::MenuBar)), [0, 0, 0]);
            assert_eq!(stem(&draw(state, Look::DarkTaskbar)), CREAM);
            assert_eq!(stem(&draw(state, Look::LightTaskbar)), INK);
        }
    }

    #[test]
    fn the_listening_tile_is_square_on_windows() {
        for look in [Look::DarkTaskbar, Look::LightTaskbar] {
            let tile = draw(IconState::Listening, look);
            assert_eq!((tile.width, tile.height), (SIDE, SIDE));
            // Red at its edge, clear at its corner, and the sprout in cream on it, on either taskbar.
            assert_eq!(alpha(&tile, 2, 18), 255);
            assert_eq!(alpha(&tile, 0, 0), 0);
            assert_eq!(&tile.rgba[(18 * SIDE + 2) as usize * 4..][..3], &MADDER);
            let cream = tile
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[..3] == CREAM);
            assert!(cream.count() > 100);
        }
    }
}
