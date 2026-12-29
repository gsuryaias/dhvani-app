//! Models, transcription, detection, timing and error rates (Session 1 owns this module).

mod eval;
pub mod mixing;
mod score;

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use clap::Subcommand;
use dhvani_asr::store::{self, FetchError, FileState, Https};
use dhvani_asr::{Catalog, catalog::Entry};
use dhvani_core::{
    DownloadStatus, Lang, LangError, Recognizer, SessionId, SpeechOptions, Transcript, Utterance,
};
use serde::Serialize;

use crate::common::{Failure, Globals, engine, note, read_wav, say};
use crate::mixed::MixingArg;

#[derive(Subcommand)]
pub enum Command {
    /// Get or check the model files
    Models {
        #[command(subcommand)]
        action: ModelsCommand,
    },
    /// Write what is said in a WAV file
    Transcribe {
        wav: PathBuf,
        /// A language code, or "auto"
        #[arg(long)]
        lang: Choice,
        /// The languages "auto" chooses among
        #[arg(long, value_delimiter = ',', default_value = "en,te,hi")]
        among: Vec<Lang>,
        /// Words with times, and how long each step took
        #[arg(long)]
        json: bool,
        /// A dictionary entry to favour, such as a name; may be given several times
        #[arg(long = "word", value_name = "ENTRY")]
        words: Vec<String>,
        /// Mix languages as the app would: off, by_pause or within_sentence
        #[arg(long, value_name = "MODE", default_value = "off")]
        mixing: MixingArg,
        /// With within_sentence: put English words back into these languages instead of the shipped list
        #[arg(long, value_delimiter = ',', value_name = "LANGS")]
        inside: Vec<Lang>,
    },
    /// Say which dictionary entries the engine would use, and why not the others
    Dictionary {
        #[arg(required = true)]
        entries: Vec<String>,
        #[arg(long, value_delimiter = ',', default_value = "en,te,hi")]
        languages: Vec<Lang>,
    },
    /// Name the language spoken in a WAV file
    Detect {
        wav: PathBuf,
        #[arg(long, value_delimiter = ',', required = true)]
        among: Vec<Lang>,
    },
    /// Time loading and decoding, and measure memory
    Bench {
        wav: PathBuf,
        /// A language code, or "auto"
        #[arg(long, default_value = "auto")]
        lang: Choice,
        #[arg(long, value_parser = at_least_one)]
        threads: Option<usize>,
        /// Decodes in all; the first is also reported on its own
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..))]
        runs: u32,
        /// Mix languages as the app would: off, by_pause or within_sentence
        #[arg(long, value_name = "MODE", default_value = "off")]
        mixing: MixingArg,
        /// With within_sentence: put English words back into these languages instead of the shipped list
        #[arg(long, value_delimiter = ',', value_name = "LANGS")]
        inside: Vec<Lang>,
    },
    /// Measure error rates and language choice on the test recordings
    Eval(eval::Args),
}

#[derive(Subcommand)]
pub enum ModelsCommand {
    /// Download what is missing or damaged
    Fetch {
        /// Default: the languages that are on from the start
        #[arg(long, value_delimiter = ',')]
        languages: Vec<Lang>,
    },
    /// Compare every file with its recorded hash
    Verify,
}

#[derive(Clone, Copy, Debug)]
pub enum Choice {
    Auto,
    One(Lang),
}

impl FromStr for Choice {
    type Err = LangError;

    fn from_str(text: &str) -> Result<Choice, LangError> {
        Ok(match text {
            "auto" => Choice::Auto,
            code => Choice::One(code.parse()?),
        })
    }
}

fn at_least_one(text: &str) -> Result<usize, String> {
    match text.parse() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err("it must be a whole number, 1 or more".into()),
    }
}

