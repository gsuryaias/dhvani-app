//! Invented devices that can hang while they are listed, opened or closed.

use std::collections::HashSet;
use std::sync::{Condvar, Mutex};

use super::*;
use crate::device::Transport::{self, Bluetooth, BuiltIn, LidClosed, Phone, Usb, Virtual};
use crate::later::{HUNG_AFTER, MOST};
use crate::ring::ring;

/// Calls that hang wait here until the test lets them go.
#[derive(Default)]
struct Gate(Mutex<bool>, Condvar);

impl Gate {
    fn wait(&self) {
        let mut open = self.0.lock().expect("gate");
        while !*open {
            open = self.1.wait(open).expect("gate");
        }
    }

    fn release(&self) {
        *self.0.lock().expect("gate") = true;
        self.1.notify_all();
    }
}

#[derive(Default)]
struct World {
    present: Vec<Microphone>,
    open_hangs: HashSet<String>,
    close_hangs: HashSet<String>,
    list_hangs: bool,
    lists: usize,
}

#[derive(Clone, Default)]
struct Invented {
    world: Arc<Mutex<World>>,
    gate: Arc<Gate>,
}

impl Invented {
    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.world.lock().expect("world")
    }
}

struct Handle(Invented, String);

impl Drop for Handle {
    fn drop(&mut self) {
        let hangs = self.0.world().close_hangs.contains(&self.1);
        if hangs {
            self.0.gate.wait();
        }
    }
}

impl Sound for Invented {
    fn list(&self) -> Result<Vec<Microphone>, MicError> {
        let hangs = {
            let mut world = self.world();
            world.lists += 1;
            world.list_hangs
        };
        if hangs {
            self.gate.wait();
        }
        Ok(self.world().present.clone())
    }

    fn open(&self, id: &str, _: &Arc<Reports>) -> Result<Opened, MicError> {
        let hangs = self.world().open_hangs.contains(id);
        if hangs {
            self.gate.wait();
        }
        Ok(Opened {
            format: Format {
                rate: 16_000,
                channels: 1,
            },
            drain: ring(16_000, 1).1,
            handle: Box::new(Handle(self.clone(), id.into())),
        })
    }
}

fn mic(id: &str, transport: Transport, is_default: bool) -> Microphone {
    Microphone {
        id: id.into(),
        name: String::new(),
        transport,
        is_default,
    }
}

struct Rig {
    mics: Guarded<Invented>,
    sound: Invented,
    start: Instant,
}

impl Rig {
    fn new(present: Vec<Microphone>) -> Rig {
        let sound = Invented::default();
        sound.world().present = present;
        let mut mics = Guarded::new(sound.clone());
        mics.lookup_limit = Duration::from_millis(100);
        Rig {
            mics,
            sound,
            start: Instant::now(),
        }
    }

    fn at(&self, s: u64) -> Instant {
        self.start + Duration::from_secs(s)
    }

    fn resolve(&mut self, choice: &str, s: u64) -> Result<String, MicError> {
        let choice = match choice {
            "auto" => MicChoice::Auto,
            id => MicChoice::Device(id.into()),
        };
        let now = self.at(s);
        self.mics.resolve(&choice, now)
    }

    fn open(&mut self, id: &str, s: u64) -> Result<Box<dyn Capture>, MicError> {
        let now = self.at(s);
        self.mics.open(id, now)
    }
}

/// Threads do the calls, so their results take a moment.
fn eventually(mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "it never happened");
        thread::sleep(Duration::from_millis(2));
    }
}

fn arrives(capture: &mut Box<dyn Capture>) {
    eventually(|| capture.format().is_some());
}

/// Lets the hanging calls return, so that no thread outlives its test.
impl Drop for Rig {
    fn drop(&mut self) {
        self.sound.gate.release();
    }
}

#[test]
fn a_shut_lid_is_passed_over_when_chosen_and_as_a_stand_in() {
    let mut rig = Rig::new(vec![
        mic("built", LidClosed, false),
        mic("usb", Usb, true),
        mic("other", Usb, false),
    ]);
    assert_eq!(rig.resolve("built", 0).as_deref(), Ok("usb"));
    // The default hangs: another real one stands in, never the closed one.
    rig.sound.world().open_hangs.insert("usb".into());
    let _stuck = rig.open("usb", 0).expect("the call returns");
    let later = HUNG_AFTER.as_secs() + 1;
    assert_eq!(rig.resolve("auto", later).as_deref(), Ok("other"));
    rig.sound.gate.release();
}

