//! What happens to the recogniser's words before they are typed. Plain functions from text and settings to text.
//!
//! Telugu and Hindi text stays byte for byte the same, combining marks and joiners included, unless a rule names
//! it. The rules that do are the user's replacements, the "..." at the end of a dictation, and the space after it.
//! Fillers, "new line" and "new paragraph", and the undoing of a capital are for English stretches only.
//!
//! # The space between dictations
//!
//! Each dictation ends with a space, and none begins with one. Dhvani cannot read the app it types into, so it
//! cannot know whether the cursor sits right after a word. A space *before* would be wrong every time the user had
//! pressed Return, sent a message or clicked somewhere else, and would show at the start of the new line. A space
//! *after* is never in front of anything: chat apps drop it when sending, and the next dictation, however much
//! later, starts apart from this one. What it cannot do is separate a dictation from something typed by hand.

use std::cmp::Reverse;

use crate::{Lang, Replacement, Settings, Spoken, Transcript};

/// The sounds that are dropped. Only the ones nobody means as a word.
const FILLERS: [&str; 5] = ["um", "uh", "umm", "uhm", "uhh"];

/// Words that may stand between a determiner and "new": "a very new line". A list, not a rule such as "ends in
/// ly", which would take "your reply new line" for prose.
const MODIFIERS: [&str; 14] = [
    "very",
    "so",
    "quite",
    "rather",
    "really",
    "pretty",
    "fairly",
    "brand",
    "whole",
    "completely",
    "totally",
    "entirely",
    "relatively",
    "extremely",
];

/// Before "new line", these make it ordinary words: "a new line of products".
const DETERMINERS: [&str; 22] = [
    "a", "an", "the", "this", "that", "these", "those", "our", "their", "my", "your", "his", "her",
    "its", "one", "some", "any", "each", "every", "another", "brand", "whole",
];

/// Words that are capitals only because a recording starts there. No name is in this list, and neither are "I",
/// "May" or "Will".
const GOING_ON: [&str; 75] = [
    "a", "about", "after", "all", "also", "an", "and", "are", "as", "at", "be", "because", "been",
    "before", "being", "but", "by", "can", "could", "did", "do", "does", "even", "for", "from",
    "had", "has", "have", "he", "her", "here", "his", "how", "if", "in", "is", "it", "its", "just",
    "might", "must", "my", "not", "of", "on", "only", "or", "our", "she", "should", "so", "some",
    "that", "the", "their", "then", "there", "these", "they", "this", "those", "to", "until",
    "was", "we", "were", "what", "when", "where", "which", "while", "who", "why", "with", "would",
];

/// Not `Debug`: the words are the user's.
#[derive(Clone)]
struct Word {
    text: String,
    english: bool,
    joined: bool,
}

enum Token {
    Word(Word),
    /// This many line breaks, asked for by name.
    Break(usize),
}

/// The words of one dictation as they are typed, before anything that depends on the dictation before it. Empty
/// when nothing worth typing is left.
pub fn clean(transcript: &Transcript, settings: &Settings) -> Spoken {
    let mut words: Vec<Word> = transcript
        .segments
        .iter()
        .flat_map(|segment| {
            let english = is_english(segment.lang);
            segment.words.iter().map(move |word| Word {
                text: word.text.reveal().to_owned(),
                english,
                joined: word.joined,
            })
        })
        .filter(|word| !word.text.is_empty())
        .collect();
    if settings.remove_fillers {
        words = drop_fillers(&words);
    }
    let mut text = join(commands(words));
    strip_ellipsis(&mut text);
    if !text.chars().any(|c| c.is_alphanumeric() || c == '\n') {
        return Spoken::default();
    }
    Spoken::new(replace(&text, &settings.replacements))
}

pub fn is_english(lang: Lang) -> bool {
    base(lang) == "en"
}

fn base(lang: Lang) -> String {
    let code = lang.code();
    code.split(['-', '_']).next().unwrap_or(code).to_owned()
}

/// A dictation that goes on from the one before: "Then we" becomes "then we". Only words that are never names.
pub fn lower_first(text: Spoken) -> Spoken {
    let shown = text.reveal();
    let word: String = shown
        .chars()
        .take_while(|c| c.is_alphabetic() || is_apostrophe(*c))
        .collect();
    let mut letters = word.chars();
    let capitalised =
        letters.next().is_some_and(char::is_uppercase) && letters.all(|c| !c.is_uppercase());
    // "It's" goes by "it".
    let stem = word
        .split(is_apostrophe)
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if !capitalised || !GOING_ON.contains(&stem.as_str()) {
        return text;
    }
    let mut rest = shown.chars();
    match rest.next() {
        Some(first) => Spoken::new(first.to_lowercase().chain(rest).collect::<String>()),
        None => text,
    }
}

