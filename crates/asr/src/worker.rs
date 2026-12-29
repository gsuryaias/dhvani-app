//! The speech thread. It owns the engine, loads it in the background and answers with events, so that nothing the
//! caller does here waits for a pack or a decode.
//!
//! Requests are handled one at a time, in order: a dictation sent while packs load is written when they have, and a
//! change of languages takes effect after the dictations already waiting. If the engine panics, the dictation that
//! caused it gets an error, the engine is thrown away and a new one is loaded. A panic's own message is still
//! printed unless the program called [`crate::quiet_panics`], which every program that uses this should.
//!
//! A panic in the caller's `report` is caught too: the thread goes on, and a dictation whose answer was not taken
//! is answered once more, with an error.
//!
//! There is no warm-up decode: right after loading, a first decode takes as long as any later one (measured:
//! plan/status/S1.md).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use dhvani_core::{AsrError, Lang, Recognizer, SessionId, SpeechOptions, Transcript, Utterance};

use crate::dictionary::NoEffect;
use crate::engine::Engine;

/// What the thread needs of an engine.
pub trait Speech: Recognizer + 'static {
    /// Loads and drops packs, as [`Engine::set_languages`] does.
    fn set_languages(&mut self, languages: &[Lang]) -> Result<(), AsrError>;
    /// The languages that can be used now.
    fn languages(&self) -> Vec<Lang>;
    /// The dictionary entries that change nothing, as [`Engine::dictionary_check`] says.
    fn dictionary_check(&self, entries: &[String]) -> Vec<(usize, NoEffect)>;
}

impl Speech for Engine {
    fn set_languages(&mut self, languages: &[Lang]) -> Result<(), AsrError> {
        Engine::set_languages(self, languages)
    }

    fn languages(&self) -> Vec<Lang> {
        Engine::languages(self)
    }

    fn dictionary_check(&self, entries: &[String]) -> Vec<(usize, NoEffect)> {
        Engine::dictionary_check(self, entries)
    }
}

/// What the thread reports, through the function given to [`Worker::start`].
#[derive(Clone, Debug, PartialEq)]
pub enum SpeechEvent {
    /// The answer to [`Worker::transcribe`]: the app passes it on as `Event::Transcribed`.
    Transcribed(SessionId, Result<Transcript, AsrError>),
    /// Sent after the first load, after every change of languages and after a reload. A language in `languages`
    /// is in use: only now does the app pass its pack's `Download(Ready)` on to the state machine. `error` says why
    /// one that was asked for is not there.
    Loaded {
        languages: Vec<Lang>,
        error: Option<AsrError>,
    },
    /// The answer to [`Worker::check_dictionary`]: which entries change nothing, by position. Empty as well when no
    /// language is loaded and nothing can be said.
    Dictionary(Vec<(usize, NoEffect)>),
    /// Sent before the answer to a dictation that listed languages no loaded pack serves: it was written without
    /// them. [`Worker::set_languages`] tries to load them again.
    LeftOut(SessionId, Vec<Lang>),
}

enum Request {
    Transcribe(Utterance, SpeechOptions),
    Languages(Vec<Lang>),
    Dictionary(Vec<String>),
}

/// The handle to the speech thread. Dropping it ends the thread after what it is doing, without waiting for it, and
/// what was queued behind that is not done.
pub struct Worker {
    // Declared before `requests`, so that it is set before the thread can see the channel close.
    abandon: Abandon,
    requests: Sender<Request>,
    thread: JoinHandle<()>,
}

/// Set when the handle is dropped with work perhaps still queued.
struct Abandon(Arc<AtomicBool>);

impl Drop for Abandon {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Worker {
    /// The real engine on the models in `folder`, loading `languages` straight away.
    pub fn for_folder(
        folder: PathBuf,
        languages: Vec<Lang>,
        report: impl Fn(SpeechEvent) + Send + 'static,
    ) -> std::io::Result<Worker> {
        Worker::start(move || Engine::open(&folder, &[]), languages, report)
    }

    /// Starts the thread. `open` makes an engine with no packs; it is called on the thread, and again after a
    /// panic or a failure to open. The error is the system refusing a thread.
    pub fn start<S: Speech>(
        open: impl Fn() -> Result<S, AsrError> + Send + 'static,
        languages: Vec<Lang>,
        report: impl Fn(SpeechEvent) + Send + 'static,
    ) -> std::io::Result<Worker> {
        let (requests, inbox) = mpsc::channel();
        let abandoned = Arc::new(AtomicBool::new(false));
        let abandon = Abandon(Arc::clone(&abandoned));
        let thread = std::thread::Builder::new()
            .name("dhvani-speech".into())
            .spawn(move || {
                let mut state = State {
                    open,
                    engine: None,
                    wanted: languages,
                    report,
                };
                state.run(&inbox, &abandoned);
            })?;
        Ok(Worker {
            abandon,
            requests,
            thread,
        })
    }

