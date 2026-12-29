//! The real microphone, with cpal: the calls that list and open devices. They run on threads of their own
//! (`guarded`), because any of them can take seconds or hang. Dropping a stream puts out the recording light.
//!
//! The rate and channels the device already has are asked for, so that other programs are not disturbed. cpal may
//! still set the sample format the hardware uses.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use dhvani_core::MicError;

use crate::device::Microphone;
use crate::guarded::{Opened, Sound};
use crate::ring::{Tap, ring};
use crate::source::Format;

/// How long cpal may wait for the device to change its sample rate. It limits nothing else about opening.
const RATE_TIMEOUT: Duration = Duration::from_secs(2);

/// The system as cpal shows it. Any of these calls may hang; `guarded` keeps that away from the worker.
pub(crate) struct Cpal;

impl Sound for Cpal {
    fn list(&self) -> Result<Vec<Microphone>, MicError> {
        crate::device::scan(false)
    }

    fn open(&self, id: &str, reports: &Arc<Reports>) -> Result<Opened, MicError> {
        open_stream(id, reports)
    }
}

/// Opens and starts the device.
fn open_stream(key: &str, reports: &Arc<Reports>) -> Result<Opened, MicError> {
    let id: cpal::DeviceId = key.parse().map_err(error)?;
    let device = cpal::default_host()
        .device_by_id(&id)
        .ok_or(MicError::Disconnected)?;
    let config = device.default_input_config().map_err(error)?;
    let format = Format {
        rate: config.sample_rate(),
        channels: config.channels(),
    };
    let sample_format = config.sample_format();
    let (tap, drain) = ring(format.rate, format.channels);
    let config: StreamConfig = config.into();
    let stream = match sample_format {
        SampleFormat::F32 => build::<f32>(&device, config, tap, reports),
        SampleFormat::F64 => build::<f64>(&device, config, tap, reports),
        SampleFormat::I8 => build::<i8>(&device, config, tap, reports),
        SampleFormat::I16 => build::<i16>(&device, config, tap, reports),
        SampleFormat::I24 => build::<cpal::I24>(&device, config, tap, reports),
        SampleFormat::I32 => build::<i32>(&device, config, tap, reports),
        SampleFormat::I64 => build::<i64>(&device, config, tap, reports),
        SampleFormat::U8 => build::<u8>(&device, config, tap, reports),
        SampleFormat::U16 => build::<u16>(&device, config, tap, reports),
        SampleFormat::U24 => build::<cpal::U24>(&device, config, tap, reports),
        SampleFormat::U32 => build::<u32>(&device, config, tap, reports),
        SampleFormat::U64 => build::<u64>(&device, config, tap, reports),
        other => {
            return Err(MicError::Failed(format!(
                "sample format {other} is unknown"
            )));
        }
    }
    .map_err(error)?;
    stream.play().map_err(error)?;
    Ok(Opened {
        format,
        drain,
        handle: Box::new(stream),
    })
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    mut tap: Tap,
    reports: &Arc<Reports>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let reports = reports.clone();
    device.build_input_stream(
        config,
        // On the audio thread: it stores one number and copies into the ring.
        {
            let reports = reports.clone();
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let time = info.timestamp();
                reports.late(time.callback.duration_since(time.capture));
                tap.write(data);
            }
        },
        // May run on the audio thread too, so it only stores numbers.
        move |e: cpal::Error| reports.take(e.kind()),
        Some(RATE_TIMEOUT),
    )
}

/// What the stream's error callback leaves behind: a count of dropouts, and the first thing that ended it.
#[derive(Default)]
pub(crate) struct Reports {
    pub(crate) glitches: AtomicU64,
    ended: AtomicU8,
    /// From the sound reaching the device to its samples reaching the program, in microseconds.
    pub(crate) delay_us: AtomicU64,
}

const DENIED: u8 = 1;
const DISCONNECTED: u8 = 2;
const BROKEN: u8 = 3;

impl Reports {
    fn late(&self, delay: Duration) {
        let us = u64::try_from(delay.as_micros()).unwrap_or(u64::MAX);
        self.delay_us.store(us, Ordering::Relaxed);
    }

