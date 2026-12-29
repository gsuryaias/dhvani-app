//! Every way a recording can end, with invented sound and invented times.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::*;

/// What the test can do to the "devices" while the recorder holds them.
struct World {
    /// The device `auto` means now.
    default: String,
    rules: Rules,
    format: Format,
    resolve_error: Option<MicError>,
    /// The device is still being opened: it has no format and delivers nothing.
    opening: bool,
    /// How far behind the sound its samples arrive.
    delay: Duration,
    open_error: Option<MicError>,
    /// Sound waiting to be read, by device.
    incoming: HashMap<String, Vec<f32>>,
    trouble: HashMap<String, MicError>,
    lost: HashMap<String, u64>,
    /// Every device opened, and those open now.
    opened: Vec<String>,
    open: Vec<String>,
}

struct Fake(Arc<Mutex<World>>);

struct FakeCapture {
    world: Arc<Mutex<World>>,
    key: String,
}

impl Backend for Fake {
    fn resolve(&mut self, choice: &MicChoice, _: Instant) -> Result<String, MicError> {
        let world = self.0.lock().expect("world");
        match (&world.resolve_error, choice) {
            (Some(error), _) => Err(error.clone()),
            (None, MicChoice::Device(id)) => Ok(id.clone()),
            (None, MicChoice::Auto) => Ok(world.default.clone()),
        }
    }

    fn open(&mut self, key: &str, _: Instant) -> Result<Box<dyn Capture>, MicError> {
        let mut world = self.0.lock().expect("world");
        if let Some(error) = &world.open_error {
            return Err(error.clone());
        }
        world.opened.push(key.into());
        world.open.push(key.into());
        // A new stream starts empty.
        world.incoming.remove(key);
        world.trouble.remove(key);
        world.lost.remove(key);
        Ok(Box::new(FakeCapture {
            world: self.0.clone(),
            key: key.into(),
        }))
    }
}

impl Capture for FakeCapture {
    fn format(&mut self) -> Option<Format> {
        let world = self.world.lock().expect("world");
        (!world.opening).then_some(world.format)
    }

    fn delay(&self) -> Duration {
        self.world.lock().expect("world").delay
    }

    fn read(&mut self, _: Instant, into: &mut Vec<f32>) -> bool {
        let mut world = self.world.lock().expect("world");
        if let Some(sound) = world.incoming.remove(&self.key) {
            into.extend(sound);
        }
        false
    }

    fn trouble(&mut self) -> Option<MicError> {
        self.world
            .lock()
            .expect("world")
            .trouble
            .get(&self.key)
            .cloned()
    }

    fn counters(&self) -> Counters {
        let lost = self
            .world
            .lock()
            .expect("world")
            .lost
            .get(&self.key)
            .copied();
        Counters {
            lost_samples: lost.unwrap_or(0),
            glitches: 0,
        }
    }

    fn rules(&self) -> Rules {
        self.world.lock().expect("world").rules
    }
}

impl Drop for FakeCapture {
    fn drop(&mut self) {
        let mut world = self.world.lock().expect("world");
        if let Some(at) = world.open.iter().position(|k| *k == self.key) {
            world.open.remove(at);
        }
    }
}

struct Rig {
    world: Arc<Mutex<World>>,
    mic: Recorder<Fake>,
    events: Arc<Mutex<Vec<Event>>>,
    stats: Arc<Mutex<Stats>>,
    start: Instant,
}

impl Rig {
    /// A 16 kHz mono microphone, so that lengths in samples are easy to read.
    fn new() -> Rig {
        let world = Arc::new(Mutex::new(World {
            default: "built".into(),
            rules: Rules::MICROPHONE,
            format: Format {
                rate: 16_000,
                channels: 1,
            },
            resolve_error: None,
            opening: false,
            delay: Duration::ZERO,
            open_error: None,
            incoming: HashMap::new(),
            trouble: HashMap::new(),
            lost: HashMap::new(),
            opened: Vec::new(),
            open: Vec::new(),
        }));
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let sender: EventSender = Arc::new(move |e| sink.lock().expect("events").push(e));
        let stats = Arc::new(Mutex::new(Stats::default()));
        Rig {
            mic: Recorder::new(Fake(world.clone()), sender, stats.clone()),
            world,
            events,
            stats,
            start: Instant::now(),
        }
    }

