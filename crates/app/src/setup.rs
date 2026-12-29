//! What the setup window shows. The window decides nothing and the app decides here, from the real state of
//! things: [`Setup`] holds what only the window knows (the step, the ticks, the practice words),
//! [`Setup::state`] joins it with the facts, and the rules say which steps there are and which comes next.
//! No thread, no clock, no system call.

use std::path::{Component, Path};
use std::time::Instant;

use dhvani_asr::catalog::Kind;
use dhvani_core::{
    Access, AppId, DownloadError, HotkeyError, KeySpec, Lang, LanguageChoice, Permission,
    PermissionReport, SetupDownload, SetupEvent, SetupState, SetupStep, Spoken,
};

use crate::names;
use crate::packs::Packs;

/// Where the download stands, as the window needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    NotStarted,
    Running,
    Stopped(DownloadError),
    Finished,
}

#[derive(Default)]
pub struct Setup {
    /// The setup has never been finished: only then is there a step for the first words.
    pub first_run: bool,
    pub open: bool,
    pub step: SetupStep,
    /// The steps counted in "Step 2 of 4", fixed when the window opens.
    pub steps: Vec<SetupStep>,
    /// The window has the shape of the narrow card beside System Settings.
    pub card: bool,
    /// Where "Done" on the card leads back to, when the card was opened from the last page.
    pub back: Option<SetupStep>,
    /// The apps a paste has arrived in, with their ids, so that macOS can be asked about each again.
    pub proven: Vec<(AppId, String)>,
    /// The running apps macOS says may be typed into, and when they were last asked about.
    pub listed: Vec<String>,
    pub listed_at: Option<Instant>,
    /// When the microphones were last asked for while the window is up.
    pub mics_at: Option<Instant>,
    /// The app runs from a place it should not stay in ([`misplaced`]).
    pub misplaced: bool,
    pub ticked: Vec<Lang>,
    /// "More languages" was clicked.
    pub more: bool,
    pub phase: Phase,
    /// The words last said into the practice box.
    pub practice: Option<Spoken>,
    /// Permissions already asked for from this window: the next click opens the settings page instead.
    pub asked: Vec<Permission>,
    /// It was opened to add an app to those that may be typed into.
    pub adding: bool,
}

/// What the window's state is made from, besides what the window itself holds.
pub struct Facts<'a> {
    pub packs: &'a Packs,
    pub report: PermissionReport,
    pub hotkey: KeySpec,
    pub other_hotkeys: Vec<KeySpec>,
    pub hotkey_error: Option<HotkeyError>,
    pub restore_clipboard: bool,
    pub paste_apps: &'a [String],
    pub missed_app: Option<&'a str>,
    pub key_felt: bool,
    /// Whether Dhvani opens at login. None where that cannot be had.
    pub login: Option<bool>,
}

/// What decides which steps there are and which of them still have something to do.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    /// The guide through the permissions is there. Without it (Windows) there are three steps, as before.
    pub guide: bool,
    /// Speech files are still to be fetched.
    pub missing: bool,
    pub report: PermissionReport,
    pub key_works: bool,
    pub first_run: bool,
    pub restore_clipboard: bool,
}

/// The order the steps come in.
const ORDER: [SetupStep; 6] = [
    SetupStep::Languages,
    SetupStep::Microphone,
    SetupStep::FirstWords,
    SetupStep::Pasting,
    SetupStep::Clipboard,
    SetupStep::Ready,
];

/// The steps for this Mac and these settings, fixed when the window opens. `at` is where it opens, which is
/// always one of them unless it is the last page: that one is not counted.
pub fn steps(p: &Progress, at: SetupStep) -> Vec<SetupStep> {
    if !p.guide {
        return vec![
            SetupStep::Languages,
            SetupStep::FirstWords,
            SetupStep::Pasting,
        ];
    }
    let applies = |step: SetupStep| match step {
        SetupStep::Languages | SetupStep::Microphone | SetupStep::Pasting => true,
        SetupStep::FirstWords => p.first_run,
        SetupStep::Clipboard => p.restore_clipboard && p.report.read_clipboard != Access::Allowed,
        SetupStep::Ready => false,
    };
    ORDER
        .into_iter()
        .filter(|&step| step != SetupStep::Ready && (step == at || applies(step)))
        .collect()
}

