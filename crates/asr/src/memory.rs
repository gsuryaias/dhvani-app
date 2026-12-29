//! Keeping the process small on macOS.
//!
//! macOS's allocator keeps large blocks that were freed, in case they are asked for again. The engine asks for and
//! frees gigabytes of scratch space during a long dictation, in many sizes, so the process stayed two to three times
//! the size it needs: 280 to 460 MB after 60 s of speech, against about 135 MB without that cache. Decoding takes a
//! few percent longer without it and gives the same text. `malloc_zone_pressure_relief` released nothing.
//!
//! The setting is an environment variable that the allocator reads before `main`, so it cannot be set from inside:
//! the program has to have it from the start. The packaged Mac app gets it from `LSEnvironment` in its
//! `Info.plist`. A program started from a shell, such as the developer tool or a test, starts again with it. A
//! program that macOS itself opened must never start again: after an `exec` macOS 27 refuses its menu-bar item
//! ("process has mismatched pid version" in the system log), so it runs with the cache on and says so.

use std::io;

/// The allocator's switch. "0" turns its cache of large freed blocks off.
pub const LARGE_CACHE: &str = "MallocLargeCache";

/// What to do about the cache at the start.
#[cfg(any(target_os = "macos", test))]
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// Whoever set the variable decides.
    AsItIs,
    /// Start again with the cache off.
    Again,
    /// The cache stays on: starting again would cost the menu-bar icon.
    CannotAgain,
}

/// `parent` is the process that started this one: 1 is the system's `launchd`, which is what opens an app.
#[cfg(any(target_os = "macos", test))]
fn choose(variable_set: bool, parent: u32) -> Start {
    if variable_set {
        Start::AsItIs
    } else if parent == 1 {
        Start::CannotAgain
    } else {
        Start::Again
    }
}

/// On macOS, starts this program again, in the same process, with the cache off. Call it first thing in `main`,
/// before any other thread starts and before anything is read or written.
///
/// It returns without doing anything on other systems, and when [`LARGE_CACHE`] is set already, to any value: so it
/// restarts at most once, and whoever sets the variable decides. It never restarts a program that macOS opened.
///
/// # Errors
///
/// The restart failed, or must not happen: the program works as before and uses more memory.
pub fn return_freed_memory() -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::{CommandExt, parent_id};

        match choose(std::env::var_os(LARGE_CACHE).is_some(), parent_id()) {
            Start::AsItIs => {}
            Start::CannotAgain => {
                return Err(io::Error::other(
                    "macOS opened it without MallocLargeCache, and starting it again would cost its menu-bar icon",
                ));
            }
            Start::Again => {
                let mut arguments = std::env::args_os();
                let mut command = std::process::Command::new(std::env::current_exe()?);
                if let Some(name) = arguments.next() {
                    command.arg0(name);
                }
                // `exec` returns only when it failed.
                return Err(command.args(arguments).env(LARGE_CACHE, "0").exec());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_macos_opened_never_starts_again_and_one_from_a_shell_does() {
        assert_eq!(choose(false, 1), Start::CannotAgain);
        assert_eq!(choose(false, 4321), Start::Again);
        // Whoever set the variable decides, however the program was started.
        assert_eq!(choose(true, 1), Start::AsItIs);
        assert_eq!(choose(true, 4321), Start::AsItIs);
    }
}
