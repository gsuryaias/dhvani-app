//! Pasting into testpad, the other programs that play a part in it, the report, and the attended check.

use std::cell::Cell;
use std::io::Write as _;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;

use dhvani_core::{
    AppId, Event, EventSender, HotkeyError, Hotkeys, Inserted, Inserter, KeySpec, Overlay,
    OverlayState, Spoken,
};
use dhvani_platform::mac::held::{self, Held, Level};
use dhvani_platform::mac::hotkey::{self, MacHotkeys};
use dhvani_platform::mac::paste::{MacInserter, PasteOptions};
use dhvani_platform::mac::{extras, keys, overlay, report as machine, signals};
use global_hotkey::GlobalHotKeyManager;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSEvent, NSPasteboard, NSPasteboardType, NSPasteboardTypeString, NSWorkspace,
    NSWorkspaceDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGPreflightListenEventAccess,
};
use objc2_foundation::{
    NSArray, NSData, NSDate, NSDistributedNotificationCenter, NSNotificationName, NSObject,
    NSProcessInfo, NSRunLoop, NSString, NSTimer,
};

use crate::mac::{pause, pump};

const TESTPAD: &str = "dev.dhvani.testpad";
/// What stands for the user's earlier copy: a text and something that is not text.
const SEED: &str = "what the user had copied";
const BLOB_TYPE: &str = "dev.dhvani.test.blob";
const BLOB: [u8; 6] = [0, 255, 1, 254, 2, 253];
/// The mark that only a dictation on the clipboard carries.
const TRANSIENT: &str = "org.nspasteboard.TransientType";

pub(crate) fn value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(String::as_str)
}

pub(crate) fn number(args: &[String], name: &str, or: u64) -> Result<u64, String> {
    value(args, name).map_or(Ok(or), |v| {
        v.parse().map_err(|_| format!("{name} wants a number"))
    })
}

/// Only private pasteboards: the harness never touches the clipboard.
pub(crate) fn board_name(args: &[String]) -> Result<&str, String> {
    value(args, "--board")
        .filter(|name| name.starts_with("dev.dhvani.test."))
        .ok_or_else(|| "--board dev.dhvani.test.<something> is needed".to_owned())
}

pub(crate) fn board(name: &str) -> Retained<NSPasteboard> {
    NSPasteboard::pasteboardWithName(&NSString::from_str(name))
}

fn text_type() -> &'static NSPasteboardType {
    // SAFETY: the constant is an immutable string exported by AppKit.
    unsafe { NSPasteboardTypeString }
}

pub(crate) fn say(line: impl std::fmt::Display) {
    println!("{line}");
    // A check reads these as they come.
    let _ = std::io::stdout().flush();
}

/// What marks a password, say, on the clipboard.
const CONCEALED: &str = "org.nspasteboard.ConcealedType";

fn seed(board: &NSPasteboard, private: bool) {
    board.clearContents();
    board.setString_forType(&NSString::from_str(SEED), text_type());
    if private {
        board.setString_forType(&NSString::from_str(""), &NSString::from_str(CONCEALED));
    }
    board.setData_forType(
        Some(&NSData::with_bytes(&BLOB)),
        &NSString::from_str(BLOB_TYPE),
    );
}

/// What a private pasteboard holds, in words. It holds only what a test put there.
fn held(board: &NSPasteboard) -> String {
    let text = board
        .stringForType(text_type())
        .map(|t| t.to_string())
        .unwrap_or_default();
    let blob = board
        .dataForType(&NSString::from_str(BLOB_TYPE))
        .is_some_and(|d| d.to_vec() == BLOB);
    match (text == SEED, blob) {
        (true, true) => "as before".to_owned(),
        _ => format!("text={text}"),
    }
}

