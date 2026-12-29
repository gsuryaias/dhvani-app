//! `dhvani-cli eval`: how well the engine, used as the app uses it, does on the test recordings, and whether that
//! is worse than the baselines allow. The recordings come from `scripts/fetch-testsets.sh`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use dhvani_asr::Engine;
use dhvani_core::{Lang, Mixing, Recognizer, SpeechOptions, Utterance};
use serde::{Deserialize, Serialize};

use super::score::clean::CleanOpts;
use super::score::metrics::{Counts, score};
use super::{at_least_one, mono};
use crate::common::{Failure, Globals, engine, note, say};
use crate::mixed::MixingArg;

/// The length that long recordings are built up to, and the shortest a leftover at the end may be.
const LONG_SECONDS: usize = 60;
const LONG_SHORTEST: usize = 45;

const SET_NAMES: &str = "fleurs-en, fleurs-te, fleurs-hi, long-en, long-te, long-hi, detect-0.5s, detect-1s, \
    detect-2s, detect-3s, detect-5s, detect-whole, cs-tel, cs-hin";

/// The languages of FLEURS that Dhvani is measured on, with the data set's folder names.
const FLEURS: [(Lang, &str); 3] = [
    (Lang::ENGLISH, "en_us"),
    (Lang::TELUGU, "te_in"),
    (Lang::HINDI, "hi_in"),
];

#[derive(clap::Args)]
pub struct Args {
    /// fleurs-en, fleurs-te, fleurs-hi: one clip, one recording. long-en, long-te, long-hi: the same clips joined
    /// into recordings of a minute. detect-0.5s, -1s, -2s, -3s, -5s, -whole: the language chosen for the first seconds of
    /// speech. cs-tel, cs-hin: speech mixed with English, tuning half only
    #[arg(required = true)]
    sets: Vec<Set>,
    /// [default: $DHVANI_CACHE/testsets]
    #[arg(long, value_name = "DIR")]
    testsets: Option<PathBuf>,
    /// Fail when a value is worse than the limit stored here, for example tests/baselines/speech.tsv
    #[arg(long, value_name = "FILE")]
    baseline: Option<PathBuf>,
    /// Also fail when a set has no limit at all in the baseline
    #[arg(long, requires = "baseline")]
    require_limits: bool,
    /// Recordings decoded at a time, each on one thread [default: the number of processors]
    #[arg(long, value_parser = at_least_one)]
    jobs: Option<usize>,
    /// JSON instead of a table
    #[arg(long)]
    json: bool,
    /// Decode with these dictionary entries, one a line, to see what they do to ordinary sentences
    #[arg(long, value_name = "FILE")]
    dictionary: Option<PathBuf>,
    /// Write each test clip's expected and written text to this file, to read
    #[arg(long, value_name = "FILE")]
    outputs: Option<PathBuf>,
    /// Mix languages as the app would: off, by_pause or within_sentence
    #[arg(long, value_name = "MODE", default_value = "off")]
    mixing: MixingArg,
    /// With within_sentence: put English words back into these languages instead of the shipped list
    #[arg(long, value_delimiter = ',', value_name = "LANGS")]
    inside: Option<Vec<Lang>>,
    /// Choose the language among en, te and hi as an unforced dictation does, instead of forcing the set's own
    #[arg(long)]
    auto: bool,
    /// With --auto: the language of the dictation before each recording, which counts for a little more
    #[arg(long, requires = "auto", value_name = "LANG")]
    last: Option<Lang>,
    /// cs-tel and cs-hin: the other half, kept for one run of a frozen candidate. Never for tuning
    #[arg(long, conflicts_with = "baseline")]
    test_half: bool,
}

/// How each recording is dictated.
#[derive(Clone, Copy)]
struct How {
    mixing: Mixing,
    auto: bool,
    last: Option<Lang>,
}

impl How {
    /// The languages the user would have on: what has to be loaded and offered.
    fn languages(self, lang: Lang) -> Vec<Lang> {
        if self.auto {
            return FLEURS.iter().map(|&(l, _)| l).collect();
        }
        let mut languages = vec![lang];
        if self.mixing == Mixing::WithinSentence && lang != Lang::ENGLISH {
            languages.push(Lang::ENGLISH);
        }
        languages
    }

