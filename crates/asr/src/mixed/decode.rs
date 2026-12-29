//! What [`Mixing`] does to a dictation, and the only part of this module that calls the engine: which stretches of
//! the recording are decoded, each in which language, and when the English pack decodes one too.
//!
//! With mixing off, or a language picked from the menu, or one language on offer, or no change of language heard
//! between pauses, the whole recording is decoded once in the language the engine chose: exactly what happens
//! without any of this.

use std::ops::Range;

use dhvani_core::{AsrError, Lang, Mixing, Segment, SpeechOptions, Spoken, Utterance, Word};

use super::{pauses, words};
use crate::engine::Engine;

/// What a change of language costs against the detector's scores, as [`pauses::choose`] counts it. Chosen on joined
/// clips of even-numbered FLEURS sentences and checked on the odd ones (plan/status/S5.md).
pub const CHANGE: f32 = 2.0;

/// A stretch of the recording to decode in one language.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stretch {
    /// Which samples of the recording.
    samples: Range<usize>,
    lang: Lang,
    /// Detection's share for the language, 0 to 1.
    score: f32,
}

impl Engine {
    /// The pieces of speech `Mixing::ByPause` tells apart in `pcm`, as sample numbers, each with the share that every
    /// language of `among` got of what the detector heard in it, in that order. A piece is at least a second long
    /// unless the recording has only a shorter one.
    pub fn pieces(&self, pcm: &[f32], among: &[Lang]) -> Vec<(Range<usize>, Vec<f32>)> {
        let spans = pauses::join_short(&self.speech_ranges(pcm), pauses::SHORTEST);
        spans
            .into_iter()
            .map(|span| {
                let scores = self.scores(&pcm[span.clone()], among);
                (span, scores)
            })
            .collect()
    }

    fn scores(&self, pcm: &[f32], among: &[Lang]) -> Vec<f32> {
        match self.listen(pcm, among) {
            Some(heard) => heard.shares.iter().map(|&(_, share)| share).collect(),
            // Nothing heard in it: no reason for any language.
            None => vec![1.0 / among.len() as f32; among.len()],
        }
    }

    /// The stretches to decode. `chosen` is the language of the recording as a whole, and detection's share for it.
    pub(crate) fn plan(
        &self,
        pcm: &[f32],
        want: &SpeechOptions,
        chosen: (Lang, f32),
    ) -> Vec<Stretch> {
        let whole = || {
            vec![Stretch {
                samples: 0..pcm.len(),
                lang: chosen.0,
                score: chosen.1,
            }]
        };
        if want.mixing == Mixing::Off || want.forced.is_some() {
            return whole();
        }
        let among = self.candidates(want);
        if among.len() < 2 {
            return whole();
        }
        let spans = pauses::join_short(&self.speech_ranges(pcm), pauses::SHORTEST);
        // One piece cannot change language, so it is not scored: a dictation without a pause costs next to nothing.
        if spans.len() < 2 {
            return whole();
        }
        let scores: Vec<Vec<f32>> = spans
            .iter()
            .map(|span| self.scores(&pcm[span.clone()], &among))
            .collect();
        changes(&spans, &scores, &among, pcm.len()).unwrap_or_else(whole)
    }

    /// Decodes one stretch of the recording. None: it has no words.
    pub(crate) fn segment(
        &self,
        pcm: &[f32],
        stretch: Stretch,
        want: &SpeechOptions,
    ) -> Result<Option<Segment>, AsrError> {
        let audio = &pcm[stretch.samples.clone()];
        let mut heard = self.decode(audio, stretch.lang, &want.dictionary)?;
        if !heard.is_empty()
            && takes_english(
                want.mixing,
                stretch.lang,
                &self.inside,
                &self.candidates(want),
            )
        {
            let english = self.decode(audio, Lang::ENGLISH, &want.dictionary)?;
            let mut changes = words::english_inside(&heard, &english, stretch.lang);
            // The word rule writes ordinary words small. A name of the user's keeps the capitals they gave it.
            for change in &mut changes {
                if let Some(text) = pauses::as_listed(change.text.reveal(), &want.dictionary) {
                    change.text = Spoken::new(text);
                }
            }
            words::apply(&mut heard, changes);
        }
        later(&mut heard, stretch.samples.start);
        Ok((!heard.is_empty()).then_some(Segment {
            lang: stretch.lang,
            lang_score: stretch.score,
            words: heard,
        }))
    }
}

