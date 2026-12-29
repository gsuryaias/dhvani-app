//! The tree of life on the setup window, after `tree()` in `design/kalam.py`, without the parrot.
//! Stage 1 is a sapling, 2 in leaf, 3 in flower. It fills a panel 340 wide and 640 high.

use super::kalam::{bud, flower};
use super::scene::{
    BARK, Color, Figure, GREEN, INK, MADDER, PAPER, Place, Point, Segment, Shape, Stroke, YELLOW,
    point,
};

const BASE: f32 = 640.0 - 92.0;
const MIDDLE: f32 = 170.0;
/// The curve constant that draws a quarter circle.
const KAPPA: f32 = 0.552_285;

fn ink(width: f32) -> Option<Stroke> {
    Some(Stroke { color: INK, width })
}

/// `count + 1` points along a cubic curve.
fn curve(p: [Point; 4], count: usize) -> Vec<Point> {
    (0..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            let u = 1.0 - t;
            let b = [u * u * u, 3.0 * t * u * u, 3.0 * t * t * u, t * t * t];
            point(
                (0..4).map(|k| b[k] * p[k].x).sum(),
                (0..4).map(|k| b[k] * p[k].y).sum(),
            )
        })
        .collect()
}

/// The direction of the line at point `i`, in degrees.
fn angle(points: &[Point], i: usize) -> f32 {
    let a = points[i.saturating_sub(1)];
    let b = points[(i + 1).min(points.len() - 1)];
    (b.y - a.y).atan2(b.x - a.x).to_degrees()
}

/// A leaf with its veins, pointing along `turn` degrees. `flip` is 1 or -1: which side curves more.
fn leaf(at: Point, turn: f32, length: f32, fill: Color, flip: f32) -> Vec<Shape> {
    let w = 0.34;
    let q = |u: f32, v: f32| point(u * length, v * length * flip);
    let outline = Figure {
        start: point(0.0, 0.0),
        segments: vec![
            Segment::Cubic(q(0.18, -w), q(0.62, -w * 1.15), q(1.0, -0.1)),
            Segment::Cubic(q(0.82, w * 0.35), q(0.4, w * 0.95), point(0.0, 0.0)),
        ],
        closed: true,
    };
    let mut veins = vec![Figure {
        start: point(0.0, 0.0),
        segments: vec![quad(point(0.0, 0.0), q(0.5, -0.02), q(0.86, -0.09))],
        closed: false,
    }];
    for u in [0.26, 0.42, 0.58] {
        for (from, to) in [
            (q(u, -0.03), q(u + 0.12, -w * 0.55)),
            (q(u, -0.02), q(u + 0.13, w * 0.36)),
        ] {
            veins.push(Figure {
                start: from,
                segments: vec![Segment::Line(to)],
                closed: false,
            });
        }
    }
    Place::at(at.x, at.y).turned(turn).shapes(vec![
        Shape::Path {
            figures: vec![outline],
            fill: Some(fill),
            stroke: ink(1.6),
        },
        Shape::Path {
            figures: veins,
            fill: None,
            stroke: ink(1.0),
        },
    ])
}

/// A quadratic curve written as a cubic one.
fn quad(from: Point, control: Point, to: Point) -> Segment {
    let toward = |a: Point| {
        point(
            a.x + (control.x - a.x) * 2.0 / 3.0,
            a.y + (control.y - a.y) * 2.0 / 3.0,
        )
    };
    Segment::Cubic(toward(from), toward(to), to)
}

