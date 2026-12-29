//! How sure is a difference? Resample whole clips and look at the spread.

/// Per clip: errors of candidate A, errors of candidate B, reference words.
/// Returns the 2.5% and 97.5% points of (A's rate - B's rate), in points.
pub fn difference_range(clips: &[(u32, u32, u32)], rounds: usize) -> (f64, f64) {
    if clips.is_empty() {
        return (f64::NAN, f64::NAN);
    }
    // A fixed seed: the same data always gives the same range.
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let n = clips.len() as u64;
    let mut diffs: Vec<f64> = (0..rounds)
        .map(|_| {
            let (mut a, mut b, mut d) = (0u64, 0u64, 0u64);
            for _ in 0..clips.len() {
                let c = clips[(next() % n) as usize];
                a += u64::from(c.0);
                b += u64::from(c.1);
                d += u64::from(c.2);
            }
            100.0 * (a as f64 - b as f64) / d.max(1) as f64
        })
        .collect();
    diffs.sort_by(f64::total_cmp);
    let at = |p: f64| diffs[((diffs.len() - 1) as f64 * p).round() as usize];
    (at(0.025), at(0.975))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_candidates_differ_by_nothing_and_a_clear_gap_stays_clear() {
        let same: Vec<_> = (0..50).map(|i| (i % 3, i % 3, 10)).collect();
        assert_eq!(difference_range(&same, 500), (0.0, 0.0));
        // A makes 2 errors in every 10 words, B none: exactly -20 points in every resample.
        let gap: Vec<_> = (0..50).map(|_| (0, 2, 10)).collect();
        assert_eq!(difference_range(&gap, 500), (-20.0, -20.0));
    }
}
