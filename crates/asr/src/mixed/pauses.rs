//! A language for each stretch of speech between pauses. Plain functions: the engine finds the speech, scores
//! the languages and decodes; what to decode and how to join it is decided here.
//!
//! On the test sets this changes nothing for English words inside a sentence (`plan/status/S5.md`). It is for
//! someone who changes language at a pause.

use std::ops::Range;

use dhvani_core::{Segment, Spoken};

use super::words::ordinary;

/// The shortest piece that gets a language of its own: 1 s at 16 kHz.
pub const SHORTEST: usize = 16_000;

/// How much of the pause each side keeps where two languages are cut apart: 0.2 s.
pub const MARGIN: usize = 3_200;

/// Joins stretches of speech (in samples, in order) until none is shorter than `shortest`, each with its nearer
/// neighbour. TinyASR's `speech_ranges` has already joined pauses shorter than about 0.4 s.
pub fn join_short(speech: &[Range<usize>], shortest: usize) -> Vec<Range<usize>> {
    let mut pieces = speech.to_vec();
    let mut i = 0;
    while pieces.len() > 1 && i < pieces.len() {
        if pieces[i].len() >= shortest {
            i += 1;
            continue;
        }
        let before = i
            .checked_sub(1)
            .map(|j| pieces[i].start.saturating_sub(pieces[j].end));
        let after = pieces
            .get(i + 1)
            .map(|next| next.start.saturating_sub(pieces[i].end));
        let with_before = match (before, after) {
            (Some(b), Some(a)) => b <= a,
            (Some(_), None) => true,
            _ => false,
        };
        let j = if with_before { i - 1 } else { i };
        pieces[j] = pieces[j].start..pieces[j + 1].end;
        pieces.remove(j + 1);
        // The joined piece may still be short.
        i = j;
    }
    pieces
}

/// The language of each piece, as an index into the scores: the cheapest path through all pieces, where a piece
/// costs -ln of its language's score and each change of language costs `change`. So one short unsure piece does
/// not flip the language. `scores[piece][language]`, each from 0 to 1.
pub fn choose(scores: &[Vec<f32>], change: f32) -> Vec<usize> {
    let Some(languages) = scores.first().map(Vec::len).filter(|&n| n > 0) else {
        return vec![0; scores.len()];
    };
    let cost = |p: f32| -p.max(1e-6).ln();
    let mut total: Vec<f32> = scores[0].iter().map(|&p| cost(p)).collect();
    let mut came_from: Vec<Vec<usize>> = Vec::with_capacity(scores.len());
    for piece in &scores[1..] {
        let mut next = Vec::with_capacity(languages);
        let mut from = Vec::with_capacity(languages);
        for language in 0..languages {
            let mut held = (total[language], language);
            for (other, &t) in total.iter().enumerate() {
                if t + change < held.0 {
                    held = (t + change, other);
                }
            }
            next.push(held.0 + cost(piece.get(language).copied().unwrap_or(0.0)));
            from.push(held.1);
        }
        total = next;
        came_from.push(from);
    }
    let mut language = (0..languages)
        .min_by(|&a, &b| total[a].total_cmp(&total[b]))
        .unwrap_or(0);
    let mut path = vec![language];
    for from in came_from.iter().rev() {
        language = from[language];
        path.push(language);
    }
    path.reverse();
    path
}

/// What to decode, as (samples, language): neighbours of one language in one go, silence included, because every
/// cut loses words at its edges. Between two languages the cut is in the pause, and each side keeps up to
/// `margin` of it. The first stretch starts where the recording starts and the last ends where it ends, so a
/// dictation in one language is decoded exactly as without this. With no pieces there is nothing to choose between
/// and the answer is empty: the caller then decodes the whole recording in one language, as without this.
pub fn stretches(
    pieces: &[Range<usize>],
    choice: &[usize],
    length: usize,
    margin: usize,
) -> Vec<(Range<usize>, usize)> {
    let mut out: Vec<(Range<usize>, usize)> = Vec::new();
    let mut end_of_last = 0;
    for (piece, &language) in pieces.iter().zip(choice) {
        match out.last_mut() {
            Some((_, held)) if *held == language => {}
            Some((range, _)) => {
                let middle = end_of_last + piece.start.saturating_sub(end_of_last) / 2;
                range.end = (end_of_last + margin).min(middle);
                let start = piece.start.saturating_sub(margin).max(middle);
                out.push((start..length, language));
            }
            None => out.push((0..length, language)),
        }
        end_of_last = piece.end;
    }
    out
}

/// Ends of sentences in the three scripts.
fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', ')', '”', '’'])
        .ends_with(['.', '?', '!', '।'])
}

