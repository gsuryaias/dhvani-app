//! Dhvani's menu-bar app: hold a key, speak, let go, and the words are typed where the cursor is. This file
//! builds the parts and runs the one event loop; the rules are in `app.rs` and the core crate.

// No console window for the release build on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

#[cfg(all(feature = "e2e", not(target_os = "macos")))]
compile_error!("the test controls are for macOS");

mod app;
#[cfg(all(feature = "e2e", target_os = "macos"))]
mod e2e;
mod icon;
mod logging;
mod menu;
mod messages;
mod names;
mod packs;
mod paths;
mod platform;
mod second;
mod settings;
mod setup;
#[cfg(any(test, all(feature = "e2e", target_os = "macos")))]
mod shared;
mod timings;
mod tray;
mod workers;

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use dhvani_asr::Catalog;
use dhvani_asr::store::{Https, Source};
use dhvani_audio::CaptureMic;
use dhvani_core::EventSender;
use tao::event::{Event as LoopEvent, StartCause};
use tao::event_loop::{ControlFlow, EventLoop, EventLoopBuilder};

use crate::app::{App, Msg, Parts};
use crate::packs::Packs;
use crate::paths::Paths;
use crate::settings::SettingsFile;
use crate::tray::Tray;
use crate::workers::{DiskStore, Post, SpeechThread};

fn main() {
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    restart_once_if_asked();
    // First of all, before anything is read or another thread runs. macOS keeps the memory the engine frees, which
    // after a long dictation is a quarter of a gigabyte, and only a variable set before the program starts turns
    // that off. The packaged Mac app has it from its `Info.plist`. A program started from a shell without it starts
    // again with it, once, in the same process; one that macOS opened never does, because macOS would then refuse
    // its menu-bar icon.
    let memory = dhvani_asr::memory::return_freed_memory();
    // A panic's message can quote what was said.
    dhvani_asr::quiet_panics();
    // `dhvani-cli doctor --app` starts the app with this to learn what macOS lets it do. It stays a moment so
    // that the system has a process to ask about.
    if std::env::var_os("DHVANI_REPORT").is_some() {
        platform::print_report();
        std::thread::sleep(Duration::from_secs(1));
        return;
    }
    if let Err(error) = run(memory) {
        tracing::error!("Dhvani could not start: {error:#}");
        eprintln!("Dhvani could not start: {error:#}");
        std::process::exit(1);
    }
}

/// For check `app/98`: a test build that starts itself again once, which is what cost the app its menu-bar icon.
#[cfg(all(feature = "e2e", target_os = "macos"))]
fn restart_once_if_asked() {
    use std::os::unix::process::CommandExt;

    const ASKED: &str = "DHVANI_E2E_RESTART";
    if std::env::var_os(ASKED).is_none() {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    // `exec` returns only when it failed.
    let error = std::process::Command::new(program)
        .args(std::env::args_os().skip(1))
        .env_remove(ASKED)
        .exec();
    eprintln!("the test restart failed: {error}");
}

/// The menu at the top of the screen, made once the loop runs. It must be kept for as long as the app runs.
#[cfg(target_os = "macos")]
fn main_menu() -> Option<tray::MainMenu> {
    // Check `app/98` must see a missing menu, so a test build can be told to leave it out.
    #[cfg(feature = "e2e")]
    if std::env::var_os("DHVANI_E2E_NO_MENU").is_some() {
        return None;
    }
    match tray::MainMenu::install() {
        Ok(menu) => {
            tracing::info!("main menu: {}", menu.titles());
            Some(menu)
        }
        Err(error) => {
            tracing::error!("no main menu: {error}");
            None
        }
    }
}

fn event_loop() -> EventLoop<Msg> {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        // A menu-bar app: no Dock icon, and it must not take the focus from the app being typed in.
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop.set_activate_ignoring_other_apps(false);
        event_loop.set_dock_visibility(false);
    }
    event_loop
}

/// Where the files are and where they come from: the system's places and the network, unless a test says else.
struct Setting {
    paths: Paths,
    catalog: Arc<Catalog>,
    source: Arc<dyn Source>,
}

fn setting() -> anyhow::Result<Setting> {
    let catalog = Catalog::built_in().context("the list of language files")?;
    let setting = Setting {
        paths: Paths::system()?,
        catalog: Arc::new(catalog),
        source: Arc::new(Https::default()),
    };
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    let setting = e2e::redirect(setting)?;
    Ok(setting)
}

