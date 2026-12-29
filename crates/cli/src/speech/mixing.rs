//! `dhvani-cli mixed`: what two languages in one dictation gain and cost (Session 5). It sits here, beside `eval`,
//! because it reads what the engine wrote. It prints numbers, and single words of the test sets where a person
//! has to judge them.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dhvani_asr::Engine;
use dhvani_asr::mixed::decode::CHANGE;
use dhvani_asr::mixed::pauses;
use dhvani_core::{Lang, Mixing, Recognizer, SpeechOptions, Transcript, Utterance};
use serde::Serialize;

use super::eval::{self, Recording};
use super::score::bootstrap::difference_range;
use super::score::clean::CleanOpts;
use super::score::metrics::{Counts, pct, score};
use crate::common::{Failure, Globals, engine, note, say};
use crate::mixed::MixingArg;

const LANGUAGES: [Lang; 3] = [Lang::ENGLISH, Lang::TELUGU, Lang::HINDI];
const PAIRS: [(Lang, Lang); 3] = [
    (Lang::ENGLISH, Lang::TELUGU),
    (Lang::ENGLISH, Lang::HINDI),
    (Lang::TELUGU, Lang::HINDI),
];
const RATE: f32 = Utterance::SAMPLE_RATE as f32;
/// What the speech detector leaves around speech: taken off again, so that a gap is as long as it says.
const AROUND: usize = 3_200;
/// Resamples behind each range.
const ROUNDS: usize = 1_000;

#[derive(clap::Args)]
pub struct Set {
    /// [default: $DHVANI_CACHE/testsets]
    #[arg(long, value_name = "DIR")]
    testsets: Option<PathBuf>,
    /// The pauses to leave between the two clips, in seconds
    #[arg(long, value_delimiter = ',', default_value = "0.8,0.5")]
    gaps: Vec<f32>,
    /// Joined clips for each pair and pause
    #[arg(long, default_value_t = 60)]
    count: usize,
    /// The odd-numbered FLEURS sentences, on which nothing was chosen, instead of the even ones
    #[arg(long)]
    check_half: bool,
}

