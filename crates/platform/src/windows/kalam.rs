//! Leaves, flowers, buds and the creeper: the drawings of `design/kalam.py`, ported so that they can be drawn
//! natively. Same numbers as there.

use super::scene::{
    Color, Figure, INK, MADDER, PAPER, Place, Point, Rect, Segment, Shape, Stroke, YELLOW, point,
};

fn ink(width: f32) -> Option<Stroke> {
    Some(Stroke { color: INK, width })
}

fn closed(start: Point, curves: &[[Point; 3]]) -> Figure {
    Figure {
        start,
        segments: curves
            .iter()
            .map(|&[a, b, c]| Segment::Cubic(a, b, c))
            .collect(),
        closed: true,
    }
}

fn line(from: Point, to: Point) -> Figure {
    Figure {
        start: from,
        segments: vec![Segment::Line(to)],
        closed: false,
    }
}

fn filled(figures: Vec<Figure>, fill: Color, width: f32) -> Shape {
    Shape::Path {
        figures,
        fill: Some(fill),
        stroke: ink(width),
    }
}

fn lines(figures: Vec<Figure>, width: f32) -> Shape {
    Shape::Path {
        figures,
        fill: None,
        stroke: ink(width),
    }
}

/// The petals of one ring of a flower, pointing outwards.
fn petals(
    count: u32,
    r: f32,
    r0: f32,
    w: f32,
    fill: Color,
    width: f32,
    hatched: bool,
) -> Vec<Shape> {
    let near = r0 + (r - r0) * 0.3;
    let petal = closed(
        point(r0, 0.0),
        &[
            [point(near, -w), point(r * 0.92, -w), point(r, 0.0)],
            [point(r * 0.92, w), point(near, w), point(r0, 0.0)],
        ],
    );
    let hatch = vec![
        line(point(r * 0.62, 0.0), point(r * 0.9, 0.0)),
        line(point(r * 0.66, -w * 0.35), point(r * 0.84, -w * 0.35)),
        line(point(r * 0.66, w * 0.35), point(r * 0.84, w * 0.35)),
    ];
    (0..count)
        .flat_map(|i| {
            let turn = Place::at(0.0, 0.0).turned(360.0 * i as f32 / count as f32);
            let mut shapes = vec![filled(vec![petal.clone()], fill, width)];
            if hatched {
                shapes.push(lines(hatch.clone(), width * 0.6));
            }
            turn.shapes(shapes)
        })
        .collect()
}