    fn options(self, lang: Lang, dictionary: &[String]) -> SpeechOptions {
        SpeechOptions {
            languages: self.languages(lang),
            forced: (!self.auto).then_some(lang),
            last: self.last,
            mixing: self.mixing,
            dictionary: dictionary.to_vec(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Set {
    Clips(Lang),
    Long(Lang),
    /// Milliseconds from the first speech; None is the whole clip.
    Detect(Option<usize>),
    Mixed(Lang),
}

impl Set {
    fn name(self) -> String {
        match self {
            Set::Clips(lang) => format!("fleurs-{lang}"),
            Set::Long(lang) => format!("long-{lang}"),
            Set::Detect(Some(ms)) => format!("detect-{}s", ms as f64 / 1000.0),
            Set::Detect(None) => "detect-whole".into(),
            Set::Mixed(lang) if lang == Lang::TELUGU => "cs-tel".into(),
            Set::Mixed(_) => "cs-hin".into(),
        }
    }
}

impl FromStr for Set {
    type Err = String;

    fn from_str(text: &str) -> Result<Set, String> {
        let fixed = [
            None,
            Some(500),
            Some(1000),
            Some(2000),
            Some(3000),
            Some(5000),
        ]
        .map(Set::Detect)
        .into_iter()
        .chain(
            FLEURS
                .iter()
                .flat_map(|&(l, _)| [Set::Clips(l), Set::Long(l)]),
        )
        .chain([Set::Mixed(Lang::TELUGU), Set::Mixed(Lang::HINDI)]);
        fixed
            .into_iter()
            .find(|set| set.name() == text)
            .ok_or_else(|| format!("the sets are {SET_NAMES}"))
    }
}

/// One test recording: its pieces end to end, and what is said.
pub(super) struct Recording {
    pub(super) id: String,
    pub(super) files: Vec<PathBuf>,
    pub(super) text: String,
    speaker: Option<String>,
}

fn missing() -> Failure {
    Failure::Blocked("test recordings missing (run: scripts/fetch-testsets.sh)".into())
}

/// FLEURS dev of one language, in the order of its list.
pub(super) fn fleurs(testsets: &Path, lang: Lang) -> Result<Vec<Recording>, Failure> {
    let folder = FLEURS
        .iter()
        .find(|(l, _)| *l == lang)
        .map(|(_, folder)| testsets.join("fleurs/data").join(folder))
        .ok_or_else(|| Failure::Usage(format!("no FLEURS set for {lang}")))?;
    let list = std::fs::read_to_string(folder.join("dev.tsv")).map_err(|_| missing())?;
    list.lines()
        .map(|line| {
            // Sentence number, file, text as written, ...
            let mut fields = line.split('\t');
            match (fields.next(), fields.next(), fields.next()) {
                (Some(sentence), Some(file), Some(text)) => Ok(Recording {
                    id: format!("{sentence}:{}", file.trim_end_matches(".wav")),
                    files: vec![folder.join("audio/dev").join(file)],
                    text: text.to_owned(),
                    speaker: None,
                }),
                _ => Err(Failure::Failed("a line of dev.tsv is too short".into())),
            }
        })
        .collect()
}

#[derive(Deserialize)]
struct Mixed {
    id: String,
    file_name: String,
    text: String,
    language: String,
    speaker: String,
}

/// Whether a CS-FLEURS clip is in the half asked for. The even sentence numbers are for looking and tuning; the odd
/// ones are for one run of a final candidate (`--test-half`).
fn in_half(id: &str, test_half: bool) -> bool {
    let number = id.split('_').nth(1).and_then(|n| n.parse::<u32>().ok());
    number.is_some_and(|n| (n % 2 == 1) == test_half)
}

fn mixed(testsets: &Path, lang: Lang, test_half: bool) -> Result<Vec<Recording>, Failure> {
    let pair = if lang == Lang::TELUGU {
        "tel-eng"
    } else {
        "hin-eng"
    };
    let folder = testsets.join("cs-fleurs/read/test");
    let list = std::fs::read_to_string(folder.join("metadata.jsonl")).map_err(|_| missing())?;
    let mut recordings = Vec::new();
    for line in list.lines() {
        let clip: Mixed = serde_json::from_str(line)
            .map_err(|_| Failure::Failed("a line of metadata.jsonl cannot be read".into()))?;
        if clip.language == pair && in_half(&clip.id, test_half) {
            recordings.push(Recording {
                files: vec![folder.join(&clip.file_name)],
                id: clip.id,
                text: clip.text,
                speaker: Some(clip.speaker),
            });
        }
    }
    recordings.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(recordings)
}

/// Which items go into which long recording: taken in order until `target` is reached; a leftover shorter than
/// `shortest` is dropped.
fn join(lengths: &[usize], target: usize, shortest: usize) -> Vec<Vec<usize>> {
    let mut groups = Vec::new();
    let (mut group, mut length) = (Vec::new(), 0);
    for (at, &samples) in lengths.iter().enumerate() {
        group.push(at);
        length += samples;
        if length >= target {
            groups.push(std::mem::take(&mut group));
            length = 0;
        }
    }
    if length >= shortest && !group.is_empty() {
        groups.push(group);
    }
    groups
}

/// The clips of a language as recordings of a minute. A sentence's readers are kept apart: every third line of the
/// list, then the next third.
pub(super) fn long(testsets: &Path, lang: Lang) -> Result<Vec<Recording>, Failure> {
    let clips = fleurs(testsets, lang)?;
    let order: Vec<&Recording> = (0..3)
        .flat_map(|start| clips.iter().skip(start).step_by(3))
        .collect();
    let lengths = order
        .iter()
        .map(|clip| match hound::WavReader::open(&clip.files[0]) {
            Ok(reader) => Ok(reader.duration() as usize),
            Err(_) => Err(missing()),
        })
        .collect::<Result<Vec<usize>, Failure>>()?;
    let rate = Utterance::SAMPLE_RATE as usize;
    Ok(join(&lengths, LONG_SECONDS * rate, LONG_SHORTEST * rate)
        .iter()
        .enumerate()
        .map(|(at, group)| {
            let parts: Vec<&Recording> = group.iter().map(|&i| order[i]).collect();
            let text: Vec<&str> = parts.iter().map(|p| p.text.as_str()).collect();
            Recording {
                id: format!("{lang}-{at}"),
                files: parts.iter().map(|p| p.files[0].clone()).collect(),
                text: text.join(" "),
                speaker: None,
            }
        })
        .collect())
}

pub(super) fn audio(recording: &Recording) -> Result<Vec<f32>, Failure> {
    let mut samples = Vec::new();
    for file in &recording.files {
        // The id, not the path: a path holds the user's name.
        let part = mono(file)
            .map_err(|_| Failure::Failed(format!("clip {} cannot be read", recording.id)))?;
        samples.extend(part);
    }
    Ok(samples)
}

/// The recordings of one set in one language.
struct Group {
    set: Set,
    lang: Lang,
    recordings: Vec<Recording>,
}

fn groups(sets: &[Set], testsets: &Path, test_half: bool) -> Result<Vec<Group>, Failure> {
    let mut groups = Vec::new();
    for &set in sets {
        let languages: Vec<Lang> = match set {
            Set::Clips(lang) | Set::Long(lang) | Set::Mixed(lang) => vec![lang],
            Set::Detect(_) => FLEURS.iter().map(|&(lang, _)| lang).collect(),
        };
        for lang in languages {
            let recordings = match set {
                Set::Clips(_) | Set::Detect(_) => fleurs(testsets, lang)?,
                Set::Long(_) => long(testsets, lang)?,
                Set::Mixed(_) => mixed(testsets, lang, test_half)?,
            };
            if recordings.is_empty() {
                return Err(missing());
            }
            groups.push(Group {
                set,
                lang,
                recordings,
            });
        }
    }
    Ok(groups)
}

/// What one recording gave.
enum Outcome {
    Words {
        samples: usize,
        written: String,
    },
    /// Whether the language chosen was the one spoken: with no dictation before, after one in the same language,
    /// and after one in another.
    Choice {
        samples: usize,
        alone: bool,
        after_same: bool,
        after_other: bool,
    },
}

/// The language spoken after the one `lang` stands for, in the order of [`FLEURS`].
fn another(lang: Lang) -> Lang {
    let at = FLEURS.iter().position(|&(l, _)| l == lang).unwrap_or(0);
    FLEURS[(at + 1) % FLEURS.len()].0
}

fn run_one(
    engine: &Engine,
    group: &Group,
    recording: &Recording,
    how: How,
    dictionary: &[String],
) -> Result<Outcome, Failure> {
    let pcm = audio(recording)?;
    let samples = pcm.len();
    let lang = group.lang;
    let Set::Detect(cut) = group.set else {
        let want = how.options(lang, dictionary);
        let audio = Utterance {
            id: 0,
            pcm: pcm.into(),
        };
        let transcript = engine.transcribe(&audio, &want)?;
        return Ok(Outcome::Words {
            samples,
            written: transcript.text().reveal().to_owned(),
        });
    };
    let part = match cut {
        None => &pcm[..],
        Some(ms) => {
            let start = engine.speech_start(&pcm).unwrap_or(0);
            let end = start + ms * Utterance::SAMPLE_RATE as usize / 1000;
            &pcm[start..pcm.len().min(end)]
        }
    };
    let chosen = |last: Option<Lang>| -> Result<bool, Failure> {
        let want = SpeechOptions {
            languages: FLEURS.iter().map(|&(l, _)| l).collect(),
            last,
            ..SpeechOptions::default()
        };
        Ok(engine
            .choose(part, &want)?
            .is_some_and(|(got, _)| got == lang))
    };
    // Counting the last language's share for more can only turn a wrong answer right when that language is the
    // spoken one, and a right one wrong when it is another. The other cases need no second call.
    let alone = chosen(None)?;
    Ok(Outcome::Choice {
        samples,
        alone,
        after_same: alone || chosen(Some(lang))?,
        after_other: alone && chosen(Some(another(lang)))?,
    })
}

/// Runs `work` for 0..count on `jobs` threads and gives the results in order. The first failure in order wins.
pub(super) fn in_parallel<T: Send>(
    jobs: usize,
    count: usize,
    work: impl Fn(usize) -> Result<T, Failure> + Sync,
) -> Result<Vec<T>, Failure> {
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, Result<T, Failure>)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.min(count).max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        if at >= count {
                            return done;
                        }
                        done.push((at, work(at)));
                    }
                })
            })
            .collect();
        let mut all = Vec::with_capacity(count);
        for worker in workers {
            match worker.join() {
                Ok(done) => all.extend(done),
                Err(_) => return Err(Failure::Failed("decoding stopped with a panic".into())),
            }
        }
        Ok(all)
    })?;
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