    fn take(&self, kind: ErrorKind) {
        let ended = match kind {
            ErrorKind::Xrun => {
                self.glitches.fetch_add(1, Ordering::Relaxed);
                return;
            }
            // The stream carries on: finish on this device and use the new one next time.
            ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied => return,
            ErrorKind::PermissionDenied => DENIED,
            // Unplugged, or the device changed its sample rate under the stream.
            ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => DISCONNECTED,
            _ => BROKEN,
        };
        // The first one is the cause; what follows are its effects.
        let _ = self
            .ended
            .compare_exchange(0, ended, Ordering::Relaxed, Ordering::Relaxed);
    }

    pub(crate) fn trouble(&self) -> Option<MicError> {
        match self.ended.load(Ordering::Relaxed) {
            0 => None,
            DENIED => Some(MicError::Denied),
            DISCONNECTED => Some(MicError::Disconnected),
            _ => Some(MicError::Failed(
                "the audio system reported an error".into(),
            )),
        }
    }
}

/// A cpal failure as the rest of the app knows it. Only the kind is kept: the message can name a device.
pub(crate) fn error(e: cpal::Error) -> MicError {
    match e.kind() {
        ErrorKind::PermissionDenied => MicError::Denied,
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => MicError::Disconnected,
        kind => MicError::Failed(kind.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::guarded::Guarded;
    use crate::source::Backend;

    fn after(kinds: &[ErrorKind]) -> (Option<MicError>, u64) {
        let reports = Reports::default();
        for &kind in kinds {
            reports.take(kind);
        }
        (reports.trouble(), reports.glitches.load(Ordering::Relaxed))
    }

    /// The only opening a test may do: of a device that is not there, so no microphone is touched.
    #[test]
    fn a_device_that_is_not_there_fails_without_the_caller_waiting() {
        let mut capture = Guarded::new(Cpal)
            .open("coreaudio:no such device", Instant::now())
            .expect("on its way");
        let deadline = Instant::now() + Duration::from_secs(10);
        let trouble = loop {
            assert_eq!(capture.format(), None);
            if let Some(trouble) = capture.trouble() {
                break trouble;
            }
            assert!(Instant::now() < deadline, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            matches!(trouble, MicError::Disconnected | MicError::Failed(_)),
            "{trouble:?}"
        );
    }

    #[test]
    fn what_the_stream_reports_becomes_the_right_trouble() {
        assert_eq!(after(&[]), (None, 0));
        assert_eq!(after(&[ErrorKind::Xrun, ErrorKind::Xrun]), (None, 2));
        assert_eq!(after(&[ErrorKind::DeviceChanged]), (None, 0));
        for gone in [ErrorKind::DeviceNotAvailable, ErrorKind::StreamInvalidated] {
            assert_eq!(after(&[gone]).0, Some(MicError::Disconnected));
        }
        assert_eq!(
            after(&[ErrorKind::PermissionDenied]).0,
            Some(MicError::Denied)
        );
        assert_eq!(
            after(&[ErrorKind::DeviceNotAvailable, ErrorKind::BackendError]).0,
            Some(MicError::Disconnected)
        );
        assert!(matches!(
            after(&[ErrorKind::BackendError]).0,
            Some(MicError::Failed(_))
        ));
    }

    /// `MicError::Failed` is printed in `Debug` and in logs, and a device name such as "Somebody's AirPods" holds a
    /// person's name. So no text from the audio system may get into it, whatever kind of failure it was.
    #[test]
    fn no_device_name_or_id_gets_into_a_microphone_error() {
        use ErrorKind::*;
        let name = "Zyzzyva's AirPods";
        let clean = |error: MicError| {
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains("Zyzzyva"), "leaked: {shown}");
        };
        for kind in [
            DeviceBusy,
            DeviceChanged,
            DeviceNotAvailable,
            HostUnavailable,
            InvalidInput,
            PermissionDenied,
            RealtimeDenied,
            ResourceExhausted,
            StreamInvalidated,
            UnsupportedConfig,
            UnsupportedOperation,
            Xrun,
            BackendError,
            Other,
        ] {
            clean(error(cpal::Error::with_message(
                kind,
                format!("{name} broke"),
            )));
            let reports = Reports::default();
            reports.take(kind);
            reports.trouble().into_iter().for_each(clean);
        }
        // An id that cannot be read is quoted in cpal's own message.
        let unreadable = name.parse::<cpal::DeviceId>().expect_err("no host in it");
        assert!(unreadable.to_string().contains("Zyzzyva"), "{unreadable}");
        clean(error(unreadable));
        assert_eq!(
            error(cpal::Error::new(ErrorKind::PermissionDenied)),
            MicError::Denied
        );
    }
}