pub(crate) fn paste(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let name = board_name(args)?;
    let pid = i32::try_from(number(args, "--pid", 0)?)
        .ok()
        .filter(|&pid| pid > 0)
        .ok_or("--pid of testpad is needed")?;
    let count = number(args, "--texts", 1)?;
    // With a gap the texts are given that far apart, whether or not the one before is done with.
    let gap = value(args, "--gap").map(|_| number(args, "--gap", 0));
    let gap = gap.transpose()?.map(Duration::from_millis);
    // "ask" leaves it to macOS, which answers for whoever started this.
    let allowed = match value(args, "--allowed").unwrap_or("yes") {
        "yes" => Some(true),
        "no" => Some(false),
        "ask" => None,
        other => return Err(format!("--allowed is yes, no or ask, not {other}")),
    };
    // "first-off" leaves the first dictation on the clipboard, for the second paste to save.
    let restore = value(args, "--restore").unwrap_or("on");
    let seeded = !args.iter().any(|a| a == "--no-seed");
    // With the board kept for `harness left`, this run must not read it: reading fills in a promise, which
    // would then outlive the run and pass for ordinary text.
    let keep = args.iter().any(|a| a == "--keep-board");

    let pasteboard = board(name);
    if seeded {
        seed(&pasteboard, args.iter().any(|a| a == "--seed-private"));
    }
    let started = Instant::now();
    let done: Arc<Mutex<Vec<(u64, Inserted)>>> = Arc::default();
    let events: EventSender = {
        let done = done.clone();
        Arc::new(move |event| {
            if let Event::Inserted(id, outcome) = event {
                say(format!(
                    "{} ms: {id} {outcome:?}",
                    started.elapsed().as_millis()
                ));
                if let Ok(mut done) = done.lock() {
                    done.push((id, outcome));
                }
            }
        })
    };
    let options = PasteOptions {
        pasteboard: Some(name.to_owned()),
        process: Some(pid),
        only_into: Some(AppId(TESTPAD.to_owned())),
        assume_allowed: allowed,
    };
    let mut inserter = MacInserter::with(mtm, events, options);
    inserter.restore_clipboard(restore == "on");
    inserter.fail_lookups_every(
        u32::try_from(number(args, "--blind-every", 0)?).map_err(|_| "--blind-every")?,
    );
    // As when the Mac logs out: told to end while the texts still wait.
    let until_term = args.iter().any(|a| a == "--until-term");
    end_letting_go(!until_term)?;
    let asked_to_end = Arc::new(AtomicBool::new(false));
    if until_term {
        let asked = asked_to_end.clone();
        signals::on_terminate(move || asked.store(true, Ordering::Relaxed))
            .map_err(|error| format!("SIGTERM cannot be watched: {error}"))?;
    }

    let finals = |done: &Mutex<Vec<(u64, Inserted)>>| {
        done.lock().map_or(0, |done| {
            done.iter().filter(|(_, o)| o.is_final()).count() as u64
        })
    };
    let front = || extras::front_app().map(|(app, pid)| (app.0, pid));
    let before = front();
    let mut testpad_was_in_front = false;
    // The longest the main thread was away, in a call or in a turn of its run loop.
    let longest = Cell::new(Duration::ZERO);
    let mut wait_until = |ready: &dyn Fn() -> bool, limit: Duration| {
        let deadline = Instant::now() + limit;
        while !ready() && Instant::now() < deadline {
            let turn = Instant::now();
            pause(0.01);
            let over = turn.elapsed().saturating_sub(Duration::from_millis(10));
            longest.set(longest.get().max(over));
            testpad_was_in_front |= front().is_some_and(|f| f.0 == TESTPAD);
        }
        ready()
    };
    let mut as_before = 0;
    for id in 1..=count {
        if id == 2 && restore == "first-off" {
            inserter.restore_clipboard(true);
        }
        let call = Instant::now();
        inserter.insert(id, &Spoken::new(format!("p{id:03};")));
        longest.set(longest.get().max(call.elapsed()));
        match gap {
            Some(gap) => {
                let next = Instant::now() + gap;
                wait_until(&|| Instant::now() >= next, gap + Duration::from_secs(1));
            }
            None if until_term || value(args, "--copy-after").is_some() => {}
            None => {
                if !wait_until(&|| finals(&done) >= id, Duration::from_secs(15)) {
                    return Err(format!("text {id} got no final outcome in 15 s"));
                }
                // Looking would be reading: only when nobody else's promise is to be left alone.
                if seeded && !keep && held(&pasteboard) == "as before" {
                    as_before += 1;
                }
            }
        }
    }
    // "Copy last text", while a paste is waiting.
    if value(args, "--copy-after").is_some() {
        let due = Instant::now() + Duration::from_millis(number(args, "--copy-after", 0)?);
        wait_until(&|| Instant::now() >= due, Duration::from_secs(30));
        inserter.copy(&Spoken::new("copied;"));
    }
    // As when the app quits: nothing is waited for.
    if until_term {
        say("waiting to be told to end");
        let asked = || asked_to_end.load(Ordering::Relaxed);
        if !wait_until(&asked, Duration::from_secs(30)) {
            return Err("SIGTERM did not arrive in 30 s".to_owned());
        }
        inserter.finish();
    } else if value(args, "--finish-after").is_some() {
        let due = Instant::now() + Duration::from_millis(number(args, "--finish-after", 0)?);
        wait_until(&|| Instant::now() >= due, Duration::from_secs(30));
        inserter.finish();
    } else if !wait_until(&|| finals(&done) >= count, Duration::from_secs(30)) {
        return Err("not every text got a final outcome".to_owned());
    }
    // The slow testpad may still be about to read.
    let settle = Instant::now() + Duration::from_millis(number(args, "--linger", 300)?);
    wait_until(&|| Instant::now() >= settle, Duration::from_secs(30));

    if seeded && !keep {
        if gap.is_none() {
            say(format!("put back after {as_before} of {count}"));
        }
        say(format!("board: {}", held(&pasteboard)));
    }
    say(format!(
        "main thread held at most {} ms",
        longest.get().as_millis()
    ));
    say(format!("front app unchanged: {}", front() == before));
    say(format!(
        "lookups without an answer: {}",
        inserter.lookups_unanswered()
    ));
    say(format!("testpad was ever in front: {testpad_was_in_front}"));
    // Kept for `harness left`, which looks once this process is gone and can provide nothing any more.
    if seeded && !keep {
        release(&pasteboard);
    }
    Ok(())
}

/// `harness hold [--as-the-app | --end return|panic] [--unguarded]`: holds a Command that only this process hears of,
/// so that nothing reaches the Mac, and ends as asked, by a signal unless told otherwise. It says how many keys were
/// still held when it ended. With `--as-the-app` it takes SIGTERM as the app does, and its main thread never turns.
/// `--unguarded` spoils: the key is noted and never let go.
pub(crate) fn hold(args: &[String]) -> Result<(), String> {
    let unguarded = args.iter().any(|a| a == "--unguarded");
    let as_the_app = args.iter().any(|a| a == "--as-the-app");
    if as_the_app {
        signals::on_terminate_telling(
            || say("asked to end"),
            |count| say(format!("let go of {count}")),
        )
        .map_err(|error| format!("SIGTERM cannot be watched: {error}"))?;
    } else if !unguarded {
        end_letting_go(true)?;
    }
    let me = i32::try_from(std::process::id()).map_err(|e| e.to_string())?;
    let command = Held::note(55, Level::Process(me));
    let command = if unguarded {
        // As the app takes SIGTERM it lets go of what is noted, so there the spoil takes the note away.
        if as_the_app {
            command.forget();
        } else {
            std::mem::forget(command);
        }
        None
    } else {
        Some(command)
    };
    say("holding");
    match value(args, "--end") {
        Some("return") => drop(command),
        Some("panic") => {
            let caught = std::panic::catch_unwind(move || {
                let _command = command;
                panic!("planted");
            });
            say(format!("panicked: {}", caught.is_err()));
        }
        _ => {
            std::thread::sleep(Duration::from_secs(20));
            return Err("no signal came".to_owned());
        }
    }
    say(format!("still held: {}", held::let_go_of_all()));
    Ok(())
}

/// `harness let-go`: whatever modifier macOS holds to be down is let go, at both levels. The clean-up of the checks
/// that press keys, run however they ended.
pub(crate) fn let_go() -> Result<(), String> {
    // The two of each family, and Fn.
    let codes = [55, 54, 58, 61, 56, 60, 59, 62, 63];
    let mut released = 0;
    for level in [Level::Hardware, Level::Session] {
        released += held::let_go_what_is_down(&codes, level);
    }
    held::settle();
    say(format!("let go of {released}"));
    Ok(())
}

