//! Drives the Mac side of `dhvani-platform` on its own, for the checks and for looking at it.
//!
//! `harness render <folder>` writes a PNG of every state of the pill and every view of the setup window.
//! `harness window` clicks the setup window's buttons without showing it, and prints what they send.
//! `harness pill` shows the pill for a moment and reports what its window does to the app in front; `pill.rs`
//! says what it takes after it.
//! `harness paste --board <name> --pid <testpad> --texts <n>` pastes into testpad through a private pasteboard.
//! `harness read --board <name>` is another program that reads each pasted text first.
//! `harness left --board <name>` says what a paste run with `--keep-board` left there once it had ended.
//! `harness promise --board <name>` holds a promise there and says when anything reads it.
//! `harness hotkey --held <keys>` binds, rebinds and listens for Esc, and reports which keys are then taken.
//! `harness hotkey --hold <keys>` is another program that holds a key.
//! `harness hotkey --messages` puts the hotkey service's own messages into this process's queue and reports
//! what comes out of [`MacHotkeys`](dhvani_platform::mac::hotkey::MacHotkeys). With `--run-loop-only` the
//! application's events are not handed out, and nothing may arrive.
//! `harness own --board <name> --what <kind>` is a program that copied something, and `harness cost --board
//! <name>` times what saving it and putting it back takes.
//! `harness stuck` watches for SIGTERM and then leaves its main thread stuck, as a hung app would.
//! `harness weigh [--in-place]` shows the pill for a few seconds and says what that added to the memory. It takes
//! no focus. `--in-place` paints it straight into its window, as it was first built.
//! `harness settings …` draws, clicks and times the settings window (see `settings.rs`).
//! `harness report` prints what this process may do; so does any start with `DHVANI_REPORT` set.
//! `harness serve --board <name>` is a tiny Dhvani for the attended check: hold the keys, let go, and a
//! sentence is pasted into testpad.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    mac::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("the harness drives the Mac code and has nothing to do here");
    std::process::exit(77);
}

#[cfg(target_os = "macos")]
mod cost;
#[cfg(target_os = "macos")]
mod drive;
#[cfg(target_os = "macos")]
mod pill;
#[cfg(target_os = "macos")]
mod settings;
#[cfg(target_os = "macos")]
mod setup;