/// The word of the user's dictionary that `word` is, whatever its case, and where it stands in `word`. Punctuation
/// around it, a possessive "'s" and an ending in another script are not part of it.
fn listed<'a>(word: &str, dictionary: &'a [String]) -> Option<(Range<usize>, &'a str)> {
    let start = word.find(|c: char| c.is_ascii_alphanumeric())?;
    let inside = |c: char| c.is_ascii_alphanumeric() || matches!(c, '\'' | '’' | '-');
    let rest = &word[start..];
    let run = &rest[..rest.find(|c| !inside(c)).unwrap_or(rest.len())];
    let without_s = run.strip_suffix("'s").or_else(|| run.strip_suffix("’s"));
    [Some(run), without_s]
        .into_iter()
        .flatten()
        .find_map(|said| {
            dictionary
                .iter()
                .flat_map(|entry| entry.split_whitespace())
                .find(|part| part.eq_ignore_ascii_case(said))
                .map(|part| (start..start + said.len(), part))
        })
}

/// `word` with the capitals the user's dictionary gives it. None: the dictionary does not have it, or lists it
/// in small letters, which says nothing about a capital.
pub(crate) fn as_listed(word: &str, dictionary: &[String]) -> Option<String> {
    let (at, spelling) = listed(word, dictionary)?;
    spelling
        .chars()
        .any(char::is_uppercase)
        .then(|| format!("{}{spelling}{}", &word[..at.start], &word[at.end..]))
}

/// A capital that is the word's own: "I", "I'm", "NASA", or a word the user listed with one.
fn keeps_capital(word: &str, dictionary: &[String]) -> bool {
    let bare: String = word
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string();
    bare == "I"
        || bare.starts_with("I'")
        || bare.starts_with("I’")
        || bare.chars().filter(|c| c.is_uppercase()).count() > 1
        || listed(word, dictionary)
            .is_some_and(|(_, spelling)| spelling.starts_with(char::is_uppercase))
}

fn lowered(word: &str) -> String {
    match word.char_indices().find(|(_, c)| c.is_alphanumeric()) {
        Some((i, first)) => {
            let mut out = String::from(&word[..i]);
            out.extend(first.to_lowercase());
            out.push_str(&word[i + first.len_utf8()..]);
            out
        }
        None => word.to_string(),
    }
}

