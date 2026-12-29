use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use crate::{
    AsrError, Lang, Recognizer, Segment, SessionId, SpeechOptions, Spoken, Timings, Transcript,
    Utterance, Word,
};

/// A transcript of `text` in `lang`, one word per space-separated part. Empty text: nothing heard.
pub fn transcript(lang: Lang, text: &str) -> Transcript {
    let words: Vec<Word> = text
        .split_whitespace()
        .enumerate()
        .map(|(at, word)| Word {
            text: Spoken::new(word),
            start: at as f32 * 0.4,
            end: at as f32 * 0.4 + 0.3,
            score: None,
            joined: false,
        })
        .collect();
    Transcript {
        segments: if words.is_empty() {
            Vec::new()
        } else {
            vec![Segment {
                lang,
                lang_score: 1.0,
                words,
            }]
        },
        timings: Timings::default(),
    }
}

/// Answers from a list, in order; when the list is empty, it hears nothing.
#[derive(Default)]
pub struct FakeRecognizer {
    replies: Mutex<VecDeque<Result<Transcript, AsrError>>>,
    calls: Mutex<Vec<(SessionId, SpeechOptions)>>,
}

impl FakeRecognizer {
    pub fn new() -> FakeRecognizer {
        FakeRecognizer::default()
    }

    pub fn says(&self, lang: Lang, text: &str) {
        self.reply(Ok(transcript(lang, text)));
    }

    pub fn reply(&self, reply: Result<Transcript, AsrError>) {
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(reply);
    }

    /// Every call so far: whose audio, and with which options.
    pub fn calls(&self) -> Vec<(SessionId, SpeechOptions)> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Recognizer for FakeRecognizer {
    fn transcribe(&self, audio: &Utterance, want: &SpeechOptions) -> Result<Transcript, AsrError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((audio.id, want.clone()));
        self.replies
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
            .unwrap_or_else(|| Ok(Transcript::default()))
    }
}
