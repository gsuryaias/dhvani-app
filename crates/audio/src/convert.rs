//! Any rate and channel count to the 16 kHz mono the engine wants. No clock and no device: blocks go in, the
//! finished recording comes out, and how the blocks were cut does not change the result.

use audioadapter_buffers::direct::InterleavedSlice;
use dhvani_core::Utterance;
use rubato::{Fft, FixedSync, Indexing, Resampler};
use thiserror::Error;

/// What every recording ends up as.
pub const OUT_RATE: u32 = Utterance::SAMPLE_RATE;

/// Rates a microphone could have. Outside this the number is wrong, and a resampler for it could be huge.
const RATES: std::ops::RangeInclusive<u32> = 4_000..=768_000;

/// Frames the resampler is asked to take at a time. It rounds this to what the two rates allow.
const CHUNK: usize = 1024;

#[derive(Debug, Error)]
pub enum ConvertError {
    #[error("a sample rate of {0} Hz cannot be converted")]
    Rate(u32),
    #[error("the resampler failed: {0}")]
    Resampler(String),
}

fn resampler_error(error: impl std::fmt::Display) -> ConvertError {
    ConvertError::Resampler(error.to_string())
}

/// Appends the mono mix of whole frames to `mono`: one channel as it is, two or more the average of the first
/// two, because audio interfaces have the microphone on input 1 or 2. Samples that are not numbers become
/// silence, so that they cannot spread through the resampler. A trailing part of a frame is ignored.
pub fn mix_to_mono(interleaved: &[f32], channels: u16, mono: &mut Vec<f32>) {
    let channels = usize::from(channels.max(1));
    let clean = |s: f32| if s.is_finite() { s } else { 0.0 };
    if channels == 1 {
        mono.extend(interleaved.iter().map(|&s| clean(s)));
    } else {
        mono.extend(
            interleaved
                .chunks_exact(channels)
                .map(|frame| (clean(frame[0]) + clean(frame[1])) / 2.0),
        );
    }
}

/// Resamples one recording as it arrives. Memory is bounded by the limit given to [`Converter::new`].
pub struct Converter {
    rate: u32,
    /// None when the input already has the engine's rate.
    resampler: Option<Box<Fft<f32>>>,
    /// Mono input the resampler has not taken yet.
    pending: Vec<f32>,
    /// Where one chunk comes out, before the start-up delay is cut off.
    chunk: Vec<f32>,
    out: Vec<f32>,
    /// Start-up delay of the resampler still to be dropped, in output samples.
    delay: usize,
    frames_in: u64,
    max_frames_in: u64,
    dropped: u64,
}

impl Converter {
    /// For input at `rate`, keeping at most `max_output` samples of 16 kHz. More input is counted, not stored.
    pub fn new(rate: u32, max_output: usize) -> Result<Converter, ConvertError> {
        if !RATES.contains(&rate) {
            return Err(ConvertError::Rate(rate));
        }
        let resampler = if rate == OUT_RATE {
            None
        } else {
            let made = Fft::<f32>::new(rate as usize, OUT_RATE as usize, CHUNK, 1, FixedSync::Both)
                .map_err(resampler_error)?;
            Some(Box::new(made))
        };
        let (delay, chunk) = resampler
            .as_ref()
            .map_or((0, 0), |r| (r.output_delay(), r.output_frames_max()));
        Ok(Converter {
            rate,
            resampler,
            pending: Vec::new(),
            chunk: vec![0.0; chunk],
            out: Vec::new(),
            delay,
            frames_in: 0,
            max_frames_in: max_output as u64 * u64::from(rate) / u64::from(OUT_RATE),
            dropped: 0,
        })
    }

    /// Input frames that did not fit under the limit.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Adds mono samples at the input rate.
    pub fn push(&mut self, mono: &[f32]) -> Result<(), ConvertError> {
        let room = self.max_frames_in - self.frames_in;
        let take = usize::try_from(room).map_or(mono.len(), |room| room.min(mono.len()));
        self.dropped += (mono.len() - take) as u64;
        self.frames_in += take as u64;
        let mono = &mono[..take];
        if self.resampler.is_none() {
            self.out.extend_from_slice(mono);
            return Ok(());
        }
        self.pending.extend_from_slice(mono);
        let mut used = 0;
        loop {
            let need = self.next_input();
            if need == 0 || self.pending.len() - used < need {
                break;
            }
            self.process(used, need, None)?;
            used += need;
        }
        self.pending.drain(..used);
        Ok(())
    }