    fn at(&self, ms: u64) -> Instant {
        self.start + Duration::from_millis(ms)
    }

    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.world.lock().expect("world")
    }

    /// `ms` of sound of the value `level` arrives on the default device.
    fn hear(&self, ms: usize, level: f32) {
        let mut world = self.world();
        let device = world.default.clone();
        let samples = ms * world.format.rate as usize / 1000 * usize::from(world.format.channels);
        world
            .incoming
            .entry(device)
            .or_default()
            .extend(std::iter::repeat_n(level, samples));
    }

    fn start(&mut self, id: SessionId, ms: u64) {
        self.mic.start(id, self.at(ms));
    }

    fn stop(&mut self, id: SessionId, ms: u64) {
        self.mic.stop(id, self.at(ms));
    }

    fn tick(&mut self, ms: u64) {
        self.mic.tick(self.at(ms));
    }

    /// What was sent since the last call, without the levels.
    fn sent(&self) -> Vec<Event> {
        let mut events = std::mem::take(&mut *self.events.lock().expect("events"));
        events.retain(|e| !matches!(e, Event::MicLevel(..)));
        events
    }
}

/// The ids and lengths of `Heard` events.
fn heard(events: &[Event]) -> Vec<(SessionId, usize)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Heard(u) => Some((u.id, u.pcm.len())),
            _ => None,
        })
        .collect()
}

#[test]
fn one_dictation_from_press_to_the_tail_after_release() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.tick(0);
    assert_eq!(rig.sent(), [], "not live before sound arrives");
    rig.hear(100, 0.2);
    rig.tick(100);
    assert_eq!(rig.sent(), [Event::MicLive(1)]);
    rig.hear(400, 0.2);
    rig.tick(500);
    rig.stop(1, 500);
    rig.hear(50, 0.2);
    rig.tick(550);
    assert_eq!(rig.sent(), [], "0.1 s longer");
    rig.hear(50, 0.2);
    rig.tick(600);
    assert_eq!(heard(&rig.sent()), [(1, 9_600)]);
    assert!(
        rig.world().open.is_empty() && rig.mic.is_idle(),
        "the microphone is closed"
    );
}

#[test]
fn a_headset_that_starts_with_zeros_is_live_at_the_first_sound_or_after_a_moment() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(10, 0.0);
    rig.tick(10);
    rig.hear(10, 0.0);
    rig.tick(300);
    assert_eq!(rig.sent(), [], "290 ms after the first zeros");
    rig.hear(10, 0.0);
    rig.tick(310);
    assert_eq!(rig.sent(), [Event::MicLive(1)]);

    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(10, 0.0);
    rig.tick(10);
    rig.hear(10, 0.01);
    rig.tick(20);
    assert_eq!(rig.sent(), [Event::MicLive(1)]);
}

#[test]
fn the_next_dictation_starts_while_the_last_one_finishes() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(500, 0.2);
    rig.tick(500);
    rig.stop(1, 500);
    // 30 ms into the tail of the first.
    rig.hear(30, 0.2);
    rig.start(2, 530);
    assert_eq!(
        rig.sent(),
        [Event::MicLive(1), Event::MicLive(2)],
        "one stream, live at once"
    );
    rig.hear(70, 0.2);
    rig.tick(600);
    // The first has its 500 ms and the tail; what came before the second press is not in the second.
    assert_eq!(heard(&rig.sent()), [(1, 9_600)]);
    rig.hear(100, 0.2);
    rig.tick(700);
    rig.stop(2, 700);
    rig.tick(800);
    assert_eq!(heard(&rig.sent()), [(2, 2_720)]);
    assert_eq!(rig.world().opened, ["built"]);
    assert!(rig.world().open.is_empty());
}

