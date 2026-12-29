use std::sync::Arc;

use super::{
    EventQueue, FakeClock, FakeHotkeys, FakeInserter, FakeMic, FakeOverlay, FakeRecognizer,
};
use crate::{Effect, Event, Hotkeys, Inserter, Mic, Overlay, Recognizer};

/// All the fakes around one queue, and the app's share of the work: [`Rig::carry_out`] does with effects what
/// the app does.
pub struct Rig {
    pub events: EventQueue,
    pub clock: FakeClock,
    pub mic: FakeMic,
    pub recognizer: Arc<FakeRecognizer>,
    pub inserter: FakeInserter,
    pub hotkeys: FakeHotkeys,
    pub overlay: FakeOverlay,
}

impl Default for Rig {
    fn default() -> Rig {
        let events = EventQueue::new();
        Rig {
            clock: FakeClock::new(),
            mic: FakeMic::new(events.sender()),
            recognizer: Arc::new(FakeRecognizer::new()),
            inserter: FakeInserter::new(events.sender()),
            hotkeys: FakeHotkeys::new(events.sender()),
            overlay: FakeOverlay::new(),
            events,
        }
    }
}

impl Rig {
    pub fn new() -> Rig {
        Rig::default()
    }

    /// Carries out one batch of effects, then lets the inserter have its turn, as the app's main loop does.
    pub fn carry_out(&mut self, effects: impl IntoIterator<Item = Effect>) {
        for effect in effects {
            match effect {
                Effect::StartMic(id) => self.mic.start(id),
                Effect::StopMic(id) => self.mic.stop(id),
                Effect::CancelMic(id) => self.mic.cancel(id),
                Effect::ListenForCancel(on) => self.hotkeys.listen_for_cancel(on),
                Effect::CheckKey => self.events.push(Event::KeyHeld(self.hotkeys.is_held())),
                // The app gives this to its speech thread; the fake answers at once.
                Effect::Recognize(audio, options) => {
                    let result = self.recognizer.transcribe(&audio, &options);
                    self.events.push(Event::Transcribed(audio.id, result));
                }
                Effect::Insert(id, text) => self.inserter.insert(id, &text),
                Effect::Show(state) => self.overlay.show(state),
                Effect::FinishInserting => self.inserter.finish(),
            }
        }
        self.inserter.keys_held = self.hotkeys.held == Some(true);
        self.inserter.turn();
    }
}
