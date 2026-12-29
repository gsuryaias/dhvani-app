//! The four numbers, plus plain word and character errors. Errors are counted per clip and
//! divided once, over all clips.

use super::align::{Op, align, distance};
use super::clean::{CleanOpts, Kind, kind, tokens};
use super::sound;

/// Endings a Telugu speaker sticks to an English word (from the skill's list).
pub const TELUGU_ENDINGS: &[&str] = &[
    "లోని",
    "లకు",
    "లను",
    "లో",
    "గా",
    "తో",
    "ను",
    "ని",
    "కు",
    "కి",
    "పై",
    "లు",
];

/// What happened to one English reference word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The same word in English letters.
    Kept,
    /// The right sound, written in Telugu or Devanagari.
    OtherScript,
    Wrong,
    Missing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub clips: u32,
    pub ref_words: u32,
    pub subs: u32,
    pub dels: u32,
    pub ins: u32,
    pub any_errors: u32,
    pub en_ref: u32,
    pub en_kept: u32,
    pub native_ref: u32,
    pub native_errors: u32,
    pub digit_words: u32,
    pub ref_chars: u32,
    pub char_errors: u32,
    pub empty_outputs: u32,
    pub out_other_script: u32,
    pub out_wrong: u32,
    pub out_missing: u32,
}

impl Counts {
    pub fn add(&mut self, o: &Counts) {
        self.clips += o.clips;
        self.ref_words += o.ref_words;
        self.subs += o.subs;
        self.dels += o.dels;
        self.ins += o.ins;
        self.any_errors += o.any_errors;
        self.en_ref += o.en_ref;
        self.en_kept += o.en_kept;
        self.native_ref += o.native_ref;
        self.native_errors += o.native_errors;
        self.digit_words += o.digit_words;
        self.ref_chars += o.ref_chars;
        self.char_errors += o.char_errors;
        self.empty_outputs += o.empty_outputs;
        self.out_other_script += o.out_other_script;
        self.out_wrong += o.out_wrong;
        self.out_missing += o.out_missing;
    }
    pub fn errors(&self) -> u32 {
        self.subs + self.dels + self.ins
    }
    pub fn wer(&self) -> f64 {
        pct(self.errors(), self.ref_words)
    }
    pub fn any_wer(&self) -> f64 {
        pct(self.any_errors, self.ref_words)
    }
    pub fn en_kept_pct(&self) -> f64 {
        pct(self.en_kept, self.en_ref)
    }
    pub fn native_wer(&self) -> f64 {
        pct(self.native_errors, self.native_ref)
    }
    pub fn cer(&self) -> f64 {
        pct(self.char_errors, self.ref_chars)
    }
}

pub fn pct(n: u32, d: u32) -> f64 {
    if d == 0 {
        f64::NAN
    } else {
        100.0 * f64::from(n) / f64::from(d)
    }
}

/// Are these the same word once the letters are forgotten? Only across scripts: two words in
/// the same script must be spelled the same, so this measures the choice of letters alone.
fn same_sound(reference: &str, output: &str) -> bool {
    if reference == output {
        return true;
    }
    match (kind(reference), kind(output)) {
        (Kind::English, Kind::Telugu | Kind::Devanagari) => {
            sound::native_is_english(output, reference)
        }
        (Kind::Telugu | Kind::Devanagari, Kind::English) => {
            sound::native_is_english(reference, output)
        }
        _ => false,
    }
}

/// Is `output` the English word `en` with the Telugu ending `ending` stuck to it?
fn is_joined(en: &str, ending: &str, output: &str) -> bool {
    kind(en) == Kind::English
        && TELUGU_ENDINGS.contains(&ending)
        && kind(output) == Kind::Telugu
        && output
            .strip_suffix(ending)
            .is_some_and(|stem| sound::native_is_english(stem, en))
}

pub struct ClipScore {
    pub counts: Counts,
    /// (English reference word, what happened to it, what was written for it). Read when looking into mistakes.
    #[allow(dead_code)]
    pub english: Vec<(String, Outcome, String)>,
}

pub fn score(reference: &str, output: &str, opts: CleanOpts) -> ClipScore {
    let r = tokens(reference, opts);
    let h = tokens(output, opts);
    let mut c = Counts {
        clips: 1,
        ref_words: r.len() as u32,
        ..Counts::default()
    };
    c.empty_outputs = u32::from(h.is_empty());
    c.digit_words = r
        .iter()
        .filter(|w| w.chars().any(|ch| ch.is_ascii_digit()))
        .count() as u32;
    c.en_ref = r.iter().filter(|w| kind(w) == Kind::English).count() as u32;
    c.native_ref = r
        .iter()
        .filter(|w| matches!(kind(w), Kind::Telugu | Kind::Devanagari))
        .count() as u32;

    // Exact script.
    let exact = align(
        r.len(),
        h.len(),
        |i, j| r[i] == h[j],
        |i, j| r[i] == h[j],
        |_, _| false,
    );
    for op in &exact {
        match *op {
            Op::Equal(i, _) => c.en_kept += u32::from(kind(&r[i]) == Kind::English),
            Op::Sub(i, _) => {
                c.subs += 1;
                c.native_errors +=
                    u32::from(matches!(kind(&r[i]), Kind::Telugu | Kind::Devanagari));
            }
            Op::Del(i) => {
                c.dels += 1;
                c.native_errors +=
                    u32::from(matches!(kind(&r[i]), Kind::Telugu | Kind::Devanagari));
            }
            Op::Ins(_) => c.ins += 1,
            Op::Join(..) => unreachable!("joins are off in the exact alignment"),
        }
    }

    // Any script.
    let same: Vec<bool> = r
        .iter()
        .flat_map(|a| h.iter().map(move |b| same_sound(a, b)))
        .collect();
    let any = align(
        r.len(),
        h.len(),
        |i, j| same[i * h.len() + j],
        |i, j| r[i] == h[j],
        |i, j| is_joined(&r[i], &r[i + 1], &h[j]),
    );
    let mut english = Vec::new();
    for op in &any {
        match *op {
            Op::Equal(i, j) if kind(&r[i]) == Kind::English => {
                let o = if r[i] == h[j] {
                    Outcome::Kept
                } else {
                    Outcome::OtherScript
                };
                english.push((r[i].clone(), o, h[j].clone()));
            }
            Op::Join(i, j) => english.push((r[i].clone(), Outcome::OtherScript, h[j].clone())),
            Op::Sub(i, j) => {
                c.any_errors += 1;
                if kind(&r[i]) == Kind::English {
                    english.push((r[i].clone(), Outcome::Wrong, h[j].clone()));
                }
            }
            Op::Del(i) => {
                c.any_errors += 1;
                if kind(&r[i]) == Kind::English {
                    english.push((r[i].clone(), Outcome::Missing, String::new()));
                }
            }
            Op::Ins(_) => c.any_errors += 1,
            Op::Equal(..) => {}
        }
    }
    for (_, o, _) in &english {
        match o {
            Outcome::Kept => {}
            Outcome::OtherScript => c.out_other_script += 1,
            Outcome::Wrong => c.out_wrong += 1,
            Outcome::Missing => c.out_missing += 1,
        }
    }

    let rc: Vec<char> = r.join(" ").chars().collect();
    let hc: Vec<char> = h.join(" ").chars().collect();
    c.ref_chars = rc.len() as u32;
    c.char_errors = distance(&rc, &hc) as u32;
    ClipScore { counts: c, english }
}