#[test]
fn another_default_device_gets_a_stream_of_its_own() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(200, 0.2);
    rig.tick(200);
    // The default changes; the running recording stays where it is.
    rig.stop(1, 200);
    rig.world().default = "usb".into();
    rig.start(2, 210);
    assert_eq!(rig.world().open, ["built", "usb"]);
    rig.hear(100, 0.3);
    rig.tick(300);
    assert_eq!(
        heard(&rig.sent()),
        [(1, 3_200)],
        "the first heard nothing of the new device"
    );
    rig.stop(2, 300);
    rig.tick(400);
    assert_eq!(heard(&rig.sent()), [(2, 1_600)]);
}

#[test]
fn the_users_choice_is_used_for_the_next_start() {
    let mut rig = Rig::new();
    rig.mic.choose(MicChoice::Device("usb".into()));
    rig.start(1, 0);
    assert_eq!(rig.world().opened, ["usb"]);
}

#[test]
fn a_cancelled_recording_says_nothing_more() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(100, 0.2);
    rig.tick(100);
    rig.sent();
    rig.mic.cancel(1);
    rig.tick(110);
    assert_eq!(rig.world().open, ["built"], "open for a moment more");
    rig.stop(1, 120);
    rig.tick(160);
    assert_eq!(rig.sent(), []);
    assert!(rig.world().open.is_empty() && rig.mic.is_idle());

    // Also while it is finishing.
    rig.start(2, 400);
    rig.hear(100, 0.2);
    rig.tick(500);
    rig.stop(2, 500);
    rig.mic.cancel(2);
    rig.sent();
    rig.tick(700);
    assert_eq!(rig.sent(), []);
}

#[test]
fn a_double_tap_keeps_the_stream_from_one_recording_to_the_next() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(100, 0.2);
    rig.tick(100);
    rig.mic.cancel(1);
    // The worker may run between the two calls.
    rig.tick(100);
    rig.tick(130);
    rig.start(2, 140);
    assert_eq!(rig.world().opened, ["built"]);
    assert_eq!(rig.sent(), [Event::MicLive(1), Event::MicLive(2)]);
    // The second is not closed by the first one's cancel.
    rig.tick(500);
    assert_eq!(rig.world().open, ["built"]);
}

#[test]
fn calls_for_unknown_or_ended_ids_are_ignored() {
    let mut rig = Rig::new();
    rig.stop(7, 0);
    rig.mic.cancel(7);
    rig.start(1, 0);
    rig.start(1, 1);
    rig.hear(100, 0.2);
    rig.tick(100);
    rig.stop(1, 100);
    rig.stop(1, 190);
    rig.tick(200);
    let events = rig.sent();
    assert_eq!(
        heard(&events).len(),
        1,
        "a second stop does not move the end: {events:?}"
    );
    rig.stop(1, 300);
    rig.tick(500);
    assert_eq!(rig.sent(), []);
    assert_eq!(rig.world().opened.len(), 1);
}

#[test]
fn a_device_that_cannot_be_opened_is_reported_at_once() {
    for error in [MicError::NoDevice, MicError::Denied] {
        let mut rig = Rig::new();
        rig.world().open_error = Some(error.clone());
        rig.start(1, 0);
        assert_eq!(rig.sent(), [Event::MicLost(1, error.clone(), None)]);
        rig.stop(1, 100);
        rig.tick(300);
        assert_eq!(rig.sent(), []);

        let mut rig = Rig::new();
        rig.world().resolve_error = Some(error.clone());
        rig.start(1, 0);
        assert_eq!(rig.sent(), [Event::MicLost(1, error, None)]);
        assert!(rig.mic.is_idle());
    }
}