/// Whether a value has to stay under its limit or above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Bound {
    Max,
    Min,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Limit {
    recordings: usize,
    bound: Bound,
    limit: f64,
}

/// By set, language and name of the value.
type Limits = BTreeMap<(String, String, String), Limit>;

/// Columns: set, language, recordings, value's name, baseline, max or min, limit. Lines with `#` and the header
/// are skipped.
fn limits(text: &str) -> Result<Limits, Failure> {
    let mut limits = Limits::new();
    for (number, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') || line.starts_with("set\t") {
            continue;
        }
        let bad = || Failure::Failed(format!("baseline line {} cannot be read", number + 1));
        let fields: Vec<&str> = line.split('\t').collect();
        let [set, lang, recordings, name, _, bound, limit] = fields[..] else {
            return Err(bad());
        };
        let entry = Limit {
            recordings: recordings.parse().map_err(|_| bad())?,
            bound: match bound {
                "max" => Bound::Max,
                "min" => Bound::Min,
                _ => return Err(bad()),
            },
            limit: limit
                .parse()
                .ok()
                .filter(|l: &f64| l.is_finite())
                .ok_or_else(bad)?,
        };
        let key = (set.to_owned(), lang.to_owned(), name.to_owned());
        if limits.insert(key, entry).is_some() {
            return Err(bad());
        }
    }
    Ok(limits)
}

