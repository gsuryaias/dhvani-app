//! The one hotkey. Keys pressed together go to the system's hotkey service (Carbon, through
//! `global-hotkey`), which needs no permission and says when they are let go. A single button is watched by
//! hearing the modifier keys change and counting what else is typed (`button.rs`), which needs no permission
//! either. A recording ends when the user leaves ([`away`]).

mod away;
#[cfg(test)]
mod joined;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, Instant};

use dhvani_core::{
    Button, Chord, Event, EventSender, HotkeyError, Hotkeys, Key, KeySpec, Modifiers,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers as Held};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use objc2::MainThreadMarker;

use super::button::{ButtonKey, Change, Listeners, button_key};
use super::keys;

/// What the callbacks share with [`MacHotkeys`]. `global-hotkey` takes one handler for the whole process,
/// so this is one for the whole process too.
struct Wire {
    events: Option<EventSender>,
    /// The hotkey service's number of the talk keys.
    talk: Option<u32>,
    cancel: Vec<u32>,
    /// A `KeyDown` was sent and its `KeyUp` was not.
    down: bool,
    /// Esc is being listened for, which is what "a recording is running" means here.
    recording: bool,
    /// When the hotkey last went down and up.
    down_at: Option<Instant>,
    up_at: Option<Instant>,
    /// The recording was already ended because the user left.
    ended: bool,
}

static WIRE: Mutex<Wire> = Mutex::new(Wire::new());

fn wire() -> MutexGuard<'static, Wire> {
    WIRE.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Wire {
    const fn new() -> Wire {
        Wire {
            events: None,
            talk: None,
            cancel: Vec::new(),
            down: false,
            recording: false,
            down_at: None,
            up_at: None,
            ended: false,
        }
    }

    fn press(&mut self, now: Instant) -> Option<Event> {
        let new = !std::mem::replace(&mut self.down, true);
        if new {
            self.down_at = Some(now);
        }
        new.then_some(Event::KeyDown {
            release_visible: true,
        })
    }

    fn release(&mut self, now: Instant) -> Option<Event> {
        let was = std::mem::replace(&mut self.down, false);
        if was {
            self.up_at = Some(now);
        }
        was.then_some(Event::KeyUp)
    }

    /// The app says whether it records, by asking for Esc or letting go of it.
    fn listening(&mut self, on: bool) {
        self.recording = on;
        if !on {
            self.ended = false;
        }
    }

    /// What a message of the hotkey service means.
    fn hotkey(&mut self, id: u32, pressed: bool, now: Instant) -> Option<Event> {
        if self.talk == Some(id) {
            if pressed {
                self.press(now)
            } else {
                self.release(now)
            }
        } else {
            (pressed && self.cancel.contains(&id)).then_some(Event::Cancel)
        }
    }

    fn button(&mut self, change: Change, now: Instant) -> Vec<Event> {
        match change {
            // A second "down" without an "up" means the release was lost: both are told, or the press would be
            // swallowed.
            Change::Down => {
                let lost = self.release(now);
                lost.into_iter().chain(self.press(now)).collect()
            }
            Change::Up => self.release(now).into_iter().collect(),
            Change::Typed { since } => vec![Event::Typed { since }],
        }
    }
}

/// Runs `react` on the shared state and sends what it returns, with the lock let go.
fn tell<E: IntoIterator<Item = Event>>(react: impl FnOnce(&mut Wire) -> E) {
    let (made, events) = {
        let mut wire = wire();
        (react(&mut wire), wire.events.clone())
    };
    if let Some(events) = events {
        for event in made {
            events(event);
        }
    }
}

/// For the harness: every change of a modifier key as the two monitors hear it, before any rule, until dropped.
/// `heard` gets the key code, the flags after the change, whether this process posted it and when it was made,
/// since the Mac started.
#[doc(hidden)]
pub fn hear_raw(heard: impl Fn(u16, u64, bool, Duration) + 'static) -> Option<impl Drop> {
    Listeners::start(move |change| heard(change.code, change.flags, change.own, change.at))
}

/// For the check of what happens when the user leaves: a press or a release of the hotkey at `at`, taken as a
/// real one is, with no key touched.
#[doc(hidden)]
pub fn pretend(pressed: bool, at: Instant) {
    tell(|wire| {
        if pressed {
            wire.press(at)
        } else {
            wire.release(at)
        }
    });
}

enum Bound {
    Keys(Chord, HotKey),
    Button(Button, ButtonKey),
}

impl Bound {
    fn spec(&self) -> KeySpec {
        match self {
            Bound::Keys(chord, _) => KeySpec::Chord(*chord),
            Bound::Button(button, _) => KeySpec::Button(*button),
        }
    }
}