#[test]
fn unplugged_while_recording_delivers_what_was_recorded() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(500, 0.2);
    rig.tick(500);
    rig.sent();
    rig.world()
        .trouble
        .insert("built".into(), MicError::Disconnected);
    rig.hear(20, 0.2); // what was still in the ring
    rig.tick(520);
    let events = rig.sent();
    let [Event::MicLost(1, MicError::Disconnected, Some(audio))] = &events[..] else {
        panic!("{events:?}");
    };
    assert_eq!(audio.pcm.len(), 8_320);
    assert!(rig.world().open.is_empty() && rig.mic.is_idle());
    rig.stop(1, 600);
    rig.tick(800);
    assert_eq!(rig.sent(), []);
    // The next one opens afresh.
    rig.start(2, 900);
    assert_eq!(rig.world().opened.len(), 2);
}

#[test]
fn unplugged_after_the_release_is_still_a_whole_recording() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(500, 0.2);
    rig.tick(500);
    rig.stop(1, 500);
    rig.sent();
    rig.world()
        .trouble
        .insert("built".into(), MicError::Disconnected);
    rig.tick(520);
    assert_eq!(heard(&rig.sent()), [(1, 8_000)]);
}

#[test]
fn exact_silence_is_a_fault_and_quiet_speech_is_not() {
    let record = |ms: usize, level: f32, zeros_mean_denied: bool| {
        let mut rig = Rig::new();
        rig.world().rules.zeros_mean_denied = zeros_mean_denied;
        rig.start(1, 0);
        rig.hear(ms, level);
        rig.tick(ms as u64);
        rig.sent();
        rig.stop(1, ms as u64);
        rig.tick(ms as u64 + 100);
        rig.sent()
    };
    // On a Mac the app only opens a microphone it may use, so this one is muted or turned down.
    let fault = if cfg!(target_os = "macos") {
        MicError::Failed("only silence arrived".into())
    } else {
        MicError::Denied
    };
    assert_eq!(record(1000, 0.0, true), [Event::MicLost(1, fault, None)]);
    // One step of a 24-bit microphone is not silence.
    assert_eq!(heard(&record(1000, 1.0 / 8_388_608.0, true)), [(1, 16_000)]);
    // Too little to tell: a headset may still be starting.
    assert_eq!(heard(&record(100, 0.0, true)), [(1, 1_600)]);
    // A WAV file of silence is silence, not a fault.
    assert_eq!(heard(&record(1000, 0.0, false)), [(1, 16_000)]);
}

#[test]
fn a_release_before_any_sound_is_an_empty_recording() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.stop(1, 20);
    rig.tick(130);
    assert_eq!(heard(&rig.sent()), [(1, 0)]);
}

#[test]
fn a_microphone_that_never_starts_or_stops_answering_is_given_up() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.tick(0);
    rig.tick(4_999);
    assert_eq!(rig.sent(), []);
    rig.tick(5_000);
    assert!(
        matches!(
            &rig.sent()[..],
            [Event::MicLost(1, MicError::Failed(_), None)]
        ),
        "no sound at all"
    );
    assert!(rig.mic.is_idle());

    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.hear(100, 0.2);
    rig.tick(100);
    rig.sent();
    rig.tick(2_099);
    assert_eq!(rig.sent(), []);
    rig.tick(2_100);
    let events = rig.sent();
    assert!(
        matches!(&events[..], [Event::MicLost(1, MicError::Failed(_), Some(u))] if u.pcm.len() == 1_600),
        "{events:?}"
    );
}

/// A device that hangs while it opens must not hang anything else.
#[test]
fn a_device_that_never_finishes_opening_still_ends_every_recording() {
    let mut rig = Rig::new();
    rig.world().opening = true;
    // Held and released: told after the tail, because it was held a while.
    rig.start(1, 0);
    rig.tick(10);
    rig.stop(1, 2000);
    rig.tick(2100);
    assert!(matches!(
        rig.sent()[..],
        [Event::MicLost(1, MicError::Failed(_), None)]
    ));
    // A tap is not worth a message.
    rig.start(2, 3000);
    rig.stop(2, 3200);
    rig.tick(3300);
    assert_eq!(heard(&rig.sent()), [(2, 0)]);
    // Held on: given up after the start timeout.
    rig.start(3, 4000);
    rig.tick(4010);
    rig.tick(8900);
    assert!(rig.sent().is_empty());
    rig.tick(9020);
    assert!(matches!(
        rig.sent()[..],
        [Event::MicLost(3, MicError::Failed(_), None)]
    ));
    assert!(rig.world().open.is_empty());
}

