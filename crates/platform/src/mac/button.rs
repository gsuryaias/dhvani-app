//! A single button as the hotkey (Right Option, Right Control, Fn), watched without any permission.
//!
//! Two monitors hear the modifier keys change, a global one for every other app and a local one for our own
//! windows. No way without Input Monitoring says which other key was typed, so Dhvani only counts them: from each
//! press until 1.6 s after it macOS's count of typed keys is read every 25 ms, and a rise is told as
//! [`Change::Typed`]. What that means is for the core to decide.
//!
//! macOS refreshes the count only every half second, on a fixed beat (and "seconds since the last key" likewise).
//! A rise first seen at a reading therefore says no more than that a key went down less than half a second before
//! the reading before it. `since` is that time less [`BACK`], with some reserve: it must never claim that a key
//! came later than it may have, or the words of a dictation are lost without a word.
//!
//! For the same reason the main thread's own waits matter. The timer can run before the change that says the key was
//! let go has been heard, so each reading also takes the button's bit; and a reading that comes late tells no key
//! that may have been typed during the wait. What nobody can be sure of does nothing: words are worth more than a
//! stray start.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use dhvani_core::Button;
use dhvani_core::machine::TAP;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventType,
};
use objc2_foundation::{NSProcessInfo, NSRunLoop, NSRunLoopCommonModes, NSTimer};

use super::keys::{self, code};
use super::report;

/// macOS's beat (500 ms) and 50 ms of reserve: how far before the last reading a counted key may have gone down.
const BACK: Duration = Duration::from_millis(550);
/// How long after a press the count is read.
const WATCH: Duration = Duration::from_millis(1600);
/// How often.
const LOOK: Duration = Duration::from_millis(25);
/// A press made with other modifiers down still counts if they are all up this soon: after a "?" the Shift is often
/// still on its way up, and the whole hold would be lost.
const LATE: Duration = Duration::from_millis(300);
/// A reading this long after the one before came late: the main thread waited, and changes of keys made meanwhile may
/// still be on their way. Four looks, so that a timer macOS puts off a little counts as on time, and less than a hand
/// needs to let go, type a letter and press again.
const STALL: Duration = Duration::from_millis(100);
/// A press heard this long after it was made, with the key up again by then, was over before anything could start:
/// there is nothing typed to watch for. It is told all the same.
const STALE: Duration = Duration::from_millis(300);

const COMMAND: u64 = CGEventFlags::MaskCommand.0;

/// A modifier that makes a press another shortcut: its two keys, their device bits (`IOLLEvent.h`) and the bit
/// macOS sets for either of them.
struct Family {
    keys: [u16; 2],
    bits: [u64; 2],
    any: u64,
}

const FAMILIES: [Family; 4] = [
    Family {
        keys: [code::SHIFT, code::RIGHT_SHIFT],
        bits: [0x2, 0x4],
        any: CGEventFlags::MaskShift.0,
    },
    Family {
        keys: [code::CONTROL, code::RIGHT_CONTROL],
        bits: [0x1, keys::RIGHT_CONTROL_BIT],
        any: CGEventFlags::MaskControl.0,
    },
    Family {
        keys: [code::OPTION, code::RIGHT_OPTION],
        bits: [0x20, keys::RIGHT_OPTION_BIT],
        any: CGEventFlags::MaskAlternate.0,
    },
    Family {
        keys: [code::COMMAND, code::RIGHT_COMMAND],
        bits: [0x8, 0x10],
        any: COMMAND,
    },
];

/// The key code of a button and the bit of the flags that says it is down. None: not on a Mac.
pub(crate) fn button_key(button: Button) -> Option<(u16, u64)> {
    match button {
        Button::RightOption => Some((code::RIGHT_OPTION, keys::RIGHT_OPTION_BIT)),
        Button::RightControl => Some((code::RIGHT_CONTROL, keys::RIGHT_CONTROL_BIT)),
        Button::Fn => Some((code::FUNCTION, CGEventFlags::MaskSecondaryFn.0)),
        Button::ControlMeta => None,
    }
}

/// A change of a modifier key, as the monitors hear it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Modifier {
    pub code: u16,
    /// The flags after the change.
    pub flags: u64,
    /// Posted by this process itself, as the Command of our own Command+V is.
    pub own: bool,
    /// When the change was made, since the Mac started: the event's own time, which is not the time it is heard.
    pub at: Duration,
}

/// What the key does, for the hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    Down,
    Up,
    /// Another key went down after `since`. None: surely after the press.
    Typed {
        since: Option<Instant>,
    },
}

/// One look at macOS's count of the keys typed on the keyboard.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reading {
    /// Taken before the count was asked for, so that it is never later than the count.
    pub at: Instant,
    pub count: u32,
    /// The button's own bit is set now. Never which key is down.
    pub down: bool,
    /// The time since the Mac started, as an event's own time counts it.
    pub uptime: Duration,
}

/// The count being read, after a press.
struct Watch {
    last: Reading,
    until: Instant,
    /// The last reading that came late. A key is told only if it was surely typed after it.
    stalled: Option<Instant>,
}

/// Turns what the monitors and the count say into presses and releases of the button. The time, the count and the
/// flags come in, so that tests can make them up.
pub(crate) struct Watcher {
    code: u16,
    bit: u64,
    /// The key is down, as far as the monitors have said.
    down: bool,
    /// Its `Down` was told, so an `Up` is owed.
    counted: bool,
    /// That `Down` was told only when the key was up again: when the key went down, by its event's time.
    told_after: Option<Duration>,
    /// It was pressed, at this time of its event, with other modifiers down: if they are all up soon, it still counts.
    waiting: Option<Duration>,
    watch: Option<Watch>,
    /// The Command of our own Command+V is down. It sets the same bit as a Command on the keyboard, without a device
    /// bit.
    own_command: bool,
}

