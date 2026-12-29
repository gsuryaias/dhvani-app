//! The developer tool: try each part of Dhvani from the command line. The check scripts run it.
//!
//! Exit codes, everywhere: 0 fine, 1 wrong or failed, 2 bad usage, 77 something needed is missing (with one line
//! on stderr starting `blocked: `).
//!
//! Each session adds its commands in its own module; this file does not change.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::unwrap_used))]

mod audio;
mod common;
#[cfg(target_os = "macos")]
mod mac;
mod mixed;
mod sim;
mod speech;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::common::{Failure, Globals};

#[derive(Parser)]
#[command(
    name = "dhvani-cli",
    version,
    about = "Try Dhvani's parts from the command line"
)]
struct Cli {
    /// Folder of the model files [default: $DHVANI_MODELS, else $DHVANI_CACHE/models, else ~/.dhvani-dev/models]
    #[arg(long, global = true, value_name = "DIR")]
    models: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(flatten)]
    Speech(speech::Command),
    #[cfg(target_os = "macos")]
    #[command(flatten)]
    Mac(mac::Command),
    #[command(flatten)]
    Audio(audio::Command),
    #[command(flatten)]
    Sim(sim::Command),
    #[command(flatten)]
    Mixed(mixed::Command),
}

fn run(cli: Cli) -> Result<(), Failure> {
    let globals = Globals::load(cli.models)?;
    match cli.command {
        Command::Speech(command) => speech::run(command, &globals),
        #[cfg(target_os = "macos")]
        Command::Mac(command) => mac::run(command, &globals),
        Command::Audio(command) => audio::run(command, &globals),
        Command::Sim(command) => sim::run(command, &globals),
        Command::Mixed(command) => mixed::run(command, &globals),
    }
}

fn main() -> ExitCode {
    // Wrong usage leaves through clap, with code 2.
    let cli = Cli::parse();
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            common::note(&failure);
            ExitCode::from(failure.code())
        }
    }
}
