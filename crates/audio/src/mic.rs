//! The microphone behind [`dhvani_core::Mic`]: a worker thread around the session logic. Calls only queue a
//! command, so the main thread never waits for the audio system. While nothing is recording the thread sleeps.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dhvani_core::{Event, EventSender, Mic, MicChoice, MicError, SessionId};

use crate::cpal_backend::Cpal;
use crate::guarded::Guarded;
use crate::recorder::{Recorder, Stats};
use crate::source::Backend;
use crate::wav::{Pace, WavBackend, WavError};

/// How often the rings are emptied while something is open.
const TICK: Duration = Duration::from_millis(10);

enum Command {
    Choose(MicChoice),
    Start(SessionId),
    Stop(SessionId, Instant),
    Cancel(SessionId),
    Quit,
}

/// A microphone: the real one, a WAV file, or any other [`Backend`].
pub struct CaptureMic {
    /// None when the worker thread could not be started.
    commands: Option<Sender<Command>>,
    events: EventSender,
    stats: Arc<Mutex<Stats>>,
}

impl CaptureMic {
    /// The microphones of this machine. Nothing is opened until `start`.
    pub fn real(events: EventSender) -> CaptureMic {
        CaptureMic::with_backend(events, Guarded::new(Cpal))
    }

    /// A stand-in that plays WAV files: the first `start` plays the first file, the next the second, and the
    /// last one repeats. It goes through the same ring, mixing and conversion as the real microphone.
    pub fn wav(events: EventSender, files: &[PathBuf], pace: Pace) -> Result<CaptureMic, WavError> {
        Ok(CaptureMic::with_backend(
            events,
            WavBackend::load(files, pace)?,
        ))
    }

    pub fn with_backend(events: EventSender, backend: impl Backend + 'static) -> CaptureMic {
        let stats = Arc::new(Mutex::new(Stats::default()));
        let (commands, queue) = mpsc::channel();
        let (sender, shared) = (events.clone(), stats.clone());
        // The recorder is made on its thread: the streams it will hold never leave it.
        let spawned = std::thread::Builder::new()
            .name("dhvani-audio".into())
            .spawn(move || work(&queue, Recorder::new(backend, sender, shared)));
        let commands = match spawned {
            Ok(_) => Some(commands),
            Err(e) => {
                tracing::error!(error = %e, "the audio thread could not be started");
                None
            }
        };
        CaptureMic {
            commands,
            events,
            stats,
        }
    }

    pub fn stats(&self) -> Stats {
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, command: Command) -> bool {
        self.commands
            .as_ref()
            .is_some_and(|commands| commands.send(command).is_ok())
    }
}

impl Mic for CaptureMic {
    fn choose(&mut self, choice: &MicChoice) {
        self.send(Command::Choose(choice.clone()));
    }

    fn start(&mut self, id: SessionId) {
        if !self.send(Command::Start(id)) {
            let error = MicError::Failed("the audio thread is not running".into());
            (self.events)(Event::MicLost(id, error, None));
        }
    }

    fn stop(&mut self, id: SessionId) {
        self.send(Command::Stop(id, Instant::now()));
    }

    fn cancel(&mut self, id: SessionId) {
        self.send(Command::Cancel(id));
    }
}

/// Closes the microphone without waiting for the thread.
impl Drop for CaptureMic {
    fn drop(&mut self) {
        self.send(Command::Quit);
    }
}

fn work<B: Backend>(queue: &Receiver<Command>, mut recorder: Recorder<B>) {
    loop {
        let next = if recorder.is_idle() {
            queue.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            queue.recv_timeout(TICK)
        };
        // All that is queued is taken before the tick, so that a cancel and a start in a row keep one stream.
        let commands: Vec<Command> = match next {
            Ok(first) => std::iter::once(first).chain(queue.try_iter()).collect(),
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if commands.iter().any(|c| matches!(c, Command::Quit)) {
            return;
        }
        turn(&mut recorder, commands);
    }
}

/// Obeys what was queued, then looks at the streams.
fn turn<B: Backend>(recorder: &mut Recorder<B>, commands: Vec<Command>) {
    for command in commands {
        guarded(recorder, |recorder| match command {
            Command::Choose(choice) => recorder.choose(choice),
            // The time now, not of the call, so that a stream does not look stalled because the command
            // waited. `stop` keeps the call's time, which is when the key came up.
            Command::Start(id) => recorder.start(id, Instant::now()),
            Command::Stop(id, at) => recorder.stop(id, at),
            Command::Cancel(id) => recorder.cancel(id),
            Command::Quit => {}
        });
    }
    guarded(recorder, |recorder| recorder.tick(Instant::now()));
}

/// A panic ends what was recording, and nothing else: what was queued behind it is still obeyed.
fn guarded<B: Backend>(recorder: &mut Recorder<B>, step: impl FnOnce(&mut Recorder<B>)) {
    if catch_unwind(AssertUnwindSafe(|| step(recorder))).is_err() {
        recorder.abandon(MicError::Failed("the audio thread failed".into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A source whose opening breaks the program.
    struct Panics;

    impl Backend for Panics {
        fn resolve(&mut self, _: &MicChoice, _: Instant) -> Result<String, MicError> {
            Ok("x".into())
        }
        fn open(
            &mut self,
            _: &str,
            _: Instant,
        ) -> Result<Box<dyn crate::source::Capture>, MicError> {
            panic!("boom");
        }
    }

    #[test]
    fn a_panic_on_the_audio_thread_becomes_a_lost_microphone_and_the_thread_carries_on() {
        let (send, events) = mpsc::channel();
        let sender: EventSender = Arc::new(move |e| {
            let _ = send.send(e);
        });
        let mut mic = CaptureMic::with_backend(sender, Panics);
        for id in [1, 2] {
            mic.start(id);
            let event = events.recv_timeout(Duration::from_secs(5)).expect("an end");
            assert!(
                matches!(event, Event::MicLost(got, MicError::Failed(_), None) if got == id),
                "{event:?}"
            );
        }
    }

    #[test]
    fn what_is_queued_behind_a_panic_still_ends() {
        let (send, events) = mpsc::channel();
        let sender: EventSender = Arc::new(move |e| {
            let _ = send.send(e);
        });
        let mut recorder = Recorder::new(Panics, sender, Arc::default());
        turn(&mut recorder, vec![Command::Start(1), Command::Start(2)]);
        let ended: Vec<SessionId> = events
            .try_iter()
            .filter_map(|e| match e {
                Event::MicLost(id, ..) => Some(id),
                _ => None,
            })
            .collect();
        assert_eq!(ended, [1, 2]);
        assert!(recorder.is_idle());
    }
}