/// The samples of a recording with one channel. Two are refused: averaging two speakers, or two phases of one,
/// gives the engine nonsense without anything saying so.
fn mono(wav: &Path) -> Result<Vec<f32>, Failure> {
    // A file that cannot be opened is left to `read_wav`, which says why.
    if let Ok(reader) = hound::WavReader::open(wav) {
        let channels = reader.spec().channels;
        if channels != 1 {
            return Err(Failure::Failed(format!(
                "the recording has {channels} channels, and only one (mono) is read"
            )));
        }
    }
    read_wav(wav)
}

/// The id of the only recording there is.
const ONE: SessionId = 1;

pub fn run(command: Command, globals: &Globals) -> Result<(), Failure> {
    dhvani_asr::quiet_panics();
    // Before anything is printed or a thread started: every command but `models` loads the engine.
    // `eval` keeps the freed memory: it decodes hundreds of recordings and its footprint does not matter.
    if !matches!(command, Command::Models { .. } | Command::Eval(_))
        && let Err(error) = dhvani_asr::memory::return_freed_memory()
    {
        note(format_args!(
            "warning: freed memory will be kept (restart failed: {})",
            error.kind()
        ));
    }
    let catalog = Catalog::built_in().map_err(anyhow::Error::from)?;
    match command {
        Command::Models {
            action: ModelsCommand::Fetch { languages },
        } => fetch(globals, &catalog, &or_default(languages, &catalog)),
        Command::Models {
            action: ModelsCommand::Verify,
        } => verify(globals, &catalog),
        Command::Transcribe {
            wav,
            lang,
            among,
            json,
            words,
            mixing,
            inside,
        } => {
            let languages = match lang {
                Choice::Auto => among,
                Choice::One(lang) => vec![lang],
            };
            known(&catalog, &languages)?;
            let want = SpeechOptions {
                dictionary: words,
                mixing: mixing.0,
                ..options(lang, languages)
            };
            transcribe(globals, &wav, &want, &inside, json)
        }
        Command::Dictionary { entries, languages } => {
            known(&catalog, &languages)?;
            let ignored = engine(globals, &languages, None)?.dictionary_check(&entries);
            for (at, entry) in entries.iter().enumerate() {
                match ignored.iter().find(|(i, _)| *i == at) {
                    Some((_, why)) => say(format_args!("ignored\t{entry}\t{why}"))?,
                    None => say(format_args!("used\t{entry}"))?,
                }
            }
            Ok(())
        }
        Command::Detect { wav, among } => {
            known(&catalog, &among)?;
            let pcm = mono(&wav)?;
            // No packs: only the detector is needed.
            match engine(globals, &[], None)?.detect(&pcm, &among) {
                Some((lang, score)) => say(format_args!("{lang} {score:.3}")),
                None => say("none"),
            }
        }
        Command::Bench {
            wav,
            lang,
            threads,
            runs,
            mixing,
            inside,
        } => {
            let mut languages = catalog.default_languages.clone();
            if let Choice::One(lang) = lang {
                known(&catalog, &[lang])?;
                if !languages.contains(&lang) {
                    languages.push(lang);
                }
            }
            let want = SpeechOptions {
                mixing: mixing.0,
                ..options(lang, languages)
            };
            bench(globals, &wav, &want, &inside, threads, runs)
        }
        Command::Eval(args) => eval::run(args, globals),
    }
}

fn or_default(languages: Vec<Lang>, catalog: &Catalog) -> Vec<Lang> {
    if languages.is_empty() {
        catalog.default_languages.clone()
    } else {
        languages
    }
}

fn known(catalog: &Catalog, languages: &[Lang]) -> Result<(), Failure> {
    match languages.iter().find(|&&l| catalog.pack_for(l).is_none()) {
        Some(lang) => Err(Failure::Usage(format!("no language pack serves {lang}"))),
        None => Ok(()),
    }
}