#[derive(clap::Args)]
pub struct JoinedArgs {
    #[command(flatten)]
    set: Set,
    /// JSON instead of a table
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct ChangeCostArgs {
    #[command(flatten)]
    set: Set,
    /// [default: the one the engine uses]
    #[arg(long, value_delimiter = ',')]
    costs: Vec<f32>,
    /// Also recordings of a minute in one language, where any change is wrong
    #[arg(long)]
    long: bool,
    /// JSON instead of a table
    #[arg(long)]
    json: bool,
}

#[derive(clap::Args)]
pub struct CostArgs {
    /// [default: $DHVANI_CACHE/testsets]
    #[arg(long, value_name = "DIR")]
    testsets: Option<PathBuf>,
    /// by_pause or within_sentence
    #[arg(long)]
    mixing: MixingArg,
    /// With within_sentence: the languages that get their English words back, instead of the shipped list
    #[arg(long, value_delimiter = ',', value_name = "LANGS")]
    inside: Option<Vec<Lang>>,
    /// The FLEURS sets to time
    #[arg(long, value_delimiter = ',', default_value = "en,te,hi")]
    languages: Vec<Lang>,
    /// Every Nth clip
    #[arg(long, default_value_t = 4)]
    every: usize,
}

#[derive(clap::Args)]
pub struct CompareArgs {
    /// The `eval --outputs` file of the engine as it is
    before: PathBuf,
    /// The same recordings with mixing
    after: PathBuf,
    /// Judgements of the changes on pure speech (tests/mixed/loan-verdicts.tsv)
    #[arg(long, value_name = "FILE")]
    verdicts: Option<PathBuf>,
}

fn testsets(given: Option<&PathBuf>, globals: &Globals) -> PathBuf {
    given
        .cloned()
        .unwrap_or_else(|| globals.cache.join("testsets"))
}

fn number(id: &str) -> Option<u32> {
    id.split(':').next().and_then(|n| n.parse().ok())
}

/// The FLEURS clips of a language whose sentence numbers are of one parity.
fn half(testsets: &Path, lang: Lang, check: bool) -> Result<Vec<Recording>, Failure> {
    let mut clips = eval::fleurs(testsets, lang)?;
    clips.retain(|clip| number(&clip.id).is_some_and(|n| (n % 2 == 1) == check));
    Ok(clips)
}

/// Two clips of different languages with a pause between.
struct Joined {
    /// Index into [`PAIRS`].
    pair: usize,
    /// Index into the gaps asked for.
    gap: usize,
    spoken: [Lang; 2],
    pcm: Vec<f32>,
    text: String,
}

/// Only the speech of a clip.
fn trimmed(engine: &Engine, pcm: &[f32]) -> Vec<f32> {
    let speech = engine.speech_ranges(pcm);
    let (Some(first), Some(last)) = (speech.first(), speech.last()) else {
        return pcm.to_vec();
    };
    let start = if first.start == 0 {
        0
    } else {
        first.start + AROUND
    };
    let end = if last.end >= pcm.len() {
        pcm.len()
    } else {
        last.end - AROUND
    };
    pcm[start.min(end)..end].to_vec()
}

fn joined(engine: &Engine, testsets: &Path, set: &Set) -> Result<Vec<Joined>, Failure> {
    let mut clips = HashMap::new();
    for lang in LANGUAGES {
        clips.insert(lang, half(testsets, lang, set.check_half)?);
    }
    let mut out = Vec::new();
    for (pair, &(a, b)) in PAIRS.iter().enumerate() {
        let both = clips[&a].iter().zip(&clips[&b]).take(set.count);
        for (i, (x, y)) in both.enumerate() {
            // Each language comes first as often as second.
            let (spoken, [first, second]) = if i % 2 == 0 {
                ([a, b], [x, y])
            } else {
                ([b, a], [y, x])
            };
            let speech = [
                trimmed(engine, &eval::audio(first)?),
                trimmed(engine, &eval::audio(second)?),
            ];
            for (gap, &seconds) in set.gaps.iter().enumerate() {
                let mut pcm = speech[0].clone();
                pcm.resize(pcm.len() + (seconds * RATE) as usize, 0.0);
                pcm.extend_from_slice(&speech[1]);
                out.push(Joined {
                    pair,
                    gap,
                    spoken,
                    pcm,
                    text: format!("{} {}", first.text, second.text),
                });
            }
        }
    }
    Ok(out)
}

/// Each language once per run of it.
fn runs(languages: impl IntoIterator<Item = Lang>) -> Vec<Lang> {
    let mut out: Vec<Lang> = languages.into_iter().collect();
    out.dedup();
    out
}

fn automatic(mixing: Mixing) -> SpeechOptions {
    SpeechOptions {
        languages: LANGUAGES.to_vec(),
        mixing,
        ..SpeechOptions::default()
    }
}

fn dictate(engine: &Engine, pcm: &[f32], want: &SpeechOptions) -> Result<Transcript, Failure> {
    let audio = Utterance {
        id: 0,
        pcm: pcm.to_vec().into(),
    };
    Ok(engine.transcribe(&audio, want)?)
}

fn jobs() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
}

#[derive(Serialize)]
struct JoinedRow {
    pair: String,
    gap: f32,
    clips: usize,
    /// Per cent of clips written as the two languages, in the order spoken.
    both: f64,
    /// Per cent written in one language only.
    one: f64,
    wer: f64,
    /// Without mixing: one language for the whole clip.
    wer_off: f64,
}

#[derive(Serialize)]
struct JoinedReport {
    change_cost: f32,
    rows: Vec<JoinedRow>,
}

fn one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

