//! The pill near the bottom of the screen: a parrot on a twig, as in design/next/pill-b.png, and beside it a
//! small tag when there is something to say. A panel that never takes the focus, ignores the mouse, and shows
//! on every space and over full-screen apps.
//!
//! [`parrot`] says what to draw at a moment; this shows it, and runs a timer only while something moves.

mod parrot;

use std::cell::RefCell;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use block2::RcBlock;
use dhvani_core::{Lang, Overlay, OverlayState};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityPostNotificationWithUserInfo, NSAccessibilityPriorityKey, NSApplication,
    NSBackingStoreType, NSColor, NSImage, NSImageView, NSPanel, NSScreen, NSStatusWindowLevel,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSDictionary, NSNumber, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString,
    NSTimer,
};

use self::parrot::{CENTRE, MARGIN, Manner, Moment, Motion, Voice};
use super::art::{self, COTTON, PAPER, Place};
use super::draw::{self, Canvas, Picture, SystemType};
use super::scene::{Item, Rect, Scene, rect};

/// How far the parrot stands above the bottom of the screen's usable area.
const ABOVE_BOTTOM: f64 = 24.0;
/// Thirty frames a second, at most.
const FRAME: Duration = Duration::from_millis(33);
const FADE_IN: Duration = Duration::from_millis(80);
const FADE_OUT: Duration = Duration::from_millis(150);

/// "Telugu", "Telugu and English", "Telugu, Hindi and English".
fn names(languages: &[Lang]) -> String {
    let names: Vec<&str> = languages.iter().map(|l| l.english_name()).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What VoiceOver is told when this state begins. Nothing while the microphone is open, which would pick it
/// up, and nothing for the states that only pass by.
fn announcement(state: &OverlayState) -> Option<String> {
    Some(match state {
        OverlayState::Hidden
        | OverlayState::Starting
        | OverlayState::Listening { .. }
        | OverlayState::HandsFree { .. }
        | OverlayState::EndingSoon { .. }
        | OverlayState::Writing { .. } => return None,
        OverlayState::Done { languages } if languages.is_empty() => "Written".to_owned(),
        OverlayState::Done { languages } => names(languages),
        OverlayState::Cancelled => "Cancelled".to_owned(),
        OverlayState::NothingHeard => "No words heard".to_owned(),
        OverlayState::PressToPaste => "Press Command V to paste".to_owned(),
        OverlayState::EarlierCopyReplaced => "Earlier copy replaced".to_owned(),
        OverlayState::Downloading { lang, percent } => {
            format!("{} {percent} percent", lang.english_name())
        }
        OverlayState::MicDenied => "Open Dhvani to allow it".to_owned(),
        OverlayState::MicLost => "Microphone lost".to_owned(),
        OverlayState::Problem(problem) => problem.sentence(),
    })
}

/// How a picture of the pill is to be taken.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// How long this state has been on show.
    pub since: Duration,
    pub still: bool,
    pub contrast: bool,
    /// What lies behind it, or nothing.
    pub ground: Option<u32>,
}

impl Default for Look {
    /// Settled: the tag out, the hop and the flower done, the middle seed up. On the design's cotton.
    fn default() -> Look {
        Look {
            since: Duration::from_millis(450),
            still: false,
            contrast: false,
            ground: Some(COTTON),
        }
    }
}

/// The picture of a state once it has stopped moving. None: a hidden pill has none.
fn settled(state: &OverlayState, look: Look, measure: &dyn super::scene::Measure) -> Option<Scene> {
    let mut voice = Voice::default();
    if let Some(level) = parrot::level_of(state) {
        let wanted = Voice::wanted(level);
        if look.still {
            voice = Voice::held(wanted > 0.3);
        } else {
            while voice.follow(wanted) {}
        }
    }
    let moment = Moment {
        since: look.since,
        since_change: look.since,
        from: None,
        voice,
    };
    let manner = Manner {
        still: look.still,
        contrast: look.contrast,
    };
    parrot::frame(state, &moment, manner, measure).map(|frame| frame.scene)
}

