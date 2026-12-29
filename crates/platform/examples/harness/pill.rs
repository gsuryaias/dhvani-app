//! `harness pill` and what it takes after it.
//!
//! - nothing: shows the pill for a moment and reports what its window does to the app in front (check 50);
//!   `--hidden` shows nothing instead.
//! - `--place`: where the window stands, without a tag and with one (check 50). `--moved` puts it 10 off.
//! - `--rests`: whether it paints and keeps a timer while nothing moves (check 58). `--never-rests` is a pill
//!   whose timer never stops, `--still` one with Reduce Motion.
//! - `--frames`: what every painted frame holds the main thread for (check 59). `--slow` adds 20 ms to each.
//! - `--look <folder>`: a picture of every state on a light and on a dark ground, for a person to look at.

use std::path::Path;
use std::time::Duration;

use dhvani_core::{KeySpec, Lang, Overlay, OverlayState, Problem};
use dhvani_platform::mac::overlay::{Faults, Look, MacOverlay, render_png_as};
use dhvani_platform::mac::{extras, report};
use objc2::MainThreadMarker;

use crate::mac::pause;

/// The app sends a level about thirty times a second.
const BEAT: f64 = 1.0 / 30.0;

pub(crate) fn run(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    if has("--place") {
        place(mtm, if has("--moved") { 10.0 } else { 0.0 })
    } else if has("--rests") {
        let faults = Faults {
            never_rests: has("--never-rests"),
            ticks_while_held: has("--ticks-while-held"),
            ..Faults::default()
        };
        rests(mtm, has("--still"), faults)
    } else if has("--frames") {
        let faults = Faults {
            slow_frames: has("--slow"),
            ..Faults::default()
        };
        frames(mtm, faults)
    } else if let Some(folder) = args.iter().skip_while(|a| *a != "--look").nth(1) {
        look(mtm, Path::new(folder))
    } else {
        window(mtm, has("--hidden"))
    }
}

fn listening(level: f32) -> OverlayState {
    OverlayState::Listening {
        level,
        elapsed: Duration::from_secs(1),
    }
}

fn window(mtm: MainThreadMarker, hidden: bool) -> Result<(), String> {
    let front = || extras::front_app().map(|(app, pid)| (app.0, pid));
    pause(0.2);
    let before = front();
    let mut pill = MacOverlay::new(mtm);
    pill.show(if hidden {
        OverlayState::Hidden
    } else {
        listening(0.8)
    });
    pause(0.6);
    let shown = pill.window();
    let after = front();
    pill.show(OverlayState::Hidden);
    pause(0.2);
    println!("visible: {}", shown.visible);
    println!("has focus: {}", shown.has_focus);
    println!("ignores the mouse: {}", shown.ignores_mouse);
    println!("on every space: {}", shown.on_every_space);
    println!("front app unchanged: {}", before == after);
    println!("visible after hiding: {}", pill.window().visible);
    Ok(())
}

fn place(mtm: MainThreadMarker, moved_by: f64) -> Result<(), String> {
    let mut pill = MacOverlay::new(mtm);
    pill.for_a_check(
        false,
        Faults {
            moved_by,
            ..Faults::default()
        },
    );
    for (name, state) in [
        ("parrot alone", listening(0.8)),
        ("with a tag", OverlayState::NothingHeard),
    ] {
        pill.show(state);
        pause(0.6);
        let seen = pill.window();
        println!("left of the middle, {name}: {:.1}", seen.left);
        println!("above the bottom, {name}: {:.1}", seen.bottom);
        println!("width, {name}: {:.0}", seen.width);
    }
    pill.show(OverlayState::Hidden);
    pause(0.3);
    Ok(())
}

