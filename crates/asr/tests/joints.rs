//! A long recording is cut into pieces, and a piece re-decodes the end of the one before. The decoder drops the word
//! before the cut when it comes a second time, and only then. These cases are worked by hand: the earlier piece
//! heard "है" and then "कि" at 41.32 s, and was cut between them.

use tinyasr::repeats_at_joint;

const AFTER: (&str, f64) = ("कि", 41.32);

#[test]
fn the_word_before_the_cut_heard_again_is_a_copy() {
    // Before the time the following word was heard at.
    assert!(repeats_at_joint("है", AFTER, &[("है", 41.16), ("कि", 41.32)]));
    // Pushed later, with the following word behind it.
    assert!(repeats_at_joint("है", AFTER, &[("है", 41.40), ("कि", 41.52)]));
    // The following word heard differently this time.
    assert!(repeats_at_joint("है", AFTER, &[("है", 41.16), ("की", 41.32)]));
    // Punctuation and capitals do not make it another word.
    assert!(repeats_at_joint(
        "done.",
        ("and", 3.2),
        &[("Done", 3.1), ("and", 3.2)]
    ));
}

#[test]
fn a_word_said_twice_stays() {
    // The earlier piece heard it on both sides of the cut.
    assert!(!repeats_at_joint(
        "बहुत",
        ("बहुत", 41.32),
        &[("बहुत", 41.32), ("अच्छा", 41.60)]
    ));
    assert!(!repeats_at_joint(
        "very",
        ("Very,", 41.32),
        &[("very", 41.20), ("good", 41.60)]
    ));
}

#[test]
fn other_words_stay() {
    assert!(!repeats_at_joint(
        "है",
        AFTER,
        &[("कि", 41.32), ("कोई", 41.64)]
    ));
    // The same word later on, where something else follows it.
    assert!(!repeats_at_joint(
        "है",
        AFTER,
        &[("है", 41.90), ("और", 42.10)]
    ));
    assert!(!repeats_at_joint("है", AFTER, &[]));
}
