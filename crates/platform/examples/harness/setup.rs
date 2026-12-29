//! The setup window for the harness: every view of it, for `harness render`, the buttons that `harness window`
//! clicks, and `harness guide` for the card the guide through the permissions turns into.
//!
//! `harness guide render <folder>` writes a PNG of every state of the card.
//! `harness guide clicks` clicks the card's buttons without showing it, and prints what they send.
//! `harness guide apps` times the question about the running apps, and `redraw` the laying out of a new state.
//! `harness guide window [--spoil level|middle|clock|front]` puts the real card on the screen for a few seconds,
//! with made-up answers, and reports what its window does and what its own clock notices. It takes no focus,
//! except when `front` asks it to, so that a check can see that it would notice.
//! `harness guide weigh [--card] [--in-place]` shows the window, or the card, redraws it, closes it, and says what
//! each step added to the memory. It takes no focus. `--in-place` draws it by views of its own, as first built.
//! `harness guide held <state> <against>` says how far what the window holds for one state is from the picture of
//! another, and `guide read` prints what VoiceOver reads in every view and card, and the Tab order (it shows each).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use dhvani_core::{
    Access, AppId, DownloadError, Event, EventSender, HotkeyError, KeySpec, Lang, LanguageChoice,
    Permissions, SetupDownload, SetupEvent, SetupState, SetupStep, SetupWindow, Spoken,
};
use dhvani_platform::mac::{extras, permissions, report, setup};
use dhvani_platform::{InTheWay, LanguageTrouble};
use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

use crate::mac::{footprint, footprint_peak, pause, pump};

/// The view, and how the label of the button to click on it begins.
pub(super) const CLICKS: [(&str, &str); 21] = [
    ("1-languages", "Hindi"),
    ("1-languages", "Download"),
    ("1-downloading", "Start Now"),
    ("1-stopped", "Try Again"),
    ("2-microphone", "Not now"),
    ("2-microphone", "Allow Microphone"),
    ("2-microphone-allowed", "Continue"),
    ("2-no-microphone", "Open Microphone Settings"),
    ("2-first-words", "Continue"),
    ("3-pasting", "I will press"),
    ("3-pasting", "Open System Settings"),
    ("3-allowed", "Continue"),
    ("3-clipboard", "Not now"),
    ("3-clipboard", "Keep My Copy"),
    ("3-clipboard-off", "Open Clipboard Settings"),
    ("4-ready", "Open Dhvani when"),
    ("4-ready", "Add more apps"),
    ("4-ready", "Done"),
    ("4-not-ready", "Open Microphone Settings"),
    ("4-not-ready", "Not now"),
    ("3-clipboard-on", "Continue"),
];

fn language(lang: Lang, name: &str, letter: &str, megabytes: u64) -> LanguageChoice {
    LanguageChoice {
        lang,
        name: name.to_owned(),
        letter: letter.to_owned(),
        bytes: megabytes * 1_000_000,
        ticked: true,
        ready: false,
    }
}

const STEPS: [SetupStep; 4] = [
    SetupStep::Languages,
    SetupStep::Microphone,
    SetupStep::FirstWords,
    SetupStep::Pasting,
];

/// A key written out: the pictures do not rest on what the default is.
fn key(text: &str) -> KeySpec {
    // Every text here is one of ours and parses.
    text.parse().unwrap_or_default()
}

fn start() -> SetupState {
    SetupState {
        step: SetupStep::Languages,
        languages: vec![
            language(Lang::ENGLISH, "English", "A", 33),
            language(Lang::TELUGU, "తెలుగు", "అ", 39),
            language(Lang::HINDI, "हिन्दी", "अ", 32),
        ],
        helper_bytes: 6_000_000,
        download_bytes: 110_000_000,
        download: SetupDownload::NotStarted,
        hotkey: key("RightOption"),
        other_hotkeys: ["Fn", "Alt+Shift+Space", "Ctrl+Shift+Space", "Alt+Shift+D"]
            .into_iter()
            .map(key)
            .collect(),
        hotkey_error: None,
        microphone: Access::NotAsked,
        paste: Access::NotAsked,
        paste_apps: Vec::new(),
        read_clipboard: Access::NotAsked,
        restore_clipboard: true,
        practice: None,
        steps: STEPS.to_vec(),
        card: false,
        adding: false,
        listed_apps: Vec::new(),
        login: Some(false),
        misplaced: false,
        missed_app: None,
        key_felt: false,
    }
}

