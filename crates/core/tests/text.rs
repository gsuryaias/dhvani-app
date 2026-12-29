//! The text rules, as tables, in Latin, Telugu and Devanagari script.

use dhvani_core::fakes::transcript;
use dhvani_core::text::{clean, ends_open, lower_first, replace, spaced};
use dhvani_core::*;

const EN: Lang = Lang::ENGLISH;
const TE: Lang = Lang::TELUGU;
const HI: Lang = Lang::HINDI;

fn cleaned(lang: Lang, words: &str) -> String {
    clean(&transcript(lang, words), &Settings::default())
        .reveal()
        .to_owned()
}

/// Several stretches. A word that starts with "+" is written onto the one before it.
fn stretches(parts: &[(Lang, &str)]) -> Transcript {
    let segments = parts
        .iter()
        .map(|&(lang, text)| Segment {
            lang,
            lang_score: 1.0,
            words: text
                .split(' ')
                .map(|word| Word {
                    text: Spoken::new(word.strip_prefix('+').unwrap_or(word)),
                    start: 0.0,
                    end: 0.0,
                    score: None,
                    joined: word.starts_with('+'),
                })
                .collect(),
        })
        .collect();
    Transcript {
        segments,
        timings: Timings::default(),
    }
}

fn mixed(parts: &[(Lang, &str)]) -> String {
    clean(&stretches(parts), &Settings::default())
        .reveal()
        .to_owned()
}

#[test]
fn telugu_and_hindi_stay_byte_for_byte() {
    // Virama, vowel signs, anusvara, zero-width joiner and non-joiner, danda, and a word that looks like a filler.
    let te = [
        "రేపు ఉదయం మనం ఆఫీసులో కలుసుకొని ఈ పని గురించి మాట్లాడదాం.",
        "క్ష త్ర జ్ఞ శ్రీ ఉమ్ అహ్",
        "రా\u{200D}జు చెప్పాడు క్\u{200C}ష",
    ];
    let hi = [
        "कल सुबह हम कार्यालय में मिलकर इस काम के बारे में बात करेंगे।",
        "क्\u{200D}ष क्\u{200C}ष अं अँ अः ऽ ॐ ॥ १२३ ₹",
        "um uh new line new paragraph",
    ];
    for text in te {
        assert_eq!(cleaned(TE, text).as_bytes(), text.as_bytes());
    }
    for text in hi {
        assert_eq!(cleaned(HI, text).as_bytes(), text.as_bytes());
    }
}

#[test]
fn fillers_are_dropped_from_english() {
    for (heard, typed) in [
        ("Um, I think so.", "I think so."),
        ("um I think so", "I think so"),
        ("I think, uh, that is it.", "I think, that is it."),
        ("I think so um.", "I think so."),
        ("It works, um. And it is fast.", "It works. And it is fast."),
        ("Uh. Uhm, umm, uhh.", ""),
        ("Um. we can go.", "We can go."),
        ("So Um we can go.", "So we can go."),
        ("Yes. Um we can go.", "Yes. We can go."),
        // Words that only look like fillers.
        ("Meet me at UM tomorrow", "Meet me at UM tomorrow"),
        (
            "Umbrella under my arm, ah, hmm.",
            "Umbrella under my arm, ah, hmm.",
        ),
        ("The uh-huh and the humming", "The uh-huh and the humming"),
    ] {
        assert_eq!(cleaned(EN, heard), typed, "{heard}");
    }
    let kept = Settings {
        remove_fillers: false,
        ..Settings::default()
    };
    let text = clean(&transcript(EN, "Um, yes."), &kept);
    assert_eq!(text.reveal(), "Um, yes.");
}

#[test]
fn a_filler_is_judged_by_the_language_of_its_stretch() {
    assert_eq!(
        mixed(&[(EN, "um the meeting"), (TE, "రేపు um ఉంది"), (EN, "uh okay")]),
        "the meeting రేపు um ఉంది okay"
    );
    // Something written onto it keeps it.
    assert_eq!(mixed(&[(EN, "the um"), (TE, "+లో")]), "the umలో");
}

