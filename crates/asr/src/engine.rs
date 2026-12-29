//! TinyASR behind [`dhvani_core::Recognizer`]: detect the language among the enabled ones, then decode the whole
//! recording with that language's pack. What the user's `Mixing` changes about that is in [`crate::mixed`].

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Instant;

use dhvani_core::{
    AsrError, Lang, Recognizer, SpeechOptions, Spoken, Timings, Transcript, Utterance, Word,
};
use tinyasr::{DEFAULT_BEAM, Models, Transcription, lid};

use crate::catalog::{Catalog, Entry};
use crate::dictionary::{self, NoEffect};
use crate::mixed;
use crate::store::{self, FileState};

/// Silence put before and after every recording. TinyASR can return nothing for speech that starts at the first
/// sample, which is how people speak when they press a key.
const PAD: usize = Utterance::SAMPLE_RATE as usize / 2;

/// The detector hears at most this much speech. Its memory and time grow with it (30 s of speech took 97 ms and a
/// peak of 237 MB, 10 s 54 ms and 160 MB), and by 5 s of speech it is rarely wrong.
const DETECT_SAMPLES: usize = 10 * Utterance::SAMPLE_RATE as usize;

/// How much the last dictation's share counts for, by the seconds of speech heard: below each length, its weight,
/// and [`LAST_LONG`] from the last one on. Chosen on the even-numbered sentences of FLEURS dev among English, Telugu
/// and Hindi, so that someone who changes language loses at most three points against no last language; checked on
/// the odd ones (plan/status/S1.md). No weight does that under 0.75 s. With none over 1.4, the last language needs
/// five sevenths of the leader's share to be chosen, so one that the detector all but rules out never is.
const LAST_WEIGHT: [(f32, f32); 3] = [(0.75, 1.0), (1.5, 1.1), (2.5, 1.25)];
const LAST_LONG: f32 = 1.4;

/// The loaded packs and the language detector. Transcribing does not change it, so one thread after another, or
/// several, may use it.
pub struct Engine {
    folder: PathBuf,
    catalog: Catalog,
    vad: PathBuf,
    packs: Vec<Pack>,
    detector: lid::Model,
    threads: usize,
    /// The languages `Mixing::WithinSentence` puts English words back into.
    pub(crate) inside: Vec<Lang>,
}

struct Pack {
    file: String,
    models: Models,
    /// Which of the opened languages it serves.
    languages: Vec<Lang>,
}

/// A fourth thread makes a ten second dictation 5 to 22 ms faster on the Mac this was measured on, and holds about
/// 25 MB more scratch space: with it, a long Telugu dictation went over the 250 MB budget. More than four do not help.
fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(3))
}

impl Engine {
    /// Loads from `folder` the two helpers and the packs for `languages`. Every file must be the one that was
    /// downloaded and checked, as far as [`store::quick_check`] can tell without hashing it.
    pub fn open(folder: impl AsRef<Path>, languages: &[Lang]) -> Result<Engine, AsrError> {
        Engine::open_with_threads(folder, languages, default_threads())
    }

    pub fn open_with_threads(
        folder: impl AsRef<Path>,
        languages: &[Lang],
        threads: usize,
    ) -> Result<Engine, AsrError> {
        let folder = folder.as_ref();
        let threads = threads.max(1);
        let catalog = Catalog::built_in().map_err(|e| AsrError::Engine(e.to_string()))?;
        let helper = |entry: Option<&Entry>| -> Result<PathBuf, AsrError> {
            let entry =
                entry.ok_or_else(|| AsrError::Engine("models.toml lacks a helper".into()))?;
            present(folder, entry)
        };

        // Every file is looked for before anything slow is loaded.
        let vad = helper(catalog.vad())?;
        let lid = helper(catalog.language_id())?;
        for &lang in languages {
            present(
                folder,
                catalog.pack_for(lang).ok_or(AsrError::NoPack(lang))?,
            )?;
        }

        // The speech detector is read on its own first: `Models::load_file` takes it together with a pack and
        // does not say which of the two is broken.
        let vad_bytes = std::fs::read(&vad).map_err(|e| broken(&vad, &e.kind().to_string()))?;
        tinyasr::Vad::from_onnx(&vad_bytes).map_err(|e| broken(&vad, e))?;
        let mut detector = lid::Model::from_file(&lid).map_err(|e| broken(&lid, e))?;
        detector.set_vad(&vad_bytes).map_err(|e| broken(&vad, e))?;
        detector.set_threads(threads);

        let mut engine = Engine {
            folder: folder.to_owned(),
            catalog,
            vad,
            packs: Vec::new(),
            detector,
            threads,
            inside: mixed::INSIDE_SENTENCES.to_vec(),
        };
        engine.set_languages(languages)?;
        Ok(engine)
    }

