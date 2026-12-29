//! Commands for the microphone (Session 3): list the devices, time the real one, record the user's test sentences,
//! and run a WAV file through the same path without any device.

mod check;
mod files;
mod record;
mod sentences;

use std::io::{self, BufRead, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use clap::Subcommand;
use dhvani_core::{Event, EventSender, MicError, SessionId};

use crate::common::{Failure, Globals, say};

#[derive(Subcommand)]
pub enum Command {
    /// List the microphones and say which one "auto" uses. Opens none of them
    Mics,
    /// Open the real microphone many times and time it. Asks first, saves nothing
    MicCheck {
        /// An id from "mics" [default: auto]
        #[arg(long, value_name = "ID")]
        device: Option<String>,
        /// How many openings
        #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=200))]
        times: u32,
        /// How long each one stays open
        #[arg(long, default_value_t = 1.0)]
        seconds: f64,
    },
    /// Record yourself reading 24 test sentences into the cache folder
    RecordSet {
        /// Only show the sentences; opens nothing
        #[arg(long)]
        list: bool,
        /// Also the ones that are recorded already
        #[arg(long)]
        again: bool,
        /// Only these ids, such as te-1,hi-en-2
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// An id from "mics" [default: auto]
        #[arg(long, value_name = "ID")]
        device: Option<String>,
    },
    /// Convert a WAV file to 16 kHz mono, as the microphone path does
    Convert { input: PathBuf, output: PathBuf },
    /// Play a WAV file as the microphone and write what was heard
    WavMic {
        input: PathBuf,
        output: PathBuf,
        /// The whole file at once, instead of at the pace of a microphone
        #[arg(long)]
        fast: bool,
        /// Seconds between start and stop
        #[arg(long, default_value_t = 1.0)]
        hold: f64,
    },
}

pub fn run(command: Command, globals: &Globals) -> Result<(), Failure> {
    match command {
        Command::Mics => check::mics(),
        Command::MicCheck {
            device,
            times,
            seconds,
        } => check::mic_check(device, times, seconds),
        Command::RecordSet {
            list,
            again,
            only,
            device,
        } => record::record_set(
            &globals.cache.join("recordings"),
            list,
            again,
            &only,
            device,
        ),
        Command::Convert { input, output } => files::convert(&input, &output),
        Command::WavMic {
            input,
            output,
            fast,
            hold,
        } => files::wav_mic(&input, &output, fast, hold),
    }
}

/// How long any one answer from the microphone is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

/// An event queue for a microphone.
fn queue() -> (EventSender, Receiver<Event>) {
    let (send, events) = mpsc::channel();
    let sender: EventSender = Arc::new(move |event| {
        // The receiver is gone only when the command is ending.
        let _ = send.send(event);
    });
    (sender, events)
}

/// The next event that `wanted` accepts.
fn wait_for<T>(
    events: &Receiver<Event>,
    mut wanted: impl FnMut(Event) -> Option<T>,
) -> Result<T, Failure> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| Failure::Failed("the microphone did not answer".into()))?;
        if let Some(found) = wanted(event) {
            return Ok(found);
        }
    }
}

/// Waits until `id` is live.
fn wait_live(events: &Receiver<Event>, id: SessionId) -> Result<(), Failure> {
    wait_for(events, |event| match event {
        Event::MicLive(got) if got == id => Some(Ok(())),
        Event::MicLost(got, error, _) if got == id => Some(Err(lost(&error))),
        _ => None,
    })?
}

/// Waits for the end of `id` and gives its samples.
fn wait_heard(events: &Receiver<Event>, id: SessionId) -> Result<Arc<[f32]>, Failure> {
    wait_for(events, |event| match event {
        Event::Heard(audio) if audio.id == id => Some(Ok(audio.pcm)),
        Event::MicLost(got, error, _) if got == id => Some(Err(lost(&error))),
        _ => None,
    })?
}

/// A microphone failure as the command's failure, with what to do about it.
fn lost(error: &MicError) -> Failure {
    let silent = || {
        Failure::Blocked(
            "no sound but exact silence: allow this terminal under System Settings, Privacy & Security, \
             Microphone, check that the microphone is not muted, then run it again"
                .into(),
        )
    };
    match error {
        MicError::Denied => silent(),
        // A terminal is not asked what it may hear, so silence may be a refusal here too.
        MicError::Failed(why) if why == dhvani_audio::ONLY_SILENCE => silent(),
        MicError::NoDevice => Failure::Blocked("no microphone was found".into()),
        other => Failure::Failed(other.to_string()),
    }
}

/// Peak and root mean square of a recording in decibels below full scale; minus infinity for exact silence.
fn loudness(samples: &[f32]) -> (f64, f64) {
    let peak = samples.iter().fold(0.0f32, |most, s| most.max(s.abs()));
    let mean =
        samples.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / samples.len().max(1) as f64;
    (20.0 * f64::from(peak).log10(), 10.0 * mean.log10())
}

/// Opening the microphone needs a person: a terminal to ask at, and the word "yes".
fn confirm(question: &str) -> Result<(), Failure> {
    let input = io::stdin();
    if !input.is_terminal() {
        return Err(Failure::Blocked(
            "this opens the microphone, so run it yourself in a terminal".into(),
        ));
    }
    say(format!("{question}\nType yes to go on:"))?;
    let mut answer = String::new();
    input.lock().read_line(&mut answer)?;
    if confirmed(&answer) {
        Ok(())
    } else {
        Err(Failure::Blocked("not confirmed, nothing was opened".into()))
    }
}

fn confirmed(answer: &str) -> bool {
    answer.trim().eq_ignore_ascii_case("yes")
}

/// A path for showing, with the home folder written as `~`.
fn shown(path: &Path) -> String {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_owned());
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_word_yes_opens_the_microphone() {
        for yes in ["yes\n", " YES ", "Yes\r\n"] {
            assert!(confirmed(yes), "{yes:?}");
        }
        for no in ["", "\n", "y", "yes please", "no", "s"] {
            assert!(!confirmed(no), "{no:?}");
        }
    }

    #[test]
    fn a_terminal_that_hears_only_zeros_is_told_what_to_allow() {
        for error in [
            MicError::Denied,
            MicError::Failed(dhvani_audio::ONLY_SILENCE.into()),
        ] {
            assert!(
                matches!(lost(&error), Failure::Blocked(why) if why.contains("allow this terminal")),
                "{error}"
            );
        }
        let other = MicError::Failed("it stopped answering".into());
        assert!(matches!(lost(&other), Failure::Failed(_)));
    }

    #[test]
    fn loudness_is_below_full_scale() {
        let (peak, rms) = loudness(&[0.5, -0.5, 0.5, -0.5]);
        assert!((peak + 6.02).abs() < 0.01 && (rms + 6.02).abs() < 0.01);
        assert_eq!(loudness(&[0.0; 4]), (f64::NEG_INFINITY, f64::NEG_INFINITY));
        assert_eq!(loudness(&[]), (f64::NEG_INFINITY, f64::NEG_INFINITY));
    }
}
