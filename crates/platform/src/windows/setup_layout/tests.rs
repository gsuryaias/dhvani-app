use super::*;
use crate::windows::scene::colors;
use crate::windows::scene::testing::{DYES, Estimate, svg, texts};
use dhvani_core::Spoken;

fn choice(lang: Lang, name: &str, letter: &str, bytes: u64) -> LanguageChoice {
    LanguageChoice {
        lang,
        name: name.into(),
        letter: letter.into(),
        bytes,
        ticked: true,
        ready: false,
    }
}

fn chord() -> KeySpec {
    "Ctrl+Alt+Space".parse().unwrap()
}

fn state(step: SetupStep) -> SetupState {
    SetupState {
        step,
        languages: vec![
            choice(Lang::ENGLISH, "English", "A", 33_400_935),
            choice(Lang::TELUGU, "తెలుగు", "అ", 38_600_000),
            choice(Lang::HINDI, "हिन्दी", "अ", 31_845_582),
        ],
        helper_bytes: 5_900_000,
        download_bytes: 109_810_768,
        download: SetupDownload::NotStarted,
        hotkey: chord(),
        other_hotkeys: vec![
            KeySpec::Button(Button::RightControl),
            KeySpec::Button(Button::ControlMeta),
            chord(),
        ],
        hotkey_error: None,
        microphone: Access::Allowed,
        paste: Access::Allowed,
        paste_apps: Vec::new(),
        read_clipboard: Access::Allowed,
        restore_clipboard: true,
        practice: None,
        steps: Vec::new(),
        card: false,
        adding: false,
        listed_apps: Vec::new(),
        login: None,
        misplaced: false,
        missed_app: None,
        key_felt: false,
    }
}

fn draw(state: &SetupState) -> Screen {
    screen(state, false, &Estimate)
}

fn said(screen: &Screen) -> String {
    texts(&screen.shapes).join("|")
}

fn names(screen: &Screen) -> Vec<&str> {
    screen.controls.iter().map(|c| c.name.as_str()).collect()
}

fn action(screen: &Screen, name: &str) -> Action {
    screen
        .controls
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no control {name:?} in {:?}", names(screen)))
        .action
}

/// Every picture of the window that can come up.
fn every_screen() -> Vec<(SetupState, bool)> {
    let mut all = vec![(state(SetupStep::Languages), false)];
    let mut running = state(SetupStep::Languages);
    running.download = SetupDownload::Running {
        done: 90_000_000,
        total: 110_000_000,
        ready: vec![Lang::ENGLISH, Lang::TELUGU],
        next: Some(Lang::HINDI),
    };
    all.push((running, false));
    let mut stopped = state(SetupStep::Languages);
    stopped.download = SetupDownload::Stopped {
        done: 40_000_000,
        total: 110_000_000,
        error: DownloadError::Network("timed out".into()),
    };
    all.push((stopped, false));
    let mut many = state(SetupStep::Languages);
    for i in 0..9 {
        let mut more = choice(Lang::HINDI, "Another", "A", 30_000_000);
        more.ticked = i % 2 == 0;
        many.languages.push(more);
    }
    all.push((many, false));
    all.push((state(SetupStep::FirstWords), false));
    all.push((state(SetupStep::FirstWords), true));
    let mut refused = state(SetupStep::FirstWords);
    refused.hotkey_error = Some(HotkeyError::Taken(chord()));
    refused.practice = Some(Spoken::new("I will send the budget on Thursday."));
    all.push((refused, false));
    let mut denied = state(SetupStep::FirstWords);
    denied.microphone = Access::Denied;
    all.push((denied, false));
    all.push((state(SetupStep::Pasting), false));
    let mut single = state(SetupStep::FirstWords);
    single.hotkey = KeySpec::Button(Button::RightControl);
    all.push((single, false));
    all
}

#[test]
fn step_one_offers_the_languages_and_the_download() {
    let screen = draw(&state(SetupStep::Languages));
    assert!(said(&screen).contains("Step 1 of 3|What do you speak?"));
    assert!(
        said(&screen).contains("plus 6 MB to tell them apart. Nothing you say leaves this PC.")
    );
    assert_eq!(
        names(&screen),
        [
            "English, 33 megabytes, ticked",
            "Telugu, 39 megabytes, ticked",
            "Hindi, 32 megabytes, ticked",
            "More languages",
            "Download 110 MB",
        ]
    );
    assert_eq!(
        action(&screen, "Telugu, 39 megabytes, ticked"),
        Action::Send(SetupEvent::Tick(Lang::TELUGU, false))
    );
    assert_eq!(
        action(&screen, "Download 110 MB"),
        Action::Send(SetupEvent::Download)
    );
}