/// Whether nobody holds the default kind of hotkey `chord`, tried without disturbing a [`MacHotkeys`].
/// None: it cannot be tried.
pub(crate) fn is_free(_mtm: MainThreadMarker, chord: Chord) -> Option<bool> {
    // A manager of its own: a second `MacHotkeys` would take over the first one's events, and dropping it
    // would leave the app's hotkey mute.
    let manager = GlobalHotKeyManager::new().ok()?;
    let hotkey = carbon(chord)?;
    match manager.register(hotkey) {
        Ok(()) => {
            let _ = manager.unregister(hotkey);
            Some(true)
        }
        Err(global_hotkey::Error::AlreadyRegistered(_)) => Some(false),
        Err(_) => None,
    }
}

/// The hotkey as registered. Shared with the notices of the user coming back, which have no [`MacHotkeys`].
struct Registered {
    manager: GlobalHotKeyManager,
    bound: RefCell<Option<Bound>>,
}

impl Registered {
    fn register(&self, spec: KeySpec) -> Result<Bound, HotkeyError> {
        match spec {
            KeySpec::Chord(chord) => {
                let hotkey = carbon(chord).ok_or(HotkeyError::Unsupported(spec))?;
                self.manager
                    .register(hotkey)
                    .map_err(|e| refusal(e, spec))?;
                Ok(Bound::Keys(chord, hotkey))
            }
            KeySpec::Button(button) => {
                let (code, bit) = button_key(button).ok_or(HotkeyError::Unsupported(spec))?;
                let started = ButtonKey::start(code, bit, |changes| {
                    let now = Instant::now();
                    tell(|wire| {
                        changes
                            .into_iter()
                            .flat_map(|change| wire.button(change, now))
                            .collect::<Vec<_>>()
                    });
                });
                Ok(Bound::Button(button, watched(started)?))
            }
        }
    }

    fn unregister(&self, hotkey: HotKey) {
        if let Err(error) = self.manager.unregister(hotkey) {
            tracing::warn!(%error, "a hotkey could not be removed");
        }
    }

    fn is_held(&self) -> Option<bool> {
        let spec = self.bound.borrow().as_ref()?.spec();
        counts_as_held(spec, keys::is_down, keys::flags_down)
    }

    /// After a recording: if the release never came, the hotkey service still thinks the keys are down, and
    /// it would swallow the next press. Registering anew resets it.
    fn forget_lost_release(&self) {
        let down = wire().down;
        if !release_was_lost(down, self.is_held()) {
            return;
        }
        let bound = self.bound.borrow_mut().take();
        match bound {
            Some(Bound::Keys(chord, hotkey)) => {
                self.unregister(hotkey);
                match self.register(KeySpec::Chord(chord)) {
                    Ok(bound) => *self.bound.borrow_mut() = Some(bound),
                    Err(error) => {
                        tracing::warn!(%error, "the hotkey was lost while being reset");
                        wire().talk = None;
                    }
                }
            }
            Some(Bound::Button(button, watched)) => {
                watched.forget();
                *self.bound.borrow_mut() = Some(Bound::Button(button, watched));
            }
            None => {}
        }
        tell(|wire| wire.release(Instant::now()));
    }

    /// The Mac woke, the screen was unlocked or the user is back. A release behind the lock screen is seen by
    /// nobody: the one look at the end of a recording is passed over if the key is still held then. The
    /// monitors of a single button need no switching on again (assumed: nobody has slept a Mac to see).
    fn came_back(&self) {
        let may = away::may_make_up(&wire(), Instant::now());
        if may {
            self.forget_lost_release();
        }
    }
}

/// [`Hotkeys`] on a Mac. Make it on the main thread, one per process, and keep it. Its hotkey fires only
/// while the application's event loop runs on that thread.
pub struct MacHotkeys {
    registered: Rc<Registered>,
    /// The Esc registrations in force.
    escapes: Vec<HotKey>,
    listening: bool,
    /// Ends a recording when the user leaves.
    away: Option<away::Away>,
}