/// Writes a picture of the pill in this state, on the cotton of the design. Nothing for `Hidden`.
pub fn render_png(
    mtm: MainThreadMarker,
    state: &OverlayState,
    to: &Path,
) -> Result<Picture, String> {
    render_png_as(mtm, state, Look::default(), to)
}

/// [`render_png`] at another moment, in another manner or on another ground, for looking at it.
#[doc(hidden)]
pub fn render_png_as(
    mtm: MainThreadMarker,
    state: &OverlayState,
    look: Look,
    to: &Path,
) -> Result<Picture, String> {
    let Some(mut scene) = settled(state, look, &SystemType) else {
        return Err("a hidden pill has no picture".to_owned());
    };
    if let Some(ground) = look.ground {
        scene.items.insert(
            0,
            Item::Panel {
                rect: rect(0.0, 0.0, scene.width, scene.height),
                radius: 0.0,
                fill: Some(ground),
                rings: Vec::new(),
                shadow: false,
            },
        );
    }
    draw::render_png(mtm, scene, to)
}

/// The window of the first pill, 338 by 68 with 40 around it.
const FIRST_WINDOW: (f64, f64) = (418.0, 148.0);

/// The scene in the window of the first pill, over that pill's body. Painted straight into a window of this size
/// the system takes buffers the size of the display; the small window of today's pill does not set that off
/// (measured: 418 by 148 takes 212 MB, 418 by 66 takes 4 MB).
fn as_first_built(scene: Scene) -> Scene {
    let (width, height) = FIRST_WINDOW;
    let dx = ((width - scene.width) / 2.0).round();
    let dy = ((height - scene.height) / 2.0).round();
    let moved = |shapes: Vec<art::Shape>| Place::scaled(dx, dy, 1.0, 1.0).all(shapes);
    let shifted = |r: Rect| rect(r.x + dx, r.y + dy, r.w, r.h);
    let mut items = vec![Item::Panel {
        rect: rect(40.0, 40.0, 338.0, 68.0),
        radius: 20.0,
        fill: Some(PAPER),
        rings: Vec::new(),
        shadow: true,
    }];
    items.extend(scene.items.into_iter().map(|item| match item {
        Item::Shapes(shapes) => Item::Shapes(moved(shapes)),
        Item::Shadowed(shapes) => Item::Shadowed(moved(shapes)),
        Item::Text {
            rect,
            text,
            font,
            colour,
        } => Item::Text {
            rect: shifted(rect),
            text,
            font,
            colour,
        },
        other => other,
    }));
    Scene {
        width,
        height,
        items,
        hits: Vec::new(),
    }
}

/// What the panel holds.
///
/// The pill is painted into memory of our own and shown by an image view. A view that painted it, shadow and all,
/// straight into the window made the system take buffers the size of the display, 64 bits a pixel, for as long as
/// the pill showed: 213 MB on a large built-in screen, unlocked (`harness weigh`, check 53). Behind a locked screen
/// nothing is taken, so only a check on an unlocked one can see it.
enum Content {
    Picture(Retained<NSImageView>),
    /// Painted straight into the window: only so that check 53 can be seen to fail.
    InPlace(Retained<Canvas>),
}

/// Faults that a check plants, to see that it can fail.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Faults {
    /// The timer never stops, and every frame is painted again.
    pub never_rests: bool,
    /// Every frame takes 20 ms longer.
    pub slow_frames: bool,
    /// With Reduce Motion the timer runs for as long as a stroke is up.
    pub ticks_while_held: bool,
    /// The window stands this far off its place.
    pub moved_by: f64,
}

/// How the window comes and goes.
#[derive(Clone, Copy)]
struct Fade {
    from: f64,
    to: f64,
    began: Instant,
    takes: Duration,
}

