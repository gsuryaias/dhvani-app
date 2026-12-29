//! English words a Telugu or Hindi pack wrote in its own letters, put back into English letters, only where
//! the English pack heard that very word at the same moment. Plain functions on words with times: no engine
//! here. What the rule gains and costs is in `plan/status/S5.md`.
//!
//! A word changes when all of these hold:
//! 1. it is written only in the letters of the language and is not one the language itself uses (the common
//!    function words below, and the lists in `vocabulary-*.txt`);
//! 2. the English pack wrote, at the same time, a word that sounds like it, or two words that do together
//!    ("book mark");
//! 3. the English word is an everyday one (`english-common.txt`), or one from the old dictionary
//!    (`english-words.bloom`) whose sound has at least [`MIN_CONSONANTS`] consonants, because short rare words
//!    collide too easily. A word of neither list is most likely the English pack spelling out what it heard.
//!    Telugu does not take a word the dictionary only writes with a capital: names such as Wendy (వెండి, "silver")
//!    collide with its words.
//!
//! A Telugu ending stays in Telugu letters (`toolsతో`); a Hindi plural ending becomes an English "s".

use std::collections::HashSet;
use std::sync::LazyLock;

use dhvani_core::{Lang, Spoken, Word};

use super::sound;

/// Fewest consonant sounds a word needs before a word outside the everyday list may replace it.
pub const MIN_CONSONANTS: usize = 3;

/// How far apart (s) the two packs may place the same word; their word times are rough.
const SLACK: f32 = 0.16;

/// Endings a Telugu speaker sticks to an English word, longest first.
const TELUGU_ENDINGS: &[&str] = &[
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

/// Hindi plural endings on an English word: "बसें" is "buses".
const HINDI_PLURALS: &[&str] = &["ें", "ों"];

/// Function words that are never English words, written for this project.
const HINDI_COMMON: &str = "है हैं था थे थी हो होता होती होते हुआ हुए हुई में का की के को से पर और या यह वह ये वे इस उस इन उन \
एक दो तीन भी ही तो न नहीं कि जो जब तब अगर मगर लेकिन क्योंकि बहुत कुछ सब साथ बाद पहले लिए कर करना करते करती किया \
किए गया गई गए जाता जाती जाते जा रहा रही रहे सकता सकती सकते दिया दी दे देता लिया लोग लोगों अब तक वाले वाली वाला \
तरह समय काम बात रूप दिन साल आप हम मैं मेरा हमारा आपका उनका इसका उसका अपने अपनी अपना आज कल क्या कैसे क्यों कहाँ \
कौन कोई किसी सभी फिर यहाँ वहाँ उन्हें इन्हें हमें मुझे तुम आपको उसे इसे जैसे ऐसा ऐसे वैसे रहना होना देना लेना \
करें करे करेगा होगा होगी होंगे दिए लिए जाए जाएगा पास बीच अंदर बाहर ऊपर नीचे आगे पीछे द्वारा ओर अलग नया नई बड़ा \
बड़ी बड़े छोटा अधिक कम ज्यादा ज़्यादा सारे पूरी पूरा";

const TELUGU_COMMON: &str = "ఈ ఆ ఏ ఒక రెండు మూడు మరియు కానీ లేదా అని అనే అయితే ఇది అది ఇవి అవి ఇంకా కూడా చాలా వరకు గల లో \
నుంచి నుండి కోసం వల్ల గురించి ద్వారా తో మీద పైన క్రింద ముందు తర్వాత అప్పుడు ఇప్పుడు ఎప్పుడు ఎక్కడ అక్కడ ఇక్కడ \
ఎలా ఎందుకు ఎవరు ఏమి ఉంది ఉన్నాయి ఉన్నారు ఉన్న ఉంటుంది ఉంటాయి ఉండే అవుతుంది చేయడం చేస్తుంది చేస్తారు చేశారు \
చేయగలదు చేయబడ్డాయి చెప్పారు అన్నారు పేర్కొంది తెలిపింది మేము మనం నేను మీరు అతను ఆమె వారు వారి తమ దాని దీని \
దీనిని వాటిని మన నా మీ మాకు నాకు మీకు వారికి దానికి కొన్ని అన్ని ఏదైనా మంది రోజు సమయం దేశం ప్రభుత్వం ప్రపంచం";

const COMMON_ENGLISH: &str = include_str!("english-common.txt");
/// Bloom filters of /usr/share/dict/words (Webster 1934, copyright lapsed): the words it writes in small letters, and
/// those it writes with a capital. See `tests/mixed/make-vocabulary.py`.
const DICTIONARY: &[u8] = include_bytes!("english-words.bloom");
const NAMES: &[u8] = include_bytes!("english-names.bloom");
const DICTIONARY_HASHES: u64 = 11;
const HINDI_VOCABULARY: &str = include_str!("vocabulary-hi.txt");
const TELUGU_VOCABULARY: &str = include_str!("vocabulary-te.txt");

/// What a language keeps in its own letters.
struct Script {
    letters: std::ops::RangeInclusive<char>,
    endings: &'static [&'static str],
    own: HashSet<String>,
}

