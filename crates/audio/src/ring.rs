//! The lock-free ring between the thread that has samples and the thread that stores them.
//!
//! [`Tap::write`] is what runs inside the audio callback: it copies into the ring and leaves. It does not
//! allocate, lock or log, and a test counts its allocations to keep it that way.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cpal::{FromSample, Sample};

/// Ceiling on the ring, for devices with very many channels.
const MOST: usize = 4_000_000;

/// The writing end.
pub(crate) struct Tap {
    producer: rtrb::Producer<f32>,
    channels: usize,
    lost: Arc<AtomicU64>,
}

/// The reading end.
pub(crate) struct Drain {
    consumer: rtrb::Consumer<f32>,
    lost: Arc<AtomicU64>,
}

/// A ring for two seconds of sound.
pub(crate) fn ring(rate: u32, channels: u16) -> (Tap, Drain) {
    let channels = usize::from(channels.max(1));
    let size = (rate as usize)
        .saturating_mul(channels)
        .saturating_mul(2)
        .clamp(channels, MOST.max(channels));
    with_capacity(size, channels)
}

fn with_capacity(size: usize, channels: usize) -> (Tap, Drain) {
    let (producer, consumer) = rtrb::RingBuffer::new(size);
    let lost = Arc::new(AtomicU64::new(0));
    let tap = Tap {
        producer,
        channels,
        lost: lost.clone(),
    };
    (tap, Drain { consumer, lost })
}

impl Tap {
    /// Copies as many whole frames as fit, as `f32`, and counts the samples that did not. Never waits.
    pub(crate) fn write<T>(&mut self, data: &[T])
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let fit = self.producer.slots().min(data.len()) / self.channels * self.channels;
        if let Ok(chunk) = self.producer.write_chunk_uninit(fit) {
            chunk.fill_from_iter(data[..fit].iter().map(|&sample| sample.to_sample::<f32>()));
        }
        let missed = data.len() - fit;
        if missed > 0 {
            self.lost.fetch_add(missed as u64, Ordering::Relaxed);
        }
    }
}

impl Drain {
    /// Moves everything that is in the ring to the end of `into`.
    pub(crate) fn read(&mut self, into: &mut Vec<f32>) {
        if let Ok(chunk) = self.consumer.read_chunk(self.consumer.slots()) {
            let (first, second) = chunk.as_slices();
            into.extend_from_slice(first);
            into.extend_from_slice(second);
            chunk.commit_all();
        }
    }

    pub(crate) fn lost(&self) -> u64 {
        self.lost.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    use super::*;

    thread_local! {
        static COUNTING: Cell<bool> = const { Cell::new(false) };
        static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
    }

    /// Counts what the current thread allocates or frees while it is asked to.
    struct Counter;

    fn count() {
        // `try_with`, because the allocator is also used while a thread is being torn down.
        let _ = COUNTING.try_with(|on| {
            if on.get() {
                let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
            }
        });
    }

    // SAFETY: every call is passed on unchanged to the system allocator, which upholds GlobalAlloc's contract;
    // counting touches only thread-local cells and allocates nothing.
    unsafe impl GlobalAlloc for Counter {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count();
            // SAFETY: the caller's promises are passed on.
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            count();
            // SAFETY: the pointer came from `alloc` above with this layout.
            unsafe { System.dealloc(pointer, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counter = Counter;

    fn allocations(work: impl FnOnce()) -> u64 {
        ALLOCATIONS.set(0);
        COUNTING.set(true);
        work();
        COUNTING.set(false);
        ALLOCATIONS.get()
    }

    #[test]
    fn the_callback_allocates_nothing_even_when_the_ring_is_full() {
        // The counter counts, or the test below would prove nothing.
        assert!(allocations(|| drop(std::hint::black_box(vec![1u8; 64]))) > 0);
        let (mut tap, drain) = ring(48_000, 2);
        let floats = [0.5f32; 960];
        let shorts = [1000i16; 960];
        let bytes = [200u8; 960];
        assert_eq!(
            allocations(|| {
                for _ in 0..300 {
                    tap.write(&floats);
                    tap.write(&shorts);
                    tap.write(&bytes);
                }
            }),
            0
        );
        assert!(drain.lost() > 0, "the ring was meant to fill up");
    }

    #[test]
    fn what_does_not_fit_is_counted_and_frames_stay_whole() {
        let (mut tap, mut drain) = with_capacity(7, 2);
        tap.write(&[0.1f32, 0.2, 0.3, 0.4]);
        tap.write(&[0.5f32, 0.6, 0.7, 0.8]); // room for 3 samples, so one frame
        assert_eq!(drain.lost(), 2);
        let mut got = Vec::new();
        drain.read(&mut got);
        assert_eq!(got, [0.1, 0.2, 0.3, 0.4, 0.5, 0.6]);
        // The ring is reused after it has been read, across its end.
        got.clear();
        tap.write(&[0.9f32; 6]);
        drain.read(&mut got);
        assert_eq!(got, [0.9; 6]);
        assert_eq!(drain.lost(), 2);
    }

    #[test]
    fn integer_samples_become_floats() {
        let (mut tap, mut drain) = ring(16_000, 1);
        tap.write(&[i16::MIN, 0, 16_384]);
        tap.write(&[i32::MIN, 1 << 30]);
        tap.write(&[0u8, 128, 192]);
        let mut got = Vec::new();
        drain.read(&mut got);
        assert_eq!(got, [-1.0, 0.0, 0.5, -1.0, 0.5, -1.0, 0.0, 0.5]);
    }
}