#[test]
fn nothing_ticked_cannot_be_downloaded() {
    let mut none = state(SetupStep::Languages);
    none.languages.iter_mut().for_each(|l| l.ticked = false);
    let screen = draw(&none);
    let primary = screen.controls.iter().find(|c| c.id == PRIMARY).unwrap();
    assert!(!primary.enabled);
}

#[test]
fn a_download_shows_what_is_ready_and_lets_the_user_go_on() {
    let (running, _) = every_screen().swap_remove(1);
    let screen = draw(&running);
    assert!(said(&screen).contains("English and Telugu are ready. Hindi is next."));
    assert!(said(&screen).contains("90 of 110 MB"));
    assert_eq!(names(&screen), ["Start Now", "Cancel"]);
    assert!(screen.controls.iter().all(|c| c.enabled));
    let mut first = running.clone();
    first.download = SetupDownload::Running {
        done: 1,
        total: 110_000_000,
        ready: vec![],
        next: Some(Lang::ENGLISH),
    };
    assert!(!draw(&first).controls[0].enabled, "nothing to start with");
}

#[test]
fn a_stopped_download_says_why_and_offers_another_try() {
    let (stopped, _) = every_screen().swap_remove(2);
    let screen = draw(&stopped);
    assert!(said(&screen).contains("The download stopped|Check your internet connection."));
    assert_eq!(
        action(&screen, "Try Again"),
        Action::Send(SetupEvent::RetryDownload)
    );
}

#[test]
fn step_two_shows_the_one_hotkey_and_takes_the_words() {
    let mut ready = state(SetupStep::FirstWords);
    let empty = draw(&ready);
    assert!(said(&empty).contains("Hold these keys, speak, let go.|Ctrl|Alt|Space"));
    assert!(said(&empty).contains("Try: రేపు మాట్లాడదాం."));
    assert_eq!(names(&empty), ["Choose another key", "Continue"]);
    ready.practice = Some(Spoken::new("hello"));
    ready.hotkey = KeySpec::Button(Button::RightControl);
    let filled = draw(&ready);
    assert!(said(&filled).contains("Hold this key, speak, let go.|Right Ctrl"));
    assert!(said(&filled).contains("hello"));
    assert!(!said(&filled).contains("Try:"));
}

#[test]
fn a_single_key_is_called_one_key_and_right_ctrl_offers_a_way_out() {
    let mut ready = state(SetupStep::FirstWords);
    let chord = said(&draw(&ready));
    assert!(chord.contains("double-tap the same keys."));
    assert!(!chord.contains("No right Ctrl key?"));

    ready.hotkey = KeySpec::Button(Button::ControlMeta);
    let pair = said(&draw(&ready));
    assert!(pair.contains("double-tap the same keys."));
    assert!(!pair.contains("No right Ctrl key?"));

    ready.hotkey = KeySpec::Button(Button::RightControl);
    let single = draw(&ready);
    assert!(said(&single).contains("double-tap the same key. Press once to finish."));
    assert!(said(&single).contains("No right Ctrl key? Choose another key."));
    // The button the line speaks of is there.
    assert_eq!(
        action(&single, "Choose another key"),
        Action::ChooseKey(true)
    );

    ready.hotkey = KeySpec::Button(Button::RightOption);
    let alt = said(&draw(&ready));
    assert!(alt.contains("double-tap the same key."));
    assert!(!alt.contains("No right Ctrl key?"));

    // Without another key to choose there is no button, so the line would lead nowhere.
    ready.hotkey = KeySpec::Button(Button::RightControl);
    ready.other_hotkeys = vec![ready.hotkey];
    assert!(!said(&draw(&ready)).contains("No right Ctrl key?"));
}

