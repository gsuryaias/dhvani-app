//! What the pill says and how it is laid out, after design/screens/2-pill-states.png. No Windows calls.

use std::time::Duration;

use dhvani_core::{KeyStyle, Lang, OverlayState};

use super::kalam;
use super::scene::{
    Align, COTTON, Font, INK, MADDER, MUTED, Measure, PAPER, Place, Rect, SHADOW, Shape, Stroke,
    YELLOW, regular, semibold,
};

/// Room around the pill for its shadow.
pub const MARGIN: f32 = 24.0;
/// The distance between the pill and the bottom of the work area.
pub const BOTTOM_GAP: f32 = 24.0;
/// While the user speaks and the text is written.
const VOICE_HEIGHT: f32 = 68.0;
const MESSAGE_HEIGHT: f32 = 56.0;
const TEXT: f32 = 18.0;
/// Leaf lengths at rest, and always with "reduce motion" on.
const STILL: [f32; 9] = [12.0, 17.0, 20.0, 13.0, 20.0, 16.0, 12.0, 19.0, 11.0];

/// The loudness of the last moments, newest last, one per leaf.
#[derive(Clone, Copy, Default)]
pub struct Levels([f32; 9]);

impl Levels {
    pub fn push(&mut self, level: f32) {
        self.0.rotate_left(1);
        // NaN counts as silence.
        self.0[8] = if level > 0.0 { level.min(1.0) } else { 0.0 };
    }

    pub fn clear(&mut self) {
        *self = Levels::default();
    }

    /// Leaf lengths for the newest `count` levels.
    fn leaves(&self, count: usize, still: bool) -> Vec<f32> {
        (9 - count..9)
            .map(|i| {
                if still {
                    STILL[i]
                } else {
                    8.0 + 13.0 * self.0[i]
                }
            })
            .collect()
    }
}

/// A finished drawing of the pill, shadow and margin included.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: f32,
    pub height: f32,
    pub shapes: Vec<Shape>,
}

enum Item {
    Vine {
        leaves: Vec<f32>,
        folded: bool,
    },
    Flower,
    Twig,
    MicOff,
    Text {
        text: String,
        color: super::scene::Color,
    },
    /// A key to press, as a small key cap.
    Key(&'static str),
    /// A progress bar at this percentage.
    Bar(u8),
}

const KEY_FONT: Font = semibold(15.0);
const BAR_WIDTH: f32 = 90.0;

impl Item {
    fn width(&self, measure: &dyn Measure) -> f32 {
        match self {
            Item::Vine { leaves, .. } => kalam::vine_width(leaves.len()) * 1.2,
            Item::Flower => 40.0,
            Item::Twig => 46.0,
            Item::MicOff => 22.0,
            Item::Text { text, .. } => measure.width(text, regular(TEXT)).ceil(),
            Item::Key(name) => (measure.width(name, KEY_FONT) + 14.0).max(30.0).ceil(),
            Item::Bar(_) => BAR_WIDTH,
        }
    }

