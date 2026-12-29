//! A small log in the log folder: no spoken words, no device names, no home folder. It is cut off at a size, with
//! one older file kept.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

const NAME: &str = "dhvani.log";
const OLD: &str = "dhvani.log.1";
/// Both files together stay under twice this.
const LIMIT: u64 = 512 * 1024;

struct LogFile {
    folder: PathBuf,
    file: File,
    size: u64,
    limit: u64,
    home: Option<String>,
}

fn open(folder: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(NAME))?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

impl LogFile {
    fn new(folder: &Path, limit: u64, home: Option<String>) -> io::Result<LogFile> {
        fs::create_dir_all(folder)?;
        let (file, size) = open(folder)?;
        Ok(LogFile {
            folder: folder.to_owned(),
            file,
            size,
            limit,
            home,
        })
    }

    fn line(&mut self, bytes: &[u8]) -> io::Result<()> {
        let text = String::from_utf8_lossy(bytes);
        // A library's error can carry a path, and a path under the home folder holds the user's name.
        let text = match &self.home {
            Some(home) => text.replace(home.as_str(), "~"),
            None => text.into_owned(),
        };
        if self.size + text.len() as u64 > self.limit && self.size > 0 {
            fs::rename(self.folder.join(NAME), self.folder.join(OLD))?;
            (self.file, self.size) = open(&self.folder)?;
        }
        self.file.write_all(text.as_bytes())?;
        self.size += text.len() as u64;
        Ok(())
    }
}

#[derive(Clone)]
struct Log(Arc<Mutex<LogFile>>);

/// One event's text, written when it is complete.
struct Entry {
    log: Log,
    text: Vec<u8>,
}

impl Write for Entry {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let mut file = self.log.0.lock().unwrap_or_else(PoisonError::into_inner);
        // A log that cannot be written has nowhere to say so.
        let _ = file.line(&self.text);
    }
}

impl<'a> MakeWriter<'a> for Log {
    type Writer = Entry;

    fn make_writer(&'a self) -> Entry {
        Entry {
            log: self.clone(),
            text: Vec::new(),
        }
    }
}

/// What `DHVANI_LOG` asks for.
pub fn level(text: Option<&str>) -> LevelFilter {
    text.and_then(|t| t.parse().ok())
        .unwrap_or(LevelFilter::INFO)
}

/// Starts logging into `folder`. A panic is logged by its place only: its message could quote what was said.
pub fn start(folder: &Path, level: LevelFilter, home: Option<String>) -> io::Result<()> {
    let log = Log(Arc::new(Mutex::new(LogFile::new(folder, LIMIT, home)?)));
    let libraries = if level == LevelFilter::TRACE {
        level
    } else {
        level.min(LevelFilter::WARN)
    };
    let targets = Targets::new()
        .with_default(libraries)
        .with_target("dhvani", level);
    let layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(log);
    tracing_subscriber::registry()
        .with(layer)
        .with(targets)
        .try_init()
        .map_err(io::Error::other)?;
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location();
        let file = place.map_or("?", |p| p.file().rsplit(['/', '\\']).next().unwrap_or("?"));
        let line = place.map_or(0, |p| p.line());
        tracing::error!("internal fault at {file}:{line}");
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_stays_small_and_loses_the_home_folder() {
        let folder = std::env::temp_dir().join(format!("dhvani-log-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let home = Some("/home/somebody".to_owned());
        let mut log = LogFile::new(&folder, 100, home).expect("a log");
        for _ in 0..10 {
            log.line(b"read /home/somebody/x failed here now\n")
                .expect("written");
        }
        let now = fs::read_to_string(folder.join(NAME)).expect("there");
        let old = fs::read_to_string(folder.join(OLD)).expect("there");
        assert!(
            now.len() <= 100 && old.len() <= 100,
            "{} {}",
            now.len(),
            old.len()
        );
        assert!(now.contains("~/x") && !now.contains("somebody"));
        fs::remove_dir_all(&folder).expect("removed");
    }

    #[test]
    fn the_level_is_info_unless_asked() {
        assert_eq!(level(None), LevelFilter::INFO);
        assert_eq!(level(Some("trace")), LevelFilter::TRACE);
        assert_eq!(level(Some("nonsense")), LevelFilter::INFO);
    }
}