#[test]
fn a_hung_headset_never_stops_the_built_in_microphone() {
    let mut rig = Rig::new(vec![
        mic("built", BuiltIn, true),
        mic("head", Bluetooth, false),
    ]);
    rig.sound.world().open_hangs.insert("head".into());
    // The user chose the headset. It is tried a few times, then left alone.
    let mut held = Vec::new();
    for press in 0..MOST as u64 {
        assert_eq!(rig.resolve("head", press * 10).as_deref(), Ok("head"));
        held.push(rig.open("head", press * 10).expect("on its way"));
    }
    assert!(rig.open("head", 90).is_err());
    for press in 9..15 {
        assert_eq!(rig.resolve("head", press * 10).as_deref(), Ok("built"));
    }
    let mut built = rig
        .open("built", 150)
        .expect("not held back by the headset");
    arrives(&mut built);
    assert_eq!(rig.mics.reports, 1, "reported once");

    // It comes back: it is used again.
    rig.sound.gate.release();
    drop(held);
    eventually(|| rig.resolve("head", 200).as_deref() == Ok("head"));
}

#[test]
fn auto_steps_around_a_device_that_hung_once_and_returns_when_it_answers() {
    let mut rig = Rig::new(vec![mic("built", BuiltIn, false), mic("usb", Usb, true)]);
    rig.sound.world().open_hangs.insert("usb".into());
    assert_eq!(rig.resolve("auto", 0).as_deref(), Ok("usb"));
    let _held = rig.open("usb", 0).expect("on its way");
    // Still opening, which can be merely slow.
    let early = HUNG_AFTER.as_secs() - 1;
    assert_eq!(rig.resolve("auto", early).as_deref(), Ok("usb"));
    let late = HUNG_AFTER.as_secs();
    assert_eq!(rig.resolve("auto", late).as_deref(), Ok("built"));
    // A device the user chose is tried again until it is given up.
    assert_eq!(rig.resolve("usb", late).as_deref(), Ok("usb"));
    rig.sound.gate.release();
    eventually(|| rig.resolve("auto", late).as_deref() == Ok("usb"));
}

#[test]
fn the_only_device_is_tried_again_and_then_refused() {
    let mut rig = Rig::new(vec![mic("usb", Usb, true)]);
    rig.sound.world().open_hangs.insert("usb".into());
    let mut held = Vec::new();
    for press in 0..MOST as u64 {
        assert_eq!(rig.resolve("auto", press * 10).as_deref(), Ok("usb"));
        held.push(rig.open("usb", press * 10).expect("on its way"));
    }
    assert_eq!(rig.resolve("auto", 90).as_deref(), Ok("usb"));
    assert!(matches!(rig.open("usb", 90), Err(MicError::Failed(_))));
}

#[test]
fn a_device_that_hangs_while_closing_is_counted_and_left_alone() {
    let mut rig = Rig::new(vec![mic("built", BuiltIn, false), mic("usb", Usb, true)]);
    rig.sound.world().close_hangs.insert("usb".into());
    for press in 0..MOST as u64 {
        assert_eq!(rig.resolve("usb", press).as_deref(), Ok("usb"), "{press}");
        let mut capture = rig.open("usb", press).expect("on its way");
        arrives(&mut capture);
        drop(capture);
    }
    for press in 10..16 {
        assert_eq!(rig.resolve("usb", press).as_deref(), Ok("built"));
    }
    assert!(rig.open("usb", 20).is_err(), "no more threads for it");
    assert_eq!(rig.mics.reports, 1, "reported once");
}