impl Fade {
    /// How opaque the window is now, and whether that is the end of it. It is over when the next step would
    /// come too late, so that the last one falls within the time and leaves the end value.
    fn at(&self, now: Instant) -> (f64, bool) {
        let gone = now.saturating_duration_since(self.began);
        if gone + FRAME >= self.takes {
            return (self.to, true);
        }
        let part = gone.as_secs_f64() / self.takes.as_secs_f64();
        (self.from + (self.to - self.from) * part, false)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Due {
    Every,
    At(Instant),
}

struct Inner {
    mtm: MainThreadMarker,
    panel: Retained<NSPanel>,
    content: Content,
    me: Weak<RefCell<Inner>>,
    motion: Motion,
    fade: Fade,
    /// The picture on the screen, and where.
    painted: Option<(Scene, NSRect, f64)>,
    stepped: Option<Instant>,
    timer: Option<(Retained<NSTimer>, Due)>,
    /// A manner that a check sets, in place of the user's.
    forced: Option<Manner>,
    faults: Faults,
    /// How long each painted frame took, and whether the timer asked for it. Kept only for a check.
    taken: Option<Vec<(Duration, bool)>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some((timer, _)) = self.timer.take() {
            timer.invalidate();
        }
        self.panel.orderOut(None);
    }
}

impl Inner {
    fn manner(&self) -> Manner {
        self.forced.unwrap_or_else(|| {
            let workspace = NSWorkspace::sharedWorkspace();
            Manner {
                still: workspace.accessibilityDisplayShouldReduceMotion(),
                contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
            }
        })
    }

    fn fade_to(&mut self, to: f64, takes: Duration, now: Instant) {
        self.fade = Fade {
            from: self.panel.alphaValue(),
            to,
            began: now,
            takes,
        };
    }

    fn show(&mut self, state: OverlayState) {
        let now = Instant::now();
        if state == OverlayState::Hidden {
            // Also when the system has taken the window from the screen: a timer must not be left behind.
            if self.motion.state().is_some() {
                self.motion.leave();
                self.fade_to(0.0, FADE_OUT, now);
                self.set_timer(Some(Due::Every));
            }
            return;
        }
        let appearing = self.motion.state().is_none();
        if appearing {
            if !self.panel.isVisible() {
                self.motion = Motion::default();
                self.painted = None;
                self.panel.setAlphaValue(0.0);
            }
            self.fade_to(1.0, FADE_IN, now);
        }
        let said = announcement(&state);
        let new = self.motion.take(state, now);
        let waiting = !matches!(self.timer, Some((_, Due::Every)))
            && self
                .stepped
                .is_none_or(|at| now.saturating_duration_since(at) >= FRAME);
        if new || waiting {
            // The first frame of a new state is painted here and now.
            self.step(now, false);
        } else if !matches!(self.timer, Some((_, Due::Every))) {
            self.set_timer(Some(Due::Every));
        }
        if !self.panel.isVisible() {
            // Never makes the panel key and never activates the app: the cursor stays in the user's text.
            self.panel.orderFrontRegardless();
        }
        if new && let Some(text) = said {
            self.announce(&text);
        }
    }

    fn tick(&mut self) {
        if matches!(self.timer, Some((_, Due::At(_)))) {
            // It has fired and is gone.
            self.timer = None;
        }
        self.step(Instant::now(), true);
    }

    fn step(&mut self, now: Instant, by_timer: bool) {
        let started = Instant::now();
        self.stepped = Some(now);
        let manner = self.manner();
        let mut moving = false;
        let mut wake = None;
        if let Some(step) = self.motion.step(now, manner, &SystemType) {
            (moving, wake) = (step.moving, step.wake);
            let mut scene = step.scene;
            if matches!(self.content, Content::InPlace(_)) {
                scene = as_first_built(scene);
            }
            // Whole points, so that the picture and the window are one size and nothing is resampled.
            scene.width = scene.width.ceil();
            scene.height = scene.height.ceil();
            let (frame, scale) = self.place(scene.width, scene.height);
            let same = self
                .painted
                .as_ref()
                .is_some_and(|(s, f, at)| *s == scene && *f == frame && *at == scale);
            if !same || self.faults.never_rests {
                if self.faults.slow_frames {
                    std::thread::sleep(Duration::from_millis(20));
                }
                self.panel.setFrame_display(frame, false);
                self.paint(scene.clone(), scale);
                self.painted = Some((scene, frame, scale));
                if let Some(taken) = &mut self.taken {
                    taken.push((started.elapsed(), by_timer));
                }
            }
        }
        let (alpha, faded) = self.fade.at(now);
        self.panel.setAlphaValue(alpha);
        if self.motion.state().is_none() && faded {
            self.panel.orderOut(None);
            self.motion = Motion::default();
            self.painted = None;
        }
        let ticking = self.faults.ticks_while_held && manner.still && self.motion.held();
        let due = if moving || !faded || ticking || self.faults.never_rests {
            Some(Due::Every)
        } else {
            wake.map(|after| Due::At(now + after))
        };
        self.set_timer(due);
    }