/// A hung app: told to end, it cannot say so, because nothing turns its run loop.
pub(crate) fn stuck() -> Result<(), String> {
    signals::on_terminate(|| {}).map_err(|error| format!("SIGTERM cannot be watched: {error}"))?;
    say("stuck");
    std::thread::sleep(Duration::from_secs(30));
    Ok(())
}

/// What a paste run that has ended left on the pasteboard: only ordinary text outlives the process that put
/// it there. Lets the pasteboard go.
pub(crate) fn left(args: &[String]) -> Result<(), String> {
    let pasteboard = board(board_name(args)?);
    say(format!("left: {}", held(&pasteboard)));
    let marks = pasteboard.types().map_or(0, |types| {
        [TRANSIENT, CONCEALED, "org.nspasteboard.AutoGeneratedType"]
            .iter()
            .filter(|mark| types.containsObject(&NSString::from_str(mark)))
            .count()
    });
    say(format!("marks: {marks}"));
    let (mut formats, mut bytes) = (0, 0);
    let items = pasteboard
        .pasteboardItems()
        .map(|items| items.to_vec())
        .unwrap_or_default();
    for item in &items {
        for data_type in item.types().iter() {
            formats += 1;
            bytes += item.dataForType(&data_type).map_or(0, |data| data.length());
        }
    }
    say(format!(
        "holds: {} items, {formats} formats, {bytes} bytes",
        items.len()
    ));
    release(&pasteboard);
    Ok(())
}

/// Lets a private pasteboard of this test go, so that nothing of it stays behind.
fn release(board: &NSPasteboard) {
    // SAFETY: `releaseGlobally` takes nothing and returns nothing; the board is this test's own and is not
    // used again.
    let () = unsafe { msg_send![board, releaseGlobally] };
}