#[cfg(target_os = "macos")]
mod mac {
    use std::path::Path;
    use std::process::ExitCode;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use dhvani_core::{
        Access, Event, EventSender, Lang, Overlay, OverlayState, Problem, SetupWindow,
    };
    use dhvani_platform::mac::{overlay, report, setup};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEventMask};
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};

    use crate::setup::{CLICKS, hindered, views};
    use crate::{cost, drive, pill};

    pub(super) fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("not on the main thread");
            return ExitCode::FAILURE;
        };
        // No icon in the Dock, and nothing here ever asks to be the app in front.
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(match args.first().map(String::as_str) {
            Some("window" | "pill" | "weigh" | "serve") => NSApplicationActivationPolicy::Accessory,
            _ => NSApplicationActivationPolicy::Prohibited,
        });
        let asked = if std::env::var_os("DHVANI_REPORT").is_some() {
            Some("report")
        } else {
            args.first().map(String::as_str)
        };
        let done = match asked {
            Some("render") => match args.get(1) {
                Some(folder) => render(mtm, Path::new(folder)),
                None => Err("render needs a folder".to_owned()),
            },
            Some("window") => window(mtm, args.iter().any(|a| a == "--microphone-denied")),
            Some("pill") => pill::run(mtm, &args),
            Some("weigh") => weigh(mtm, args.iter().any(|a| a == "--in-place")),
            Some("paste") => drive::paste(mtm, &args),
            Some("stuck") => drive::stuck(),
            Some("read") => drive::read(&args),
            Some("left") => drive::left(&args),
            Some("promise") => drive::promise(mtm, &args),
            Some("own") => cost::own(mtm, &args),
            Some("cost") => cost::cost(&args),
            Some("hotkey") => drive::hotkey(mtm, &args),
            Some("settings") => crate::settings::run(mtm, &args),
            Some("report") => drive::report(),
            Some("serve") => drive::serve(mtm, &args),
            Some("hold") => drive::hold(&args),
            Some("let-go") => drive::let_go(),
            Some("guide") => crate::setup::guide(mtm, &args),
            _ => Err(
                "say render, window, pill, paste, read, left, promise, hotkey, stuck, report, serve, hold or let-go"
                    .to_owned(),
            ),
        };
        match done {
            Ok(()) => ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("{why}");
                ExitCode::FAILURE
            }
        }
    }

    /// Every state the pill can show, with a name for its picture.
    fn states() -> Vec<(&'static str, OverlayState)> {
        let seconds = Duration::from_secs;
        let keys = "RightOption".parse().ok();
        let mut states = vec![
            ("starting", OverlayState::Starting),
            (
                "listening",
                OverlayState::Listening {
                    level: 1.0,
                    elapsed: seconds(4),
                },
            ),
            (
                "listening-quiet",
                OverlayState::Listening {
                    level: 0.15,
                    elapsed: seconds(271),
                },
            ),
        ];
        // With the one key, and with a combination, whose name is the other kind.
        let combination = "Alt+Shift+Space".parse().ok();
        for (name, keys) in [("hands-free", keys), ("hands-free-keys", combination)] {
            if let Some(keys) = keys {
                states.push((
                    name,
                    OverlayState::HandsFree {
                        level: 0.9,
                        elapsed: seconds(42),
                        keys,
                    },
                ));
            }
        }
        states.extend([
            (
                "ending-soon",
                OverlayState::EndingSoon {
                    level: 0.9,
                    left: seconds(30),
                },
            ),
            (
                "writing",
                OverlayState::Writing {
                    elapsed: seconds(9),
                },
            ),
            (
                "done",
                OverlayState::Done {
                    languages: vec![Lang::TELUGU, Lang::ENGLISH],
                },
            ),
            (
                "done-no-language",
                OverlayState::Done {
                    languages: Vec::new(),
                },
            ),
            ("cancelled", OverlayState::Cancelled),
            ("nothing-heard", OverlayState::NothingHeard),
            ("press-to-paste", OverlayState::PressToPaste),
            ("earlier-copy-replaced", OverlayState::EarlierCopyReplaced),
            (
                "downloading",
                OverlayState::Downloading {
                    lang: Lang::HINDI,
                    percent: 62,
                },
            ),
            ("mic-denied", OverlayState::MicDenied),
            ("mic-lost", OverlayState::MicLost),
            ("problem-engine", OverlayState::Problem(Problem::Engine)),
            (
                "problem-no-microphone",
                OverlayState::Problem(Problem::NoMicrophone),
            ),
            ("problem-mic", OverlayState::Problem(Problem::MicFailed)),
            (
                "problem-language",
                OverlayState::Problem(Problem::LanguageMissing(Lang::TELUGU)),
            ),
            ("problem-insert", OverlayState::Problem(Problem::Insert)),
        ]);
        states
    }

    fn render(mtm: MainThreadMarker, folder: &Path) -> Result<(), String> {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        for (name, state) in states() {
            let file = folder.join(format!("pill-{name}.png"));
            let made = overlay::render_png(mtm, &state, &file)?;
            println!(
                "pill-{name} {}x{} blue={}",
                made.width, made.height, made.blue
            );
        }
        let well = views().into_iter().map(|(n, s)| (n, s, Default::default()));
        for (name, state, way) in well.chain(hindered()) {
            let file = folder.join(format!("setup-{name}.png"));
            let made = setup::render_png(mtm, &state, &way, &file)?;
            println!(
                "setup-{name} {}x{} blue={}",
                made.width, made.height, made.blue
            );
        }
        Ok(())
    }

    /// Lets AppKit and the window server catch up.
    /// Runs the application's event loop for a while, which a Carbon hotkey needs: a run loop alone leaves
    /// the hotkey service's message in the queue.
    pub(super) fn pump(mtm: MainThreadMarker, seconds: f64) {
        let app = NSApplication::sharedApplication(mtm);
        let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
        // SAFETY: the constant is an immutable string exported by Foundation.
        let mode = unsafe { NSDefaultRunLoopMode };
        while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&until),
            mode,
            true,
        ) {
            app.sendEvent(&event);
        }
    }

    pub(super) fn pause(seconds: f64) {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
    }

    fn window(mtm: MainThreadMarker, microphone_denied: bool) -> Result<(), String> {
        let heard: Arc<Mutex<Vec<Event>>> = Arc::default();
        let events: EventSender = {
            let heard = heard.clone();
            Arc::new(move |event| {
                if let Ok(mut heard) = heard.lock() {
                    heard.push(event);
                }
            })
        };
        let mut window = setup::MacSetupWindow::new(mtm, events);
        let states = views();
        let view = |name: &str| {
            states
                .iter()
                .find(|v| v.0 == name)
                .map(|v| {
                    let mut state = v.1.clone();
                    if microphone_denied {
                        state.microphone = Access::Denied;
                    }
                    state
                })
                .ok_or_else(|| format!("no view {name}"))
        };
        for (name, label) in CLICKS {
            let found = window.click_unseen(&view(name)?, label);
            let sent = heard.lock().map_err(|e| e.to_string())?.pop();
            match sent {
                Some(Event::Setup(event)) if found => println!("{name} {label}: {event:?}"),
                other => println!("{name} {label}: nothing ({found}, {other:?})"),
            }
        }
        println!("shown: {}", window.is_shown());
        // Closing it from the program is not the user closing it.
        window.close();
        pause(0.1);
        println!(
            "after close: {} events",
            heard.lock().map_err(|e| e.to_string())?.len()
        );
        Ok(())
    }

    /// What this process weighs, as the Activity Monitor and the `footprint` tool count it, in 10^6 bytes.
    pub(super) fn footprint() -> Result<f64, String> {
        usage().map(|u| u.ri_phys_footprint as f64 / 1e6)
    }

    /// The most it has weighed since it started.
    pub(super) fn footprint_peak() -> Result<f64, String> {
        usage().map(|u| u.ri_lifetime_max_phys_footprint as f64 / 1e6)
    }

    fn usage() -> Result<libc::rusage_info_v4, String> {
        // SAFETY: proc_pid_rusage(3) with flavour 4 fills a `rusage_info_v4`, which is all numbers, so zeroed
        // is a valid value of it; the buffer passed is that structure.
        let (done, usage) = unsafe {
            let mut usage: libc::rusage_info_v4 = std::mem::zeroed();
            let done = libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V4,
                (&raw mut usage).cast(),
            );
            (done, usage)
        };
        match done {
            0 => Ok(usage),
            _ => Err("the footprint cannot be read".to_owned()),
        }
    }

    /// Shows the pill through the states of one dictation, for two or three seconds, and prints what that added.
    fn weigh(mtm: MainThreadMarker, in_place: bool) -> Result<(), String> {
        if report::screen_locked() {
            println!("screen locked: yes");
            return Ok(());
        }
        let mut pill = if in_place {
            overlay::MacOverlay::painting_in_place(mtm)
        } else {
            overlay::MacOverlay::new(mtm)
        };
        pause(0.3);
        let before = footprint()?;
        let mut most = before;
        // No autorelease pool here, unlike the app's event loop: the pill must not need one.
        let mut frames = Vec::new();
        let mut step = |state: OverlayState| {
            let from = std::time::Instant::now();
            pill.show(state);
            pause(0.05);
            frames.push(from.elapsed().saturating_sub(Duration::from_millis(50)));
            footprint().map(|now| most = most.max(now))
        };
        for i in 0..30u8 {
            step(OverlayState::Listening {
                level: f32::from(i % 5) / 5.0,
                elapsed: Duration::from_millis(100 * u64::from(i)),
            })?;
        }
        for state in [
            OverlayState::Writing {
                elapsed: Duration::from_secs(3),
            },
            OverlayState::Done {
                languages: vec![Lang::TELUGU, Lang::ENGLISH],
            },
            OverlayState::PressToPaste,
        ] {
            for _ in 0..6 {
                step(state.clone())?;
            }
        }
        let shown = pill.window();
        pill.show(OverlayState::Hidden);
        pause(0.3);
        frames.sort();
        println!(
            "main thread held, middle and most: {} and {} ms",
            frames[frames.len() / 2].as_millis(),
            frames[frames.len() - 1].as_millis()
        );
        println!("shown: {}", shown.visible);
        println!("painted: {}", shown.painted);
        println!("added while shown: {:.0} MB", most - before);
        println!("left after hiding: {:.0} MB", footprint()? - before);
        Ok(())
    }
}
