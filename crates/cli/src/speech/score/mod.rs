//! Scoring, as the mixed-language-speech skill describes it: no engine, no files. Error rates in the writer's own
//! script and in any script (by a rough sound form), English words kept in English letters, and characters.
//!
//! Written by the session that made the first measurements (plan/status/S5-early.md) and moved here with its
//! hand-worked cases, `tests/mixed/scoring-cases.tsv`.

pub mod align;
/// For telling whether two candidates really differ (`plan/04-mixed-language.md`). `eval` compares one candidate
/// with stored rates, so it does not use it yet.
#[allow(dead_code)]
pub mod bootstrap;
pub mod clean;
pub mod metrics;
/// The rough sound form, shared with the word rule that matches by it.
pub use dhvani_asr::mixed::sound;

#[cfg(test)]
mod tests {
    use super::clean::CleanOpts;
    use super::metrics::{Counts, score};

    #[test]
    fn hand_worked_cases() {
        let mut seen = 0;
        for line in include_str!("../../../../../tests/mixed/scoring-cases.tsv").lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            assert_eq!(f.len(), 12, "{line}");
            let opts = CleanOpts {
                strip_nukta: f[1] == "strip",
                ..Default::default()
            };
            let c: Counts = score(f[2], f[3], opts).counts;
            let n = |i: usize| f[i].parse::<u32>().expect("a number");
            let got = (
                c.ref_words,
                c.errors(),
                c.any_errors,
                c.en_ref,
                c.en_kept,
                c.native_ref,
                c.native_errors,
                c.ins,
            );
            let want = (n(4), n(5), n(6), n(7), n(8), n(9), n(10), n(11));
            assert_eq!(
                got, want,
                "case {}: (ref words, errors, any-script errors, English words, English kept, native words, native errors, insertions)\nref: {}\nout: {}",
                f[0], f[2], f[3]
            );
            seen += 1;
        }
        assert_eq!(
            seen, 8,
            "a case is missing, or one was added without raising this"
        );
    }

    #[test]
    fn rates_divide_once_over_all_clips() {
        // Clip 1: 1 error in 1 word. Clip 2: 0 errors in 9 words. Together 1/10, not (100% + 0%) / 2.
        let mut total = score("report", "rapport", CleanOpts::default()).counts;
        total.add(
            &score(
                "a b c d e f g h i",
                "a b c d e f g h i",
                CleanOpts::default(),
            )
            .counts,
        );
        assert_eq!(total.wer(), 10.0);
    }

    #[test]
    fn characters() {
        // "abc de" against "abd de": one character of six.
        let c = score("abc de", "abd de", CleanOpts::default()).counts;
        assert_eq!((c.char_errors, c.ref_chars), (1, 6));
    }
}