fn fetch(globals: &Globals, catalog: &Catalog, languages: &[Lang]) -> Result<(), Failure> {
    known(catalog, languages)?;
    let mut last = None;
    let result = store::fetch(
        &globals.models,
        catalog,
        languages,
        Arc::new(Https::default()),
        // Ctrl+C ends the program; the next fetch carries on where this one was.
        &AtomicBool::new(false),
        &mut |state| {
            // One line for each file and step, and one for each quarter of a download.
            let step = match state.status {
                DownloadStatus::Fetching => state.percent() / 25,
                _ => 0,
            };
            let now = Some((state.file.clone(), state.status.clone(), step));
            if now == last {
                return;
            }
            last = now;
            let size = state.total as f64 / 1e6;
            match &state.status {
                DownloadStatus::Fetching => note(format_args!(
                    "fetching {} {}% of {size:.1} MB",
                    state.file,
                    state.percent()
                )),
                DownloadStatus::Ready => note(format_args!("ready {}", state.file)),
                DownloadStatus::Stopped(error) => {
                    note(format_args!("stopped {}: {error}", state.file))
                }
                // Also what shows while another fetch into the folder is waited for.
                DownloadStatus::Queued => note(format_args!("queued {} {size:.1} MB", state.file)),
                DownloadStatus::Checking | DownloadStatus::Cancelled => {}
            }
        },
    );
    result.map_err(|error| match error {
        FetchError::Network { .. } => Failure::Blocked(format!("network: {error}")),
        other => Failure::Failed(other.to_string()),
    })
}

fn verify(globals: &Globals, catalog: &Catalog) -> Result<(), Failure> {
    let needed = catalog
        .files_for(&catalog.default_languages)
        .map_err(|lang| Failure::Failed(format!("no language pack serves {lang}")))?;
    // Plus whatever else has been fetched.
    let extra = catalog
        .entries()
        .iter()
        .filter(|e| !needed.contains(e) && globals.models.join(&e.name).exists());
    let files: Vec<&Entry> = needed.iter().copied().chain(extra).collect();

    let (mut bad, mut missing, mut outdated) = (Vec::new(), Vec::new(), Vec::new());
    for entry in files {
        let word = match store::check(&globals.models, entry) {
            FileState::Ok => "ok",
            FileState::Outdated => {
                outdated.push(entry.name.as_str());
                "outdated"
            }
            FileState::Bad => {
                bad.push(entry.name.as_str());
                "bad"
            }
            FileState::Missing => {
                missing.push(entry.name.as_str());
                "missing"
            }
        };
        say(format_args!("{word} {}", entry.name))?;
    }
    if !bad.is_empty() {
        Err(Failure::Failed(format!("damaged: {}", bad.join(", "))))
    } else if !missing.is_empty() {
        Err(Failure::Blocked(format!(
            "models missing: {} (run: dhvani-cli models fetch)",
            missing.join(", ")
        )))
    } else if !outdated.is_empty() {
        Err(Failure::Blocked(format!(
            "models out of date: {} (run: dhvani-cli models fetch)",
            outdated.join(", ")
        )))
    } else {
        Ok(())
    }
}

#[derive(Serialize)]
struct JsonTranscript<'a> {
    text: &'a str,
    segments: Vec<JsonSegment<'a>>,
    timings_ms: JsonTimings,
}

#[derive(Serialize)]
struct JsonSegment<'a> {
    lang: Lang,
    lang_score: f32,
    words: Vec<JsonWord<'a>>,
}

#[derive(Serialize)]
struct JsonWord<'a> {
    text: &'a str,
    start: f32,
    end: f32,
    joined: bool,
}

#[derive(Serialize)]
struct JsonTimings {
    load: f64,
    detect: f64,
    decode: f64,
    total: f64,
}

/// Milliseconds with one decimal.
fn ms(time: Duration) -> f64 {
    (time.as_secs_f64() * 10_000.0).round() / 10.0
}