pub fn run_joined(args: &JoinedArgs, globals: &Globals) -> Result<(), Failure> {
    let engine = engine(globals, &LANGUAGES, Some(1))?;
    let clips = joined(
        &engine,
        &testsets(args.set.testsets.as_ref(), globals),
        &args.set,
    )?;
    note(format_args!("{} joined recordings", clips.len()));
    let outcomes = eval::in_parallel(jobs(), clips.len(), |at| {
        let clip = &clips[at];
        let mixed = dictate(&engine, &clip.pcm, &automatic(Mixing::ByPause))?;
        let off = dictate(&engine, &clip.pcm, &automatic(Mixing::Off))?;
        let found = runs(mixed.segments.iter().map(|s| s.lang));
        let counts =
            |t: &Transcript| score(&clip.text, t.text().reveal(), CleanOpts::default()).counts;
        Ok((found, counts(&mixed), counts(&off)))
    })?;
    let mut rows = Vec::new();
    for (pair, &(a, b)) in PAIRS.iter().enumerate() {
        for (gap, &seconds) in args.set.gaps.iter().enumerate() {
            let (mut n, mut both, mut one) = (0, 0, 0);
            let (mut mixed, mut off) = (Counts::default(), Counts::default());
            for (clip, (found, with, without)) in clips.iter().zip(&outcomes) {
                if (clip.pair, clip.gap) != (pair, gap) {
                    continue;
                }
                n += 1;
                both += u32::from(found[..] == clip.spoken);
                one += u32::from(found.len() == 1);
                mixed.add(with);
                off.add(without);
            }
            rows.push(JoinedRow {
                pair: format!("{a}-{b}"),
                gap: seconds,
                clips: n as usize,
                both: one_decimal(pct(both, n)),
                one: one_decimal(pct(one, n)),
                wer: one_decimal(mixed.wer()),
                wer_off: one_decimal(off.wer()),
            });
        }
    }
    if args.json {
        let report = JoinedReport {
            change_cost: CHANGE,
            rows,
        };
        return say(serde_json::to_string(&report).map_err(anyhow::Error::from)?);
    }
    say("pair   pause  clips  both found  one only   WER by pause   WER off")?;
    for r in rows {
        say(format_args!(
            "{:<6} {:>5} {:>6} {:>10.1}% {:>8.1}% {:>14.1} {:>9.1}",
            r.pair, r.gap, r.clips, r.both, r.one, r.wer, r.wer_off
        ))?;
    }
    Ok(())
}

/// The pieces of one recording with their scores, to try costs on without listening again.
type Scored = Vec<Vec<f32>>;

fn scored(engine: &Engine, pcm: &[f32]) -> Scored {
    engine
        .pieces(pcm, &LANGUAGES)
        .into_iter()
        .map(|(_, scores)| scores)
        .collect()
}

#[derive(Serialize)]
struct Changed {
    /// The language, with "long " before it for recordings of a minute.
    set: String,
    /// Recordings in which a change of language was found.
    wrong: usize,
    of: usize,
}

#[derive(Serialize)]
struct CostRow {
    cost: f32,
    /// Per cent of joined clips found as spoken, for each pause.
    both: Vec<f64>,
    changed: Vec<Changed>,
}

pub fn run_change_cost(args: &ChangeCostArgs, globals: &Globals) -> Result<(), Failure> {
    let engine = engine(globals, &[], Some(1))?;
    let folder = testsets(args.set.testsets.as_ref(), globals);
    let clips = joined(&engine, &folder, &args.set)?;
    let two = eval::in_parallel(jobs(), clips.len(), |at| {
        Ok(scored(&engine, &clips[at].pcm))
    })?;

    let mut pure: Vec<(String, Vec<Scored>)> = Vec::new();
    for lang in LANGUAGES {
        let mut sets = vec![("", half(&folder, lang, args.set.check_half)?)];
        if args.long {
            sets.push(("long ", eval::long(&folder, lang)?));
        }
        for (name, recordings) in sets {
            let scores = eval::in_parallel(jobs(), recordings.len(), |at| {
                Ok(scored(&engine, &eval::audio(&recordings[at])?))
            })?;
            pure.push((format!("{name}{lang}"), scores));
        }
    }

    let changes = |scores: &Scored, cost: f32| {
        runs(pauses::choose(scores, cost).iter().map(|&i| LANGUAGES[i]))
    };
    let costs = if args.costs.is_empty() {
        vec![CHANGE]
    } else {
        args.costs.clone()
    };
    let rows: Vec<CostRow> = costs
        .into_iter()
        .map(|cost| CostRow {
            cost,
            both: (0..args.set.gaps.len())
                .map(|gap| {
                    let of_gap = || clips.iter().zip(&two).filter(|(clip, _)| clip.gap == gap);
                    let found = of_gap()
                        .filter(|(clip, scores)| changes(scores, cost)[..] == clip.spoken)
                        .count();
                    one_decimal(pct(found as u32, of_gap().count() as u32))
                })
                .collect(),
            changed: pure
                .iter()
                .map(|(set, scores)| Changed {
                    set: set.clone(),
                    wrong: scores.iter().filter(|s| changes(s, cost).len() > 1).count(),
                    of: scores.len(),
                })
                .collect(),
        })
        .collect();
    if args.json {
        return say(serde_json::to_string(&rows).map_err(anyhow::Error::from)?);
    }
    say("Joined: per cent found in the order spoken. One language: recordings wrongly changed.")?;
    let mut head = String::from("cost");
    for &gap in &args.set.gaps {
        head += &format!("  both at {gap} s");
    }
    for (set, scores) in &pure {
        head += &format!("  changed: {set} of {}", scores.len());
    }
    say(head)?;
    for row in &rows {
        let mut line = format!("{:<4}", row.cost);
        for both in &row.both {
            line += &format!("  {both:>11.1}%");
        }
        for changed in &row.changed {
            line += &format!(
                "  {:>width$}",
                changed.wrong,
                width = changed.set.len() + 16
            );
        }
        say(line)?;
    }
    Ok(())
}

