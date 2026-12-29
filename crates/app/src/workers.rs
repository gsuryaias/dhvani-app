//! The work that must not happen on the main thread: recognition, looking at the language files and fetching
//! them. Each answers with a [`Msg`] into the one queue. The microphone's worker is inside `CaptureMic`.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dhvani_asr::store::{self, FetchError, Source};
use dhvani_asr::{Catalog, Worker};
use dhvani_core::{DownloadError, DownloadStatus, Lang, SpeechOptions, Utterance};

use crate::app::{Msg, Speech, Store};

/// Where a worker puts what it found.
pub type Post = Arc<dyn Fn(Msg) + Send + Sync>;

/// The speech thread of the asr crate.
pub struct SpeechThread(Worker);

impl SpeechThread {
    /// It opens the engine with no language; the app asks for them once it has looked at the files.
    pub fn start(models: PathBuf, post: Post) -> io::Result<SpeechThread> {
        let worker = Worker::for_folder(models, Vec::new(), move |event| post(Msg::Speech(event)))?;
        Ok(SpeechThread(worker))
    }
}

impl Speech for SpeechThread {
    fn transcribe(&self, audio: Utterance, want: SpeechOptions) {
        self.0.transcribe(audio, want);
    }

    fn set_languages(&self, languages: Vec<Lang>) {
        self.0.set_languages(languages);
    }

    fn check_dictionary(&self, entries: Vec<String>) {
        self.0.check_dictionary(entries);
    }
}

/// The model folder and the network.
pub struct DiskStore {
    folder: PathBuf,
    catalog: Arc<Catalog>,
    source: Arc<dyn Source>,
    post: Post,
    /// Of the download that runs now.
    cancel: Arc<AtomicBool>,
}

impl DiskStore {
    pub fn new(
        folder: PathBuf,
        catalog: Arc<Catalog>,
        source: Arc<dyn Source>,
        post: Post,
    ) -> DiskStore {
        DiskStore {
            folder,
            catalog,
            source,
            post,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
        match std::thread::Builder::new().name(name.into()).spawn(work) {
            Ok(_) => true,
            Err(error) => {
                tracing::error!("no thread: {error}");
                false
            }
        }
    }
}

fn download_error(error: &FetchError) -> Option<DownloadError> {
    match error {
        FetchError::Cancelled => None,
        FetchError::NoPack(lang) => Some(DownloadError::Network(format!("no download for {lang}"))),
        FetchError::Network { message, .. } => Some(DownloadError::Network(message.clone())),
        FetchError::WrongHash { .. } => Some(DownloadError::WrongHash),
        FetchError::Disk { source, .. } => Some(DownloadError::Disk(source.to_string())),
    }
}

/// The store skips a file whose hash is right. One that could not be loaded is fetched anew by setting aside the
/// note of its hash, which lies next to it as `<name>.sha256`.
fn set_aside(folder: &Path, files: &[String]) -> Vec<(PathBuf, PathBuf)> {
    files
        .iter()
        .filter_map(|file| {
            let note = folder.join(format!("{file}.sha256"));
            let aside = folder.join(format!("{file}.sha256.was"));
            std::fs::rename(&note, &aside).ok().map(|()| (note, aside))
        })
        .collect()
}

/// Where nothing new arrived, the note goes back, so that things are as they were before the attempt.
fn put_back(aside: Vec<(PathBuf, PathBuf)>) {
    for (note, aside) in aside {
        let done = if note.exists() {
            std::fs::remove_file(&aside)
        } else {
            std::fs::rename(&aside, &note)
        };
        if let Err(error) = done {
            tracing::warn!("a language file's note could not be tidied: {error}");
        }
    }
}

impl Store for DiskStore {
    fn check(&mut self, languages: Vec<Lang>) {
        let (folder, catalog, post) =
            (self.folder.clone(), self.catalog.clone(), self.post.clone());
        DiskStore::spawn("dhvani-check", move || {
            let served: Vec<Lang> = languages
                .into_iter()
                .filter(|&l| catalog.pack_for(l).is_some())
                .collect();
            // A file whose size or time changed is read in full here, away from the main thread.
            let found = catalog
                .files_for(&served)
                .unwrap_or_default()
                .into_iter()
                .map(|entry| (entry.name.clone(), store::quick_check(&folder, entry)))
                .collect();
            post(Msg::Checked(found));
        });
    }

    fn fetch(&mut self, number: u64, languages: Vec<Lang>, again: Vec<String>) {
        // The one before lets go of the folder's lock first; the new one waits for it.
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        let (folder, catalog, source, post) = (
            self.folder.clone(),
            self.catalog.clone(),
            self.source.clone(),
            self.post.clone(),
        );
        let started = {
            let post = post.clone();
            DiskStore::spawn("dhvani-download", move || {
                let aside = set_aside(&folder, &again);
                // A report for every piece would wake the main thread thousands of times.
                let mut last: HashMap<String, (DownloadStatus, u8)> = HashMap::new();
                let result = store::fetch(
                    &folder,
                    &catalog,
                    &languages,
                    source,
                    &cancel,
                    &mut |state| {
                        let now = (state.status.clone(), state.percent());
                        if last.get(&state.file) != Some(&now) {
                            last.insert(state.file.clone(), now);
                            post(Msg::Fetched(number, state));
                        }
                    },
                );
                put_back(aside);
                let error = result.as_ref().err().and_then(download_error);
                match &result {
                    Ok(()) => tracing::info!("the download is complete"),
                    Err(FetchError::Cancelled) => tracing::info!("the download was cancelled"),
                    Err(error) => tracing::warn!("the download stopped: {error}"),
                }
                post(Msg::FetchEnded(number, error));
            })
        };
        if !started {
            let error = DownloadError::Disk("no thread".into());
            post(Msg::FetchEnded(number, Some(error)));
        }
    }

    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_set_aside_comes_back_unless_a_new_one_was_written() {
        let folder = std::env::temp_dir().join(format!("dhvani-notes-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        for name in ["kept", "replaced"] {
            std::fs::write(folder.join(format!("{name}.sha256")), "old").expect("written");
        }
        let files = ["kept".to_owned(), "replaced".to_owned(), "never".to_owned()];
        let aside = set_aside(&folder, &files);
        assert_eq!(aside.len(), 2);
        assert!(!folder.join("kept.sha256").exists());
        std::fs::write(folder.join("replaced.sha256"), "new").expect("written");
        put_back(aside);
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).ok();
        assert_eq!(read("kept.sha256").as_deref(), Some("old"));
        assert_eq!(read("replaced.sha256").as_deref(), Some("new"));
        assert_eq!(read("kept.sha256.was"), None);
        assert_eq!(read("replaced.sha256.was"), None);
        std::fs::remove_dir_all(&folder).expect("removed");
    }
}
