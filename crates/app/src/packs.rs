//! Which language files are there, which are loaded, and what the state machine is told about them. No thread
//! and no clock: the download and speech workers report, and this says what follows.
//!
//! The machine hears `Ready` for a file only once the engine has loaded it. A file that is on disk and only has
//! to be loaded is not mentioned at all, so that a press is taken meanwhile (see [`Packs::reports`]).

use std::collections::HashMap;
use std::sync::Arc;

use dhvani_asr::Catalog;
use dhvani_asr::catalog::{Entry, Kind};
use dhvani_asr::store::FileState;
use dhvani_core::{DownloadError, DownloadState, DownloadStatus, Lang};

/// Why a language that is wanted cannot be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NotDownloaded(Lang),
    DownloadStopped(Lang),
    /// It is on disk and could not be loaded.
    Unusable(Lang),
    /// No file of the catalogue serves it: only a settings file typed by hand can name one.
    NoFiles(Lang),
}

pub struct Packs {
    catalog: Arc<Catalog>,
    /// What the check of the files found. A file not named here has not been looked at.
    disk: HashMap<String, FileState>,
    /// What the download worker last said, by file.
    fetch: HashMap<String, DownloadState>,
    /// What the speech thread was last asked to load.
    asked: Vec<Lang>,
    loaded: Vec<Lang>,
    /// Load requests not answered. The speech thread loads once when it starts, unasked.
    pending: u32,
    told: HashMap<String, DownloadState>,
    /// The files of the running or last download, for its progress bar.
    getting: Vec<String>,
    /// Those of them that are on disk, could not be loaded and are being fetched anew.
    again: Vec<String>,
}