fn json(transcript: &Transcript, load: Duration, total: Duration) -> Result<String, Failure> {
    let text = transcript.text();
    let out = JsonTranscript {
        text: text.reveal(),
        segments: transcript
            .segments
            .iter()
            .map(|segment| JsonSegment {
                lang: segment.lang,
                lang_score: segment.lang_score,
                words: segment
                    .words
                    .iter()
                    .map(|word| JsonWord {
                        text: word.text.reveal(),
                        start: word.start,
                        end: word.end,
                        joined: word.joined,
                    })
                    .collect(),
            })
            .collect(),
        timings_ms: JsonTimings {
            load: ms(load),
            detect: ms(transcript.timings.detect),
            decode: ms(transcript.timings.decode),
            total: ms(total),
        },
    };
    Ok(serde_json::to_string(&out).map_err(anyhow::Error::from)?)
}

fn options(lang: Choice, languages: Vec<Lang>) -> SpeechOptions {
    SpeechOptions {
        languages,
        forced: match lang {
            Choice::Auto => None,
            Choice::One(lang) => Some(lang),
        },
        ..SpeechOptions::default()
    }
}

/// The one place that prints what was said: that is what the command is for.
fn transcribe(
    globals: &Globals,
    wav: &Path,
    want: &SpeechOptions,
    inside: &[Lang],
    as_json: bool,
) -> Result<(), Failure> {
    let audio = Utterance {
        id: ONE,
        pcm: mono(wav)?.into(),
    };
    let started = Instant::now();
    let engine = measured(globals, &want.languages, None, inside)?;
    let load = started.elapsed();
    let transcript = engine.transcribe(&audio, want)?;
    if as_json {
        say(json(&transcript, load, started.elapsed())?)?;
    } else if !transcript.is_empty() {
        say(transcript.text().reveal())?;
    }
    Ok(())
}

#[derive(Serialize)]
struct Bench {
    audio_s: f64,
    threads: usize,
    load_ms: f64,
    first_ms: f64,
    best_ms: f64,
    median_ms: f64,
    /// The memory the program holds after loading the packs and decoding. None where it cannot be read.
    rss_mb: Option<f64>,
    /// The same, before the first decode.
    rss_loaded_mb: Option<f64>,
    runs: u32,
    languages: Vec<Lang>,
}

/// The engine, with another list of languages for English words if one is given.
fn measured(
    globals: &Globals,
    languages: &[Lang],
    threads: Option<usize>,
    inside: &[Lang],
) -> Result<dhvani_asr::Engine, Failure> {
    let mut engine = engine(globals, languages, threads)?;
    if !inside.is_empty() {
        engine.set_inside_sentences(inside);
    }
    Ok(engine)
}

fn bench(
    globals: &Globals,
    wav: &Path,
    want: &SpeechOptions,
    inside: &[Lang],
    threads: Option<usize>,
    runs: u32,
) -> Result<(), Failure> {
    let audio = Utterance {
        id: ONE,
        pcm: mono(wav)?.into(),
    };
    let started = Instant::now();
    let engine = measured(globals, &want.languages, threads, inside)?;
    let load = started.elapsed();
    let rss_loaded = rss_mb();

    let mut times = Vec::new();
    for _ in 0..runs {
        let started = Instant::now();
        engine.transcribe(&audio, want)?;
        times.push(started.elapsed());
    }
    let first = times.first().copied().unwrap_or_default();
    times.sort_unstable();
    let out = Bench {
        audio_s: (audio.duration().as_secs_f64() * 1000.0).round() / 1000.0,
        threads: engine.threads(),
        load_ms: ms(load),
        first_ms: ms(first),
        best_ms: ms(times.first().copied().unwrap_or_default()),
        median_ms: ms(median(&times)),
        rss_mb: rss_mb(),
        rss_loaded_mb: rss_loaded,
        runs,
        languages: want.languages.clone(),
    };
    say(serde_json::to_string(&out).map_err(anyhow::Error::from)?)
}