/// A trunk or branch along `points`, thinner towards the end, with bark strokes when `hatched`.
fn taper(points: &[Point], from: f32, to: f32, hatched: bool) -> Vec<Shape> {
    let last = (points.len() - 1) as f32;
    let (mut left, mut right, mut bark) = (Vec::new(), Vec::new(), Vec::new());
    for (i, p) in points.iter().enumerate() {
        let (s, c) = (angle(points, i) + 90.0).to_radians().sin_cos();
        let w = (from + (to - from) * (i as f32 / last).powf(0.7)) / 2.0;
        left.push(point(p.x + c * w, p.y + s * w));
        right.push(point(p.x - c * w, p.y - s * w));
        if hatched && w > 4.0 {
            let start = point(p.x + c * w, p.y + s * w);
            let end = point(p.x + c * w * 0.05, p.y + s * w * 0.05 - 5.0);
            let control = point(p.x + c * w * 0.5 + 3.0, p.y + s * w * 0.5 - 4.0);
            bark.push(Figure {
                start,
                segments: vec![quad(start, control, end)],
                closed: false,
            });
        }
    }
    let mut outline = left.into_iter().chain(right.into_iter().rev());
    let start = outline.next().unwrap_or_default();
    let mut shapes = vec![Shape::Path {
        figures: vec![Figure {
            start,
            segments: outline.map(Segment::Line).collect(),
            closed: true,
        }],
        fill: Some(BARK),
        stroke: ink(1.6),
    }];
    if !bark.is_empty() {
        shapes.push(Shape::Path {
            figures: bark,
            fill: None,
            stroke: ink(1.0),
        });
    }
    shapes
}

/// The upper half of a circle, from left to right.
fn arch(x: f32, y: f32, r: f32) -> [Segment; 2] {
    let k = r * KAPPA;
    [
        Segment::Cubic(point(x - r, y - k), point(x - k, y - r), point(x, y - r)),
        Segment::Cubic(point(x + k, y - r), point(x + r, y - k), point(x + r, y)),
    ]
}

/// The heap of rounded hills the tree stands on.
fn mound(by: f32) -> Vec<Shape> {
    let r = 21.0;
    let mut shapes = Vec::new();
    for row in (0..3u32).rev() {
        let count = 6 - row;
        let y = by - row as f32 * r * 0.8;
        for i in 0..count {
            let x = MIDDLE + (i as f32 - (count - 1) as f32 / 2.0) * 2.0 * r;
            let fill = [YELLOW, PAPER, GREEN][((i + row) % 3) as usize];
            let mut hill = arch(x, y, r).to_vec();
            hill.push(Segment::Line(point(x + r, y + r)));
            hill.push(Segment::Line(point(x - r, y + r)));
            shapes.push(Shape::Path {
                figures: vec![Figure {
                    start: point(x - r, y),
                    segments: hill,
                    closed: true,
                }],
                fill: Some(fill),
                stroke: ink(1.6),
            });
            shapes.push(Shape::Path {
                figures: vec![Figure {
                    start: point(x - r * 0.55, y),
                    segments: arch(x, y, r * 0.55).to_vec(),
                    closed: false,
                }],
                fill: None,
                stroke: ink(1.0),
            });
        }
    }
    shapes
}

#[derive(Clone, Copy)]
enum Tip {
    Bud,
    Flower(f32),
}

/// The branches of a stage: height above the ground, side, length and what grows at the end.
fn branches(stage: u8) -> &'static [(f32, f32, f32, Tip)] {
    match stage {
        0 | 1 => &[],
        2 => &[
            (120.0, 1.0, 104.0, Tip::Bud),
            (196.0, -1.0, 112.0, Tip::Flower(31.0)),
            (262.0, 1.0, 86.0, Tip::Bud),
        ],
        _ => &[
            (112.0, 1.0, 118.0, Tip::Flower(31.0)),
            (176.0, -1.0, 126.0, Tip::Flower(38.0)),
            (250.0, 1.0, 116.0, Tip::Flower(38.0)),
            (318.0, -1.0, 100.0, Tip::Flower(31.0)),
            (376.0, 1.0, 80.0, Tip::Bud),
        ],
    }
}

