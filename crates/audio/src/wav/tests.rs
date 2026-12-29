//! The WAV microphone through the real `Mic` interface, and its pace with invented times.

use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use dhvani_core::{Event, EventSender, Mic, MicError};

use super::*;
use crate::CaptureMic;

/// A 16-bit WAV with a 1 kHz tone, or silence when `amplitude` is zero.
fn tone(folder: &Path, name: &str, rate: u32, channels: u16, ms: u32, amplitude: f32) -> PathBuf {
    let path = folder.join(name);
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("created");
    for n in 0..rate * ms / 1000 {
        let phase = f64::from(n) * 1000.0 * std::f64::consts::TAU / f64::from(rate);
        for _ in 0..channels {
            writer
                .write_sample((f64::from(amplitude) * 32767.0 * phase.sin()) as i16)
                .expect("written");
        }
    }
    writer.finalize().expect("closed");
    path
}

/// A folder that is removed when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("dhvani-wav-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).expect("folder");
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn mic(files: &[PathBuf], pace: Pace) -> (CaptureMic, Receiver<Event>) {
    let (send, events) = mpsc::channel();
    let sender: EventSender = Arc::new(move |e| {
        let _ = send.send(e);
    });
    (
        CaptureMic::wav(sender, files, pace).expect("loaded"),
        events,
    )
}

/// Waits for the end of `id` and gives its samples.
fn heard(events: &Receiver<Event>, id: u64) -> usize {
    loop {
        match events
            .recv_timeout(Duration::from_secs(10))
            .expect("an event")
        {
            Event::Heard(u) if u.id == id => return u.pcm.len(),
            Event::MicLost(..) => panic!("lost"),
            _ => {}
        }
    }
}

#[test]
fn fast_delivers_the_whole_file_however_soon_stop_comes() {
    let folder = Folder::new("fast");
    let first = tone(&folder.0, "a.wav", 48_000, 2, 1500, 0.5);
    let second = tone(&folder.0, "b.wav", 8_000, 1, 700, 0.5);
    let (mut mic, events) = mic(&[first, second], Pace::Fast);
    mic.start(1);
    mic.stop(1);
    assert_eq!(heard(&events, 1), 24_000);
    // The next recording plays the next file, and the last one repeats.
    for id in [2, 3] {
        mic.start(id);
        mic.stop(id);
        assert_eq!(heard(&events, id), 11_200);
    }
    assert_eq!(
        mic.stats().counters.lost_samples,
        0,
        "a long file does not overflow the ring"
    );
}

#[test]
fn a_long_file_and_a_silent_one_arrive_whole() {
    let folder = Folder::new("long");
    let long = tone(&folder.0, "long.wav", 16_000, 1, 12_000, 0.5);
    let silent = tone(&folder.0, "silent.wav", 44_100, 1, 1000, 0.0);
    let (mut mic, events) = mic(&[long, silent], Pace::Fast);
    mic.start(1);
    mic.stop(1);
    assert_eq!(heard(&events, 1), 192_000);
    mic.start(2);
    mic.stop(2);
    // Silence is not a missing permission here.
    assert_eq!(heard(&events, 2), 16_000);
}

#[test]
fn a_cancelled_wav_recording_says_nothing() {
    let folder = Folder::new("cancel");
    let file = tone(&folder.0, "a.wav", 16_000, 1, 500, 0.5);
    let (mut mic, events) = mic(&[file], Pace::Fast);
    mic.start(1);
    mic.cancel(1);
    mic.start(2);
    mic.stop(2);
    loop {
        match events
            .recv_timeout(Duration::from_secs(10))
            .expect("an event")
        {
            Event::Heard(u) => {
                assert_eq!(u.id, 2);
                break;
            }
            Event::MicLive(id) | Event::MicLevel(id, _) => assert!(id >= 1),
            Event::MicLost(id, MicError::Failed(_), _) => panic!("{id} failed"),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn real_time_plays_as_fast_as_a_microphone_and_then_silence() {
    let folder = Folder::new("real");
    let file = tone(&folder.0, "a.wav", 48_000, 1, 200, 0.5);
    let mut backend = WavBackend::load(&[file], Pace::RealTime).expect("loaded");
    let start = Instant::now();
    let mut capture = backend.open("x", start).expect("opened");
    let mut got = Vec::new();
    let mut read = |ms: u64, got: &mut Vec<f32>| {
        while capture.read(start + Duration::from_millis(ms), got) {}
        got.len()
    };
    assert_eq!(read(0, &mut got), 0);
    assert_eq!(read(10, &mut got), 480);
    assert_eq!(read(150, &mut got), 7_200);
    // The file is 0.2 s; after it comes silence, as from a microphone in a quiet room.
    assert_eq!(read(2_500, &mut got), 120_000);
    assert!(got[..9_600].iter().any(|&s| s.abs() > 0.4));
    assert!(got[9_600..].iter().all(|&s| s == 0.0));
}

#[test]
fn files_that_cannot_play_are_refused() {
    let folder = Folder::new("bad");
    let empty = tone(&folder.0, "empty.wav", 16_000, 1, 0, 0.5);
    let garbage = folder.0.join("garbage.wav");
    std::fs::write(&garbage, "not sound").expect("written");
    for file in [empty, garbage, folder.0.join("missing.wav")] {
        let Err(error) = WavBackend::load(std::slice::from_ref(&file), Pace::Fast) else {
            panic!("accepted {}", file.display());
        };
        // Only the name of the file, not where it is.
        assert!(!error.to_string().contains("dhvani-wav-"), "{error}");
    }
    assert!(matches!(
        WavBackend::load(&[], Pace::Fast),
        Err(WavError::None)
    ));
}