fn script(letters: (char, char), endings: &'static [&'static str], lists: [&str; 2]) -> Script {
    let own = lists
        .iter()
        .flat_map(|list| list.lines())
        .filter(|line| !line.starts_with('#'))
        .flat_map(str::split_whitespace)
        .map(folded)
        .collect();
    Script {
        letters: letters.0..=letters.1,
        endings,
        own,
    }
}

static TELUGU: LazyLock<Script> = LazyLock::new(|| {
    script(
        ('\u{0C00}', '\u{0C7F}'),
        TELUGU_ENDINGS,
        [TELUGU_COMMON, TELUGU_VOCABULARY],
    )
});
static HINDI: LazyLock<Script> = LazyLock::new(|| {
    script(
        ('\u{0900}', '\u{097F}'),
        HINDI_PLURALS,
        [HINDI_COMMON, HINDI_VOCABULARY],
    )
});

static EVERYDAY: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    COMMON_ENGLISH
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect()
});

/// Whether the filter holds the word itself. About 1 in 2,000 words that it does not hold pass too.
fn listed(filter: &[u8], word: &str) -> bool {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in word.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let (low, high) = (hash & 0xffff_ffff, (hash >> 32) | 1);
    let bits = filter.len() as u64 * 8;
    (0..DICTIONARY_HASHES).all(|i| {
        let at = (low + i * high) % bits;
        filter[(at / 8) as usize] & (1 << (at % 8)) != 0
    })
}

/// Whether an English word, in small letters, is an ordinary one, so that a capital on it is only there because a
/// sentence or a stretch of speech began. A name the dictionary only knows with a capital and a word it does not know
/// are not. It lists few inflected forms, so their stems count; so does what stands before an apostrophe ("it's").
pub(super) fn ordinary(word: &str) -> bool {
    let word = word.split(['\'', '’']).next().unwrap_or(word);
    let stem = |ending: &str| word.strip_suffix(ending).filter(|stem| stem.len() > 1);
    let listed = |w: &str| listed(DICTIONARY, w);
    // "James" is not the plural of "jam".
    if !listed(word) && self::listed(NAMES, word) {
        return false;
    }
    word == "a"
        || in_dictionary(word, false)
        || ["ed", "ing"]
            .into_iter()
            .filter_map(stem)
            .any(|stem| listed(stem) || listed(&format!("{stem}e")))
}

/// Whether the old dictionary knows the word, or the word it is the plural of; it lists no plurals.
fn in_dictionary(word: &str, names: bool) -> bool {
    let listed = |w: &str| listed(DICTIONARY, w) || names && listed(NAMES, w);
    let singular = |ending: &str| word.strip_suffix(ending).filter(|stem| stem.len() > 1);
    word.len() > 1
        && (listed(word)
            || singular("s").is_some_and(listed)
            || singular("es").is_some_and(listed)
            || singular("ies").is_some_and(|stem| listed(&format!("{stem}y"))))
}

/// A word as the lists know it: no zero-width joiners, and no dot below (Hindi writes it both ways).
fn folded(word: &str) -> String {
    word.chars()
        .filter(|&c| !matches!(c, '\u{200C}' | '\u{200D}' | '\u{093C}'))
        .collect()
}

fn is_letter(c: char) -> bool {
    // Vowel signs and the virama of both scripts are marks, which `is_alphanumeric` partly leaves out.
    c.is_alphanumeric()
        || ('\u{0900}'..='\u{097F}').contains(&c) && !matches!(c, '\u{0964}' | '\u{0965}')
        || ('\u{0C00}'..='\u{0C7F}').contains(&c)
}

/// (marks before, the word, marks after). None when there is no word in it.
fn parts(text: &str) -> Option<(&str, &str, &str)> {
    let start = text.find(is_letter)?;
    let last = text.rfind(is_letter)?;
    let end = last + text[last..].chars().next().map_or(0, char::len_utf8);
    Some((&text[..start], &text[start..end], &text[end..]))
}

fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', ')', '”', '’'])
        .ends_with(['.', '?', '!', '।'])
}

/// A word the English pack wrote.
struct Heard {
    text: String,
    /// It has a capital that no sentence beginning asked for.
    capital_inside: bool,
    start: f32,
    end: f32,
}

/// The English pack's words, without their marks.
fn heard(english: &[Word]) -> Vec<Heard> {
    let mut out = Vec::new();
    let mut starts = true;
    for word in english {
        let text = word.text.reveal();
        if let Some((_, core, _)) = parts(text)
            && core.len() > 1
            && core.bytes().all(|b| b.is_ascii_alphabetic())
        {
            out.push(Heard {
                text: core.to_string(),
                capital_inside: !starts && core.starts_with(|c: char| c.is_ascii_uppercase()),
                start: word.start,
                end: word.end,
            });
        }
        starts = ends_sentence(text);
    }
    out
}

/// The English pack gives many ordinary words a capital in the middle of a Telugu or Hindi sentence
/// ("Processకు"), and a capital to every sentence it thinks it hears. An ordinary word is written small. A name, a
/// word the dictionary does not know and an abbreviation keep what the pack wrote; so does a word that is both
/// ("Turkey") where the pack gave it a capital inside a sentence.
fn plain_case(said: &str, capital_inside: bool) -> String {
    let small = said.to_ascii_lowercase();
    let shouted = said.len() > 1 && said.bytes().all(|b| b.is_ascii_uppercase());
    if !shouted && ordinary(&small) && !(capital_inside && listed(NAMES, &small)) {
        small
    } else {
        said.to_string()
    }
}