pub fn tree(stage: u8) -> Vec<Shape> {
    let height = match stage {
        0 | 1 => 190.0,
        2 => 330.0,
        _ => 430.0,
    };
    let top = BASE - height;
    let trunk_line = curve(
        [
            point(MIDDLE, BASE + 8.0),
            point(MIDDLE - 54.0, BASE - height * 0.36),
            point(MIDDLE + 58.0, BASE - height * 0.62),
            point(MIDDLE - 4.0, top),
        ],
        40,
    );
    let at_height = |y: f32| {
        (0..trunk_line.len())
            .min_by(|&a, &b| {
                (trunk_line[a].y - y)
                    .abs()
                    .total_cmp(&(trunk_line[b].y - y).abs())
            })
            .unwrap_or(0)
    };

    let dyes = [YELLOW, PAPER, GREEN];
    let (mut back, mut front) = (Vec::new(), Vec::new());
    for (n, &(up, side, length, tip)) in branches(stage).iter().enumerate() {
        let p = trunk_line[at_height(BASE - up)];
        let branch = curve(
            [
                p,
                point(p.x + side * length * 0.45, p.y + 10.0),
                point(p.x + side * length * 1.02, p.y - 6.0),
                point(p.x + side * length * 0.96, p.y - length * 0.44),
            ],
            20,
        );
        back.extend(taper(&branch, 9.0, 3.5, false));
        for (k, (j, s)) in [(5, -1.0), (8, 1.0), (11, -1.0), (14, 1.0), (17, side)]
            .into_iter()
            .enumerate()
        {
            let turn = angle(&branch, j) + s * 58.0;
            back.extend(leaf(
                branch[j],
                turn,
                26.0 + 4.0 * (k % 2) as f32,
                dyes[(k + n) % 3],
                s,
            ));
        }
        let end = branch[branch.len() - 1];
        match tip {
            Tip::Bud => front.extend(
                Place::at(end.x, end.y)
                    .turned(angle(&branch, 20))
                    .shapes(bud(34.0, PAPER, 1.6)),
            ),
            Tip::Flower(r) => {
                let colors = if n % 2 == 0 {
                    [PAPER, YELLOW, MADDER]
                } else {
                    [YELLOW, PAPER, MADDER]
                };
                front.extend(
                    Place::at(end.x, end.y - 8.0)
                        .turned(n as f32 * 17.0)
                        .shapes(flower(r, colors)),
                );
            }
        }
    }

    // Leaves on the trunk itself, away from where branches start.
    let mut shapes = Vec::new();
    let first = if stage <= 1 { 8 } else { 6 };
    for (k, i) in (first..39).step_by(4).enumerate() {
        let near_branch = branches(stage)
            .iter()
            .any(|&(up, ..)| (trunk_line[i].y - (BASE - up)).abs() < 16.0);
        if near_branch {
            continue;
        }
        let s = if k % 2 == 1 { 1.0 } else { -1.0 };
        let length = if stage <= 1 { 40.0 } else { 28.0 };
        let turn = angle(&trunk_line, i) + s * 54.0;
        shapes.extend(leaf(trunk_line[i], turn, length, dyes[k % 3], s));
    }
    shapes.extend(back);
    let thickness = match stage {
        0 | 1 => 13.0,
        2 => 21.0,
        _ => 27.0,
    };
    shapes.extend(taper(&trunk_line, thickness, 4.0, true));
    shapes.extend(mound(BASE + 34.0));
    shapes.extend(front);
    let crown = trunk_line[trunk_line.len() - 1];
    shapes.extend(match stage {
        0 | 1 => Place::at(crown.x, crown.y + 2.0)
            .turned(-92.0)
            .shapes(bud(44.0, PAPER, 1.6)),
        _ => Place::at(crown.x, crown.y - 8.0).turned(8.0).shapes(flower(
            if stage == 2 { 34.0 } else { 44.0 },
            [PAPER, YELLOW, MADDER],
        )),
    });
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flowers(shapes: &[Shape]) -> usize {
        // Each flower has one heart: a circle filled with madder.
        shapes
            .iter()
            .filter(|s| matches!(s, Shape::Circle { fill: Some(c), .. } if *c == MADDER))
            .count()
    }

    #[test]
    fn the_tree_grows_with_the_steps() {
        assert_eq!(flowers(&tree(1)), 0);
        assert_eq!(flowers(&tree(2)), 2);
        assert_eq!(flowers(&tree(3)), 5);
        assert!(tree(1).len() < tree(2).len() && tree(2).len() < tree(3).len());
    }

    #[test]
    fn the_tree_stays_in_its_panel() {
        for stage in 1..=3 {
            for shape in tree(stage) {
                let Shape::Path { figures, .. } = shape else {
                    continue;
                };
                for p in figures.iter().map(|f| f.start) {
                    assert!(
                        (0.0..=340.0).contains(&p.x) && (0.0..=640.0).contains(&p.y),
                        "stage {stage}: {p:?}"
                    );
                }
            }
        }
    }
}