#[test]
fn a_device_that_takes_a_while_to_open_records_once_it_has() {
    let mut rig = Rig::new();
    rig.world().opening = true;
    rig.start(1, 0);
    rig.tick(10);
    rig.world().opening = false;
    rig.hear(500, 0.2);
    rig.tick(1500);
    rig.stop(1, 2000);
    rig.tick(2100);
    let sent = rig.sent();
    assert!(matches!(sent[0], Event::MicLive(1)));
    assert_eq!(heard(&sent), [(1, 8000)]);
}

#[test]
fn the_tail_is_longer_by_the_delay_of_the_device() {
    let mut rig = Rig::new();
    rig.world().delay = Duration::from_millis(150);
    rig.start(1, 0);
    rig.hear(300, 0.2);
    rig.tick(300);
    rig.stop(1, 300);
    rig.tick(540);
    assert!(
        heard(&rig.sent()).is_empty(),
        "the last words are still on their way"
    );
    rig.hear(250, 0.2);
    rig.tick(550);
    assert_eq!(heard(&rig.sent()), [(1, 8800)]);
}

#[test]
fn a_stream_that_breaks_before_any_sound_is_opened_again_once() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.tick(10);
    let fail = |rig: &Rig| {
        rig.world()
            .trouble
            .insert("built".into(), MicError::Disconnected);
    };
    fail(&rig);
    rig.tick(20);
    assert!(rig.sent().is_empty());
    assert_eq!(rig.world().opened.len(), 2);
    rig.hear(100, 0.2);
    rig.tick(30);
    assert!(matches!(rig.sent()[..], [Event::MicLive(1)]));
    rig.stop(1, 100);
    rig.tick(200);
    assert_eq!(heard(&rig.sent()), [(1, 1600)]);

    // A second break is the end, and so is one after sound was heard.
    rig.start(2, 1000);
    rig.tick(1010);
    fail(&rig);
    rig.tick(1020);
    fail(&rig);
    rig.tick(1030);
    assert!(matches!(
        rig.sent()[..],
        [Event::MicLost(2, MicError::Disconnected, None)]
    ));
}

#[test]
fn a_very_long_recording_stops_growing() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    for second in 0..6 * 60 {
        rig.hear(1000, 0.2);
        rig.tick(second * 1000);
    }
    rig.sent();
    rig.stop(1, 6 * 60 * 1000);
    rig.tick(6 * 60 * 1000 + 100);
    assert_eq!(heard(&rig.sent()), [(1, MAX_SAMPLES)]);
}

#[test]
fn levels_come_about_thirty_times_a_second_and_stop_with_the_release() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    for tick in 1..=100 {
        rig.hear(10, 0.5);
        rig.tick(tick * 10);
    }
    let levels = |rig: &Rig| {
        std::mem::take(&mut *rig.events.lock().expect("events"))
            .iter()
            .filter(|e| matches!(e, Event::MicLevel(1, level) if *level > 0.8))
            .count()
    };
    let count = levels(&rig);
    assert!((27..=31).contains(&count), "{count} in one second");
    rig.stop(1, 1000);
    rig.hear(90, 0.5);
    rig.tick(1090);
    assert_eq!(levels(&rig), 0);
}