    /// Starts, keeps or stops the timer.
    fn set_timer(&mut self, due: Option<Due>) {
        let same = match (self.timer.as_ref().map(|t| t.1), due) {
            (Some(Due::Every), Some(Due::Every)) => true,
            // The same moment, give or take what a step takes to get here.
            (Some(Due::At(a)), Some(Due::At(b))) => {
                a.max(b).duration_since(a.min(b)) < Duration::from_millis(20)
            }
            _ => false,
        };
        if same {
            return;
        }
        if let Some((timer, _)) = self.timer.take() {
            timer.invalidate();
        }
        if let Some(due) = due {
            let (after, repeats) = match due {
                Due::Every => (FRAME, true),
                Due::At(at) => (at.saturating_duration_since(Instant::now()), false),
            };
            self.timer = Some((timer(after, repeats, self.me.clone()), due));
        }
    }

    /// Where the window goes, so that the parrot stands in the middle of the screen with the window that is being
    /// typed in, and a tag reaches to the right. Also the pixels to the point of that screen.
    fn place(&self, width: f64, height: f64) -> (NSRect, f64) {
        let screen =
            NSScreen::mainScreen(self.mtm).or_else(|| NSScreen::screens(self.mtm).firstObject());
        let scale = screen.as_ref().map_or(2.0, |s| s.backingScaleFactor());
        let area = screen.map_or(
            NSRect::new(NSPoint::ZERO, NSSize::new(width, height)),
            |s| s.visibleFrame(),
        );
        let x = area.origin.x + area.size.width / 2.0 - MARGIN - CENTRE + self.faults.moved_by;
        let y = area.origin.y + ABOVE_BOTTOM - MARGIN + self.faults.moved_by;
        let frame = NSRect::new(
            NSPoint::new(x.round(), y.round()),
            NSSize::new(width, height),
        );
        (frame, scale)
    }

    fn paint(&self, scene: Scene, scale: f64) {
        match &self.content {
            Content::InPlace(canvas) => canvas.show(scene),
            Content::Picture(view) => {
                let size = NSSize::new(scene.width, scene.height);
                match draw::painted(self.mtm, scene, scale) {
                    Ok(bitmap) => {
                        let image = NSImage::initWithSize(NSImage::alloc(), size);
                        image.addRepresentation(&bitmap);
                        view.setImage(Some(&image));
                    }
                    Err(error) => tracing::warn!(%error, "the pill could not be painted"),
                }
            }
        }
    }

