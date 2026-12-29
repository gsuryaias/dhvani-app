//! The model folder: what is there, and getting what is not.
//!
//! A file appears under its final name only after the hash of its download matched `assets/models.toml`. Next
//! to it, `<name>.sha256` holds three lines: the hash of the unpacked file, its size and time, and the hash of the
//! download it came from. [`check`] hashes the whole file; [`quick_check`], for start-up, hashes only a file whose
//! size or time changed. When `models.toml` names another download, the file is [`FileState::Outdated`]: it stays
//! in use until [`fetch`] has its successor whole. A broken download is kept as a `.part` file named after the
//! download and its hash, and carried on from there.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use dhvani_core::{DownloadError, DownloadState, DownloadStatus, Lang};
use flate2::read::MultiGzDecoder;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use thiserror::Error;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::catalog::{Catalog, Entry};

/// Bytes between two progress reports.
const REPORT_EVERY: u64 = 512 * 1024;

/// How long a server may send nothing before a download is given up. What arrived is kept.
pub const STALL: Duration = Duration::from_secs(2 * 60);

/// How often a waiting fetch looks at `cancel`.
const POLL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Ok,
    /// Whole and as it was unpacked, from another download than `models.toml` names now. It can be used;
    /// [`fetch`] replaces it.
    Outdated,
    /// Changed, cut short, or never checked.
    Bad,
    Missing,
}

#[derive(Debug, Error)]
pub enum FetchError {
    #[error("no language pack serves {0}")]
    NoPack(Lang),
    #[error("{file}: {message}")]
    Network { file: String, message: String },
    #[error("{file}: the download is not the expected file")]
    WrongHash { file: String },
    #[error("{file}: {source}")]
    Disk { file: String, source: io::Error },
    #[error("the download was cancelled")]
    Cancelled,
}

impl FetchError {
    fn download_error(&self) -> DownloadError {
        match self {
            FetchError::NoPack(lang) => DownloadError::Network(format!("no pack for {lang}")),
            FetchError::Network { message, .. } => DownloadError::Network(message.clone()),
            FetchError::WrongHash { .. } => DownloadError::WrongHash,
            FetchError::Disk { source, .. } => DownloadError::Disk(source.to_string()),
            // Reported as its own status, not as a stopped download.
            FetchError::Cancelled => DownloadError::Network("cancelled".into()),
        }
    }
}

/// The same failure without whatever else the error carried. Temporary files put their full path into theirs,
/// and a path holds the user's name.
fn plain(error: io::Error) -> io::Error {
    match error.raw_os_error() {
        Some(code) => io::Error::from_raw_os_error(code),
        None => io::Error::from(error.kind()),
    }
}

/// Where the bytes come from: the network, or a test. It is called on a thread of its own, so that a fetch can be
/// cancelled while nothing arrives.
pub trait Source: Send + Sync {
    /// The bytes of `url` from byte `from` on. The answer says where it really starts, which is 0 for a server
    /// that does not carry on. An error must not name a file or a user.
    fn get(&self, url: &str, from: u64) -> Result<Answer, String>;
}

pub struct Answer {
    pub from: u64,
    pub body: Box<dyn Read + Send>,
}

/// HTTPS with the system's own certificates.
pub struct Https(ureq::Agent);

impl Default for Https {
    fn default() -> Https {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            // The fetch gives up on a stalled connection long before this (`STALL`). This ends the thread it left
            // behind, and it is long because it limits the whole body, however steadily it arrives.
            .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
            .build();
        Https(config.into())
    }
}

