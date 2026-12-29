//! Which languages can be heard, going by the states the model store reports.

use crate::{DownloadState, DownloadStatus, Lang, OverlayState, Problem};

/// The latest state of each file.
#[derive(Debug, Default)]
pub(super) struct Downloads(Vec<DownloadState>);

impl Downloads {
    pub(super) fn update(&mut self, state: DownloadState) {
        match self.0.iter_mut().find(|known| known.file == state.file) {
            Some(known) => *known = state,
            None => self.0.push(state),
        }
    }

    /// Whether `lang` can be heard. A file nothing was said about counts as there: the app sends the state of
    /// every enabled pack when it starts. The helpers (no languages of their own) are needed by all.
    pub(super) fn usable(&self, lang: Lang) -> bool {
        let ready = |state: &&DownloadState| state.status == DownloadStatus::Ready;
        let helpers_there = self
            .0
            .iter()
            .filter(|state| state.languages.is_empty())
            .all(|state| state.status == DownloadStatus::Ready);
        let mut packs = self
            .0
            .iter()
            .filter(|state| state.languages.contains(&lang))
            .peekable();
        helpers_there && (packs.peek().is_none() || packs.any(|state| ready(&state)))
    }

    /// What the pill says about a language that cannot be heard: how far it is, or that it is not there.
    pub(super) fn why_not(&self, lang: Lang) -> OverlayState {
        let coming = |state: &&DownloadState| {
            matches!(
                state.status,
                DownloadStatus::Queued | DownloadStatus::Fetching | DownloadStatus::Checking
            )
        };
        let pack = self
            .0
            .iter()
            .filter(|state| state.languages.contains(&lang))
            .find(coming);
        let helper = self
            .0
            .iter()
            .filter(|state| state.languages.is_empty())
            .find(coming);
        match pack.or(helper) {
            Some(state) => OverlayState::Downloading {
                lang,
                percent: state.percent(),
            },
            None => OverlayState::Problem(Problem::LanguageMissing(lang)),
        }
    }
}