/// One decimal, as it is printed and compared.
fn round(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[derive(Serialize)]
struct Value {
    name: &'static str,
    /// Per cent. None when there was nothing to count.
    value: Option<f64>,
    limit: Option<f64>,
    bound: Option<Bound>,
}

#[derive(Serialize)]
struct Row {
    set: String,
    language: Lang,
    recordings: usize,
    /// Different sentences read.
    sentences: usize,
    /// Readers, where the data set says who read.
    speakers: Option<usize>,
    minutes: f64,
    values: Vec<Value>,
    /// The counts behind the rates.
    counts: BTreeMap<&'static str, u32>,
}

/// The names of the error rates and of the detection shares, in the order shown.
const RATES: [&str; 5] = ["wer", "cer", "any_wer", "en_kept", "native_wer"];
const CHOICES: [&str; 3] = ["right", "right_after_same", "right_after_other"];
/// The values that each have to have a limit when limits are required: the others are only shown.
const GATED: [&str; 2] = ["wer", "cer"];

fn row(group: &Group, outcomes: &[Outcome]) -> Row {
    let distinct = |items: BTreeSet<&str>| items.len();
    let speakers: BTreeSet<&str> = group
        .recordings
        .iter()
        .filter_map(|r| r.speaker.as_deref())
        .collect();
    let mut samples = 0;
    let mut total = Counts::default();
    let mut choices = [0_u32; 3];
    for (recording, outcome) in group.recordings.iter().zip(outcomes) {
        match outcome {
            Outcome::Words {
                samples: length,
                written,
            } => {
                samples += length;
                total.add(&score(&recording.text, written, CleanOpts::default()).counts);
            }
            Outcome::Choice {
                samples: length,
                alone,
                after_same,
                after_other,
            } => {
                samples += length;
                for (sum, right) in choices.iter_mut().zip([alone, after_same, after_other]) {
                    *sum += u32::from(*right);
                }
            }
        }
    }

    let value = |name, value: f64| Value {
        name,
        value: value.is_finite().then(|| round(value)),
        limit: None,
        bound: None,
    };
    let detect = matches!(group.set, Set::Detect(_));
    let count = u32::try_from(group.recordings.len()).unwrap_or(u32::MAX);
    let (values, counts) = if detect {
        let share = |n: u32| 100.0 * f64::from(n) / f64::from(count.max(1));
        let values = CHOICES
            .iter()
            .zip(choices)
            .map(|(name, n)| value(name, share(n)))
            .collect();
        (values, BTreeMap::new())
    } else {
        let rates = [
            total.wer(),
            total.cer(),
            total.any_wer(),
            total.en_kept_pct(),
            total.native_wer(),
        ];
        let values = RATES.iter().zip(rates).map(|(n, v)| value(n, v)).collect();
        let counts = BTreeMap::from([
            ("words", total.ref_words),
            ("substituted", total.subs),
            ("deleted", total.dels),
            ("inserted", total.ins),
            ("english_words", total.en_ref),
            ("empty", total.empty_outputs),
        ]);
        (values, counts)
    };
    Row {
        set: group.set.name(),
        language: group.lang,
        recordings: group.recordings.len(),
        sentences: distinct(group.recordings.iter().map(|r| r.text.as_str()).collect()),
        speakers: (!speakers.is_empty()).then_some(speakers.len()),
        minutes: round(samples as f64 / f64::from(Utterance::SAMPLE_RATE) / 60.0),
        values,
        counts,
    }
}

/// Puts the limits next to the values and says what is worse than it may be. A limit on a value that does not exist
/// is a mistake in the baseline, not something to skip: it would otherwise check nothing for ever.
fn judge(rows: &mut [Row], limits: &Limits, require: bool) -> Vec<String> {
    let mut wrong = Vec::new();
    for row in rows {
        let language = row.language.to_string();
        for (set, lang, name) in limits.keys() {
            if *set == row.set && *lang == language && row.values.iter().all(|v| v.name != name) {
                wrong.push(format!(
                    "{set} {lang}: the baseline has a limit for `{name}`, which eval does not measure"
                ));
            }
        }
        for value in &mut row.values {
            let at = format!("{} {language} {}", row.set, value.name);
            let key = (row.set.clone(), language.clone(), value.name.to_owned());
            let Some(limit) = limits.get(&key) else {
                let gated = GATED.contains(&value.name) || CHOICES.contains(&value.name);
                if require && gated {
                    wrong.push(format!("{at}: the baseline has no limit for it"));
                }
                continue;
            };
            value.limit = Some(limit.limit);
            value.bound = Some(limit.bound);
            if limit.recordings != row.recordings {
                wrong.push(format!(
                    "{at}: {} recordings, and the limit was set on {}",
                    row.recordings, limit.recordings
                ));
                continue;
            }
            match (value.value, limit.bound) {
                (Some(v), Bound::Max) if v <= limit.limit => {}
                (Some(v), Bound::Min) if v >= limit.limit => {}
                (Some(v), _) => wrong.push(format!("{at}: {v}, limit {}", limit.limit)),
                (None, _) => wrong.push(format!("{at}: nothing was counted")),
            }
        }
    }
    wrong
}

fn table(rows: &[Row]) -> String {
    let mut out = String::new();
    let cell = |row: &Row, name: &str| {
        let value = row.values.iter().find(|v| v.name == name);
        let text = value
            .and_then(|v| v.value)
            .map_or_else(|| "-".into(), |v| format!("{v:.1}"));
        match value.and_then(|v| v.limit) {
            Some(limit) => format!("{text} ({limit:.1})"),
            None => text,
        }
    };
    let detect = |row: &&Row| row.set.starts_with("detect");
    let mut head = false;
    for row in rows.iter().filter(|r| !detect(r)) {
        if !std::mem::replace(&mut head, true) {
            out.push_str("Error rates in per cent, limits in brackets.\n");
            let _ = writeln!(
                out,
                "{:<10} {:<4} {:>5} {:>5} {:>7} {:>6} {:>12} {:>12} {:>10} {:>12} {:>10} {:>5} {:>5} {:>5}",
                "set",
                "lang",
                "recs",
                "sent",
                "minutes",
                "words",
                "WER",
                "CER",
                "any script",
                "English kept",
                "native",
                "del",
                "ins",
                "empty",
            );
        }
        let count = |name| row.counts.get(name).copied().unwrap_or(0);
        let _ = writeln!(
            out,
            "{:<10} {:<4} {:>5} {:>5} {:>7.1} {:>6} {:>12} {:>12} {:>10} {:>12} {:>10} {:>5} {:>5} {:>5}",
            row.set,
            row.language.to_string(),
            row.recordings,
            row.sentences,
            row.minutes,
            count("words"),
            cell(row, "wer"),
            cell(row, "cer"),
            cell(row, "any_wer"),
            format!("{} of {}", cell(row, "en_kept"), count("english_words")),
            cell(row, "native_wer"),
            count("deleted"),
            count("inserted"),
            count("empty"),
        );
    }
    head = false;
    for row in rows.iter().filter(detect) {
        if !std::mem::replace(&mut head, true) {
            out.push_str(
                "The language chosen among en, te, hi was the one spoken, in per cent. Limits in brackets.\n",
            );
            let _ = writeln!(
                out,
                "{:<13} {:<4} {:>5} {:>16} {:>22} {:>24}",
                "set",
                "lang",
                "clips",
                "nothing before",
                "same language before",
                "another language before",
            );
        }
        let _ = writeln!(
            out,
            "{:<13} {:<4} {:>5} {:>16} {:>22} {:>24}",
            row.set,
            row.language.to_string(),
            row.recordings,
            cell(row, "right"),
            cell(row, "right_after_same"),
            cell(row, "right_after_other"),
        );
    }
    out
}

#[derive(Serialize)]
struct Report {
    rows: Vec<Row>,
    jobs: usize,
    wall_s: f64,
    worse: Vec<String>,
}

pub fn run(args: Args, globals: &Globals) -> Result<(), Failure> {
    let started = Instant::now();
    // Read first: a mistake in it should not cost a decode of everything.
    let limits = match &args.baseline {
        Some(path) => limits(
            &std::fs::read_to_string(path)
                .map_err(|_| Failure::Blocked("the baseline file is not there".into()))?,
        )?,
        None => Limits::new(),
    };
    let dictionary: Vec<String> = match &args.dictionary {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|_| Failure::Blocked("the dictionary file is not there".into()))?
            .lines()
            .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let testsets = args
        .testsets
        .unwrap_or_else(|| globals.cache.join("testsets"));
    let how = How {
        mixing: args.mixing.0,
        auto: args.auto,
        last: args.last,
    };
    if args.test_half {
        note("reading the test half of CS-FLEURS: one run, of a frozen candidate");
    }
    let groups = groups(&args.sets, &testsets, args.test_half)?;
    let mut languages: Vec<Lang> = groups.iter().flat_map(|g| how.languages(g.lang)).collect();
    languages.sort_by_key(|lang| lang.to_string());
    languages.dedup();
    let mut engine = engine(globals, &languages, Some(1))?;
    if let Some(inside) = &args.inside {
        engine.set_inside_sentences(inside);
    }

    let jobs = args.jobs.unwrap_or_else(|| {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    });
    let work: Vec<(usize, usize)> = groups
        .iter()
        .enumerate()
        .flat_map(|(g, group)| (0..group.recordings.len()).map(move |r| (g, r)))
        .collect();
    note(format_args!("{} recordings, {jobs} at a time", work.len()));
    let outcomes = in_parallel(jobs, work.len(), |at| {
        let (g, r) = work[at];
        run_one(
            &engine,
            &groups[g],
            &groups[g].recordings[r],
            how,
            &dictionary,
        )
    })?;

    if let Some(path) = &args.outputs {
        let mut lines = String::from("set\tlanguage\tclip\texpected\twritten\n");
        for (&(g, r), outcome) in work.iter().zip(&outcomes) {
            if let Outcome::Words { written, .. } = outcome {
                let (group, recording) = (&groups[g], &groups[g].recordings[r]);
                let flat = |text: &str| text.replace(['\t', '\n'], " ");
                let _ = writeln!(
                    lines,
                    "{}\t{}\t{}\t{}\t{}",
                    group.set.name(),
                    group.lang,
                    recording.id,
                    flat(&recording.text),
                    flat(written),
                );
            }
        }
        std::fs::write(path, lines)?;
    }

    let mut rows = Vec::new();
    let mut rest = outcomes.as_slice();
    for group in &groups {
        let (mine, after) = rest.split_at(group.recordings.len().min(rest.len()));
        rows.push(row(group, mine));
        rest = after;
    }
    let worse = judge(&mut rows, &limits, args.require_limits);
    let report = Report {
        rows,
        jobs,
        wall_s: round(started.elapsed().as_secs_f64()),
        worse,
    };
    if args.json {
        say(serde_json::to_string(&report).map_err(anyhow::Error::from)?)?;
    } else {
        say(table(&report.rows).trim_end())?;
        say(format_args!(
            "{} s on {} decodes at a time",
            report.wall_s, report.jobs
        ))?;
    }
    if report.worse.is_empty() {
        Ok(())
    } else {
        Err(Failure::Failed(format!(
            "worse than the baseline allows: {}",
            report.worse.join("; ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_set_name_is_known() {
        for name in SET_NAMES.split(", ") {
            let name = name.trim();
            let set: Set = name.parse().unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(set.name(), name);
        }
        assert!("fleurs-ta".parse::<Set>().is_err());
    }

    #[test]
    fn long_recordings_are_whole_clips_up_to_the_length() {
        // Target 10, shortest 6: 4+4+4 = 12, then 4+4+4, then 4+4 = 8 is kept.
        assert_eq!(
            join(&[4; 8], 10, 6),
            [vec![0, 1, 2], vec![3, 4, 5], vec![6, 7]]
        );
        // A leftover of 4 is dropped; nothing gives nothing.
        assert_eq!(join(&[4; 4], 10, 6), [vec![0, 1, 2]]);
        assert!(join(&[], 10, 0).is_empty());
    }

    #[test]
    fn even_sentences_are_the_tuning_half_and_odd_ones_the_test_half() {
        assert!(in_half("tel_1814_VSL", false) && !in_half("tel_1814_VSL", true));
        assert!(in_half("tel_1813_VSL", true) && !in_half("tel_1813_VSL", false));
        // A clip without a number is in neither.
        assert!(!in_half("strange", false) && !in_half("strange", true));
    }

    #[test]
    fn what_is_offered_follows_how_it_is_dictated() {
        let forced = |mixing| How {
            mixing,
            auto: false,
            last: None,
        };
        let telugu = forced(Mixing::Off).options(Lang::TELUGU, &[]);
        assert_eq!(
            (telugu.languages, telugu.forced),
            (vec![Lang::TELUGU], Some(Lang::TELUGU))
        );
        // The English words need the English pack.
        let inside = forced(Mixing::WithinSentence).languages(Lang::TELUGU);
        assert_eq!(inside, [Lang::TELUGU, Lang::ENGLISH]);
        let english = forced(Mixing::WithinSentence).languages(Lang::ENGLISH);
        assert_eq!(english, [Lang::ENGLISH]);
        let auto = How {
            mixing: Mixing::ByPause,
            auto: true,
            last: Some(Lang::TELUGU),
        };
        let want = auto.options(Lang::HINDI, &[]);
        assert_eq!(
            (want.languages.len(), want.forced, want.mixing, want.last),
            (3, None, Mixing::ByPause, Some(Lang::TELUGU))
        );
    }

    fn one_row(wer: f64, recordings: usize) -> Vec<Row> {
        vec![Row {
            set: "fleurs-te".into(),
            language: Lang::TELUGU,
            recordings,
            sentences: 1,
            speakers: None,
            minutes: 1.0,
            values: vec![
                Value {
                    name: "wer",
                    value: Some(wer),
                    limit: None,
                    bound: None,
                },
                Value {
                    name: "right",
                    value: Some(90.0),
                    limit: None,
                    bound: None,
                },
            ],
            counts: BTreeMap::new(),
        }]
    }

    const BASELINE: &str = "# comment\nset\tlang\trecordings\tvalue\tbaseline\tbound\tlimit\n\
        fleurs-te\tte\t5\twer\t21.5\tmax\t22.0\nfleurs-te\tte\t5\tright\t92.0\tmin\t89.5\n";

    #[test]
    fn worse_than_the_limit_is_named_and_at_the_limit_is_not() {
        let limits = limits(BASELINE).expect("read");
        assert!(judge(&mut one_row(22.0, 5), &limits, true).is_empty());
        assert_eq!(
            judge(&mut one_row(22.1, 5), &limits, false),
            ["fleurs-te te wer: 22.1, limit 22"]
        );
        // Fewer recordings than the limit was set on proves nothing, however good the value.
        let fewer = judge(&mut one_row(1.0, 4), &limits, false);
        assert!(fewer[0].contains("4 recordings"), "{fewer:?}");
        // No limit at all: fine unless limits are required, and then every gated value is named.
        assert!(judge(&mut one_row(99.0, 5), &Limits::new(), false).is_empty());
        assert_eq!(judge(&mut one_row(99.0, 5), &Limits::new(), true).len(), 2);
    }

    #[test]
    fn taking_one_limit_away_or_misspelling_it_does_not_pass() {
        let only_right = limits("fleurs-te\tte\t5\tright\t92.0\tmin\t89.5\n").expect("read");
        assert_eq!(
            judge(&mut one_row(99.0, 5), &only_right, true),
            ["fleurs-te te wer: the baseline has no limit for it"]
        );
        let misspelled =
            limits(&format!("{BASELINE}fleurs-te\tte\t5\twre\t1.0\tmax\t1.0\n")).expect("read");
        assert_eq!(
            judge(&mut one_row(22.0, 5), &misspelled, false),
            ["fleurs-te te: the baseline has a limit for `wre`, which eval does not measure"]
        );
        // A limit for a set that was not run is not a mistake.
        let another = limits("long-te\tte\t5\twer\t1.0\tmax\t1.0\n").expect("read");
        assert!(judge(&mut one_row(99.0, 5), &another, false).is_empty());
    }

    #[test]
    fn a_floor_fails_below_it() {
        let text = "fleurs-te\tte\t5\tright\t92.0\tmin\t90.1\n";
        let limits = limits(text).expect("read");
        assert_eq!(
            judge(&mut one_row(1.0, 5), &limits, false),
            ["fleurs-te te right: 90, limit 90.1"]
        );
    }

    #[test]
    fn a_baseline_that_cannot_be_read_is_an_error() {
        for bad in [
            "fleurs-te\tte\t5\twer\t21.5\tmax",
            "fleurs-te\tte\tfive\twer\t21.5\tmax\t22.0",
            "fleurs-te\tte\t5\twer\t21.5\tunder\t22.0",
            "fleurs-te\tte\t5\twer\t21.5\tmax\tNaN",
            "a\tb\t1\tc\t1\tmax\t1\na\tb\t1\tc\t1\tmax\t2",
        ] {
            assert!(limits(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parallel_work_comes_back_in_order_and_a_failure_is_passed_on() {
        let squares = in_parallel(4, 100, |i| Ok(i * i)).expect("all fine");
        assert_eq!(squares, (0..100).map(|i| i * i).collect::<Vec<_>>());
        let failed = in_parallel(4, 10, |i| match i {
            3 | 7 => Err(Failure::Failed(format!("number {i}"))),
            _ => Ok(i),
        });
        assert_eq!(
            failed.expect_err("two failed").to_string(),
            "error: number 3"
        );
    }

    #[test]
    fn the_other_language_differs() {
        for (lang, _) in FLEURS {
            assert_ne!(another(lang), lang);
        }
    }
}