/// The fastest of the runs.
fn timed(
    engine: &Engine,
    pcm: &[f32],
    want: &SpeechOptions,
) -> Result<(Duration, Transcript), Failure> {
    let started = Instant::now();
    let transcript = dictate(engine, pcm, want)?;
    Ok((started.elapsed(), transcript))
}

/// The value at a share of the way through values in order.
fn at(sorted: &[f64], share: f64) -> f64 {
    let last = sorted.len().saturating_sub(1);
    sorted
        .get((last as f64 * share).round() as usize)
        .copied()
        .unwrap_or(f64::NAN)
}

pub fn run_cost(args: &CostArgs, globals: &Globals) -> Result<(), Failure> {
    // As the app does before anything else.
    let _ = dhvani_asr::memory::return_freed_memory();
    let folder = testsets(args.testsets.as_ref(), globals);
    let mut engine = engine(globals, &LANGUAGES, None)?;
    if let Some(inside) = &args.inside {
        engine.set_inside_sentences(inside);
    }
    say(format_args!(
        "One recording at a time, {} threads, the fastest of two runs each. Time added in ms per 10 s of audio.",
        engine.threads()
    ))?;
    say(
        "set        clips  texts differ  WER off  WER mixed  off, median  added: median    p90    max",
    )?;
    let (off, mixed) = (automatic(Mixing::Off), automatic(args.mixing.0));
    for &lang in &args.languages {
        let recordings = eval::fleurs(&folder, lang)?;
        let (mut added, mut alone) = (Vec::new(), Vec::new());
        let (mut without, mut with) = (Counts::default(), Counts::default());
        let (mut clips, mut differ) = (0, 0);
        for recording in recordings.iter().step_by(args.every.max(1)) {
            let pcm = eval::audio(recording)?;
            // Off, mixed, mixed, off: a slow spell of the machine falls on both alike.
            let a = timed(&engine, &pcm, &off)?;
            let b = timed(&engine, &pcm, &mixed)?;
            let c = timed(&engine, &pcm, &mixed)?;
            let d = timed(&engine, &pcm, &off)?;
            let per_ten = 10.0 * f64::from(RATE) / pcm.len() as f64;
            let (plain, mixing) = (a.0.min(d.0), b.0.min(c.0));
            alone.push(plain.as_secs_f64() * 1000.0 * per_ten);
            added.push((mixing.as_secs_f64() - plain.as_secs_f64()) * 1000.0 * per_ten);
            let (old, new) = (a.1.text(), b.1.text());
            clips += 1;
            differ += u32::from(old != new);
            without.add(&score(&recording.text, old.reveal(), CleanOpts::default()).counts);
            with.add(&score(&recording.text, new.reveal(), CleanOpts::default()).counts);
        }
        alone.sort_by(f64::total_cmp);
        added.sort_by(f64::total_cmp);
        say(format_args!(
            "fleurs-{lang}  {clips:>6} {differ:>13} {:>8.2} {:>10.2} {:>12.0} {:>14.1} {:>6.1} {:>6.1}",
            without.wer(),
            with.wer(),
            at(&alone, 0.5),
            at(&added, 0.5),
            at(&added, 0.9),
            at(&added, 1.0),
        ))?;
    }
    Ok(())
}