/// Undoes what TinyASR does to each stretch it decodes on its own, where the sentence simply goes on: the "..."
/// its English pack puts at the end of a stretch that stops mid-sentence, and the capital every stretch starts
/// with. Only an ordinary word loses its capital, so that names keep theirs. A capital after a full stop stays, as
/// do "I" and words in the user's dictionary.
pub fn join(segments: &mut [Segment], dictionary: &[String]) {
    // Whether the text so far stops in the middle of a sentence.
    let mut goes_on = false;
    let count = segments.iter().filter(|s| !s.words.is_empty()).count();
    for (at, segment) in segments
        .iter_mut()
        .filter(|s| !s.words.is_empty())
        .enumerate()
    {
        if goes_on && let Some(first) = segment.words.first_mut() {
            let text = first.text.reveal();
            let bare = text.trim_matches(|c: char| !c.is_alphanumeric());
            if !keeps_capital(text, dictionary) && ordinary(&bare.to_lowercase()) {
                first.text = Spoken::new(lowered(text));
            }
        }
        let Some(last) = segment.words.last_mut() else {
            continue;
        };
        let text = last.text.reveal();
        let cut = text.trim_end_matches('…');
        let cut = cut.strip_suffix("...").unwrap_or(cut);
        // The last stretch keeps its dots: whether they stay is for the text rules.
        let trimmed = cut.len() < text.len() && at + 1 < count;
        // "Really?..." ended its sentence; "and..." did not.
        goes_on = !ends_sentence(if trimmed { cut } else { text });
        if trimmed {
            last.text = Spoken::new(cut.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use dhvani_core::{Lang, Word};

    use super::*;

    #[test]
    fn short_pieces_join_their_nearer_neighbour() {
        let s = SHORTEST;
        // A short piece 0.5 s after a long one and 2 s before the next joins the one before.
        let speech = [0..2 * s, 2 * s + 8_000..2 * s + 16_000, 5 * s..7 * s];
        assert_eq!(
            join_short(&speech, s),
            vec![0..2 * s + 16_000, 5 * s..7 * s]
        );
        // Three short ones become one.
        let speech = [0..4_000, 10_000..14_000, 20_000..24_000];
        assert_eq!(join_short(&speech, s), vec![0..24_000]);
        // A lone short one stays.
        assert_eq!(join_short(&speech[..1], s), vec![0..4_000]);
        assert_eq!(join_short(&[], s), Vec::<Range<usize>>::new());
    }

    #[test]
    fn one_unsure_piece_does_not_flip_the_language() {
        let scores = vec![vec![0.9, 0.1], vec![0.4, 0.6], vec![0.9, 0.1]];
        assert_eq!(choose(&scores, 1.0), vec![0, 0, 0]);
        // Changing for free takes each piece's own best.
        assert_eq!(choose(&scores, 0.0), vec![0, 1, 0]);
        // A sure change is made whatever it costs within reason.
        let scores = vec![vec![0.99, 0.01], vec![0.01, 0.99]];
        assert_eq!(choose(&scores, 1.0), vec![0, 1]);
        assert_eq!(choose(&[], 1.0), Vec::<usize>::new());
    }

    #[test]
    fn neighbours_of_one_language_are_decoded_together() {
        let pieces = [8_000..40_000, 48_000..80_000, 100_000..130_000];
        assert_eq!(
            stretches(&pieces, &[2, 2, 2], 140_000, MARGIN),
            vec![(0..140_000, 2)]
        );
        // A change after the first piece: the pause is 8000 long, each side gets 3200 of it.
        assert_eq!(
            stretches(&pieces, &[0, 1, 1], 140_000, MARGIN),
            vec![(0..43_200, 0), (44_800..140_000, 1)]
        );
        // A pause shorter than twice the margin is cut in the middle.
        let close = [0..10_000, 12_000..20_000];
        assert_eq!(
            stretches(&close, &[0, 1], 20_000, MARGIN),
            vec![(0..11_000, 0), (11_000..20_000, 1)]
        );
        assert!(stretches(&[], &[], 100, MARGIN).is_empty());
    }

    fn segment(lang: Lang, text: &str) -> Segment {
        Segment {
            lang,
            lang_score: 1.0,
            words: text
                .split_whitespace()
                .map(|w| Word {
                    text: Spoken::new(w),
                    start: 0.0,
                    end: 0.1,
                    score: None,
                    joined: false,
                })
                .collect(),
        }
    }

    fn joined(parts: &[(Lang, &str)], dictionary: &[&str]) -> Vec<String> {
        let mut segments: Vec<Segment> = parts.iter().map(|(l, t)| segment(*l, t)).collect();
        let dictionary: Vec<String> = dictionary.iter().map(|w| w.to_string()).collect();
        join(&mut segments, &dictionary);
        segments
            .iter()
            .map(|s| {
                let words: Vec<&str> = s.words.iter().map(|w| w.text.reveal()).collect();
                words.join(" ")
            })
            .collect()
    }

    #[test]
    fn the_users_own_spelling() {
        let dictionary = ["Slack".to_string(), "Jean-Pierre O'Brien".to_string()];
        let spelled = |word| as_listed(word, &dictionary);
        assert_eq!(spelled("slack,").as_deref(), Some("Slack,"));
        assert_eq!(spelled("(slack's)").as_deref(), Some("(Slack's)"));
        assert_eq!(spelled("slackలో").as_deref(), Some("Slackలో"));
        assert_eq!(spelled("jean-pierre").as_deref(), Some("Jean-Pierre"));
        assert_eq!(spelled("o'brien.").as_deref(), Some("O'Brien."));
        assert_eq!(spelled("slacker"), None);
        assert_eq!(as_listed("Git", &["git".to_string()]), None);
        assert_eq!(spelled("కేర్"), None);
    }

    #[test]
    fn capitals_and_dots_at_the_joints() {
        let (en, te, hi) = (Lang::ENGLISH, Lang::TELUGU, Lang::HINDI);
        // English going on after "...": dots gone, capital gone.
        assert_eq!(
            joined(&[(en, "Please send..."), (en, "The report.")], &[]),
            ["Please send", "the report."]
        );
        // After a full stop the capital stays; Telugu has none to lose.
        assert_eq!(
            joined(&[(te, "రేపు మాట్లాడదాం."), (en, "Send it today.")], &[]),
            ["రేపు మాట్లాడదాం.", "Send it today."]
        );
        // Hindi that goes on into English, "I" and a listed name.
        assert_eq!(
            joined(
                &[(hi, "कल"), (en, "I will"), (en, "Priya said")],
                &["Priya"]
            ),
            ["कल", "I will", "Priya said"]
        );
        assert_eq!(
            joined(&[(hi, "कल सुबह"), (en, "Meeting है")], &[]),
            ["कल सुबह", "meeting है"]
        );
        // The dots at the very end are the text rules' business.
        assert_eq!(joined(&[(en, "and then...")], &[]), ["and then..."]);
        // Dots after a question mark: the question had ended.
        assert_eq!(
            joined(&[(en, "Really?..."), (en, "Yes it is.")], &[]),
            ["Really?", "Yes it is."]
        );
        // A name keeps its capital at a joint; an ordinary word with an apostrophe does not.
        assert_eq!(
            joined(&[(en, "I met"), (en, "James on Monday")], &[]),
            ["I met", "James on Monday"]
        );
        assert_eq!(
            joined(&[(hi, "कल मैं"), (en, "London जाऊँगा")], &[]),
            ["कल मैं", "London जाऊँगा"]
        );
        assert_eq!(
            joined(&[(en, "I think"), (en, "It's late")], &[]),
            ["I think", "it's late"]
        );
        // A name that is also a word loses its capital at a joint unless it is listed, with a possessive too.
        assert_eq!(
            joined(&[(en, "Bring"), (en, "Mark's car")], &[]),
            ["Bring", "mark's car"]
        );
        assert_eq!(
            joined(&[(en, "Bring"), (en, "Mark's car")], &["Mark"]),
            ["Bring", "Mark's car"]
        );
        // An empty segment neither joins nor separates.
        assert_eq!(
            joined(&[(en, "we"), (te, ""), (en, "Go")], &[]),
            ["we", "", "go"]
        );
    }
}