fn run(memory: std::io::Result<()>) -> anyhow::Result<()> {
    let setting = setting()?;
    let level = logging::level(std::env::var("DHVANI_LOG").ok().as_deref());
    logging::start(&setting.paths.logs, level, setting.paths.home.clone())
        .context("the log folder")?;
    if let Err(error) = memory {
        tracing::warn!("Dhvani will use more memory than it should: {error}");
    }
    let Some(instance) = platform::only_instance(&setting.paths.support)? else {
        second::ring(&setting.paths.support);
        tracing::info!("another copy is running");
        return Ok(());
    };
    tracing::info!("starting {}", env!("CARGO_PKG_VERSION"));
    #[cfg(target_os = "macos")]
    if std::env::var_os(dhvani_asr::memory::LARGE_CACHE).is_some_and(|value| value == "0") {
        tracing::info!("cache off: the memory Dhvani frees goes back to macOS");
    } else {
        tracing::info!("cache on: Dhvani keeps the memory it frees");
    }

    let event_loop = event_loop();
    let proxy = event_loop.create_proxy();
    let post: Post = Arc::new(move |msg| {
        // It fails only when the loop has ended, and then nobody is left to tell.
        let _ = proxy.send_event(msg);
    });
    let to_loop = post.clone();
    let events: EventSender = Arc::new(move |event| to_loop(Msg::Event(event)));
    // `kill` and, it may be, logout end the app as Quit does, so that words still on their way are kept.
    #[cfg(target_os = "macos")]
    {
        let events = events.clone();
        let quit = move || events(dhvani_core::Event::Quit);
        if let Err(error) = dhvani_platform::mac::signals::on_terminate(quit) {
            tracing::warn!("being told to end cannot be watched for: {error}");
        }
    }

    let opened = SettingsFile::open(setting.paths.settings_file());
    let speech = SpeechThread::start(setting.paths.models.clone(), post.clone())
        .context("the speech thread")?;
    let store = DiskStore::new(
        setting.paths.models.clone(),
        setting.catalog.clone(),
        setting.source.clone(),
        post.clone(),
    );
    let built = platform::build(events.clone(), post.clone())?;
    let parts = Parts {
        mic: Box::new(CaptureMic::real(events.clone())),
        hotkeys: built.hotkeys,
        inserter: built.inserter,
        overlay: built.overlay,
        window: built.window,
        settings: built.settings,
        permissions: built.permissions,
        speech: Box::new(speech),
        store: Box::new(store),
        system: built.system,
    };
    #[cfg(all(feature = "e2e", target_os = "macos"))]
    let (parts, mut controls) = e2e::take_over(parts, &setting.paths, events, post.clone())?;

    let mut app = App::new(
        parts,
        Packs::new(setting.catalog),
        opened.file,
        opened.settings,
        opened.setup_due,
    );
    app.notices = setting.paths.notices.clone();
    tray::listen(post.clone());
    let again = post.clone();
    if let Err(error) = second::listen(&setting.paths.support, move || again(Msg::OpenedAgain)) {
        tracing::warn!("opening Dhvani again will show nothing: {error}");
    }
    let mut tray: Option<Tray> = None;
    #[cfg(target_os = "macos")]
    let mut menu_bar: Option<tray::MainMenu> = None;

    event_loop.run(move |event, _, control_flow| {
        let _instance = &instance;
        #[cfg(target_os = "macos")]
        let _menu_bar = &menu_bar;
        let now = Instant::now();
        // A click on the menu toggles its tick by itself, so the menu is drawn again after one.
        let mut clicked = false;
        // The meter comes thirty times a second and changes nothing in the menu.
        let mut redraw = true;
        match event {
            LoopEvent::NewEvents(StartCause::Init) => {
                match Tray::new(&app.menu(), app.icon()) {
                    Ok(made) => tray = Some(made),
                    Err(error) => tracing::error!("no menu-bar icon: {error}"),
                }
                #[cfg(target_os = "macos")]
                {
                    menu_bar = main_menu();
                }
                app.start(now);
            }
            LoopEvent::NewEvents(StartCause::ResumeTimeReached { .. }) => app.wake(now),
            LoopEvent::UserEvent(msg) => {
                clicked = matches!(msg, Msg::Menu(_));
                redraw = !matches!(msg, Msg::Event(dhvani_core::Event::MicLevel(..)));
                match msg {
                    #[cfg(all(feature = "e2e", target_os = "macos"))]
                    Msg::Control(line, reply) => {
                        controls.handle(&line, reply, &mut app, tray.as_ref(), now);
                    }
                    msg => app.handle(msg, now),
                }
            }
            // The app was opened again while it runs.
            LoopEvent::Reopen { .. } => app.handle(Msg::OpenedAgain, now),
            // The system is closing the app (logout, shutdown) and will not wait: what was promised to the
            // clipboard stays.
            LoopEvent::LoopDestroyed => {
                app.handle(Msg::Event(dhvani_core::Event::Quit), now);
                app.stop_now();
                return;
            }
            _ => return,
        }
        if redraw && let Some(tray) = tray.as_mut() {
            tray.show(&app.menu(), app.icon(), clicked);
        }
        *control_flow = if app.finished() {
            tracing::info!("quitting");
            ControlFlow::Exit
        } else {
            match app.wake_at() {
                Some(at) => ControlFlow::WaitUntil(at),
                None => ControlFlow::Wait,
            }
        };
    })
}
