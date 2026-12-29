//! Cleaning both sides the same way before comparing, as the mixed-language-speech skill says.
//!
//! NFC; U+200C and U+200D removed; English lower-cased; punctuation (including the dandas)
//! dropped; native digits written as ASCII; spaces collapsed; split at script borders.

use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CleanOpts {
    /// Leave words with two scripts whole. Only to see what splitting them costs.
    pub keep_joined: bool,
    /// Hindi only, for the second figure: drop the dot below (U+093C) from both sides.
    pub strip_nukta: bool,
}

/// What a token is, for "English kept in English" and "native" errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    English,
    Telugu,
    Devanagari,
    Number,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Latin,
    Indic,
    Digit,
    Other,
}

fn is_telugu(c: char) -> bool {
    ('\u{0C00}'..='\u{0C7F}').contains(&c)
}

fn is_devanagari(c: char) -> bool {
    ('\u{0900}'..='\u{097F}').contains(&c) && !is_danda(c) && c != '\u{0970}'
}

fn is_danda(c: char) -> bool {
    c == '\u{0964}' || c == '\u{0965}'
}

fn class(c: char) -> Class {
    if is_telugu(c) || is_devanagari(c) {
        Class::Indic
    } else if c.is_ascii_digit() {
        Class::Digit
    } else if c.is_alphabetic() {
        Class::Latin
    } else {
        Class::Other
    }
}

/// Telugu (U+0C66) and Devanagari (U+0966) digits as ASCII: a writing choice, not a hearing one.
fn ascii_digit(c: char) -> char {
    match c {
        '\u{0C66}'..='\u{0C6F}' => char::from(b'0' + (c as u32 - 0x0C66) as u8),
        '\u{0966}'..='\u{096F}' => char::from(b'0' + (c as u32 - 0x0966) as u8),
        _ => c,
    }
}

fn normalize(text: &str, opts: CleanOpts) -> String {
    let nfc: String = text.nfc().collect();
    if opts.strip_nukta {
        // NFD first: letters such as U+0929 hide the dot inside them.
        nfc.nfd().filter(|&c| c != '\u{093C}').nfc().collect()
    } else {
        nfc
    }
}

/// The text as a list of words, cleaned.
pub fn tokens(text: &str, opts: CleanOpts) -> Vec<String> {
    let chars: Vec<char> = normalize(text, opts)
        .chars()
        .filter(|&c| c != '\u{200C}' && c != '\u{200D}')
        .map(ascii_digit)
        .collect();
    let mut flat = String::with_capacity(chars.len() * 3);
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1).copied();
        let digit = |x: Option<char>| x.is_some_and(|x| x.is_ascii_digit());
        match c {
            // "don't" and "dont" are the same words.
            '\'' | '\u{2019}' | '\u{2018}' | '\u{02BC}' => {}
            '.' => {
                if digit(prev) && digit(next) {
                    flat.push('.'); // 3.5
                } else if prev.is_some_and(|p| p.is_ascii_alphabetic())
                    && next.is_some_and(|n| n.is_ascii_alphabetic())
                    && !i
                        .checked_sub(2)
                        .is_some_and(|j| chars[j].is_ascii_alphabetic())
                {
                    // "U.S" is one word; "end.Next" is two.
                } else {
                    flat.push(' ');
                }
            }
            ',' => {
                if !(digit(prev) && digit(next)) {
                    flat.push(' '); // 1,000 is one number
                }
            }
            _ if is_telugu(c) || is_devanagari(c) || c.is_alphanumeric() => {
                flat.extend(c.to_lowercase());
            }
            // Combining marks on Latin letters that NFC could not compose.
            '\u{0300}'..='\u{036F}' => flat.push(c),
            _ => flat.push(' '),
        }
    }
    flat.split_whitespace()
        .flat_map(|w| {
            if opts.keep_joined {
                vec![w.to_string()]
            } else {
                split_scripts(w)
            }
        })
        .collect()
}

/// "toolsతో" becomes "tools" and "తో": one missing space must not cost two errors.
/// Digits also part from Telugu and Devanagari, so "2019లో" is "2019" and "లో".
fn split_scripts(word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut side: Option<bool> = None; // Some(true): Indic
    for c in word.chars() {
        let indic = match class(c) {
            Class::Indic => Some(true),
            Class::Latin | Class::Digit => Some(false),
            Class::Other => side,
        };
        if side.is_some() && indic.is_some() && side != indic && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if indic.is_some() {
            side = indic;
        }
        cur.push(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn kind(token: &str) -> Kind {
    if token.chars().any(is_telugu) {
        Kind::Telugu
    } else if token.chars().any(is_devanagari) {
        Kind::Devanagari
    } else if token.chars().any(|c| c.is_alphabetic()) {
        Kind::English
    } else if token.chars().any(|c| c.is_ascii_digit()) {
        Kind::Number
    } else {
        Kind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Vec<String> {
        tokens(s, CleanOpts::default())
    }

    #[test]
    fn telugu_ending_is_split_from_its_english_word() {
        assert_eq!(t("toolsతో, marriageలను!"), ["tools", "తో", "marriage", "లను"]);
        assert_eq!(t("billపై 2019లో"), ["bill", "పై", "2019", "లో"]);
    }

    #[test]
    fn punctuation_case_and_initials() {
        assert_eq!(
            t("U.S. Report, don't send..."),
            ["us", "report", "dont", "send"]
        );
        assert_eq!(
            t("1,000 and 3.5 (end.Next)"),
            ["1000", "and", "3.5", "end", "next"]
        );
        assert_eq!(t("well-known"), ["well", "known"]);
    }

    #[test]
    fn hindi_dandas_dots_and_digits() {
        assert_eq!(t("यह सही है। ५३"), ["यह", "सही", "है", "53"]);
        let strip = CleanOpts {
            strip_nukta: true,
            ..Default::default()
        };
        // ज़्यादा with a precomposed or a separate dot, and without any: one word.
        assert_eq!(tokens("\u{095B}्यादा", strip), tokens("ज्यादा", strip));
        assert_eq!(tokens("ज\u{093C}्यादा", strip), tokens("ज्यादा", strip));
        // U+0929 holds its dot inside and needs NFD.
        assert_eq!(tokens("\u{0929}", strip), ["\u{0928}"]);
        assert_ne!(t("ज़्यादा"), t("ज्यादा"));
    }

    #[test]
    fn zero_width_joiners_are_removed() {
        assert_eq!(t("మేనేజ్\u{200C}మెంట్"), ["మేనేజ్మెంట్"]);
    }

    #[test]
    fn kinds() {
        assert_eq!(kind("tools"), Kind::English);
        assert_eq!(kind("తో"), Kind::Telugu);
        assert_eq!(kind("है"), Kind::Devanagari);
        assert_eq!(kind("2019"), Kind::Number);
    }
}