fn rests(mtm: MainThreadMarker, still: bool, faults: Faults) -> Result<(), String> {
    let mut pill = MacOverlay::new(mtm);
    pill.for_a_check(still, faults);
    let beats = |pill: &mut MacOverlay, state: &OverlayState, seconds: f64| {
        for _ in 0..(seconds / BEAT).round() as u32 {
            pill.show(state.clone());
            pause(BEAT);
        }
    };
    // A steady voice: the beak arrives, and then nothing changes.
    let steady = listening(0.5);
    beats(&mut pill, &steady, 1.0);
    let settled = pill.frames().len();
    beats(&mut pill, &steady, 1.0);
    println!(
        "frames while the level held: {}",
        pill.frames().len() - settled
    );
    let writing = OverlayState::Writing {
        elapsed: Duration::from_secs(1),
    };
    pill.show(writing);
    pause(0.5);
    let before = pill.frames().len();
    println!("timer running while writing: {}", pill.timer_runs());
    pause(1.0);
    println!(
        "frames in a second of writing: {}",
        pill.frames().len() - before
    );
    pill.show(OverlayState::Hidden);
    pause(0.3);
    println!("timer running 0.3 s after hidden: {}", pill.timer_runs());
    pill.show(OverlayState::Done {
        languages: vec![Lang::TELUGU],
    });
    pause(0.5);
    println!("timer running 0.5 s after done: {}", pill.timer_runs());
    println!("shown after done: {}", pill.window().visible);
    pill.show(OverlayState::Hidden);
    pause(0.3);

    // With Reduce Motion the stroke is there or not: a loud voice needs no timer, and a voice that falls one.
    let mut calm = MacOverlay::new(mtm);
    calm.for_a_check(true, faults);
    beats(&mut calm, &listening(0.8), 1.0);
    pause(1.0);
    println!(
        "timer running with Reduce Motion at a loud level: {}",
        calm.timer_runs()
    );
    let loud = calm.frames().len();
    calm.show(listening(0.0));
    pause(0.2);
    println!(
        "stroke still up 0.2 s after the voice fell: {}",
        calm.frames().len() == loud
    );
    pause(0.5);
    println!(
        "stroke gone 0.7 s after the voice fell: {}",
        calm.frames().len() > loud
    );
    println!(
        "timer running 0.7 s after the voice fell: {}",
        calm.timer_runs()
    );
    calm.show(OverlayState::Hidden);
    pause(0.3);
    Ok(())
}

fn frames(mtm: MainThreadMarker, faults: Faults) -> Result<(), String> {
    if report::screen_locked() {
        println!("screen locked: yes");
        return Ok(());
    }
    let keys: KeySpec = "Alt+Shift+Space".parse().map_err(|_| "a hotkey")?;
    let mut pill = MacOverlay::new(mtm);
    pill.for_a_check(false, faults);
    let shows = |pill: &mut MacOverlay, state: OverlayState, seconds: f64| {
        pill.show(state);
        pause(seconds);
    };
    shows(&mut pill, OverlayState::Starting, 0.3);
    // A voice that goes up and down, so that there is a frame for every level.
    for i in 0..60u16 {
        shows(&mut pill, listening(f32::from(i * 7 % 20) / 20.0), BEAT);
    }
    for i in 0..110u16 {
        let state = OverlayState::HandsFree {
            level: f32::from(i * 3 % 10) / 10.0,
            elapsed: Duration::from_secs(5),
            keys,
        };
        shows(&mut pill, state, BEAT);
    }
    for i in 0..20u64 {
        let state = OverlayState::EndingSoon {
            level: 0.6,
            left: Duration::from_millis(30_000 - 500 * i),
        };
        shows(&mut pill, state, BEAT);
    }
    let writing = OverlayState::Writing {
        elapsed: Duration::from_secs(3),
    };
    shows(&mut pill, writing, 1.2);
    let done = OverlayState::Done {
        languages: vec![Lang::TELUGU, Lang::ENGLISH],
    };
    shows(&mut pill, done, 0.6);
    shows(&mut pill, OverlayState::PressToPaste, 0.4);
    for percent in (0..=100).step_by(10) {
        let state = OverlayState::Downloading {
            lang: Lang::HINDI,
            percent,
        };
        shows(&mut pill, state, BEAT);
    }
    shows(&mut pill, OverlayState::MicDenied, 0.4);
    shows(&mut pill, OverlayState::Cancelled, 0.4);
    shows(&mut pill, OverlayState::NothingHeard, 0.4);
    shows(&mut pill, OverlayState::Hidden, 0.4);

    let taken = pill.frames();
    let by_timer = taken.iter().filter(|f| f.1).count();
    let mut took: Vec<Duration> = taken.iter().map(|f| f.0).collect();
    took.sort();
    let (Some(median), Some(worst)) = (took.get(took.len() / 2), took.last()) else {
        return Err("no frame was painted".to_owned());
    };
    println!("painted frames: {}", took.len());
    println!("painted by the timer: {by_timer}");
    println!("median: {:.2} ms", median.as_secs_f64() * 1000.0);
    println!("worst: {:.2} ms", worst.as_secs_f64() * 1000.0);
    Ok(())
}

