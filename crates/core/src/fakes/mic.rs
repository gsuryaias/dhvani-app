use std::sync::Arc;

use crate::{Event, EventSender, Mic, MicChoice, MicError, SessionId, Utterance};

/// A microphone that hands out a fixed recording.
pub struct FakeMic {
    events: EventSender,
    /// What `stop` hears.
    pub audio: Arc<[f32]>,
    /// When set, `start` fails with it.
    pub fails: Option<MicError>,
    /// Ids that are open now.
    pub open: Vec<SessionId>,
    pub choice: MicChoice,
}

impl FakeMic {
    pub fn new(events: EventSender) -> FakeMic {
        FakeMic {
            events,
            audio: vec![0.1; 16_000].into(),
            fails: None,
            open: Vec::new(),
            choice: MicChoice::Auto,
        }
    }

    /// A level for the meter, as if a sound arrived.
    pub fn level(&self, id: SessionId, level: f32) {
        if self.open.contains(&id) {
            (self.events)(Event::MicLevel(id, level));
        }
    }

    /// The device goes away during the recording of `id`.
    pub fn lose(&mut self, id: SessionId, error: MicError) {
        if self.close(id) {
            let caught = Utterance {
                id,
                pcm: self.audio.clone(),
            };
            (self.events)(Event::MicLost(id, error, Some(caught)));
        }
    }

    fn close(&mut self, id: SessionId) -> bool {
        let found = self.open.iter().position(|&open| open == id);
        if let Some(at) = found {
            self.open.remove(at);
        }
        found.is_some()
    }
}

impl Mic for FakeMic {
    fn choose(&mut self, choice: &MicChoice) {
        self.choice = choice.clone();
    }

    fn start(&mut self, id: SessionId) {
        match &self.fails {
            Some(error) => (self.events)(Event::MicLost(id, error.clone(), None)),
            None => {
                self.open.push(id);
                (self.events)(Event::MicLive(id));
            }
        }
    }

    fn stop(&mut self, id: SessionId) {
        if self.close(id) {
            (self.events)(Event::Heard(Utterance {
                id,
                pcm: self.audio.clone(),
            }));
        }
    }

    fn cancel(&mut self, id: SessionId) {
        self.close(id);
    }
}
