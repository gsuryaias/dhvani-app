//! What the setup window shows, after design/screens/4 to 7: its wording, where things are, and what each
//! button sends. No Windows calls.
//!
//! Step 3 differs from the Mac's: Windows asks for no permission to paste, so it only says where pasting is
//! refused and offers the box "Put back what I had copied".

use dhvani_core::{
    Access, Button, DownloadError, HotkeyError, Key, KeySpec, KeyStyle, Lang, LanguageChoice,
    Permission, SetupDownload, SetupEvent, SetupState, SetupStep,
};

use super::kalam;
use super::pill::heard;
use super::scene::{
    Align, CARD, COTTON, Font, INK, MADDER, MUTED, Measure, PAPER, Place, RULE, Rect, SHEET, Shape,
    Stroke, WHITE, point, regular, semibold,
};
use super::tree::tree;

pub const WIDTH: f32 = 960.0;
pub const HEIGHT: f32 = 640.0;
const PANEL: f32 = 340.0;
/// The column of words and buttons.
const LEFT: f32 = PANEL + 56.0;
const COLUMN: f32 = WIDTH - LEFT - 56.0;
const BUTTON_TOP: f32 = HEIGHT - 44.0 - BUTTON_HEIGHT;
const BUTTON_HEIGHT: f32 = 52.0;

/// Ids of the controls. They stay the same while a control means the same, so that focus can be kept.
const PRIMARY: u16 = 10;
const SECONDARY: u16 = 11;
const PUT_BACK: u16 = 12;
const CARDS: u16 = 100;
const KEYS: u16 = 200;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Send(SetupEvent),
    /// Send `UseHotkey` and go back from the list of keys.
    UseKey(KeySpec),
    /// Open or close the list of keys.
    ChooseKey(bool),
}

/// A button, a card or the box: something to click or to reach with the Tab key.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub id: u16,
    pub rect: Rect,
    /// What a screen reader says.
    pub name: String,
    /// Drawn with the control's top left corner as the origin.
    pub shapes: Vec<Shape>,
    pub action: Action,
    pub enabled: bool,
}

#[derive(Clone, Default, PartialEq)]
pub struct Screen {
    pub shapes: Vec<Shape>,
    pub controls: Vec<Control>,
}

/// Says nothing of what is on the screen: the practice box holds what the user said.
impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screen")
            .field("shapes", &self.shapes.len())
            .field("controls", &self.controls.len())
            .finish()
    }
}

/// Sizes of packs are shown in millions of bytes, rounded.
pub fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

/// How many pixels to the unit, so that the window fits: the screen's own scale if there is room. `work` is the
/// free area of the screen and `frame` what the title bar and borders add, in pixels.
pub fn window_scale(dpi_scale: f32, work: (i32, i32), frame: (i32, i32)) -> f32 {
    let fits = ((work.0 - frame.0) as f32 / WIDTH).min((work.1 - frame.1) as f32 / HEIGHT);
    dpi_scale.min(fits).max(0.5)
}

fn words(rect: Rect, text: impl Into<String>, font: Font, color: super::scene::Color) -> Shape {
    Shape::Text {
        rect,
        text: text.into(),
        font,
        color,
        align: Align::Left,
        wrap: false,
    }
}

fn paragraph(rect: Rect, text: impl Into<String>, size: f32) -> Shape {
    Shape::Text {
        rect,
        text: text.into(),
        font: regular(size),
        color: MUTED,
        align: Align::Left,
        wrap: true,
    }
}