/// The plural of an English word, for a Hindi plural ending on it.
fn plural(word: &str) -> String {
    let hisses = ["s", "x", "z", "ch", "sh"]
        .iter()
        .any(|end| word.ends_with(end));
    format!("{word}{}", if hisses { "es" } else { "s" })
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A new text for one word, by its place in the list it came from.
#[derive(Clone, PartialEq, Eq)]
pub struct Change {
    pub index: usize,
    pub text: Spoken,
}

/// The words of `native` (the Telugu or Hindi pack's output) to write in English letters, given what the
/// English pack wrote for the same audio. Both lists are timed from the start of that audio. Nothing for a
/// language this rule does not know.
pub fn english_inside(native: &[Word], english: &[Word], lang: Lang) -> Vec<Change> {
    let names = lang != Lang::TELUGU;
    changes(native, english, lang, |word, consonants| {
        EVERYDAY.contains(word) || consonants >= MIN_CONSONANTS && in_dictionary(word, names)
    })
}

/// [`english_inside`] with its last condition open, for measuring others: `takes` says whether something the
/// English pack wrote may replace a native word whose sound has so many consonants.
pub fn changes(
    native: &[Word],
    english: &[Word],
    lang: Lang,
    takes: impl Fn(&str, usize) -> bool,
) -> Vec<Change> {
    let script: &Script = if lang == Lang::TELUGU {
        &TELUGU
    } else if lang == Lang::HINDI {
        &HINDI
    } else {
        return Vec::new();
    };
    let english = heard(english);
    let mut changes = Vec::new();
    let mut starts = true;
    for (index, word) in native.iter().enumerate() {
        let text = word.text.reveal();
        let first = starts;
        starts = ends_sentence(text);
        let Some((lead, core, tail)) = parts(text) else {
            continue;
        };
        let core = folded_joiners(core);
        if !core.chars().all(|c| script.letters.contains(&c)) || script.own.contains(&folded(&core))
        {
            continue;
        }
        let near: Vec<&Heard> = english
            .iter()
            .filter(|h| h.end >= word.start - SLACK && h.start <= word.end + SLACK)
            .collect();
        if near.is_empty() {
            continue;
        }
        let Some(found) = best(script, &core, &near, &takes) else {
            continue;
        };
        let said = plain_case(&found.said, found.capital_inside);
        let ending = found.ending;
        let mut new = if lang == Lang::HINDI && !ending.is_empty() {
            plural(&said)
        } else {
            format!("{said}{ending}")
        };
        if first {
            new = capitalised(&new);
        }
        changes.push(Change {
            index,
            text: Spoken::new(format!("{lead}{new}{tail}")),
        });
    }
    changes
}

/// Writes the changes into the words.
pub fn apply(words: &mut [Word], changes: Vec<Change>) {
    for change in changes {
        if let Some(word) = words.get_mut(change.index) {
            word.text = change.text;
        }
    }
}

fn folded_joiners(word: &str) -> String {
    word.chars()
        .filter(|&c| !matches!(c, '\u{200C}' | '\u{200D}'))
        .collect()
}

/// The English for a native word.
struct Found {
    said: String,
    capital_inside: bool,
    /// The native ending that was cut off before matching; empty when the whole word matched.
    ending: &'static str,
}

/// The English word that sounds most like `core`, or like `core` without an ending, and that ending.
fn best(
    script: &Script,
    core: &str,
    near: &[&Heard],
    takes: &impl Fn(&str, usize) -> bool,
) -> Option<Found> {
    // Each word, and each two that stand next to each other, run together.
    let singles = near.iter().map(|h| (h.text.clone(), h.capital_inside));
    let pairs = near.windows(2).map(|two| {
        let both = format!("{}{}", two[0].text, two[1].text.to_ascii_lowercase());
        (both, two[0].capital_inside)
    });
    let candidates: Vec<(String, bool)> = singles.chain(pairs).collect();
    let stems = std::iter::once((core, "")).chain(script.endings.iter().filter_map(|&ending| {
        core.strip_suffix(ending)
            .filter(|stem| !stem.is_empty() && !script.own.contains(&folded(stem)))
            .map(|stem| (stem, ending))
    }));
    let mut best: Option<(f32, Found)> = None;
    for (stem, ending) in stems {
        for native in sound::native(stem) {
            let consonants = native.consonants();
            let may = |text: &str| takes(&text.to_ascii_lowercase(), consonants);
            for (candidate, capital_inside) in &candidates {
                if !may(candidate) {
                    continue;
                }
                for english in sound::english(&candidate.to_ascii_lowercase()) {
                    if !sound::matches(&native, &english) {
                        continue;
                    }
                    let score = sound::vowel_score(&native, &english);
                    // The first of equals wins: the whole word before a cut one, one word before two.
                    if best.as_ref().is_none_or(|(held, _)| score > *held) {
                        let found = Found {
                            said: candidate.clone(),
                            capital_inside: *capital_inside,
                            ending,
                        };
                        best = Some((score, found));
                    }
                }
            }
        }
    }
    best.map(|(_, found)| found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words one after another, half a second each.
    fn words(text: &str) -> Vec<Word> {
        text.split_whitespace()
            .enumerate()
            .map(|(i, w)| Word {
                text: Spoken::new(w),
                start: i as f32 * 0.5,
                end: i as f32 * 0.5 + 0.4,
                score: None,
                joined: false,
            })
            .collect()
    }

    fn mixed(native: &str, english: &str, lang: Lang) -> String {
        let mut out = words(native);
        let changes = english_inside(&out, &words(english), lang);
        apply(&mut out, changes);
        let text: Vec<&str> = out.iter().map(|w| w.text.reveal()).collect();
        text.join(" ")
    }

    #[test]
    fn telugu_table() {
        for (native, english, wanted) in [
            // The English pack heard "report" and "send" in the same places. "send" has three consonants.
            (
                "ఈ రిపోర్ట్ రేపు సెండ్ చేస్తాను.",
                "Ee report repu send chestanu",
                "ఈ report రేపు send చేస్తాను.",
            ),
            // The ending stays in Telugu letters, the zero-width joiner goes.
            (
                "కొత్త సాఫ్ట్\u{200C}వేర్\u{200C}తో",
                "kotha software to",
                "కొత్త softwareతో",
            ),
            // Nothing heard in English: nothing changes, however English it sounds.
            ("ఈ రిపోర్ట్", "ee repu", "ఈ రిపోర్ట్"),
            // Two consonants are too few for a rare word: "hami" is what the English pack made of the Telugu.
            ("హామీ ఇచ్చారు", "hami icharu", "హామీ ఇచ్చారు"),
            // And short words that only share their consonants are told apart by their vowels (బాల is "a girl").
            ("బాల", "bill", "బాల"),
        ] {
            assert_eq!(mixed(native, english, Lang::TELUGU), wanted, "{native}");
        }
    }

    #[test]
    fn hindi_table() {
        for (native, english, wanted) in [
            (
                "यह रिपोर्ट कल भेजना।",
                "Ye report kal bhejna.",
                "यह report कल भेजना।",
            ),
            // A plural ending becomes an English "s".
            ("दो रिपोर्टें", "do report", "दो reports"),
            // First in the dictation: a capital. Elsewhere none, though the English pack began there.
            ("प्रिंटर खराब है", "Printer kharab hai", "Printer खराब है"),
            ("मेरा प्रिंटर", "Printer", "मेरा printer"),
            // Two English words for one native word.
            ("यह बुकमार्क", "ye book mark", "यह bookmark"),
            // A word of the language stays, even a name the English pack writes.
            ("अमेरिका में", "America mein", "अमेरिका में"),
            // The same time matters: "report" was said much later.
            (
                "रिपोर्ट एक दो तीन चार पाँच",
                "a b c d e report",
                "रिपोर्ट एक दो तीन चार पाँच",
            ),
        ] {
            assert_eq!(mixed(native, english, Lang::HINDI), wanted, "{native}");
        }
    }

    #[test]
    fn english_and_other_languages_are_left_alone() {
        assert_eq!(
            mixed("send the report", "send the report", Lang::ENGLISH),
            "send the report"
        );
        // Latin words the native pack already wrote are not touched.
        assert_eq!(mixed("ఈ Report", "ee report", Lang::TELUGU), "ఈ Report");
    }

    #[test]
    fn a_name_keeps_its_capital_and_an_ordinary_word_loses_it() {
        // "Wendy" is in the dictionary only with a capital, "chemical" only without.
        assert_eq!(
            mixed("वह वेंडी गया", "vah Wendy gaya", Lang::HINDI),
            "वह Wendy गया"
        );
        assert_eq!(
            mixed("यह केमिकल है", "ye Chemical hai", Lang::HINDI),
            "यह chemical है"
        );
    }

    #[test]
    fn telugu_leaves_names_alone_and_hindi_takes_them() {
        // వెండి is "silver"; the dictionary writes "Wendy" only with a capital.
        assert_eq!(mixed("వెండి ఉంది", "Wendy undi", Lang::TELUGU), "వెండి ఉంది");
        assert_eq!(mixed("वेंडी आई", "Wendy aayi", Lang::HINDI), "Wendy आई");
    }

    #[test]
    fn a_name_keeps_its_capital_where_the_pack_began_a_sentence_with_it() {
        assert_eq!(
            mixed("वह जेम्स है", "vah. James hai", Lang::HINDI),
            "वह James है"
        );
    }

    #[test]
    fn capitals() {
        // An ordinary word loses the pack's capital, a name and an abbreviation keep theirs.
        assert_eq!(plain_case("Chemical", true), "chemical");
        assert_eq!(plain_case("Started", false), "started");
        assert_eq!(plain_case("James", false), "James");
        assert_eq!(plain_case("Africa", false), "Africa");
        assert_eq!(plain_case("NASA", false), "NASA");
        // A word that is both keeps a capital the pack chose inside a sentence.
        assert_eq!(plain_case("Turkey", true), "Turkey");
        assert_eq!(plain_case("Turkey", false), "turkey");
    }

    #[test]
    fn plurals() {
        for (one, many) in [
            ("report", "reports"),
            ("branch", "branches"),
            ("box", "boxes"),
            ("bus", "buses"),
        ] {
            assert_eq!(plural(one), many);
        }
    }

    #[test]
    fn the_lists_are_there_and_small() {
        assert!(TELUGU.own.len() > 800 && HINDI.own.len() > 700 && EVERYDAY.len() > 800);
        assert!(TELUGU_VOCABULARY.len() + HINDI_VOCABULARY.len() < 40_000);
        assert!(DICTIONARY.len() + NAMES.len() < 500_000);
        assert!(!ordinary("james") && !ordinary("microsoft") && ordinary("it's") && ordinary("a"));
    }

    #[test]
    fn the_dictionary_knows_words_and_their_plurals() {
        // Webster lacks some everyday words ("box") and most names.
        for word in [
            "report",
            "reports",
            "printer",
            "books",
            "companies",
            "microsoft",
        ] {
            assert_eq!(in_dictionary(word, false), word != "microsoft", "{word}");
        }
        // It writes this one only with a capital.
        assert!(in_dictionary("wendy", true) && !in_dictionary("wendy", false));
        // What an English pack writes when it spells out Telugu or Hindi.
        for word in ["chestanu", "bhejna", "kharab", "repu"] {
            assert!(!in_dictionary(word, true), "{word}");
        }
    }
}
