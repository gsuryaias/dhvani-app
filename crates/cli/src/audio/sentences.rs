//! The test sentences the user reads aloud (`sentences.txt`).

/// One sentence to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sentence {
    /// Names the recording's files.
    pub id: &'static str,
    pub text: &'static str,
}

impl Sentence {
    pub fn language(&self) -> &'static str {
        match self.id.rsplit_once('-').map_or(self.id, |(group, _)| group) {
            "en" => "English",
            "te" => "Telugu",
            "hi" => "Hindi",
            "te-en" => "Telugu with English",
            "hi-en" => "Hindi with English",
            _ => "?",
        }
    }
}

pub fn all() -> Vec<Sentence> {
    include_str!("sentences.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, text)| Sentence { id, text })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_24_sentences_in_the_planned_mix() {
        let all = all();
        let count = |language: &str| all.iter().filter(|s| s.language() == language).count();
        assert_eq!(count("English"), 6);
        assert_eq!(count("Telugu"), 5);
        assert_eq!(count("Hindi"), 5);
        assert_eq!(count("Telugu with English"), 4);
        assert_eq!(count("Hindi with English"), 4);
        assert_eq!(all.len(), 24);
        let mut ids: Vec<&str> = all.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 24, "ids name files, so they differ");
    }

    /// English words are in English letters, and each language is in its own script.
    #[test]
    fn each_sentence_is_written_in_the_right_letters() {
        for sentence in all() {
            let has = |range: std::ops::RangeInclusive<char>| {
                sentence.text.chars().any(|c| range.contains(&c))
            };
            let latin = sentence.text.chars().any(|c| c.is_ascii_alphabetic());
            let telugu = has('\u{0C00}'..='\u{0C7F}');
            let devanagari = has('\u{0904}'..='\u{0939}');
            let expected = match sentence.language() {
                "English" => (true, false, false),
                "Telugu" => (false, true, false),
                "Hindi" => (false, false, true),
                "Telugu with English" => (true, true, false),
                "Hindi with English" => (true, false, true),
                other => panic!("{}: {other}", sentence.id),
            };
            assert_eq!((latin, telugu, devanagari), expected, "{}", sentence.id);
            // Numbers are spelled out, so that scoring has one way to write them.
            assert!(
                !sentence.text.chars().any(|c| c.is_numeric()),
                "{}",
                sentence.id
            );
        }
    }
}