/// One line of an `eval --outputs` file.
struct Line {
    set: String,
    lang: String,
    clip: String,
    expected: String,
    written: String,
}

fn outputs(path: &Path) -> Result<Vec<Line>, Failure> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| Failure::Blocked("an outputs file is not there".into()))?;
    text.lines()
        .skip(1)
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            match f[..] {
                [set, lang, clip, expected, written] => Ok(Line {
                    set: set.to_owned(),
                    lang: lang.to_owned(),
                    clip: clip.to_owned(),
                    expected: expected.to_owned(),
                    written: written.to_owned(),
                }),
                _ => Err(Failure::Failed(
                    "a line of an outputs file is not five fields".into(),
                )),
            }
        })
        .collect()
}

/// A word without its marks and joiners, as the verdicts list writes it.
fn bare(word: &str) -> String {
    word.trim_matches(|c: char| " .,:;?!\"'()।".contains(c))
        .replace(['\u{200C}', '\u{200D}'], "")
        .to_lowercase()
}

/// Language, word of the pack, word written instead: whether that is right (`L`) or damage.
type Verdicts = BTreeMap<(String, String, String), bool>;

fn verdicts(path: Option<&PathBuf>) -> Result<Verdicts, Failure> {
    let Some(path) = path else {
        return Ok(Verdicts::new());
    };
    let text = std::fs::read_to_string(path)
        .map_err(|_| Failure::Blocked("the verdicts file is not there".into()))?;
    Ok(text
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            match f[..] {
                [lang, native, english, verdict] => Some((
                    (lang.to_owned(), bare(native), bare(english)),
                    verdict == "L",
                )),
                _ => None,
            }
        })
        .collect())
}

/// What a change of words did to one clip of pure speech.
struct Damage {
    /// The text with only the changes that are not judged right.
    real: String,
    changed: u32,
    wrong: u32,
    unjudged: Vec<(String, String)>,
}

fn damage(lang: &str, before: &str, after: &str, verdicts: &Verdicts) -> Result<Damage, Failure> {
    let old: Vec<&str> = before.split_whitespace().collect();
    let new: Vec<&str> = after.split_whitespace().collect();
    if old.len() != new.len() {
        return Err(Failure::Failed(
            "the two outputs differ in more than words: compare a forced language only".into(),
        ));
    }
    let mut out = Damage {
        real: String::new(),
        changed: 0,
        wrong: 0,
        unjudged: Vec::new(),
    };
    let mut real = Vec::with_capacity(old.len());
    for (&old, &new) in old.iter().zip(&new) {
        if old == new {
            real.push(old);
            continue;
        }
        out.changed += 1;
        let key = (lang.to_owned(), bare(old), bare(new));
        let right = verdicts.get(&key).copied();
        if right.is_none() {
            out.unjudged.push((key.1, key.2));
        }
        if right == Some(true) {
            real.push(old);
        } else {
            out.wrong += 1;
            real.push(new);
        }
    }
    out.real = real.join(" ");
    Ok(out)
}

fn counts(expected: &str, written: &str) -> Counts {
    score(expected, written, CleanOpts::default()).counts
}