/// Whether another Shift, Control, Command or Option than the button itself is down. Caps Lock and Fn do not count.
fn others_down(button: u16, flags: u64, own_command: bool) -> bool {
    FAMILIES.iter().any(|family| {
        if let Some(place) = family.keys.iter().position(|&key| key == button) {
            // The button's own family: only its other key counts.
            return flags & family.bits[1 - place] != 0;
        }
        let side = flags & (family.bits[0] | family.bits[1]) != 0;
        let either = flags & family.any != 0 && !(own_command && family.any == COMMAND);
        side || either
    })
}

/// Whether the change is heard long after it was made, with the button already up again. An event without a time of
/// its own counts as new.
fn over(change: Modifier, reading: Reading) -> bool {
    !reading.down && !change.at.is_zero() && reading.uptime.saturating_sub(change.at) > STALE
}

/// Whether the event of this modifier key says that it went down. One that goes up means nothing.
fn went_down(key: u16, flags: u64) -> bool {
    FAMILIES.iter().any(|family| {
        let Some(place) = family.keys.iter().position(|&k| k == key) else {
            return false;
        };
        let sides = flags & (family.bits[0] | family.bits[1]);
        // A program that posts keys may set only the bit for either side.
        sides & family.bits[place] != 0 || (sides == 0 && flags & family.any != 0)
    })
}

impl Watcher {
    pub(crate) fn new(code: u16, bit: u64) -> Watcher {
        Watcher {
            code,
            bit,
            down: false,
            counted: false,
            told_after: None,
            waiting: None,
            watch: None,
            own_command: false,
        }
    }

    /// What a change of a modifier key means. `locked` is asked at a press of this key only.
    pub(crate) fn feed(
        &mut self,
        change: Modifier,
        reading: Reading,
        locked: impl FnOnce() -> bool,
    ) -> Vec<Change> {
        let mut out = Vec::new();
        // Our own events are no one's typing, or a press in the moment of a paste would be lost.
        if change.own {
            if change.code == code::COMMAND {
                self.own_command = change.flags & COMMAND != 0;
            }
            return out;
        }
        if change.code == self.code {
            if change.flags & self.bit != 0 {
                // A second "down" without an "up": the release was lost, and both have to be told.
                if self.down && self.counted {
                    out.push(Change::Up);
                }
                self.down = false;
                self.counted = false;
                self.press(change, reading, locked, &mut out);
            } else {
                self.let_go(change, &mut out);
            }
        } else if self.down {
            self.other(change, reading, &mut out);
        }
        out
    }

    fn press(
        &mut self,
        change: Modifier,
        reading: Reading,
        locked: impl FnOnce() -> bool,
        out: &mut Vec<Change>,
    ) {
        self.counted = false;
        self.told_after = None;
        self.waiting = None;
        if locked() {
            // The password may be typed with this key.
            self.down = true;
            self.watch = None;
            return;
        }
        // A key counted since the last look, after the press before, is read now and told after this press: a tap
        // that ends hands-free must not be cancelled by it, and the core keeps it for a double-tap.
        let before = self.look(reading);
        self.down = true;
        // Nothing of a press that was over before it was heard can be recorded, and its release is on the way: there
        // is nothing to watch for. It is told all the same. A tap that ends hands-free, or the two of a double-tap,
        // would otherwise be lost to a main thread that waited, and the microphone left on against the will, or off.
        self.watch = (!over(change, reading)).then_some(Watch {
            last: reading,
            until: reading.at + WATCH,
            stalled: None,
        });
        if others_down(self.code, change.flags, self.own_command) {
            self.waiting = Some(change.at);
        } else {
            self.count(change.at, reading, out);
        }
        out.extend(before);
    }

    /// Tells the press, made at `pressed` by its event's time.
    fn count(&mut self, pressed: Duration, reading: Reading, out: &mut Vec<Change>) {
        self.counted = true;
        // Without a time of its own, how long it was held cannot be said.
        self.told_after = (!reading.down && !pressed.is_zero()).then_some(pressed);
        out.push(Change::Down);
    }

    /// The button went up.
    fn let_go(&mut self, change: Modifier, out: &mut Vec<Change>) {
        self.down = false;
        self.waiting = None;
        let told_after = self.told_after.take();
        if !std::mem::take(&mut self.counted) {
            return;
        }
        // Heard when it was all over, a hold looks like a tap, and two taps start hands-free. The core has no word
        // for "that was a hold", but typing ends a press's recording without one, and nothing was recorded anyway.
        // Before the `Up`: after it, the core has taken the second of two for a double-tap already. The hold is the
        // key's own, also when it began to count only as Shift went up.
        if told_after.is_some_and(|pressed| change.at.saturating_sub(pressed) >= TAP) {
            out.push(Change::Typed { since: None });
        }
        out.push(Change::Up);
    }

    /// Another modifier changed while the key is down.
    fn other(&mut self, change: Modifier, reading: Reading, out: &mut Vec<Change>) {
        if went_down(change.code, change.flags) {
            // A shortcut is being typed.
            self.waiting = None;
            if self.counted {
                out.push(Change::Typed { since: None });
            }
        } else if let Some(pressed) = self.waiting
            && change.flags & self.bit != 0
            && !others_down(self.code, change.flags, self.own_command)
        {
            self.waiting = None;
            // What was typed meanwhile cannot be told from what was typed before the press: the count is only
            // refreshed every half second. The watch tells it, and the core decides.
            // By the events' own times: both may be heard late.
            if change.at <= pressed + LATE {
                self.count(pressed, reading, out);
            }
        }
    }

    /// Whether the count is being read.
    pub(crate) fn watching(&self) -> bool {
        self.watch.is_some()
    }

    /// Reads the count after a press.
    pub(crate) fn look(&mut self, reading: Reading) -> Vec<Change> {
        let mut out = Vec::new();
        let Some(watch) = self.watch.as_mut() else {
            return out;
        };
        let rose = reading.count != watch.last.count;
        // The key came after the reading before, less the beat.
        let since = watch.last.at.checked_sub(BACK);
        if reading.at.saturating_duration_since(watch.last.at) > STALL {
            watch.stalled = Some(reading.at);
        }
        watch.last = reading;
        // A key typed while the main thread waited may have come after a release that is still on its way.
        let since = since.filter(|&since| rose && watch.stalled.is_none_or(|late| since >= late));
        if reading.at >= watch.until {
            self.watch = None;
        }
        // The key was let go, and the change that says so is still to come. It is told first, so that what was typed
        // after it is not taken for typed during the hold.
        if rose && self.down && !reading.down {
            self.down = false;
            self.waiting = None;
            if std::mem::take(&mut self.counted) {
                out.push(Change::Up);
            }
        }
        out.extend(since.map(|since| Change::Typed { since: Some(since) }));
        out
    }