fn names(apps: &[&str]) -> Vec<String> {
    apps.iter().map(|a| (*a).to_owned()).collect()
}

/// Every view of the big window, with a name for its picture.
pub(super) fn views() -> Vec<(&'static str, SetupState)> {
    let heard = SetupState {
        microphone: Access::Allowed,
        ..start()
    };
    let microphone = SetupState {
        step: SetupStep::Microphone,
        ..start()
    };
    let words = SetupState {
        step: SetupStep::FirstWords,
        ..heard.clone()
    };
    let pasting = SetupState {
        step: SetupStep::Pasting,
        ..heard.clone()
    };
    let allowed = SetupState {
        paste: Access::Allowed,
        paste_apps: names(&["Mail", "Notes"]),
        ..pasting.clone()
    };
    let mut steps = STEPS.to_vec();
    steps.push(SetupStep::Clipboard);
    let clipboard = SetupState {
        step: SetupStep::Clipboard,
        steps,
        ..allowed.clone()
    };
    let ready = SetupState {
        step: SetupStep::Ready,
        paste_apps: names(&["Notes"]),
        ..allowed.clone()
    };
    let mut many = start();
    many.languages = (0..23)
        .map(|i| {
            let mut card = many.languages[i % 3].clone();
            card.ticked = i < 3;
            card
        })
        .collect();
    vec![
        ("1-languages", start()),
        (
            "1-misplaced",
            SetupState {
                misplaced: true,
                ..start()
            },
        ),
        (
            "1-downloading",
            SetupState {
                download: SetupDownload::Running {
                    done: 90_000_000,
                    total: 110_000_000,
                    ready: vec![Lang::ENGLISH, Lang::TELUGU],
                    next: Some(Lang::HINDI),
                },
                ..start()
            },
        ),
        (
            "1-stopped",
            SetupState {
                download: SetupDownload::Stopped {
                    done: 90_000_000,
                    total: 110_000_000,
                    error: DownloadError::Network("the server's name was not found".into()),
                },
                ..start()
            },
        ),
        (
            "1-stopped-server",
            SetupState {
                download: SetupDownload::Stopped {
                    done: 90_000_000,
                    total: 110_000_000,
                    error: DownloadError::Network("the server answered 404".into()),
                },
                ..start()
            },
        ),
        ("1-many", many),
        ("2-microphone", microphone.clone()),
        (
            "2-microphone-allowed",
            SetupState {
                microphone: Access::Allowed,
                ..microphone.clone()
            },
        ),
        (
            "2-microphone-off",
            SetupState {
                microphone: Access::Denied,
                ..microphone
            },
        ),
        ("2-first-words", words.clone()),
        (
            "2-first-words-felt",
            SetupState {
                key_felt: true,
                ..words.clone()
            },
        ),
        (
            "2-first-words-fn",
            SetupState {
                hotkey: key("Fn"),
                ..words.clone()
            },
        ),
        (
            "2-first-words-keys",
            SetupState {
                hotkey: key("Alt+Shift+Space"),
                ..words.clone()
            },
        ),
        ("2-english-only", {
            let mut one = words.clone();
            for card in &mut one.languages {
                card.ticked = card.lang == Lang::ENGLISH;
            }
            one
        }),
        (
            "2-said",
            SetupState {
                practice: Some(Spoken::new(
                    "రేపు ఉదయం మాట్లాడదాం. कल सुबह बात करेंगे। Please send the report by tomorrow \
                     morning, and tell them we will talk about the budget after lunch.",
                )),
                hotkey_error: Some(HotkeyError::Taken(key("Ctrl+Alt+Space"))),
                key_felt: true,
                ..words.clone()
            },
        ),
        (
            "2-no-microphone",
            SetupState {
                microphone: Access::Denied,
                ..words
            },
        ),
        ("3-pasting", pasting.clone()),
        (
            "3-missed",
            SetupState {
                paste: Access::Allowed,
                missed_app: Some("Notes".into()),
                ..pasting
            },
        ),
        ("3-allowed", allowed),
        ("3-clipboard", clipboard.clone()),
        (
            "3-clipboard-on",
            SetupState {
                read_clipboard: Access::Allowed,
                ..clipboard.clone()
            },
        ),
        (
            "3-clipboard-off",
            SetupState {
                read_clipboard: Access::Denied,
                ..clipboard
            },
        ),
        (
            "4-ready",
            SetupState {
                key_felt: true,
                ..ready.clone()
            },
        ),
        ("4-ready-unfelt", ready.clone()),
        (
            "4-ready-skipped",
            SetupState {
                paste: Access::NotAsked,
                paste_apps: Vec::new(),
                login: Some(true),
                key_felt: true,
                ..ready.clone()
            },
        ),
        (
            "4-ready-listed",
            SetupState {
                key_felt: true,
                listed_apps: names(&["Notes", "Mail"]),
                paste_apps: Vec::new(),
                ..ready.clone()
            },
        ),
        (
            "4-not-ready",
            SetupState {
                microphone: Access::Denied,
                paste_apps: Vec::new(),
                listed_apps: names(&["Notes"]),
                ..ready.clone()
            },
        ),
        (
            "4-ready-kept-key",
            SetupState {
                hotkey_error: Some(HotkeyError::Taken(key("Ctrl+Alt+Space"))),
                key_felt: true,
                ..ready.clone()
            },
        ),
        (
            "4-not-ready-key",
            SetupState {
                hotkey: key("Alt+Shift+Space"),
                hotkey_error: Some(HotkeyError::Taken(key("Alt+Shift+Space"))),
                ..ready
            },
        ),
    ]
}