#[test]
fn joined_words_have_no_space() {
    assert_eq!(
        mixed(&[(EN, "I sent it to the office"), (TE, "+కి నిన్న")]),
        "I sent it to the officeకి నిన్న"
    );
}

#[test]
fn new_line_and_new_paragraph() {
    for (heard, typed) in [
        ("Dear team. New line. we met.", "Dear team.\nWe met."),
        ("First new line second", "First\nsecond"),
        ("Done. New paragraph, next item.", "Done.\n\nNext item."),
        ("the list new paragraph apples", "the list\n\nApples"),
        ("New line.", "\n"),
        ("one, new line, two", "one,\ntwo"),
        ("Yes. New line. New line. Bye.", "Yes.\n\nBye."),
        // Ordinary words.
        (
            "We need a new line of products.",
            "We need a new line of products.",
        ),
        (
            "Start the new paragraph here.",
            "Start the new paragraph here.",
        ),
        ("It is a brand new line.", "It is a brand new line."),
        ("Buy new line of code", "Buy new line of code"),
        ("The new lines are here", "The new lines are here"),
        ("I knew line one", "I knew line one"),
        (
            "I want a completely new line item.",
            "I want a completely new line item.",
        ),
        ("We need a very new line.", "We need a very new line."),
        (
            "She works at New Line Cinema.",
            "She works at New Line Cinema.",
        ),
        (
            "Tell them quickly new line thanks",
            "Tell them quickly\nthanks",
        ),
        (
            "Looking forward to your reply new line Regards",
            "Looking forward to your reply\nRegards",
        ),
        (
            "Say hello to the family new line",
            "Say hello to the family\n",
        ),
        ("It is at the assembly new line", "It is at the assembly\n"),
        (
            "We start a whole new line today.",
            "We start a whole new line today.",
        ),
    ] {
        assert_eq!(cleaned(EN, heard), typed, "{heard}");
    }
}

#[test]
fn new_line_is_english_only() {
    for (lang, text) in [(TE, "new line కొత్త లైన్"), (HI, "new paragraph नई लाइन")]
    {
        assert_eq!(cleaned(lang, text), text);
    }
}

#[test]
fn the_ellipsis_at_the_end_is_taken_off() {
    for (lang, heard, typed) in [
        (EN, "I went to the...", "I went to the"),
        (EN, "I went to the ...", "I went to the"),
        (EN, "I went to the…", "I went to the"),
        (EN, "Wait... what.", "Wait... what."),
        (EN, "Two dots..", "Two dots.."),
        (EN, "...", ""),
        (TE, "నేను వెళ్ళాను...", "నేను వెళ్ళాను"),
        (HI, "मैं गया था…", "मैं गया था"),
    ] {
        assert_eq!(cleaned(lang, heard), typed, "{heard}");
    }
}

#[test]
fn punctuation_alone_is_nothing() {
    for heard in ["", ".", "?!", "। ॥", "- -", "…"] {
        assert_eq!(cleaned(EN, heard), "", "{heard}");
    }
}

fn rules(pairs: &[(&str, &str)]) -> Vec<Replacement> {
    pairs
        .iter()
        .map(|&(from, to)| Replacement {
            from: from.into(),
            to: to.into(),
        })
        .collect()
}

#[test]
fn replacements_are_whole_words_without_case_longest_first() {
    let replacements = rules(&[
        ("cat", "dog"),
        ("see sharp", "C#"),
        ("sharp", "keen"),
        ("git hub", "GitHub"),
        ("kalam", "pen"),
        ("kalam kari", "kalamkari"),
        ("", "nothing"),
        ("   ", "nothing"),
        ("dog", "wolf"),
    ]);
    for (heard, typed) in [
        ("cat concatenate bobcat cats", "dog concatenate bobcat cats"),
        ("The CAT sat.", "The dog sat."),
        ("Cat first. Cat again", "Dog first. Dog again"),
        ("(cat) \"cat\" cat, cat's", "(dog) \"dog\" dog, cat's"),
        ("I use see  Sharp and sharp", "I use C# and keen"),
        ("push it to Git Hub", "push it to GitHub"),
        ("kalam kari and kalam", "kalamkari and pen"),
        // One pass: what was written is not replaced again.
        ("cat dog", "dog wolf"),
    ] {
        assert_eq!(replace(heard, &replacements), typed, "{heard}");
    }
}