/// Another program that reads each dictation as soon as it is promised, as a clipboard manager would if it
/// paid no heed to the marks.
pub(crate) fn read(args: &[String]) -> Result<(), String> {
    let pasteboard = board(board_name(args)?);
    let end = Instant::now() + Duration::from_secs(number(args, "--seconds", 20)?);
    let after = Duration::from_millis(number(args, "--after", 0)?);
    let mut seen = pasteboard.changeCount();
    say("reading");
    while Instant::now() < end {
        let count = pasteboard.changeCount();
        let ours = count != seen
            && pasteboard
                .types()
                .is_some_and(|t| t.containsObject(&NSString::from_str(TRANSIENT)));
        if ours {
            seen = count;
            std::thread::sleep(after);
            match pasteboard.stringForType(text_type()) {
                Some(text) => say(format!("read {text}")),
                None => say("read nothing"),
            }
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    Ok(())
}

define_class!(
    // SAFETY:
    // - The superclass NSObject does not have any subclassing requirements.
    // - `Sentinel` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniHarnessSentinel"]
    #[ivars = Cell<u32>]
    struct Sentinel;

    impl Sentinel {
        #[unsafe(method(pasteboard:provideDataForType:))]
        fn provide(&self, pasteboard: &NSPasteboard, data_type: &NSPasteboardType) {
            self.ivars().set(self.ivars().get() + 1);
            say("asked");
            let value: &AnyObject = &NSString::from_str(SEED);
            // SAFETY: a string is a property list, which is what this method takes.
            let _: bool =
                unsafe { msg_send![pasteboard, setPropertyList: value, forType: data_type] };
        }
    }
);

/// Holds a promise on the pasteboard, and says "asked" whenever something reads it.
pub(crate) fn promise(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let pasteboard = board(board_name(args)?);
    let this = Sentinel::alloc(mtm).set_ivars(Cell::new(0));
    // SAFETY: NSObject's `init` takes no arguments and returns the object.
    let owner: Retained<Sentinel> = unsafe { msg_send![super(this), init] };
    let object: &AnyObject = &owner;
    let types = NSArray::from_slice(&[text_type()]);
    pasteboard.clearContents();
    // SAFETY: the owner implements pasteboard:provideDataForType: and lives until this function returns,
    // after which the process ends.
    unsafe { pasteboard.addTypes_owner(&types, Some(object)) };
    say("promised");
    let end = Instant::now() + Duration::from_secs(number(args, "--seconds", 20)?);
    while Instant::now() < end {
        pause(0.01);
    }
    Ok(())
}

/// Which of Command, Option, Control and Shift are down, by the session's flags or the hardware's: what a check
/// asks before it presses keys, and after, because a key left down turns whatever is typed next into a shortcut.
fn modifiers_down() -> String {
    let flags = |state| CGEventSource::flags_state(state).0;
    let down = flags(CGEventSourceStateID::CombinedSessionState)
        | flags(CGEventSourceStateID::HIDSystemState);
    let names: Vec<&str> = [
        (CGEventFlags::MaskCommand, "Command"),
        (CGEventFlags::MaskAlternate, "Option"),
        (CGEventFlags::MaskControl, "Control"),
        (CGEventFlags::MaskShift, "Shift"),
    ]
    .iter()
    .filter(|(flag, _)| down & flag.0 != 0)
    .map(|&(_, name)| name)
    .collect();
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(" and ")
    }
}

pub(crate) fn report() -> Result<(), String> {
    for line in machine::lines() {
        say(line);
    }
    say(format!("modifiers down: {}", modifiers_down()));
    // `open -W` cannot wait for a program that is already gone.
    pause(1.5);
    Ok(())
}

/// The hotkey, the pill and the paste of this crate joined, for one attended check with the real keys. With
/// `--watch`, only the hotkey (see [`watch`]).
/// Whatever ends this run, what it holds goes up: [`Held`] does for a return and a panic, this for signals.
fn end_letting_go(with_sigterm: bool) -> Result<(), String> {
    signals::let_go_when_told_to_end(with_sigterm, |count| say(format!("let go of {count}")))
        .map_err(|error| format!("the signals cannot be watched: {error}"))
}

pub(crate) fn serve(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    end_letting_go(true)?;
    let keys: KeySpec = value(args, "--keys")
        .unwrap_or("Control+Alt+F19")
        .parse()
        .map_err(|e| format!("--keys: {e}"))?;
    if args.iter().any(|a| a == "--watch") {
        return watch(mtm, args, keys);
    }
    let name = board_name(args)?;
    let queue: Arc<Mutex<Vec<Event>>> = Arc::default();
    let events: EventSender = {
        let queue = queue.clone();
        Arc::new(move |event| {
            if let Ok(mut queue) = queue.lock() {
                queue.push(event);
            }
        })
    };
    NSApplication::sharedApplication(mtm).finishLaunching();
    let mut hotkeys = MacHotkeys::new(mtm, events.clone()).map_err(|e| e.to_string())?;
    hotkeys.bind(&keys).map_err(|e| e.to_string())?;
    let options = PasteOptions {
        pasteboard: Some(name.to_owned()),
        only_into: Some(AppId(TESTPAD.to_owned())),
        ..PasteOptions::default()
    };
    let mut inserter = MacInserter::with(mtm, events, options);
    let mut pill = overlay::MacOverlay::new(mtm);
    say(format!("serving {keys} pid={}", std::process::id()));

    let end = Instant::now() + Duration::from_secs(number(args, "--seconds", 30)?);
    let mut dictations = 0;
    let mut pressed: Option<Instant> = None;
    while Instant::now() < end {
        pump(mtm, 0.01);
        let waiting = queue.lock().map(|mut q| std::mem::take(&mut *q));
        for event in waiting.map_err(|e| e.to_string())? {
            match event {
                Event::KeyDown { .. } => {
                    say("key down");
                    pressed = Some(Instant::now());
                    hotkeys.listen_for_cancel(true);
                }
                Event::KeyUp => {
                    say("key up");
                    hotkeys.listen_for_cancel(false);
                    if pressed.take().is_some() {
                        dictations += 1;
                        pill.show(OverlayState::Writing {
                            elapsed: Duration::from_secs(1),
                        });
                        inserter.insert(dictations, &Spoken::new("dhvani test sentence "));
                    }
                }
                Event::Cancel => {
                    say("cancel");
                    pressed = None;
                    pill.show(OverlayState::Cancelled);
                }
                Event::Inserted(id, outcome) => {
                    say(format!("{id} {outcome:?}"));
                    if outcome.is_final() {
                        // The pill and the paste must have left the focus where it was.
                        let front = extras::front_app().map(|(app, _)| app.0);
                        say(format!(
                            "testpad still in front: {}",
                            front.as_deref() == Some(TESTPAD)
                        ));
                        pill.show(OverlayState::Hidden);
                    }
                }
                _ => {}
            }
        }
        if let Some(since) = pressed {
            pill.show(OverlayState::Listening {
                level: 0.6,
                elapsed: since.elapsed(),
            });
        }
    }
    inserter.finish();
    Ok(())
}

/// `harness serve --watch`: the hotkey alone, as the app has it, with no paste and no pill. It first says
/// whether this process has Input Monitoring and what macOS's count of keys typed on the keyboard reads, and
/// then each event, and while the key is down whether the hotkey counts it as held. `--held-by key` asks by the
/// key's code instead and `--held-by session` looks at the session's state only, both of which lose a hold.
/// `--raw` adds every change of a modifier key as the monitors hear it, and `--ask-every <ms>` asks for the state of
/// the modifiers that often, which is what Dhvani does not do. `--hold-command <ms>` holds Command that long, posted
/// as our Command+V is, from this process: what a press made meanwhile then shows. `--paste-command` holds it until
/// just after the next press and lets it go as the paste does, `--empty-release` as the paste once did.
/// `--stall <ms>` lets the main thread wait that long, once, from 800 ms after the key went down.
/// `--made-up-press` puts one press and release of Right Option into its own queue, so that no key is pressed, and
/// says every second how often the count has been read; `--press-again` makes one up every second.
fn watch(mtm: MainThreadMarker, args: &[String], keys: KeySpec) -> Result<(), String> {
    say(format!(
        "input monitoring: {}",
        if CGPreflightListenEventAccess() {
            "yes"
        } else {
            "no"
        }
    ));
    say(format!(
        "hardware keys counted: {}",
        CGEventSource::counter_for_event_type(
            CGEventSourceStateID::HIDSystemState,
            CGEventType::KeyDown,
        )
    ));
    let started = Instant::now();
    let queue: Arc<Mutex<Vec<(Instant, Event)>>> = Arc::default();
    let events: EventSender = {
        let queue = queue.clone();
        Arc::new(move |event| {
            if let Ok(mut queue) = queue.lock() {
                queue.push((Instant::now(), event));
            }
        })
    };
    NSApplication::sharedApplication(mtm).finishLaunching();
    let _raw = args.iter().any(|a| a == "--raw").then(|| {
        hotkey::hear_raw(move |code, flags, own, at| {
            let flags_now = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
            let age = Duration::from_secs_f64(NSProcessInfo::processInfo().systemUptime())
                .saturating_sub(at);
            say(format!(
                "raw {} ms: code={code} flags={flags:#x} own={own} state={:#x} age={} ms",
                started.elapsed().as_millis(),
                flags_now.0,
                age.as_millis()
            ));
        })
    });
    let mut hotkeys = MacHotkeys::new(mtm, events).map_err(|e| e.to_string())?;
    hotkeys.bind(&keys).map_err(|e| e.to_string())?;
    let every = number(args, "--ask-every", 0)?;
    let ask = RcBlock::new(|_: NonNull<NSTimer>| {
        CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState);
    });
    if every > 0 {
        // SAFETY: the timer is scheduled on the main run loop, so the block runs on this thread.
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(every as f64 / 1e3, true, &ask)
        };
    }
    say(format!("serving {keys} pid={}", std::process::id()));
    let held_for = number(args, "--hold-command", 0)?;
    if held_for > 0 {
        let command = keys::hold_command();
        say("command held");
        let end = Instant::now() + Duration::from_millis(held_for);
        while Instant::now() < end {
            pump(mtm, 0.05);
        }
        command.let_go();
        say("command let go");
    }
    // The Command of a paste: held until just after the next press, and for 3 s at the most. Dropped, so let go,
    // on every way out of here.
    let mut command = None;
    let mut command_up = None;
    if args.iter().any(|a| a == "--paste-command") {
        command = Some(keys::hold_command());
        say("command held");
        command_up = Some(Instant::now() + Duration::from_secs(3));
    }
    let empty = args.iter().any(|a| a == "--empty-release");
    let asked_by = value(args, "--held-by").unwrap_or("hotkey");
    let made_up = args.iter().any(|a| a == "--made-up-press");
    let again = args.iter().any(|a| a == "--press-again");
    if made_up {
        made_up_press(mtm, 61, 0x40)?;
    }

    let stall = number(args, "--stall", 0)?;
    let mut stall_at = None;
    let end = Instant::now() + Duration::from_secs(number(args, "--seconds", 30)?);
    let mut pressed: Option<Instant> = None;
    let mut down = false;
    let mut told_looks = Instant::now();
    while Instant::now() < end {
        // Often only while something is timed: at rest this loop is part of what app/74 measures.
        pump(
            mtm,
            if down || command_up.is_some() {
                0.05
            } else {
                0.1
            },
        );
        if stall_at.is_some_and(|due| Instant::now() >= due) {
            stall_at = None;
            say("waiting");
            std::thread::sleep(Duration::from_millis(stall));
            say("waited");
        }
        if command_up.is_some_and(|due| Instant::now() >= due) {
            command_up = None;
            if let Some(command) = command.take() {
                if empty {
                    release_with_empty_flags()?;
                    command.forget();
                } else {
                    command.let_go();
                }
            }
            say("command let go");
        }
        if made_up && told_looks.elapsed() >= Duration::from_secs(1) {
            told_looks = Instant::now();
            say(format!("looks: {}", hotkeys.looks().unwrap_or(0)));
            if again {
                made_up_press(mtm, 61, 0x40)?;
            }
        }
        let waiting = queue.lock().map(|mut q| std::mem::take(&mut *q));
        for (at, event) in waiting.map_err(|e| e.to_string())? {
            match event {
                Event::KeyDown { .. } => {
                    say("key down");
                    pressed = Some(at);
                    down = true;
                    if stall > 0 {
                        stall_at = Some(at + Duration::from_millis(800));
                    }
                    if command_up.is_some() {
                        command_up = Some(Instant::now() + Duration::from_millis(40));
                    }
                    hotkeys.listen_for_cancel(true);
                }
                Event::KeyUp => {
                    say("key up");
                    down = false;
                    hotkeys.listen_for_cancel(false);
                }
                Event::Typed { since: Some(since) } => {
                    let after = pressed.map_or_else(
                        || "no press".to_owned(),
                        |press| match since.checked_duration_since(press) {
                            Some(after) => format!("+{} ms", after.as_millis()),
                            None => format!("-{} ms", press.duration_since(since).as_millis()),
                        },
                    );
                    say(format!("typed since {after}"));
                }
                Event::Typed { since: None } => say("typed, surely after the press"),
                Event::Cancel => say("cancel"),
                _ => {}
            }
        }
        if down {
            let session = CGEventSourceStateID::CombinedSessionState;
            let held = match asked_by {
                "key" => Some(CGEventSource::key_state(session, 61)),
                "session" => Some(CGEventSource::flags_state(session).0 & 0x40 != 0),
                _ => hotkeys.is_held(),
            };
            let held = held.map_or("unknown", |held| if held { "yes" } else { "no" });
            say(format!("held: {held}"));
        }
    }
    Ok(())
}