/// Whether a step still has something to do: one that does not is passed over.
fn to_do(step: SetupStep, p: &Progress) -> bool {
    match step {
        SetupStep::Languages => p.missing,
        SetupStep::Microphone => p.report.microphone != Access::Allowed,
        SetupStep::FirstWords => p.first_run && p.report.microphone == Access::Allowed,
        SetupStep::Pasting => p.report.paste != Access::Allowed,
        SetupStep::Clipboard => p.restore_clipboard && p.report.read_clipboard != Access::Allowed,
        SetupStep::Ready => false,
    }
}

/// The step after `step`: the next of `steps` with something to do, and with none left the last page.
pub fn next_step(steps: &[SetupStep], step: SetupStep, p: &Progress) -> SetupStep {
    if !p.guide {
        return if step == SetupStep::Languages {
            SetupStep::FirstWords
        } else {
            SetupStep::Pasting
        };
    }
    let place = |of: SetupStep| ORDER.iter().position(|&s| s == of);
    steps
        .iter()
        .copied()
        .find(|&next| place(next) > place(step) && to_do(next, p))
        .unwrap_or(SetupStep::Ready)
}

/// Whether the program runs from a place it should not stay in: the folder macOS makes for an app opened
/// straight from a download, where what is allowed to it is not kept, or the top of a volume, which is
/// where a disk image shows its app and where it is gone once the image is ejected.
pub fn misplaced(program: &Path) -> bool {
    program
        .components()
        .any(|part| part.as_os_str() == "AppTranslocation")
        || at_the_top_of_a_volume(program)
}

/// `/Volumes/<name>/<something>.app/…` and no deeper: an Applications folder on another disk is fine.
fn at_the_top_of_a_volume(program: &Path) -> bool {
    let mut parts = program.components();
    matches!(parts.next(), Some(Component::RootDir))
        && parts
            .next()
            .is_some_and(|part| part.as_os_str() == "Volumes")
        && parts.next().is_some()
        && parts.next().is_some_and(|part| {
            Path::new(part.as_os_str())
                .extension()
                .is_some_and(|extension| extension == "app")
        })
}

/// Every language a pack serves, once each: the first three, then the rest by their English names.
pub fn all_languages(packs: &Packs) -> Vec<Lang> {
    let mut found: Vec<Lang> = Lang::DEFAULTS.to_vec();
    let mut rest: Vec<Lang> = Vec::new();
    let codes = packs
        .catalog()
        .entries()
        .iter()
        .filter(|e| e.kind == Kind::Pack)
        .flat_map(|e| e.languages.iter().copied());
    for code in codes {
        let base = names::base(code);
        let same = |l: &Lang| names::base(*l) == base;
        if base.is_empty() || found.iter().any(same) {
            continue;
        }
        match rest.iter().position(same) {
            // The plain code stands for the language where there is one (`sr`, not `sr_latn`).
            Some(at) if code.code() == base => rest[at] = code,
            Some(_) => {}
            None => rest.push(code),
        }
    }
    rest.sort_by(|a, b| a.english_name().cmp(b.english_name()));
    found.extend(rest);
    found
}

/// The first step that still has something to do, where the window opens by itself and when the app is opened
/// again. With nothing left it is the last page, where "Done" is.
pub fn first_unfinished(p: &Progress) -> SetupStep {
    let heard = p.report.microphone == Access::Allowed;
    if p.missing {
        SetupStep::Languages
    } else if !p.guide {
        if !p.key_works || !heard {
            SetupStep::FirstWords
        } else {
            SetupStep::Pasting
        }
    } else if !heard {
        SetupStep::Microphone
    } else if !p.key_works {
        SetupStep::FirstWords
    } else if to_do(SetupStep::Pasting, p) {
        SetupStep::Pasting
    } else if to_do(SetupStep::Clipboard, p) {
        SetupStep::Clipboard
    } else {
        SetupStep::Ready
    }
}

/// What a click in the menu on "put back what I had copied" asks for, to switch it on or off. It does what the
/// window's box does: refused by the system, only its settings page can change that.
pub fn put_back_click(on: bool, read: Access) -> SetupEvent {
    if on && read == Access::Denied {
        SetupEvent::OpenSettings(Permission::ReadClipboard)
    } else {
        SetupEvent::PutBackClipboard(on)
    }
}