    /// The item with its left edge at `x`, centred on the line `middle`.
    fn draw(self, x: f32, width: f32, middle: f32) -> Vec<Shape> {
        match self {
            Item::Vine { leaves, folded } => Place::at(x, middle - 22.0 * 1.2)
                .scaled(1.2)
                .shapes(kalam::vine(&leaves, folded)),
            Item::Flower => {
                Place::at(x + 20.0, middle).shapes(kalam::flower(19.0, [YELLOW, PAPER, MADDER]))
            }
            Item::Twig => {
                let scale = width / 54.0;
                Place::at(x, middle - 14.0 * scale)
                    .scaled(scale)
                    .shapes(kalam::twig())
            }
            Item::MicOff => {
                let scale = width / 24.0;
                Place::at(x, middle - 12.0 * scale)
                    .scaled(scale)
                    .shapes(kalam::mic_off())
            }
            Item::Text { text, color } => vec![Shape::Text {
                // A little wider than measured, so that rounding never wraps or clips the last letter.
                rect: Rect::new(x, middle - 22.0, width + 4.0, 44.0),
                text,
                font: regular(TEXT),
                color,
                align: Align::Left,
                wrap: false,
            }],
            Item::Key(name) => {
                let rect = Rect::new(x, middle - 15.0, width, 30.0);
                vec![
                    Shape::Box {
                        rect,
                        radius: 7.0,
                        fill: Some(COTTON),
                        stroke: Some(Stroke {
                            color: INK,
                            width: 1.5,
                        }),
                    },
                    Shape::Text {
                        rect,
                        text: name.to_owned(),
                        font: KEY_FONT,
                        color: INK,
                        align: Align::Center,
                        wrap: false,
                    },
                ]
            }
            Item::Bar(percent) => {
                let track = Rect::new(x, middle - 3.0, width, 6.0);
                let done = width * f32::from(percent.min(100)) / 100.0;
                let mut shapes = vec![Shape::Box {
                    rect: track,
                    radius: 3.0,
                    fill: Some(COTTON),
                    stroke: None,
                }];
                if done > 0.0 {
                    shapes.push(Shape::Box {
                        rect: Rect::new(x, track.y, done, track.h),
                        radius: 3.0,
                        fill: Some(MADDER),
                        stroke: None,
                    });
                }
                shapes.push(Shape::Box {
                    rect: track,
                    radius: 3.0,
                    fill: None,
                    stroke: Some(Stroke {
                        color: INK,
                        width: 1.0,
                    }),
                });
                shapes
            }
        }
    }
}

/// "0:04".
pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// "Stops in 30 seconds". Rounds up, so it never says 0 while the recording runs.
pub fn stops_in(left: Duration) -> String {
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let unit = if seconds == 1 { "second" } else { "seconds" };
    format!("Stops in {seconds} {unit}")
}

/// "Telugu and English".
pub fn heard(languages: &[Lang]) -> String {
    let mut names: Vec<String> = languages
        .iter()
        .map(|l| l.english_name().to_string())
        .collect();
    let last = names.pop().unwrap_or_default();
    if names.is_empty() {
        last
    } else {
        format!("{} and {last}", names.join(", "))
    }
}

/// The items of the pill for a state, its height and the gap between items.
fn items(state: &OverlayState, levels: &Levels, still: bool) -> Option<(Vec<Item>, f32, f32)> {
    let text = |text: String| Item::Text { text, color: INK };
    let muted = |text: String| Item::Text { text, color: MUTED };
    let message = |items: Vec<Item>| Some((items, MESSAGE_HEIGHT, 12.0));
    let voice = |items: Vec<Item>, gap: f32| Some((items, VOICE_HEIGHT, gap));
    let vine = |count: usize| Item::Vine {
        leaves: levels.leaves(count, still),
        folded: false,
    };
    let folded = || Item::Vine {
        leaves: vec![10.0; 9],
        folded: true,
    };
    match state {
        OverlayState::Hidden => None,
        // Closed leaves and no clock: not listening yet.
        OverlayState::Starting => voice(vec![folded()], 20.0),
        OverlayState::Listening { elapsed, .. } => {
            voice(vec![vine(9), text(clock(*elapsed))], 20.0)
        }
        OverlayState::Writing { elapsed } => voice(vec![folded(), muted(clock(*elapsed))], 20.0),
        OverlayState::Done { languages } => {
            let mut items = vec![Item::Flower];
            if !languages.is_empty() {
                items.push(text(heard(languages)));
            }
            voice(items, 14.0)
        }
        OverlayState::HandsFree { elapsed, keys, .. } => message(vec![
            vine(3),
            text(clock(*elapsed)),
            muted(format!("{} to finish", keys.label_for(KeyStyle::Windows))),
        ]),
        OverlayState::EndingSoon { left, .. } => message(vec![vine(3), text(stops_in(*left))]),
        OverlayState::Cancelled => message(vec![Item::Twig, text("Cancelled".into())]),
        OverlayState::NothingHeard => message(vec![Item::Twig, text("No words heard".into())]),
        OverlayState::EarlierCopyReplaced => {
            message(vec![Item::Twig, text("Earlier copy replaced".into())])
        }
        OverlayState::PressToPaste => message(vec![
            text("Press".into()),
            Item::Key("Ctrl"),
            Item::Key("V"),
            text("to paste".into()),
        ]),
        OverlayState::Downloading { lang, percent } => message(vec![
            text(lang.english_name().to_string()),
            Item::Bar(*percent),
            text(format!("{}%", (*percent).min(100))),
        ]),
        OverlayState::MicDenied => message(vec![Item::MicOff, text("Open the Dhvani menu".into())]),
        OverlayState::MicLost => message(vec![Item::MicOff, text("Microphone lost".into())]),
        OverlayState::Problem(problem) => message(vec![Item::Twig, text(problem.sentence())]),
    }
}

/// The pill's body: a soft shadow, cotton paper, an ink outline and a thin madder line inside it.
fn body(rect: Rect, radius: f32) -> Vec<Shape> {
    // Rings of falling darkness stand in for a blur.
    let mut shapes: Vec<Shape> = (1..=8)
        .map(|ring| {
            let spread = 2.0 * ring as f32;
            let mut shadow = rect.inset(8.0 - spread);
            shadow.y += 8.0;
            Shape::Box {
                rect: shadow,
                radius: radius + spread - 8.0,
                fill: Some(SHADOW.alpha(9)),
                stroke: None,
            }
        })
        .collect();
    shapes.push(Shape::Box {
        rect: rect.inset(1.0),
        radius: radius - 1.0,
        fill: Some(PAPER),
        stroke: Some(Stroke {
            color: INK,
            width: 2.0,
        }),
    });
    shapes.push(Shape::Box {
        rect: rect.inset(5.5),
        radius: radius - 5.5,
        fill: None,
        stroke: Some(Stroke {
            color: MADDER,
            width: 1.0,
        }),
    });
    shapes
}

/// The picture for `state`, or None when nothing is shown.
pub fn picture(
    state: &OverlayState,
    levels: &Levels,
    still: bool,
    measure: &dyn Measure,
) -> Option<Picture> {
    let (items, height, gap) = items(state, levels, still)?;
    let padding = if height == VOICE_HEIGHT { 30.0 } else { 26.0 };
    let widths: Vec<f32> = items.iter().map(|item| item.width(measure)).collect();
    // Keys that are pressed together sit closer.
    let gaps: Vec<f32> = items
        .windows(2)
        .map(|pair| match pair {
            [Item::Key(_), Item::Key(_)] => 5.0,
            _ => gap,
        })
        .chain([0.0])
        .collect();
    let width = padding * 2.0 + widths.iter().sum::<f32>() + gaps.iter().sum::<f32>();
    let rect = Rect::new(MARGIN, MARGIN, width, height);
    let radius = if height == VOICE_HEIGHT { 20.0 } else { 16.0 };
    let mut shapes = body(rect, radius);
    let mut x = MARGIN + padding;
    for ((item, item_width), gap) in items.into_iter().zip(widths).zip(gaps) {
        shapes.extend(item.draw(x, item_width, MARGIN + height / 2.0));
        x += item_width + gap;
    }
    Some(Picture {
        width: width + 2.0 * MARGIN,
        height: height + 2.0 * MARGIN,
        shapes,
    })
}

/// Where the window goes, in physical pixels: centred near the bottom of the work area. `size` is the window's,
/// with its margin, and `scale` the screen's (1.5 for 150 %).
pub fn position(work: (i32, i32, i32, i32), size: (i32, i32), scale: f32) -> (i32, i32) {
    let (left, top, right, bottom) = work;
    let below = ((BOTTOM_GAP - MARGIN) * scale).round() as i32;
    let x = left + (right - left - size.0) / 2;
    let y = (bottom - below - size.1).max(top);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::scene::colors;
    use crate::windows::scene::testing::{DYES, Estimate, svg, texts};
    use dhvani_core::{Button, KeySpec, Problem};

    fn loud() -> Levels {
        let mut levels = Levels::default();
        for i in 0..9 {
            levels.push(0.2 + 0.09 * i as f32);
        }
        levels
    }

    fn every_state() -> Vec<OverlayState> {
        let second = Duration::from_secs(4);
        vec![
            OverlayState::Starting,
            OverlayState::Listening {
                level: 0.5,
                elapsed: second,
            },
            OverlayState::Writing { elapsed: second },
            OverlayState::Done {
                languages: vec![Lang::TELUGU, Lang::ENGLISH],
            },
            OverlayState::HandsFree {
                level: 0.5,
                elapsed: Duration::from_secs(42),
                keys: "Ctrl+Alt+Space".parse().unwrap(),
            },
            OverlayState::EndingSoon {
                level: 0.5,
                left: Duration::from_secs(30),
            },
            OverlayState::PressToPaste,
            OverlayState::NothingHeard,
            OverlayState::Cancelled,
            OverlayState::Downloading {
                lang: Lang::HINDI,
                percent: 62,
            },
            OverlayState::MicDenied,
            OverlayState::MicLost,
            OverlayState::EarlierCopyReplaced,
            OverlayState::Problem(Problem::NoMicrophone),
        ]
    }

    fn draw(state: &OverlayState) -> Picture {
        picture(state, &loud(), false, &Estimate).unwrap()
    }

    fn words(state: &OverlayState) -> Vec<String> {
        texts(&draw(state).shapes)
            .iter()
            .map(|&s| s.to_owned())
            .collect()
    }

    #[test]
    fn the_pill_says_what_the_design_says() {
        let all: Vec<String> = every_state()
            .iter()
            .map(|state| words(state).join(" "))
            .collect();
        assert_eq!(
            all,
            [
                "",
                "0:04",
                "0:04",
                "Telugu and English",
                "0:42 Ctrl+Alt+Space to finish",
                "Stops in 30 seconds",
                "Press Ctrl V to paste",
                "No words heard",
                "Cancelled",
                "Hindi 62%",
                "Open the Dhvani menu",
                "Microphone lost",
                "Earlier copy replaced",
                "No microphone found",
            ]
        );
        assert!(picture(&OverlayState::Hidden, &loud(), false, &Estimate).is_none());
    }

    #[test]
    fn a_single_button_is_named_for_windows() {
        let state = OverlayState::HandsFree {
            level: 0.0,
            elapsed: Duration::ZERO,
            keys: KeySpec::Button(Button::RightOption),
        };
        assert_eq!(words(&state)[1], "Right Alt to finish");
    }

    #[test]
    fn everything_stays_inside_the_window_and_uses_the_dyes() {
        for state in every_state() {
            let picture = draw(&state);
            for shape in &picture.shapes {
                for color in colors(shape) {
                    assert!(DYES.contains(&color.alpha(255)), "{state:?}: {color:?}");
                }
                let rect = match shape {
                    Shape::Box { rect, .. } | Shape::Text { rect, .. } => *rect,
                    _ => continue,
                };
                assert!(
                    rect.x >= 0.0 && rect.x + rect.w <= picture.width,
                    "{state:?}: {rect:?} in {}",
                    picture.width
                );
                assert!(
                    rect.y >= 0.0 && rect.y + rect.h <= picture.height,
                    "{state:?}: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn a_longer_message_makes_a_wider_pill() {
        let short = draw(&OverlayState::Cancelled).width;
        let long = draw(&OverlayState::EarlierCopyReplaced).width;
        assert!(long > short);
    }

    #[test]
    fn leaves_move_with_the_voice_unless_motion_is_reduced() {
        let listening = OverlayState::Listening {
            level: 0.5,
            elapsed: Duration::ZERO,
        };
        let quiet = Levels::default();
        let draw = |levels: &Levels, still| picture(&listening, levels, still, &Estimate).unwrap();
        assert_ne!(draw(&quiet, false).shapes, draw(&loud(), false).shapes);
        assert_eq!(draw(&quiet, true).shapes, draw(&loud(), true).shapes);
    }

    #[test]
    fn levels_keep_the_newest_and_ignore_nonsense() {
        let mut levels = Levels::default();
        levels.push(5.0);
        levels.push(f32::NAN);
        levels.push(-1.0);
        assert_eq!(levels.leaves(3, false), [21.0, 8.0, 8.0]);
        levels.clear();
        assert_eq!(levels.leaves(3, false), [8.0; 3]);
    }

    #[test]
    fn times_and_languages_read_well() {
        assert_eq!(clock(Duration::from_millis(4_900)), "0:04");
        assert_eq!(clock(Duration::from_secs(299)), "4:59");
        assert_eq!(
            stops_in(Duration::from_millis(29_001)),
            "Stops in 30 seconds"
        );
        assert_eq!(stops_in(Duration::from_secs(1)), "Stops in 1 second");
        assert_eq!(heard(&[Lang::HINDI]), "Hindi");
        assert_eq!(
            heard(&[Lang::ENGLISH, Lang::TELUGU, Lang::HINDI]),
            "English, Telugu and Hindi"
        );
    }

    #[test]
    fn the_pill_sits_centred_at_the_bottom_of_the_work_area() {
        // A second screen to the left, at 150 %, with the taskbar taken off.
        let (x, y) = position((-2560, 0, 0, 1390), (600, 174), 1.5);
        assert_eq!((x, y), (-1580, 1216));
        // A work area smaller than the pill still keeps its top on screen.
        assert_eq!(position((0, 0, 100, 50), (300, 116), 1.0).1, 0);
    }

    /// Writes every state as an SVG, to compare with the design by eye:
    /// `DHVANI_PICTURES=<folder> cargo test -p dhvani-platform -- --ignored pictures`
    #[test]
    #[ignore = "writes files for a person to look at"]
    fn pictures() {
        let folder = std::env::var("DHVANI_PICTURES").unwrap();
        let mut y = 0.0;
        let mut all = Vec::new();
        let mut width: f32 = 0.0;
        for state in every_state() {
            let picture = draw(&state);
            all.extend(Place::at(0.0, y).shapes(picture.shapes));
            width = width.max(picture.width);
            y += picture.height - MARGIN;
        }
        let svg = svg(width, y + MARGIN, &all);
        std::fs::write(format!("{folder}/pill.svg"), svg).unwrap();
    }
}