    /// The whole recording at 16 kHz: the last partial chunk and the resampler's delay are flushed, so that the
    /// end of the last word is not lost, and the length matches the input to within one sample.
    pub fn finish(mut self) -> Result<Vec<f32>, ConvertError> {
        let wanted = self
            .frames_in
            .saturating_mul(u64::from(OUT_RATE))
            .div_ceil(u64::from(self.rate));
        let wanted = usize::try_from(wanted).unwrap_or(usize::MAX);
        if self.resampler.is_some() {
            if !self.pending.is_empty() {
                let left = self.pending.len();
                self.process(0, left, Some(left))?;
            }
            // Silence pushes out what is still inside. A few rounds are always enough; the bound only stops a
            // resampler that produces nothing from looping for ever.
            for _ in 0..64 {
                if self.out.len() >= wanted {
                    break;
                }
                self.process(0, 0, Some(0))?;
            }
        }
        self.out.truncate(wanted);
        // Resampling can overshoot a little, and some devices send more than full scale.
        for sample in &mut self.out {
            *sample = sample.clamp(-1.0, 1.0);
        }
        Ok(self.out)
    }

    fn next_input(&self) -> usize {
        self.resampler.as_ref().map_or(0, |r| r.input_frames_next())
    }

    /// Runs one chunk. `partial` says how many of its frames are real when it is the last one or pure silence.
    fn process(
        &mut self,
        at: usize,
        frames: usize,
        partial: Option<usize>,
    ) -> Result<(), ConvertError> {
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(());
        };
        let input = InterleavedSlice::new(&self.pending[at..at + frames], 1, frames)
            .map_err(resampler_error)?;
        let space = self.chunk.len();
        let mut output =
            InterleavedSlice::new_mut(&mut self.chunk, 1, space).map_err(resampler_error)?;
        let indexing = Indexing {
            partial_len: partial,
            ..Indexing::default()
        };
        let (_, made) = resampler
            .process_into_buffer(&input, &mut output, Some(&indexing))
            .map_err(resampler_error)?;
        let skip = self.delay.min(made);
        self.delay -= skip;
        self.out.extend_from_slice(&self.chunk[skip..made]);
        Ok(())
    }
}

