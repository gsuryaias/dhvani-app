use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use crate::{Event, EventSender};

/// The one queue every fake reports into.
#[derive(Clone, Default)]
pub struct EventQueue(Arc<Mutex<VecDeque<Event>>>);

impl EventQueue {
    pub fn new() -> EventQueue {
        EventQueue::default()
    }

    pub fn sender(&self) -> EventSender {
        let queue = self.clone();
        Arc::new(move |event| queue.push(event))
    }

    pub fn push(&self, event: Event) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(event);
    }

    pub fn pop(&self) -> Option<Event> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front()
    }

    /// Everything waiting, oldest first.
    pub fn take(&self) -> Vec<Event> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }
}