impl Packs {
    pub fn new(catalog: Arc<Catalog>) -> Packs {
        Packs {
            catalog,
            disk: HashMap::new(),
            fetch: HashMap::new(),
            asked: Vec::new(),
            loaded: Vec::new(),
            pending: 1,
            told: HashMap::new(),
            getting: Vec::new(),
            again: Vec::new(),
        }
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    fn pack(&self, lang: Lang) -> Option<&Entry> {
        self.catalog.pack_for(lang)
    }

    /// The files `langs` need: the helpers, then each pack once. A language nothing serves is left out.
    pub fn files(&self, langs: &[Lang]) -> Vec<&Entry> {
        let served: Vec<Lang> = langs
            .iter()
            .copied()
            .filter(|&lang| self.pack(lang).is_some())
            .collect();
        self.catalog.files_for(&served).unwrap_or_default()
    }

    fn helpers(&self) -> impl Iterator<Item = &Entry> {
        self.catalog
            .vad()
            .into_iter()
            .chain(self.catalog.language_id())
    }

    /// Whether any file of the catalogue serves `lang`.
    pub fn has_files(&self, lang: Lang) -> bool {
        self.pack(lang).is_some()
    }

    /// Whole on disk. An outdated file counts: it serves until its successor is there.
    fn present(&self, file: &str) -> bool {
        matches!(
            self.disk.get(file),
            Some(FileState::Ok | FileState::Outdated)
        )
    }

    fn outdated(&self, file: &str) -> bool {
        self.disk.get(file) == Some(&FileState::Outdated)
    }

    /// What a download of `langs` transfers: what they lack, and the newer files, which the download worker takes
    /// along whenever it runs.
    pub fn bytes_to_fetch(&self, langs: &[Lang]) -> u64 {
        self.files(langs)
            .iter()
            .filter(|e| self.needed(e, langs) || self.outdated(&e.name))
            .map(|e| e.bytes)
            .sum()
    }

    /// The size for a button that downloads what `langs` lack: nought when they lack nothing.
    pub fn download_bytes(&self, langs: &[Lang]) -> u64 {
        if self.bytes_to_get(langs) == 0 {
            0
        } else {
            self.bytes_to_fetch(langs)
        }
    }

    /// Bytes of the newer files there are for `langs`, which only the user fetches.
    pub fn outdated_bytes(&self, langs: &[Lang]) -> u64 {
        self.files(langs)
            .iter()
            .filter(|e| self.outdated(&e.name))
            .map(|e| e.bytes)
            .sum()
    }

    /// The speech thread keeps a pack it has, so a newer file is read only when the pack is dropped and asked for
    /// again: what to ask for first and then, if `file` is the pack of a language that is in use.
    pub fn reload_request(
        &mut self,
        file: &str,
        enabled: &[Lang],
    ) -> Option<(Vec<Lang>, Vec<Lang>)> {
        let with = self.loadable(enabled);
        let without: Vec<Lang> = with
            .iter()
            .copied()
            .filter(|&lang| self.pack(lang).is_none_or(|p| p.name != file))
            .collect();
        if without == with {
            return None;
        }
        self.asked.clone_from(&with);
        self.pending += 2;
        Some((without, with))
    }

    /// Ask the speech thread for the same languages once more: one it was to have is not there.
    pub fn ask_again(&mut self) {
        self.asked.clear();
    }

    /// The pack of `lang` and both helpers are on disk.
    pub fn on_disk(&self, lang: Lang) -> bool {
        self.pack(lang).is_some_and(|e| self.present(&e.name))
            && self.helpers().all(|e| self.present(&e.name))
    }

    /// On disk and able to be loaded, as far as is known: what a language card calls ready.
    pub fn usable(&self, lang: Lang) -> bool {
        self.on_disk(lang) && !self.files(&[lang]).iter().any(|e| self.broken(e, &[lang]))
    }

    /// The file is there and the speech thread could not load it. Only fetching it anew can help.
    fn broken(&self, entry: &Entry, langs: &[Lang]) -> bool {
        self.present(&entry.name) && self.failed_to_load(entry, &self.served_by(entry, langs))
    }

    fn needed(&self, entry: &Entry, langs: &[Lang]) -> bool {
        !self.present(&entry.name) || self.broken(entry, langs)
    }

    /// Languages were asked of the speech thread and it has not answered.
    pub fn loading(&self) -> bool {
        self.pending > 0 && !self.asked.is_empty()
    }

    pub fn is_ready(&self, lang: Lang) -> bool {
        self.loaded.contains(&lang)
    }

    /// The check of the files is done.
    pub fn checked(&mut self, found: Vec<(String, FileState)>) {
        for (file, state) in &found {
            // It got there another way, say copied by hand: what an earlier download said no longer holds.
            let over = self
                .fetch
                .get(file)
                .is_some_and(|last| !Packs::coming(&last.status));
            if *state == FileState::Ok && over {
                self.fetch.remove(file);
            }
        }
        self.disk.extend(found);
    }

    /// The download worker reports one file. Gives the file's name when a newer revision of one that was in use
    /// has arrived.
    pub fn fetched(&mut self, state: DownloadState) -> Option<String> {
        let mut renewed = None;
        if state.status == DownloadStatus::Ready {
            if self.disk.insert(state.file.clone(), FileState::Ok) == Some(FileState::Outdated) {
                renewed = Some(state.file.clone());
            }
            // One that could not be loaded is new now: ask for its language again.
            if let Some(at) = self.again.iter().position(|file| *file == state.file) {
                self.again.remove(at);
                self.asked.clear();
            }
        }
        self.fetch.insert(state.file.clone(), state);
        renewed
    }

    /// A download of what `langs` lack is about to start. It gives the files that are on disk and must be
    /// fetched anew, which the download worker would otherwise skip.
    pub fn begin_fetch(&mut self, langs: &[Lang]) -> Vec<String> {
        let wanted: Vec<(String, u64, Vec<Lang>)> = self
            .files(langs)
            .into_iter()
            // The download worker replaces outdated files whenever it runs, so they belong in what it shows.
            .filter(|e| self.needed(e, langs) || self.outdated(&e.name))
            .map(|e| (e.name.clone(), e.bytes, self.served_by(e, langs)))
            .collect();
        self.again = self
            .files(langs)
            .into_iter()
            .filter(|e| self.broken(e, langs))
            .map(|e| e.name.clone())
            .collect();
        self.fetch.clear();
        self.getting = wanted.iter().map(|w| w.0.clone()).collect();
        for (file, total, languages) in wanted {
            let queued = DownloadState {
                file: file.clone(),
                languages,
                done: 0,
                total,
                status: DownloadStatus::Queued,
            };
            self.fetch.insert(file, queued);
        }
        self.again.clone()
    }

    /// The download ended, with `error` if it stopped by itself. The worker speaks only of the file it was on, so
    /// those it never reached are settled here: left as queued they would count as on their way for ever. A
    /// language that failed to load before is tried again.
    pub fn end_fetch(&mut self, error: Option<&DownloadError>) {
        let end = error.map_or(DownloadStatus::Cancelled, |error| {
            DownloadStatus::Stopped(error.clone())
        });
        for state in self.fetch.values_mut() {
            if Packs::coming(&state.status) {
                state.status = end.clone();
            }
        }
        self.again.clear();
        if self.asked.iter().any(|lang| !self.loaded.contains(lang)) {
            self.asked.clear();
        }
    }

    /// The languages that can be loaded from what is on disk, in the order of `enabled`.
    pub fn loadable(&self, enabled: &[Lang]) -> Vec<Lang> {
        enabled
            .iter()
            .copied()
            .filter(|&lang| self.on_disk(lang))
            .collect()
    }

    /// What to ask the speech thread to load now, if that changed. The answer comes to [`Packs::loaded`].
    pub fn load_request(&mut self, enabled: &[Lang]) -> Option<Vec<Lang>> {
        let want = self.loadable(enabled);
        if want == self.asked {
            return None;
        }
        self.asked.clone_from(&want);
        self.pending += 1;
        Some(want)
    }

    pub fn loaded(&mut self, languages: Vec<Lang>) {
        self.pending = self.pending.saturating_sub(1);
        self.loaded = languages;
    }

    fn served_by(&self, entry: &Entry, langs: &[Lang]) -> Vec<Lang> {
        langs
            .iter()
            .copied()
            .filter(|&lang| self.pack(lang).is_some_and(|p| p.name == entry.name))
            .collect()
    }

    fn is_loaded(&self, entry: &Entry, languages: &[Lang]) -> bool {
        if entry.kind == Kind::Pack {
            !languages.is_empty() && languages.iter().all(|&l| self.is_ready(l))
        } else {
            !self.loaded.is_empty()
        }
    }

    fn failed_to_load(&self, entry: &Entry, languages: &[Lang]) -> bool {
        if self.pending > 0 || self.asked.is_empty() {
            return false;
        }
        if entry.kind == Kind::Pack {
            languages
                .iter()
                .any(|&l| self.asked.contains(&l) && !self.is_ready(l))
        } else {
            self.loaded.is_empty()
        }
    }

    fn state_of(&self, entry: &Entry, enabled: &[Lang]) -> DownloadState {
        let languages = if entry.kind == Kind::Pack {
            self.served_by(entry, enabled)
        } else {
            Vec::new()
        };
        let total = entry.bytes;
        let from_worker = self
            .fetch
            .get(&entry.name)
            // While the successor of an outdated file is on its way the old one goes on serving.
            .filter(|s| s.status != DownloadStatus::Ready && !self.outdated(&entry.name));
        let (status, done) = match from_worker {
            Some(state) => (state.status.clone(), state.done),
            None => match self.disk.get(&entry.name) {
                None => (DownloadStatus::Checking, total),
                Some(FileState::Ok | FileState::Outdated) => {
                    let status = if self.is_loaded(entry, &languages) {
                        DownloadStatus::Ready
                    } else if self.failed_to_load(entry, &languages) {
                        DownloadStatus::Stopped(DownloadError::WrongHash)
                    } else {
                        DownloadStatus::Checking
                    };
                    (status, total)
                }
                Some(_) => (DownloadStatus::Cancelled, 0),
            },
        };
        DownloadState {
            file: entry.name.clone(),
            languages,
            done,
            total,
            status,
        }
    }

    /// What has changed since the machine was last told, for the files `enabled` need. A file that is there and
    /// only has to be loaded is not mentioned: the machine then takes a press, and the recording waits for the
    /// load ([`Packs::holds`]) instead of being refused.
    pub fn reports(&mut self, enabled: &[Lang]) -> Vec<DownloadState> {
        // A language nothing serves is reported as not there, or the machine would record for it.
        let unserved = enabled.iter().copied().filter(|&l| !self.has_files(l));
        let unserved = unserved.map(|lang| DownloadState {
            file: format!("no files for {}", lang.code()),
            languages: vec![lang],
            done: 0,
            total: 0,
            status: DownloadStatus::Cancelled,
        });
        let changed: Vec<DownloadState> = self
            .files(enabled)
            .into_iter()
            .map(|entry| self.state_of(entry, enabled))
            .chain(unserved)
            .filter(|state| {
                let told = self.told.get(&state.file);
                let only_to_be_loaded = state.status == DownloadStatus::Checking
                    && told.is_none_or(|last| last.status == DownloadStatus::Ready);
                !only_to_be_loaded && told != Some(state)
            })
            .collect();
        for state in &changed {
            self.told.insert(state.file.clone(), state.clone());
        }
        changed
    }

    /// Whether a recording that just ended should wait: the speech thread has not been asked for any language it
    /// may be in, and may still be. The thread works in order, so once it was asked, a recording sent after that
    /// is written when the language is loaded.
    pub fn holds(&self, wanted: &[Lang]) -> bool {
        !wanted
            .iter()
            .any(|l| self.asked.contains(l) || self.loaded.contains(l))
            && wanted.iter().any(|&lang| {
                self.pack(lang)
                    .is_some_and(|e| !self.disk.contains_key(&e.name) || self.present(&e.name))
            })
    }

    fn coming(status: &DownloadStatus) -> bool {
        matches!(
            status,
            DownloadStatus::Queued | DownloadStatus::Fetching | DownloadStatus::Checking
        )
    }

    /// The first of `enabled` whose pack is on its way, and how far it is.
    pub fn downloading(&self, enabled: &[Lang]) -> Option<(Lang, u8)> {
        enabled.iter().find_map(|&lang| {
            let state = self.fetch.get(&self.pack(lang)?.name)?;
            Packs::coming(&state.status).then(|| (lang, state.percent()))
        })
    }

    /// The first of `enabled` that cannot be heard and is not on its way. Nothing is said before the files have
    /// been looked at.
    pub fn trouble(&self, enabled: &[Lang]) -> Option<Trouble> {
        enabled.iter().find_map(|&lang| {
            let Some(entry) = self.pack(lang) else {
                return Some(Trouble::NoFiles(lang));
            };
            // An update that stopped is no trouble: the old file still serves.
            match self.fetch.get(&entry.name).map(|s| &s.status) {
                _ if self.outdated(&entry.name) => {}
                Some(DownloadStatus::Stopped(_)) => return Some(Trouble::DownloadStopped(lang)),
                Some(status) if Packs::coming(status) => return None,
                _ => {}
            }
            if !self.disk.contains_key(&entry.name) {
                return None;
            }
            if !self.on_disk(lang) {
                Some(Trouble::NotDownloaded(lang))
            } else if self.failed_to_load(entry, &[lang]) {
                Some(Trouble::Unusable(lang))
            } else {
                None
            }
        })
    }

    /// Bytes still to fetch for `langs`: a pack that serves two of them counts once.
    pub fn bytes_to_get(&self, langs: &[Lang]) -> u64 {
        self.files(langs)
            .iter()
            .filter(|e| self.needed(e, langs))
            .map(|e| e.bytes)
            .sum()
    }

    /// What tells languages apart and finds speech.
    pub fn helper_bytes(&self) -> u64 {
        self.helpers().map(|e| e.bytes).sum()
    }

    pub fn pack_bytes(&self, lang: Lang) -> u64 {
        self.pack(lang).map_or(0, |e| e.bytes)
    }

    /// Bytes done and in all, over the files of the download.
    pub fn progress(&self) -> (u64, u64) {
        let mut done = 0;
        let mut total = 0;
        for entry in self
            .catalog
            .entries()
            .iter()
            .filter(|e| self.getting.contains(&e.name))
        {
            total += entry.bytes;
            done += match self.fetch.get(&entry.name) {
                Some(state) if state.status != DownloadStatus::Ready => state.done.min(entry.bytes),
                _ => entry.bytes,
            };
        }
        (done, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREE: [Lang; 3] = Lang::DEFAULTS;

    fn packs() -> Packs {
        Packs::new(Arc::new(Catalog::built_in().expect("a valid file")))
    }

    fn all(packs: &Packs, state: FileState) -> Vec<(String, FileState)> {
        packs
            .files(&THREE)
            .iter()
            .map(|e| (e.name.clone(), state))
            .collect()
    }

    fn status_of(states: &[DownloadState], lang: Lang) -> Option<&DownloadStatus> {
        states
            .iter()
            .find(|s| s.languages.contains(&lang))
            .map(|s| &s.status)
    }

    /// The load the thread does on its own when it starts, answered.
    fn started() -> Packs {
        let mut packs = packs();
        packs.loaded(Vec::new());
        packs
    }

    #[test]
    fn ready_is_told_only_once_the_engine_has_loaded_it() {
        let mut packs = started();
        packs.checked(all(&packs, FileState::Ok));
        assert!(packs.holds(&THREE), "not yet asked for");
        assert_eq!(packs.load_request(&THREE), Some(THREE.to_vec()));
        assert!(
            packs.reports(&THREE).is_empty(),
            "to be loaded: not mentioned"
        );
        assert!(!packs.holds(&THREE), "the thread has it now");
        assert!(packs.loading());

        packs.loaded(THREE.to_vec());
        let told = packs.reports(&THREE);
        assert_eq!(told.len(), 5, "two helpers and three packs: {told:?}");
        assert!(told.iter().all(|s| s.status == DownloadStatus::Ready));
        assert!(!packs.holds(&THREE) && !packs.loading());
        assert_eq!(packs.load_request(&THREE), None);
        assert_eq!(packs.trouble(&THREE), None);
    }

    #[test]
    fn a_recording_waits_while_nothing_is_known_and_not_for_a_missing_file() {
        let mut packs = packs();
        assert!(packs.holds(&THREE), "the files are being looked at");
        packs.checked(all(&packs, FileState::Missing));
        assert!(!packs.holds(&THREE));
        assert_eq!(packs.load_request(&THREE), None);
        let told = packs.reports(&THREE);
        assert_eq!(
            status_of(&told, Lang::HINDI),
            Some(&DownloadStatus::Cancelled)
        );
        assert_eq!(
            packs.trouble(&THREE),
            Some(Trouble::NotDownloaded(Lang::ENGLISH))
        );
    }

    #[test]
    fn a_pack_that_will_not_load_is_reported_and_tried_again_after_a_download() {
        let mut packs = started();
        packs.checked(all(&packs, FileState::Ok));
        packs.load_request(&THREE);
        packs.loaded(vec![Lang::ENGLISH, Lang::TELUGU]);
        let told = packs.reports(&THREE);
        assert_eq!(
            status_of(&told, Lang::ENGLISH),
            Some(&DownloadStatus::Ready)
        );
        assert_eq!(
            status_of(&told, Lang::HINDI),
            Some(&DownloadStatus::Stopped(DownloadError::WrongHash))
        );
        assert_eq!(packs.trouble(&THREE), Some(Trouble::Unusable(Lang::HINDI)));
        assert_eq!(packs.load_request(&THREE), None, "not over and over");
        packs.end_fetch(None);
        assert_eq!(packs.load_request(&THREE), Some(THREE.to_vec()));
    }

    #[test]
    fn a_download_is_followed_from_queued_to_loaded() {
        let mut packs = started();
        let mut found = all(&packs, FileState::Ok);
        let hindi = packs.pack(Lang::HINDI).expect("a pack").clone();
        for (file, state) in &mut found {
            if *file == hindi.name {
                *state = FileState::Missing;
            }
        }
        packs.checked(found);
        assert_eq!(
            packs.load_request(&THREE),
            Some(vec![Lang::ENGLISH, Lang::TELUGU])
        );
        packs.loaded(vec![Lang::ENGLISH, Lang::TELUGU]);
        packs.begin_fetch(&THREE);
        let told = packs.reports(&THREE);
        assert_eq!(status_of(&told, Lang::HINDI), Some(&DownloadStatus::Queued));
        assert_eq!(packs.progress(), (0, hindi.bytes));
        assert_eq!(packs.bytes_to_get(&THREE), hindi.bytes);

        let mut state = DownloadState {
            file: hindi.name.clone(),
            languages: vec![Lang::HINDI],
            done: hindi.bytes / 2,
            total: hindi.bytes,
            status: DownloadStatus::Fetching,
        };
        packs.fetched(state.clone());
        let percent = state.percent();
        assert_eq!(packs.downloading(&THREE), Some((Lang::HINDI, percent)));
        assert_eq!(packs.trouble(&THREE), None);
        state.status = DownloadStatus::Ready;
        state.done = hindi.bytes;
        packs.fetched(state);
        // On disk, not yet loaded: coming, not ready.
        let told = packs.reports(&THREE);
        assert_eq!(
            status_of(&told, Lang::HINDI),
            Some(&DownloadStatus::Checking)
        );
        assert_eq!(packs.load_request(&THREE), Some(THREE.to_vec()));
        packs.loaded(THREE.to_vec());
        let told = packs.reports(&THREE);
        assert_eq!(status_of(&told, Lang::HINDI), Some(&DownloadStatus::Ready));
        assert_eq!(packs.progress(), (hindi.bytes, hindi.bytes));
    }

    #[test]
    fn a_stopped_download_is_said() {
        let mut packs = started();
        packs.checked(all(&packs, FileState::Missing));
        packs.begin_fetch(&THREE);
        let file = packs.pack(Lang::ENGLISH).expect("a pack").name.clone();
        packs.fetched(DownloadState {
            file,
            languages: vec![Lang::ENGLISH],
            done: 0,
            total: 1,
            status: DownloadStatus::Stopped(DownloadError::Network("x".into())),
        });
        assert_eq!(
            packs.trouble(&THREE),
            Some(Trouble::DownloadStopped(Lang::ENGLISH))
        );
    }

    #[test]
    fn what_a_stopped_download_never_reached_is_not_left_on_its_way() {
        for error in [Some(DownloadError::Network("x".into())), None] {
            let mut packs = started();
            packs.checked(all(&packs, FileState::Missing));
            packs.begin_fetch(&THREE);
            // Every file is queued and the worker never spoke of one.
            assert!(packs.downloading(&THREE).is_some());
            packs.end_fetch(error.as_ref());
            assert_eq!(packs.downloading(&THREE), None, "{error:?}");
            let want = match &error {
                Some(_) => Trouble::DownloadStopped(Lang::ENGLISH),
                None => Trouble::NotDownloaded(Lang::ENGLISH),
            };
            assert_eq!(packs.trouble(&THREE), Some(want));
            let told = packs.reports(&THREE);
            assert!(told.iter().all(|s| !Packs::coming(&s.status)), "{told:?}");
        }
    }

    #[test]
    fn a_file_found_whole_ends_what_a_stopped_download_said() {
        let mut packs = started();
        packs.checked(all(&packs, FileState::Missing));
        packs.begin_fetch(&THREE);
        packs.end_fetch(Some(&DownloadError::Network("x".into())));
        packs.checked(all(&packs, FileState::Ok));
        assert_eq!(packs.trouble(&THREE), None);
    }

    #[test]
    fn a_file_that_will_not_load_is_still_to_be_fetched() {
        let mut packs = started();
        packs.checked(all(&packs, FileState::Ok));
        packs.load_request(&THREE);
        packs.loaded(vec![Lang::ENGLISH, Lang::TELUGU]);
        let hindi = packs.pack(Lang::HINDI).expect("a pack").clone();
        assert!(packs.on_disk(Lang::HINDI) && !packs.usable(Lang::HINDI));
        assert!(packs.usable(Lang::ENGLISH) && packs.usable(Lang::TELUGU));
        assert_eq!(packs.bytes_to_get(&THREE), hindi.bytes);

        assert_eq!(packs.begin_fetch(&THREE), vec![hindi.name.clone()]);
        assert_eq!(packs.progress(), (0, hindi.bytes));
        assert_eq!(packs.trouble(&THREE), None, "it is on its way");
        packs.fetched(DownloadState {
            file: hindi.name.clone(),
            languages: vec![Lang::HINDI],
            done: hindi.bytes,
            total: hindi.bytes,
            status: DownloadStatus::Ready,
        });
        // Asked for again, so that the new file is read.
        assert_eq!(packs.load_request(&THREE), Some(THREE.to_vec()));
        packs.end_fetch(None);
        packs.loaded(THREE.to_vec());
        assert!(packs.usable(Lang::HINDI));
        assert_eq!(packs.bytes_to_get(&THREE), 0);
    }

    #[test]
    fn when_nothing_loads_the_helpers_are_fetched_anew_as_well() {
        let mut packs = started();
        packs.checked(all(&packs, FileState::Ok));
        packs.load_request(&[Lang::ENGLISH]);
        packs.loaded(Vec::new());
        assert_eq!(packs.begin_fetch(&[Lang::ENGLISH]).len(), 3);
    }
}