#[test]
fn channels_and_rates_are_converted_on_the_way() {
    let mut rig = Rig::new();
    rig.world().format = Format {
        rate: 48_000,
        channels: 2,
    };
    rig.start(1, 0);
    rig.hear(500, 0.25);
    rig.tick(500);
    rig.stop(1, 500);
    rig.tick(600);
    assert_eq!(heard(&rig.sent()), [(1, 8_000)]);
    assert_eq!(
        rig.stats.lock().expect("stats").format.map(|f| f.rate),
        Some(48_000)
    );
}

#[test]
fn lost_samples_are_counted_once() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.start(2, 0);
    rig.world().lost.insert("built".into(), 960);
    rig.hear(100, 0.2);
    rig.tick(100);
    rig.tick(200);
    assert_eq!(rig.stats.lock().expect("stats").counters.lost_samples, 960);
}

#[test]
fn a_failure_of_the_worker_ends_every_recording() {
    let mut rig = Rig::new();
    rig.start(1, 0);
    rig.start(2, 0);
    rig.sent();
    let error = MicError::Failed("x".into());
    rig.mic.abandon(error.clone());
    assert_eq!(
        rig.sent(),
        [
            Event::MicLost(1, error.clone(), None),
            Event::MicLost(2, error, None)
        ]
    );
    assert!(rig.mic.is_idle());
}

/// A small repeatable stream of numbers for the walk.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

/// Thousands of random sequences of starts, stops, cancels, trouble and time. Every id that was started and not
/// cancelled ends in exactly one of `Heard` or `MicLost`, and no device stays open.
#[test]
fn random_walks_end_every_recording_exactly_once() {
    for seed in 1..=3_000u64 {
        let mut numbers = Numbers(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut rig = Rig::new();
        let mut ms = 0;
        let mut next_id = 0;
        let mut owed: Vec<SessionId> = Vec::new();
        let mut ended: Vec<SessionId> = Vec::new();
        for _ in 0..40 {
            let some_id = 1 + numbers.below(next_id.max(1));
            match numbers.below(14) {
                0 | 1 => {
                    next_id += 1;
                    owed.push(next_id);
                    rig.start(next_id, ms);
                }
                2 => rig.stop(some_id, ms),
                3 => {
                    // Cancelling is only a way out for a recording that has not ended.
                    if !ended.contains(&some_id) {
                        owed.retain(|&id| id != some_id);
                    }
                    rig.mic.cancel(some_id);
                }
                4 => {
                    let level = [0.0, 0.3][numbers.below(2) as usize];
                    rig.hear(numbers.below(300) as usize, level);
                }
                5 => {
                    let device = ["built", "usb"][numbers.below(2) as usize];
                    rig.world().default = device.into();
                }
                6 => {
                    let device = rig.world().default.clone();
                    rig.world().trouble.insert(device, MicError::Disconnected);
                }
                7 => {
                    let error = (numbers.below(3) == 0).then_some(MicError::NoDevice);
                    rig.world().open_error = error;
                }
                8 => {
                    let hangs = numbers.below(3) == 0;
                    rig.world().opening = hangs;
                }
                9 => rig.world().delay = Duration::from_millis(numbers.below(300)),
                _ => {
                    let longest = if numbers.below(10) == 0 { 7_000 } else { 120 };
                    ms += numbers.below(longest);
                    rig.tick(ms);
                }
            }
            for event in rig.sent() {
                if let Event::Heard(u) = &event {
                    ended.push(u.id);
                } else if let Event::MicLost(id, ..) = event {
                    ended.push(id);
                }
            }
        }
        // Release everything and let all the deadlines pass.
        for id in 1..=next_id {
            rig.stop(id, ms);
        }
        for _ in 0..3 {
            ms += 10_000;
            rig.tick(ms);
        }
        for event in rig.sent() {
            match event {
                Event::Heard(u) => ended.push(u.id),
                Event::MicLost(id, ..) => ended.push(id),
                _ => {}
            }
        }
        owed.sort_unstable();
        ended.sort_unstable();
        assert_eq!(ended, owed, "seed {seed}");
        assert!(
            rig.mic.is_idle() && rig.world().open.is_empty(),
            "seed {seed}"
        );
    }
}
