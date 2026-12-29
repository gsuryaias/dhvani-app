//! The parrot of `design/next/pill-b.html`, as data: what it does in each state, the tag beside it, and how both
//! move. Plain code with the time passed in, so that it can be tested; [`super`] runs the window.
//!
//! Coordinates: the parrot sits at the left of a box of 52 by 38 points with 14 free points around it, and is
//! drawn on the design's grid of 52 by 44 at 0.82. The tag starts where the box ends and reaches right.

use std::f64::consts::PI;
use std::mem::{Discriminant, discriminant};
use std::time::{Duration, Instant};

use dhvani_core::{Lang, OverlayState, Problem};

use crate::mac::art::{self, Cmd, Place, Pt, Shape};
use crate::mac::art::{COTTON, GREEN, INK, MADDER, MUTED, PAPER, WHITE, YELLOW};
use crate::mac::scene::{Font, Item, Measure, Scene, Weight, font, rect};

/// Room around the box for the shadow.
pub(super) const MARGIN: f64 = 14.0;
pub(super) const BOX_W: f64 = 52.0;
const BOX_H: f64 = 38.0;
/// The parrot's middle, from the left of the box. The window is placed so that it never moves.
pub(super) const CENTRE: f64 = 21.0;
/// The grid the parrot is drawn on, shown this large.
const K: f64 = 0.82;

/// A tag is never narrower than this, nor wider.
const NARROWEST: f64 = 56.0;
const WIDEST: f64 = 270.0;
/// The tag's top, bottom, middle and end radius, from the top of the box.
const TOP: f64 = 4.0;
const BOTTOM: f64 = 28.0;
const MID: f64 = 16.0;
const RADIUS: f64 = 12.0;
/// Where a line of text is centred: the design's `dominant-baseline="central"`.
const TEXT_MID: f64 = 16.5;

const GROWS: f64 = 0.160;
const CLOSES: f64 = 0.120;
/// How long hands-free says which key finishes it.
const HINT: f64 = 3.0;
const HOP: f64 = 0.26;
const HOP_HEIGHT: f64 = 4.0;
const BLOOMING: f64 = 0.28;
/// With Reduce Motion, how long the song stroke stays after the last loud level, so that it does not flicker.
const HELD: Duration = Duration::from_millis(400);
/// One round of the three writing seeds.
const SEEDS_ROUND: f64 = 0.9;
/// The beak opens between these two levels of the meter. A quiet room stays below the first.
const SILENT: f64 = 0.25;
const LOUD: f64 = 0.80;

/// How the pill has to look, from the user's accessibility settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Manner {
    /// Reduce Motion: beak, body and hop stay still, the tag comes at once and the seeds do not move.
    pub still: bool,
    /// Increase Contrast: the rim in ink and wider, the tag's line wider.
    pub contrast: bool,
}

/// How far the voice has opened the beak, moved a step each frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Voice {
    /// 0 shut, 1 wide open.
    pub open: f64,
    /// The first and the second song stroke.
    pub one: bool,
    pub two: bool,
}

impl Voice {
    /// With Reduce Motion the beak stays shut, and one stroke says that it hears.
    pub(super) fn held(loud: bool) -> Voice {
        Voice {
            open: 0.0,
            one: loud,
            two: false,
        }
    }

    /// How far a level of the meter opens the beak.
    pub(super) fn wanted(level: f32) -> f64 {
        ((f64::from(level) - SILENT) / (LOUD - SILENT)).clamp(0.0, 1.0)
    }

    /// One frame on, fast on the way open and slower on the way shut. True while it has not arrived.
    pub(super) fn follow(&mut self, wanted: f64) -> bool {
        let rate = if wanted > self.open { 0.6 } else { 0.35 };
        self.open += (wanted - self.open) * rate;
        if (wanted - self.open).abs() < 0.02 {
            self.open = wanted;
        }
        // Each goes off a little below where it came on, so that it does not flicker.
        self.one = self.open > if self.one { 0.25 } else { 0.3 };
        self.two = self.open > if self.two { 0.60 } else { 0.65 };
        self.open != wanted
    }
}

/// The level of the meter in the states that follow the voice.
pub(super) fn level_of(state: &OverlayState) -> Option<f32> {
    match state {
        OverlayState::Listening { level, .. }
        | OverlayState::HandsFree { level, .. }
        | OverlayState::EndingSoon { level, .. } => Some(*level),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Eye {
    #[default]
    Open,
    Happy,
    Asleep,
}

/// What the parrot does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Bird {
    /// The beak, and with it the stretch of the body.
    pub open: f64,
    pub eye: Eye,
    /// Not live yet: ink and cream only.
    pub plain: bool,
    /// Degrees, clockwise.
    pub tilt: f64,
    /// Turns its back.
    pub away: bool,
    /// Points above where it sits.
    pub lift: f64,
    /// Song strokes, 0 to 2.
    pub strokes: u8,
}

/// What a tag holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Inside {
    Words(String),
    /// Words behind a crossed-out microphone.
    Silent(String),
    /// A short creeper: still listening.
    Creeper,
    /// The time left.
    Time(String),
    /// Three seeds: writing.
    Seeds,
    /// The flower of "written", and the letters of the languages heard.
    Flower(String),
    /// "Press ⌘ V to paste".
    Press,
    Download {
        name: String,
        percent: u8,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Tag {
    /// A madder outline: the microphone is open.
    pub warm: bool,
    pub inside: Inside,
}

/// A tag as it was last drawn, which is where the next one starts from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub width: f64,
    pub warm: bool,
}

/// When things happened, as far as the picture depends on it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Moment {
    /// Since this kind of state began.
    pub since: Duration,
    /// Since the tag last changed.
    pub since_change: Duration,
    /// The tag it changed from. None: it did not change.
    pub from: Option<Drawn>,
    pub voice: Voice,
}

pub(super) struct Frame {
    pub scene: Scene,
    pub tag: Option<Drawn>,
    /// Something moves with time alone, so another frame is wanted.
    pub moving: bool,
}

/// Whether hands-free still names its key.
pub(super) fn hinting(since: Duration) -> bool {
    since.as_secs_f64() < HINT
}

/// How long until the picture changes by itself, when nothing is moving.
pub(super) fn next_change(state: &OverlayState, since: Duration) -> Option<Duration> {
    match state {
        OverlayState::HandsFree { .. } if hinting(since) => {
            Some(Duration::from_secs_f64(HINT).saturating_sub(since))
        }
        _ => None,
    }
}

