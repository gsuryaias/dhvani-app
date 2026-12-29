//! `convert` and `wav-mic`: the microphone's path for sound, without a microphone. The pipeline checks use them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dhvani_audio::{CaptureMic, Pace, WavClip, to_engine_format};
use dhvani_core::{Event, Mic, Utterance};

use super::{lost, queue, wait_for};
use crate::common::{Failure, say};

/// 16 kHz mono 16-bit, the form every recording is kept in. Written whole or not at all.
pub(super) fn write_wav(path: &Path, samples: &[f32]) -> Result<(), Failure> {
    let failed = |e: hound::Error| Failure::Failed(format!("{}: {e}", super::shown(path)));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: Utterance::SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let part = path.with_extension("part");
    let mut writer = hound::WavWriter::create(&part, spec).map_err(failed)?;
    for &sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        writer.write_sample(value).map_err(failed)?;
    }
    writer.finalize().map_err(failed)?;
    std::fs::rename(&part, path)?;
    Ok(())
}

fn seconds(samples: usize) -> f64 {
    samples as f64 / f64::from(Utterance::SAMPLE_RATE)
}

pub(super) fn convert(input: &Path, output: &Path) -> Result<(), Failure> {
    let clip = WavClip::read(input).map_err(|e| Failure::Failed(e.to_string()))?;
    let out = to_engine_format(&clip.samples, clip.format.rate, clip.format.channels)
        .map_err(|e| Failure::Failed(e.to_string()))?;
    write_wav(output, &out)?;
    say(format!(
        "{} Hz, {} channels -> 16000 Hz mono, {:.3} s",
        clip.format.rate,
        clip.format.channels,
        seconds(out.len())
    ))
}

pub(super) fn wav_mic(input: &Path, output: &Path, fast: bool, hold: f64) -> Result<(), Failure> {
    if !(0.0..=600.0).contains(&hold) {
        return Err(Failure::Usage("--hold is from 0 to 600".into()));
    }
    let (sender, events) = queue();
    let pace = if fast { Pace::Fast } else { Pace::RealTime };
    let files = [PathBuf::from(input)];
    let mut mic =
        CaptureMic::wav(sender, &files, pace).map_err(|e| Failure::Failed(e.to_string()))?;
    let pressed = Instant::now();
    mic.start(1);
    std::thread::sleep(Duration::from_secs_f64(hold));
    mic.stop(1);
    let mut live = None;
    let mut levels = 0u32;
    let audio = wait_for(&events, |event| match event {
        Event::MicLive(1) => {
            live = Some(pressed.elapsed());
            None
        }
        Event::MicLevel(1, _) => {
            levels += 1;
            None
        }
        Event::Heard(audio) => Some(Ok(audio.pcm)),
        Event::MicLost(_, error, _) => Some(Err(lost(&error))),
        _ => None,
    })??;
    write_wav(output, &audio)?;
    say(format!(
        "heard {:.3} s; live {}; {levels} levels",
        seconds(audio.len()),
        if live.is_some() { "yes" } else { "no" }
    ))
}