/// Command up as the paste once posted it, saying that every other key is up too.
fn release_with_empty_flags() -> Result<(), String> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    let event = CGEvent::new_keyboard_event(source.as_deref(), 55, false)
        .ok_or("no event could be made")?;
    CGEvent::set_flags(Some(&event), CGEventFlags::empty());
    CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&event));
    Ok(())
}

/// One press and release of an Option key, made up here and put into this process's own queue, where the local
/// monitor hears it. A key on a keyboard says it was posted by no process (0); one made here would say by this one,
/// and be ignored as our own Command+V is.
fn made_up_press(mtm: MainThreadMarker, code: u16, bit: u64) -> Result<(), String> {
    let app = NSApplication::sharedApplication(mtm);
    for down in [true, false] {
        let event = modifier_event(code, down, bit)?;
        CGEvent::set_integer_value_field(Some(&event), CGEventField::EventSourceUnixProcessID, 0);
        let event = NSEvent::eventWithCGEvent(&event).ok_or("no event could be made")?;
        app.postEvent_atStart(&event, false);
        pump(mtm, 0.2);
    }
    Ok(())
}

/// `harness hotkey --button`: changes of the Right Option key, made up here and put into this process's own
/// queue, reach the app through the local monitor as one press and one release. With `--left` they are the left
/// key's and nothing may arrive. Then one posted by this process to itself, which is its own and is ignored; with
/// `--stranger` that one too says another program posted it. Then whether the count stops being read, which
/// `--press-again` spoils, and whether another hotkey takes the monitors away, which `--keep-button` leaves out.
/// No key is pressed.
fn button(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let (left, stranger) = (has("--left"), has("--stranger"));
    if machine::screen_locked() {
        say("screen locked: yes");
        return Ok(());
    }
    let heard: Arc<Mutex<Vec<Event>>> = Arc::default();
    let events: EventSender = {
        let heard = heard.clone();
        Arc::new(move |event| {
            if let Ok(mut heard) = heard.lock() {
                heard.push(event);
            }
        })
    };
    let take = || -> Result<String, String> {
        let mut heard = heard.lock().map_err(|e| e.to_string())?;
        Ok(format!("{:?}", std::mem::take(&mut *heard)))
    };
    NSApplication::sharedApplication(mtm).finishLaunching();
    let raw: Arc<Mutex<Vec<(u16, bool)>>> = Arc::default();
    let _raw = {
        let raw = raw.clone();
        hotkey::hear_raw(move |code, _, own, _| {
            if let Ok(mut raw) = raw.lock() {
                raw.push((code, own));
            }
        })
    };
    let mut hotkeys = MacHotkeys::new(mtm, events).map_err(|e| e.to_string())?;
    let keys = "RightOption"
        .parse::<KeySpec>()
        .map_err(|e| e.to_string())?;
    hotkeys.bind(&keys).map_err(|e| e.to_string())?;

    let (code, bit): (u16, u64) = if left { (58, 0x20) } else { (61, 0x40) };
    let app = NSApplication::sharedApplication(mtm);
    made_up_press(mtm, code, bit)?;
    say(format!("press and release: {}", take()?));
    let raw_taken = || -> Result<Vec<(u16, bool)>, String> {
        let mut raw = raw.lock().map_err(|e| e.to_string())?;
        Ok(std::mem::take(&mut *raw))
    };
    say(format!("heard of it: {:?}", raw_taken()?));

    // Our own Command+V is posted the same way: the field that says who posted it must be read.
    let pid = i32::try_from(std::process::id()).map_err(|e| e.to_string())?;
    for down in [true, false] {
        let event = modifier_event(61, down, 0x40)?;
        if stranger {
            CGEvent::set_integer_value_field(
                Some(&event),
                CGEventField::EventSourceUnixProcessID,
                0,
            );
            let event = NSEvent::eventWithCGEvent(&event).ok_or("no event could be made")?;
            app.postEvent_atStart(&event, false);
        } else {
            CGEvent::post_to_pid(pid, Some(&event));
        }
        pump(mtm, 0.2);
    }
    say(format!("posted by ourselves: {}", take()?));
    say(format!("heard of it: {:?}", raw_taken()?));

    // The watch ends 1.6 s after the last press, and its timer with it.
    let looks = || hotkeys.looks().unwrap_or(0);
    say(format!("the count was read: {}", looks() > 0));
    pump(mtm, 1.8);
    let before = looks();
    if has("--press-again") {
        made_up_press(mtm, code, bit)?;
    }
    pump(mtm, 0.5);
    say(format!("and is read no more: {}", looks() == before));
    take()?;

    if !has("--keep-button") {
        let other = "Control+Alt+F19"
            .parse::<KeySpec>()
            .map_err(|e| e.to_string())?;
        hotkeys.bind(&other).map_err(|e| e.to_string())?;
    }
    made_up_press(mtm, code, bit)?;
    say(format!("with another hotkey: {}", take()?));
    Ok(())
}