/// Every state by name, with how long it has been on show.
fn every() -> Result<Vec<(&'static str, OverlayState, f64)>, String> {
    let keys: KeySpec = "RightOption".parse().map_err(|_| "a hotkey")?;
    let hands = OverlayState::HandsFree {
        level: 0.6,
        elapsed: Duration::from_secs(5),
        keys,
    };
    let combination = OverlayState::HandsFree {
        level: 0.6,
        elapsed: Duration::from_secs(5),
        keys: "Alt+Shift+Space".parse().map_err(|_| "a hotkey")?,
    };
    let done = |languages: Vec<Lang>| OverlayState::Done { languages };
    let problem = OverlayState::Problem;
    Ok(vec![
        ("starting", OverlayState::Starting, 0.45),
        ("quiet", listening(0.05), 0.45),
        ("speaking", listening(0.55), 0.45),
        ("loud", listening(1.0), 0.45),
        ("hands-hint", hands.clone(), 0.45),
        ("hands-hint-keys", combination, 0.45),
        ("hands-then", hands, 3.5),
        (
            "ending-soon",
            OverlayState::EndingSoon {
                level: 0.6,
                left: Duration::from_secs(29),
            },
            0.45,
        ),
        (
            "writing",
            OverlayState::Writing {
                elapsed: Duration::from_secs(1),
            },
            0.45,
        ),
        ("done-telugu", done(vec![Lang::TELUGU]), 0.45),
        ("done-two", done(vec![Lang::TELUGU, Lang::ENGLISH]), 0.45),
        ("done-none", done(Vec::new()), 0.45),
        ("cancelled", OverlayState::Cancelled, 0.45),
        ("nothing-heard", OverlayState::NothingHeard, 0.45),
        ("press-to-paste", OverlayState::PressToPaste, 0.45),
        ("replaced", OverlayState::EarlierCopyReplaced, 0.45),
        (
            "downloading",
            OverlayState::Downloading {
                lang: Lang::HINDI,
                percent: 62,
            },
            0.45,
        ),
        ("mic-denied", OverlayState::MicDenied, 0.45),
        ("mic-lost", OverlayState::MicLost, 0.45),
        ("no-microphone", problem(Problem::NoMicrophone), 0.45),
        ("mic-failed", problem(Problem::MicFailed), 0.45),
        ("engine", problem(Problem::Engine), 0.45),
        (
            "language",
            problem(Problem::LanguageMissing(Lang::TELUGU)),
            0.45,
        ),
        ("insert", problem(Problem::Insert), 0.45),
    ])
}

fn look(mtm: MainThreadMarker, folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let grounds = [("light", 0x00ff_ffff), ("dark", 0x001e_1c1d)];
    for (name, state, since) in every()? {
        for (ground_name, ground) in grounds {
            for (suffix, still, contrast) in [
                ("", false, false),
                ("-still", true, false),
                ("-contrast", false, true),
            ] {
                let look = Look {
                    since: Duration::from_secs_f64(since),
                    still,
                    contrast,
                    ground: Some(ground),
                };
                let file = folder.join(format!("{name}-{ground_name}{suffix}.png"));
                let made = render_png_as(mtm, &state, look, &file)?;
                println!(
                    "{name}-{ground_name}{suffix} {}x{}",
                    made.width, made.height
                );
            }
        }
    }
    Ok(())
}