    /// Loads the packs these languages need and drops those none of them needs. Every language that can be loaded
    /// is; the error is the first that could not.
    pub fn set_languages(&mut self, languages: &[Lang]) -> Result<(), AsrError> {
        // What is no longer wanted goes first, so that its memory is free for what comes.
        for pack in &mut self.packs {
            pack.languages.retain(|lang| languages.contains(lang));
        }
        self.packs.retain(|pack| !pack.languages.is_empty());

        let mut first = None;
        for &lang in languages {
            if self.pack(lang).is_none()
                && let Err(error) = self.add(lang)
            {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Loads the pack of one language, or lets the loaded pack that has it serve it too.
    fn add(&mut self, lang: Lang) -> Result<(), AsrError> {
        let entry = self.catalog.pack_for(lang).ok_or(AsrError::NoPack(lang))?;
        let path = present(&self.folder, entry)?;
        let loaded = self.packs.iter().position(|pack| pack.file == entry.name);
        // `models.toml` says this pack has the language; the file must agree.
        let lacks = |models: &Models| Transcription::new(models, lang.code(), 1).is_err();
        match loaded {
            Some(at) if !lacks(&self.packs[at].models) => self.packs[at].languages.push(lang),
            Some(_) => return Err(broken(&path, "it does not have that language")),
            None => {
                let mut models =
                    Models::load_file(&path, &self.vad).map_err(|e| broken(&path, e))?;
                if lacks(&models) {
                    return Err(broken(&path, "it does not have that language"));
                }
                models.set_threads(self.threads);
                self.packs.push(Pack {
                    file: entry.name.clone(),
                    models,
                    languages: vec![lang],
                });
            }
        }
        Ok(())
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Replaces [`mixed::INSIDE_SENTENCES`], for measuring a language that is not on it.
    pub fn set_inside_sentences(&mut self, languages: &[Lang]) {
        self.inside = languages.to_vec();
    }

    /// The languages that are loaded.
    pub fn languages(&self) -> Vec<Lang> {
        self.packs
            .iter()
            .flat_map(|pack| pack.languages.iter().copied())
            .collect()
    }

    fn pack(&self, lang: Lang) -> Option<&Pack> {
        self.packs
            .iter()
            .find(|pack| pack.languages.contains(&lang))
    }

    /// The entries no loaded pack does anything with, by position, and why.
    pub fn dictionary_check(&self, entries: &[String]) -> Vec<(usize, NoEffect)> {
        let lengths = |entry: &str| -> Vec<Vec<usize>> {
            self.languages()
                .iter()
                .filter_map(|&lang| {
                    let pack = self.pack(lang)?;
                    pack.models.phrase_lengths(lang.code(), entry).ok()
                })
                .collect()
        };
        entries
            .iter()
            .enumerate()
            .filter_map(|(at, entry)| {
                dictionary::verdict(at, entry, &lengths(entry)).map(|why| (at, why))
            })
            .collect()
    }

    /// Which of `among` is spoken, and its share among them (0 to 1). None: no speech. The answer is always one of
    /// `among`, even for speech in none of them.
    pub fn detect(&self, pcm: &[f32], among: &[Lang]) -> Option<(Lang, f32)> {
        let heard = self.listen(pcm, among)?;
        likeliest(&heard.shares)
    }

    /// What the detector makes of the speech in `pcm`. None: there is no speech.
    pub(crate) fn listen(&self, pcm: &[f32], among: &[Lang]) -> Option<Heard> {
        // The detector has a speech detector of its own (`set_vad` in `open`), so this is never None.
        let mut speech = self.detector.speech(pcm)?;
        if speech.is_empty() {
            // In a short recording that starts and ends inside a word the speech detector can hear nothing until
            // there is silence around it, as for decoding, and then nothing is written at all. Only then: with the
            // silence always there, detection is up to six points worse on short Hindi.
            speech = self.detector.speech(&padded(pcm))?;
        }
        if speech.is_empty() {
            return None;
        }
        let codes: Vec<&str> = among.iter().map(Lang::code).collect();
        let first = &speech[..speech.len().min(DETECT_SAMPLES)];
        let probabilities = self.detector.predict_parallel(first, lid::Mode::Fast);
        let probabilities = self.detector.restrict(&probabilities, &codes);
        let of = |lang: &Lang| {
            let at = self
                .detector
                .languages()
                .iter()
                .position(|l| l == lang.code());
            at.and_then(|at| probabilities.get(at).copied())
                .unwrap_or(0.0)
        };
        Some(Heard {
            seconds: speech.len() as f32 / Utterance::SAMPLE_RATE as f32,
            shares: shares(among.iter().map(|lang| (*lang, of(lang))).collect()),
        })
    }

    /// Where speech begins in `pcm`, as a sample number. None: there is none. For measuring on recordings cut to a
    /// length.
    pub fn speech_start(&self, pcm: &[f32]) -> Option<usize> {
        self.speech_ranges(pcm).first().map(|range| range.start)
    }

    /// The stretches of speech in `pcm`, as sample numbers, each with 0.2 s around it; pauses shorter than about
    /// 0.4 s are inside a stretch.
    pub fn speech_ranges(&self, pcm: &[f32]) -> Vec<Range<usize>> {
        // The detector has a speech detector of its own (`set_vad` in `open`), so this is never None.
        let ranges = self.detector.speech_ranges(pcm).unwrap_or_default();
        ranges.into_iter().map(|(start, end)| start..end).collect()
    }

    /// The language `transcribe` decodes this recording in, and detection's share for it, without decoding. None:
    /// there is no speech to decode.
    pub fn choose(
        &self,
        pcm: &[f32],
        want: &SpeechOptions,
    ) -> Result<Option<(Lang, f32)>, AsrError> {
        if let Some(forced) = want.forced {
            return Ok(Some((forced, 1.0)));
        }
        match self.candidates(want).as_slice() {
            [] => Err(match want.languages.first() {
                Some(&lang) => AsrError::NoPack(lang),
                None => AsrError::Engine("no language is loaded".into()),
            }),
            // Nothing to choose, and the decoder itself gives no words for silence.
            [only] => Ok(Some((*only, 1.0))),
            several => Ok(self
                .listen(pcm, several)
                .and_then(|heard| decide(&heard, want.last))),
        }
    }

    /// The languages this dictation may be in: those asked for that are loaded.
    pub(crate) fn candidates(&self, want: &SpeechOptions) -> Vec<Lang> {
        if want.languages.is_empty() {
            return self.languages();
        }
        want.languages
            .iter()
            .copied()
            .filter(|&lang| self.pack(lang).is_some())
            .collect()
    }

    pub(crate) fn decode(
        &self,
        pcm: &[f32],
        lang: Lang,
        dictionary: &[String],
    ) -> Result<Vec<Word>, AsrError> {
        let pack = self.pack(lang).ok_or(AsrError::NoPack(lang))?;
        // Dictionary phrases work only with a beam above 1.
        let mut decoder = Transcription::new(&pack.models, lang.code(), DEFAULT_BEAM)
            .map_err(AsrError::Engine)?;
        let phrases: Vec<&str> = dictionary.iter().map(String::as_str).collect();
        decoder.set_context_phrases(&phrases, 0.0);
        decoder.push(&padded(pcm));
        decoder.finish();
        let length = pcm.len() as f32 / Utterance::SAMPLE_RATE as f32;
        let mut words: Vec<Word> = decoder
            .flatten()
            .map(|word| {
                let (start, end) = placed(word.start, word.end, length);
                Word {
                    text: Spoken::new(word.text),
                    start,
                    end,
                    score: None,
                    joined: word.join,
                }
            })
            .collect();
        separate(&mut words);
        Ok(words)
    }
}

/// What the detector heard.
pub(crate) struct Heard {
    /// How much speech there is.
    seconds: f32,
    /// Each language offered and its share of what the detector gave to all of them.
    pub(crate) shares: Vec<(Lang, f32)>,
}

/// Scores as shares of their sum. The detector also gives weight to "none of these"; without it, how strongly one
/// language leads the others is what tells a right answer from a wrong one.
fn shares(scores: Vec<(Lang, f32)>) -> Vec<(Lang, f32)> {
    let sum: f32 = scores.iter().map(|(_, score)| score).sum();
    scores
        .into_iter()
        .map(|(lang, score)| (lang, if sum > 0.0 { score / sum } else { 0.0 }))
        .collect()
}

fn likeliest(shares: &[(Lang, f32)]) -> Option<(Lang, f32)> {
    shares.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))
}

/// The likeliest language, after the last dictation's share is counted a little higher ([`LAST_WEIGHT`]). The share
/// returned is the detector's own.
fn decide(heard: &Heard, last: Option<Lang>) -> Option<(Lang, f32)> {
    let weight = LAST_WEIGHT
        .iter()
        .find(|(under, _)| heard.seconds < *under)
        .map_or(LAST_LONG, |&(_, weight)| weight);
    let counted = |(lang, share): &(Lang, f32)| {
        if Some(*lang) == last {
            share * weight
        } else {
            *share
        }
    };
    heard
        .shares
        .iter()
        .copied()
        .max_by(|a, b| counted(a).total_cmp(&counted(b)))
}

/// The path of a file that is there and is the one that was downloaded.
fn present(folder: &Path, entry: &Entry) -> Result<PathBuf, AsrError> {
    let file = entry.name.clone();
    match store::quick_check(folder, entry) {
        // An outdated file is used until the store has its successor whole.
        FileState::Ok | FileState::Outdated => Ok(folder.join(&entry.name)),
        FileState::Missing => Err(AsrError::ModelMissing { file }),
        FileState::Bad => Err(AsrError::ModelBroken {
            file,
            detail: "it does not match what was downloaded".into(),
        }),
    }
}

/// Only the file's name goes into the error: a path holds the user's name.
fn broken(path: &Path, detail: &str) -> AsrError {
    AsrError::ModelBroken {
        file: path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        detail: detail.to_owned(),
    }
}

/// `pcm` with silence before and after it.
fn padded(pcm: &[f32]) -> Vec<f32> {
    let mut audio = vec![0.0; PAD + pcm.len() + PAD];
    audio[PAD..PAD + pcm.len()].copy_from_slice(pcm);
    audio
}

/// A word's times in the padded audio as times in the recording of `length` seconds. The engine's times are
/// rough, and it may put a word partly or wholly in the added silence; such a word is moved inside, keeping its
/// length, so that none ends up with no length at all.
fn placed(start: f32, end: f32, length: f32) -> (f32, f32) {
    let millis = |time: f32| (time * 1000.0).round() / 1000.0;
    let lasts = (end - start).clamp(0.0, length);
    let start = (start - PAD as f32 / Utterance::SAMPLE_RATE as f32).clamp(0.0, length - lasts);
    (millis(start), millis(start + lasts))
}

/// Ends each word where the next begins, if moving one made them overlap.
fn separate(words: &mut [Word]) {
    for at in 1..words.len() {
        let next = words[at].start;
        let word = &mut words[at - 1];
        if word.end > next && next > word.start {
            word.end = next;
        }
    }
}

impl Recognizer for Engine {
    fn transcribe(&self, audio: &Utterance, want: &SpeechOptions) -> Result<Transcript, AsrError> {
        let started = Instant::now();
        // One stretch, the whole recording, unless the user mixes languages and the pauses say otherwise.
        let stretches = match self.choose(&audio.pcm, want)? {
            Some(chosen) => self.plan(&audio.pcm, want, chosen),
            None => Vec::new(),
        };
        let detect = started.elapsed();
        let mut segments = Vec::new();
        for stretch in stretches {
            segments.extend(self.segment(&audio.pcm, stretch, want)?);
        }
        if segments.len() > 1 {
            mixed::pauses::join(&mut segments, &want.dictionary);
        }
        Ok(Transcript {
            segments,
            timings: Timings {
                detect,
                decode: started.elapsed() - detect,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use sha2::Digest;

    use super::*;

    #[test]
    fn silence_goes_on_both_sides() {
        let audio = padded(&[0.5, -0.5]);
        assert_eq!(audio.len(), 16_002);
        assert_eq!(&audio[7_999..8_003], [0.0, 0.5, -0.5, 0.0]);
    }

    #[test]
    fn word_times_count_from_the_start_of_the_recording() {
        assert_eq!(placed(0.75, 1.0, 2.0), (0.25, 0.5));
        // Wholly in the silence before, or partly in the silence after: moved in, not squashed.
        assert_eq!(placed(0.44, 0.48, 2.0), (0.0, 0.04));
        assert_eq!(placed(2.4, 2.6, 2.0), (1.8, 2.0));
        // A word longer than the recording fills it.
        assert_eq!(placed(0.0, 9.0, 2.0), (0.0, 2.0));
    }

    #[test]
    fn a_moved_word_does_not_run_into_the_next() {
        let word = |start, end| Word {
            text: Spoken::new("x"),
            start,
            end,
            score: None,
            joined: false,
        };
        let mut words = [word(0.0, 0.16), word(0.06, 0.42), word(0.7, 1.0)];
        separate(&mut words);
        let times: Vec<(f32, f32)> = words.iter().map(|w| (w.start, w.end)).collect();
        assert_eq!(times, [(0.0, 0.06), (0.06, 0.42), (0.7, 1.0)]);
    }

    /// A model folder of files that are not models, each recorded as if it had been downloaded and checked.
    fn pretend(folder: &Path) {
        let catalog = Catalog::built_in().expect("built in");
        for entry in catalog.entries() {
            let path = folder.join(&entry.name);
            std::fs::write(&path, b"not a model").expect("written");
            let hash = store::hex(&sha2::Sha256::digest(b"not a model"));
            std::fs::write(folder.join(format!("{}.sha256", entry.name)), hash).expect("written");
        }
    }

    fn broken_file(folder: &Path) -> Option<String> {
        match Engine::open(folder, &[Lang::ENGLISH]) {
            Err(AsrError::ModelBroken { file, .. }) => Some(file),
            _ => None,
        }
    }

    #[test]
    fn a_broken_file_is_named_and_not_the_one_beside_it() {
        let folder = tempfile::tempdir().expect("temp folder");
        pretend(folder.path());
        // The speech detector is loaded first, though TinyASR takes it together with the pack.
        assert_eq!(
            broken_file(folder.path()).as_deref(),
            Some("silero_vad.onnx")
        );
        // A file that is not the recorded one is refused before anything is loaded.
        std::fs::write(folder.path().join("en-ru-uk.tzf"), b"changed").expect("written");
        assert_eq!(broken_file(folder.path()).as_deref(), Some("en-ru-uk.tzf"));
    }

    #[test]
    fn a_file_from_an_older_revision_is_still_used() {
        let folder = tempfile::tempdir().expect("temp folder");
        pretend(folder.path());
        let catalog = Catalog::built_in().expect("built in");
        let entry = catalog.vad().expect("listed");
        assert_eq!(
            store::quick_check(folder.path(), entry),
            FileState::Outdated
        );
        assert!(present(folder.path(), entry).is_ok());
    }

    /// Scores as the detector would give them to en, te and hi, for `seconds` of speech.
    fn heard(seconds: f32, en: f32, te: f32, hi: f32) -> Heard {
        Heard {
            seconds,
            shares: shares(vec![
                (Lang::ENGLISH, en),
                (Lang::TELUGU, te),
                (Lang::HINDI, hi),
            ]),
        }
    }

    fn chosen(heard: &Heard, last: Option<Lang>) -> Lang {
        decide(heard, last).expect("three offered").0
    }

    #[test]
    fn a_share_is_of_the_languages_offered_only() {
        // 0.45 of the three together is 0.9 of them, however much went to "none of these".
        let (lang, share) = likeliest(&heard(2.0, 0.02, 0.45, 0.03).shares).expect("three");
        assert_eq!(lang, Lang::TELUGU);
        assert!((share - 0.9).abs() < 1e-6, "{share}");
        assert!(shares(vec![(Lang::ENGLISH, 0.0)])[0].1.abs() < 1e-9);
    }

    #[test]
    fn the_last_language_settles_a_close_call_only() {
        // Telugu leads Hindi by 0.55 to 0.45.
        let close = |seconds| heard(seconds, 0.0, 0.55, 0.45);
        assert_eq!(chosen(&close(3.0), Some(Lang::HINDI)), Lang::HINDI);
        // The score reported is the chosen language's own.
        let (_, share) = decide(&close(3.0), Some(Lang::HINDI)).expect("three");
        assert!((share - 0.45).abs() < 1e-6, "{share}");
        // Nothing before, or a last language that is not offered: what was detected.
        assert_eq!(chosen(&close(3.0), None), Lang::TELUGU);
        assert_eq!(
            chosen(&close(3.0), Some("fr".parse().expect("a code"))),
            Lang::TELUGU
        );
    }

    #[test]
    fn it_counts_for_more_the_more_speech_there_is() {
        // 0.55 against 0.45 is a ratio of 1.22.
        let takes =
            |seconds| chosen(&heard(seconds, 0.0, 0.55, 0.45), Some(Lang::HINDI)) == Lang::HINDI;
        assert!(!takes(0.5), "a weight of 1: the last language says nothing");
        assert!(!takes(1.0), "1.1 is too little");
        assert!(takes(2.0), "1.25 is enough");
        assert!(takes(9.0));
    }

    #[test]
    fn a_clear_answer_or_a_tiny_share_is_not_overridden() {
        for seconds in [0.4, 1.0, 2.0, 3.0, 9.0] {
            // 0.9 of the three.
            assert_eq!(
                chosen(&heard(seconds, 0.02, 0.45, 0.03), Some(Lang::ENGLISH)),
                Lang::TELUGU
            );
            // An unsure leader, and a last language the detector all but rules out.
            assert_eq!(
                chosen(&heard(seconds, 0.02, 0.70, 0.28), Some(Lang::ENGLISH)),
                Lang::TELUGU
            );
            // The same with two languages offered, where the leader has at least half.
            let two = Heard {
                seconds,
                shares: vec![(Lang::ENGLISH, 0.35), (Lang::TELUGU, 0.65)],
            };
            assert_eq!(chosen(&two, Some(Lang::ENGLISH)), Lang::TELUGU);
        }
    }

    #[test]
    fn an_empty_folder_names_the_first_missing_file() {
        let folder = tempfile::tempdir().expect("temp folder");
        let result = Engine::open(folder.path(), &Lang::DEFAULTS);
        assert_eq!(
            result.err(),
            Some(AsrError::ModelMissing {
                file: "silero_vad.onnx".into()
            })
        );
    }
}