/// The event of an Option key with this device bit going down or up.
fn modifier_event(code: u16, down: bool, bit: u64) -> Result<CFRetained<CGEvent>, String> {
    let event = CGEvent::new_keyboard_event(None, code, down).ok_or("no event could be made")?;
    let flags = if down {
        CGEventFlags::MaskAlternate.0 | bit | 0x100
    } else {
        0x100
    };
    CGEvent::set_flags(Some(&event), CGEventFlags(flags));
    Ok(event)
}

/// Whether nobody holds these keys: registers them exclusively and lets them go at once.
fn free(manager: &GlobalHotKeyManager, keys: HotKey) -> bool {
    let free = manager.register(keys).is_ok();
    if free {
        let _ = manager.unregister(keys);
    }
    free
}

/// `harness hotkey`: what [`MacHotkeys`] registers and removes, seen from outside it. No key is pressed.
pub(crate) fn hotkey(mtm: MainThreadMarker, args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--button") {
        return button(mtm, args);
    }
    if args.iter().any(|a| a == "--messages") {
        return messages(mtm, args.iter().any(|a| a == "--run-loop-only"));
    }
    if args.iter().any(|a| a == "--away") {
        return away(mtm, args.iter().any(|a| a == "--no-observers"));
    }
    if args.iter().any(|a| a == "--layouts") {
        layouts(mtm, args.iter().any(|a| a == "--always-9"));
        return Ok(());
    }
    let events: EventSender = Arc::new(|_| {});
    let mut hotkeys = MacHotkeys::new(mtm, events).map_err(|e| e.to_string())?;
    let spec = |text: &str| text.parse::<KeySpec>().map_err(|e| e.to_string());

    // The other program: holds one key for a while.
    if let Some(keys) = value(args, "--hold") {
        hotkeys.bind(&spec(keys)?).map_err(|e| e.to_string())?;
        say("holding".to_owned());
        let seconds = value(args, "--seconds").map_or(Ok(8.0), str::parse::<f64>);
        let seconds = seconds.map_err(|e| e.to_string())?;
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(seconds));
        return Ok(());
    }

    let held_by_other = value(args, "--held").ok_or("hotkey needs --hold or --held")?;
    let outside = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
    let both = Some(Modifiers::CONTROL | Modifiers::ALT);
    let first = HotKey::new(both, Code::F19);
    let second = HotKey::new(both, Code::F18);
    let escapes = [
        HotKey::new(None, Code::Escape),
        HotKey::new(both, Code::Escape),
    ];

    hotkeys
        .bind(&spec("Control+Alt+F19")?)
        .map_err(|e| e.to_string())?;
    say(format!("bound, so taken: {}", !free(&outside, first)));
    say(format!("held: {:?}", hotkeys.is_held()));
    say(format!(
        "esc free before recording: {}",
        escapes.iter().all(|k| free(&outside, *k))
    ));
    hotkeys.listen_for_cancel(true);
    say(format!(
        "esc taken while recording, alone and with the modifiers: {}",
        escapes.iter().all(|k| !free(&outside, *k))
    ));
    hotkeys
        .bind(&spec("Control+Alt+F18")?)
        .map_err(|e| e.to_string())?;
    say(format!(
        "rebound: old free {}, new taken {}",
        free(&outside, first),
        !free(&outside, second)
    ));
    let refused = hotkeys.bind(&spec(held_by_other)?);
    say(format!(
        "a key another program holds: {}",
        match refused {
            Err(HotkeyError::Taken(_)) => "refused as taken".to_owned(),
            other => format!("{other:?}"),
        }
    ));
    say(format!(
        "after the refusal the one before stays: {}",
        !free(&outside, second)
    ));
    hotkeys.listen_for_cancel(false);
    say(format!(
        "esc free after recording: {}",
        escapes.iter().all(|k| free(&outside, *k))
    ));
    drop(hotkeys);
    say(format!("free once dropped: {}", free(&outside, second)));
    Ok(())
}

/// The few Carbon calls that make the hotkey service's own message, so that a test can send one without
/// pressing a key. Names, values and types are those of `CarbonEventsCore.h` and `CarbonEvents.h`.
mod carbon {
    use std::ffi::c_void;

    type EventRef = *mut c_void;
    type EventQueueRef = *mut c_void;

    #[repr(C)]
    struct EventHotKeyId {
        signature: u32,
        id: u32,
    }