    fn announce(&self, text: &str) {
        let app = NSApplication::sharedApplication(self.mtm);
        let message = NSString::from_str(text);
        // 90 is `NSAccessibilityPriorityHigh`.
        let priority = NSNumber::new_isize(90);
        // SAFETY: the three names are immutable strings exported by AppKit.
        let (keys, notification) = unsafe {
            (
                [NSAccessibilityAnnouncementKey, NSAccessibilityPriorityKey],
                NSAccessibilityAnnouncementRequestedNotification,
            )
        };
        let values: [&AnyObject; 2] = [&message, &priority];
        let info = NSDictionary::from_slices(&keys, &values);
        // SAFETY: the element is the application, and the values are of the types the keys ask for.
        unsafe { NSAccessibilityPostNotificationWithUserInfo(&app, notification, Some(&info)) };
    }
}

fn timer(after: Duration, repeats: bool, inner: Weak<RefCell<Inner>>) -> Retained<NSTimer> {
    let tick = RcBlock::new(move |_timer: NonNull<NSTimer>| {
        let Some(inner) = inner.upgrade() else {
            return;
        };
        // AppKit may run the run loop inside a step: skip that turn.
        if let Ok(mut inner) = inner.try_borrow_mut() {
            // A picture is made for every frame. This does not count on the event loop to let them go.
            objc2::rc::autoreleasepool(|_| inner.tick());
        }
    });
    // SAFETY: the block is used only on the main thread, where the timer is scheduled.
    let timer = unsafe {
        NSTimer::timerWithTimeInterval_repeats_block(after.as_secs_f64(), repeats, &tick)
    };
    // In the common modes it also runs while a menu is open.
    // SAFETY: the mode is an immutable string exported by Foundation, and the timer is a valid timer.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    timer
}

/// [`Overlay`] on a Mac. Main thread only.
pub struct MacOverlay {
    inner: Rc<RefCell<Inner>>,
}

/// What a test can ask the pill's window.
#[derive(Clone, Copy, Debug)]
pub struct PillWindow {
    pub visible: bool,
    pub has_focus: bool,
    pub ignores_mouse: bool,
    pub on_every_space: bool,
    /// There is something to see in the middle of it.
    pub painted: bool,
    /// Its left edge from the middle of the screen's usable area, negative to the left of it.
    pub left: f64,
    /// Its bottom edge above the bottom of that area.
    pub bottom: f64,
    pub width: f64,
}

impl MacOverlay {
    pub fn new(mtm: MainThreadMarker) -> MacOverlay {
        MacOverlay::holding(mtm, Content::Picture(NSImageView::new(mtm)))
    }

    /// The pill as it was first built, for check 53 to be spoiled with.
    #[doc(hidden)]
    pub fn painting_in_place(mtm: MainThreadMarker) -> MacOverlay {
        MacOverlay::holding(mtm, Content::InPlace(Canvas::new(mtm, Scene::default())))
    }

    fn holding(mtm: MainThreadMarker, content: Content) -> MacOverlay {
        let frame = NSRect::new(NSPoint::ZERO, NSSize::new(1.0, 1.0));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: the panel is held by `MacOverlay`, so closing it must not release it as well.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setLevel(NSStatusWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setContentView(Some(match &content {
            Content::Picture(view) => view,
            Content::InPlace(view) => view,
        }));
        let now = Instant::now();
        let inner = Rc::new_cyclic(|me| {
            RefCell::new(Inner {
                mtm,
                panel,
                content,
                me: me.clone(),
                motion: Motion::default(),
                fade: Fade {
                    from: 0.0,
                    to: 0.0,
                    began: now,
                    takes: FADE_IN,
                },
                painted: None,
                stepped: None,
                timer: None,
                forced: None,
                faults: Faults::default(),
                taken: None,
            })
        });
        MacOverlay { inner }
    }

    /// For the checks: fixed Reduce Motion and Increase Contrast instead of the user's, faults, and a note of
    /// what each painted frame took.
    #[doc(hidden)]
    pub fn for_a_check(&mut self, still: bool, faults: Faults) {
        let mut inner = self.inner.borrow_mut();
        inner.forced = Some(Manner {
            still,
            contrast: false,
        });
        inner.faults = faults;
        inner.taken = Some(Vec::new());
    }

    /// For the checks: what every frame painted so far took, and whether the timer asked for it.
    #[doc(hidden)]
    pub fn frames(&self) -> Vec<(Duration, bool)> {
        self.inner.borrow().taken.clone().unwrap_or_default()
    }

    /// For the checks: whether a timer is waiting.
    #[doc(hidden)]
    pub fn timer_runs(&self) -> bool {
        self.inner.borrow().timer.is_some()
    }

    pub fn window(&self) -> PillWindow {
        let inner = self.inner.borrow();
        let area = NSScreen::mainScreen(inner.mtm)
            .or_else(|| NSScreen::screens(inner.mtm).firstObject())
            .map_or(NSRect::ZERO, |s| s.visibleFrame());
        let frame = inner.panel.frame();
        PillWindow {
            visible: inner.panel.isVisible(),
            has_focus: inner.panel.isKeyWindow(),
            ignores_mouse: inner.panel.ignoresMouseEvents(),
            on_every_space: inner
                .panel
                .collectionBehavior()
                .contains(NSWindowCollectionBehavior::CanJoinAllSpaces),
            painted: inner
                .panel
                .contentView()
                .is_some_and(|view| draw::middle_shows(&view)),
            left: frame.origin.x - (area.origin.x + area.size.width / 2.0),
            bottom: frame.origin.y - area.origin.y,
            width: frame.size.width,
        }
    }
}

impl Overlay for MacOverlay {
    fn show(&mut self, state: OverlayState) {
        // A picture is made for every frame. The app's event loop would let them go; this does not count on it.
        objc2::rc::autoreleasepool(|_| self.inner.borrow_mut().show(state));
    }
}

#[cfg(test)]
mod tests {
    use dhvani_core::{KeySpec, Problem};