impl MacHotkeys {
    pub fn new(mtm: MainThreadMarker, events: EventSender) -> Result<MacHotkeys, HotkeyError> {
        static HANDLER: Once = Once::new();
        // Before any registration: an event with no handler fixes "no handler" for good.
        HANDLER.call_once(|| {
            GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
                let pressed = event.state == HotKeyState::Pressed;
                tell(|wire| wire.hotkey(event.id, pressed, Instant::now()));
            }));
        });
        wire().events = Some(events);
        let manager = GlobalHotKeyManager::new().map_err(|e| HotkeyError::Failed(e.to_string()))?;
        let mut hotkeys = MacHotkeys {
            registered: Rc::new(Registered {
                manager,
                bound: RefCell::new(None),
            }),
            escapes: Vec::new(),
            listening: false,
            away: None,
        };
        hotkeys.watch_instead(mtm, Some((away::LOCKED, away::UNLOCKED)));
        Ok(hotkeys)
    }

    /// For the harness: how often the count of typed keys has been read for a single key since it was bound. None:
    /// no single key is bound.
    #[doc(hidden)]
    pub fn looks(&self) -> Option<u32> {
        match self.registered.bound.borrow().as_ref()? {
            Bound::Button(_, watched) => Some(watched.looks()),
            Bound::Keys(..) => None,
        }
    }

    /// Watches for the user leaving, with the screen's two notices under these names; `None` watches for
    /// nothing. The names are for the check, which may never post the real ones.
    #[doc(hidden)]
    pub fn watch_instead(&mut self, mtm: MainThreadMarker, screen: Option<(&str, &str)>) {
        // The old ones go first, so that one notice is never heard twice.
        self.away = None;
        self.away = screen.map(|(locked, unlocked)| {
            let registered = Rc::downgrade(&self.registered);
            away::Away::watch(
                mtm,
                locked,
                unlocked,
                || tell(|wire| away::ending(wire, Instant::now())),
                move || {
                    if let Some(registered) = registered.upgrade() {
                        registered.came_back();
                    }
                },
            )
        });
    }

    fn register_escapes(&mut self) {
        let mods = self
            .registered
            .bound
            .borrow()
            .as_ref()
            .map_or_else(Modifiers::default, |bound| modifiers_of(bound.spec()));
        for hotkey in escapes(mods) {
            match self.registered.manager.register(hotkey) {
                Ok(()) => self.escapes.push(hotkey),
                // Another program holds Esc for itself: the menu still cancels.
                Err(error) => tracing::warn!(%error, "Esc cannot cancel"),
            }
        }
        wire().cancel = self.escapes.iter().map(HotKey::id).collect();
    }

    fn remove_escapes(&mut self) {
        wire().cancel.clear();
        for hotkey in std::mem::take(&mut self.escapes) {
            self.registered.unregister(hotkey);
        }
    }
}

impl Hotkeys for MacHotkeys {
    fn bind(&mut self, keys: &KeySpec) -> Result<(), HotkeyError> {
        let bound = &self.registered.bound;
        if bound.borrow().as_ref().is_some_and(|b| b.spec() == *keys) {
            return Ok(());
        }
        // The new one first: if it cannot be had, the old one stays.
        let new = self.registered.register(*keys)?;
        let listening = self.listening;
        self.remove_escapes();
        let old = self.registered.bound.borrow_mut().take();
        if let Some(Bound::Keys(_, old)) = old {
            self.registered.unregister(old);
        }
        wire().talk = match &new {
            Bound::Keys(_, hotkey) => Some(hotkey.id()),
            Bound::Button(..) => None,
        };
        *self.registered.bound.borrow_mut() = Some(new);
        // If the old keys are down, their release is told now, so that no dictation hangs on them.
        tell(|wire| wire.release(Instant::now()));
        if listening {
            self.register_escapes();
        }
        Ok(())
    }

    fn listen_for_cancel(&mut self, on: bool) {
        if on == self.listening {
            return;
        }
        self.listening = on;
        // Before Esc is registered: a recording runs also if that fails.
        wire().listening(on);
        if on {
            self.register_escapes();
        } else {
            self.remove_escapes();
            self.registered.forget_lost_release();
        }
    }

    fn is_held(&self) -> Option<bool> {
        self.registered.is_held()
    }
}

impl Drop for MacHotkeys {
    fn drop(&mut self) {
        self.away = None;
        self.remove_escapes();
        let bound = self.registered.bound.borrow_mut().take();
        if let Some(Bound::Keys(_, hotkey)) = bound {
            self.registered.unregister(hotkey);
        }
        *wire() = Wire::new();
    }
}

/// macOS gave no monitor. No permission is asked for a single key, so none may be named.
fn no_monitor() -> HotkeyError {
    HotkeyError::Failed("macOS gave no way to watch this key".to_owned())
}

/// What the monitors of a single key came to.
fn watched<W>(started: Option<W>) -> Result<W, HotkeyError> {
    started.ok_or_else(no_monitor)
}