/// Pages with something in the way of talking that the state alone has no room for, to look at.
pub(super) fn hindered() -> Vec<(&'static str, SetupState, InTheWay)> {
    let ready = SetupState {
        step: SetupStep::Ready,
        microphone: Access::Allowed,
        paste: Access::Allowed,
        paste_apps: names(&["Mail", "Notes"]),
        login: Some(false),
        ..start()
    };
    let words = SetupState {
        step: SetupStep::FirstWords,
        ..ready.clone()
    };
    let language = |words: &str, button: &str, event, writes: bool| InTheWay {
        microphone: None,
        language: Some(LanguageTrouble {
            words: words.to_owned(),
            button: Some((button.to_owned(), event)),
            writes,
            still: writes.then(|| "You can still talk: hold Right Option.".to_owned()),
        }),
    };
    let none = InTheWay {
        microphone: Some("No microphone is connected.".to_owned()),
        language: None,
    };
    let again = SetupEvent::RetryDownload;
    let broken = language(
        "English needs downloading again.",
        "Try Again",
        again,
        false,
    );
    let part = language("Hindi needs downloading again.", "Try Again", again, true);
    let absent = language(
        "No language is downloaded.",
        "Download\u{2026}",
        SetupEvent::Download,
        false,
    );
    vec![
        ("no-microphone", ready.clone(), none.clone()),
        ("no-microphone-words", words.clone(), none),
        ("language-broken", ready.clone(), broken.clone()),
        ("language-broken-words", words.clone(), broken),
        ("language-part", ready.clone(), part.clone()),
        ("language-part-words", words, part),
        ("language-absent", ready, absent),
    ]
}

/// One state of the card, with the macOS it is drawn for and the room it has.
struct Card {
    name: &'static str,
    state: SetupState,
    version: (u32, u32, u32),
    height: f64,
}

fn cards() -> Vec<Card> {
    let waiting = SetupState {
        step: SetupStep::Pasting,
        microphone: Access::Allowed,
        card: true,
        ..start()
    };
    let yes = SetupState {
        paste: Access::Allowed,
        ..waiting.clone()
    };
    let listed = SetupState {
        listed_apps: names(&["Mail", "Notes"]),
        ..yes.clone()
    };
    let adding = SetupState {
        adding: true,
        ..listed.clone()
    };
    let new = (27, 3, 0);
    let card = |name, state: &SetupState, version| Card {
        name,
        state: state.clone(),
        version,
        height: 738.0,
    };
    vec![
        card("waiting", &waiting, new),
        card("listed", &listed, new),
        card("nearly", &yes, new),
        card(
            "pasted",
            &SetupState {
                paste_apps: names(&["Notes"]),
                ..listed.clone()
            },
            new,
        ),
        card(
            "missed",
            &SetupState {
                missed_app: Some("Notes".into()),
                ..listed.clone()
            },
            new,
        ),
        card(
            "missed-unallowed",
            &SetupState {
                missed_app: Some("Notes".into()),
                ..waiting.clone()
            },
            new,
        ),
        card("adding", &adding, new),
        card(
            "adding-missed",
            &SetupState {
                missed_app: Some("Notes".into()),
                ..adding.clone()
            },
            new,
        ),
        card(
            "long-names",
            &SetupState {
                listed_apps: names(&[
                    "A Rather Long Application Name Indeed",
                    "Another Very Long Application Name",
                    "And A Third Long Application Name",
                    "Four",
                    "Five",
                ]),
                ..yes.clone()
            },
            new,
        ),
        card(
            "no-microphone",
            &SetupState {
                microphone: Access::Denied,
                ..listed.clone()
            },
            new,
        ),
        Card {
            name: "low-screen",
            state: listed.clone(),
            version: new,
            height: 560.0,
        },
        card("before-27", &waiting, (13, 6, 0)),
        card("before-27-allowed", &yes, (13, 6, 0)),
        card("27-0", &waiting, (27, 0, 0)),
        Card {
            name: "short-screen",
            state: waiting,
            version: new,
            height: 700.0,
        },
    ]
}