impl Source for Https {
    fn get(&self, url: &str, from: u64) -> Result<Answer, String> {
        let mut request = self.0.get(url);
        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }
        // The library's own text can name a proxy, with its password, so only the kind of failure is passed on.
        let response = request.call().map_err(|error| match error {
            ureq::Error::StatusCode(code) => format!("the server answered {code}"),
            ureq::Error::Timeout(_) => "the server did not answer in time".to_owned(),
            ureq::Error::HostNotFound => "the server's name was not found".to_owned(),
            ureq::Error::ConnectionFailed => "could not connect".to_owned(),
            ureq::Error::Io(error) => plain(error).to_string(),
            _ => "the request failed".to_owned(),
        })?;
        let resumed = response.status().as_u16() == 206
            && response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.starts_with(&format!("bytes {from}-")));
        Ok(Answer {
            from: if resumed { from } else { 0 },
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

fn sidecar(folder: &Path, entry: &Entry) -> PathBuf {
    folder.join(format!("{}.sha256", entry.name))
}

pub(crate) fn hex(hash: &[u8]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Copies `from` to `to` in pieces, hashing what passes, and returns the hash.
fn copy_hashing(from: &mut dyn Read, to: &mut dyn Write) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(hex(&hasher.finalize())),
            Ok(n) => {
                hasher.update(&buffer[..n]);
                to.write_all(&buffer[..n])?;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

fn hash_file(path: &Path) -> io::Result<String> {
    copy_hashing(&mut File::open(path)?, &mut io::sink())
}

/// Size and time of a file, as written under its hash.
fn stamp(path: &Path) -> io::Result<String> {
    let metadata = fs::metadata(path)?;
    let at = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Ok(format!("{} {}", metadata.len(), at.as_nanos()))
}

/// What is written next to a file.
struct Record {
    hash: String,
    stamp: Option<String>,
    /// The hash of the download the file was unpacked from. Older records do not have it.
    from: Option<String>,
}

impl Record {
    /// Whether the file came from the download `entry` names. An older record is told by the hash of the file.
    fn state(&self, entry: &Entry) -> FileState {
        let current = match &self.from {
            Some(from) => *from == entry.sha256,
            None => entry.unpacked.as_ref() == Some(&self.hash),
        };
        if current {
            FileState::Ok
        } else {
            FileState::Outdated
        }
    }
}

fn record(folder: &Path, entry: &Entry) -> Option<Record> {
    let text = fs::read_to_string(sidecar(folder, entry)).ok()?;
    let mut lines = text.lines().map(str::trim);
    Some(Record {
        hash: lines.next()?.to_owned(),
        stamp: lines.next().map(str::to_owned),
        from: lines.next().map(str::to_owned),
    })
}

/// How the files being written are named until they are whole.
const UNFINISHED: &str = ".unfinished-";

fn unfinished(folder: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(UNFINISHED)
        .tempfile_in(folder)
}

/// A killed process leaves its unfinished files behind. Only call it while holding the folder's lock, or another
/// fetch's work goes with them.
fn remove_leftovers(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(UNFINISHED) {
            // Left where it is, it only takes room.
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// `from` is the hash of the download the file was unpacked from.
fn write_record(folder: &Path, entry: &Entry, hash: &str, from: &str) -> io::Result<()> {
    let stamp = stamp(&folder.join(&entry.name))?;
    let mut saved = unfinished(folder)?;
    writeln!(saved, "{hash}\n{stamp}\n{from}")?;
    saved.persist(sidecar(folder, entry)).map_err(|e| e.error)?;
    Ok(())
}

/// Reads the whole file and compares it with the hash saved when it was unpacked. It writes nothing.
pub fn check(folder: &Path, entry: &Entry) -> FileState {
    let path = folder.join(&entry.name);
    if !path.is_file() {
        return FileState::Missing;
    }
    match (record(folder, entry), hash_file(&path)) {
        (Some(saved), Ok(now)) if saved.hash == now => saved.state(entry),
        _ => FileState::Bad,
    }
}

/// [`check`] without reading a file whose size and time are those recorded: for every start of the program. A
/// change that keeps both passes here and is found by `check`. It writes nothing.
pub fn quick_check(folder: &Path, entry: &Entry) -> FileState {
    let path = folder.join(&entry.name);
    if !path.is_file() {
        return FileState::Missing;
    }
    match (record(folder, entry), stamp(&path)) {
        (Some(saved), Ok(now)) if saved.stamp.as_ref() == Some(&now) => saved.state(entry),
        _ => check(folder, entry),
    }
}

/// Waits for another fetch into the same folder to end, or for `cancel`.
/// `held` is called once if someone else has the folder, before waiting.
fn wait_for(lock: &File, cancel: &AtomicBool, held: &mut dyn FnMut()) -> Result<(), FetchError> {
    let mut told = false;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::WouldBlock) => {
                if !std::mem::replace(&mut told, true) {
                    held();
                }
                if cancel.load(Ordering::Relaxed) {
                    return Err(FetchError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::Error(source)) => {
                return Err(FetchError::Disk {
                    file: ".lock".into(),
                    source,
                });
            }
        }
    }
}

/// Gets every file `languages` need into `folder`, skipping those that are there, unchanged and from the download
/// `models.toml` names; an outdated file stays in place until its successor is whole. Reports each
/// change: `Queued` for every file that still has to be got (also while another fetch into the folder is waited
/// for), then `Fetching`, `Checking` and `Ready`. Stops at the first failure, when the server sends nothing for
/// [`STALL`], or at once when `cancel` is set; what arrived is kept for the next time.
pub fn fetch(
    folder: &Path,
    catalog: &Catalog,
    languages: &[Lang],
    source: Arc<dyn Source>,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(DownloadState),
) -> Result<(), FetchError> {
    let network = Network {
        source,
        cancel,
        stall: STALL,
    };
    fetch_from(folder, catalog, languages, &network, progress)
}

/// What one fetch needs to get bytes.
struct Network<'a> {
    source: Arc<dyn Source>,
    cancel: &'a AtomicBool,
    stall: Duration,
}

fn fetch_from(
    folder: &Path,
    catalog: &Catalog,
    languages: &[Lang],
    network: &Network,
    progress: &mut dyn FnMut(DownloadState),
) -> Result<(), FetchError> {
    let files = catalog.files_for(languages).map_err(FetchError::NoPack)?;
    let disk = |file: &str| {
        let file = file.to_owned();
        move |source| FetchError::Disk {
            file,
            source: plain(source),
        }
    };
    let mut report = |entry: &Entry, done: u64, status: DownloadStatus| {
        progress(DownloadState {
            file: entry.name.clone(),
            languages: languages
                .iter()
                .copied()
                .filter(|&lang| catalog.pack_for(lang) == Some(entry))
                .collect(),
            done,
            total: entry.bytes,
            status,
        });
    };
    let arrived = |entry: &Entry| fs::metadata(partial(folder, entry)).map_or(0, |m| m.len());
    fs::create_dir_all(folder).map_err(disk("model folder"))?;

    let wanted: Vec<&Entry> = files
        .iter()
        .copied()
        .filter(|entry| quick_check(folder, entry) != FileState::Ok)
        .collect();
    for entry in &wanted {
        report(entry, arrived(entry), DownloadStatus::Queued);
    }
    // Two programs (or two sessions) fetching into one folder would write into the same partial file.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.join(".lock"))
        .map_err(disk(".lock"))?;
    // With everything there, nothing was said to be queued yet, and the wait would be silent.
    let mut waiting = wanted.clone();
    let waited = wait_for(&lock, network.cancel, &mut || {
        if waiting.is_empty() {
            waiting.clone_from(&files);
            for entry in &waiting {
                report(entry, arrived(entry), DownloadStatus::Queued);
            }
        }
    });
    if let Err(error) = waited {
        for entry in &waiting {
            report(entry, arrived(entry), stopped(&error));
        }
        return Err(error);
    }
    remove_leftovers(folder);

    for entry in files {
        remove_old_partials(folder, entry);
        if check(folder, entry) == FileState::Ok {
            // A file from before the stamps, or one that was copied, is hashed once and then quick to check.
            if let Some(saved) = record(folder, entry)
                && (saved.from.is_none() || saved.stamp != stamp(&folder.join(&entry.name)).ok())
            {
                write_record(folder, entry, &saved.hash, &entry.sha256)
                    .map_err(disk(&entry.name))?;
            }
            report(entry, entry.bytes, DownloadStatus::Ready);
            continue;
        }
        let url = catalog.url(entry);
        let result = fetch_one(folder, entry, &url, network, &mut |done, status| {
            report(entry, done, status)
        });
        if let Err(error) = result {
            report(entry, arrived(entry), stopped(&error));
            return Err(error);
        }
        report(entry, entry.bytes, DownloadStatus::Ready);
    }
    Ok(())
}

fn stopped(error: &FetchError) -> DownloadStatus {
    match error {
        FetchError::Cancelled => DownloadStatus::Cancelled,
        other => DownloadStatus::Stopped(other.download_error()),
    }
}

/// Named after the download's hash too, so that what was kept of an older one is not carried on.
fn partial(folder: &Path, entry: &Entry) -> PathBuf {
    let short = entry.sha256.get(..12).unwrap_or(&entry.sha256);
    folder.join(format!("{}.{short}.part", entry.download))
}

/// Removes what was kept of other downloads of the same name. Only while holding the folder's lock.
fn remove_old_partials(folder: &Path, entry: &Entry) {
    let Ok(files) = fs::read_dir(folder) else {
        return;
    };
    let current = partial(folder, entry);
    let prefix = format!("{}.", entry.download);
    for file in files.flatten() {
        let name = file.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&prefix) && name.ends_with(".part") && file.path() != current {
            // Left where it is, it only takes room.
            let _ = fs::remove_file(file.path());
        }
    }
}

/// What the downloading thread sends.
enum Piece {
    /// The first message: the byte the answer starts at.
    From(u64),
    Bytes(Vec<u8>),
    End,
    Failed(String),
}

/// Asks for `url` on a thread of its own. A read can block for as long as the server is silent, so whoever waits
/// for the pieces can leave; the thread ends at its next send, or when the request times out.
fn download(source: Arc<dyn Source>, url: String, from: u64) -> io::Result<Receiver<Piece>> {
    let (send, receive) = mpsc::sync_channel(4);
    std::thread::Builder::new()
        .name("dhvani-fetch".into())
        .spawn(move || {
            let answer = match source.get(&url, from) {
                Ok(answer) => answer,
                Err(message) => {
                    let _ = send.send(Piece::Failed(message));
                    return;
                }
            };
            if send.send(Piece::From(answer.from)).is_err() {
                return;
            }
            let mut body = answer.body;
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let piece = match body.read(&mut buffer) {
                    Ok(0) => Piece::End,
                    Ok(n) => Piece::Bytes(buffer[..n].to_vec()),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => Piece::Failed(format!("the connection broke off ({})", e.kind())),
                };
                let last = !matches!(piece, Piece::Bytes(_));
                if send.send(piece).is_err() || last {
                    return;
                }
            }
        })?;
    Ok(receive)
}

/// The next piece, unless `cancel` is set or nothing comes for too long.
fn next(receive: &Receiver<Piece>, file: &str, network: &Network) -> Result<Piece, FetchError> {
    let failed = |message: String| FetchError::Network {
        file: file.to_owned(),
        message,
    };
    let since = Instant::now();
    loop {
        if network.cancel.load(Ordering::Relaxed) {
            return Err(FetchError::Cancelled);
        }
        match receive.recv_timeout(POLL) {
            Ok(Piece::Failed(message)) => return Err(failed(message)),
            Ok(piece) => return Ok(piece),
            Err(RecvTimeoutError::Timeout) if since.elapsed() >= network.stall => {
                let waited = network.stall.as_secs();
                return Err(failed(format!("nothing arrived for {waited} seconds")));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(failed("the download stopped".into()));
            }
        }
    }
}

fn fetch_one(
    folder: &Path,
    entry: &Entry,
    url: &str,
    network: &Network,
    report: &mut dyn FnMut(u64, DownloadStatus),
) -> Result<(), FetchError> {
    let disk = |e| FetchError::Disk {
        file: entry.name.clone(),
        source: plain(e),
    };
    let wrong_hash = || FetchError::WrongHash {
        file: entry.name.clone(),
    };
    let part = partial(folder, entry);
    let mut have = fs::metadata(&part).map_or(0, |m| m.len());
    if have > entry.bytes {
        fs::remove_file(&part).map_err(disk)?;
        have = 0;
    }

    if have < entry.bytes {
        report(have, DownloadStatus::Fetching);
        let receive = download(Arc::clone(&network.source), url.to_owned(), have).map_err(disk)?;
        let mut out = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(disk)?;
        let mut reported = have;
        loop {
            match next(&receive, &entry.name, network)? {
                Piece::From(from) if from != have => {
                    out.set_len(0).map_err(disk)?;
                    have = from;
                    reported = from;
                }
                Piece::From(_) | Piece::Failed(_) => {}
                Piece::End => break,
                Piece::Bytes(bytes) => {
                    have += bytes.len() as u64;
                    if have > entry.bytes {
                        drop(out);
                        fs::remove_file(&part).map_err(disk)?;
                        return Err(wrong_hash());
                    }
                    out.write_all(&bytes).map_err(disk)?;
                    if have - reported >= REPORT_EVERY {
                        reported = have;
                        report(have, DownloadStatus::Fetching);
                    }
                }
            }
        }
        if have < entry.bytes {
            return Err(FetchError::Network {
                file: entry.name.clone(),
                message: format!("the server stopped at {have} of {} bytes", entry.bytes),
            });
        }
    }

    report(entry.bytes, DownloadStatus::Checking);
    if hash_file(&part).map_err(disk)? != entry.sha256 {
        fs::remove_file(&part).map_err(disk)?;
        return Err(wrong_hash());
    }

    let mut packed = MultiGzDecoder::new(File::open(&part).map_err(disk)?);
    let mut unpacked = unfinished(folder).map_err(disk)?;
    let hash = copy_hashing(&mut packed, &mut unpacked).map_err(disk)?;
    unpacked.as_file().sync_all().map_err(disk)?;
    unpacked
        .persist(folder.join(&entry.name))
        .map_err(|e| disk(e.error))?;
    write_record(folder, entry, &hash, &entry.sha256).map_err(disk)?;
    fs::remove_file(&part).map_err(disk)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    fn gz(content: &[u8]) -> Vec<u8> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(content).expect("in memory");
        encoder.finish().expect("in memory")
    }

    /// What a Mac without a connection meets: the real client gives up at once and says so in words that name
    /// no file. Port 1 of this computer has nothing listening.
    #[test]
    fn a_server_that_cannot_be_reached_is_an_error_at_once() {
        let started = Instant::now();
        let answer = Https::default().get("https://127.0.0.1:1/file.gz", 0);
        let said = answer.err().expect("nothing answered");
        assert!(said.to_lowercase().contains("refused"), "{said}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    /// A server with one file body for every URL, which can break off, stall and not know ranges.
    #[derive(Default)]
    struct Server {
        body: Vec<u8>,
        /// Bytes sent by the next answer, after which the connection ends.
        break_after: Mutex<Option<usize>>,
        /// Bytes sent by every answer, after which nothing more comes, ever. 0: not even an answer.
        silent_after: Option<usize>,
        ignores_ranges: bool,
        asked: Mutex<Vec<u64>>,
    }

    impl Server {
        fn with(body: Vec<u8>) -> Server {
            Server {
                body,
                ..Server::default()
            }
        }

        fn asked(&self) -> Vec<u64> {
            self.asked.lock().expect("not poisoned").clone()
        }
    }

    /// Sends what it has and then blocks for good, as a dead connection does.
    struct Silent(io::Cursor<Vec<u8>>);

    impl Read for Silent {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let n = self.0.read(buffer)?;
            if n == 0 {
                loop {
                    std::thread::park();
                }
            }
            Ok(n)
        }
    }

    impl Source for Server {
        fn get(&self, _url: &str, from: u64) -> Result<Answer, String> {
            self.asked.lock().expect("not poisoned").push(from);
            let from = if self.ignores_ranges {
                0
            } else {
                from as usize
            };
            let rest = self.body[from..].to_vec();
            let body: Box<dyn Read + Send> = match self.silent_after {
                Some(0) => loop {
                    std::thread::park();
                },
                Some(n) => Box::new(Silent(io::Cursor::new(rest[..n].to_vec()))),
                None => match self.break_after.lock().expect("not poisoned").take() {
                    Some(n) => Box::new(io::Cursor::new(rest[..n].to_vec())),
                    None => Box::new(io::Cursor::new(rest)),
                },
            };
            Ok(Answer {
                from: from as u64,
                body,
            })
        }
    }

    /// Two helpers and one English pack, all with the same body.
    fn catalog(download: &[u8]) -> Catalog {
        let sha = hex(&Sha256::digest(download));
        let file = |kind: &str, name: &str| {
            format!(
                "{kind}\nfile = \"{name}.gz\"\nbytes = {}\nsha256 = \"{sha}\"\n",
                download.len()
            )
        };
        let text = format!(
            "revision = \"r\"\nurl = \"https://example.invalid/{{file}}\"\ndefault_languages = [\"en\"]\n\
             [[helper]]\n{}[[helper]]\n{}[[pack]]\nlanguages = [\"en\"]\n{}",
            file("kind = \"vad\"", "vad.onnx"),
            file("kind = \"language-id\"", "lid.bin"),
            file("", "en.tzf"),
        );
        Catalog::parse(&text).expect("valid")
    }

    fn content() -> Vec<u8> {
        (0..300_000u32)
            .flat_map(|i| i.wrapping_mul(i).to_le_bytes())
            .collect()
    }

    fn run(
        folder: &Path,
        catalog: &Catalog,
        server: &Arc<Server>,
    ) -> (Result<(), FetchError>, Vec<DownloadState>) {
        let mut states = Vec::new();
        let cancel = AtomicBool::new(false);
        let result = fetch(
            folder,
            catalog,
            &[Lang::ENGLISH],
            server.clone(),
            &cancel,
            &mut |s| states.push(s),
        );
        (result, states)
    }

    #[test]
    fn fetches_checks_and_unpacks_then_skips_what_is_there() {
        let content = content();
        let download = gz(&content);
        let catalog = catalog(&download);
        let server = Arc::new(Server::with(download));
        let folder = tempfile::tempdir().expect("temp folder");

        let (result, states) = run(folder.path(), &catalog, &server);
        result.expect("fetched");
        for entry in catalog.files_for(&[Lang::ENGLISH]).expect("served") {
            assert_eq!(
                fs::read(folder.path().join(&entry.name)).expect("there"),
                content
            );
            assert_eq!(check(folder.path(), entry), FileState::Ok);
            assert!(!partial(folder.path(), entry).exists());
        }
        assert_eq!(
            states.last().map(|s| s.status.clone()),
            Some(DownloadStatus::Ready)
        );
        assert_eq!(
            states.last().map(|s| s.languages.clone()),
            Some(vec![Lang::ENGLISH])
        );
        assert!(
            states[0].languages.is_empty(),
            "a helper serves every language"
        );
        let queued: Vec<&str> = states
            .iter()
            .take_while(|s| s.status == DownloadStatus::Queued)
            .map(|s| s.file.as_str())
            .collect();
        assert_eq!(queued, ["vad.onnx", "lid.bin", "en.tzf"]);

        server.asked.lock().expect("not poisoned").clear();
        let (result, states) = run(folder.path(), &catalog, &server);
        result.expect("nothing to do");
        assert!(server.asked().is_empty());
        assert!(states.iter().all(|s| s.status == DownloadStatus::Ready));
    }

    #[test]
    fn a_changed_byte_is_bad_and_is_fetched_again() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let server = Arc::new(Server::with(download));
        let folder = tempfile::tempdir().expect("temp folder");
        run(folder.path(), &catalog, &server).0.expect("fetched");

        let entry = catalog.pack_for(Lang::ENGLISH).expect("served");
        let path = folder.path().join(&entry.name);
        let mut bytes = fs::read(&path).expect("there");
        bytes[1000] ^= 1;
        fs::write(&path, bytes).expect("written");
        assert_eq!(check(folder.path(), entry), FileState::Bad);
        run(folder.path(), &catalog, &server).0.expect("repaired");
        assert_eq!(check(folder.path(), entry), FileState::Ok);

        fs::remove_file(sidecar(folder.path(), entry)).expect("removed");
        assert_eq!(check(folder.path(), entry), FileState::Bad, "never checked");
        fs::remove_file(&path).expect("removed");
        assert_eq!(check(folder.path(), entry), FileState::Missing);
    }

    #[test]
    fn a_broken_download_carries_on_where_it_stopped() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let server = Arc::new(Server::with(download));
        *server.break_after.lock().expect("not poisoned") = Some(1000);
        let folder = tempfile::tempdir().expect("temp folder");

        let (result, states) = run(folder.path(), &catalog, &server);
        assert!(
            matches!(result, Err(FetchError::Network { .. })),
            "{result:?}"
        );
        assert!(matches!(
            states.last().map(|s| (&s.status, s.done)),
            Some((DownloadStatus::Stopped(DownloadError::Network(_)), 1000))
        ));
        assert!(
            !folder.path().join("vad.onnx").exists(),
            "half a file is never loaded"
        );

        run(folder.path(), &catalog, &server).0.expect("finished");
        assert_eq!(server.asked()[1], 1000);
        assert_eq!(
            fs::read(folder.path().join("vad.onnx")).expect("there"),
            content()
        );
    }

    #[test]
    fn cancelling_keeps_what_arrived() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let server = Arc::new(Server::with(download));
        let folder = tempfile::tempdir().expect("temp folder");
        let cancel = AtomicBool::new(false);
        let mut states = Vec::new();
        // Cancel from the first progress report that has bytes behind it.
        let result = fetch(
            folder.path(),
            &catalog,
            &[Lang::ENGLISH],
            server.clone(),
            &cancel,
            &mut |state| {
                if state.done > 0 {
                    cancel.store(true, Ordering::Relaxed);
                }
                states.push(state);
            },
        );
        assert!(matches!(result, Err(FetchError::Cancelled)), "{result:?}");
        let last = states.last().expect("reported");
        assert_eq!(last.status, DownloadStatus::Cancelled);
        assert!(last.done > 0 && last.done < last.total, "{last:?}");
        assert!(!folder.path().join("vad.onnx").exists());

        run(folder.path(), &catalog, &server).0.expect("carried on");
        assert_eq!(
            server.asked().last(),
            Some(&0),
            "the pack, not started before"
        );
        assert_eq!(server.asked()[1], last.done);
    }

    #[test]
    fn waiting_for_another_fetch_can_be_cancelled() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let folder = tempfile::tempdir().expect("temp folder");
        let other = File::create(folder.path().join(".lock")).expect("lock file");
        other.lock().expect("locked");
        let cancel = AtomicBool::new(false);
        let mut states = Vec::new();
        let result = fetch(
            folder.path(),
            &catalog,
            &[Lang::ENGLISH],
            Arc::new(Server::with(download)),
            &cancel,
            &mut |state| {
                states.push((state.file.clone(), state.status.clone()));
                // All three are said to be waiting before the lock is waited for.
                if states.len() == 3 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert!(matches!(result, Err(FetchError::Cancelled)), "{result:?}");
        let of = |status: DownloadStatus| states.iter().filter(|s| s.1 == status).count();
        assert_eq!(
            (of(DownloadStatus::Queued), of(DownloadStatus::Cancelled)),
            (3, 3)
        );
    }

    #[test]
    fn a_wait_with_everything_there_is_not_silent() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let folder = tempfile::tempdir().expect("temp folder");
        let server = Arc::new(Server::with(download));
        run(folder.path(), &catalog, &server).0.expect("fetched");
        let other = File::create(folder.path().join(".lock")).expect("lock file");
        other.lock().expect("locked");
        let cancel = AtomicBool::new(true);
        let mut states = Vec::new();
        let result = fetch(
            folder.path(),
            &catalog,
            &[Lang::ENGLISH],
            server,
            &cancel,
            &mut |state| states.push(state.status),
        );
        assert!(matches!(result, Err(FetchError::Cancelled)), "{result:?}");
        let mut expected = vec![DownloadStatus::Queued; 3];
        expected.extend(vec![DownloadStatus::Cancelled; 3]);
        assert_eq!(states, expected);
    }

    #[test]
    fn a_file_that_cannot_be_unpacked_whole_is_never_under_its_name() {
        // The download is as the catalog says, and the gzip stream in it is cut off.
        let mut download = gz(&content());
        download.truncate(download.len() - 100);
        let catalog = catalog(&download);
        let folder = tempfile::tempdir().expect("temp folder");
        let (result, _) = run(folder.path(), &catalog, &Arc::new(Server::with(download)));
        assert!(result.is_err());
        let left: Vec<String> = fs::read_dir(folder.path())
            .expect("readable")
            .map(|e| {
                e.expect("readable")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        for entry in catalog.files_for(&[Lang::ENGLISH]).expect("served") {
            assert!(!left.contains(&entry.name), "{left:?}");
        }
        assert!(!left.iter().any(|n| n.starts_with(UNFINISHED)), "{left:?}");
    }

    #[test]
    fn what_a_killed_process_left_is_removed_by_the_next_fetch() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let folder = tempfile::tempdir().expect("temp folder");
        let leftover = folder.path().join(format!("{UNFINISHED}abc123"));
        fs::write(&leftover, b"half a pack").expect("written");
        let (result, _) = run(folder.path(), &catalog, &Arc::new(Server::with(download)));
        result.expect("fetched");
        assert!(!leftover.exists());
    }

    /// Fetches from a silent server on a short leash.
    fn from_silence(
        silent_after: usize,
        stall: Duration,
        cancel_after: Option<Duration>,
    ) -> (Result<(), FetchError>, Vec<DownloadState>, Duration) {
        let download = gz(&content());
        let catalog = catalog(&download);
        let folder = tempfile::tempdir().expect("temp folder");
        let cancel = Arc::new(AtomicBool::new(false));
        if let Some(after) = cancel_after {
            let cancel = Arc::clone(&cancel);
            std::thread::spawn(move || {
                std::thread::sleep(after);
                cancel.store(true, Ordering::Relaxed);
            });
        }
        let network = Network {
            source: Arc::new(Server {
                silent_after: Some(silent_after),
                ..Server::with(download)
            }),
            cancel: &cancel,
            stall,
        };
        let mut states = Vec::new();
        let started = Instant::now();
        let result = fetch_from(
            folder.path(),
            &catalog,
            &[Lang::ENGLISH],
            &network,
            &mut |s| states.push(s),
        );
        (result, states, started.elapsed())
    }

    #[test]
    fn cancel_works_while_nothing_arrives() {
        // Before the server answers at all, and in the middle of the body.
        for silent_after in [0, 1000] {
            let (result, states, took) = from_silence(
                silent_after,
                Duration::from_secs(60),
                Some(Duration::from_millis(100)),
            );
            assert!(matches!(result, Err(FetchError::Cancelled)), "{result:?}");
            assert!(took < Duration::from_secs(5), "{took:?}");
            let last = states.last().expect("reported");
            assert_eq!(
                (&last.status, last.done),
                (&DownloadStatus::Cancelled, silent_after as u64)
            );
        }
    }

    #[test]
    fn a_stalled_server_is_given_up_and_what_arrived_is_kept() {
        let (result, states, took) = from_silence(1000, Duration::from_millis(200), None);
        assert!(
            matches!(&result, Err(FetchError::Network { message, .. }) if message.contains("nothing arrived")),
            "{result:?}"
        );
        assert!(took < Duration::from_secs(5), "{took:?}");
        assert_eq!(states.last().map(|s| s.done), Some(1000));
        assert_eq!(STALL, Duration::from_secs(120), "minutes, not half an hour");
    }

    #[test]
    fn the_start_up_check_hashes_only_what_changed_size_or_time() {
        let download = gz(&content());
        let mut catalog = catalog(&download);
        let server = Arc::new(Server::with(download));
        let folder = tempfile::tempdir().expect("temp folder");
        run(folder.path(), &catalog, &server).0.expect("fetched");
        let entry = &catalog.pack_for(Lang::ENGLISH).expect("served").clone();
        let path = folder.path().join(&entry.name);
        assert_eq!(quick_check(folder.path(), entry), FileState::Ok);

        // Same size, and the time put back: only the full check can see it.
        let time = fs::metadata(&path)
            .and_then(|m| m.modified())
            .expect("time");
        let mut bytes = fs::read(&path).expect("there");
        bytes[1000] ^= 1;
        fs::write(&path, &bytes).expect("written");
        let file = OpenOptions::new().write(true).open(&path).expect("open");
        file.set_modified(time).expect("time set");
        assert_eq!(quick_check(folder.path(), entry), FileState::Ok);
        assert_eq!(check(folder.path(), entry), FileState::Bad);

        // An ordinary change moves the time, and is found at start-up.
        file.set_modified(time + Duration::from_secs(1))
            .expect("time set");
        assert_eq!(quick_check(folder.path(), entry), FileState::Bad);
        // So is another size.
        file.set_modified(time).expect("time set");
        file.set_len(bytes.len() as u64 - 1).expect("cut");
        assert_eq!(quick_check(folder.path(), entry), FileState::Bad);

        // A record without size and time, as older versions wrote, is checked by hash and then stamped.
        run(folder.path(), &catalog, &server).0.expect("repaired");
        let saved = record(folder.path(), entry).expect("record");
        let (hash, stamped) = (saved.hash, saved.stamp);
        assert!(stamped.is_some());
        catalog.set_unpacked(&entry.name, &hash);
        let entry = &catalog.pack_for(Lang::ENGLISH).expect("served").clone();
        fs::write(sidecar(folder.path(), entry), format!("{hash}\n")).expect("written");
        assert_eq!(quick_check(folder.path(), entry), FileState::Ok);
        assert_eq!(
            record(folder.path(), entry).expect("record").stamp,
            None,
            "a check writes nothing"
        );
        run(folder.path(), &catalog, &server)
            .0
            .expect("nothing to get");
        assert_eq!(record(folder.path(), entry).expect("record").stamp, stamped);
    }

    #[test]
    fn a_disk_error_never_names_a_path() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let server = Arc::new(Server::with(download));
        // A file where the folder should be: every way in fails.
        let parent = tempfile::tempdir().expect("temp folder");
        let folder = parent.path().join("a-users-name");
        fs::write(&folder, "not a folder").expect("written");
        let (result, _) = run(&folder, &catalog, &server);
        let error = result.expect_err("no folder");
        assert!(matches!(error, FetchError::Disk { .. }), "{error:?}");
        assert!(
            !format!("{error} {error:?}").contains("a-users-name"),
            "{error:?}"
        );
        // What a temporary file says about a folder that is not there holds the whole path; it is dropped.
        let told = NamedTempFile::new_in(parent.path().join("a-users-name/x")).expect_err("fails");
        assert!(told.to_string().contains("a-users-name"), "{told}");
        assert!(!plain(told).to_string().contains("a-users-name"));
    }

    #[test]
    fn a_server_that_ignores_ranges_starts_over() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let server = Arc::new(Server {
            ignores_ranges: true,
            break_after: Mutex::new(Some(1000)),
            ..Server::with(download)
        });
        let folder = tempfile::tempdir().expect("temp folder");
        run(folder.path(), &catalog, &server)
            .0
            .expect_err("broke off");
        run(folder.path(), &catalog, &server).0.expect("finished");
        assert_eq!(
            fs::read(folder.path().join("en.tzf")).expect("there"),
            content()
        );
    }

    #[test]
    fn another_file_than_expected_is_thrown_away() {
        let download = gz(&content());
        let catalog = catalog(&download);
        let mut wrong = download.clone();
        wrong[50] ^= 1;
        let folder = tempfile::tempdir().expect("temp folder");
        for body in [wrong, [download.clone(), b"more".to_vec()].concat()] {
            let (result, _) = run(folder.path(), &catalog, &Arc::new(Server::with(body)));
            assert!(
                matches!(result, Err(FetchError::WrongHash { .. })),
                "{result:?}"
            );
            let vad = catalog.vad().expect("listed");
            assert!(!partial(folder.path(), vad).exists());
            assert!(!folder.path().join("vad.onnx").exists());
        }
    }

    /// The catalogue of a later revision: other bytes under the same names.
    fn later() -> (Vec<u8>, Vec<u8>) {
        let content: Vec<u8> = content().iter().map(|byte| byte ^ 0x5a).collect();
        let download = gz(&content);
        (content, download)
    }

    #[test]
    fn a_new_revision_is_fetched_and_the_old_file_serves_until_it_is_whole() {
        let old = content();
        let (new, newer_download) = later();
        let first = catalog(&gz(&old));
        let second = catalog(&newer_download);
        let folder = tempfile::tempdir().expect("temp folder");
        run(folder.path(), &first, &Arc::new(Server::with(gz(&old))))
            .0
            .expect("fetched");
        let entry = second.vad().expect("listed");
        let path = folder.path().join(&entry.name);
        assert_eq!(check(folder.path(), entry), FileState::Outdated);
        assert_eq!(quick_check(folder.path(), entry), FileState::Outdated);

        // The connection breaks off halfway: the old file is as it was, and still usable.
        let server = Arc::new(Server::with(newer_download.clone()));
        *server.break_after.lock().expect("not poisoned") = Some(newer_download.len() / 2);
        let (result, _) = run(folder.path(), &second, &server);
        assert!(
            matches!(result, Err(FetchError::Network { .. })),
            "{result:?}"
        );
        assert_eq!(fs::read(&path).expect("there"), old);
        assert_eq!(quick_check(folder.path(), entry), FileState::Outdated);

        let (result, _) = run(folder.path(), &second, &server);
        result.expect("fetched");
        assert_eq!(
            server.asked()[1],
            (newer_download.len() / 2) as u64,
            "carried on"
        );
        for entry in second.files_for(&[Lang::ENGLISH]).expect("served") {
            assert_eq!(
                fs::read(folder.path().join(&entry.name)).expect("there"),
                new
            );
            assert_eq!(quick_check(folder.path(), entry), FileState::Ok);
        }
    }

    #[test]
    fn what_was_kept_of_an_older_download_is_not_carried_on() {
        let (_, newer_download) = later();
        let first = catalog(&gz(&content()));
        let second = catalog(&newer_download);
        let folder = tempfile::tempdir().expect("temp folder");
        let server = Arc::new(Server::with(gz(&content())));
        *server.break_after.lock().expect("not poisoned") = Some(1000);
        run(folder.path(), &first, &server)
            .0
            .expect_err("broke off");
        let kept = partial(folder.path(), first.vad().expect("listed"));
        assert!(kept.exists());

        let server = Arc::new(Server::with(newer_download));
        run(folder.path(), &second, &server).0.expect("fetched");
        assert_eq!(server.asked()[0], 0, "from the start");
        assert!(!kept.exists(), "and the old piece is gone");
    }

    #[test]
    fn a_record_without_the_download_is_told_by_the_hash_of_the_file() {
        let content = content();
        let download = gz(&content);
        let mut catalog = catalog(&download);
        let folder = tempfile::tempdir().expect("temp folder");
        run(folder.path(), &catalog, &Arc::new(Server::with(download)))
            .0
            .expect("fetched");
        let hash = hex(&Sha256::digest(&content));
        let entry = catalog.vad().expect("listed").clone();
        // As the first fetches wrote it: the hash of the file and nothing else.
        fs::write(sidecar(folder.path(), &entry), format!("{hash}\n")).expect("written");
        assert_eq!(check(folder.path(), &entry), FileState::Outdated);
        let known = Entry {
            unpacked: Some(hash.clone()),
            ..entry.clone()
        };
        assert_eq!(check(folder.path(), &known), FileState::Ok);
        let other = Entry {
            unpacked: Some("0".repeat(64)),
            ..entry.clone()
        };
        assert_eq!(check(folder.path(), &other), FileState::Outdated);

        // A fetch names the download in the record, without asking for anything.
        catalog.set_unpacked(&entry.name, &hash);
        let server = Arc::new(Server::default());
        run(folder.path(), &catalog, &server)
            .0
            .expect("nothing to get");
        assert!(server.asked().is_empty());
        assert_eq!(check(folder.path(), &entry), FileState::Ok);
    }
}
