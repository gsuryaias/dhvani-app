//! Which dictionary entries the engine does nothing with, and why. It drops them without saying so.

use std::fmt;
use std::ops::RangeInclusive;

/// The engine reads this many entries, from the top.
pub const LIMIT: usize = 64;
/// A spelling is looked for only when it takes this many word pieces.
const PIECES: RangeInclusive<usize> = 2..=12;

/// Why an entry changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoEffect {
    /// Nothing but spaces.
    Blank,
    /// It comes after the first [`LIMIT`] entries.
    PastTheLimit,
    /// No loaded pack can write it: letters of a script none of them has, most often.
    CannotBeWritten,
    /// It is one word piece: the model knows it as a word already.
    KnownWord,
    /// It is more than 12 word pieces.
    TooLong,
}

impl fmt::Display for NoEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NoEffect::Blank => "it is empty",
            NoEffect::PastTheLimit => "only the first 64 entries are used",
            NoEffect::CannotBeWritten => "no loaded language can write it",
            NoEffect::KnownWord => "it is a word the model already knows",
            NoEffect::TooLong => "it is too long",
        })
    }
}

/// The verdict on the entry at `position` (from 0). `pieces` holds, for each loaded language, how many word pieces
/// each spelling of the entry takes there; a language that cannot write it gives nothing. None: it has an effect.
pub(crate) fn verdict(position: usize, entry: &str, pieces: &[Vec<usize>]) -> Option<NoEffect> {
    if entry.trim().is_empty() {
        return Some(NoEffect::Blank);
    }
    if position >= LIMIT {
        return Some(NoEffect::PastTheLimit);
    }
    let all = || pieces.iter().flatten();
    if all().any(|n| PIECES.contains(n)) {
        None
    } else if all().any(|n| n < PIECES.start()) {
        Some(NoEffect::KnownWord)
    } else if all().next().is_some() {
        Some(NoEffect::TooLong)
    } else {
        Some(NoEffect::CannotBeWritten)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_way_of_having_no_effect_is_told_apart() {
        let of = |pieces: &[&[usize]]| {
            let pieces: Vec<Vec<usize>> = pieces.iter().map(|p| p.to_vec()).collect();
            verdict(0, "name", &pieces)
        };
        // One spelling of 2 to 12 pieces in one language is enough.
        assert_eq!(of(&[&[1, 3]]), None);
        assert_eq!(of(&[&[], &[2]]), None);
        assert_eq!(of(&[&[13, 12]]), None);
        assert_eq!(of(&[&[1, 1, 1]]), Some(NoEffect::KnownWord));
        assert_eq!(of(&[&[13], &[20]]), Some(NoEffect::TooLong));
        assert_eq!(of(&[&[], &[]]), Some(NoEffect::CannotBeWritten));
        assert_eq!(of(&[]), Some(NoEffect::CannotBeWritten));
        assert_eq!(verdict(0, "  ", &[vec![3]]), Some(NoEffect::Blank));
        assert_eq!(verdict(63, "name", &[vec![3]]), None);
        assert_eq!(
            verdict(64, "name", &[vec![3]]),
            Some(NoEffect::PastTheLimit)
        );
    }
}