    /// Forgets a press whose release never came, so that the next press counts.
    pub(crate) fn forget(&mut self) {
        self.down = false;
        self.counted = false;
        self.told_after = None;
        self.waiting = None;
        self.own_command = false;
    }
}

/// macOS's count of the keys typed on the keyboard. A key another program posts into the session, as our Command+V
/// is, does not move it, and repeats of a held key are left out. It never says which key.
pub(crate) fn typed_count() -> u32 {
    CGEventSource::counter_for_event_type(
        CGEventSourceStateID::HIDSystemState,
        CGEventType::KeyDown,
    )
}

fn reading(bit: u64) -> Reading {
    let at = Instant::now();
    Reading {
        at,
        count: typed_count(),
        down: keys::flags_down(bit),
        uptime: Duration::try_from_secs_f64(NSProcessInfo::processInfo().systemUptime())
            .unwrap_or_default(),
    }
}

fn modifier(event: &NSEvent) -> Modifier {
    let own = event.CGEvent().is_some_and(|event| {
        let posted_by =
            CGEvent::integer_value_field(Some(&event), CGEventField::EventSourceUnixProcessID);
        posted_by == i64::from(std::process::id())
    });
    Modifier {
        code: event.keyCode(),
        flags: event.modifierFlags().0 as u64,
        own,
        at: Duration::try_from_secs_f64(event.timestamp()).unwrap_or_default(),
    }
}

/// The two monitors, on the main thread. Dropping it takes them away.
pub(crate) struct Listeners(Vec<Retained<AnyObject>>);

impl Listeners {
    /// Hears every change of a modifier key, for other apps and for our own windows. None: macOS gave no monitor.
    pub(crate) fn start(heard: impl Fn(Modifier) + 'static) -> Option<Listeners> {
        let heard = Rc::new(heard);
        let others = heard.clone();
        let global = RcBlock::new(move |event: NonNull<NSEvent>| {
            // SAFETY: AppKit hands the monitor a live event, for the length of the call.
            others(modifier(unsafe { event.as_ref() }));
        });
        let ours = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: as above.
            heard(modifier(unsafe { event.as_ref() }));
            event.as_ptr()
        });
        let mask = NSEventMask::FlagsChanged;
        let mut listeners = Listeners(Vec::new());
        listeners
            .0
            .push(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
                mask, &global,
            )?);
        // SAFETY: the block gives back the event it was given, unchanged, which is what AppKit asks for.
        let local = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &ours) }?;
        listeners.0.push(local);
        Some(listeners)
    }
}

impl Drop for Listeners {
    fn drop(&mut self) {
        for monitor in &self.0 {
            // SAFETY: the object came from one of the two calls that add a monitor, and is removed once.
            unsafe { NSEvent::removeMonitor(monitor) };
        }
    }
}

struct Shared {
    watcher: RefCell<Watcher>,
    changed: Box<dyn Fn(Vec<Change>)>,
    /// Runs only while the count is being read.
    timer: RefCell<Option<Retained<NSTimer>>>,
    /// How often the timer has read the count, for a check to see that it stops.
    looks: Cell<u32>,
}

impl Shared {
    fn hear(self: &Rc<Self>, change: Modifier) {
        let reading = reading(self.watcher.borrow().bit);
        let changes = self
            .watcher
            .borrow_mut()
            .feed(change, reading, report::screen_locked);
        self.tell(changes);
    }

    fn look(self: &Rc<Self>) {
        self.looks.set(self.looks.get().wrapping_add(1));
        let reading = reading(self.watcher.borrow().bit);
        let changes = self.watcher.borrow_mut().look(reading);
        self.tell(changes);
    }

    /// Starts or stops the timer, then tells the changes, with no borrow held.
    fn tell(self: &Rc<Self>, changes: Vec<Change>) {
        let watching = self.watcher.borrow().watching();
        let running = self.timer.borrow().is_some();
        if watching && !running {
            let timer = self.start_timer();
            *self.timer.borrow_mut() = Some(timer);
        } else if !watching && running {
            self.stop_timer();
        }
        if !changes.is_empty() {
            (self.changed)(changes);
        }
    }

    fn start_timer(self: &Rc<Self>) -> Retained<NSTimer> {
        let shared = Rc::downgrade(self);
        let tick = RcBlock::new(move |_: NonNull<NSTimer>| {
            if let Some(shared) = shared.upgrade() {
                shared.look();
            }
        });
        // SAFETY: the timer goes on the main run loop only, so the block runs on the main thread, which is the only one
        // that uses what it holds.
        let timer = unsafe {
            NSTimer::timerWithTimeInterval_repeats_block(LOOK.as_secs_f64(), true, &tick)
        };
        // SAFETY: the mode is an immutable string exported by Foundation. The common modes include menu tracking.
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        timer
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.timer.borrow_mut().take() {
            timer.invalidate();
        }
    }
}

/// A button being watched, on the main thread. Dropping it takes the monitors and the timer away.
pub(crate) struct ButtonKey {
    shared: Rc<Shared>,
    /// Held for its `Drop`.
    _listeners: Listeners,
}

impl ButtonKey {
    /// Starts watching. None: macOS gave no monitor.
    pub(crate) fn start(
        code: u16,
        bit: u64,
        changed: impl Fn(Vec<Change>) + 'static,
    ) -> Option<ButtonKey> {
        let shared = Rc::new(Shared {
            watcher: RefCell::new(Watcher::new(code, bit)),
            changed: Box::new(changed),
            timer: RefCell::new(None),
            looks: Cell::new(0),
        });
        let heard = shared.clone();
        let listeners = Listeners::start(move |change| heard.hear(change))?;
        Some(ButtonKey {
            shared,
            _listeners: listeners,
        })
    }