fn render(mtm: MainThreadMarker, folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    for card in cards() {
        let file = folder.join(format!("card-{}.png", card.name));
        let made = setup::render_as(
            mtm,
            &card.state,
            &Default::default(),
            card.version,
            card.height,
            &file,
        )?;
        println!(
            "card-{} {}x{} blue={}",
            card.name, made.width, made.height, made.blue
        );
    }
    // The card with nothing that could be heard.
    let file = folder.join("card-not-connected.png");
    let way = InTheWay {
        microphone: Some("No microphone is connected.".to_owned()),
        language: None,
    };
    let state = cards().swap_remove(1).state;
    let made = setup::render_as(mtm, &state, &way, (27, 3, 0), 738.0, &file)?;
    println!(
        "card-not-connected {}x{} blue={}",
        made.width, made.height, made.blue
    );
    Ok(())
}

/// A window that keeps what it sends.
/// How far what the window's layer holds for `state` is from the picture of `against`. No window is shown.
fn held(mtm: MainThreadMarker, state: &str, against: &str) -> Result<(), String> {
    let all: Vec<_> = views()
        .into_iter()
        .chain(cards().into_iter().map(|c| (c.name, c.state)))
        .collect();
    let find = |name: &str| {
        all.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, state)| state)
            .ok_or_else(|| format!("no state {name}"))
    };
    let (mut window, _heard) = window_with_ears(mtm);
    let (differ, of) = window.held_against(find(state)?, find(against)?)?;
    println!("held: {differ} of {of}");
    Ok(())
}

/// What the accessibility server says of the window that shows each view and card, which is what VoiceOver
/// reads, and the order the Tab key takes. The windows are shown, without asking to be in front.
fn read_out(mtm: MainThreadMarker) -> Result<(), String> {
    if report::screen_locked() {
        println!("screen locked: yes");
        return Ok(());
    }
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    NSApplication::sharedApplication(mtm).finishLaunching();
    pump(mtm, 0.3);
    let all: Vec<_> = views()
        .into_iter()
        .chain(cards().into_iter().map(|c| (c.name, c.state)))
        .collect();
    for (name, state) in &all {
        autoreleasepool(|_| {
            let (mut window, _heard) = window_with_ears(mtm);
            window.stay_behind();
            window.open(state);
            pump(mtm, 0.15);
            println!("== {name} {}", state.card);
            for line in accessibility::of_this_process() {
                println!("{line}");
            }
            for label in window.tab_order() {
                println!("tab: {label}");
            }
            window.close();
        });
    }
    Ok(())
}

/// What the accessibility server says of this process's own windows.
mod accessibility {
    use std::ptr::NonNull;

