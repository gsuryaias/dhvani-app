//! Commands that exercise the Mac platform code (Session 2): what is allowed, and the hotkey as a keyboard
//! would press it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::time::{Duration, Instant};

use clap::{Subcommand, ValueEnum};
use dhvani_core::KeySpec;
use dhvani_platform::mac::{extras, held, keys, report};

use crate::common::{Failure, Globals, note, say};
use crate::speech;

const TESTPAD: &str = "dev.dhvani.testpad";
/// How long the app gets to start, report and quit.
const REPORT_LIMIT: Duration = Duration::from_secs(30);

#[derive(Subcommand)]
pub enum Command {
    /// What this Mac allows, and whether the models are there
    Doctor {
        /// Ask the signed app, started the way Finder starts it: only its answer counts for permissions
        #[arg(long)]
        app: bool,
        /// Where the app is
        #[arg(long, value_name = "PATH", default_value = "target/Dhvani.app")]
        app_path: PathBuf,
    },
    /// Press the hotkey as a keyboard would
    Key {
        action: KeyAction,
        #[arg(long, default_value = "Control+Alt+F19")]
        keys: KeySpec,
        /// Press even when testpad is not in front: whatever is there gets the keys
        #[arg(long)]
        anywhere: bool,
    },
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
pub enum KeyAction {
    Down,
    Up,
    /// Down and up again
    Tap,
}

pub fn run(command: Command, globals: &Globals) -> Result<(), Failure> {
    match command {
        Command::Doctor { app, app_path } => doctor(app.then_some(app_path.as_path()), globals),
        Command::Key {
            action,
            keys,
            anywhere,
        } => key(action, keys, anywhere),
    }
}

fn doctor(app: Option<&Path>, globals: &Globals) -> Result<(), Failure> {
    let lines = match app {
        Some(app) => ask_the_app(app)?,
        None => report::lines(),
    };
    for line in lines.iter().filter(|line| *line != report::END) {
        say(line)?;
    }
    // Said here and not by the app: the model folder is the developer's.
    say("models:")?;
    let verify = speech::Command::Models {
        action: speech::ModelsCommand::Verify,
    };
    if let Err(failure) = speech::run(verify, globals) {
        say(failure)?;
    }
    Ok(())
}

/// Starts the app with `open`, so that it is nobody's child and has only its own permissions.
fn ask_the_app(app: &Path) -> Result<Vec<String>, Failure> {
    if !app.join("Contents/MacOS").is_dir() {
        return Err(Failure::Blocked(format!(
            "no app at {} (run: scripts/bundle-mac.sh dhvani)",
            app.display()
        )));
    }
    // Not under Documents, where macOS would ask before `open` may write.
    let folder = std::env::temp_dir().join(format!("dhvani-doctor-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let (out, err) = (folder.join("out"), folder.join("err"));
    let started = Program::new("/usr/bin/open")
        .args(["-n", "-g", "-W", "--env", "DHVANI_REPORT=1"])
        .arg("--stdout")
        .arg(&out)
        .arg("--stderr")
        .arg(&err)
        .arg(app)
        .stdin(Stdio::null())
        .spawn()?;
    let finished = within(started, REPORT_LIMIT)?;
    let text = std::fs::read_to_string(&out).unwrap_or_default();
    // What is left behind is in the temporary folder, which the system empties.
    let _ = std::fs::remove_dir_all(&folder);
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if lines.iter().any(|line| line == report::END) {
        return Ok(lines);
    }
    Err(Failure::Blocked(if finished {
        "the app did not report: it may not know DHVANI_REPORT yet".to_owned()
    } else {
        "the app did not report and is still running: quit it, then try again".to_owned()
    }))
}

/// Whether the program ended in time. One that did not is stopped.
fn within(mut program: Child, limit: Duration) -> Result<bool, Failure> {
    let end = Instant::now() + limit;
    while program.try_wait()?.is_none() {
        if Instant::now() >= end {
            program.kill()?;
            program.wait()?;
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(true)
}

/// Why keys must not be pressed now. None: they may be.
fn why_not(
    action: KeyAction,
    anywhere: bool,
    front: Option<&str>,
    may_post: bool,
    locked: bool,
    secure: bool,
) -> Option<String> {
    if !may_post {
        return Some("this program may not post key events".to_owned());
    }
    // Letting go is always right: a key left down is worse than an extra release.
    if action == KeyAction::Up {
        return None;
    }
    if locked {
        return Some("the screen is locked".to_owned());
    }
    if secure {
        return Some("secure keyboard entry is on".to_owned());
    }
    (!anywhere && front != Some(TESTPAD))
        .then(|| "testpad is not in front (--anywhere presses all the same)".to_owned())
}

fn key(action: KeyAction, spec: KeySpec, anywhere: bool) -> Result<(), Failure> {
    let front = extras::front_app().map(|(app, _)| app.0);
    if let Some(why) = why_not(
        action,
        anywhere,
        front.as_deref(),
        keys::may_post(),
        report::screen_locked(),
        report::secure_input(),
    ) {
        return Err(Failure::Blocked(why));
    }
    let unknown = || Failure::Usage(format!("this Mac cannot press {spec}"));
    if action != KeyAction::Up && !keys::press(spec, true) {
        return Err(unknown());
    }
    if action == KeyAction::Tap {
        std::thread::sleep(Duration::from_millis(100));
    }
    if action != KeyAction::Down && !keys::press(spec, false) {
        return Err(unknown());
    }
    // This program ends next, and the last events posted would be lost with it: Control and Option stayed down for
    // every app after a chord was let go (seen with app/70 on 29 December 2026).
    std::thread::sleep(held::ARRIVES);
    note(format!("sent {spec}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_pressed_only_into_testpad() {
        let ask = |action, anywhere, front| why_not(action, anywhere, front, true, false, false);
        assert!(ask(KeyAction::Down, false, Some("com.apple.mail")).is_some());
        assert!(ask(KeyAction::Tap, false, None).is_some());
        assert!(ask(KeyAction::Down, false, Some(TESTPAD)).is_none());
        assert!(ask(KeyAction::Down, true, Some("com.apple.mail")).is_none());
        assert!(ask(KeyAction::Up, false, Some("com.apple.mail")).is_none());
    }

    #[test]
    fn a_locked_screen_or_no_permission_stops_it() {
        let ask = |may, locked, secure| {
            why_not(KeyAction::Down, true, Some(TESTPAD), may, locked, secure)
        };
        assert!(ask(false, false, false).is_some());
        assert!(ask(true, true, false).is_some());
        assert!(ask(true, false, true).is_some());
        assert!(ask(true, false, false).is_none());
    }
}
