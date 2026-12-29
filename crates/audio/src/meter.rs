//! The level shown while the user speaks: the loudest value of each 30 ms, on a decibel scale, rising at once and
//! falling slowly so that it does not flicker.

/// Quietest level that shows: below this the meter reads zero.
const FLOOR_DB: f32 = -50.0;
/// How much the level may fall from one window to the next.
const FALL: f32 = 0.1;

pub struct Meter {
    window: usize,
    filled: usize,
    peak: f32,
    shown: f32,
    fresh: bool,
}

impl Meter {
    pub fn new(rate: u32) -> Meter {
        Meter {
            window: (rate as usize * 30 / 1000).max(1),
            filled: 0,
            peak: 0.0,
            shown: 0.0,
            fresh: false,
        }
    }

    pub fn push(&mut self, mono: &[f32]) {
        for &sample in mono {
            self.peak = self.peak.max(sample.abs());
            self.filled += 1;
            if self.filled == self.window {
                self.shown = of_peak(self.peak).max(self.shown - FALL);
                self.fresh = true;
                self.filled = 0;
                self.peak = 0.0;
            }
        }
    }

    /// The level from 0 to 1, if a window has ended since the last call.
    pub fn take(&mut self) -> Option<f32> {
        std::mem::take(&mut self.fresh).then_some(self.shown)
    }
}

/// -50 dB to 0 dB onto 0 to 1.
fn of_peak(peak: f32) -> f32 {
    let db = 20.0 * peak.log10();
    ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_map_onto_the_scale() {
        assert_eq!(of_peak(0.0), 0.0);
        assert_eq!(of_peak(1.0), 1.0);
        assert_eq!(of_peak(2.0), 1.0);
        assert!((of_peak(0.05623) - 0.5).abs() < 0.001); // -25 dB
    }

    #[test]
    fn it_rises_at_once_falls_slowly_and_reports_once_per_window() {
        let mut meter = Meter::new(16_000); // 480 samples
        meter.push(&[0.5; 479]);
        assert_eq!(meter.take(), None);
        meter.push(&[0.0]);
        let loud = meter.take().expect("a window ended");
        assert!(loud > 0.8);
        assert_eq!(meter.take(), None);
        meter.push(&[0.0; 480]);
        let next = meter.take().expect("again");
        assert!((loud - next - FALL).abs() < 1e-6, "{loud} {next}");
        meter.push(&[1.0; 480]);
        assert_eq!(meter.take(), Some(1.0));
    }
}
