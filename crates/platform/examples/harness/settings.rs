//! The settings window for the harness. It is never shown.
//!
//! `harness settings render <folder>` writes a PNG of every state in `settings_states.rs`.
//! `harness settings click [--refused]` clicks every control of the window and prints what each one sends.
//! With `--refused` the microphone and the clipboard are refused, so some controls are not the same.
//! `harness settings apps [--slow]` times the question of which of the open apps may be pasted into. It prints
//! times only, never the name of an app. `--slow` adds 20 ms to every answer.
//! `harness settings held <state> [<other>]` says how far what the window's layer holds for a state is from that
//! state's page, or from the other state's, painted afresh.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dhvani_core::settings_view::{SettingsClick, SettingsState, SettingsWindow};
use dhvani_core::{Access, KeySpec, Permission};
use dhvani_platform::mac::{permissions, settings};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};

#[path = "settings_states.rs"]
mod states;

pub(super) fn run(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    match args.get(1).map(String::as_str) {
        Some("render") => match args.get(2) {
            Some(folder) => render(mtm, Path::new(folder)),
            None => Err("settings render needs a folder".to_owned()),
        },
        Some("click") => click(mtm, has("--refused")),
        Some("held") => match args.get(2) {
            Some(name) => held(mtm, name, args.get(3).unwrap_or(name)),
            None => Err("settings held needs a state".to_owned()),
        },
        Some("apps") => {
            apps(has("--slow"));
            Ok(())
        }
        _ => Err("say settings render, click, held or apps".to_owned()),
    }
}

fn render(mtm: MainThreadMarker, folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    for (name, state) in states::states() {
        let file = folder.join(format!("settings-{name}.png"));
        let made = settings::render_png(mtm, &state, &file)?;
        println!(
            "settings-{name} {}x{} blue={}",
            made.width, made.height, made.blue
        );
    }
    Ok(())
}

/// The state of that name, refused what `refused` says.
fn state(name: &str, refused: bool) -> Result<SettingsState, String> {
    let found = states::states().into_iter().find(|s| s.0 == name);
    let mut state = found.ok_or_else(|| format!("no state {name}"))?.1;
    if refused {
        state.read_clipboard = Access::Denied;
        state.rows.retain(|row| row.title != "Microphone");
        state.cards.push(dhvani_core::settings_view::Notice {
            title: "Microphone".to_owned(),
            body: "macOS does not let Dhvani use it.".to_owned(),
            button: Some((
                "Show Me How…".to_owned(),
                SettingsClick::ShowMeHow {
                    what: Permission::Microphone,
                    adding: false,
                },
            )),
            bar: None,
        });
        state.try_box = None;
    }
    Ok(state)
}

/// The state, and how the words of what is clicked begin.
const CLICKS: [(&str, &str); 21] = [
    ("ready", "Follow a change"),
    ("ready", "Put back"),
    ("ready", "Leave out"),
    ("ready", "Open at login"),
    ("ready", "Telugu"),
    ("ready", "Add a language"),
    ("ready", "Edit dictionary"),
    ("ready", "Add Apps, Pasting"),
    ("ready", "What's new"),
    ("ready", "Licences"),
    ("ready", "Settings file"),
    ("ready", "Quit Dhvani"),
    ("attention", "Show Me How, Pasting"),
    ("attention", "Try Again, Hindi"),
    ("three-cards", "Show Me How, Microphone"),
    ("three-cards", "Download, Languages"),
    ("newer-files", "Update, 34 MB, Speech files"),
    ("press-to-paste", "Show Me How, Pasting"),
    ("clipboard-refused", "Put back"),
    ("clipboard-refused", "Show Me How, Put back"),
    ("notes", "Edit dictionary"),
];

/// The state, the words of a list, and the line to choose in it.
fn picks() -> Vec<(&'static str, &'static str, String)> {
    let label = |keys: &str| {
        keys.parse::<KeySpec>()
            .map(|k| k.label())
            .unwrap_or_default()
    };
    vec![
        ("ready", "Key, ", label("Alt+Shift+Space")),
        ("ready", "Key, ", label("RightOption")),
        ("ready", "Key, ", label("Fn")),
        ("ready", "Microphone, ", "Desk Microphone".to_owned()),
        ("ready", "Listen for, ", "Telugu Only".to_owned()),
        // The last of them: the ones before have boxes of their own.
        ("many-languages", "More languages", "اردو".to_owned()),
        (
            "three-cards",
            "Choose Another Key, Key",
            label("RightOption"),
        ),
        ("key-taken", "Choose Another Key, Key", label("Fn")),
        (
            "key-taken",
            "Choose Another Key, under Key",
            label("RightOption"),
        ),
    ]
}

fn click(mtm: MainThreadMarker, refused: bool) -> Result<(), String> {
    let heard: Rc<RefCell<Vec<SettingsClick>>> = Rc::default();
    let say = {
        let heard = heard.clone();
        move |click| heard.borrow_mut().push(click)
    };
    let mut window = settings::MacSettingsWindow::new(mtm, say);
    for (name, words) in CLICKS {
        let found = window.click_unseen(&state(name, refused)?, words);
        match heard.borrow_mut().pop() {
            Some(sent) if found => println!("{name} {words}: {sent:?}"),
            sent => println!("{name} {words}: nothing ({found}, {sent:?})"),
        }
    }
    for (name, words, line) in picks() {
        let found = window.pick_unseen(&state(name, refused)?, words, &line);
        match heard.borrow_mut().pop() {
            Some(sent) if found => println!("{name} {words} > {line}: {sent:?}"),
            sent => println!("{name} {words} > {line}: nothing ({found}, {sent:?})"),
        }
    }
    println!("shown: {}", window.is_shown());
    // Closing it from the program is not the person closing it.
    window.close();
    crate::mac::pump(mtm, 0.1);
    println!("after close: {} clicks", heard.borrow().len());
    Ok(())
}

fn held(mtm: MainThreadMarker, name: &str, other: &str) -> Result<(), String> {
    let mut window = settings::MacSettingsWindow::new(mtm, |_| {});
    let (differ, all) = window.held_against(&state(name, false)?, &state(other, false)?)?;
    window.close();
    println!("held: {differ} of {all} pixels differ");
    Ok(())
}

/// Each question is one for every app with a place in the Dock that is open.
fn apps(slow: bool) {
    let open = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .count();
    let ask = || {
        let from = Instant::now();
        let allowed = permissions::allowed_apps();
        if slow {
            std::thread::sleep(Duration::from_millis(20));
        }
        let took = from.elapsed();
        // Kept by nobody.
        drop(allowed);
        took.as_secs_f64() * 1000.0
    };
    println!("apps open: {open}");
    println!("first: {:.2} ms", ask());
    let mut later: Vec<f64> = (0..20).map(|_| ask()).collect();
    later.sort_by(f64::total_cmp);
    let at = |i: usize| later.get(i).copied().unwrap_or(f64::NAN);
    println!("later median: {:.2} ms", at(later.len() / 2));
    println!("later worst: {:.2} ms", at(later.len().saturating_sub(1)));
}