    use super::*;
    use crate::mac::scene::Ruler;

    fn all_states() -> Vec<OverlayState> {
        let second = Duration::from_secs(4);
        let keys: KeySpec = "Alt+Shift+Space".parse().expect("a hotkey");
        vec![
            OverlayState::Starting,
            OverlayState::Listening {
                level: 0.8,
                elapsed: second,
            },
            OverlayState::HandsFree {
                level: 0.5,
                elapsed: Duration::from_secs(42),
                keys,
            },
            OverlayState::EndingSoon {
                level: 0.5,
                left: Duration::from_secs(30),
            },
            OverlayState::Writing { elapsed: second },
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
            OverlayState::Problem(Problem::Engine),
            OverlayState::Problem(Problem::NoMicrophone),
        ]
    }

    #[test]
    fn a_language_is_never_named_before_the_words_are_in() {
        for state in all_states() {
            if matches!(
                state,
                OverlayState::Listening { .. } | OverlayState::Writing { .. }
            ) {
                let scene = settled(&state, Look::default(), &Ruler).expect("a picture");
                assert!(scene.texts().is_empty(), "{state:?}");
            }
        }
    }

    #[test]
    fn nothing_is_announced_while_the_microphone_is_open() {
        let quiet: Vec<bool> = all_states()
            .iter()
            .map(|s| announcement(s).is_none())
            .collect();
        assert_eq!(
            quiet[..6],
            [true, true, true, true, true, false],
            "starting, listening, hands-free, ending soon and writing say nothing"
        );
        assert!(quiet[6..].iter().all(|q| !q));
    }

    #[test]
    fn a_hidden_menu_bar_is_never_sent_to() {
        assert_eq!(
            announcement(&OverlayState::MicDenied).as_deref(),
            Some("Open Dhvani to allow it")
        );
    }

    #[test]
    fn a_fade_ends_at_its_full_value_within_its_time() {
        let began = Instant::now();
        let fade = |from, to, takes| Fade {
            from,
            to,
            began,
            takes,
        };
        let appear = |ms: u64| fade(0.0, 1.0, FADE_IN).at(began + Duration::from_millis(ms));
        assert_eq!(appear(0), (0.0, false));
        assert_eq!(appear(40), (0.5, false));
        assert_eq!(
            appear(66),
            (1.0, true),
            "the last step leaves nothing half seen"
        );
        let gone = fade(1.0, 0.0, FADE_OUT).at(began + FRAME * 4);
        assert_eq!(gone, (0.0, true), "gone within 150 ms");
    }

    #[test]
    fn names_read_well() {
        assert_eq!(names(&[Lang::HINDI]), "Hindi");
        assert_eq!(
            names(&[Lang::TELUGU, Lang::HINDI, Lang::ENGLISH]),
            "Telugu, Hindi and English"
        );
    }

    #[test]
    fn the_window_of_the_first_pill_holds_the_parrot_in_its_middle() {
        let scene = settled(&OverlayState::PressToPaste, Look::default(), &Ruler).expect("a pill");
        let big = as_first_built(scene);
        assert_eq!((big.width, big.height), (418.0, 148.0));
        assert!(matches!(big.items.first(), Some(Item::Panel { rect, .. }) if rect.w == 338.0));
    }
}