    const fn four(code: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*code)
    }

    const CLASS_KEYBOARD: u32 = four(b"keyb");
    const PARAM_DIRECT_OBJECT: u32 = four(b"----");
    const TYPE_HOTKEY_ID: u32 = four(b"hkid");
    const PRIORITY_STANDARD: i16 = 1;
    pub(super) const PRESSED: u32 = 5;
    pub(super) const RELEASED: u32 = 6;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn CreateEvent(
            allocator: *const c_void,
            class: u32,
            kind: u32,
            when: f64,
            attributes: u32,
            out: *mut EventRef,
        ) -> i32;
        fn SetEventParameter(
            event: EventRef,
            name: u32,
            kind: u32,
            size: usize,
            data: *const c_void,
        ) -> i32;
        fn GetMainEventQueue() -> EventQueueRef;
        fn PostEventToQueue(queue: EventQueueRef, event: EventRef, priority: i16) -> i32;
        fn ReleaseEvent(event: EventRef);
    }

    /// Puts "hotkey `id` was pressed" (or released) into this process's own main queue.
    pub(super) fn post(kind: u32, id: u32) -> Result<(), String> {
        let data = EventHotKeyId { signature: 0, id };
        let mut event: EventRef = std::ptr::null_mut();
        // SAFETY: `event` is a valid out pointer; the parameter is copied from `data`, whose size is given;
        // the event is released once, after the queue has taken its own reference. Nothing leaves this
        // process.
        let status = unsafe {
            let made = CreateEvent(
                std::ptr::null(),
                CLASS_KEYBOARD,
                kind,
                0.0,
                0,
                &raw mut event,
            );
            if made != 0 {
                return Err(format!("CreateEvent: {made}"));
            }
            let mut status = SetEventParameter(
                event,
                PARAM_DIRECT_OBJECT,
                TYPE_HOTKEY_ID,
                size_of::<EventHotKeyId>(),
                (&raw const data).cast(),
            );
            if status == 0 {
                status = PostEventToQueue(GetMainEventQueue(), event, PRIORITY_STANDARD);
            }
            ReleaseEvent(event);
            status
        };
        if status == 0 {
            Ok(())
        } else {
            Err(format!("posting the message: {status}"))
        }
    }
}

/// `harness hotkey --messages`: from the hotkey service's message to the events the app gets.
fn messages(mtm: MainThreadMarker, run_loop_only: bool) -> Result<(), String> {
    let heard: Arc<Mutex<Vec<Event>>> = Arc::default();
    let events: EventSender = {
        let heard = heard.clone();
        Arc::new(move |event| {
            if let Ok(mut heard) = heard.lock() {
                heard.push(event);
            }
        })
    };
    NSApplication::sharedApplication(mtm).finishLaunching();
    let mut hotkeys = MacHotkeys::new(mtm, events).map_err(|e| e.to_string())?;
    let keys = "Control+Alt+F19"
        .parse::<KeySpec>()
        .map_err(|e| e.to_string())?;
    hotkeys.bind(&keys).map_err(|e| e.to_string())?;
    let talk = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::F19).id();
    let esc = HotKey::new(None, Code::Escape).id();
    let esc_held = HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::Escape).id();

    let send = |kind: u32, id: u32| -> Result<(), String> {
        carbon::post(kind, id)?;
        if run_loop_only {
            pause(0.1);
        } else {
            pump(mtm, 0.1);
        }
        Ok(())
    };
    let take = || -> Result<String, String> {
        let mut heard = heard.lock().map_err(|e| e.to_string())?;
        Ok(format!("{:?}", std::mem::take(&mut *heard)))
    };

    send(carbon::PRESSED, talk)?;
    send(carbon::RELEASED, talk)?;
    say(format!("press and release: {}", take()?));
    send(carbon::PRESSED, esc)?;
    say(format!("esc while not recording: {}", take()?));
    hotkeys.listen_for_cancel(true);
    send(carbon::PRESSED, esc)?;
    send(carbon::RELEASED, esc)?;
    send(carbon::PRESSED, esc_held)?;
    send(carbon::RELEASED, esc_held)?;
    say(format!("esc twice while recording: {}", take()?));
    hotkeys.listen_for_cancel(false);

    // What the app's report does must not disturb the hotkey that is in force.
    let _ = machine::lines();
    send(carbon::PRESSED, talk)?;
    send(carbon::RELEASED, talk)?;
    say(format!("after a report: {}", take()?));

    let bind = |hotkeys: &mut MacHotkeys, text: &str| -> Result<(), String> {
        let keys = text.parse::<KeySpec>().map_err(|e| e.to_string())?;
        hotkeys.bind(&keys).map_err(|e| e.to_string())
    };
    send(carbon::PRESSED, talk)?;
    bind(&mut hotkeys, "Control+Alt+F18")?;
    say(format!("changed while held: {}", take()?));

    // A release that never comes (sleep, a locked screen): the end of the recording has to make up for it,
    // with modifiers, which can be asked about, and without, which cannot.
    for text in ["Control+Alt+F19", "F19"] {
        bind(&mut hotkeys, text)?;
        let mods = text
            .contains('+')
            .then_some(Modifiers::CONTROL | Modifiers::ALT);
        let id = HotKey::new(mods, Code::F19).id();
        take()?;
        send(carbon::PRESSED, id)?;
        hotkeys.listen_for_cancel(true);
        hotkeys.listen_for_cancel(false);
        send(carbon::PRESSED, id)?;
        send(carbon::RELEASED, id)?;
        say(format!(
            "{text}, a release lost, then another press: {}",
            take()?
        ));
    }
    Ok(())
}

/// The layouts the check of Command+V reads, by the ids macOS gives them.
const LAYOUTS: [(&str, &str); 5] = [
    ("U.S.", "com.apple.keylayout.US"),
    ("Dvorak", "com.apple.keylayout.Dvorak"),
    (
        "Dvorak-QWERTY Command",
        "com.apple.keylayout.DVORAK-QWERTYCMD",
    ),
    ("Telugu", "com.apple.keylayout.Telugu"),
    ("Devanagari", "com.apple.keylayout.Devanagari"),
];