/// Whether the hotkey counts as held. `key_down` asks for a key by its code, `bit_down` for a modifier by its bit.
/// None: there is no way to ask.
fn counts_as_held(
    spec: KeySpec,
    key_down: impl Fn(u16) -> bool,
    bit_down: impl Fn(u64) -> bool,
) -> Option<bool> {
    match spec {
        // The modifiers only: macOS shows those to any process, and whether it shows an ordinary key to one
        // without Input Monitoring is not known. A chord without any cannot be asked about.
        KeySpec::Chord(chord) => {
            (chord.mods != Modifiers::default()).then(|| keys::all_down(chord.mods, key_down))
        }
        // By the bit, never by the key code: macOS names a simulated Right Option as the left one.
        KeySpec::Button(button) => button_key(button).map(|(_, bit)| bit_down(bit)),
    }
}

/// A `KeyUp` is owed and the keys are not known to be down. A chord without modifiers cannot be asked about,
/// so for it an owed `KeyUp` at the end of a recording counts as lost: were it in fact still held, its later
/// release is ignored, whereas a hotkey left waiting for it would be dead.
fn release_was_lost(down: bool, held: Option<bool>) -> bool {
    down && held != Some(true)
}

fn refusal(error: global_hotkey::Error, spec: KeySpec) -> HotkeyError {
    match error {
        global_hotkey::Error::AlreadyRegistered(_) => HotkeyError::Taken(spec),
        other => HotkeyError::Failed(other.to_string()),
    }
}

/// The modifiers held together with Esc while the hotkey is down.
fn modifiers_of(spec: KeySpec) -> Modifiers {
    let none = Modifiers::default();
    match spec {
        KeySpec::Chord(chord) => chord.mods,
        KeySpec::Button(Button::RightOption) => Modifiers { alt: true, ..none },
        KeySpec::Button(Button::RightControl) => Modifiers { ctrl: true, ..none },
        KeySpec::Button(Button::Fn | Button::ControlMeta) => none,
    }
}

/// Esc alone, and Esc with the hotkey's modifiers: a registration fires for exactly its own modifiers, and
/// while the hotkey is held, Esc arrives with them.
fn escapes(mods: Modifiers) -> Vec<HotKey> {
    let plain = HotKey::new(None, Code::Escape);
    let held = held(mods);
    if held.is_empty() {
        vec![plain]
    } else {
        vec![plain, HotKey::new(Some(held), Code::Escape)]
    }
}

fn held(mods: Modifiers) -> Held {
    [
        (mods.ctrl, Held::CONTROL),
        (mods.alt, Held::ALT),
        (mods.shift, Held::SHIFT),
        (mods.meta, Held::META),
    ]
    .into_iter()
    .filter(|(wanted, _)| *wanted)
    .fold(Held::empty(), |sum, (_, flag)| sum | flag)
}

