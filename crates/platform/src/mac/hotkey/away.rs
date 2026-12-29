//! The user has left: the Mac goes to sleep, the screen locks or another user takes over. A recording then
//! ends, because nobody is there to end it and the microphone must not stay on. What was said is kept.
//!
//! The core's events are all there is to say it with: letting go of a held key finishes a dictation, and so
//! does another press in hands-free. A display that only goes dark ends nothing.

use std::time::{Duration, Instant};

use dhvani_core::Event;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSNotificationName,
    NSNotificationSuspensionBehavior, NSObject, NSObjectProtocol, NSString,
};

use super::Wire;

/// The screen's two notices. No header of the SDK has these names, so a test holds them to the letter.
pub(super) const LOCKED: &str = "com.apple.screenIsLocked";
pub(super) const UNLOCKED: &str = "com.apple.screenIsUnlocked";

/// A key that moved less than this long ago leaves nothing to keep, and the core's two short windows are not
/// over: a press under 300 ms is a tap, and a second one 400 ms after it starts hands-free. A release sent
/// early in that second press would turn it hands-free, and a press sent just after a tap would start a
/// recording. Both would leave the microphone on. A whole second, because the core reads its clock a little
/// later than the hotkey does.
const SETTLE: Duration = Duration::from_secs(1);

fn recently(at: Option<Instant>, now: Instant) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) < SETTLE)
}

/// Whether a release that is still owed may be made up for as the user comes back. Not while something is
/// recorded, whose end does it. And not for a press just made, which the app may not have come to: that key is
/// down now, and a chord without modifiers cannot be asked, so it would get a release it did not have.
pub(super) fn may_make_up(wire: &Wire, now: Instant) -> bool {
    !wire.recording && !recently(wire.down_at, now)
}

/// What to send when the user leaves at `now`. Once something was sent for a recording, nothing more is, until
/// it is over: closing the lid gives sleep and lock before the app has answered, and the second would start a
/// recording again.
pub(super) fn ending(wire: &mut Wire, now: Instant) -> Vec<Event> {
    if wire.ended {
        return Vec::new();
    }
    if !wire.recording {
        // The app may still have a press to come to, and would start recording after this notice. Nothing here
        // can tell: its main thread can be held for more than a second, and Esc being let go may answer an
        // earlier press, as when the core drops a tap with the next press already waiting. So a cancel always
        // goes behind whatever went out. Where nothing is recorded it does nothing, so it does not count as the
        // end of anything.
        return vec![Event::Cancel];
    }
    wire.ended = true;
    if recently(wire.down_at, now) || recently(wire.up_at, now) {
        vec![Event::Cancel]
    } else if wire.down {
        // The key itself stays "down": its real release is still to come, or to be made up for.
        vec![Event::KeyUp]
    } else {
        // Hands-free, which a press finishes. The recording may have ended by itself in the meantime (the
        // microphone went, the longest length), and then the press would start one. The cancel behind it takes
        // that back, and does nothing otherwise.
        vec![
            Event::KeyDown {
                release_visible: false,
            },
            Event::Cancel,
        ]
    }
}

/// What the notices call.
struct Handlers {
    left: Box<dyn Fn()>,
    back: Box<dyn Fn()>,
}

define_class!(
    // SAFETY:
    // - NSObject asks nothing of its subclasses.
    // - `Observer` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniAwayObserver"]
    #[ivars = Handlers]
    struct Observer;

    impl Observer {
        #[unsafe(method(left:))]
        fn left(&self, _notice: &NSNotification) {
            (self.ivars().left)();
        }

        #[unsafe(method(back:))]
        fn back(&self, _notice: &NSNotification) {
            (self.ivars().back)();
        }
    }

    unsafe impl NSObjectProtocol for Observer {}
);

impl Observer {
    fn new(mtm: MainThreadMarker, handlers: Handlers) -> Retained<Observer> {
        let this = Observer::alloc(mtm).set_ivars(handlers);
        // SAFETY: NSObject's `init` takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }
}

/// The observers, on the main thread. Dropping it takes them away.
pub(super) struct Away {
    observer: Retained<Observer>,
}

impl Away {
    /// Calls `left` when the user leaves and `back` when they return. The screen's notices are asked for
    /// under `locked` and `unlocked`, so that a check can make up its own.
    pub(super) fn watch(
        mtm: MainThreadMarker,
        locked: &str,
        unlocked: &str,
        left: impl Fn() + 'static,
        back: impl Fn() + 'static,
    ) -> Away {
        let handlers = Handlers {
            left: Box::new(left),
            back: Box::new(back),
        };
        let observer = Observer::new(mtm, handlers);
        // SAFETY: AppKit exports these names as immutable strings.
        let (leaving, returning) = unsafe {
            (
                [
                    NSWorkspaceWillSleepNotification,
                    NSWorkspaceSessionDidResignActiveNotification,
                ],
                [
                    NSWorkspaceDidWakeNotification,
                    NSWorkspaceSessionDidBecomeActiveNotification,
                ],
            )
        };
        for name in leaving {
            watch_workspace(&observer, sel!(left:), name);
        }
        for name in returning {
            watch_workspace(&observer, sel!(back:), name);
        }
        watch_screen(&observer, sel!(left:), locked);
        watch_screen(&observer, sel!(back:), unlocked);
        Away { observer }
    }
}

/// The observer as the plain object the notification centres take.
fn object(observer: &Observer) -> &AnyObject {
    observer
}

fn watch_workspace(observer: &Observer, selector: Sel, name: &NSNotificationName) {
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: `Observer` implements both selectors, each taking the one argument a notification hands over,
    // and `Away` removes the observer before letting it go.
    unsafe {
        center.addObserver_selector_name_object(object(observer), selector, Some(name), None)
    };
}

/// The screen's notices come from another process, and macOS holds those back from an app that is not the one
/// in front unless it asks for them at once, which a menu-bar app has to.
fn watch_screen(observer: &Observer, selector: Sel, name: &str) {
    let center = NSDistributedNotificationCenter::defaultCenter();
    // SAFETY: as above.
    unsafe {
        center.addObserver_selector_name_object_suspensionBehavior(
            object(observer),
            selector,
            Some(&NSString::from_str(name)),
            None,
            NSNotificationSuspensionBehavior::DeliverImmediately,
        );
    }
}

impl Drop for Away {
    fn drop(&mut self) {
        let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
        let screen = NSDistributedNotificationCenter::defaultCenter();
        // SAFETY: removing an observer is valid for any object that was added.
        unsafe {
            workspace.removeObserver(object(&self.observer));
            screen.removeObserver(object(&self.observer));
        }
    }
}

#[cfg(test)]
mod tests;
