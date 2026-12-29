//! Command line of `testpad`, and the one file it writes.

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const USAGE: &str = "usage: testpad [--out <file>] [--refuse-paste] [--slow-paste <ms>] \
[--quit-after <s>] [--pasteboard <name>] [--background]";

#[derive(Debug, Default, PartialEq)]
pub struct Options {
    /// Where the text box is mirrored. Optional, so the app can also be opened by hand,
    /// for example to pick it in System Settings.
    pub out: Option<PathBuf>,
    /// Command+V does nothing, to test what happens when nobody reads the clipboard.
    pub refuse_paste: bool,
    /// Wait this long before reading the clipboard, like a slow app.
    pub slow_paste: Option<Duration>,
    pub quit_after: Option<Duration>,
    /// Read pastes from this named pasteboard instead of the clipboard, so that a test
    /// can avoid touching what the user has copied.
    pub pasteboard: Option<String>,
    /// Stay behind other windows and leave the focus where it is. Keys then have to be
    /// sent to this process, not to whatever is in front.
    pub background: bool,
}

impl Options {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
        let mut options = Options::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--out" => options.out = Some(PathBuf::from(value()?)),
                "--refuse-paste" => options.refuse_paste = true,
                "--slow-paste" => {
                    let ms: u64 = value()?
                        .parse()
                        .map_err(|_| format!("{arg} wants whole milliseconds"))?;
                    options.slow_paste = Some(Duration::from_millis(ms));
                }
                "--quit-after" => {
                    let seconds: f64 = value()?
                        .parse()
                        .map_err(|_| format!("{arg} wants seconds"))?;
                    let after = Duration::try_from_secs_f64(seconds)
                        .map_err(|_| format!("{arg} wants seconds that are not negative"))?;
                    options.quit_after = Some(after);
                }
                "--pasteboard" => options.pasteboard = Some(value()?),
                "--background" => options.background = true,
                // Launch Services of older systems adds a process serial number.
                other if other.starts_with("-psn_") => {}
                other => return Err(format!("unknown argument {other}")),
            }
        }
        Ok(options)
    }
}

/// Writes in one step, so a test that reads while we write never sees half a text.
pub fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let mut file = std::fs::File::create(&partial)?;
    file.write_all(text.as_bytes())?;
    drop(file);
    std::fs::rename(&partial, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Options, String> {
        Options::parse(line.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn reads_every_flag() {
        let options = parse(
            "--out /tmp/a.txt --refuse-paste --slow-paste 700 --quit-after 2.5 --pasteboard dev.test \
             --background",
        )
        .unwrap();
        assert_eq!(options.out.as_deref(), Some(Path::new("/tmp/a.txt")));
        assert!(options.refuse_paste);
        assert_eq!(options.slow_paste, Some(Duration::from_millis(700)));
        assert_eq!(options.quit_after, Some(Duration::from_millis(2500)));
        assert_eq!(options.pasteboard.as_deref(), Some("dev.test"));
        assert!(options.background);
    }

    #[test]
    fn works_without_arguments() {
        assert_eq!(parse("").unwrap(), Options::default());
        assert_eq!(parse("-psn_0_12345").unwrap(), Options::default());
    }

    #[test]
    fn refuses_what_it_cannot_understand() {
        for line in [
            "--out",
            "--slow-paste soon",
            "--slow-paste -1",
            "--quit-after -1",
            "--quit-after nan",
            "--refuse",
            "file.txt",
        ] {
            assert!(parse(line).is_err(), "{line} should have been refused");
        }
    }

    #[test]
    fn writes_the_whole_text_and_leaves_no_partial_file() {
        let folder = std::env::temp_dir().join(format!("testpad-unit-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("out.txt");
        write_atomically(&path, "first").unwrap();
        write_atomically(&path, "తెలుగు\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "తెలుగు\n");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