/// The chord as the hotkey service names it. None: it has no such key.
fn carbon(chord: Chord) -> Option<HotKey> {
    const LETTERS: [Code; 26] = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
    ];
    const DIGITS: [Code; 10] = [
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
    ];
    const FUNCTION: [Code; 20] = [
        Code::F1,
        Code::F2,
        Code::F3,
        Code::F4,
        Code::F5,
        Code::F6,
        Code::F7,
        Code::F8,
        Code::F9,
        Code::F10,
        Code::F11,
        Code::F12,
        Code::F13,
        Code::F14,
        Code::F15,
        Code::F16,
        Code::F17,
        Code::F18,
        Code::F19,
        Code::F20,
    ];
    let code = match chord.key {
        Key::Space => Code::Space,
        Key::Letter(letter) => {
            let place = u32::from(letter.to_ascii_uppercase()).checked_sub(u32::from('A'))?;
            *LETTERS.get(place as usize)?
        }
        Key::Digit(digit) => *DIGITS.get(usize::from(digit))?,
        Key::Function(number) => *FUNCTION.get(usize::from(number).checked_sub(1)?)?,
    };
    Some(HotKey::new(Some(held(chord.mods)), code))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(text: &str) -> KeySpec {
        text.parse().expect("a hotkey")
    }

    fn wire_for(talk: u32, cancel: &[u32]) -> Wire {
        Wire {
            talk: Some(talk),
            cancel: cancel.to_vec(),
            ..Wire::new()
        }
    }

    const DOWN: Option<Event> = Some(Event::KeyDown {
        release_visible: true,
    });

    #[test]
    fn one_press_sends_one_down_and_one_up() {
        let mut wire = wire_for(1, &[2]);
        let now = Instant::now();
        assert_eq!(wire.hotkey(1, true, now), DOWN);
        assert_eq!(wire.hotkey(1, true, now), None, "a repeat");
        assert_eq!(wire.hotkey(1, false, now), Some(Event::KeyUp));
        assert_eq!(wire.hotkey(1, false, now), None);
        assert_eq!(wire.release(now), None, "nothing is down to let go");
    }

    #[test]
    fn esc_cancels_only_while_registered() {
        let mut wire = wire_for(1, &[2, 3]);
        let now = Instant::now();
        assert_eq!(wire.hotkey(2, true, now), Some(Event::Cancel));
        assert_eq!(wire.hotkey(3, true, now), Some(Event::Cancel));
        assert_eq!(wire.hotkey(3, false, now), None);
        wire.cancel.clear();
        assert_eq!(wire.hotkey(2, true, now), None);
        assert_eq!(wire.hotkey(9, true, now), None, "a hotkey of before");
    }

    #[test]
    fn a_button_speaks_like_the_keys() {
        let mut wire = wire_for(0, &[]);
        let now = Instant::now();
        let down = [Event::KeyDown {
            release_visible: true,
        }];
        assert_eq!(wire.button(Change::Down, now), down);
        let since = Some(now);
        assert_eq!(
            wire.button(Change::Typed { since }, now),
            [Event::Typed { since }]
        );
        assert_eq!(wire.button(Change::Up, now), [Event::KeyUp]);
        assert_eq!(wire.button(Change::Up, now), []);
    }

    #[test]
    fn a_single_key_is_asked_by_its_bit_and_a_chord_by_its_keys() {
        let option = spec("RightOption");
        // A simulated Right Option has its bit, and macOS says the left key's code is down.
        assert_eq!(
            counts_as_held(option, |_| false, |bit| bit == 0x40),
            Some(true)
        );
        assert_eq!(counts_as_held(option, |_| true, |_| false), Some(false));
        let control = spec("RightControl");
        assert_eq!(
            counts_as_held(control, |_| false, |bit| bit == 0x2000),
            Some(true)
        );

        let chord = spec("Alt+Shift+Space");
        assert_eq!(counts_as_held(chord, |_| true, |_| false), Some(true));
        assert_eq!(counts_as_held(chord, |_| false, |_| true), Some(false));
        // Without modifiers there is nothing to ask about.
        assert_eq!(counts_as_held(spec("F19"), |_| true, |_| true), None);
    }

    #[test]
    fn a_missing_monitor_is_not_blamed_on_a_permission() {
        assert!(matches!(watched(None::<()>), Err(HotkeyError::Failed(_))));
        assert!(watched(Some(())).is_ok());
    }

    #[test]
    fn a_second_down_without_an_up_tells_both() {
        let mut wire = wire_for(0, &[]);
        let now = Instant::now();
        wire.button(Change::Down, now);
        assert_eq!(
            wire.button(Change::Down, now),
            [
                Event::KeyUp,
                Event::KeyDown {
                    release_visible: true
                }
            ]
        );
    }

    #[test]
    fn esc_is_registered_alone_and_with_the_hotkeys_modifiers() {
        let both = escapes(modifiers_of(spec("Alt+Shift+Space")));
        assert_eq!(
            both,
            [
                HotKey::new(None, Code::Escape),
                HotKey::new(Some(Held::ALT | Held::SHIFT), Code::Escape),
            ]
        );
        assert_eq!(escapes(modifiers_of(spec("RightOption"))).len(), 2);
        assert_eq!(escapes(modifiers_of(spec("Fn"))).len(), 1);
    }

    #[test]
    fn a_release_is_given_up_unless_the_keys_are_seen_down() {
        assert!(release_was_lost(true, Some(false)));
        assert!(release_was_lost(true, None), "a chord without modifiers");
        assert!(!release_was_lost(true, Some(true)), "still held");
        assert!(!release_was_lost(false, Some(false)), "nothing is owed");
        assert!(!release_was_lost(false, None));
    }

    #[test]
    fn chords_become_the_services_keys() {
        let chord = |text: &str| match spec(text) {
            KeySpec::Chord(chord) => chord,
            KeySpec::Button(_) => panic!("{text} is no chord"),
        };
        assert_eq!(
            carbon(chord("Control+Alt+F19")),
            Some(HotKey::new(Some(Held::CONTROL | Held::ALT), Code::F19))
        );
        assert_eq!(
            carbon(chord("Command+Shift+D")),
            Some(HotKey::new(Some(Held::META | Held::SHIFT), Code::KeyD))
        );
        assert_eq!(carbon(chord("Control+F24")), None);
    }
}
