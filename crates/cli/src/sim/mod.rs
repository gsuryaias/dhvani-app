//! `dhvani-cli sim`: dictation without a keyboard, a microphone or another app. A script says when the key moves
//! and when a recording is spoken; the real state machine and the real recogniser do the rest, on a clock that
//! jumps from one thing to the next. The script's format is in `script.rs`.

mod script;
mod world;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use clap::Subcommand;

use self::script::{Action, Script};
use self::world::Report;
use crate::common::{Failure, Globals, engine, read_wav, say};

#[derive(Subcommand)]
pub enum Command {
    /// Play a script of keys and recordings through the real state machine and recogniser
    Sim {
        script: PathBuf,
        /// Folder of the recordings the script names [default: $DHVANI_CACHE/speech]
        #[arg(long, value_name = "DIR")]
        clips: Option<PathBuf>,
        /// One line of JSON instead of the log
        #[arg(long)]
        json: bool,
    },
}

pub fn run(command: Command, globals: &Globals) -> Result<(), Failure> {
    let Command::Sim {
        script,
        clips,
        json,
    } = command;
    let source = std::fs::read_to_string(&script)
        .map_err(|e| Failure::Usage(format!("{}: {e}", script.display())))?;
    let script =
        script::parse(&source).map_err(|e| Failure::Usage(format!("{}: {e}", script.display())))?;
    let clips = load_clips(
        &script,
        &clips.unwrap_or_else(|| globals.cache.join("speech")),
    )?;

    let mut languages = script.settings.languages.clone();
    languages.extend(script.settings.forced.filter(|l| !languages.contains(l)));
    let started = Instant::now();
    let engine = engine(globals, &languages, None)?;
    let load = started.elapsed();

    let mut report = world::play(&script, &clips, &engine).map_err(Failure::Failed)?;
    report.load_ms = (load.as_secs_f64() * 10_000.0).round() / 10.0;
    if json {
        say(serde_json::to_string(&report).map_err(anyhow::Error::from)?)?;
    } else {
        print_log(&report)?;
    }
    at_rest(&report)
}

fn load_clips(script: &Script, folder: &Path) -> Result<HashMap<String, Vec<f32>>, Failure> {
    let mut clips = HashMap::new();
    for step in &script.steps {
        let Action::Say(name) = &step.action else {
            continue;
        };
        if clips.contains_key(name) {
            continue;
        }
        let path = folder.join(format!("{name}.wav"));
        if !path.is_file() {
            return Err(Failure::Blocked(format!(
                "no recording called {name} (run: scripts/make-speech.sh)"
            )));
        }
        clips.insert(name.clone(), read_wav(&path)?);
    }
    Ok(clips)
}

/// Whatever the script did, the microphone is closed, Esc is free and the pill is gone at its end.
fn at_rest(report: &Report) -> Result<(), Failure> {
    let pill = report.pills.last().map_or("hidden", |p| p.pill.as_str());
    let wrong = if report.mic_open {
        "the microphone is still open"
    } else if report.listening_for_cancel {
        "Esc is still taken"
    } else if pill != "hidden" {
        "the pill is still up"
    } else {
        return Ok(());
    };
    Err(Failure::Failed(format!("not at rest: {wrong}")))
}

/// The log: keys, the pill, the microphone and the texts, in order of simulated time; then what was measured.
fn print_log(report: &Report) -> Result<(), Failure> {
    let mut lines: Vec<(f64, String)> = Vec::new();
    lines.extend(
        report
            .keys
            .iter()
            .map(|k| (k.at, format!("key    {}", k.key))),
    );
    lines.extend(
        report
            .mic
            .iter()
            .map(|m| (m.at, format!("mic    {} #{}", m.op, m.id))),
    );
    lines.extend(
        report
            .pills
            .iter()
            .map(|p| (p.at, format!("pill   {}", p.pill))),
    );
    lines.extend(report.inserted.iter().map(|i| {
        let line = format!("insert #{} [{}] {:?}", i.id, i.languages.join("+"), i.text);
        (i.at, line)
    }));
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (at, line) in lines {
        say(format!("{at:8.2}  {line}"))?;
    }
    say(format!("the app in front has: {:?}", report.document))?;
    if report.quit {
        say(format!("the quit left: {:?}", report.clipboard))?;
    }
    say(format!(
        "idle after {:.2} s of simulated time",
        report.simulated_s
    ))?;
    say(format!(
        "measured here: engine loaded in {:.0} ms",
        report.load_ms
    ))?;
    for r in &report.recognized {
        say(format!(
            "measured here: #{}, {:.2} s of audio recognised in {:.0} ms (detection {:.0}, decoding {:.0})",
            r.id, r.audio_s, r.real_ms, r.detect_ms, r.decode_ms
        ))?;
    }
    Ok(())
}
