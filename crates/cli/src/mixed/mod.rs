//! Commands for two languages in one dictation (Session 5). The work is in `speech/mixing.rs`, beside the other code
//! that reads what the engine wrote.

use std::str::FromStr;

use clap::Subcommand;
use dhvani_core::Mixing;

use crate::common::{Failure, Globals};
use crate::speech::mixing;

/// `--mixing`, spelled as the settings file spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixingArg(pub Mixing);

impl FromStr for MixingArg {
    type Err = String;

    fn from_str(text: &str) -> Result<MixingArg, String> {
        match text {
            "off" => Ok(MixingArg(Mixing::Off)),
            "by_pause" => Ok(MixingArg(Mixing::ByPause)),
            "within_sentence" => Ok(MixingArg(Mixing::WithinSentence)),
            _ => Err("it is off, by_pause or within_sentence".into()),
        }
    }
}

#[derive(Subcommand)]
pub enum Command {
    /// Measure what two languages in one dictation gain and cost
    Mixed {
        #[command(subcommand)]
        action: Action,
    },
}

#[derive(Subcommand)]
pub enum Action {
    /// Clips of two languages joined with a pause between, dictated with mixing by pause
    Joined(mixing::JoinedArgs),
    /// What each cost of changing language would find on joined clips, and wrongly do to clips of one language
    ChangeCost(mixing::ChangeCostArgs),
    /// The time and text that mixing changes on FLEURS dev, one recording at a time
    Cost(mixing::CostArgs),
    /// Two outputs of eval side by side: the four numbers, how sure the difference is, and the damage
    Compare(mixing::CompareArgs),
}

pub fn run(command: Command, globals: &Globals) -> Result<(), Failure> {
    dhvani_asr::quiet_panics();
    let Command::Mixed { action } = command;
    match action {
        Action::Joined(args) => mixing::run_joined(&args, globals),
        Action::ChangeCost(args) => mixing::run_change_cost(&args, globals),
        Action::Cost(args) => mixing::run_cost(&args, globals),
        Action::Compare(args) => mixing::run_compare(&args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_are_spelled_as_in_the_settings() {
        for mode in [Mixing::Off, Mixing::ByPause, Mixing::WithinSentence] {
            let written = serde_json::to_string(&mode).expect("serializes");
            let parsed: MixingArg = written.trim_matches('"').parse().expect("known");
            assert_eq!(parsed, MixingArg(mode));
        }
        assert!("on".parse::<MixingArg>().is_err());
    }
}