pub fn run_compare(args: &CompareArgs) -> Result<(), Failure> {
    let (before, after) = (outputs(&args.before)?, outputs(&args.after)?);
    let same = before.len() == after.len()
        && before
            .iter()
            .zip(&after)
            .all(|(a, b)| (&a.set, &a.lang, &a.clip) == (&b.set, &b.lang, &b.clip));
    if !same {
        return Err(Failure::Failed(
            "the two files list different recordings".into(),
        ));
    }
    let verdicts = verdicts(args.verdicts.as_ref())?;
    let mut groups: Vec<(String, String, Vec<usize>)> = Vec::new();
    for (at, line) in before.iter().enumerate() {
        match groups.last_mut() {
            Some((set, lang, lines)) if *set == line.set && *lang == line.lang => lines.push(at),
            _ => groups.push((line.set.clone(), line.lang.clone(), vec![at])),
        }
    }
    for (set, lang, lines) in &groups {
        let (mut old, mut new) = (Counts::default(), Counts::default());
        let (mut errors, mut kept) = (Vec::new(), Vec::new());
        for &at in lines {
            let a = counts(&before[at].expected, &before[at].written);
            let b = counts(&after[at].expected, &after[at].written);
            errors.push((b.errors(), a.errors(), a.ref_words));
            kept.push((b.en_kept, a.en_kept, a.en_ref));
            old.add(&a);
            new.add(&b);
        }
        let (low, high) = difference_range(&errors, ROUNDS);
        say(format_args!(
            "{set} {lang}, {} recordings, {} words, {} English\n  before: WER {:.2}, any script {:.2}, English kept {:.1}%, native {:.2}\n  after:  WER {:.2}, any script {:.2}, English kept {:.1}%, native {:.2}\n  WER change {:+.2} (95% range {low:+.2} to {high:+.2})",
            lines.len(),
            old.ref_words,
            old.en_ref,
            old.wer(),
            old.any_wer(),
            old.en_kept_pct(),
            old.native_wer(),
            new.wer(),
            new.any_wer(),
            new.en_kept_pct(),
            new.native_wer(),
            new.wer() - old.wer(),
        ))?;
        if old.en_ref >= 20 {
            let (low, high) = difference_range(&kept, ROUNDS);
            say(format_args!(
                "  English kept change {:+.1} points (95% range {low:+.1} to {high:+.1})",
                new.en_kept_pct() - old.en_kept_pct()
            ))?;
        }
        if !set.starts_with("fleurs") || *lang == "en" {
            continue;
        }
        // Pure speech of the language: what did the words that changed cost? The odd sentences, in two halves,
        // are the ones no list was built from.
        for quarter in [1, 3] {
            let (mut base, mut strict, mut real) =
                (Counts::default(), Counts::default(), Counts::default());
            let (mut clips, mut changed, mut wrong) = (0, 0, 0);
            let mut unjudged = Vec::new();
            for &at in lines {
                if number(&before[at].clip).is_none_or(|n| n % 4 != quarter) {
                    continue;
                }
                let line = &before[at];
                let d = damage(lang, &line.written, &after[at].written, &verdicts)?;
                base.add(&counts(&line.expected, &line.written));
                strict.add(&counts(&line.expected, &after[at].written));
                real.add(&counts(&line.expected, &d.real));
                clips += 1;
                changed += d.changed;
                wrong += d.wrong;
                unjudged.extend(d.unjudged);
            }
            say(format_args!(
                "  sentences {quarter} mod 4, {clips} clips: damage strict {:+.2}, real {:+.2}; {changed} words changed, {wrong} of them damage; {} not judged",
                strict.wer() - base.wer(),
                real.wer() - base.wer(),
                unjudged.len(),
            ))?;
            unjudged.sort();
            unjudged.dedup();
            for (native, english) in unjudged {
                say(format_args!("  to judge\t{lang}\t{native}\t{english}"))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_right_loan_is_not_real_damage_and_the_rest_is() {
        let mut verdicts = Verdicts::new();
        let key = |a: &str, b: &str| ("hi".to_owned(), a.to_owned(), b.to_owned());
        verdicts.insert(key("डॉक्टर", "doctor"), true);
        verdicts.insert(key("कम", "come"), false);
        let got = damage("hi", "डॉक्टर कम आए, बस।", "doctor come आए, bus।", &verdicts)
            .expect("same words");
        assert_eq!(got.real, "डॉक्टर come आए, bus।");
        assert_eq!((got.changed, got.wrong), (3, 2));
        // What nobody judged counts as damage and is named.
        assert_eq!(got.unjudged, [("बस".to_owned(), "bus".to_owned())]);
        assert!(damage("hi", "a b", "a", &verdicts).is_err());
    }

    #[test]
    fn languages_are_listed_once_per_run() {
        let (en, te) = (Lang::ENGLISH, Lang::TELUGU);
        assert_eq!(runs([te, te, en, en, te]), [te, en, te]);
        assert!(runs([]).is_empty());
    }

    #[test]
    fn places_in_a_row_of_values() {
        let values = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(
            (at(&values, 0.0), at(&values, 0.5), at(&values, 1.0)),
            (1.0, 3.0, 5.0)
        );
        assert!(at(&[], 0.5).is_nan());
    }
}