    /// How often the timer has read the count.
    pub(crate) fn looks(&self) -> u32 {
        self.shared.looks.get()
    }

    /// Forgets a press whose release never came, so that the next press counts.
    pub(crate) fn forget(&self) {
        self.shared.watcher.borrow_mut().forget();
    }
}

impl Drop for ButtonKey {
    fn drop(&mut self) {
        self.shared.stop_timer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flags of a real keyboard: a modifier's own bit, the bit for either side, and 0x100 (not coalesced).
    const OPT: u64 = CGEventFlags::MaskAlternate.0;
    const SHIFT: u64 = CGEventFlags::MaskShift.0;
    const CONTROL: u64 = CGEventFlags::MaskControl.0;
    const FN: u64 = CGEventFlags::MaskSecondaryFn.0;
    const CAPS: u64 = CGEventFlags::MaskAlphaShift.0;
    const LOOSE: u64 = 0x100;
    const RIGHT_DOWN: u64 = OPT | 0x40 | LOOSE;
    const NOTHING: u64 = LOOSE;
    const LEFT_SHIFT: u64 = SHIFT | 0x2;

    /// The rig's start, since the Mac started.
    const BOOTED: u64 = 10_000;

    struct Rig {
        watcher: Watcher,
        start: Instant,
        count: u32,
        /// The key is down on the keyboard, heard or not.
        held: bool,
        /// When the count was last read.
        last: u64,
    }

    impl Rig {
        fn new(button: Button) -> Rig {
            let (code, bit) = button_key(button).expect("on a Mac");
            Rig {
                watcher: Watcher::new(code, bit),
                // Far enough from the start of the Mac for every `since`.
                start: Instant::now() + Duration::from_secs(10),
                count: 100,
                held: false,
                last: 0,
            }
        }

        fn at(&self, ms: u64) -> Reading {
            Reading {
                at: self.start + Duration::from_millis(ms),
                count: self.count,
                down: self.held,
                uptime: Duration::from_millis(BOOTED + ms),
            }
        }

        fn event(&mut self, ms: u64, code: u16, flags: u64) -> Vec<Change> {
            self.feed(ms, code, flags, false, false)
        }

        fn own(&mut self, ms: u64, code: u16, flags: u64) -> Vec<Change> {
            self.feed(ms, code, flags, true, false)
        }

        fn feed(&mut self, ms: u64, code: u16, flags: u64, own: bool, locked: bool) -> Vec<Change> {
            // Heard as it happens.
            if code == self.watcher.code && !own {
                self.held = flags & self.watcher.bit != 0;
                if self.held {
                    self.last = ms;
                }
            }
            self.hear(ms, ms, code, flags, own, locked)
        }

        /// A change made at `made`, heard at `heard`.
        fn hear(
            &mut self,
            made: u64,
            heard: u64,
            code: u16,
            flags: u64,
            own: bool,
            locked: bool,
        ) -> Vec<Change> {
            let change = Modifier {
                code,
                flags,
                own,
                at: Duration::from_millis(BOOTED + made),
            };
            let reading = self.at(heard);
            self.watcher.feed(change, reading, || locked)
        }

        /// Right Option down, with these other bits.
        fn press(&mut self, ms: u64, others: u64) -> Vec<Change> {
            self.event(ms, 61, RIGHT_DOWN | others)
        }

        fn let_go(&mut self, ms: u64) -> Vec<Change> {
            self.event(ms, 61, NOTHING)
        }

        /// One look at the count, at `ms`, however long after the last.
        fn look_once(&mut self, ms: u64) -> Vec<Change> {
            self.last = ms;
            let reading = self.at(ms);
            self.watcher.look(reading)
        }

        /// The timer's looks, every 25 ms up to `ms`.
        fn look(&mut self, ms: u64) -> Vec<Change> {
            let mut told = Vec::new();
            while self.last < ms {
                told.extend(self.look_once((self.last + 25).min(ms)));
            }
            told
        }
    }

    fn rig() -> Rig {
        Rig::new(Button::RightOption)
    }

    /// A rise that says the key came after `ms` from the start.
    fn typed(rig: &Rig, ms: i64) -> Change {
        let from = Duration::from_millis(ms.unsigned_abs());
        let since = if ms >= 0 {
            rig.start + from
        } else {
            rig.start - from
        };
        Change::Typed { since: Some(since) }
    }

    #[test]
    fn a_press_alone_counts_and_the_release_comes() {
        let mut rig = rig();
        assert_eq!(rig.press(0, 0), [Change::Down]);
        assert_eq!(
            rig.press(1, 0),
            [Change::Up, Change::Down],
            "a lost release"
        );
        assert_eq!(rig.let_go(50), [Change::Up]);
        assert_eq!(rig.let_go(60), []);
        // The left key is another one.
        assert_eq!(rig.event(100, 58, OPT | 0x20 | LOOSE), []);
        assert_eq!(rig.event(110, 58, NOTHING), []);
        // Caps Lock and Fn do not matter.
        assert_eq!(rig.press(200, CAPS | FN), [Change::Down]);
        assert_eq!(rig.let_go(300), [Change::Up]);
    }

    #[test]
    fn with_another_modifier_down_a_press_counts_only_once_it_is_up_again_soon() {
        for (code, flags) in [
            (56, LEFT_SHIFT),
            (59, CONTROL | 0x1),
            (55, COMMAND | 0x8),
            (58, OPT | 0x20),
            (60, SHIFT | 0x4),
            (62, CONTROL | 0x2000),
            (54, COMMAND | 0x10),
        ] {
            let mut rig = rig();
            assert_eq!(rig.event(0, code, flags | LOOSE), [], "{code}");
            assert_eq!(rig.press(10, flags), [], "{code}");
            assert_eq!(rig.let_go(100), [], "{code}: it never counted");
            assert_eq!(rig.event(110, code, NOTHING), [], "{code}");

            // The other one goes up in time, while the key is still down.
            assert_eq!(rig.press(1000, flags), [], "{code}");
            assert_eq!(rig.event(1200, code, RIGHT_DOWN), [Change::Down], "{code}");
            assert_eq!(rig.let_go(1500), [Change::Up], "{code}");

            // Too late.
            assert_eq!(rig.press(2000, flags), [], "{code}");
            assert_eq!(rig.event(2350, code, RIGHT_DOWN), [], "{code}");
            assert_eq!(rig.let_go(2400), [], "{code}");
        }
    }

    #[test]
    fn a_press_let_go_before_the_others_is_nothing() {
        let mut rig = rig();
        assert_eq!(rig.press(0, LEFT_SHIFT), []);
        assert_eq!(rig.let_go(50), []);
        assert_eq!(rig.event(60, 56, NOTHING), []);
    }

    #[test]
    fn a_shortcut_typed_while_waiting_does_not_count() {
        let mut rig = rig();
        assert_eq!(rig.press(0, LEFT_SHIFT), []);
        assert_eq!(
            rig.event(20, 55, RIGHT_DOWN | LEFT_SHIFT | COMMAND | 0x8),
            []
        );
        assert_eq!(rig.event(40, 55, RIGHT_DOWN | LEFT_SHIFT), []);
        assert_eq!(rig.event(60, 56, RIGHT_DOWN), []);
        assert_eq!(rig.let_go(100), []);
    }

    #[test]
    fn another_modifier_that_goes_down_during_the_hold_is_typing() {
        let mut rig = rig();
        assert_eq!(rig.press(0, 0), [Change::Down]);
        let typing = [Change::Typed { since: None }];
        assert_eq!(rig.event(400, 56, RIGHT_DOWN | LEFT_SHIFT), typing);
        assert_eq!(rig.event(500, 56, RIGHT_DOWN), [], "going up means nothing");
        assert_eq!(rig.event(600, 55, RIGHT_DOWN | COMMAND | 0x8), typing);
        // The left Option too, and one posted by another program, which sets no device bit.
        assert_eq!(rig.event(700, 58, RIGHT_DOWN | 0x20), typing);
        assert_eq!(rig.event(800, 59, RIGHT_DOWN | CONTROL), typing);
        // Caps Lock and Fn are not modifiers that count.
        assert_eq!(rig.event(900, 57, RIGHT_DOWN | CAPS), []);
        assert_eq!(rig.event(950, 63, RIGHT_DOWN | FN), []);
        assert_eq!(rig.let_go(1000), [Change::Up]);
        assert_eq!(rig.event(1100, 56, LEFT_SHIFT), [], "nothing is held");
    }

    #[test]
    fn our_own_command_v_is_ignored() {
        // Command of our paste is down for 100 ms. The press, as macOS may report it with that Command in its
        // flags, still counts; our events tell nothing.
        for merged in [0, COMMAND] {
            let mut rig = rig();
            assert_eq!(rig.own(0, 55, COMMAND), []);
            assert_eq!(rig.press(30, merged), [Change::Down], "{merged:#x}");
            assert_eq!(rig.own(100, 55, NOTHING), []);
            assert_eq!(rig.let_go(300), [Change::Up]);
        }
        // Our Command during a hold is not typing.
        let mut rig = rig();
        assert_eq!(rig.press(0, 0), [Change::Down]);
        assert_eq!(rig.own(10, 55, RIGHT_DOWN | COMMAND), []);
        assert_eq!(rig.own(110, 55, RIGHT_DOWN), []);
        // Once ours is up, a Command of someone else's counts again.
        assert_eq!(rig.let_go(200), [Change::Up]);
        assert_eq!(rig.press(300, COMMAND), []);
    }

    #[test]
    fn a_command_on_the_keyboard_counts_while_ours_is_down() {
        let mut rig = rig();
        rig.own(0, 55, COMMAND);
        assert_eq!(rig.press(10, COMMAND | 0x8), []);
    }

    /// macOS's count, refreshed every 500 ms `phase` ms after the press, for keys typed at these times.
    fn shown(keys: &[i64], phase: i64, now: i64) -> u32 {
        let beat = phase + (now - phase).div_euclid(500) * 500;
        u32::try_from(keys.iter().filter(|&&key| key < beat).count()).expect("few")
    }

    /// The `since` of every rise, as ms from the press, for one key typed at `key` ms after it (before: negative).
    fn sinces(phase: i64, key: i64) -> Vec<i64> {
        let mut rig = rig();
        let keys = [key];
        rig.count = shown(&keys, phase, 0);
        assert_eq!(rig.press(0, 0), [Change::Down]);
        let mut sinces = Vec::new();
        for now in (25..=2400).step_by(25) {
            rig.count = shown(&keys, phase, now);
            for change in rig.look_once(now.unsigned_abs()) {
                let Change::Typed { since } = change else {
                    panic!("only a rise is expected")
                };
                let since = since.expect("a time");
                let ms = match since.checked_duration_since(rig.start) {
                    Some(after) => i64::try_from(after.as_millis()),
                    None => i64::try_from(rig.start.duration_since(since).as_millis()).map(|b| -b),
                };
                sinces.push(ms.expect("a few seconds"));
            }
        }
        sinces
    }

    #[test]
    fn since_never_claims_more_than_is_known_at_any_place_of_the_beat() {
        for phase in 0..500 {
            for key in (-600..=1600).step_by(7) {
                let found = sinces(phase, key);
                for since in &found {
                    assert!(*since < key, "phase {phase}, key {key}: since {since}");
                }
                if key < 0 {
                    // A key typed before the press is never taken to have come after it.
                    assert!(
                        found.iter().all(|s| *s < 0),
                        "phase {phase}, key {key}: {found:?}"
                    );
                }
                // Typed well after the press, it is surely after it, and seen.
                if (600..=1100).contains(&key) {
                    assert!(
                        matches!(found.as_slice(), [s] if *s >= 0),
                        "phase {phase}, key {key}: {found:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn since_is_the_reading_before_less_the_beat_and_the_reserve() {
        // Beats at 0, 500, 1000: the key at 800 shows at the reading at 1000, the one before was at 975.
        assert_eq!(sinces(0, 800), [425]);
        // The same key with the beat at 250: it shows at 1250, the reading before at 1225.
        assert_eq!(sinces(250, 800), [675]);
        // A key just before the press shows at the first beat after it and claims nothing.
        assert_eq!(sinces(400, -10), [-175]);
    }

    #[test]
    fn a_new_press_is_told_before_a_rise_of_the_press_before() {
        let mut rig = rig();
        rig.press(0, 0);
        assert_eq!(rig.look(150), []);
        rig.let_go(160);
        // The beat came, and the second press is made before the next look.
        rig.count += 1;
        let changes = rig.press(180, 0);
        assert_eq!(changes, [Change::Down, typed(&rig, 150 - 550)]);
    }

    #[test]
    fn the_count_is_read_for_1600_ms_after_a_press_and_no_longer() {
        let mut rig = rig();
        assert!(!rig.watcher.watching());
        rig.press(0, 0);
        assert!(rig.watcher.watching());
        rig.let_go(100);
        assert!(rig.watcher.watching(), "a tap waits for a second one");
        assert_eq!(rig.look(1575), []);
        assert!(rig.watcher.watching());
        rig.count += 1;
        assert_eq!(rig.look(1600).len(), 1, "the last look");
        assert!(!rig.watcher.watching());
        rig.count += 1;
        assert_eq!(rig.look(1700), []);
    }

    #[test]
    fn a_press_behind_the_lock_screen_is_nothing() {
        let mut rig = rig();
        assert_eq!(rig.feed(0, 61, RIGHT_DOWN, false, true), []);
        assert!(!rig.watcher.watching());
        rig.count += 1;
        assert_eq!(rig.look(25), []);
        assert_eq!(rig.event(30, 56, RIGHT_DOWN | LEFT_SHIFT), []);
        assert_eq!(rig.let_go(100), []);
        assert_eq!(rig.press(200, 0), [Change::Down]);
    }

    #[test]
    fn a_press_forgotten_after_sleep_does_not_swallow_the_next() {
        let mut rig = rig();
        rig.press(0, 0);
        rig.watcher.forget();
        assert_eq!(rig.press(5000, 0), [Change::Down], "no release is owed");
        assert_eq!(rig.let_go(5100), [Change::Up]);
        rig.press(6000, LEFT_SHIFT);
        rig.watcher.forget();
        assert_eq!(rig.event(6100, 56, RIGHT_DOWN), [], "nothing waits");
    }

    #[test]
    fn a_release_that_was_not_heard_does_not_let_the_others_count_it() {
        let mut rig = rig();
        assert_eq!(rig.press(0, LEFT_SHIFT), []);
        // Shift goes up and the flags no longer say that Right Option is down.
        assert_eq!(rig.event(100, 56, NOTHING), []);
    }

    #[test]
    fn a_locked_press_stops_the_watch_of_the_press_before() {
        let mut rig = rig();
        rig.press(0, 0);
        rig.let_go(100);
        assert_eq!(rig.feed(200, 61, RIGHT_DOWN, false, true), []);
        assert!(!rig.watcher.watching());
    }

    #[test]
    fn after_sleep_nobody_knows_that_our_command_was_down() {
        let mut rig = rig();
        rig.own(0, 55, COMMAND);
        rig.watcher.forget();
        assert_eq!(rig.press(10, COMMAND), []);
    }

    #[test]
    fn fn_is_watched_like_the_others() {
        let mut rig = Rig::new(Button::Fn);
        assert_eq!(rig.event(0, 63, FN | LOOSE), [Change::Down]);
        assert_eq!(
            rig.event(10, 56, FN | LEFT_SHIFT),
            [Change::Typed { since: None }]
        );
        assert_eq!(rig.event(20, 56, FN), []);
        assert_eq!(rig.event(30, 63, NOTHING), [Change::Up]);
        assert_eq!(rig.event(100, 63, FN | OPT | 0x20), []);
        assert_eq!(rig.event(200, 58, FN), [Change::Down]);
    }

    #[test]
    fn the_right_control_is_watched_like_the_others() {
        let mut rig = Rig::new(Button::RightControl);
        assert_eq!(rig.event(0, 62, CONTROL | 0x2000), [Change::Down]);
        assert_eq!(rig.event(20, 62, NOTHING), [Change::Up]);
        assert_eq!(rig.event(100, 62, CONTROL | 0x2000 | 0x1), []);
        assert_eq!(rig.event(200, 59, CONTROL | 0x2000), [Change::Down]);
    }

    #[test]
    fn a_pair_of_keys_is_not_a_mac_button() {
        assert!(button_key(Button::ControlMeta).is_none());
        assert_eq!(button_key(Button::Fn).map(|(code, _)| code), Some(63));
    }

    #[test]
    fn a_rise_with_the_key_already_up_tells_the_release_first() {
        let mut rig = rig();
        assert_eq!(rig.press(0, 0), [Change::Down]);
        assert_eq!(rig.look(800), []);
        // Let go and a letter typed, and the timer runs before the change of the release is heard.
        rig.held = false;
        rig.count += 1;
        assert_eq!(rig.look(825), [Change::Up, typed(&rig, 800 - 550)]);
        assert_eq!(rig.event(826, 61, NOTHING), [], "told already");
        assert_eq!(rig.press(1000, 0), [Change::Down]);
        assert_eq!(rig.let_go(1100), [Change::Up]);
        // Without a rise nothing is hurried: the release tells itself.
        assert_eq!(rig.press(2000, 0), [Change::Down]);
        rig.held = false;
        assert_eq!(rig.look(2100), []);
        assert_eq!(rig.event(2101, 61, NOTHING), [Change::Up]);
    }

    #[test]
    fn a_late_reading_tells_no_key_that_may_have_come_during_the_wait() {
        let mut rig = rig();
        rig.press(0, 0);
        assert_eq!(rig.look(200), []);
        // The main thread waits until 900. A release, a letter and a new press may all be on their way, so the
        // bit, which says down, proves nothing.
        rig.count += 1;
        assert_eq!(rig.look_once(900), []);
        // Nor does a rise found soon after, which may count a key typed during the wait.
        rig.count += 1;
        assert_eq!(rig.look(925), []);
        // A key that surely came after the wait is told as ever.
        assert_eq!(rig.look(1475), []);
        rig.count += 1;
        assert_eq!(rig.look(1500), [typed(&rig, 1475 - 550)]);

        // As long a wait as two looks and a little is no wait.
        let mut rig = Rig::new(Button::RightOption);
        rig.press(0, 0);
        assert_eq!(rig.look(700), []);
        rig.count += 1;
        assert_eq!(rig.look_once(800), [typed(&rig, 700 - 550)]);
    }

    #[test]
    fn a_late_reading_with_the_key_up_still_tells_the_release() {
        let mut rig = rig();
        rig.press(0, 0);
        assert_eq!(rig.look(800), []);
        rig.held = false;
        rig.count += 1;
        assert_eq!(rig.look_once(2900), [Change::Up]);
    }

    #[test]
    fn a_press_heard_late_with_the_key_up_again_is_still_told() {
        let mut rig = rig();
        // A tap, pressed at 0 and let go at 100, both heard at 1000: it may be the one that ends hands-free.
        assert_eq!(
            rig.hear(0, 1000, 61, RIGHT_DOWN, false, false),
            [Change::Down]
        );
        assert!(!rig.watcher.watching(), "nothing of it can be typed into");
        assert_eq!(rig.hear(100, 1000, 61, NOTHING, false, false), [Change::Up]);
        // A hold heard when it is over is told as one, or it would pass for half a double-tap. Before the `Up`.
        assert_eq!(
            rig.hear(2000, 3000, 61, RIGHT_DOWN, false, false),
            [Change::Down]
        );
        assert_eq!(
            rig.hear(2300, 3000, 61, NOTHING, false, false),
            [Change::Typed { since: None }, Change::Up]
        );
        // One a moment shorter than that is a tap.
        rig.hear(4000, 5000, 61, RIGHT_DOWN, false, false);
        assert_eq!(
            rig.hear(4299, 5000, 61, NOTHING, false, false),
            [Change::Up]
        );
        // Heard late and still held: somebody is waiting to speak, and the release may look however it looks.
        rig.held = true;
        assert_eq!(
            rig.hear(6000, 6900, 61, RIGHT_DOWN, false, false),
            [Change::Down]
        );
        rig.held = false;
        assert_eq!(rig.let_go(7000), [Change::Up]);
        // A tap of which only the release is waited for is a tap.
        rig.hear(8000, 8200, 61, RIGHT_DOWN, false, false);
        assert_eq!(
            rig.hear(8299, 8299, 61, NOTHING, false, false),
            [Change::Up]
        );
    }

    #[test]
    fn a_double_tap_heard_all_at_once_is_told_as_one() {
        let mut rig = rig();
        let told: Vec<Change> = [
            (1000, RIGHT_DOWN),
            (1100, NOTHING),
            (1200, RIGHT_DOWN),
            (1300, NOTHING),
        ]
        .into_iter()
        .flat_map(|(made, flags)| rig.hear(made, 1550, 61, flags, false, false))
        .collect();
        assert_eq!(told, [Change::Down, Change::Up, Change::Down, Change::Up]);
    }

    #[test]
    fn a_forgotten_press_leaves_nothing_of_the_late_one() {
        let mut rig = rig();
        rig.hear(0, 1000, 61, RIGHT_DOWN, false, false);
        rig.watcher.forget();
        assert_eq!(rig.press(2000, 0), [Change::Down]);
        assert_eq!(rig.let_go(2900), [Change::Up]);
        // Nor after a release that was never heard: the press after it is its own.
        rig.hear(3000, 4000, 61, RIGHT_DOWN, false, false);
        assert_eq!(rig.press(5000, 0), [Change::Up, Change::Down]);
        assert_eq!(rig.let_go(5900), [Change::Up]);
    }

    #[test]
    fn a_shift_let_go_in_time_counts_however_late_it_is_heard() {
        let mut rig = rig();
        assert_eq!(rig.press(0, LEFT_SHIFT), []);
        // Shift up 100 ms after the press, heard 900 ms after it, the key still held.
        assert_eq!(
            rig.hear(100, 900, 56, RIGHT_DOWN, false, false),
            [Change::Down]
        );
        assert_eq!(rig.let_go(1000), [Change::Up]);

        // And with the key up again by then: told all the same, as short as it was.
        let mut rig = Rig::new(Button::RightOption);
        assert_eq!(rig.press(0, LEFT_SHIFT), []);
        rig.held = false;
        assert_eq!(
            rig.hear(100, 900, 56, RIGHT_DOWN, false, false),
            [Change::Down]
        );
        assert_eq!(rig.hear(200, 900, 61, NOTHING, false, false), [Change::Up]);

        // The key's own hold says how long it was, also when it began to count only as Shift went up: 300 ms on the
        // key and 100 of them after the Shift is no tap.
        let mut rig = Rig::new(Button::RightOption);
        assert_eq!(rig.press(0, LEFT_SHIFT), []);
        rig.held = false;
        rig.hear(200, 900, 56, RIGHT_DOWN, false, false);
        assert_eq!(
            rig.hear(300, 900, 61, NOTHING, false, false),
            [Change::Typed { since: None }, Change::Up]
        );
    }

    #[test]
    fn an_event_without_a_time_of_its_own_counts_as_new() {
        let mut rig = rig();
        let change = Modifier {
            code: 61,
            flags: RIGHT_DOWN,
            own: false,
            at: Duration::ZERO,
        };
        let reading = rig.at(0);
        assert_eq!(rig.watcher.feed(change, reading, || false), [Change::Down]);
        // Its release has a time. How long the key was held is then unknown, not the whole of the time since the Mac
        // started: a tap stays one.
        rig.held = false;
        assert_eq!(rig.let_go(100), [Change::Up]);

        // With the key up at the press, it is watched all the same: nothing says that it was heard late.
        let mut rig = Rig::new(Button::RightOption);
        rig.watcher.feed(change, rig.at(1000), || false);
        assert!(rig.watcher.watching());
    }

    #[test]
    fn a_press_heard_late_and_still_held_is_watched_like_any_other() {
        let mut rig = rig();
        rig.held = true;
        assert_eq!(
            rig.hear(0, 900, 61, RIGHT_DOWN, false, false),
            [Change::Down]
        );
        // A shortcut typed with it after that is still noticed.
        rig.look(1500);
        rig.count += 1;
        assert_eq!(rig.look(1525), [typed(&rig, 950)]);
    }

    /// The same run of numbers for the same seed: a failure can be looked at again.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// What the runs of the stall model came to, by the core's rule: a key typed after the press, told within 1.5 s
    /// of it and before the release, drops the recording.
    #[derive(Debug, Default)]
    struct Count {
        /// Holds whose recording started while the key was down, with no key typed during them.
        holds: u32,
        /// Of those, dropped all the same.
        lost: u32,
        /// Told as let go while still held.
        cut: u32,
        /// Told as down and never as up.
        stuck: u32,
        /// Holds with a key typed during them, and how many of those were dropped for it.
        shortcuts: u32,
        noticed: u32,
    }

    /// One or two holds with letters typed around them, on a Mac whose main thread waits once or twice, up to 2.5 s.
    /// The changes of the key queue up, and the timer runs once, before, between or after them.
    fn stalled_run(dice: &mut Dice, count: &mut Count) {
        let phase = dice.below(500);
        let mut letters = Vec::new();
        if dice.below(2) == 0 {
            letters.push(1999 - dice.below(600));
        }
        // When each hold starts and ends, and whether a letter is typed during it.
        let mut holds = Vec::new();
        let mut at = 2000;
        for _ in 0..=dice.below(2) {
            let up = at + 300 + dice.below(2700);
            let shortcut = up - at > 1050 && dice.below(4) == 0;
            if shortcut {
                letters.push(at + 600 + dice.below(400));
            }
            holds.push((at, up, shortcut));
            at = up + 60 + dice.below(1000);
            if dice.below(4) != 0 {
                letters.push(up + 1 + dice.below(at - up - 20));
            }
        }

        let mut starts: Vec<u64> = (0..=dice.below(2))
            .map(|_| 1500 + dice.below(at - 1000))
            .collect();
        starts.sort_unstable();
        let mut stalls: Vec<(u64, u64)> = Vec::new();
        for from in starts {
            if stalls.last().is_none_or(|&(_, to)| from > to) {
                stalls.push((from, from + dice.below(2500)));
            }
        }
        // When something made at `ms` is heard, or a look due then is taken.
        let heard = |ms: u64| {
            let stall = stalls.iter().find(|&&(from, to)| from <= ms && ms < to);
            stall.map_or(ms, |&(_, to)| to)
        };
        let changes: Vec<(u64, usize, bool)> = holds
            .iter()
            .enumerate()
            .flat_map(|(i, &(down, up, _))| [(down, i, true), (up, i, false)])
            .collect();

        let mut rig = rig();
        let mut next = 0;
        let mut tick: Option<u64> = None;
        // The hold whose `Down` was told and not its `Up`, when it was told, and whether it was dropped.
        let mut told: Option<(usize, u64, bool)> = None;
        loop {
            let change = changes.get(next).map(|&c| (heard(c.0), c));
            let look_first = match (tick.map(heard), change) {
                (Some(look), Some((then, _))) => {
                    look < then || (look == then && dice.below(2) == 0)
                }
                (look, _) => look.is_some(),
            };
            let now = match (look_first, tick, change) {
                (true, Some(look), _) => heard(look),
                (false, _, Some((then, _))) => then,
                _ => break,
            };
            // Without a bound a watch that never ends would hang this test instead of failing it.
            assert!(now < at + 10_000, "still looking long after the last key");
            let beat = phase + 500 * ((now + 500 - phase) / 500) - 500;
            rig.count =
                u32::try_from(letters.iter().filter(|&&key| key < beat).count()).expect("few");
            rig.held = holds.iter().any(|&(down, up, _)| down <= now && now < up);
            let (heard_changes, of) = match change {
                Some((_, (made, i, down))) if !look_first => {
                    next += 1;
                    let flags = if down { RIGHT_DOWN } else { NOTHING };
                    let out: Vec<Change> = rig.hear(made, now, 61, flags, false, false);
                    (out, i)
                }
                _ => (rig.look_once(now).into_iter().collect(), 0),
            };
            tick = match (rig.watcher.watching(), tick) {
                (false, _) => None,
                (true, Some(due)) if !look_first => Some(due),
                (true, _) => Some(now + 25),
            };
            for change in heard_changes {
                match change {
                    Change::Down => {
                        let (down, up, shortcut) = holds[of];
                        if down <= now && now < up {
                            count.holds += u32::from(!shortcut);
                            count.shortcuts += u32::from(shortcut);
                        }
                        told = Some((of, now, !(down <= now && now < up)));
                    }
                    Change::Up => {
                        if let Some((i, ..)) = told.take() {
                            let (down, up, _) = holds[i];
                            count.cut += u32::from(down <= now && now < up);
                        }
                    }
                    Change::Typed { since } => {
                        if let Some((i, pressed, false)) = told
                            && now - pressed <= 1500
                            && since.is_none_or(|s| s >= rig.start + Duration::from_millis(pressed))
                        {
                            told = Some((i, pressed, true));
                            if holds[i].2 {
                                count.noticed += 1;
                            } else {
                                count.lost += 1;
                            }
                        }
                    }
                }
            }
        }
        count.stuck += u32::from(told.is_some());
    }

    #[test]
    fn no_wait_of_the_main_thread_loses_a_dictation() {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
        let mut count = Count::default();
        for _ in 0..20_000 {
            stalled_run(&mut dice, &mut count);
        }
        assert_eq!((count.lost, count.cut, count.stuck), (0, 0, 0), "{count:?}");
        assert!(count.holds > 15_000, "{count:?}");
        // Not by telling nothing: most shortcuts are still noticed.
        assert!(count.noticed * 2 > count.shortcuts, "{count:?}");
        println!("{count:?}");
    }
}