#[test]
fn choosing_another_key_lists_the_others_once() {
    let ready = state(SetupStep::FirstWords);
    assert_eq!(
        action(&draw(&ready), "Choose another key"),
        Action::ChooseKey(true)
    );
    let list = screen(&ready, true, &Estimate);
    assert_eq!(names(&list), ["Right Ctrl", "Ctrl+Win", "Back"]);
    assert_eq!(
        action(&list, "Ctrl+Win"),
        Action::UseKey(KeySpec::Button(Button::ControlMeta))
    );
}

#[test]
fn a_refused_key_is_said_and_the_old_one_stays() {
    let (refused, _) = every_screen().swap_remove(6);
    let screen = draw(&refused);
    assert!(said(&screen).contains("Another program uses Ctrl+Alt+Space."));
}

#[test]
fn a_closed_microphone_leads_to_its_settings() {
    let (denied, _) = every_screen().swap_remove(7);
    assert_eq!(
        action(&draw(&denied), "Open Microphone Settings"),
        Action::Send(SetupEvent::OpenSettings(Permission::Microphone))
    );
}

#[test]
fn step_three_has_the_box_and_done() {
    let mut last = state(SetupStep::Pasting);
    let screen = draw(&last);
    assert!(said(&screen).contains("press Ctrl+V."));
    assert_eq!(
        names(&screen),
        ["Put back what I had copied, ticked", "Done"]
    );
    assert_eq!(
        action(&screen, "Put back what I had copied, ticked"),
        Action::Send(SetupEvent::PutBackClipboard(false))
    );
    last.restore_clipboard = false;
    assert_eq!(
        action(&draw(&last), "Put back what I had copied, not ticked"),
        Action::Send(SetupEvent::PutBackClipboard(true))
    );
}

#[test]
fn controls_stay_apart_inside_the_window_with_their_own_ids() {
    for (state, choosing) in every_screen() {
        let screen = screen(&state, choosing, &Estimate);
        for (i, control) in screen.controls.iter().enumerate() {
            let r = control.rect;
            assert!(
                r.x >= PANEL && r.x + r.w <= WIDTH && r.y >= 0.0 && r.y + r.h <= HEIGHT,
                "{}: {r:?}",
                control.name
            );
            for other in &screen.controls[i + 1..] {
                let o = other.rect;
                assert_ne!(control.id, other.id, "{}", other.name);
                let apart =
                    r.x + r.w <= o.x || o.x + o.w <= r.x || r.y + r.h <= o.y || o.y + o.h <= r.y;
                assert!(apart, "{} covers {}", control.name, other.name);
            }
        }
        let inside = screen.controls.iter().flat_map(|c| &c.shapes);
        for shape in screen.shapes.iter().chain(inside) {
            for color in colors(shape) {
                assert!(DYES.contains(&color.alpha(255)), "{color:?}");
            }
        }
    }
}

#[test]
fn the_window_shrinks_to_fit_a_small_screen() {
    // A 1366 by 768 laptop at 125 %: the taskbar leaves 728 rows, the title bar takes 39.
    let scale = window_scale(1.25, (1366, 728), (16, 39));
    assert!((scale - (728.0 - 39.0) / 640.0).abs() < 1e-6);
    assert_eq!(window_scale(1.5, (3840, 2100), (16, 45)), 1.5);
    assert_eq!(window_scale(2.0, (100, 100), (16, 45)), 0.5);
}

#[test]
fn sizes_are_rounded_to_whole_megabytes() {
    assert_eq!(megabytes(109_810_768), 110);
    assert_eq!(megabytes(499_999), 0);
    assert_eq!(megabytes(500_000), 1);
}

/// `DHVANI_PICTURES=<folder> cargo test -p dhvani-platform -- --ignored pictures`
#[test]
#[ignore = "writes files for a person to look at"]
fn pictures() {
    let folder = std::env::var("DHVANI_PICTURES").unwrap();
    for (i, (state, choosing)) in every_screen().into_iter().enumerate() {
        let screen = screen(&state, choosing, &Estimate);
        let mut shapes = screen.shapes;
        for control in screen.controls {
            shapes.extend(Place::at(control.rect.x, control.rect.y).shapes(control.shapes));
        }
        std::fs::write(
            format!("{folder}/setup{i}.svg"),
            svg(WIDTH, HEIGHT, &shapes),
        )
        .unwrap();
    }
}