/// Of times already in order.
fn median(sorted: &[Duration]) -> Duration {
    match sorted.len() {
        0 => Duration::ZERO,
        n if n % 2 == 1 => sorted[n / 2],
        n => (sorted[n / 2 - 1] + sorted[n / 2]) / 2,
    }
}

/// Resident memory in megabytes, as `ps` reports it (it needs no `unsafe`). None on Windows.
fn rss_mb() -> Option<f64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    let kib: f64 = String::from_utf8(out.stdout).ok()?.trim().parse().ok()?;
    Some((kib * 1024.0 / 1e5).round() / 10.0)
}

#[cfg(test)]
mod tests {
    use dhvani_asr::Engine;
    use dhvani_core::{Segment, Spoken, Timings, Word};

    use super::*;

    #[test]
    fn the_json_has_the_promised_shape() {
        let transcript = Transcript {
            segments: vec![Segment {
                lang: Lang::HINDI,
                lang_score: 0.5,
                words: vec![Word {
                    text: Spoken::new("हाँ"),
                    start: 0.25,
                    end: 0.5,
                    score: None,
                    joined: false,
                }],
            }],
            timings: Timings {
                detect: Duration::from_millis(5),
                decode: Duration::from_millis(20),
            },
        };
        let text = json(
            &transcript,
            Duration::from_millis(100),
            Duration::from_micros(125_450),
        )
        .expect("serializes");
        assert_eq!(
            text,
            r#"{"text":"हाँ","segments":[{"lang":"hi","lang_score":0.5,"words":[{"text":"हाँ","start":0.25,"end":0.5,"joined":false}]}],"timings_ms":{"load":100.0,"detect":5.0,"decode":20.0,"total":125.5}}"#
        );
    }

    #[test]
    fn a_stereo_recording_is_refused_without_naming_it() {
        let folder = tempfile::tempdir().expect("temp folder");
        let path = folder.path().join("two-people.wav");
        for channels in [1, 2] {
            let spec = hound::WavSpec {
                channels,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&path, spec).expect("created");
            for _ in 0..4 {
                writer.write_sample(100_i16).expect("written");
            }
            writer.finalize().expect("finished");
            match mono(&path) {
                Ok(samples) => assert_eq!((channels, samples.len()), (1, 4)),
                Err(failure) => {
                    assert_eq!((channels, failure.code()), (2, 1));
                    let said = failure.to_string();
                    assert!(
                        said.contains("2 channels") && !said.contains("two-people"),
                        "{said}"
                    );
                }
            }
        }
    }

    #[test]
    fn threads_start_at_one() {
        assert_eq!(at_least_one("4"), Ok(4));
        assert!(at_least_one("0").is_err());
        assert!(at_least_one("-1").is_err());
        assert!(at_least_one("many").is_err());
    }

    #[test]
    fn medians() {
        let ms = |n| Duration::from_millis(n);
        assert_eq!(median(&[]), ms(0));
        assert_eq!(median(&[ms(3)]), ms(3));
        assert_eq!(median(&[ms(1), ms(3), ms(9)]), ms(3));
        assert_eq!(median(&[ms(1), ms(3)]), ms(2));
    }

    #[test]
    fn auto_forces_nothing() {
        let auto = options(Choice::Auto, Lang::DEFAULTS.to_vec());
        assert_eq!(auto.forced, None);
        let one = options(Choice::One(Lang::TELUGU), vec![Lang::TELUGU]);
        assert_eq!(one.forced, Some(Lang::TELUGU));
        // The command also works when the engine is only asked to detect.
        let folder = tempfile::tempdir().expect("temp folder");
        assert!(Engine::open(folder.path(), &[]).is_err());
    }

    #[test]
    fn memory_is_read_on_this_system() {
        if cfg!(unix) {
            assert!(rss_mb().is_some_and(|mb| mb > 0.5));
        }
    }
}