#[test]
fn replacements_work_on_whole_words_in_telugu_and_hindi() {
    let replacements = rules(&[
        ("పని", "వర్క్"),
        ("क", "X"),
        ("ऑफ़िस", "office"),
        ("राम", "श्याम"),
    ]);
    for (heard, typed) in [
        ("ఈ పని గురించి", "ఈ వర్క్ గురించి"),
        ("పని. పనిలో పనిమనిషి", "వర్క్. పనిలో పనిమనిషి"),
        // A vowel sign or a virama belongs to the word.
        ("क का कि क् क।", "X का कि क् X।"),
        ("क्\u{200D}ष", "क्\u{200D}ष"),
        ("ऑफ़िस में ऑफ़िसर", "office में ऑफ़िसर"),
        ("राम, रामायण और परशुराम", "श्याम, रामायण और परशुराम"),
    ] {
        assert_eq!(replace(heard, &replacements), typed, "{heard}");
    }
}

#[test]
fn replacements_can_add_lines_and_can_empty_a_text() {
    let replacements = rules(&[("sign off", "Regards,\nthe team"), ("hmm", "")]);
    let settings = Settings {
        replacements,
        ..Settings::default()
    };
    let text = clean(&transcript(EN, "Thanks. sign off"), &settings);
    assert_eq!(text.reveal(), "Thanks. Regards,\nthe team");
    assert!(clean(&transcript(EN, "hmm"), &settings).is_empty());
}

#[test]
fn a_capital_is_undone_only_on_words_that_are_never_names() {
    for (from, to) in [
        ("Then we left.", "then we left."),
        ("It's late", "it's late"),
        ("And", "and"),
        ("I think so", "I think so"),
        ("I'm here", "I'm here"),
        ("Ravi came", "Ravi came"),
        ("May I go", "May I go"),
        ("Will it", "Will it"),
        ("IT department", "IT department"),
        ("iPhone", "iPhone"),
        ("రేపు ఉదయం", "రేపు ఉదయం"),
        ("कल सुबह", "कल सुबह"),
        ("\nThen", "\nThen"),
        ("", ""),
    ] {
        assert_eq!(lower_first(Spoken::new(from)).reveal(), to, "{from}");
    }
}

#[test]
fn a_sentence_is_open_without_an_end_mark() {
    for open in ["I went to the", "one,", "the list -", "అది", "मैं"] {
        assert!(ends_open(&Spoken::new(open)), "{open}");
    }
    for closed in [
        "Done.",
        "Really?",
        "No!",
        "Note:",
        "हो गया।",
        "He said \"go.\"",
        "(see above.) ",
        "line\n",
        "",
    ] {
        assert!(!ends_open(&Spoken::new(closed)), "{closed:?}");
    }
}

#[test]
fn a_space_follows_each_dictation_in_scripts_that_use_spaces() {
    for (lang, from, to) in [
        (EN, "Hello.", "Hello. "),
        (TE, "నమస్కారం", "నమస్కారం "),
        (HI, "नमस्ते।", "नमस्ते। "),
        (EN, "Line.\n", "Line.\n"),
        (EN, "", ""),
        (Lang::new("zh").expect("a code"), "你好。", "你好。"),
        (Lang::new("ja").expect("a code"), "こんにちは", "こんにちは"),
        (Lang::new("th").expect("a code"), "สวัสดี", "สวัสดี"),
    ] {
        assert_eq!(spaced(Spoken::new(from), lang).reveal(), to, "{from}");
    }
}