/// `ticked` in the order languages are listed everywhere: the first three first, then as they were.
pub fn ordered(ticked: &[Lang]) -> Vec<Lang> {
    let first = Lang::DEFAULTS.iter().filter(|l| ticked.contains(l));
    let rest = ticked.iter().filter(|l| !Lang::DEFAULTS.contains(l));
    first.chain(rest).copied().collect()
}

impl Setup {
    pub fn new(first_run: bool) -> Setup {
        Setup {
            first_run,
            ..Setup::default()
        }
    }

    /// The window is about to be shown at `step`.
    pub fn begin(&mut self, step: SetupStep, enabled: &[Lang], steps: Vec<SetupStep>) {
        self.open = true;
        self.step = step;
        self.steps = steps;
        self.card = false;
        self.back = None;
        self.listed.clear();
        self.listed_at = None;
        self.mics_at = None;
        self.ticked = enabled.to_vec();
        self.more = false;
        self.practice = None;
        self.asked.clear();
        self.adding = false;
        if self.phase != Phase::Running {
            self.phase = Phase::NotStarted;
        }
    }

    pub fn tick(&mut self, lang: Lang, on: bool) {
        self.ticked.retain(|&l| l != lang);
        if on {
            self.ticked.push(lang);
        }
        self.ticked = ordered(&self.ticked);
    }

    fn cards(&self, packs: &Packs) -> Vec<LanguageChoice> {
        let shown: Vec<Lang> = if self.more {
            all_languages(packs)
        } else {
            let others = self.ticked.iter().filter(|l| !Lang::DEFAULTS.contains(l));
            Lang::DEFAULTS.iter().chain(others).copied().collect()
        };
        shown
            .into_iter()
            .map(|lang| {
                let (name, letter) = names::own(lang);
                LanguageChoice {
                    lang,
                    name,
                    letter,
                    bytes: packs.pack_bytes(lang),
                    ticked: self.ticked.contains(&lang),
                    ready: packs.usable(lang),
                }
            })
            .collect()
    }

    fn download(&self, packs: &Packs) -> SetupDownload {
        let (done, total) = packs.progress();
        match &self.phase {
            Phase::NotStarted => SetupDownload::NotStarted,
            Phase::Finished => SetupDownload::Finished,
            Phase::Stopped(error) => SetupDownload::Stopped {
                done,
                total,
                error: error.clone(),
            },
            Phase::Running => SetupDownload::Running {
                done,
                total,
                ready: self
                    .ticked
                    .iter()
                    .copied()
                    .filter(|&l| packs.is_ready(l))
                    .collect(),
                next: self.ticked.iter().copied().find(|&l| !packs.is_ready(l)),
            },
        }
    }