/// Whether English words are put back inside the sentences of `lang` for one dictation: the user asks for it, the
/// language is one that may (`inside`), and English is among the languages on offer (`among`), with its pack.
fn takes_english(mixing: Mixing, lang: Lang, inside: &[Lang], among: &[Lang]) -> bool {
    mixing == Mixing::WithinSentence
        && lang != Lang::ENGLISH
        && inside.contains(&lang)
        && among.contains(&Lang::ENGLISH)
}

/// The stretches, when the cheapest path through the pieces changes language. None: it does not.
fn changes(
    spans: &[Range<usize>],
    scores: &[Vec<f32>],
    among: &[Lang],
    length: usize,
) -> Option<Vec<Stretch>> {
    let path = pauses::choose(scores, CHANGE);
    if path.windows(2).all(|two| two[0] == two[1]) {
        return None;
    }
    let stretches = pauses::stretches(spans, &path, length, pauses::MARGIN)
        .into_iter()
        .map(|(samples, language)| {
            // The mean of what its pieces gave the language.
            let own: Vec<f32> = spans
                .iter()
                .zip(scores)
                .filter(|(span, _)| samples.contains(&span.start.midpoint(span.end)))
                .filter_map(|(_, scores)| scores.get(language).copied())
                .collect();
            Stretch {
                lang: among[language],
                score: own.iter().sum::<f32>() / own.len().max(1) as f32,
                samples,
            }
        })
        .collect();
    Some(stretches)
}

/// Times in a stretch that begins at sample `start`, as times in the recording.
fn later(words: &mut [Word], start: usize) {
    if start == 0 {
        return;
    }
    let offset = start as f32 / Utterance::SAMPLE_RATE as f32;
    let millis = |time: f32| (time * 1000.0).round() / 1000.0;
    for word in words {
        word.start = millis(word.start + offset);
        word.end = millis(word.end + offset);
    }
}

#[cfg(test)]
mod tests {
    use dhvani_core::Spoken;

    use super::*;

    const AMONG: [Lang; 3] = [Lang::ENGLISH, Lang::TELUGU, Lang::HINDI];

    fn stretch(samples: Range<usize>, lang: Lang, score: f32) -> Stretch {
        Stretch {
            samples,
            lang,
            score,
        }
    }

    #[test]
    fn stretches_only_where_the_language_changes() {
        let spans = [0..40_000, 60_000..100_000, 120_000..150_000];
        let telugu = vec![0.05, 0.9, 0.05];
        let english = vec![0.98, 0.01, 0.01];
        // Telugu throughout, one piece unsure: nothing to do.
        let unsure = vec![0.6, 0.3, 0.1];
        assert_eq!(
            changes(
                &spans,
                &[telugu.clone(), unsure, telugu.clone()],
                &AMONG,
                160_000
            ),
            None
        );
        // Telugu, then English twice: cut in the first pause, the English pieces together, and its share their mean.
        let less = vec![0.9, 0.05, 0.05];
        let got = changes(&spans, &[telugu, english, less], &AMONG, 160_000).expect("a change");
        assert_eq!(
            got,
            [
                stretch(0..43_200, Lang::TELUGU, 0.9),
                stretch(56_800..160_000, Lang::ENGLISH, 0.94),
            ]
        );
    }

    #[test]
    fn english_words_only_for_a_listed_language_and_with_english_on_offer() {
        let te = [Lang::TELUGU];
        let takes = |mixing, lang, inside: &[Lang], among: &[Lang]| {
            takes_english(mixing, lang, inside, among)
        };
        let on = Mixing::WithinSentence;
        assert!(takes(on, Lang::TELUGU, &te, &AMONG));
        assert!(!takes(Mixing::ByPause, Lang::TELUGU, &te, &AMONG));
        assert!(!takes(Mixing::Off, Lang::TELUGU, &te, &AMONG));
        // Not on the list, however much the user asks.
        assert!(!takes(on, Lang::HINDI, &te, &AMONG));
        assert!(!takes(on, Lang::TELUGU, &[], &AMONG));
        assert!(!takes(on, Lang::ENGLISH, &[Lang::ENGLISH], &AMONG));
        assert!(!takes(on, Lang::TELUGU, &te, &[Lang::TELUGU, Lang::HINDI]));
    }

    #[test]
    fn times_count_from_the_start_of_the_recording() {
        let mut words = [Word {
            text: Spoken::new("x"),
            start: 0.25,
            end: 0.5,
            score: None,
            joined: false,
        }];
        later(&mut words, 0);
        assert_eq!((words[0].start, words[0].end), (0.25, 0.5));
        later(&mut words, 24_000);
        assert_eq!((words[0].start, words[0].end), (1.75, 2.0));
    }
}
