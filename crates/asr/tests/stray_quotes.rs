//! The vendored decoder drops the lone ' that the Telugu pack writes after the mark that ends a sentence, and only
//! that. It does so for Telugu alone. These cases are worked by hand.

/// One piece of a transcription after the decoder tidied it.
fn tidy(text: &str) -> String {
    let words: Vec<&str> = text.split(' ').collect();
    tinyasr::without_stray_quotes(&[&words])[0].join(" ")
}

#[test]
fn the_mark_after_the_end_of_a_sentence_goes() {
    assert_eq!(tidy("వారు విభజించారు.'"), "వారు విభజించారు.");
    assert_eq!(tidy("కలిగించింది?'"), "కలిగించింది?");
    assert_eq!(tidy("వావ్!'"), "వావ్!");
    // Also after a sentence inside a piece, which is what a long recording gives.
    assert_eq!(tidy("ఉన్నాయి.' తరువాత వచ్చారు.'"), "ఉన్నాయి. తరువాత వచ్చారు.");
}

#[test]
fn every_other_mark_stays() {
    for text in [
        // Feet and inches after digits of any script.
        "అతను 5' 10\" పొడవు.",
        "అతను ౫' ౧౦\" పొడవు.",
        "उसकी लंबाई ५' १०\" है।",
        // No sentence mark before it: the pack was not seen to write these.
        "ఫ్యాన్'",
        "keep goin'",
        "these are the dogs'",
        "he said yes.\"",
        "done.”",
        "वह गया।’",
        "done. '",
    ] {
        assert_eq!(tidy(text), text);
    }
}

#[test]
fn a_quotation_keeps_its_closing_mark() {
    for text in ["అతను 'నేను వస్తాను.' అన్నాడు.", "'హలో.'", "('quoted.')"]
    {
        assert_eq!(tidy(text), text);
    }
    // One opening mark keeps one closing mark, and the stray after it still goes.
    assert_eq!(tidy("'అవును.' అన్నాడు.'"), "'అవును.' అన్నాడు.");
}

#[test]
fn a_quotation_that_runs_into_the_next_piece_keeps_it_too() {
    let pieces: [&[&str]; 3] = [
        &["వాడు", "'నేను", "వస్తాను."],
        &["రేపు", "వస్తాను.'"],
        &["అన్నాడు.'"],
    ];
    let tidied = tinyasr::without_stray_quotes(&pieces);
    assert_eq!(tidied[0].join(" "), "వాడు 'నేను వస్తాను.");
    assert_eq!(tidied[1].join(" "), "రేపు వస్తాను.'");
    assert_eq!(
        tidied[2].join(" "),
        "అన్నాడు.",
        "closed once, so this one is stray"
    );
}