    pub fn state(&self, facts: &Facts) -> SetupState {
        SetupState {
            step: self.step,
            languages: self.cards(facts.packs),
            helper_bytes: facts.packs.helper_bytes(),
            download_bytes: facts.packs.download_bytes(&self.ticked),
            download: self.download(facts.packs),
            hotkey: facts.hotkey,
            other_hotkeys: facts.other_hotkeys.clone(),
            hotkey_error: facts.hotkey_error.clone(),
            microphone: facts.report.microphone,
            paste: facts.report.paste,
            paste_apps: facts.paste_apps.to_vec(),
            read_clipboard: facts.report.read_clipboard,
            restore_clipboard: facts.restore_clipboard,
            practice: self.practice.clone(),
            steps: self.steps.clone(),
            card: self.card,
            adding: self.adding,
            listed_apps: self.listed.clone(),
            login: facts.login,
            misplaced: self.misplaced,
            missed_app: facts.missed_app.map(str::to_owned),
            key_felt: facts.key_felt,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dhvani_asr::Catalog;
    use dhvani_asr::store::FileState;

    use super::*;

    fn packs() -> Packs {
        Packs::new(Arc::new(Catalog::built_in().expect("a valid file")))
    }

    fn facts(packs: &Packs) -> Facts<'_> {
        Facts {
            packs,
            report: PermissionReport::default(),
            hotkey: KeySpec::default(),
            other_hotkeys: Vec::new(),
            hotkey_error: None,
            restore_clipboard: true,
            paste_apps: &[],
            missed_app: None,
            key_felt: false,
            login: None,
        }
    }

    #[test]
    fn the_first_step_counts_what_is_missing_once_per_pack() {
        let mut packs = packs();
        let mut setup = Setup::default();
        setup.begin(SetupStep::Languages, &Lang::DEFAULTS, Vec::new());
        let state = setup.state(&facts(&packs));
        assert_eq!(state.languages.len(), 3);
        assert!(state.languages.iter().all(|c| c.ticked && !c.ready));
        let sizes: u64 = state.languages.iter().map(|c| c.bytes).sum();
        assert_eq!(state.download_bytes, sizes + state.helper_bytes);

        let all: Vec<(String, FileState)> = packs
            .files(&Lang::DEFAULTS)
            .iter()
            .map(|e| (e.name.clone(), FileState::Ok))
            .collect();
        packs.checked(all);
        let state = setup.state(&facts(&packs));
        assert_eq!(state.download_bytes, 0, "the window then says Continue");
        assert!(state.languages.iter().all(|c| c.ready));
    }

    #[test]
    fn more_languages_lists_each_language_once() {
        let packs = packs();
        let all = all_languages(&packs);
        assert_eq!(&all[..3], &Lang::DEFAULTS);
        assert!(all.len() > 50, "{}", all.len());
        let mut names: Vec<&str> = all.iter().map(Lang::english_name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len(), "no language twice");
        let code = |l: &Lang| l.code() == "sr" || l.code() == "hi";
        assert_eq!(all.iter().filter(|l| code(l)).count(), 2);

        let mut setup = Setup::default();
        setup.begin(SetupStep::Languages, &[Lang::ENGLISH], Vec::new());
        setup.more = true;
        assert_eq!(setup.state(&facts(&packs)).languages.len(), all.len());
    }

    #[test]
    fn ticks_keep_the_usual_order() {
        let tamil = Lang::new("ta").expect("a code");
        let mut setup = Setup::default();
        setup.begin(SetupStep::Languages, &[Lang::HINDI], Vec::new());
        setup.tick(tamil, true);
        setup.tick(Lang::ENGLISH, true);
        assert_eq!(setup.ticked, vec![Lang::ENGLISH, Lang::HINDI, tamil]);
        setup.tick(Lang::HINDI, false);
        assert_eq!(setup.ticked, vec![Lang::ENGLISH, tamil]);
        // A ticked language beyond the first three gets a card.
        let packs = packs();
        assert_eq!(setup.state(&facts(&packs)).languages.len(), 4);
    }

    /// A Mac on macOS 27.3 where the files are there, the key works and nothing has been allowed.
    fn progress() -> Progress {
        Progress {
            guide: true,
            missing: false,
            report: PermissionReport::default(),
            key_works: true,
            first_run: true,
            restore_clipboard: true,
        }
    }

    fn all_allowed() -> PermissionReport {
        PermissionReport {
            microphone: Access::Allowed,
            paste: Access::Allowed,
            read_clipboard: Access::Allowed,
        }
    }

    /// The pages gone through by someone who allows nothing and clicks on.
    fn walk(p: &Progress) -> Vec<SetupStep> {
        let at = first_unfinished(p);
        let steps = steps(p, at);
        let mut seen = vec![at];
        while seen.last() != Some(&SetupStep::Ready) {
            let next = next_step(&steps, seen[seen.len() - 1], p);
            assert!(!seen.contains(&next), "round in a circle at {next:?}");
            seen.push(next);
        }
        seen
    }

    use SetupStep::{Clipboard, FirstWords, Languages, Microphone, Pasting, Ready};

    #[test]
    fn the_steps_are_those_that_apply_to_this_mac_and_these_settings() {
        let p = progress();
        assert_eq!(
            steps(&p, Languages),
            [Languages, Microphone, FirstWords, Pasting, Clipboard]
        );
        let later = Progress {
            first_run: false,
            ..p
        };
        assert_eq!(
            steps(&later, Microphone),
            [Languages, Microphone, Pasting, Clipboard]
        );
        // Before macOS 15.4 the clipboard is read without asking, which reads as allowed.
        let old = Progress {
            report: PermissionReport {
                read_clipboard: Access::Allowed,
                ..p.report
            },
            ..p
        };
        assert!(!steps(&old, Languages).contains(&Clipboard));
        let off = Progress {
            restore_clipboard: false,
            ..p
        };
        assert!(!steps(&off, Languages).contains(&Clipboard));
        let windows = Progress { guide: false, ..p };
        assert_eq!(steps(&windows, Languages), [Languages, FirstWords, Pasting]);
        // The step the window opens at is counted, whatever it is, and the last page never is.
        assert!(steps(&later, FirstWords).contains(&FirstWords));
        assert!(!steps(&p, Ready).contains(&Ready));
    }

    #[test]
    fn a_step_that_is_done_is_passed_over() {
        let p = progress();
        assert_eq!(
            walk(&p),
            [Microphone, Pasting, Clipboard, Ready],
            "no practice without a microphone"
        );
        let heard = Progress {
            report: PermissionReport {
                microphone: Access::Allowed,
                ..p.report
            },
            ..p
        };
        let listed = steps(&heard, Microphone);
        assert_eq!(next_step(&listed, Microphone, &heard), FirstWords);
        assert_eq!(next_step(&listed, FirstWords, &heard), Pasting);
        let all = Progress {
            report: all_allowed(),
            ..p
        };
        assert_eq!(
            next_step(&steps(&all, Languages), Languages, &all),
            FirstWords
        );
        assert_eq!(next_step(&steps(&all, Languages), FirstWords, &all), Ready);
        for denied in [Access::NotAsked, Access::Denied] {
            let deaf = Progress {
                report: PermissionReport {
                    microphone: denied,
                    ..all_allowed()
                },
                ..p
            };
            assert_eq!(walk(&deaf), [Microphone, Ready], "{denied:?}");
        }
    }

    #[test]
    fn nothing_about_the_key_asks_for_a_permission() {
        let refused = Progress {
            report: all_allowed(),
            first_run: false,
            ..progress()
        };
        assert_eq!(
            steps(&refused, Microphone),
            [Languages, Microphone, Pasting]
        );
        assert_eq!(first_unfinished(&refused), Ready);
    }

    #[test]
    fn the_window_opens_at_the_first_step_left() {
        let done = Progress {
            report: all_allowed(),
            ..progress()
        };
        assert_eq!(first_unfinished(&done), Ready);
        let from = |edit: fn(&mut Progress)| {
            let mut p = done;
            edit(&mut p);
            first_unfinished(&p)
        };
        assert_eq!(from(|p| p.missing = true), Languages);
        assert_eq!(from(|p| p.report.microphone = Access::Denied), Microphone);
        assert_eq!(from(|p| p.report.paste = Access::NotAsked), Pasting);
        assert_eq!(
            from(|p| p.report.read_clipboard = Access::NotAsked),
            Clipboard
        );
        assert_eq!(from(|p| p.key_works = false), FirstWords);
        // Without the guide there are the three pages there were.
        let windows = Progress {
            guide: false,
            ..done
        };
        assert_eq!(first_unfinished(&windows), Pasting);
        assert_eq!(next_step(&[], Languages, &windows), FirstWords);
        assert_eq!(next_step(&[], FirstWords, &windows), Pasting);
    }

    #[test]
    fn a_program_run_from_a_download_or_a_disk_image_is_misplaced() {
        for (path, is) in [
            (
                "/private/var/folders/x/T/AppTranslocation/6C/d/Dhvani.app/Contents/MacOS/Dhvani",
                true,
            ),
            // The image as macOS mounts it, and a second one of the same name beside it.
            ("/Volumes/Dhvani/Dhvani.app/Contents/MacOS/Dhvani", true),
            ("/Volumes/Dhvani 1/Dhvani.app/Contents/MacOS/Dhvani", true),
            ("/Applications/Dhvani.app/Contents/MacOS/Dhvani", false),
            ("/tmp/AppTranslocationNot/Dhvani", false),
            // A folder on another disk is where somebody put it.
            (
                "/Volumes/Disk/Applications/Dhvani.app/Contents/MacOS/Dhvani",
                false,
            ),
            (
                "/opt/Volumes/Dhvani/Dhvani.app/Contents/MacOS/Dhvani",
                false,
            ),
            // A bare program at the top of a volume is a developer's, not an app out of an image.
            ("/Volumes/Work/dhvani-app", false),
        ] {
            assert_eq!(misplaced(Path::new(path)), is, "{path}");
        }
    }
}