fn panel(rect: Rect, radius: f32, fill: super::scene::Color, line: super::scene::Color) -> Shape {
    Shape::Box {
        rect,
        radius,
        fill: Some(fill),
        stroke: Some(Stroke {
            color: line,
            width: 2.0,
        }),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Go,
    Other,
}

/// A button whose label sets its width. `right`: placed against the right edge of the column.
fn button(
    id: u16,
    label: &str,
    look: Look,
    right: bool,
    action: Action,
    enabled: bool,
    measure: &dyn Measure,
) -> Control {
    let font = if look == Look::Go {
        semibold(20.0)
    } else {
        regular(19.0)
    };
    let width = (measure.width(label, font) + 52.0).ceil();
    let x = if right { LEFT + COLUMN - width } else { LEFT };
    let rect = Rect::new(x, BUTTON_TOP, width, BUTTON_HEIGHT);
    let (fill, text, line) = match (enabled, look) {
        (false, _) => (COTTON, MUTED, MUTED),
        (true, Look::Go) => (MADDER, PAPER, INK),
        (true, Look::Other) => (COTTON, INK, INK),
    };
    Control {
        id,
        rect,
        name: label.to_owned(),
        shapes: vec![
            panel(
                Rect::new(0.0, 0.0, width, BUTTON_HEIGHT).inset(1.0),
                11.0,
                fill,
                line,
            ),
            Shape::Text {
                rect: Rect::new(0.0, 0.0, width, BUTTON_HEIGHT),
                text: label.to_owned(),
                font,
                color: text,
                align: Align::Center,
                wrap: false,
            },
        ],
        action,
        enabled,
    }
}

/// A square box, ticked or not, at (x, y).
fn tick_box(x: f32, y: f32, ticked: bool) -> Vec<Shape> {
    let rect = Rect::new(x, y, 26.0, 26.0);
    if !ticked {
        return vec![panel(rect.inset(1.0), 6.0, WHITE, MUTED)];
    }
    let tick = super::scene::Figure {
        start: point(x + 6.0, y + 13.5),
        segments: vec![
            super::scene::Segment::Line(point(x + 11.0, y + 18.0)),
            super::scene::Segment::Line(point(x + 20.0, y + 8.0)),
        ],
        closed: false,
    };
    vec![
        panel(rect.inset(1.0), 6.0, MADDER, INK),
        Shape::Path {
            figures: vec![tick],
            fill: None,
            stroke: Some(Stroke {
                color: PAPER,
                width: 2.8,
            }),
        },
    ]
}

fn card(index: usize, count: usize, choice: &LanguageChoice) -> Control {
    let big = count <= 3;
    let (width, height, gap) = ((COLUMN - 28.0) / 3.0, if big { 212.0 } else { 62.0 }, 14.0);
    let gap_y = if big { 14.0 } else { 8.0 };
    let rect = Rect::new(
        LEFT + (index % 3) as f32 * (width + gap),
        218.0 + (index / 3) as f32 * (height + gap_y),
        width,
        height,
    );
    let size = if choice.ready {
        "Downloaded".to_owned()
    } else {
        format!("{} MB", megabytes(choice.bytes))
    };
    let whole = Rect::new(0.0, 0.0, width, height);
    let mut shapes = vec![panel(
        whole.inset(1.0),
        if big { 18.0 } else { 12.0 },
        CARD,
        INK,
    )];
    if big {
        shapes.push(Shape::Box {
            rect: whole.inset(6.5),
            radius: 13.0,
            fill: None,
            stroke: Some(Stroke {
                color: INK,
                width: 1.0,
            }),
        });
        shapes.extend(tick_box(width - 43.0, 17.0, choice.ticked));
        shapes.push(words(
            Rect::new(20.0, 34.0, width - 30.0, 104.0),
            &choice.letter,
            semibold(70.0),
            INK,
        ));
        shapes.push(words(
            Rect::new(20.0, 146.0, width - 30.0, 34.0),
            &choice.name,
            semibold(21.0),
            INK,
        ));
        shapes.push(words(
            Rect::new(20.0, 178.0, width - 30.0, 22.0),
            size,
            regular(16.0),
            MUTED,
        ));
    } else {
        shapes.extend(tick_box(width - 36.0, 18.0, choice.ticked));
        shapes.push(words(
            Rect::new(12.0, 6.0, width - 52.0, 30.0),
            &choice.name,
            semibold(17.0),
            INK,
        ));
        shapes.push(words(
            Rect::new(12.0, 36.0, width - 52.0, 20.0),
            size,
            regular(14.0),
            MUTED,
        ));
    }
    let ticked = if choice.ticked {
        "ticked"
    } else {
        "not ticked"
    };
    let size = if choice.ready {
        "downloaded".to_owned()
    } else {
        format!("{} megabytes", megabytes(choice.bytes))
    };
    Control {
        id: CARDS + index as u16,
        rect,
        name: format!("{}, {size}, {ticked}", choice.lang.english_name()),
        shapes,
        action: Action::Send(SetupEvent::Tick(choice.lang, !choice.ticked)),
        enabled: true,
    }
}

fn progress(y: f32, done: u64, total: u64) -> Vec<Shape> {
    let track = Rect::new(LEFT, y, COLUMN - 160.0, 10.0);
    let share = if total == 0 {
        0.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    };
    let mut shapes = vec![Shape::Box {
        rect: track,
        radius: 5.0,
        fill: Some(COTTON),
        stroke: None,
    }];
    if share > 0.0 {
        shapes.push(Shape::Box {
            rect: Rect::new(track.x, y, track.w * share, 10.0),
            radius: 5.0,
            fill: Some(MADDER),
            stroke: None,
        });
    }
    shapes.push(words(
        Rect::new(LEFT + track.w + 16.0, y - 10.0, 150.0, 30.0),
        format!("{} of {} MB", megabytes(done), megabytes(total)),
        regular(18.0),
        INK,
    ));
    shapes
}

/// "English and Telugu are ready. Hindi is next."
fn readiness(ready: &[Lang], next: Option<Lang>) -> String {
    let mut sentences = Vec::new();
    if !ready.is_empty() {
        let verb = if ready.len() == 1 { "is" } else { "are" };
        sentences.push(format!("{} {verb} ready.", heard(ready)));
    }
    if let Some(next) = next {
        sentences.push(format!("{} is next.", next.english_name()));
    }
    sentences.join(" ")
}

/// The title and the words under it. Returns nothing but what to draw.
fn heading(step: u8, title: &str, body: &str, tall_title: bool) -> Vec<Shape> {
    // Two lines of 40 take about 110.
    let title_height = if tall_title { 112.0 } else { 48.0 };
    vec![
        words(
            Rect::new(LEFT, 48.0, COLUMN, 24.0),
            format!("Step {step} of 3"),
            regular(17.0),
            MUTED,
        ),
        Shape::Text {
            rect: Rect::new(LEFT, 80.0, COLUMN, title_height),
            text: title.to_owned(),
            font: semibold(40.0),
            color: INK,
            align: Align::Left,
            wrap: true,
        },
        paragraph(
            Rect::new(LEFT, 90.0 + title_height, COLUMN, 66.0),
            body,
            20.0,
        ),
    ]
}

fn languages(state: &SetupState, screen: &mut Screen, measure: &dyn Measure) {
    match &state.download {
        SetupDownload::NotStarted | SetupDownload::Finished => {
            let each = if state.helper_bytes > 0 {
                format!(
                    "Each downloads once, plus {} MB to tell them apart.",
                    megabytes(state.helper_bytes)
                )
            } else {
                "Each downloads once.".to_owned()
            };
            screen.shapes.extend(heading(
                1,
                "What do you speak?",
                &format!("{each} Nothing you say leaves this PC."),
                false,
            ));
            // Room for twelve; the menu reaches the rest.
            let count = state.languages.len().min(12);
            screen.controls.extend(
                state.languages[..count]
                    .iter()
                    .enumerate()
                    .map(|(i, choice)| card(i, count, choice)),
            );
            screen.controls.push(button(
                SECONDARY,
                "More languages",
                Look::Other,
                false,
                Action::Send(SetupEvent::MoreLanguages),
                true,
                measure,
            ));
            let (label, event) = if state.download == SetupDownload::Finished {
                ("Continue".to_owned(), SetupEvent::StartNow)
            } else if state.download_bytes == 0 {
                ("Continue".to_owned(), SetupEvent::Download)
            } else {
                (
                    format!("Download {} MB", megabytes(state.download_bytes)),
                    SetupEvent::Download,
                )
            };
            screen.controls.push(button(
                PRIMARY,
                &label,
                Look::Go,
                true,
                Action::Send(event),
                state.languages.iter().any(|l| l.ticked),
                measure,
            ));
        }
        SetupDownload::Running {
            done,
            total,
            ready,
            next,
        } => {
            screen
                .shapes
                .extend(heading(1, "Downloading", &readiness(ready, *next), false));
            screen.shapes.extend(progress(240.0, *done, *total));
            screen.shapes.extend(
                Place::at(LEFT + COLUMN - 80.0, BUTTON_TOP + 4.0)
                    .shapes(kalam::vine(&[18.0, 14.0, 9.0, 6.0], false)),
            );
            let start = button(
                PRIMARY,
                "Start Now",
                Look::Go,
                false,
                Action::Send(SetupEvent::StartNow),
                !ready.is_empty(),
                measure,
            );
            let mut cancel = button(
                SECONDARY,
                "Cancel",
                Look::Other,
                false,
                Action::Send(SetupEvent::CancelDownload),
                true,
                measure,
            );
            cancel.rect.x = start.rect.x + start.rect.w + 10.0;
            screen.controls.push(start);
            screen.controls.push(cancel);
        }
        SetupDownload::Stopped { done, total, error } => {
            let body = match error {
                DownloadError::Network(_) => {
                    "Check your internet connection. It carries on from where it was."
                }
                DownloadError::WrongHash => {
                    "The file that arrived was not the expected one. Try again."
                }
                DownloadError::Disk(_) => {
                    "Check that the disk has room. It carries on from where it was."
                }
            };
            screen
                .shapes
                .extend(heading(1, "The download stopped", body, false));
            screen.shapes.extend(progress(240.0, *done, *total));
            screen.shapes.extend(
                Place::at(LEFT + COLUMN - 110.0, BUTTON_TOP)
                    .scaled(2.0)
                    .shapes(kalam::twig()),
            );
            screen.controls.push(button(
                PRIMARY,
                "Try Again",
                Look::Go,
                false,
                Action::Send(SetupEvent::RetryDownload),
                true,
                measure,
            ));
        }
    }
}

/// The names on the keys of the hotkey, as printed on a Windows keyboard.
pub fn key_caps(keys: KeySpec) -> Vec<String> {
    let caps = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect();
    match keys {
        KeySpec::Button(Button::ControlMeta) => caps(&["Ctrl", "Windows"]),
        KeySpec::Button(_) => vec![keys.label_for(KeyStyle::Windows)],
        KeySpec::Chord(chord) => {
            let held = [
                (chord.mods.ctrl, "Ctrl"),
                (chord.mods.alt, "Alt"),
                (chord.mods.shift, "Shift"),
                (chord.mods.meta, "Windows"),
            ];
            let mut names: Vec<String> = held
                .iter()
                .filter(|(on, _)| *on)
                .map(|&(_, name)| name.to_owned())
                .collect();
            names.push(match chord.key {
                Key::Space => "Space".to_owned(),
                Key::Letter(c) => c.to_string(),
                Key::Digit(d) => d.to_string(),
                Key::Function(n) => format!("F{n}"),
            });
            names
        }
    }
}

fn keyboard(keys: KeySpec, y: f32, measure: &dyn Measure) -> Vec<Shape> {
    let mut x = LEFT;
    let mut shapes = Vec::new();
    for name in key_caps(keys) {
        let width = match name.as_str() {
            "Space" => 250.0,
            _ => (measure.width(&name, regular(18.0)) + 44.0)
                .max(58.0)
                .ceil(),
        };
        let cap = Rect::new(x, y, width, 58.0);
        // The key's side, seen from above.
        shapes.push(Shape::Box {
            rect: Rect::new(x, y + 5.0, width, 58.0),
            radius: 10.0,
            fill: Some(INK),
            stroke: None,
        });
        shapes.push(panel(cap.inset(1.0), 9.0, WHITE, INK));
        shapes.push(Shape::Text {
            rect: cap,
            text: name,
            font: regular(18.0),
            color: INK,
            align: Align::Center,
            wrap: false,
        });
        x += width + 8.0;
    }
    shapes
}

/// Why the key that was asked for could not be set.
fn refusal(error: &HotkeyError) -> String {
    let name = |keys: &KeySpec| keys.label_for(KeyStyle::Windows);
    match error {
        HotkeyError::Taken(keys) => format!("Another program uses {}.", name(keys)),
        HotkeyError::Unsupported(keys) => format!("{} cannot be used on this PC.", name(keys)),
        HotkeyError::Failed(_) => "The key could not be set.".to_owned(),
    }
}

/// The lines under the practice box. `others`: there is a button to choose another key.
fn advice(keys: KeySpec, others: bool) -> String {
    let same = if key_caps(keys).len() == 1 {
        "key"
    } else {
        "keys"
    };
    let mut lines = format!(
        "Changing language? Pause briefly in between.\nFor hands-free, double-tap the same {same}. Press once \
         to finish."
    );
    // Some keyboards have no right Ctrl, and on some PCs the Copilot key sits in its place:
    // https://support.microsoft.com/en-us/windows/understand-updates-to-the-copilot-key-on-windows-devices-e1411d5a-a0ab-49ec-8024-7e1ed268816b
    if others && keys == KeySpec::Button(Button::RightControl) {
        lines.push_str("\nNo right Ctrl key? Choose another key.");
    }
    lines
}

fn first_words(state: &SetupState, choosing: bool, screen: &mut Screen, measure: &dyn Measure) {
    if state.microphone == Access::Denied {
        screen.shapes.extend(heading(
            2,
            "Dhvani may not use the microphone",
            "Without it nothing can be heard. Turn it on in Windows Settings, then come back.",
            true,
        ));
        screen.shapes.extend(
            Place::at(LEFT + COLUMN - 90.0, BUTTON_TOP - 60.0)
                .scaled(1.6)
                .shapes(kalam::twig()),
        );
        screen.controls.push(button(
            PRIMARY,
            "Open Microphone Settings",
            Look::Go,
            false,
            Action::Send(SetupEvent::OpenSettings(Permission::Microphone)),
            true,
            measure,
        ));
        return;
    }
    let others: Vec<KeySpec> = state
        .other_hotkeys
        .iter()
        .copied()
        .filter(|&k| k != state.hotkey)
        .take(5)
        .collect();
    if choosing && !others.is_empty() {
        screen.shapes.extend(heading(
            2,
            "Choose another key",
            "Hold it to talk, as before. There is only ever one key.",
            false,
        ));
        for (i, &keys) in others.iter().enumerate() {
            let rect = Rect::new(LEFT, 220.0 + i as f32 * 58.0, COLUMN, 50.0);
            let label = keys.label_for(KeyStyle::Windows);
            screen.controls.push(Control {
                id: KEYS + i as u16,
                rect,
                name: label.clone(),
                shapes: vec![
                    panel(
                        Rect::new(0.0, 0.0, COLUMN, 50.0).inset(1.0),
                        10.0,
                        WHITE,
                        INK,
                    ),
                    words(
                        Rect::new(18.0, 0.0, COLUMN - 30.0, 50.0),
                        label,
                        regular(19.0),
                        INK,
                    ),
                ],
                action: Action::UseKey(keys),
                enabled: true,
            });
        }
        screen.controls.push(button(
            SECONDARY,
            "Back",
            Look::Other,
            false,
            Action::ChooseKey(false),
            true,
            measure,
        ));
        return;
    }
    let these = match key_caps(state.hotkey).len() {
        1 => "Hold this key",
        _ => "Hold these keys",
    };
    screen.shapes.extend(heading(
        2,
        "Say your first words",
        &format!("{these}, speak, let go."),
        false,
    ));
    screen.shapes.extend(keyboard(state.hotkey, 184.0, measure));
    screen.shapes.push(words(
        Rect::new(LEFT, 268.0, COLUMN, 24.0),
        "Your words appear here",
        regular(17.0),
        MUTED,
    ));
    let practice = Rect::new(LEFT, 298.0, COLUMN, 112.0);
    screen
        .shapes
        .push(panel(practice.inset(1.0), 12.0, WHITE, INK));
    let said = state.practice.as_ref().filter(|s| !s.reveal().is_empty());
    screen.shapes.push(Shape::Text {
        rect: Rect::new(LEFT + 18.0, 308.0, COLUMN - 36.0, 96.0),
        text: said.map_or_else(
            || "Try: రేపు మాట్లాడదాం.".to_owned(),
            |spoken| spoken.reveal().to_owned(),
        ),
        font: regular(22.0),
        color: if said.is_some() { INK } else { MUTED },
        align: Align::Left,
        wrap: true,
    });
    let hints = match &state.hotkey_error {
        Some(error) => Shape::Text {
            rect: Rect::new(LEFT, 422.0, COLUMN, 60.0),
            text: refusal(error),
            font: semibold(17.0),
            color: MADDER,
            align: Align::Left,
            wrap: true,
        },
        None => paragraph(
            // Room for four lines above the buttons.
            Rect::new(LEFT, 422.0, COLUMN, 104.0),
            advice(state.hotkey, !others.is_empty()),
            17.0,
        ),
    };
    screen.shapes.push(hints);
    if !others.is_empty() {
        screen.controls.push(button(
            SECONDARY,
            "Choose another key",
            Look::Other,
            false,
            Action::ChooseKey(true),
            true,
            measure,
        ));
    }
    screen.controls.push(button(
        PRIMARY,
        "Continue",
        Look::Go,
        true,
        Action::Send(SetupEvent::Continue),
        true,
        measure,
    ));
}

fn pasting(state: &SetupState, screen: &mut Screen, measure: &dyn Measure) {
    screen.shapes.extend(heading(
        3,
        "It types for you",
        "Dhvani pastes your words into the app you are using. An app run as administrator does not let it: \
         there, press Ctrl+V.",
        false,
    ));
    screen.shapes.push(Shape::Box {
        rect: Rect::new(LEFT, 254.0, COLUMN, 1.0),
        radius: 0.0,
        fill: Some(RULE),
        stroke: None,
    });
    let title = "Put back what I had copied";
    let on = state.restore_clipboard;
    let mut shapes = vec![
        words(
            Rect::new(0.0, 8.0, COLUMN - 50.0, 30.0),
            title,
            semibold(20.0),
            INK,
        ),
        words(
            Rect::new(0.0, 38.0, COLUMN - 50.0, 26.0),
            "After pasting, the clipboard holds what you had copied before.",
            regular(16.0),
            MUTED,
        ),
    ];
    shapes.extend(tick_box(COLUMN - 30.0, 23.0, on));
    screen.controls.push(Control {
        id: PUT_BACK,
        rect: Rect::new(LEFT, 262.0, COLUMN, 72.0),
        name: format!("{title}, {}", if on { "ticked" } else { "not ticked" }),
        shapes,
        action: Action::Send(SetupEvent::PutBackClipboard(!on)),
        enabled: true,
    });
    screen.controls.push(button(
        PRIMARY,
        "Done",
        Look::Go,
        true,
        Action::Send(SetupEvent::Done),
        true,
        measure,
    ));
}

/// The window for `state`. `choosing`: the list of other keys is open.
pub fn screen(state: &SetupState, choosing: bool, measure: &dyn Measure) -> Screen {
    let stage = match state.step {
        SetupStep::Languages => 1,
        SetupStep::Microphone | SetupStep::FirstWords => 2,
        SetupStep::Pasting | SetupStep::Clipboard | SetupStep::Ready => 3,
    };
    let mut screen = Screen::default();
    screen.shapes.push(Shape::Box {
        rect: Rect::new(0.0, 0.0, WIDTH, HEIGHT),
        radius: 0.0,
        fill: Some(SHEET),
        stroke: None,
    });
    screen.shapes.push(Shape::Box {
        rect: Rect::new(0.0, 0.0, PANEL, HEIGHT),
        radius: 0.0,
        fill: Some(MADDER),
        stroke: None,
    });
    screen.shapes.extend(tree(stage));
    match state.step {
        SetupStep::Languages => languages(state, &mut screen, measure),
        SetupStep::Microphone | SetupStep::FirstWords => {
            first_words(state, choosing, &mut screen, measure)
        }
        SetupStep::Pasting | SetupStep::Clipboard | SetupStep::Ready => {
            pasting(state, &mut screen, measure)
        }
    }
    screen
}

#[cfg(test)]
mod tests;
