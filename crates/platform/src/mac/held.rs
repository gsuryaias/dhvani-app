//! Keys this program holds down, so that none stays down when it ends: the Command of a paste, and what the test
//! tools press. A modifier left down turns whatever is typed next into a shortcut, in every app.
//!
//! Each is let go at the level where it was pressed: a release posted into the session does not clear what was
//! pressed as a keyboard's. SIGKILL cannot be helped.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};

use super::keys::{RIGHT_CONTROL_BIT, RIGHT_OPTION_BIT, code};

/// How long a posted release gets to arrive before the program may end: one posted just before the exit is lost.
/// (Measured with an F19 posted at the hardware level: gone 5 times of 8 without a wait, and never with this one.)
#[doc(hidden)]
pub const ARRIVES: Duration = Duration::from_millis(200);

/// Where a key was pressed.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Into the session's events, to whatever has the focus.
    Session,
    /// As a keyboard's. Only the test tools post there.
    Hardware,
    /// To one process.
    Process(i32),
}

impl Level {
    /// The state of the keys that a release there goes by.
    fn state(self) -> CGEventSourceStateID {
        match self {
            Level::Hardware => CGEventSourceStateID::HIDSystemState,
            Level::Session | Level::Process(_) => CGEventSourceStateID::CombinedSessionState,
        }
    }
}

/// One key that is down, and what lets it go.
struct Down {
    id: u64,
    code: u16,
    level: Level,
}

static DOWN: Mutex<Vec<Down>> = Mutex::new(Vec::new());
/// When a release was last posted, and what it and those just before it let go: so lately that the state of the keys
/// may not show it yet, and a release that went by the state would press it again.
static RELEASED: Mutex<Option<(Instant, CGEventFlags)>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A panic elsewhere must not keep a key down.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A key that is down. [`Held::let_go`] releases it. So does dropping it, which then waits for the release to arrive:
/// whoever drops it is on the way out.
#[doc(hidden)]
#[must_use = "dropped at once, the key is let go at once"]
pub struct Held(u64);

impl Held {
    /// Takes note of a key. Call it before the press is posted, so that nothing can end the program in between.
    pub fn note(code: u16, level: Level) -> Held {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        lock(&DOWN).push(Down { id, code, level });
        if let Some((_, gone)) = lock(&RELEASED).as_mut() {
            *gone = without(*gone, own(code));
        }
        Held(id)
    }

    /// Lets go of it, in the ordinary course of things.
    pub fn let_go(self) {
        release(|down| down.id == self.0);
    }

    /// Something else has already posted its release.
    pub fn forget(self) {
        lock(&DOWN).retain(|down| down.id != self.0);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // After `let_go` there is nothing left to do.
        if release(|down| down.id == self.0) > 0 {
            settle();
        }
    }
}

/// Lets go of everything noted, the last pressed first, and says how many there were. From any thread.
#[doc(hidden)]
pub fn let_go_of_all() -> usize {
    release(|_| true)
}

/// Lets go of whichever of these keys is down at this level, noted or not, and says how many: the clean-up after a
/// test.
#[doc(hidden)]
pub fn let_go_what_is_down(codes: &[u16], level: Level) -> usize {
    // One look for all of them: what one release lets go may not show yet at the next, or may show too soon for the
    // other side's key to be let go as well.
    let down = CGEventSource::flags_state(level.state());
    let held = codes.iter().filter(|&&code| down.intersects(own(code)));
    held.map(|&code| post_release(code, level)).count()
}

/// Before the program ends: gives a release that was just posted time to arrive.
#[doc(hidden)]
pub fn settle() {
    let released = *lock(&RELEASED);
    if let Some((at, _)) = released {
        std::thread::sleep(ARRIVES.saturating_sub(at.elapsed()));
    }
}

/// Releases the noted keys that `which` picks, and says how many.
fn release(which: impl Fn(&Down) -> bool) -> usize {
    // Under one lock, so that a signal's thread that finds nothing knows that the releases are posted.
    let mut list = lock(&DOWN);
    let mut count = 0;
    for index in (0..list.len()).rev() {
        if which(&list[index]) {
            let down = list.remove(index);
            post_release(down.code, down.level);
            count += 1;
        }
    }
    count
}

fn post_release(code: u16, level: Level) {
    let state = level.state();
    let mut released = lock(&RELEASED);
    let gone = going(*released, Instant::now(), code);
    let event = release_event(code, state, CGEventSource::flags_state(state), gone);
    match level {
        Level::Session => CGEvent::post(CGEventTapLocation::SessionEventTap, event.as_deref()),
        Level::Hardware => CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref()),
        Level::Process(pid) => CGEvent::post_to_pid(pid, event.as_deref()),
    }
    *released = Some((Instant::now(), gone));
}

/// What a release does not say is down: its own key, and what was let go so lately that the state may still show it.
fn going(released: Option<(Instant, CGEventFlags)>, now: Instant, code: u16) -> CGEventFlags {
    let lately = released
        .filter(|(at, _)| now.saturating_duration_since(*at) < ARRIVES)
        .map_or(CGEventFlags::empty(), |(_, gone)| gone);
    lately | own(code)
}