    use objc2_application_services::{AXError, AXUIElement};
    use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};

    pub(super) fn of_this_process() -> Vec<String> {
        let mut lines = Vec::new();
        // SAFETY: any process identifier may be asked about; ours is one.
        let app = unsafe { AXUIElement::new_application(libc::getpid()) };
        // SAFETY: a time in seconds, on an element just made.
        unsafe { app.set_messaging_timeout(5.0) };
        for window in children(&app, "AXWindows") {
            walk(&window, 0, &mut lines);
        }
        lines
    }

    fn walk(element: &AXUIElement, depth: usize, lines: &mut Vec<String>) {
        let text = |name: &str| {
            attribute(element, name)
                .and_then(|v| v.downcast::<CFString>().ok())
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        lines.push(format!(
            "{}{} {:?} {:?}",
            "  ".repeat(depth),
            text("AXRole"),
            text("AXTitle"),
            text("AXDescription"),
        ));
        if depth < 6 {
            for child in children(element, "AXChildren") {
                walk(&child, depth + 1, lines);
            }
        }
    }

    fn attribute(element: &AXUIElement, name: &str) -> Option<CFRetained<CFType>> {
        let name = CFString::from_str(name);
        let mut out: *const CFType = std::ptr::null();
        // SAFETY: `out` is a place for one reference, which the call fills with an owned one or leaves alone.
        let done = unsafe { element.copy_attribute_value(&name, NonNull::from(&mut out)) };
        if done != AXError::Success {
            return None;
        }
        // SAFETY: on success the reference is ours to release (the Copy rule).
        NonNull::new(out.cast_mut()).map(|p| unsafe { CFRetained::from_raw(p) })
    }

    fn children(element: &AXUIElement, name: &str) -> Vec<CFRetained<AXUIElement>> {
        let Some(array) = attribute(element, name).and_then(|v| v.downcast::<CFArray>().ok())
        else {
            return Vec::new();
        };
        // SAFETY: the two attributes asked for here hold arrays of elements.
        let array = unsafe { CFRetained::cast_unchecked::<CFArray<AXUIElement>>(array) };
        (0..array.len()).filter_map(|i| array.get(i)).collect()
    }
}

/// Shows the guide's window, or its card, redraws it twenty times as words would come into it, closes it, and
/// prints what each of these weighs. The window is shown without asking to be in front, so the keyboard stays
/// where it is.
fn weigh(mtm: MainThreadMarker, card: bool, in_place: bool) -> Result<(), String> {
    if report::screen_locked() {
        println!("screen locked: yes");
        return Ok(());
    }
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    pause(0.3);
    let states: Vec<SetupState> = if card {
        cards()
            .into_iter()
            .filter(|c| ["waiting", "listed"].contains(&c.name))
            .map(|c| c.state)
            .collect()
    } else {
        views()
            .into_iter()
            .filter(|(name, _)| ["2-first-words", "2-said"].contains(name))
            .map(|(_, state)| state)
            .collect()
    };
    let [first, second] = &states[..] else {
        return Err("two states were not found".to_owned());
    };
    let before = footprint()?;
    let (mut window, _heard) = window_with_ears(mtm);
    window.stay_behind();
    if in_place {
        window.spoil(setup::Spoil::InPlace);
    }
    let front_before = front(mtm);
    autoreleasepool(|_| {
        window.open(first);
        pump(mtm, 0.5);
    });
    let open = footprint()?;
    let mut most = open;
    let mut held = Vec::new();
    for turn in 1..=20 {
        autoreleasepool(|_| {
            let from = Instant::now();
            window.update(if turn % 2 == 0 { first } else { second });
            window.settle();
            held.push(from.elapsed().as_secs_f64() * 1000.0);
            pump(mtm, 0.15);
        });
        most = most.max(footprint()?);
    }
    let shown = window.is_shown();
    autoreleasepool(|_| {
        window.close();
        pump(mtm, 1.0);
    });
    let after = footprint()?;
    for _ in 0..5 {
        autoreleasepool(|_| {
            window.open(first);
            pump(mtm, 0.3);
            window.close();
            pump(mtm, 0.3);
        });
    }
    autoreleasepool(|_| pump(mtm, 0.5));
    let again = footprint()?;
    // The first redraw sets up what the later ones reuse, so it is given apart.
    let first_held = held.remove(0);
    held.sort_by(f64::total_cmp);
    println!("shown: {shown}");
    println!("front app unchanged: {}", front(mtm) == front_before);
    println!(
        "a redraw held the main thread: the first {first_held:.1} ms, those after it {:.1} ms in the middle and {:.1} ms at most",
        held[held.len() / 2],
        held[held.len() - 1]
    );
    println!("before opening: {before:.0} MB");
    println!("added while open: {:.0} MB", open - before);
    println!(
        "added at the highest of 20 redraws: {:.0} MB",
        most - before
    );
    println!(
        "added at the highest the system saw: {:.0} MB",
        footprint_peak()? - before
    );
    println!("left after closing: {:.0} MB", after - before);
    println!("left after five more openings: {:.0} MB", again - before);
    Ok(())
}