    /// Queues a dictation. The answer comes as [`SpeechEvent::Transcribed`].
    pub fn transcribe(&self, audio: Utterance, want: SpeechOptions) {
        self.send(Request::Transcribe(audio, want));
    }

    /// Queues a change of the loaded languages. The answer comes as [`SpeechEvent::Loaded`].
    pub fn set_languages(&self, languages: Vec<Lang>) {
        self.send(Request::Languages(languages));
    }

    /// Asks which of these entries the loaded packs would ignore. The answer comes as [`SpeechEvent::Dictionary`].
    pub fn check_dictionary(&self, entries: Vec<String>) {
        self.send(Request::Dictionary(entries));
    }

    fn send(&self, request: Request) {
        // The thread ends only when `requests` is dropped: it catches what the engine does.
        if self.requests.send(request).is_err() {
            tracing::error!("the speech thread is gone");
        }
    }

    /// Ends the thread and waits for it: what is queued is still done.
    pub fn finish(self) {
        let Worker {
            abandon,
            requests,
            thread,
        } = self;
        drop(requests);
        if thread.join().is_err() {
            tracing::error!("the speech thread ended with a panic");
        }
        drop(abandon);
    }
}

struct State<O, S, R> {
    open: O,
    engine: Option<S>,
    wanted: Vec<Lang>,
    report: R,
}

/// The error for a panic. Its message is left out: it could quote what was said.
fn crashed() -> AsrError {
    AsrError::Engine("the speech engine stopped unexpectedly".into())
}

impl<O, S, R> State<O, S, R>
where
    O: Fn() -> Result<S, AsrError>,
    S: Speech,
    R: Fn(SpeechEvent),
{
    fn run(&mut self, inbox: &Receiver<Request>, abandoned: &AtomicBool) {
        self.load();
        while let Ok(request) = inbox.recv() {
            if abandoned.load(Ordering::SeqCst) {
                return;
            }
            match request {
                Request::Transcribe(audio, want) => self.transcribe(&audio, &want),
                Request::Languages(languages) => {
                    self.wanted = languages;
                    self.load();
                }
                Request::Dictionary(entries) => self.check(&entries),
            }
        }
    }

    /// Brings the engine to the wanted languages, opening it first if there is none, and reports the result.
    fn load(&mut self) {
        let engine = self.engine.take();
        let loaded = catch_unwind(AssertUnwindSafe(|| {
            let mut engine = match engine {
                Some(engine) => engine,
                None => (self.open)()?,
            };
            let result = engine.set_languages(&self.wanted);
            Ok((engine, result.err()))
        }));
        let error = match loaded {
            Ok(Ok((engine, error))) => {
                self.engine = Some(engine);
                error
            }
            Ok(Err(error)) => Some(error),
            Err(_) => Some(crashed()),
        };
        self.tell(SpeechEvent::Loaded {
            languages: self.engine.as_ref().map_or_else(Vec::new, S::languages),
            error,
        });
    }

    /// Gives the caller an event. A panic there is caught, or nothing after it would be answered.
    fn tell(&self, event: SpeechEvent) {
        let dictation = match &event {
            SpeechEvent::Transcribed(id, _) => Some(*id),
            _ => None,
        };
        if catch_unwind(AssertUnwindSafe(|| (self.report)(event))).is_err() {
            tracing::error!("the function that takes the speech thread's events panicked");
            if let Some(id) = dictation {
                let lost = AsrError::Engine("the answer could not be taken".into());
                let again = SpeechEvent::Transcribed(id, Err(lost));
                drop(catch_unwind(AssertUnwindSafe(|| (self.report)(again))));
            }
        }
    }

    fn check(&self, entries: &[String]) {
        let ignored = self
            .engine
            .as_ref()
            .filter(|e| !e.languages().is_empty())
            .map(|engine| {
                catch_unwind(AssertUnwindSafe(|| engine.dictionary_check(entries)))
                    .unwrap_or_default()
            });
        self.tell(SpeechEvent::Dictionary(ignored.unwrap_or_default()));
    }

    fn transcribe(&mut self, audio: &Utterance, want: &SpeechOptions) {
        // An engine that could not be opened before is tried again: the files may be there by now.
        if self.engine.is_none() {
            self.load();
        }
        if want.forced.is_none()
            && let Some(engine) = &self.engine
        {
            let loaded = engine.languages();
            let missing = |lang: &Lang| !loaded.contains(lang);
            let left: Vec<Lang> = want.languages.iter().copied().filter(missing).collect();
            if !left.is_empty() {
                self.tell(SpeechEvent::LeftOut(audio.id, left));
            }
        }
        let (result, panicked) = match &self.engine {
            Some(engine) => {
                match catch_unwind(AssertUnwindSafe(|| engine.transcribe(audio, want))) {
                    Ok(result) => (result, false),
                    Err(_) => (Err(crashed()), true),
                }
            }
            None => (
                Err(AsrError::Engine("the speech engine is not loaded".into())),
                false,
            ),
        };
        // The answer goes out before the reload, so that nobody waits for that.
        self.tell(SpeechEvent::Transcribed(audio.id, result));
        if panicked {
            // Whatever the panic left half done goes with the engine.
            drop(catch_unwind(AssertUnwindSafe(|| self.engine = None)));
            self.load();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use dhvani_core::Timings;

    use super::*;

    /// An engine that writes nothing, takes its time, and panics when the recording is empty.
    struct Fake {
        languages: Vec<Lang>,
    }

    impl Recognizer for Fake {
        fn transcribe(&self, audio: &Utterance, _: &SpeechOptions) -> Result<Transcript, AsrError> {
            assert!(!audio.pcm.is_empty(), "what was said: a secret");
            // A sample takes a millisecond, so that a test can make a decode that is still running.
            std::thread::sleep(Duration::from_millis(audio.pcm.len() as u64));
            Ok(Transcript {
                segments: Vec::new(),
                timings: Timings {
                    detect: Duration::ZERO,
                    decode: Duration::from_millis(audio.id),
                },
            })
        }
    }

    impl Speech for Fake {
        fn set_languages(&mut self, languages: &[Lang]) -> Result<(), AsrError> {
            // Telugu's pack is the broken one.
            self.languages = languages
                .iter()
                .copied()
                .filter(|&l| l != Lang::TELUGU)
                .collect();
            if languages.contains(&Lang::TELUGU) {
                return Err(AsrError::NoPack(Lang::TELUGU));
            }
            Ok(())
        }

        fn languages(&self) -> Vec<Lang> {
            self.languages.clone()
        }

        fn dictionary_check(&self, entries: &[String]) -> Vec<(usize, NoEffect)> {
            let blank = |(at, e): (usize, &String)| e.is_empty().then_some((at, NoEffect::Blank));
            entries.iter().enumerate().filter_map(blank).collect()
        }
    }

    struct Run {
        worker: Worker,
        events: Receiver<SpeechEvent>,
        opened: Arc<AtomicUsize>,
    }

    /// A worker on fakes. Opening takes `slow`, and fails the first `failures` times.
    fn start(slow: Duration, failures: usize, languages: &[Lang]) -> Run {
        let opened = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&opened);
        let (send, events) = mpsc::channel();
        let worker = Worker::start(
            move || {
                std::thread::sleep(slow);
                if count.fetch_add(1, Ordering::SeqCst) < failures {
                    return Err(AsrError::ModelMissing { file: "x".into() });
                }
                Ok(Fake {
                    languages: Vec::new(),
                })
            },
            languages.to_vec(),
            move |event| drop(send.send(event)),
        )
        .expect("a thread");
        Run {
            worker,
            events,
            opened,
        }
    }

    impl Run {
        fn next(&self) -> SpeechEvent {
            self.events
                .recv_timeout(Duration::from_secs(5))
                .expect("an event")
        }

        fn say(&self, id: SessionId, samples: usize) {
            let audio = Utterance {
                id,
                pcm: vec![0.0; samples].into(),
            };
            self.worker.transcribe(audio, SpeechOptions::default());
        }

        fn answer(&self) -> (SessionId, Result<Transcript, AsrError>) {
            match self.next() {
                SpeechEvent::Transcribed(id, result) => (id, result),
                other => panic!("not an answer: {other:?}"),
            }
        }
    }

    fn loaded(languages: &[Lang], error: Option<AsrError>) -> SpeechEvent {
        SpeechEvent::Loaded {
            languages: languages.to_vec(),
            error,
        }
    }

    #[test]
    fn loading_and_asking_do_not_make_the_caller_wait() {
        let started = Instant::now();
        let run = start(Duration::from_millis(300), 0, &[Lang::ENGLISH]);
        run.say(1, 10);
        run.say(2, 10);
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "{:?}",
            started.elapsed()
        );
        // The language is announced before anything is written, and the answers come in order.
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        assert_eq!(run.answer().0, 1);
        assert_eq!(run.answer().0, 2);
        assert_eq!(run.opened.load(Ordering::SeqCst), 1);
        run.worker.finish();
    }

    #[test]
    fn a_panic_gives_an_error_and_a_new_engine() {
        let run = start(Duration::ZERO, 0, &[Lang::ENGLISH]);
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        run.say(7, 0);
        let (id, result) = run.answer();
        assert_eq!(id, 7);
        let error = result.expect_err("it panicked");
        assert!(
            !format!("{error} {error:?}").contains("secret"),
            "{error:?}"
        );
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        assert_eq!(run.opened.load(Ordering::SeqCst), 2);
        run.say(8, 10);
        assert!(run.answer().1.is_ok(), "the next dictation works");
        run.worker.finish();
    }

    #[test]
    fn dropping_the_handle_leaves_what_is_queued() {
        let run = start(Duration::ZERO, 0, &[Lang::ENGLISH]);
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        for id in 1..=20 {
            run.say(id, 100);
        }
        let Run { worker, events, .. } = run;
        let dropped = Instant::now();
        drop(worker);
        assert!(dropped.elapsed() < Duration::from_millis(50), "drop waited");
        // The channel closes when the thread ends: at most the decode that had begun is answered.
        let mut answered = 0;
        while events.recv_timeout(Duration::from_secs(5)).is_ok() {
            answered += 1;
        }
        assert!(answered <= 1, "{answered} answered after the drop");
    }

    #[test]
    fn the_dictionary_is_checked_against_the_loaded_packs() {
        let run = start(Duration::ZERO, 0, &[Lang::ENGLISH]);
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        run.worker.check_dictionary(vec!["a".into(), String::new()]);
        assert_eq!(
            run.next(),
            SpeechEvent::Dictionary(vec![(1, NoEffect::Blank)])
        );
        run.worker.finish();
    }

    #[test]
    fn languages_are_added_and_dropped_while_running() {
        let run = start(Duration::ZERO, 0, &[Lang::ENGLISH]);
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        run.worker.set_languages(vec![Lang::ENGLISH, Lang::HINDI]);
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH, Lang::HINDI], None));
        run.worker.set_languages(vec![Lang::HINDI, Lang::TELUGU]);
        let failed = Some(AsrError::NoPack(Lang::TELUGU));
        assert_eq!(run.next(), loaded(&[Lang::HINDI], failed));
        assert_eq!(run.opened.load(Ordering::SeqCst), 1, "the engine is kept");
        run.worker.finish();
    }

    #[test]
    fn a_listed_language_with_no_pack_is_named_before_the_answer() {
        let run = start(Duration::ZERO, 0, &[Lang::ENGLISH, Lang::TELUGU]);
        let failed = Some(AsrError::NoPack(Lang::TELUGU));
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], failed));
        let audio = |id| Utterance {
            id,
            pcm: vec![0.0; 10].into(),
        };
        let want = SpeechOptions {
            languages: vec![Lang::ENGLISH, Lang::TELUGU],
            ..SpeechOptions::default()
        };
        run.worker.transcribe(audio(1), want.clone());
        assert_eq!(run.next(), SpeechEvent::LeftOut(1, vec![Lang::TELUGU]));
        assert_eq!(run.answer().0, 1);
        // A forced language has its own error, and no list to leave one out of.
        let forced = SpeechOptions {
            forced: Some(Lang::ENGLISH),
            ..want
        };
        run.worker.transcribe(audio(2), forced);
        assert_eq!(run.answer().0, 2);
        run.worker.finish();
    }

    #[test]
    fn a_report_that_panics_does_not_end_the_thread() {
        let (send, events) = mpsc::channel();
        let worker = Worker::start(
            || {
                Ok(Fake {
                    languages: Vec::new(),
                })
            },
            vec![Lang::ENGLISH],
            move |event| {
                let fails = matches!(
                    &event,
                    SpeechEvent::Loaded { .. } | SpeechEvent::Transcribed(1, Ok(_))
                );
                drop(send.send(event));
                assert!(!fails, "the caller's own mistake");
            },
        )
        .expect("a thread");
        for id in 1..=2 {
            let audio = Utterance {
                id,
                pcm: vec![0.0; 10].into(),
            };
            worker.transcribe(audio, SpeechOptions::default());
        }
        worker.finish();
        let answers: Vec<(SessionId, bool)> = events
            .iter()
            .filter_map(|event| match event {
                SpeechEvent::Transcribed(id, result) => Some((id, result.is_ok())),
                _ => None,
            })
            .collect();
        // The first answer was not taken and comes again as an error; the second is untouched.
        assert_eq!(answers, [(1, true), (1, false), (2, true)]);
    }

    #[test]
    fn an_engine_that_cannot_open_is_tried_again() {
        let run = start(Duration::ZERO, 2, &[Lang::ENGLISH]);
        let missing = || Some(AsrError::ModelMissing { file: "x".into() });
        assert_eq!(run.next(), loaded(&[], missing()));
        // A dictation tries once more, says what is wrong, and is answered.
        run.say(1, 10);
        assert_eq!(run.next(), loaded(&[], missing()));
        assert!(run.answer().1.is_err());
        run.say(2, 10);
        assert_eq!(run.next(), loaded(&[Lang::ENGLISH], None));
        assert!(run.answer().1.is_ok());
        run.worker.finish();
    }
}
