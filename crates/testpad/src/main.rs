//! A tiny window with a text box: the safe place for Dhvani's tests to paste into.
//!
//! The file named by `--out` is the only evidence that a paste arrived. The app's own
//! "pasted" message is a claim, so tests read this file instead.

// On Windows no console comes with the window: it would take the focus that the window is there to hold. A test
// reads what is printed by redirecting it.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(target_os = "macos")]
mod mac;
// The flags that only a Mac has are read there and nowhere else.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod options;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

fn main() -> ExitCode {
    let options = match options::Options::parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("testpad: {message}\n{}", options::USAGE);
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("testpad: {error:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "macos")]
fn run(options: options::Options) -> anyhow::Result<()> {
    mac::run(options)
}

#[cfg(windows)]
fn run(options: options::Options) -> anyhow::Result<()> {
    if let Some(why) = not_on_windows(&options) {
        anyhow::bail!(why);
    }
    windows::run(options)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn run(_options: options::Options) -> anyhow::Result<()> {
    anyhow::bail!("testpad is not written for this system")
}

/// Why the Windows window cannot do what was asked. Refused rather than left out, so that no test believes the
/// clipboard was left alone or the focus stayed where it was.
#[cfg_attr(not(windows), allow(dead_code))]
fn not_on_windows(options: &options::Options) -> Option<&'static str> {
    if options.pasteboard.is_some() {
        Some("--pasteboard is for a Mac: Windows has one clipboard")
    } else if options.background {
        Some("--background is for a Mac: on Windows keys go to the window in front")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_refuses_the_two_flags_of_a_mac() {
        let parse = |line: &str| {
            options::Options::parse(line.split_whitespace().map(str::to_owned)).expect("flags")
        };
        assert!(not_on_windows(&parse("--out a.txt --refuse-paste --slow-paste 5")).is_none());
        assert!(not_on_windows(&parse("--pasteboard board")).is_some());
        assert!(not_on_windows(&parse("--background")).is_some());
    }
}