fn window_with_ears(mtm: MainThreadMarker) -> (setup::MacSetupWindow, Arc<Mutex<Vec<Event>>>) {
    let heard: Arc<Mutex<Vec<Event>>> = Arc::default();
    let events: EventSender = {
        let heard = heard.clone();
        Arc::new(move |event| {
            if let Ok(mut heard) = heard.lock() {
                heard.push(event);
            }
        })
    };
    (setup::MacSetupWindow::new(mtm, events), heard)
}

fn taken(heard: &Mutex<Vec<Event>>) -> Vec<SetupEvent> {
    heard.lock().map_or_else(
        |_| Vec::new(),
        |mut heard| {
            heard
                .drain(..)
                .filter_map(|event| match event {
                    Event::Setup(event) => Some(event),
                    _ => None,
                })
                .collect()
        },
    )
}

/// The card's state, and how the label of each button on it begins.
const CARD_CLICKS: [(&str, &str); 17] = [
    ("waiting", "I will press"),
    ("waiting", "Open the page again"),
    ("waiting", "Close"),
    ("listed", "Open the page again"),
    ("listed", "Continue"),
    ("listed", "Close"),
    ("nearly", "Continue"),
    ("pasted", "Continue"),
    ("missed", "Continue"),
    ("missed-unallowed", "I will press"),
    ("missed-unallowed", "Open the page again"),
    ("adding", "Open the page again"),
    ("adding", "Done"),
    ("adding", "Close"),
    ("adding-missed", "Done"),
    ("before-27", "I will press"),
    ("before-27-allowed", "Continue"),
];

fn clicks(mtm: MainThreadMarker, spoil_allowed: bool) -> Result<(), String> {
    let (mut window, heard) = window_with_ears(mtm);
    let states = cards();
    for (name, label) in CARD_CLICKS {
        let card = states
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("no card {name}"))?;
        let mut state = card.state.clone();
        if spoil_allowed {
            state.paste = Access::Allowed;
            state.listed_apps = names(&["Notes"]);
        }
        let found = window.click_unseen(&state, label);
        let sent = taken(&heard).pop();
        match sent {
            Some(event) if found => println!("{name} {label}: {event:?}"),
            other => println!("{name} {label}: nothing ({found}, {other:?})"),
        }
    }
    println!("shown: {}", window.is_shown());
    Ok(())
}

/// How long a changed state takes to lay out on the main thread, painting aside. No window is shown.
fn redraw_times(mtm: MainThreadMarker) {
    let (mut window, _heard) = window_with_ears(mtm);
    let cards = cards().into_iter().map(|c| (c.name, c.state));
    let views = views()
        .into_iter()
        .filter(|(name, _)| ["2-microphone", "4-ready"].contains(name));
    let all: Vec<_> = cards
        .filter(|(name, _)| ["waiting", "listed"].contains(name))
        .chain(views)
        .collect();
    for turn in 1..=3 {
        for (name, state) in &all {
            let from = Instant::now();
            // No button says this, so nothing is clicked: only the drawing is made.
            window.click_unseen(state, "no such button");
            let ms = from.elapsed().as_secs_f64() * 1000.0;
            println!("turn {turn} {name}: {ms:.2} ms");
        }
    }
}

/// Which app is in front, and whether it is this one.
fn front(mtm: MainThreadMarker) -> (Option<i32>, bool) {
    (
        extras::front_app().map(|(_, pid)| pid),
        NSApplication::sharedApplication(mtm).isActive(),
    )
}