/// The release of a key, while `now` are the modifiers that are down, `gone` of them already let go. Not with empty
/// flags: those say that every other key is up too, and the session believes it until that key moves again
/// (measured), which ended a dictation whose key was pressed during a paste.
fn release_event(
    code: u16,
    state: CGEventSourceStateID,
    now: CGEventFlags,
    gone: CGEventFlags,
) -> Option<CFRetained<CGEvent>> {
    let source = CGEventSource::new(state);
    let event = CGEvent::new_keyboard_event(source.as_deref(), code, false);
    CGEvent::set_flags(event.as_deref(), without(now, gone));
    event
}

/// What a release says of the modifiers: what is down now, less what it lets go.
fn without(flags: CGEventFlags, gone: CGEventFlags) -> CGEventFlags {
    CGEventFlags(flags.0 & !gone.0)
}

/// What says that this key is down: its general flag and the bits of its two sides (`IOLLEvent.h`).
fn own(code: u16) -> CGEventFlags {
    CGEventFlags(match code {
        code::COMMAND | code::RIGHT_COMMAND => CGEventFlags::MaskCommand.0 | 0x8 | 0x10,
        code::SHIFT | code::RIGHT_SHIFT => CGEventFlags::MaskShift.0 | 0x2 | 0x4,
        code::OPTION | code::RIGHT_OPTION => {
            CGEventFlags::MaskAlternate.0 | 0x20 | RIGHT_OPTION_BIT
        }
        code::CONTROL | code::RIGHT_CONTROL => {
            CGEventFlags::MaskControl.0 | 0x1 | RIGHT_CONTROL_BIT
        }
        // Fn itself, and a function key, which carries Fn: a release that kept it would leave Fn down.
        _ => CGEventFlags::MaskSecondaryFn.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMAND: u64 = CGEventFlags::MaskCommand.0 | 0x8 | 0x10;

    /// Right Option and left Shift held, and Caps Lock on.
    const OTHERS: u64 = CGEventFlags::MaskAlternate.0
        | RIGHT_OPTION_BIT
        | CGEventFlags::MaskShift.0
        | 0x2
        | CGEventFlags::MaskAlphaShift.0
        | 0x100;

    #[test]
    fn a_release_says_nothing_of_other_keys() {
        // And our Command: only Command goes.
        let less = |flags, code| without(CGEventFlags(flags), own(code)).0;
        let with_command = OTHERS | COMMAND;
        assert_eq!(less(with_command, code::COMMAND), OTHERS);
        assert_eq!(less(CGEventFlags::MaskCommand.0, code::COMMAND), 0);
        let option = less(with_command, code::RIGHT_OPTION);
        assert_eq!(
            option & (CGEventFlags::MaskAlternate.0 | RIGHT_OPTION_BIT),
            0
        );
        assert_eq!(option & COMMAND, COMMAND);
        assert_eq!(less(0x0002_0102, code::SHIFT), 0x100);
        assert_eq!(less(0x0004_2000, code::RIGHT_CONTROL), 0);
        let fn_key = CGEventFlags::MaskSecondaryFn.0 | OTHERS;
        assert_eq!(less(fn_key, code::FUNCTION), OTHERS);
        // F19, which carries Fn.
        assert_eq!(less(fn_key, 80), OTHERS);
    }

    #[test]
    fn the_release_event_carries_what_is_down_now() {
        // Made and not posted: what a paste's Command up says while somebody holds Right Option.
        let state = CGEventSourceStateID::CombinedSessionState;
        let now = CGEventFlags(OTHERS | COMMAND);
        let event = release_event(code::COMMAND, state, now, own(code::COMMAND)).expect("an event");
        assert_eq!(CGEvent::flags(Some(&event)).0, OTHERS);
    }

    #[test]
    fn a_release_leaves_out_what_was_let_go_just_before_it() {
        let (option, command) = (own(code::RIGHT_OPTION), own(code::COMMAND));
        let at = Instant::now();
        let released = Some((at, command));
        let soon = at + ARRIVES / 2;
        assert_eq!(
            going(released, soon, code::RIGHT_OPTION).0,
            (command | option).0
        );
        // Later the state says it itself: whoever holds Command then, holds it.
        assert_eq!(
            going(released, at + ARRIVES, code::RIGHT_OPTION).0,
            option.0
        );
        assert_eq!(going(None, at, code::RIGHT_OPTION).0, option.0);
    }

    #[test]
    fn a_release_goes_by_the_state_of_its_level() {
        assert_eq!(
            Level::Hardware.state(),
            CGEventSourceStateID::HIDSystemState
        );
        for level in [Level::Session, Level::Process(1)] {
            assert_eq!(level.state(), CGEventSourceStateID::CombinedSessionState);
        }
    }

    #[test]
    fn what_is_forgotten_is_not_let_go() {
        // Nothing is posted here: both are taken back before anything could release them.
        let one = Held::note(code::COMMAND, Level::Process(-1));
        let two = Held::note(code::SHIFT, Level::Process(-1));
        let noted = |id| lock(&DOWN).iter().any(|down| down.id == id);
        let (first, second) = (one.0, two.0);
        assert!(noted(first) && noted(second) && first != second);
        one.forget();
        assert!(!noted(first) && noted(second));
        two.forget();
        assert!(!noted(second));
        // No test lets anything go, so a release here would be theirs.
        assert!(lock(&RELEASED).is_none(), "a release was posted");
    }
}