fn clock(left: Duration) -> String {
    let seconds = left.as_secs_f64().ceil() as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// "తె", "हि", "En"; for the others the first two letters of the code.
pub(super) fn letters(lang: Lang) -> String {
    let code = lang.code();
    match code.split(['-', '_']).next().unwrap_or(code) {
        "te" => "తె".to_owned(),
        "hi" => "हि".to_owned(),
        primary => {
            let mut chars = primary.chars().take(2);
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

pub(super) fn tag(state: &OverlayState, since: Duration) -> Option<Tag> {
    let say = |text: &str| Inside::Words(text.to_owned());
    let unheard = |text: &str| Inside::Silent(text.to_owned());
    let inside = match state {
        OverlayState::Hidden | OverlayState::Starting | OverlayState::Listening { .. } => {
            return None;
        }
        OverlayState::HandsFree { keys, .. } => {
            let inside = if hinting(since) {
                say(&format!("{} to finish", keys.label()))
            } else {
                Inside::Creeper
            };
            return Some(Tag { warm: true, inside });
        }
        OverlayState::EndingSoon { left, .. } => {
            return Some(Tag {
                warm: true,
                inside: Inside::Time(clock(*left)),
            });
        }
        OverlayState::Writing { .. } => Inside::Seeds,
        OverlayState::Done { languages } => Inside::Flower(
            languages
                .iter()
                .map(|&l| letters(l))
                .collect::<Vec<_>>()
                .join(" · "),
        ),
        OverlayState::Cancelled => say("Cancelled"),
        OverlayState::NothingHeard => say("No words heard"),
        OverlayState::PressToPaste => Inside::Press,
        OverlayState::EarlierCopyReplaced => say("Earlier copy replaced"),
        OverlayState::Downloading { lang, percent } => Inside::Download {
            name: lang.english_name().to_owned(),
            percent: (*percent).min(100),
        },
        OverlayState::MicDenied => unheard("Open Dhvani to allow it"),
        OverlayState::MicLost => unheard("Microphone lost"),
        OverlayState::Problem(problem) => match problem {
            Problem::NoMicrophone | Problem::MicFailed => unheard(&problem.sentence()),
            Problem::Engine | Problem::LanguageMissing(_) | Problem::Insert => {
                say(&problem.sentence())
            }
        },
    };
    Some(Tag {
        warm: false,
        inside,
    })
}

/// What the parrot does in this state.
pub(super) fn bird(state: &OverlayState, moment: &Moment, manner: Manner) -> Bird {
    let since = moment.since.as_secs_f64();
    let bird = Bird::default();
    let asleep = Bird {
        eye: Eye::Asleep,
        ..bird
    };
    let puzzled = Bird {
        tilt: -10.0,
        ..bird
    };
    match state {
        OverlayState::Starting => Bird {
            plain: true,
            ..asleep
        },
        OverlayState::Listening { .. }
        | OverlayState::HandsFree { .. }
        | OverlayState::EndingSoon { .. } => {
            let strokes = u8::from(moment.voice.one) + u8::from(moment.voice.two);
            // Beside a tag the second stroke would run into its pointer.
            let most = if manner.still || tag(state, moment.since).is_some() {
                1
            } else {
                2
            };
            Bird {
                open: if manner.still { 0.0 } else { moment.voice.open },
                strokes: strokes.min(most),
                ..bird
            }
        }
        OverlayState::Writing { .. } => Bird {
            eye: Eye::Happy,
            tilt: -8.0,
            ..bird
        },
        OverlayState::Done { .. } => Bird {
            eye: Eye::Happy,
            open: 0.8,
            lift: if manner.still || since >= HOP {
                0.0
            } else {
                HOP_HEIGHT * (PI * since / HOP).sin()
            },
            ..bird
        },
        OverlayState::Cancelled => Bird {
            away: true,
            ..asleep
        },
        OverlayState::PressToPaste => Bird { open: 0.4, ..bird },
        OverlayState::Hidden
        | OverlayState::EarlierCopyReplaced
        | OverlayState::Downloading { .. } => bird,
        OverlayState::MicDenied
        | OverlayState::MicLost
        | OverlayState::Problem(Problem::NoMicrophone | Problem::MicFailed) => asleep,
        OverlayState::NothingHeard
        | OverlayState::Problem(Problem::Engine | Problem::LanguageMissing(_) | Problem::Insert) => {
            puzzled
        }
    }
}

// --- the drawing ------------------------------------------------------------------------------------------

fn draw(cmds: Vec<Cmd>, fill: Option<u32>, stroke: Option<(u32, f64)>) -> Shape {
    Shape { cmds, fill, stroke }
}

fn inked(d: &str, fill: Option<u32>, width: f64) -> Shape {
    draw(art::path(d), fill, Some((INK, width)))
}

fn dot(cx: f64, cy: f64, r: f64, fill: u32, width: f64) -> Shape {
    let stroke = (width > 0.0).then_some((INK, width));
    draw(art::circle(cx, cy, r), Some(fill), stroke)
}

/// Turned by `degrees`, clockwise on the screen, about `(cx, cy)`.
fn turned(shapes: Vec<Shape>, degrees: f64, cx: f64, cy: f64) -> Vec<Shape> {
    Place::at(cx, cy, degrees).all(Place::scaled(-cx, -cy, 1.0, 1.0).all(shapes))
}

const BODY: &str = "M18.5 10C21 3.5 30 1.5 35.5 5.5C40.5 9.5 40 17 36 21.5C36.5 28.5 31.5 34 24 34.5C16 35 11.5 \
                    29.5 12.5 23.5C13.5 18.5 17 15 18.5 10Z";
const TAIL1: &str = "M16 27C10 30.5 5 36 2.5 42C9 41 15 37.5 19.5 32.5Z";
const TAIL2: &str = "M19 31C16 35 14 39 13 43C18 41 22 37 24.5 33Z";
const TWIG: &str = "M5 36C17 34 33 37.5 48 34";
const UP: &str = "M34.5 7C42.5 5.5 48 10.5 46 19C44 16.2 41 15.4 36.6 16.2C37.8 13 37 9.6 34.5 7Z";
const LOW: &str = "M36.8 16C39.6 15.6 42.2 16.2 43.4 17.4C42 20.8 39 21.4 36 20Z";
const WING: &str =
    "M15 23.5C20 19.5 28 21 30 26C26.5 31 20 32.5 13.5 31.5C14.8 29 15.2 26.5 15 23.5Z";
const WING_STROKES: &str = "M19 27C22 26.5 24 27 26 28M17 29.5C19.5 29.5 21 30 22 30.5";
const COLLAR: &str = "M18.8 18.5C24 22.5 31.5 23 36.8 20";
const LEGS: &str = "M22.5 34.6V36.8M27.5 34.4V36.6";
const ARCS: [&str; 2] = [
    "M49.5 8C52 10 52.5 13 51.5 15.5",
    "M52.5 3.5C57 7.5 57.5 15 54.5 20",
];

/// The parrot on its twig, cut out like a sticker, in the points of the window.
fn parrot(bird: Bird, manner: Manner) -> Vec<Shape> {
    let o = bird.open;
    let jaw = |shapes| turned(shapes, o * 36.0, 36.5, 16.5);
    let stretch = |shapes| turned(shapes, -o * 9.0, 25.0, 35.0);
    // The same outline under everything, wider: first the thin rim, then the cream edge.
    let halo = |colour: u32, width: f64| {
        let edge = |d: &str| draw(art::path(d), Some(colour), Some((colour, width)));
        let mut back = vec![edge(BODY), edge(UP)];
        back.extend(jaw(vec![edge(LOW)]));
        let mut shapes = stretch(back);
        shapes.extend([edge(TAIL1), edge(TAIL2)]);
        shapes.push(draw(art::path(TWIG), None, Some((colour, width + 1.6))));
        shapes
    };
    let (rim, rim_width) = if manner.contrast {
        // One point more of it shows.
        (INK, 6.4 + 2.0 / K)
    } else {
        (MUTED, 6.4)
    };
    let colour = |c: u32| if bird.plain { PAPER } else { c };

    let mut s = halo(rim, rim_width);
    s.extend(halo(PAPER, 5.0));
    s.push(inked(TAIL1, Some(colour(YELLOW)), 1.3));
    s.push(inked(TAIL2, Some(colour(GREEN)), 1.3));
    s.push(inked(TWIG, None, 2.3));
    // The leaf at the end of the twig, with its vein.
    let (len, wide) = (10.0, 3.4);
    let leaf = vec![
        Cmd::Move(Pt(0.0, 0.0)),
        Cmd::Curve(
            Pt(-wide, -len * 0.3),
            Pt(-wide * 0.85, -len * 0.72),
            Pt(0.0, -len),
        ),
        Cmd::Curve(
            Pt(wide * 0.85, -len * 0.72),
            Pt(wide, -len * 0.3),
            Pt(0.0, 0.0),
        ),
        Cmd::Close,
    ];
    let vein = vec![
        Cmd::Move(Pt(0.0, -len * 0.18)),
        Cmd::Line(Pt(0.0, -len * 0.6)),
    ];
    s.extend(Place::at(44.5, 34.6, 52.0).all(vec![
        draw(leaf, Some(colour(GREEN)), Some((INK, 1.0))),
        draw(vein, None, Some((INK, 0.7))),
    ]));

    let mut b = vec![
        inked(BODY, Some(colour(GREEN)), 1.5),
        inked(WING, Some(colour(YELLOW)), 1.1),
        inked(WING_STROKES, None, 0.9),
    ];
    let collar = if bird.plain {
        (INK, 1.2)
    } else {
        (MADDER, 2.6)
    };
    b.push(draw(art::path(COLLAR), None, Some(collar)));
    if o > 0.15 {
        let (sin, cos) = (o * 36.0 + 12.0).to_radians().sin_cos();
        let mouth = vec![
            Cmd::Move(Pt(36.4, 16.0)),
            Cmd::Line(Pt(43.0, 17.2)),
            Cmd::Line(Pt(36.5 + 6.4 * cos, 16.5 + 6.4 * sin)),
            Cmd::Close,
        ];
        b.push(draw(mouth, Some(INK), None));
    }
    b.extend(jaw(vec![inked(LOW, Some(colour(MADDER)), 1.2)]));
    b.push(inked(UP, Some(colour(MADDER)), 1.3));
    match bird.eye {
        Eye::Happy => b.push(inked("M26.8 12C28.5 8.6 32 8.6 33.7 12", None, 1.9)),
        Eye::Asleep => b.push(inked("M26.8 10.5C28.5 13.6 32 13.6 33.7 10.5", None, 1.9)),
        Eye::Open => b.extend([
            dot(30.0, 11.0, 4.6, PAPER, 1.2),
            dot(30.9, 11.0, 2.6, INK, 0.0),
            dot(31.8, 9.9, 0.95, WHITE, 0.0),
        ]),
    }
    s.extend(stretch(b));
    s.push(inked(LEGS, None, 1.7));

    if bird.tilt != 0.0 {
        s = turned(s, bird.tilt, 25.0, 35.0);
    }
    if bird.away {
        s = Place::scaled(52.0, 0.0, -1.0, 1.0).all(s);
    }
    for d in ARCS.iter().take(usize::from(bird.strokes)) {
        s.push(draw(art::path(d), None, Some((PAPER, 5.0))));
        s.push(draw(art::path(d), None, Some((MADDER, 2.2))));
    }
    Place::scaled(MARGIN, MARGIN - bird.lift, K, K).all(s)
}

/// The tag's outline, `w` wide, with its pointer towards the parrot.
fn tag_shape(w: f64, warm: bool, manner: Manner) -> Shape {
    let (x, t, b, m, r) = (BOX_W, TOP, BOTTOM, MID, RADIUS);
    const H: f64 = 5.4;
    let cmds = vec![
        Cmd::Move(Pt(x + r, t)),
        Cmd::Line(Pt(x + w - r, t)),
        Cmd::Curve(Pt(x + w - H, t), Pt(x + w, t + H), Pt(x + w, m)),
        Cmd::Curve(Pt(x + w, b - H), Pt(x + w - H, b), Pt(x + w - r, b)),
        Cmd::Line(Pt(x + r, b)),
        Cmd::Curve(Pt(x + H, b), Pt(x, b - H), Pt(x, m)),
        Cmd::Line(Pt(x - 5.0, m - 3.0)),
        Cmd::Line(Pt(x + 1.4, m - 5.6)),
        Cmd::Curve(Pt(x + 3.4, t + 2.6), Pt(x + 7.4, t), Pt(x + r, t)),
        Cmd::Close,
    ];
    let (colour, width) = if warm { (MADDER, 2.3) } else { (INK, 1.4) };
    let width: f64 = if manner.contrast {
        f64::max(width, 2.0)
    } else {
        width
    };
    draw(cmds, Some(PAPER), Some((colour, width)))
}

fn round_rect(x: f64, y: f64, w: f64, h: f64, r: f64) -> Vec<Cmd> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = 0.5523 * r;
    vec![
        Cmd::Move(Pt(x + r, y)),
        Cmd::Line(Pt(x + w - r, y)),
        Cmd::Curve(Pt(x + w - r + k, y), Pt(x + w, y + r - k), Pt(x + w, y + r)),
        Cmd::Line(Pt(x + w, y + h - r)),
        Cmd::Curve(
            Pt(x + w, y + h - r + k),
            Pt(x + w - r + k, y + h),
            Pt(x + w - r, y + h),
        ),
        Cmd::Line(Pt(x + r, y + h)),
        Cmd::Curve(Pt(x + r - k, y + h), Pt(x, y + h - r + k), Pt(x, y + h - r)),
        Cmd::Line(Pt(x, y + r)),
        Cmd::Curve(Pt(x, y + r - k), Pt(x + r - k, y), Pt(x + r, y)),
        Cmd::Close,
    ]
}

/// The nine-petalled flower of "written", `scale` times its size.
fn flower(x: f64, y: f64, scale: f64) -> Vec<Shape> {
    let r = 9.0;
    let wide = r * 0.34;
    let petal = vec![
        Cmd::Move(Pt(0.0, 0.0)),
        Cmd::Curve(
            Pt(-wide, -r * 0.3),
            Pt(-wide * 0.85, -r * 0.72),
            Pt(0.0, -r),
        ),
        Cmd::Curve(Pt(wide * 0.85, -r * 0.72), Pt(wide, -r * 0.3), Pt(0.0, 0.0)),
        Cmd::Close,
    ];
    let mut shapes = Vec::new();
    for i in 0..9 {
        let petal = draw(petal.clone(), Some(YELLOW), Some((INK, 1.0)));
        shapes.extend(Place::at(0.0, 0.0, f64::from(i) * 40.0).all(vec![petal]));
    }
    shapes.push(dot(0.0, 0.0, r * 0.42, MADDER, 1.0));
    shapes.push(dot(-r * 0.12, -r * 0.12, r * 0.09, PAPER, 0.0));
    Place::scaled(x, y, scale, scale).all(shapes)
}

fn bloom_scale(since: f64, manner: Manner) -> f64 {
    let half = BLOOMING / 2.0;
    if manner.still || since >= BLOOMING {
        1.0
    } else if since < half {
        0.6 + (1.15 - 0.6) * since / half
    } else {
        1.15 - 0.15 * (since - half) / half
    }
}

/// How far up each of the three seeds is, 0 to 1. At rest the middle one is up, as in the design.
fn seeds(since: f64, manner: Manner) -> [f64; 3] {
    if manner.still {
        return [0.0, 1.0, 0.0];
    }
    let turn = (since % SEEDS_ROUND) / SEEDS_ROUND * 3.0;
    std::array::from_fn(|i| {
        let part = turn - i as f64;
        if (0.0..1.0).contains(&part) {
            (PI * part).sin()
        } else {
            0.0
        }
    })
}

fn words_font() -> Font {
    font(13.0, Weight::Regular)
}

fn letters_font() -> Font {
    font(13.0, Weight::Medium)
}

fn time_font() -> Font {
    Font {
        even_digits: true,
        ..font(13.0, Weight::Semibold)
    }
}

fn key_font() -> Font {
    font(12.0, Weight::Semibold)
}

const KEYS: [&str; 2] = ["⌘", "V"];

fn wide(measure: &dyn Measure, text: &str, font: Font) -> f64 {
    measure.measure(text, font, 1000.0).0
}

fn cap_width(measure: &dyn Measure, key: &str) -> f64 {
    (wide(measure, key, key_font()) + 8.0).max(18.0)
}

fn caps_width(measure: &dyn Measure) -> f64 {
    KEYS.iter().map(|k| cap_width(measure, k)).sum::<f64>() + 3.0 * (KEYS.len() - 1) as f64
}

pub(super) fn tag_width(inside: &Inside, measure: &dyn Measure) -> f64 {
    let text = |t: &str| wide(measure, t, words_font());
    let width = match inside {
        Inside::Words(t) => 12.0 + text(t) + 12.0,
        Inside::Silent(t) => 12.0 + 22.0 + text(t) + 12.0,
        Inside::Creeper | Inside::Seeds => NARROWEST,
        Inside::Flower(l) if l.is_empty() => NARROWEST,
        Inside::Flower(l) => 34.0 + wide(measure, l, letters_font()) + 8.0,
        Inside::Time(t) => 24.0 + wide(measure, t, time_font()),
        Inside::Press => {
            12.0 + text("Press") + 6.0 + caps_width(measure) + 6.0 + text("to paste") + 12.0
        }
        Inside::Download { name, percent } => {
            12.0 + text(name) + 8.0 + 44.0 + 8.0 + text(&format!("{percent}%")) + 12.0
        }
    };
    width.ceil().clamp(NARROWEST, WIDEST)
}

/// The tag's contents. `full`: the tag is at its full width, and words may appear.
struct Contents<'a> {
    measure: &'a dyn Measure,
    out: &'a mut Vec<Item>,
}

impl Contents<'_> {
    /// Text centred on the line, from `x` in the box.
    fn text(&mut self, x: f64, text: &str, font: Font, colour: u32) {
        let (w, h) = self.measure.measure(text, font, 1000.0);
        self.out.push(Item::Text {
            rect: rect(MARGIN + x, MARGIN + TEXT_MID - h / 2.0, w, h),
            text: text.to_owned(),
            font,
            colour,
        });
    }

    fn shapes(&mut self, shapes: Vec<Shape>) {
        self.out.push(Item::Shapes(
            Place::scaled(MARGIN, MARGIN, 1.0, 1.0).all(shapes),
        ));
    }

    fn put(&mut self, inside: &Inside, width: f64, full: bool, since: f64, manner: Manner) {
        let x = BOX_W;
        // The flower is a sign, not words: it blooms while the tag still grows.
        if let Inside::Flower(letters) = inside
            && width >= 34.0
        {
            let at = if letters.is_empty() { 28.0 } else { 17.0 };
            self.shapes(flower(x + at, MID, bloom_scale(since, manner)));
        }
        if !full {
            return;
        }
        match inside {
            Inside::Words(t) => self.text(x + 12.0, t, words_font(), INK),
            Inside::Silent(t) => {
                let microphone =
                    Place::scaled(x + 10.0, 7.0, 0.75, 0.75).all(art::microphone_off());
                self.shapes(microphone);
                self.text(x + 34.0, t, words_font(), INK);
            }
            Inside::Creeper => {
                let d = art::path(
                    "M10 17C13 11 16 11 19 16C22 21 25 21 28 16C31 11 34 11 37 16C40 21 43 21 46 15",
                );
                let creeper = draw(d, None, Some((MADDER, 2.4)));
                self.shapes(Place::scaled(x, 0.0, 1.0, 1.0).all(vec![creeper]));
            }
            Inside::Time(t) => {
                let w = wide(self.measure, t, time_font());
                self.text(x + (width - w) / 2.0, t, time_font(), MADDER);
            }
            Inside::Seeds => {
                let dots = seeds(since, manner)
                    .iter()
                    .zip([19.0, 28.0, 37.0])
                    .map(|(&up, at)| dot(x + at, 17.0 - 3.0 * up, 2.6 + 0.5 * up, YELLOW, 1.0))
                    .collect();
                self.shapes(dots);
            }
            Inside::Flower(letters) => {
                if !letters.is_empty() {
                    self.text(x + 31.0, letters, letters_font(), INK);
                }
            }
            Inside::Press => {
                let before = wide(self.measure, "Press", words_font());
                self.text(x + 12.0, "Press", words_font(), INK);
                let mut at = x + 12.0 + before + 6.0;
                for key in KEYS {
                    let cap = cap_width(self.measure, key);
                    let shape = round_rect(at, MID - 9.0, cap, 18.0, 4.5);
                    self.shapes(vec![draw(shape, Some(COTTON), Some((INK, 1.0)))]);
                    let w = wide(self.measure, key, key_font());
                    let h = self.measure.measure(key, key_font(), 1000.0).1;
                    self.out.push(Item::Text {
                        rect: rect(MARGIN + at + (cap - w) / 2.0, MARGIN + MID - h / 2.0, w, h),
                        text: key.to_owned(),
                        font: key_font(),
                        colour: INK,
                    });
                    at += cap + 3.0;
                }
                self.text(at - 3.0 + 6.0, "to paste", words_font(), INK);
            }
            Inside::Download { name, percent } => {
                let before = wide(self.measure, name, words_font());
                self.text(x + 12.0, name, words_font(), INK);
                let bar = x + 12.0 + before + 8.0;
                let track = round_rect(bar, 13.5, 44.0, 5.0, 2.5);
                let mut shapes = vec![draw(track, Some(COTTON), Some((INK, 0.8)))];
                if *percent > 0 {
                    let filled = 44.0 * f64::from(*percent) / 100.0;
                    let fill = round_rect(bar, 13.5, filled, 5.0, 2.5);
                    shapes.push(draw(fill, Some(MADDER), None));
                }
                self.shapes(shapes);
                self.text(bar + 52.0, &format!("{percent}%"), words_font(), INK);
            }
        }
    }
}

/// The whole picture of this state at this moment. None: there is none.
pub(super) fn frame(
    state: &OverlayState,
    moment: &Moment,
    manner: Manner,
    measure: &dyn Measure,
) -> Option<Frame> {
    if *state == OverlayState::Hidden {
        return None;
    }
    let tag = tag(state, moment.since);
    let to = tag.as_ref().map_or(0.0, |t| tag_width(&t.inside, measure));
    let from = moment.from.map_or(to, |f| f.width);
    let takes = if to >= from { GROWS } else { CLOSES };
    let part = moment.since_change.as_secs_f64() / takes;
    let growing = !manner.still && from != to && part < 1.0;
    let width = if growing {
        from + (to - from) * (1.0 - (1.0 - part).powi(3))
    } else {
        to
    };
    // The window takes the larger size before the tag moves and the smaller one after.
    let room = if growing { from.max(to) } else { to };
    let warm = tag
        .as_ref()
        .map(|t| t.warm)
        .or(moment.from.map(|f| f.warm))
        .unwrap_or(false);

    let mut items = vec![Item::Shadowed(parrot(bird(state, moment, manner), manner))];
    let since = moment.since.as_secs_f64();
    // Narrower than its two round ends, there is nothing to draw.
    if width >= 2.0 * RADIUS {
        let outline =
            Place::scaled(MARGIN, MARGIN, 1.0, 1.0).all(vec![tag_shape(width, warm, manner)]);
        items.push(Item::Shadowed(outline));
        if let Some(tag) = &tag {
            let mut contents = Contents {
                measure,
                out: &mut items,
            };
            contents.put(&tag.inside, width, !growing, since, manner);
        }
    }
    let moving = growing
        || !manner.still
            && match state {
                OverlayState::Writing { .. } => true,
                OverlayState::Done { .. } => since < HOP.max(BLOOMING),
                _ => false,
            };
    Some(Frame {
        scene: Scene {
            width: 2.0 * MARGIN + BOX_W + room.ceil(),
            height: 2.0 * MARGIN + BOX_H,
            items,
            hits: Vec::new(),
        },
        tag: (width > 0.0).then_some(Drawn { width, warm }),
        moving,
    })
}

/// What the pill remembers between frames. The time is passed in.
#[derive(Default)]
pub(super) struct Motion {
    /// What it was last told to show. None: nothing, or it is fading out.
    state: Option<OverlayState>,
    began: Option<Instant>,
    /// What tells one tag from the next: the kind of state, and whether hands-free still names its key.
    key: Option<(Discriminant<OverlayState>, bool)>,
    from: Option<Drawn>,
    changed: Option<Instant>,
    drawn: Option<Drawn>,
    voice: Voice,
    /// With Reduce Motion: the level was loud at the last step, and how long its stroke stays after that.
    loud: bool,
    loud_until: Option<Instant>,
}

pub(super) struct Step {
    pub scene: Scene,
    /// Another frame is wanted soon.
    pub moving: bool,
    /// Or else, when the picture next changes by itself.
    pub wake: Option<Duration>,
}

impl Motion {
    pub(super) fn state(&self) -> Option<&OverlayState> {
        self.state.as_ref()
    }

    /// Takes what is to be shown from now on. True when it is another kind of state than the last.
    pub(super) fn take(&mut self, state: OverlayState, now: Instant) -> bool {
        let new = self.state.as_ref().map(discriminant) != Some(discriminant(&state));
        if new {
            self.began = Some(now);
        }
        self.state = Some(state);
        new
    }

    /// Nothing more is drawn. What is on the screen is remembered until [`Motion::default`].
    pub(super) fn leave(&mut self) {
        self.state = None;
    }

    /// Whether a song stroke is up.
    pub(super) fn held(&self) -> bool {
        self.voice.one
    }

    /// The next frame. None: there is nothing to show.
    pub(super) fn step(
        &mut self,
        now: Instant,
        manner: Manner,
        measure: &dyn Measure,
    ) -> Option<Step> {
        let state = self.state.as_ref()?;
        let since = self
            .began
            .map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        let mut voice_moving = false;
        // With Reduce Motion, when the stroke is to be taken away.
        let mut release = None;
        if let Some(level) = level_of(state) {
            let wanted = Voice::wanted(level);
            if manner.still {
                // Nothing moves: the stroke is there or not, and needs no timer while the voice stays loud.
                if wanted > 0.3 {
                    self.loud = true;
                } else if std::mem::take(&mut self.loud) {
                    self.loud_until = Some(now + HELD);
                }
                let left = self
                    .loud_until
                    .map(|until| until.saturating_duration_since(now))
                    .filter(|left| !self.loud && !left.is_zero());
                self.voice = Voice::held(self.loud || left.is_some());
                release = left;
            } else {
                voice_moving = self.voice.follow(wanted);
            }
        } else {
            self.voice = Voice::default();
            self.loud = false;
            self.loud_until = None;
        }
        let hint = matches!(state, OverlayState::HandsFree { .. }) && hinting(since);
        let key = Some((discriminant(state), hint));
        if key != self.key {
            self.key = key;
            self.from = Some(self.drawn.unwrap_or_default());
            self.changed = Some(now);
        }
        let moment = Moment {
            since,
            since_change: self
                .changed
                .map_or(Duration::ZERO, |at| now.saturating_duration_since(at)),
            from: self.from,
            voice: self.voice,
        };
        let frame = frame(state, &moment, manner, measure)?;
        self.drawn = frame.tag;
        Some(Step {
            scene: frame.scene,
            moving: frame.moving || voice_moving,
            wake: [next_change(state, since), release]
                .into_iter()
                .flatten()
                .min(),
        })
    }
}

#[cfg(test)]
mod tests {
    use dhvani_core::KeySpec;

    use super::*;
    use crate::mac::scene::Ruler;

    fn keys() -> KeySpec {
        "Alt+Shift+Space".parse().expect("a hotkey")
    }

    fn listening(level: f32) -> OverlayState {
        OverlayState::Listening {
            level,
            elapsed: Duration::from_secs(4),
        }
    }

    fn hands(level: f32) -> OverlayState {
        OverlayState::HandsFree {
            level,
            elapsed: Duration::from_secs(42),
            keys: keys(),
        }
    }

    /// Every state but `Hidden`.
    fn all_states() -> Vec<OverlayState> {
        vec![
            OverlayState::Starting,
            listening(0.8),
            hands(0.5),
            OverlayState::EndingSoon {
                level: 0.5,
                left: Duration::from_millis(28_400),
            },
            OverlayState::Writing {
                elapsed: Duration::from_secs(4),
            },
            OverlayState::Done {
                languages: vec![Lang::TELUGU, Lang::ENGLISH],
            },
            OverlayState::Cancelled,
            OverlayState::NothingHeard,
            OverlayState::PressToPaste,
            OverlayState::EarlierCopyReplaced,
            OverlayState::Downloading {
                lang: Lang::HINDI,
                percent: 62,
            },
            OverlayState::MicDenied,
            OverlayState::MicLost,
            OverlayState::Problem(Problem::NoMicrophone),
            OverlayState::Problem(Problem::MicFailed),
            OverlayState::Problem(Problem::Engine),
            OverlayState::Problem(Problem::LanguageMissing(Lang::TELUGU)),
            OverlayState::Problem(Problem::Insert),
        ]
    }

    fn at(seconds: f64) -> Moment {
        Moment {
            since: Duration::from_secs_f64(seconds),
            since_change: Duration::from_secs_f64(seconds),
            from: None,
            voice: Voice::default(),
        }
    }

    fn settled(state: &OverlayState) -> Frame {
        frame(state, &at(1.0), Manner::default(), &Ruler).expect("a picture")
    }

    fn words(state: &OverlayState) -> String {
        settled(state).scene.texts().join(" ")
    }

    fn colours(shapes: &[Shape]) -> Vec<u32> {
        shapes
            .iter()
            .flat_map(|s| s.fill.into_iter().chain(s.stroke.map(|(c, _)| c)))
            .collect()
    }

    fn body(frame: &Frame) -> &Vec<Shape> {
        match frame.scene.items.first() {
            Some(Item::Shadowed(shapes)) => shapes,
            other => panic!("the parrot comes first, not {other:?}"),
        }
    }

    #[test]
    fn every_state_says_its_words() {
        assert!(frame(&OverlayState::Hidden, &at(1.0), Manner::default(), &Ruler).is_none());
        let said: Vec<String> = all_states().iter().map(words).collect();
        assert_eq!(
            said,
            [
                "",
                "",
                "⌥⇧Space to finish",
                "0:29",
                "",
                "తె · En",
                "Cancelled",
                "No words heard",
                "Press ⌘ V to paste",
                "Earlier copy replaced",
                "Hindi 62%",
                "Open Dhvani to allow it",
                "Microphone lost",
                "No microphone found",
                "Microphone not working",
                "Could not write that",
                "Telugu is not downloaded",
                "Could not copy your words",
            ]
        );
    }

    #[test]
    fn every_state_has_its_parrot() {
        let of = |state: &OverlayState| bird(state, &at(1.0), Manner::default());
        let awake = Bird::default();
        let asleep = Bird {
            eye: Eye::Asleep,
            ..awake
        };
        let puzzled = Bird {
            tilt: -10.0,
            ..awake
        };
        let happy = Bird {
            eye: Eye::Happy,
            ..awake
        };
        let expected = [
            Bird {
                plain: true,
                ..asleep
            },
            awake,
            awake,
            awake,
            Bird {
                tilt: -8.0,
                ..happy
            },
            Bird { open: 0.8, ..happy },
            Bird {
                away: true,
                ..asleep
            },
            puzzled,
            Bird { open: 0.4, ..awake },
            awake,
            awake,
            asleep,
            asleep,
            asleep,
            asleep,
            puzzled,
            puzzled,
            puzzled,
        ];
        for (state, expected) in all_states().iter().zip(expected) {
            assert_eq!(of(state), expected, "{state:?}");
        }
    }

    #[test]
    fn the_parrot_is_in_colour_only_once_it_listens() {
        let starting = colours(body(&settled(&OverlayState::Starting)));
        assert!(
            starting.iter().all(|c| [INK, PAPER, MUTED].contains(c)),
            "not live yet is ink and cream"
        );
        let live = colours(body(&settled(&listening(0.0))));
        for colour in [GREEN, YELLOW, MADDER] {
            assert!(live.contains(&colour));
        }
    }

    #[test]
    fn the_beak_follows_the_voice_and_a_quiet_room_leaves_it_still() {
        let open = [0.0, 0.25, 0.8, 1.0].map(Voice::wanted);
        assert_eq!(open, [0.0, 0.0, 1.0, 1.0]);
        let mut voice = Voice::default();
        assert!(!voice.follow(Voice::wanted(0.2)), "nothing moves");
        assert_eq!(voice, Voice::default());
        assert!(voice.follow(1.0));
        assert!((voice.open - 0.6).abs() < 1e-9, "0.6 of the way up");
        voice.follow(1.0);
        assert!((voice.open - 0.84).abs() < 1e-9);
        assert!(voice.follow(0.0));
        assert!(
            (voice.open - 0.84 * 0.65).abs() < 1e-9,
            "0.35 of the way down"
        );
        let mut steps = 0;
        while voice.follow(0.0) {
            steps += 1;
            assert!(steps < 100, "it arrives");
        }
        assert_eq!(voice, Voice::default());
    }

    #[test]
    fn a_song_stroke_goes_off_lower_than_it_came_on() {
        let strokes = |open: f64, before: Voice| {
            let mut voice = Voice { open, ..before };
            voice.follow(open);
            (voice.one, voice.two)
        };
        let none = Voice::default();
        assert_eq!(strokes(0.29, none), (false, false));
        assert_eq!(strokes(0.31, none), (true, false));
        assert_eq!(strokes(0.66, none), (true, true));
        let both = Voice {
            one: true,
            two: true,
            ..none
        };
        assert_eq!(strokes(0.62, both), (true, true));
        assert_eq!(strokes(0.59, both), (true, false));
        assert_eq!(strokes(0.26, both), (true, false));
        assert_eq!(strokes(0.24, both), (false, false));
    }

    #[test]
    fn beside_a_tag_only_the_first_stroke_is_drawn() {
        let loud = Voice {
            open: 1.0,
            one: true,
            two: true,
        };
        let moment = Moment {
            voice: loud,
            ..at(1.0)
        };
        let strokes = |state: &OverlayState| bird(state, &moment, Manner::default()).strokes;
        assert_eq!(strokes(&listening(1.0)), 2);
        assert_eq!(strokes(&hands(1.0)), 1);
        let soon = OverlayState::EndingSoon {
            level: 1.0,
            left: Duration::from_secs(9),
        };
        assert_eq!(strokes(&soon), 1);
    }

    #[test]
    fn hands_free_names_its_key_for_three_seconds() {
        let inside = |seconds: f64| {
            tag(&hands(0.0), Duration::from_secs_f64(seconds)).map(|t| (t.warm, t.inside))
        };
        assert_eq!(
            inside(2.99),
            Some((true, Inside::Words("⌥⇧Space to finish".into())))
        );
        assert_eq!(inside(3.0), Some((true, Inside::Creeper)));
        assert_eq!(
            next_change(&hands(0.0), Duration::from_secs(1)),
            Some(Duration::from_secs(2))
        );
        assert_eq!(next_change(&hands(0.0), Duration::from_secs(3)), None);
        assert_eq!(next_change(&listening(0.0), Duration::ZERO), None);
    }

    #[test]
    fn with_reduce_motion_the_body_stays_and_one_stroke_says_it_hears() {
        let still = Manner {
            still: true,
            ..Manner::default()
        };
        let now = Instant::now();
        let mut motion = Motion::default();
        let mut step = |level: f32, after: u64| {
            motion.take(listening(level), now);
            let step = motion
                .step(now + Duration::from_millis(after), still, &Ruler)
                .expect("a step");
            (body_of(&step.scene), step.moving, step.wake)
        };
        let ms = |ms| Some(Duration::from_millis(ms));
        let (quiet, moving, wake) = step(0.0, 0);
        assert_eq!((moving, wake), (false, None));
        for after in [100, 2000] {
            let (loud, moving, wake) = step(1.0, after);
            assert_eq!(loud.len(), quiet.len() + 2, "one stroke, of two lines");
            assert_eq!(loud[..quiet.len()], quiet[..], "the body has not moved");
            assert_eq!((moving, wake), (false, None), "nothing moves, so no timer");
        }
        let (loud, ..) = step(1.0, 2050);
        let (held, moving, wake) = step(0.0, 2100);
        assert_eq!(held, loud, "held for 400 ms after the voice falls");
        assert_eq!(
            (moving, wake),
            (false, ms(400)),
            "one look when it is to go"
        );
        let (held, _, wake) = step(0.0, 2499);
        assert_eq!((held, wake), (loud, ms(1)));
        let (after, moving, wake) = step(0.0, 2501);
        assert_eq!(after, quiet);
        assert_eq!((moving, wake), (false, None));
        for level in [0.3, 0.6, 1.0] {
            let moment = Moment {
                voice: Voice::held(Voice::wanted(level) > 0.3),
                ..at(1.0)
            };
            assert_eq!(bird(&listening(level), &moment, still).open, 0.0);
        }
        // Reduce Motion switched on while the beak was open shuts it at once, and leaves one stroke.
        let loud = Moment {
            voice: Voice {
                open: 1.0,
                one: true,
                two: true,
            },
            ..at(1.0)
        };
        let now_still = bird(&listening(1.0), &loud, still);
        assert_eq!((now_still.open, now_still.strokes), (0.0, 1));
        // Writing seeds, the hop and the tag stay put.
        let done = OverlayState::Done {
            languages: vec![Lang::HINDI],
        };
        assert_eq!(bird(&done, &at(0.13), still).lift, 0.0);
        assert_eq!(seeds(0.1, still), seeds(0.5, still));
        let start = Moment {
            from: Some(Drawn::default()),
            ..at(0.0)
        };
        let first = frame(&OverlayState::Cancelled, &start, still, &Ruler).expect("a picture");
        assert_eq!(
            first.scene.texts(),
            ["Cancelled"],
            "at once and at full width"
        );
        assert!(!first.moving);
    }

    #[test]
    fn increase_contrast_draws_the_rim_in_ink_and_the_tag_heavier() {
        let strong = Manner {
            contrast: true,
            ..Manner::default()
        };
        // The strokes under everything: the rim of the parrot, and the outline of the tag.
        let drawn = |manner| {
            let state = OverlayState::NothingHeard;
            let frame = frame(&state, &at(1.0), manner, &Ruler).expect("a picture");
            let rim = body(&frame)[0].stroke.expect("a rim");
            let Some(Item::Shadowed(tag)) = frame.scene.items.get(1) else {
                panic!("the tag comes second");
            };
            (rim, tag[0].stroke.expect("an outline"))
        };
        let (rim, outline) = drawn(Manner::default());
        let (strong_rim, strong_outline) = drawn(strong);
        assert_eq!((rim.0, strong_rim.0), (MUTED, INK));
        assert!(
            (strong_rim.1 - rim.1 - 2.0).abs() < 1e-9,
            "a point more shows on each side"
        );
        assert_eq!(outline, (INK, 1.4));
        assert_eq!(strong_outline, (INK, 2.0));
    }

    fn body_of(scene: &Scene) -> Vec<Shape> {
        match scene.items.first() {
            Some(Item::Shadowed(shapes)) => shapes.clone(),
            other => panic!("the parrot comes first, not {other:?}"),
        }
    }

    #[test]
    fn each_language_has_its_own_letters() {
        let of = |code: &str| letters(code.parse().expect("a language"));
        assert_eq!(
            ["te", "hi", "hi-Deva", "en", "ta", "uz-Latin"].map(of),
            ["తె", "हि", "हि", "En", "Ta", "Uz"]
        );
        let done =
            |languages| tag(&OverlayState::Done { languages }, Duration::ZERO).map(|t| t.inside);
        assert_eq!(done(vec![]), Some(Inside::Flower(String::new())));
        assert_eq!(
            done(vec![Lang::HINDI, Lang::ENGLISH]),
            Some(Inside::Flower("हि · En".into()))
        );
    }

    #[test]
    fn words_stay_inside_their_tag() {
        for state in all_states() {
            let frame = settled(&state);
            let Some(drawn) = frame.tag else {
                assert!(frame.scene.texts().is_empty(), "{state:?}");
                continue;
            };
            assert!((NARROWEST..=WIDEST).contains(&drawn.width), "{state:?}");
            let body = rect(MARGIN + BOX_W, MARGIN + TOP, drawn.width, BOTTOM - TOP);
            for item in &frame.scene.items {
                if let Item::Text { rect, text, .. } = item {
                    assert!(body.holds(*rect), "{state:?}: {text} sticks out");
                }
            }
            assert_eq!(frame.scene.width, 80.0 + drawn.width.ceil(), "{state:?}");
            assert_eq!(frame.scene.height, 66.0);
        }
        let long = Inside::Words("word ".repeat(100));
        assert_eq!(tag_width(&long, &Ruler), WIDEST);
        assert_eq!(tag_width(&Inside::Words("a".into()), &Ruler), NARROWEST);
    }

    #[test]
    fn the_tag_grows_and_the_parrot_stays() {
        let state = OverlayState::EarlierCopyReplaced;
        let full = settled(&state).tag.expect("a tag").width;
        let after = |seconds: f64| {
            let moment = Moment {
                since_change: Duration::from_secs_f64(seconds),
                from: Some(Drawn::default()),
                ..at(1.0)
            };
            frame(&state, &moment, Manner::default(), &Ruler).expect("a picture")
        };
        let early = after(0.05);
        let width = early.tag.expect("a tag").width;
        let eased = 1.0 - (1.0 - 0.05 / 0.160_f64).powi(3);
        assert!((width - full * eased).abs() < 1e-9);
        assert!(early.moving);
        assert_eq!(
            early.scene.width,
            80.0 + full.ceil(),
            "the window is wide first"
        );
        assert!(early.scene.texts().is_empty(), "words only at full width");
        let done = after(0.17);
        assert!(!done.moving);
        assert_eq!(done.scene.texts(), ["Earlier copy replaced"]);
        assert_eq!(body(&early), body(&done), "the parrot does not move");

        // Closing: the window stays wide until the tag has gone, and it takes 120 ms.
        let closing = |seconds: f64| {
            let moment = Moment {
                since_change: Duration::from_secs_f64(seconds),
                from: Some(Drawn {
                    width: full,
                    warm: false,
                }),
                ..at(1.0)
            };
            frame(&OverlayState::Starting, &moment, Manner::default(), &Ruler).expect("a picture")
        };
        assert_eq!(closing(0.05).scene.width, 80.0 + full.ceil());
        assert_eq!(
            closing(0.05).scene.items.len(),
            2,
            "the outline still closes"
        );
        assert_eq!(closing(0.13).scene.width, 80.0);
        assert_eq!(closing(0.13).scene.items.len(), 1);
    }

    #[test]
    fn done_hops_once_and_the_flower_grows_then_rests() {
        let done = OverlayState::Done {
            languages: Vec::new(),
        };
        let lift = |t: f64| bird(&done, &at(t), Manner::default()).lift;
        assert_eq!(lift(0.0), 0.0);
        assert!((lift(0.13) - 4.0).abs() < 1e-9);
        assert_eq!(lift(0.27), 0.0);
        let scale = |t: f64| bloom_scale(t, Manner::default());
        assert_eq!((scale(0.0), scale(0.14), scale(0.28)), (0.6, 1.15, 1.0));
        assert!(frame(&done, &at(0.1), Manner::default(), &Ruler).is_some_and(|f| f.moving));
        assert!(frame(&done, &at(0.29), Manner::default(), &Ruler).is_some_and(|f| !f.moving));
    }

    #[test]
    fn the_seeds_take_turns_once_in_nine_tenths_of_a_second() {
        let top = |t: f64| seeds(t, Manner::default()).iter().position(|&up| up > 0.99);
        assert_eq!(
            [0.15, 0.45, 0.75, 1.05].map(top),
            [Some(0), Some(1), Some(2), Some(0)]
        );
        let writing = OverlayState::Writing {
            elapsed: Duration::ZERO,
        };
        assert!(settled(&writing).moving);
    }

    #[test]
    fn a_new_kind_of_state_starts_its_own_time_and_tag() {
        let now = Instant::now();
        let later = |ms: u64| now + Duration::from_millis(ms);
        let mut motion = Motion::default();
        assert!(motion.take(hands(0.0), now));
        let first = motion.step(now, Manner::default(), &Ruler).expect("a step");
        assert!(first.moving, "the tag grows");
        assert_eq!(first.wake, Some(Duration::from_secs(3)));
        assert!(!motion.take(hands(0.1), later(500)), "the same kind");
        let settled = motion
            .step(later(500), Manner::default(), &Ruler)
            .expect("a step");
        assert!(!settled.moving);
        let then = motion
            .step(later(3000), Manner::default(), &Ruler)
            .expect("a step");
        assert!(then.moving, "the tag closes to the creeper");
        assert_eq!(then.wake, None);
        assert!(motion.take(listening(0.0), later(4000)));
        // Long after the first state began, "done" still hops.
        let done = OverlayState::Done {
            languages: Vec::new(),
        };
        assert!(motion.take(done, later(9000)));
        motion.step(later(9000), Manner::default(), &Ruler);
        // The tag is out after 160 ms; only the hop is still under way.
        let hop = motion
            .step(later(9200), Manner::default(), &Ruler)
            .expect("a step");
        assert!(hop.moving);
        motion.leave();
        assert!(motion.state().is_none());
        assert!(
            motion
                .step(later(4100), Manner::default(), &Ruler)
                .is_none()
        );
    }
}