/// A flower around the origin.
pub fn flower(r: f32, colors: [Color; 3]) -> Vec<Shape> {
    let width = 1.6;
    let mut shapes = petals(10, r, r * 0.3, r * 0.3, colors[0], width, r > 20.0);
    shapes.extend(petals(
        8,
        r * 0.62,
        r * 0.18,
        r * 0.22,
        colors[1],
        width,
        false,
    ));
    shapes.push(Shape::Circle {
        center: point(0.0, 0.0),
        radius: r * 0.27,
        fill: Some(colors[2]),
        stroke: ink(width),
    });
    if r > 14.0 {
        shapes.extend((0..6).map(|k| {
            let (sin, cos) = (k as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
            Shape::Circle {
                center: point(r * 0.16 * cos, r * 0.16 * sin),
                radius: r * 0.035,
                fill: Some(PAPER),
                stroke: None,
            }
        }));
    }
    shapes
}

/// A closed bud from the origin along the x axis, in its green sheath.
pub fn bud(length: f32, fill: Color, width: f32) -> Vec<Shape> {
    let p = |u: f32, v: f32| point(u * length, v * length);
    let petals = closed(
        p(0.0, 0.0),
        &[
            [p(0.2, -0.42), p(0.7, -0.36), p(1.0, 0.0)],
            [p(0.7, 0.36), p(0.2, 0.42), p(0.0, 0.0)],
        ],
    );
    let sheath = closed(
        p(0.0, 0.0),
        &[
            [p(0.1, -0.34), p(0.34, -0.4), p(0.62, -0.3)],
            [p(0.4, -0.14), p(0.3, 0.14), p(0.62, 0.3)],
            [p(0.34, 0.4), p(0.1, 0.34), p(0.0, 0.0)],
        ],
    );
    vec![
        filled(vec![petals], fill, width),
        filled(vec![sheath], super::scene::GREEN, width),
    ]
}

/// The width of [`vine`] with this many leaves. It is 44 high.
pub fn vine_width(leaves: usize) -> f32 {
    20.0 * leaves as f32
}

/// The creeper that is the voice: `leaves` are their lengths. Folded leaves lie close to the stem.
pub fn vine(leaves: &[f32], folded: bool) -> Vec<Shape> {
    let stem_y = |x: f32| 22.0 + 3.2 * (x / 20.0 * std::f32::consts::PI).sin();
    let end = vine_width(leaves.len());
    let mut stem = Figure {
        start: point(2.0, stem_y(2.0)),
        segments: Vec::new(),
        closed: false,
    };
    let mut x = 5.0;
    while x <= end {
        stem.segments.push(Segment::Line(point(x, stem_y(x))));
        x += 3.0;
    }
    let (mut red, mut yellow, mut ribs) = (Vec::new(), Vec::new(), Vec::new());
    for (i, &length) in leaves.iter().enumerate() {
        let x = 20.0 * i as f32 + 7.0;
        let up = if i % 2 == 0 { 1.0 } else { -1.0 };
        let angle: f32 = -up * if folded { 16.0 } else { 58.0 };
        let place = Place::at(x, stem_y(x)).turned(angle).scaled(length);
        let q = |u: f32, v: f32| place.point(point(u, v));
        let w = 0.42;
        let leaf = closed(
            q(0.0, 0.0),
            &[
                [q(0.18, -w), q(0.62, -w * 1.1), q(1.0, 0.0)],
                [q(0.7, w * 0.9), q(0.25, w), q(0.0, 0.0)],
            ],
        );
        if i % 2 == 0 { &mut red } else { &mut yellow }.push(leaf);
        ribs.push(line(q(0.0, 0.0), q(0.72, 0.0)));
    }
    vec![
        lines(vec![stem], 2.0),
        filled(red, MADDER, 1.3),
        filled(yellow, YELLOW, 1.3),
        lines(ribs, 0.8),
    ]
}

/// A bare twig with a bud: nothing came of it. 54 by 28.
pub fn twig() -> Vec<Shape> {
    let stem = Figure {
        start: point(2.0, 18.0),
        segments: vec![Segment::Cubic(
            point(14.0, 10.0),
            point(24.0, 22.0),
            point(38.0, 13.0),
        )],
        closed: false,
    };
    let mut shapes = vec![lines(vec![stem], 2.0)];
    shapes.extend(
        Place::at(37.0, 13.5)
            .turned(-24.0)
            .shapes(bud(14.0, PAPER, 1.3)),
    );
    shapes
}

/// A crossed-out microphone, 24 by 24.
pub fn mic_off() -> Vec<Shape> {
    let stroke = Some(Stroke {
        color: MADDER,
        width: 2.4,
    });
    // The cradle: the lower half of a circle of radius 6.5 around (12, 11), as two quarter curves.
    let k = 6.5 * 0.552_285;
    let cradle = Figure {
        start: point(5.5, 11.0),
        segments: vec![
            Segment::Cubic(
                point(5.5, 11.0 + k),
                point(12.0 - k, 17.5),
                point(12.0, 17.5),
            ),
            Segment::Cubic(
                point(12.0 + k, 17.5),
                point(18.5, 11.0 + k),
                point(18.5, 11.0),
            ),
        ],
        closed: false,
    };
    vec![
        Shape::Box {
            rect: Rect::new(9.0, 3.0, 6.0, 11.0),
            radius: 3.0,
            fill: None,
            stroke,
        },
        Shape::Path {
            figures: vec![
                cradle,
                line(point(12.0, 17.5), point(12.0, 21.0)),
                line(point(4.0, 3.0), point(20.0, 20.0)),
            ],
            fill: None,
            stroke,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::scene::colors;
    use crate::windows::scene::testing::DYES;

    fn points(shapes: &[Shape]) -> Vec<Point> {
        shapes
            .iter()
            .flat_map(|shape| match shape {
                Shape::Path { figures, .. } => figures
                    .iter()
                    .flat_map(|f| {
                        std::iter::once(f.start).chain(f.segments.iter().map(|s| match *s {
                            Segment::Line(p) | Segment::Cubic(_, _, p) => p,
                        }))
                    })
                    .collect(),
                Shape::Circle { center, .. } => vec![*center],
                _ => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn a_creeper_fits_its_box_however_loud() {
        for folded in [false, true] {
            let shapes = vine(&[21.0; 9], folded);
            for p in points(&shapes) {
                assert!((0.0..=vine_width(9) + 14.0).contains(&p.x), "{p:?}");
                assert!((0.0..=44.0).contains(&p.y), "{p:?}");
            }
        }
    }

    #[test]
    fn folded_leaves_lie_closer_to_the_stem() {
        let height = |folded| {
            let ys: Vec<f32> = points(&vine(&[20.0; 3], folded))
                .iter()
                .map(|p| p.y)
                .collect();
            ys.iter().copied().fold(f32::MIN, f32::max)
                - ys.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(height(true) < height(false));
    }

    #[test]
    fn drawings_use_only_the_dyes() {
        let all = [
            flower(19.0, [YELLOW, PAPER, MADDER]),
            vine(&[12.0, 17.0], false),
            twig(),
            mic_off(),
        ];
        for shape in all.iter().flatten() {
            for color in colors(shape) {
                assert!(DYES.contains(&color.alpha(255)), "{color:?}");
            }
        }
    }
}