/// `harness hotkey --layouts`: the key that Command+V would send on each, without switching to any. With
/// `always_nine` it answers 9 for every layout, as a lookup that gave up would.
fn layouts(mtm: MainThreadMarker, always_nine: bool) {
    for (name, id) in LAYOUTS {
        match keys::v_on_layout(mtm, id) {
            Some(found) => {
                let own = found.own.map_or("none".to_owned(), |code| code.to_string());
                let used = if always_nine { 9 } else { found.used };
                say(format!("{name}: own {own}, used {used}"));
            }
            None => say(format!("{name}: cannot be read")),
        }
    }
}

/// `harness hotkey --away`: the real observers, with notices made up here. The workspace ones go into this
/// process's own notification centre, and the screen's lock and unlock go out under private names, never the
/// real ones. The hotkey is put into each state as a real press would put it, with the time handed in; no key
/// is sent and nothing sleeps or locks.
fn away(mtm: MainThreadMarker, no_observers: bool) -> Result<(), String> {
    let heard: Arc<Mutex<Vec<Event>>> = Arc::default();
    let events: EventSender = {
        let heard = heard.clone();
        Arc::new(move |event| {
            if let Ok(mut heard) = heard.lock() {
                heard.push(event);
            }
        })
    };
    NSApplication::sharedApplication(mtm).finishLaunching();
    let keys = "Control+Alt+F19"
        .parse::<KeySpec>()
        .map_err(|e| e.to_string())?;
    let locked = format!("dev.dhvani.test.locked.{}", std::process::id());
    let unlocked = format!("dev.dhvani.test.unlocked.{}", std::process::id());
    // One for each case, so that nothing of the last one, such as when the key last moved, is carried over.
    // The one before is dropped first: it holds the key.
    let fresh = |old: Option<MacHotkeys>| -> Result<MacHotkeys, String> {
        drop(old);
        let mut hotkeys = MacHotkeys::new(mtm, events.clone()).map_err(|e| e.to_string())?;
        hotkeys.bind(&keys).map_err(|e| e.to_string())?;
        hotkeys.watch_instead(
            mtm,
            (!no_observers).then_some((locked.as_str(), unlocked.as_str())),
        );
        Ok(hotkeys)
    };
    let mut hotkeys = fresh(None)?;

    let workspace = |name: &NSNotificationName| {
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: the name is a notification's, and no object goes with it.
        unsafe { center.postNotificationName_object(name, None) };
        pump(mtm, 0.2);
    };
    // What AppKit does to an app that is not the one in front, which a menu-bar app never is: its notices from
    // other processes are held back unless its observer asked for them at once.
    NSDistributedNotificationCenter::defaultCenter().setSuspended(true);
    let screen = |name: &str| {
        let center = NSDistributedNotificationCenter::defaultCenter();
        // SAFETY: the name is a private one of this run, and nothing goes with it. Not "deliver at once":
        // that the observer asked for it is part of what is checked.
        unsafe {
            center.postNotificationName_object_userInfo_deliverImmediately(
                &NSString::from_str(name),
                None,
                None,
                false,
            );
        }
        pump(mtm, 0.6);
    };
    // SAFETY: AppKit exports these names as immutable strings.
    let (will_sleep, did_wake, resigned, active) = unsafe {
        (
            NSWorkspaceWillSleepNotification,
            NSWorkspaceDidWakeNotification,
            NSWorkspaceSessionDidResignActiveNotification,
            NSWorkspaceSessionDidBecomeActiveNotification,
        )
    };
    let take = || -> Result<String, String> {
        let mut heard = heard.lock().map_err(|e| e.to_string())?;
        Ok(format!("{:?}", std::mem::take(&mut *heard)))
    };
    let ago = |ms: u64| {
        Instant::now()
            .checked_sub(Duration::from_millis(ms))
            .ok_or("the Mac has only just started")
    };
    // Held down for five seconds, and recorded.
    let held = |hotkeys: &mut MacHotkeys| -> Result<(), String> {
        hotkey::pretend(true, ago(5000)?);
        hotkeys.listen_for_cancel(true);
        take()?;
        Ok(())
    };
    workspace(will_sleep);
    workspace(resigned);
    screen(&locked);
    say(format!("idle: {}", take()?));

    held(&mut hotkeys)?;
    workspace(will_sleep);
    say(format!("held, then sleep: {}", take()?));

    hotkeys = fresh(Some(hotkeys))?;
    held(&mut hotkeys)?;
    workspace(resigned);
    say(format!("held, then another user: {}", take()?));

    hotkeys = fresh(Some(hotkeys))?;
    held(&mut hotkeys)?;
    screen(&locked);
    say(format!("held, then lock: {}", take()?));

    hotkeys = fresh(Some(hotkeys))?;
    hotkey::pretend(true, ago(5000)?);
    hotkeys.listen_for_cancel(true);
    hotkey::pretend(false, ago(4900)?);
    hotkey::pretend(true, ago(4800)?);
    hotkey::pretend(false, ago(4700)?);
    take()?;
    screen(&locked);
    say(format!("hands-free, then lock: {}", take()?));

    hotkeys = fresh(Some(hotkeys))?;
    hotkey::pretend(true, ago(200)?);
    hotkeys.listen_for_cancel(true);
    take()?;
    screen(&locked);
    say(format!("just pressed, then lock: {}", take()?));

    hotkeys = fresh(Some(hotkeys))?;
    held(&mut hotkeys)?;
    workspace(will_sleep);
    screen(&locked);
    say(format!("held, then sleep and lock: {}", take()?));

    // The release happened behind the lock screen: down is still set, nothing records and no key is held.
    for (what, notice) in [("wake", did_wake), ("the user is back", active)] {
        hotkeys = fresh(Some(hotkeys))?;
        hotkey::pretend(true, ago(5000)?);
        take()?;
        workspace(notice);
        say(format!("a release lost, then {what}: {}", take()?));
        hotkey::pretend(true, ago(0)?);
        say(format!("the next press: {}", take()?));
    }
    // A press made as the Mac wakes, which no app has answered: it gets no release it did not have.
    hotkeys = fresh(Some(hotkeys))?;
    hotkey::pretend(true, ago(0)?);
    take()?;
    workspace(did_wake);
    say(format!("just pressed, then wake: {}", take()?));
    hotkeys = fresh(Some(hotkeys))?;
    hotkey::pretend(true, ago(5000)?);
    take()?;
    screen(&unlocked);
    say(format!("a release lost, then unlock: {}", take()?));
    drop(hotkeys);
    Ok(())
}
