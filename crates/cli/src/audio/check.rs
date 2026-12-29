//! `mics` and `mic-check`.

use std::time::{Duration, Instant};

use dhvani_audio::{CaptureMic, Microphone, microphones, pick};
use dhvani_core::{Event, Mic, MicChoice};

use super::{confirm, lost, loudness, queue, wait_for, wait_heard};
use crate::common::{Failure, say};

pub(super) fn choice(device: Option<String>) -> MicChoice {
    device.map_or(MicChoice::Auto, MicChoice::Device)
}

/// The microphones present. Listing reads properties only.
fn present() -> Result<Vec<Microphone>, Failure> {
    let present = microphones().map_err(|e| lost(&e))?;
    if present.is_empty() {
        return Err(Failure::Blocked("no microphone was found".into()));
    }
    Ok(present)
}

/// The one `choice` means, as "name (how it is connected)".
pub(super) fn describe(choice: &MicChoice) -> Result<String, Failure> {
    let present = present()?;
    let used =
        pick(&present, choice).ok_or_else(|| Failure::Blocked("no microphone was found".into()))?;
    let missing = matches!(choice, MicChoice::Device(id) if *id != used.id);
    Ok(format!(
        "{} ({}){}",
        used.name,
        used.transport.label(),
        if missing {
            ". The one asked for is not there, so this is what auto picks"
        } else {
            ""
        }
    ))
}

pub(super) fn mics() -> Result<(), Failure> {
    let present = present()?;
    let auto = pick(&present, &MicChoice::Auto).map(|mic| mic.id.clone());
    for mic in &present {
        let mut marks = Vec::new();
        if mic.is_default {
            marks.push("system default");
        }
        if auto.as_ref() == Some(&mic.id) {
            marks.push("auto uses this");
        }
        say(format!(
            "{}\n    {}{}{}\n    id {}",
            mic.name,
            mic.transport.label(),
            if marks.is_empty() { "" } else { ", " },
            marks.join(", "),
            mic.id
        ))?;
    }
    Ok(())
}

/// What one opening showed.
struct Opening {
    live: Duration,
    peak: f64,
    rms: f64,
    seconds: f64,
}

pub(super) fn mic_check(device: Option<String>, times: u32, seconds: f64) -> Result<(), Failure> {
    if !(0.1..=60.0).contains(&seconds) {
        return Err(Failure::Usage("--seconds is from 0.1 to 60".into()));
    }
    let choice = choice(device);
    let name = describe(&choice)?;
    confirm(&format!(
        "This opens the microphone {times} times, {seconds} s each: {name}.\n\
         Say something now and then. Nothing is saved."
    ))?;

    let (sender, events) = queue();
    let mut mic = CaptureMic::real(sender);
    mic.choose(&choice);
    say("  #   live ms   rate Hz  channels   heard s   peak dBFS   rms dBFS")?;
    let mut openings = Vec::new();
    for id in 1..=u64::from(times) {
        let pressed = Instant::now();
        mic.start(id);
        let live = wait_for(&events, |event| match event {
            Event::MicLive(got) if got == id => Some(Ok(pressed.elapsed())),
            Event::MicLost(got, error, _) if got == id => Some(Err(lost(&error))),
            _ => None,
        })??;
        std::thread::sleep(Duration::from_secs_f64(seconds));
        mic.stop(id);
        let audio = wait_heard(&events, id)?;
        let (peak, rms) = loudness(&audio);
        let format = mic.stats().format;
        let opening = Opening {
            live,
            peak,
            rms,
            seconds: audio.len() as f64 / 16_000.0,
        };
        say(format!(
            "{id:>3}   {:>7}   {:>7}  {:>8}   {:>7.2}   {:>9.1}   {:>8.1}",
            opening.live.as_millis(),
            format.map_or(0, |f| f.rate),
            format.map_or(0, |f| f.channels),
            opening.seconds,
            opening.peak,
            opening.rms,
        ))?;
        openings.push(opening);
        // Time for the system to close the device, so that each opening starts from closed.
        std::thread::sleep(Duration::from_millis(500));
    }

    let mut live: Vec<u128> = openings.iter().map(|o| o.live.as_millis()).collect();
    let first = live.first().copied().unwrap_or(0);
    live.sort_unstable();
    let loudest = openings
        .iter()
        .fold(f64::NEG_INFINITY, |m, o| m.max(o.peak));
    let counters = mic.stats().counters;
    say(format!(
        "live after: first {first} ms, median {} ms, fastest {} ms, slowest {} ms\n\
         loudest peak {loudest:.1} dBFS; samples lost {}; dropouts {}",
        live[live.len() / 2],
        live[0],
        live[live.len() - 1],
        counters.lost_samples,
        counters.glitches,
    ))?;
    if openings.iter().any(|o| o.rms == f64::NEG_INFINITY) {
        return Err(Failure::Failed("some openings gave no sound at all".into()));
    }
    Ok(())
}