/// A whole clip at once: `interleaved` samples at `rate` with `channels`, as 16 kHz mono.
pub fn to_engine_format(
    interleaved: &[f32],
    rate: u32,
    channels: u16,
) -> Result<Vec<f32>, ConvertError> {
    let mut mono = Vec::new();
    mix_to_mono(interleaved, channels, &mut mono);
    let mut converter = Converter::new(rate, usize::MAX / 1_000_000)?;
    converter.push(&mono)?;
    converter.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AMPLITUDE: f32 = 0.5;
    const TONE: f64 = 1000.0;

    /// `seconds` of a 1 kHz sine at `rate`, the same on every channel.
    fn tone(rate: u32, channels: u16, seconds: f64) -> Vec<f32> {
        let frames = (seconds * f64::from(rate)).round() as usize;
        (0..frames)
            .flat_map(|n| {
                let phase = n as f64 * TONE * std::f64::consts::TAU / f64::from(rate);
                std::iter::repeat_n(AMPLITUDE * phase.sin() as f32, usize::from(channels))
            })
            .collect()
    }

    /// Frequency by counting upward zero crossings, placed between samples.
    fn frequency(samples: &[f32]) -> f64 {
        let crossings: Vec<f64> = samples
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0] < 0.0 && pair[1] >= 0.0)
            .map(|(at, pair)| at as f64 + f64::from(-pair[0] / (pair[1] - pair[0])))
            .collect();
        let (Some(first), Some(last)) = (crossings.first(), crossings.last()) else {
            return 0.0;
        };
        (crossings.len() - 1) as f64 * f64::from(OUT_RATE) / (last - first)
    }

    fn decibels(samples: &[f32]) -> f64 {
        let mean: f64 = samples.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>()
            / samples.len().max(1) as f64;
        10.0 * mean.log10()
    }

    fn check(rate: u32, channels: u16) {
        let out = to_engine_format(&tone(rate, channels, 1.5), rate, channels).expect("converted");
        let what = format!("{rate} Hz, {channels} channels");
        // Length within 1 ms of 1.5 s.
        assert!(
            (out.len() as i64 - 24_000).unsigned_abs() <= 16,
            "{what}: {} samples",
            out.len()
        );
        let middle = &out[1600..out.len() - 1600];
        let hz = frequency(middle);
        assert!((hz - TONE).abs() < 1.0, "{what}: {hz} Hz");
        let full = 20.0 * (f64::from(AMPLITUDE) / 2f64.sqrt()).log10();
        assert!(
            (decibels(middle) - full).abs() < 0.5,
            "{what}: level {}",
            decibels(middle)
        );
        // Neither the start nor the end is lost: the outermost 10 ms are as loud as the middle.
        for (end, edge) in [("start", &out[..160]), ("end", &out[out.len() - 160..])] {
            assert!(
                (decibels(edge) - full).abs() < 1.5,
                "{what}: {end} is {} dB, the tone is {full}",
                decibels(edge)
            );
        }
    }

    #[test]
    fn a_tone_keeps_pitch_level_and_length_at_every_rate_and_channel_count() {
        for rate in [8_000, 16_000, 22_050, 24_000, 44_100, 48_000, 96_000] {
            for channels in [1, 2, 6] {
                check(rate, channels);
            }
        }
    }

    #[test]
    fn a_click_near_each_edge_stays_where_it_was() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let frames = rate as usize; // one second
            let mut input = vec![0.0; frames];
            let at = [rate as usize / 100, frames - rate as usize / 100]; // 10 ms from each end
            for &n in &at {
                input[n..n + rate as usize / 2000].fill(0.8);
            }
            let out = to_engine_format(&input, rate, 1).expect("converted");
            for &n in &at {
                let expected = n as u64 * 16_000 / u64::from(rate);
                let from = expected.saturating_sub(80) as usize;
                let to = (from + 160).min(out.len());
                let peak = out[from..to].iter().fold(0.0f32, |m, s| m.max(s.abs()));
                assert!(
                    peak > 0.2,
                    "{rate} Hz: the click near {expected} is gone ({peak})"
                );
            }
        }
    }

    #[test]
    fn the_size_of_the_blocks_does_not_change_the_result() {
        for rate in [16_000, 22_050, 44_100, 48_000] {
            let input = tone(rate, 1, 0.73);
            let whole = to_engine_format(&input, rate, 1).expect("converted");
            for sizes in [&[441usize, 480, 512, 1][..], &[1], &[10_000], &[1023, 1025]] {
                let mut converter = Converter::new(rate, 1 << 20).expect("made");
                let mut at = 0;
                for size in sizes.iter().cycle() {
                    let end = (at + size).min(input.len());
                    converter.push(&input[at..end]).expect("pushed");
                    at = end;
                    if at == input.len() {
                        break;
                    }
                }
                assert_eq!(
                    converter.finish().expect("done"),
                    whole,
                    "{rate} Hz, {sizes:?}"
                );
            }
        }
    }

    #[test]
    fn short_and_empty_recordings_have_the_right_length() {
        for rate in [8_000, 44_100, 48_000] {
            for frames in [0usize, 1, 7, 100, 1023, 1024, 1025] {
                let out = to_engine_format(&vec![0.25; frames], rate, 1).expect("converted");
                let wanted = (frames as u64 * 16_000).div_ceil(u64::from(rate));
                assert_eq!(out.len() as u64, wanted, "{rate} Hz, {frames} frames");
            }
        }
    }

    #[test]
    fn a_long_recording_stops_growing_at_the_limit() {
        let mut converter = Converter::new(48_000, 16_000).expect("made");
        for _ in 0..30 {
            converter.push(&[0.1; 4800]).expect("pushed");
        }
        assert_eq!(converter.dropped(), 30 * 4800 - 48_000);
        assert_eq!(converter.finish().expect("done").len(), 16_000);
    }

    #[test]
    fn channels_are_mixed_from_the_first_two_and_odd_values_are_silenced() {
        let mut mono = Vec::new();
        mix_to_mono(&[0.5, 1.5], 1, &mut mono);
        mix_to_mono(&[0.2, 0.4, 0.6, 0.8], 2, &mut mono);
        mix_to_mono(&[0.2, 0.4, 0.9, 0.9, 0.3], 4, &mut mono); // the 0.3 is not a whole frame
        mix_to_mono(&[f32::NAN, f32::INFINITY], 2, &mut mono);
        let expected = [0.5, 1.5, 0.3, 0.7, 0.3, 0.0];
        assert!(
            mono.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6) && mono.len() == 6,
            "{mono:?}"
        );
        // Full scale is the limit of what comes out.
        let out = to_engine_format(&[2.0, -2.0], 16_000, 1).expect("converted");
        assert_eq!(out, [1.0, -1.0]);
    }

    #[test]
    fn a_rate_no_microphone_has_is_refused() {
        assert!(matches!(Converter::new(0, 1), Err(ConvertError::Rate(0))));
        assert!(matches!(
            Converter::new(2_000_000, 1),
            Err(ConvertError::Rate(_))
        ));
    }
}