fn on_screen(mtm: MainThreadMarker, spoil: Option<&str>) -> Result<(), String> {
    if report::screen_locked() {
        println!("screen locked: yes");
        return Ok(());
    }
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    pause(0.3);
    let before = front(mtm);
    let (mut window, heard) = window_with_ears(mtm);
    if spoil == Some("clock") {
        window.spoil(setup::Spoil::Clock);
    }
    let waiting = cards()
        .into_iter()
        .find(|c| c.name == "waiting")
        .ok_or("no card")?
        .state;
    window.open(&waiting);
    match spoil {
        Some("level") => window.spoil(setup::Spoil::Level),
        Some("middle") => window.spoil(setup::Spoil::Middle),
        _ => {}
    }
    pump(mtm, 0.3);
    if spoil == Some("front") {
        // Only for a check of the check: this takes the focus from whatever is in front.
        NSApplication::sharedApplication(mtm).activate();
        pump(mtm, 0.5);
    }
    let Some(card) = window.card_window() else {
        println!("card: none");
        return Ok(());
    };
    // NSFloatingWindowLevel.
    println!("above other windows: {}", card.level >= 3);
    let [x, y, w, h] = card.frame;
    let [sx, sy, sw, sh] = card.screen;
    println!("size: {w:.0}x{h:.0}");
    println!("at the right edge: {}", (sx + sw - (x + w)).abs() <= 25.0);
    println!(
        "inside the screen: {}",
        x >= sx && y >= sy && y + h <= sy + sh
    );
    println!("is typed into: {}", card.key);
    println!("can be dragged: {}", card.drags);
    println!("front app unchanged: {}", front(mtm) == before);
    println!(
        "says it is waiting: {}",
        card.words.contains("This card notices by itself.")
    );

    // The person allows it in System Settings: nothing tells the window, only its own clock can.
    let allowed = SetupState {
        paste: Access::Allowed,
        listed_apps: names(&["Notes"]),
        ..waiting
    };
    let mut noticed = false;
    for _ in 0..35 {
        pump(mtm, 0.1);
        if taken(&heard).contains(&SetupEvent::Look) {
            window.update(&allowed);
        }
        if window
            .card_window()
            .is_some_and(|c| c.words.contains("macOS lists Notes as allowed."))
        {
            noticed = true;
            break;
        }
    }
    println!("noticed by itself: {noticed}");

    // A click as the mouse makes it, on a card of an app that is not in front.
    taken(&heard);
    let pressed = window.click_card_by_mouse("Continue") || window.click_card_by_mouse("I will");
    pump(mtm, 0.3);
    let sent: Vec<SetupEvent> = taken(&heard)
        .into_iter()
        .filter(|e| *e != SetupEvent::Look)
        .collect();
    println!(
        "a click sends: {}",
        if pressed && sent.len() == 1 {
            format!("{:?}", sent[0])
        } else {
            format!("nothing ({pressed}, {sent:?})")
        }
    );
    println!(
        "front app unchanged after the click: {}",
        front(mtm) == before
    );

    let closed = window.click_card_by_mouse("Close");
    pump(mtm, 0.3);
    let sent: Vec<SetupEvent> = taken(&heard)
        .into_iter()
        .filter(|e| *e != SetupEvent::Look)
        .collect();
    println!(
        "the close button sends: {}",
        if closed && sent == [SetupEvent::Closed] {
            "Closed".to_owned()
        } else {
            format!("nothing ({closed}, {sent:?})")
        }
    );
    println!("shown after closing: {}", window.is_shown());
    pump(mtm, 1.5);
    println!("ticks after closing: {}", taken(&heard).len());
    Ok(())
}

pub(super) fn guide(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    match args.get(1).map(String::as_str) {
        Some("render") => match args.get(2) {
            Some(folder) => render(mtm, Path::new(folder)),
            None => Err("guide render needs a folder".to_owned()),
        },
        Some("clicks") => clicks(mtm, has("--allowed")),
        Some("window") => {
            let spoil = args
                .iter()
                .position(|a| a == "--spoil")
                .and_then(|i| args.get(i + 1));
            on_screen(mtm, spoil.map(String::as_str))
        }
        Some("apps") => {
            // How long the guide's question about the running apps takes. No name is printed.
            for turn in 1..=3 {
                let from = Instant::now();
                let found = permissions::allowed_apps().len();
                let ms = from.elapsed().as_secs_f64() * 1000.0;
                println!("turn {turn}: {ms:.2} ms, {found} apps");
            }
            // What asking about one app again costs, as is done for each app a paste has proven.
            let one = AppId("com.apple.finder".to_owned());
            for turn in 1..=3 {
                let from = Instant::now();
                let report = permissions::MacPermissions.check(Some(&one));
                let ms = from.elapsed().as_secs_f64() * 1000.0;
                println!("one app, turn {turn}: {ms:.2} ms, {:?}", report.paste);
            }
            Ok(())
        }
        Some("redraw") => {
            redraw_times(mtm);
            Ok(())
        }
        Some("weigh") => weigh(mtm, has("--card"), has("--in-place")),
        Some("read") => read_out(mtm),
        Some("held") => match (args.get(2), args.get(3)) {
            (Some(state), Some(against)) => held(mtm, state, against),
            _ => Err("guide held needs two states".to_owned()),
        },
        _ => Err("say guide render, clicks, window, apps, redraw, weigh, read or held".to_owned()),
    }
}