#[test]
fn a_close_that_hangs_does_not_move_auto_until_there_are_several() {
    let mut rig = Rig::new(vec![mic("built", BuiltIn, true), mic("usb", Usb, false)]);
    rig.sound.world().close_hangs.insert("built".into());
    for press in 0..MOST as u64 {
        let now = press * 100;
        assert_eq!(rig.resolve("auto", now).as_deref(), Ok("built"), "{press}");
        assert_eq!(rig.mics.reports, 0, "{press}");
        let mut capture = rig.open("built", now).expect("on its way");
        arrives(&mut capture);
        capture.read(rig.at(now), &mut Vec::new());
    }
    assert_eq!(rig.resolve("auto", 900).as_deref(), Ok("usb"));
    assert_eq!(rig.mics.reports, 1);
}

/// A phone or a program never stands in for the built-in, however unwell it is.
#[test]
fn a_hung_built_in_is_never_stood_in_for_by_a_phone_or_a_program() {
    for closing in [false, true] {
        let mut rig = Rig::new(vec![
            mic("virtual", Virtual, false),
            mic("phone", Phone, false),
            mic("built", BuiltIn, true),
        ]);
        if closing {
            rig.sound.world().close_hangs.insert("built".into());
        } else {
            rig.sound.world().open_hangs.insert("built".into());
        }
        let mut held = Vec::new();
        for press in 0..MOST as u64 {
            assert_eq!(rig.resolve("auto", press * 10).as_deref(), Ok("built"));
            let mut capture = rig.open("built", press * 10).expect("on its way");
            if closing {
                arrives(&mut capture);
                drop(capture);
            } else {
                held.push(capture);
            }
        }
        for press in 5..9 {
            assert_eq!(rig.resolve("auto", press * 10).as_deref(), Ok("built"));
            assert!(rig.open("built", press * 10).is_err(), "no more threads");
        }
        // It is worth saying all the same, and once.
        assert_eq!(rig.mics.reports, 1, "closing {closing}");
        // A real one plugged in does stand in.
        rig.sound.world().present.push(mic("usb", Usb, false));
        assert_eq!(rig.resolve("auto", 100).as_deref(), Ok("usb"));
        assert_eq!(rig.mics.reports, 1);
    }
}

#[test]
fn a_device_that_auto_steps_around_is_reported_once() {
    let mut rig = Rig::new(vec![mic("built", BuiltIn, false), mic("usb", Usb, true)]);
    rig.sound.world().open_hangs.insert("usb".into());
    let _held = rig.open("usb", 0).expect("on its way");
    for press in 1..8 {
        rig.resolve("auto", press * 10).expect("one answers");
    }
    assert_eq!(rig.mics.reports, 1);
}

#[test]
fn an_old_list_gives_the_built_in_which_cannot_have_been_unplugged() {
    let mut rig = Rig::new(vec![mic("built", BuiltIn, false), mic("usb", Usb, true)]);
    assert_eq!(rig.resolve("auto", 0).as_deref(), Ok("usb"));
    rig.sound.world().list_hangs = true;
    for press in 1..6 {
        assert_eq!(rig.resolve("auto", press * 10).as_deref(), Ok("built"));
        assert_eq!(rig.resolve("usb", press * 10).as_deref(), Ok("built"));
    }
}

#[test]
fn a_lookup_that_hangs_uses_the_devices_seen_before() {
    let mut rig = Rig::new(vec![mic("built", BuiltIn, true)]);
    assert_eq!(rig.resolve("auto", 0).as_deref(), Ok("built"));
    rig.sound.world().list_hangs = true;
    for press in 1..=MOST as u64 + 3 {
        assert_eq!(
            rig.resolve("auto", press).as_deref(),
            Ok("built"),
            "{press}"
        );
    }
    assert_eq!(rig.mics.reports, 1, "reported once");
    // The first, which answered, and no more hung ones than the limit.
    assert_eq!(rig.sound.world().lists, 1 + MOST);
    let mut built = rig
        .open("built", 9)
        .expect("opening has a count of its own");
    arrives(&mut built);

    let mut never = Rig::new(vec![mic("built", BuiltIn, true)]);
    never.sound.world().list_hangs = true;
    assert!(matches!(never.resolve("auto", 0), Err(MicError::Failed(_))));
}

#[test]
fn no_microphone_at_all_is_said_as_such() {
    assert_eq!(
        Rig::new(Vec::new()).resolve("auto", 0),
        Err(MicError::NoDevice)
    );
}