/// Whether the text stops in the middle of a sentence.
pub fn ends_open(text: &Spoken) -> bool {
    let shown = text.reveal().trim_end_matches(' ');
    if shown.is_empty() || shown.ends_with('\n') {
        return false;
    }
    let shown = shown.trim_end_matches(['"', '\'', '”', '’', ')', ']']);
    !shown.ends_with(['.', '?', '!', '।', '॥', '。', '？', '！', ':'])
}

/// `text` with the space that keeps the next dictation apart from it. See the module's comment.
pub fn spaced(text: Spoken, last: Lang) -> Spoken {
    // These write their sentences without spaces between them.
    let unspaced = ["zh", "ja", "yue", "th", "lo", "km", "my"].contains(&base(last).as_str());
    if text.is_empty() || unspaced || text.reveal().ends_with(char::is_whitespace) {
        text
    } else {
        Spoken::new(format!("{} ", text.reveal()))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fillers, "new line", joining
// ---------------------------------------------------------------------------------------------------------------

/// The word without the punctuation around it.
fn core(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

/// The mark the word ends a sentence with.
fn end_mark(word: &str) -> Option<char> {
    word.trim_end_matches(['"', '”', '’', ')', ']'])
        .chars()
        .next_back()
        .filter(|c| matches!(c, '.' | '?' | '!'))
}

fn starts_upper(word: &str) -> bool {
    word.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_uppercase)
}

fn capitalize(word: &str) -> String {
    match word.find(char::is_alphabetic) {
        Some(at) => {
            let mut rest = word[at..].chars();
            let upper = rest.next().into_iter().flat_map(char::to_uppercase);
            word[..at].chars().chain(upper).chain(rest).collect()
        }
        None => word.to_owned(),
    }
}

/// Drops "um" and "uh" from English. The end of a sentence and its capital move to the neighbours.
fn drop_fillers(words: &[Word]) -> Vec<Word> {
    let mut kept: Vec<Word> = Vec::with_capacity(words.len());
    let mut capital = false;
    for (at, word) in words.iter().enumerate() {
        // Something written onto it, such as a Telugu ending, keeps it.
        let carries = words.get(at + 1).is_some_and(|next| next.joined);
        let filler = word.english
            && !word.joined
            && !carries
            // "UM" in capitals is a name.
            && !core(&word.text).chars().skip(1).any(char::is_uppercase)
            && FILLERS.contains(&core(&word.text).to_lowercase().as_str());
        if filler {
            // A capital that only says "a sentence starts here" moves on to the next word.
            let starts_sentence = kept
                .last()
                .is_none_or(|before| end_mark(&before.text).is_some());
            capital |= starts_sentence && starts_upper(&word.text);
            if let Some(mark) = end_mark(&word.text)
                && let Some(before) = kept.last_mut()
                && before.english
                && end_mark(&before.text).is_none()
            {
                let stem = before.text.trim_end_matches([',', ';', ':', '-']).len();
                before.text.truncate(stem);
                before.text.push(mark);
            }
            continue;
        }
        let mut word = word.clone();
        if capital && word.english {
            word.text = capitalize(&word.text);
        }
        capital = false;
        kept.push(word);
    }
    kept
}

/// The number of line breaks if "new line" or "new paragraph" starts at `at`, said as a command.
fn command_at(words: &[Word], at: usize) -> Option<usize> {
    let new = words.get(at)?;
    let what = words.get(at + 1)?;
    let after = words.get(at + 2);
    if !(new.english && what.english)
        || new.joined
        || what.joined
        || after.is_some_and(|word| word.joined)
        || !new.text.eq_ignore_ascii_case("new")
    {
        return None;
    }
    let breaks = match core(&what.text).to_ascii_lowercase().as_str() {
        "line" => 1,
        "paragraph" => 2,
        _ => return None,
    };
    let marked = |word: &Word| word.text.ends_with(|c: char| c.is_ascii_punctuation());
    // Prose: "a new line", "a very new line", "new line of phones", and the name "New Line" inside a sentence.
    let determined = words[..at]
        .iter()
        .rev()
        .take_while(|before| !marked(before))
        .map(|before| core(&before.text).to_lowercase())
        .find(|before| !MODIFIERS.contains(&before.as_str()))
        .is_some_and(|before| DETERMINERS.contains(&before.as_str()));
    let continued =
        !marked(what) && after.is_some_and(|word| core(&word.text).eq_ignore_ascii_case("of"));
    let name = starts_upper(&new.text)
        && starts_upper(&what.text)
        && words[..at].last().is_some_and(|before| !marked(before));
    (!determined && !continued && !name).then_some(breaks)
}

fn commands(words: Vec<Word>) -> Vec<Token> {
    let mut tokens = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        if let Some(breaks) = command_at(&words, at) {
            tokens.push(Token::Break(breaks));
            at += 2;
        } else {
            tokens.push(Token::Word(words[at].clone()));
            at += 1;
        }
    }
    tokens
}

/// One space before every word except the first, the joined ones, and those that start a line.
fn join(tokens: Vec<Token>) -> String {
    let mut text = String::new();
    let mut capital = false;
    for token in tokens {
        match token {
            Token::Break(breaks) => {
                text.truncate(text.trim_end_matches(' ').len());
                // A new paragraph starts a sentence; a new line does only after one has ended.
                capital |= breaks > 1
                    || text.is_empty()
                    || end_mark(&text).is_some()
                    || text.ends_with('\n') && capital;
                text.extend(std::iter::repeat_n('\n', breaks));
            }
            Token::Word(word) => {
                if !text.is_empty() && !text.ends_with('\n') && !word.joined {
                    text.push(' ');
                }
                if capital && word.english {
                    text.push_str(&capitalize(&word.text));
                } else {
                    text.push_str(&word.text);
                }
                capital = false;
            }
        }
    }
    text
}

/// TinyASR's English pack may end a dictation that stops mid-sentence with "...". Takes that off.
fn strip_ellipsis(text: &mut String) {
    let end = text.trim_end_matches(' ').len();
    let stem = text[..end].trim_end_matches(['.', '…']).len();
    let dots = &text[stem..end];
    // Three bytes are three full stops, or one "…".
    if dots.len() >= 3 {
        text.truncate(text[..stem].trim_end_matches(' ').len());
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The user's replacements
// ---------------------------------------------------------------------------------------------------------------

/// Writes the user's words their way: whole words only, in any script, without case, the longest first.
pub fn replace(text: &str, replacements: &[Replacement]) -> String {
    let mut rules: Vec<(Vec<char>, &str)> = replacements
        .iter()
        .map(|rule| {
            let from: Vec<&str> = rule.from.split_whitespace().collect();
            (from.join(" ").chars().collect(), rule.to.as_str())
        })
        .filter(|(from, _): &(Vec<char>, _)| !from.is_empty())
        .collect();
    if rules.is_empty() {
        return text.to_owned();
    }
    rules.sort_by_key(|(from, _)| Reverse(from.len()));

    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let found = if boundary(&chars, at) {
            rules.iter().find_map(|(from, to)| {
                matches_at(&chars, at, from)
                    .filter(|&end| boundary(&chars, end))
                    .map(|end| (end, *to))
            })
        } else {
            None
        };
        if let Some((end, to)) = found {
            // At the start of a sentence, a capital stays one.
            let starts_sentence = out
                .trim_end_matches(' ')
                .chars()
                .next_back()
                .is_none_or(|c| matches!(c, '.' | '?' | '!' | '।' | '\n'));
            if chars[at].is_uppercase() && starts_sentence && to.starts_with(char::is_lowercase) {
                out.push_str(&capitalize(to));
            } else {
                out.push_str(to);
            }
            at = end;
        } else {
            out.push(chars[at]);
            at += 1;
        }
    }
    out
}

/// Where `from` ends if it is written at `at`, without case. A space stands for one or more.
fn matches_at(chars: &[char], at: usize, from: &[char]) -> Option<usize> {
    let mut end = at;
    for &wanted in from {
        if wanted == ' ' {
            let spaces = chars[end..].iter().take_while(|&&c| c == ' ').count();
            if spaces == 0 {
                return None;
            }
            end += spaces;
        } else {
            let &have = chars.get(end)?;
            if !have.to_lowercase().eq(wanted.to_lowercase()) {
                return None;
            }
            end += 1;
        }
    }
    Some(end)
}

/// Whether a word may start or end before the character at `at`.
fn boundary(chars: &[char], at: usize) -> bool {
    at == 0 || at >= chars.len() || !(in_word(chars, at - 1) && in_word(chars, at))
}

fn in_word(chars: &[char], at: usize) -> bool {
    let letter = |at: usize| {
        chars
            .get(at)
            .is_some_and(|&c| c.is_alphanumeric() || is_mark(c) || is_joiner(c))
    };
    // The apostrophe of "can't" is inside the word.
    letter(at) || is_apostrophe(chars[at]) && at > 0 && letter(at - 1) && letter(at + 1)
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '’'
}

/// Zero-width joiner and non-joiner, which Indic scripts use inside words.
fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// A sign that sits on a letter. The standard library does not say, and the virama of Indian scripts is not
/// "alphabetic". The Indian blocks count whole, without the danda marks and the abbreviation sign.
fn is_mark(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0489}' | '\u{0591}'..='\u{05C7}'
        | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{06D6}'..='\u{06ED}'
        | '\u{0900}'..='\u{0963}' | '\u{0966}'..='\u{096F}' | '\u{0971}'..='\u{0DFF}'
        | '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}'
        | '\u{0EB1}' | '\u{0EB4}'..='\u{0EBC}' | '\u{0EC8}'..='\u{0ECD}' | '\u{0F71}'..='\u{0F84}'
        | '\u{102B}'..='\u{103E}' | '\u{17B4}'..='\u{17D3}' | '\u{1AB0}'..='\u{1AFF}'
        | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE00}'..='\u{FE0F}'
        | '\u{FE20}'..='\u{FE2F}')
}
