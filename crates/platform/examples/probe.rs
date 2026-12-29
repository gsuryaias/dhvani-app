//! Answers, on a real Mac, what no document says of hotkeys, pasting and permissions.
//!
//! Bundle it as `Dhvani.app` with `scripts/bundle-mac.sh --example probe`. What it may do
//! depends on how it is started: from a shell it borrows the shell's permissions, started
//! with `open` it has only its own. `report` and `hotkey` print which of the two this is.
//!
//! ```text
//! probe report                      permissions and system, as this process sees them
//! probe hotkey [--seconds N] [--no-plain-esc] [--no-chord-esc]
//!                                   registers the hotkeys and logs events and key state
//! probe post [--tap hid|session] [--min-idle S] [--pid N] <step>...
//!                                   sends keys, only while testpad is in front; with --pid
//!                                   only to that testpad process, whatever is in front
//!                                   steps: +opt -opt +shift -shift +cmd -cmd +space -space
//!                                   +esc -esc +v -v +f19 -f19 wait=MS mark=NAME state
//! probe modifiers [--seconds N]     can this process see a held modifier key? Sends nothing
//! probe count [--min-idle S]        which posted F19s move the hardware count of typed keys, only while testpad
//!                                   is in front
//! probe merge [--min-idle S] [--command no]
//!                                   presses Right Option as a keyboard would while a Command posted into the session,
//!                                   as our Command+V is, is down, only while testpad is in front: a watcher of the
//!                                   modifiers shows which flags the press carries
//! probe other-program [--min-idle S]
//!                                   Right Option held as on a keyboard while another program's Command goes down and
//!                                   up with empty flags, only while testpad is in front
//! probe promises                    promised clipboard data, on private pasteboards
//! probe promise-hold <name> <s>     promises on that pasteboard and logs who asks when
//! probe ask microphone|paste|input-monitoring --user-is-here
//!                                             needs the user: makes macOS ask for one permission
//! probe tap [--seconds N] [--try-anyway]      needs the user: listen-only tap
//! probe clipboard-read --user-is-here         needs the user: reads the clipboard once
//! probe paste --replace-clipboard [--level hid|session] [--send-anyway]
//!                                             needs the user: Command+V into testpad
//! ```
//!
//! Only `clipboard-read` reads the user's clipboard, and no command prints what it holds.
//! Only `ask` and `clipboard-read` make macOS show a question.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    mac::main()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("probe: macOS only");
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::ffi::{CStr, c_void};
    use std::io::Write as _;
    use std::process::{Child, Command, ExitCode, Stdio};
    use std::ptr::NonNull;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use dhvani_platform::mac::held::{Held, Level};
    use dhvani_platform::mac::signals;
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSPasteboard, NSPasteboardContentsOptions,
        NSPasteboardType, NSPasteboardTypeString, NSRunningApplication, NSWorkspace,
    };
    use objc2_application_services::{AXIsProcessTrusted, AXIsProcessTrustedWithOptions};
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    use objc2_core_foundation::{
        CFBoolean, CFDictionary, CFMachPort, CFRetained, CFRunLoop, CFString, CFType,
        kCFRunLoopCommonModes, kCFRunLoopDefaultMode,
    };
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID,
        CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
        CGPreflightListenEventAccess, CGPreflightPostEventAccess, CGRequestListenEventAccess,
        CGSessionCopyCurrentDictionary,
    };
    use objc2_foundation::{
        NSArray, NSBundle, NSDate, NSDefaultRunLoopMode, NSObject, NSObjectProtocol, NSProcessInfo,
        NSRunLoop, NSString, NSTimer,
    };

    const TESTPAD: &str = "dev.dhvani.testpad";
    const BLOCKED: u8 = 77;

    /// Virtual key codes of an ANSI keyboard (`Events.h` of HIToolbox).
    mod key {
        pub const V: u16 = 9;
        pub const SPACE: u16 = 49;
        pub const ESCAPE: u16 = 53;
        pub const COMMAND: u16 = 55;
        pub const SHIFT: u16 = 56;
        pub const OPTION: u16 = 58;
        pub const CONTROL: u16 = 59;
        pub const RIGHT_OPTION: u16 = 61;
        pub const F19: u16 = 80;
    }

    pub fn main() -> ExitCode {
        let mut args = std::env::args().skip(1);
        let command = args.next().unwrap_or_else(|| "report".to_owned());
        let rest: Vec<String> = args.collect();
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("probe: must run on the main thread");
            return ExitCode::FAILURE;
        };
        // Whatever ends a command that presses keys, they go up: [`Held`] does for a return and a panic, this for
        // signals.
        let presses = ["post", "merge", "other-program", "count", "paste"];
        if presses.contains(&command.as_str())
            && let Err(error) =
                signals::let_go_when_told_to_end(true, |count| say(&format!("let go of {count}")))
        {
            eprintln!("probe: the signals cannot be watched: {error}");
            return ExitCode::FAILURE;
        }
        let result = match command.as_str() {
            "report" => report(),
            "hotkey" => hotkey(mtm, &rest),
            "modifiers" => modifiers(&rest),
            "post" => post(&rest),
            "merge" => merge(&rest),
            "other-program" => other_program(&rest),
            "count" => count(&rest),
            "promises" => promises(mtm),
            "promise-hold" => promise_hold(mtm, &rest),
            "promise-read" => promise_read(&rest),
            "promise-owner" => promise_owner(mtm, &rest),
            "ask" => ask(&rest),
            "tap" => tap(&rest),
            "clipboard-read" => clipboard_read(&rest),
            "paste" => paste(mtm, &rest),
            other => Err(Stop::Usage(format!("unknown command {other}"))),
        };
        match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(Stop::Usage(why)) => {
                eprintln!("probe: {why}");
                ExitCode::from(2)
            }
            Err(Stop::Blocked(why)) => {
                say(&format!("blocked: {why}"));
                ExitCode::from(BLOCKED)
            }
            Err(Stop::Failed(why)) => {
                say(&format!("failed: {why}"));
                ExitCode::FAILURE
            }
        }
    }

    enum Stop {
        Usage(String),
        Blocked(String),
        Failed(String),
    }

    fn say(line: &str) {
        println!("{line}");
        // Another program waits for some of these lines while we keep running.
        let _ = std::io::stdout().flush();
    }

    fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let at = args.iter().position(|a| a == flag)?;
        args.get(at + 1).map(String::as_str)
    }

    fn number(args: &[String], flag: &str, default: f64) -> Result<f64, Stop> {
        match flag_value(args, flag) {
            None => Ok(default),
            Some(text) => text
                .parse()
                .map_err(|_| Stop::Usage(format!("{flag} wants a number"))),
        }
    }

    /// Milliseconds since this Mac started, on a clock that all processes share.
    fn now_ms() -> f64 {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: CLOCK_UPTIME_RAW is a valid clock and `time` is writable.
        unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut time) };
        time.tv_sec as f64 * 1e3 + time.tv_nsec as f64 / 1e6
    }

    /// Runs the run loop, so that pasteboard requests and workspace changes are served.
    fn pump(time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            let slice = NSDate::dateWithTimeIntervalSinceNow(0.005);
            // SAFETY: the mode is an immutable string exported by Foundation.
            let mode = unsafe { NSDefaultRunLoopMode };
            NSRunLoop::currentRunLoop().runMode_beforeDate(mode, &slice);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // ---- what this process may do ----------------------------------------------------

    fn started_how() -> String {
        // SAFETY: getppid has no preconditions.
        let parent = unsafe { libc::getppid() };
        let bundle = NSBundle::mainBundle()
            .bundleIdentifier()
            .map_or_else(|| "none".to_owned(), |b| b.to_string());
        let by = if parent == 1 {
            "launchd, as `open` does"
        } else {
            "another program, whose permissions it shares"
        };
        format!("bundle id {bundle}; parent is {by}")
    }

    /// A `CFStringRef const` that only newer systems export.
    fn ax_constant(name: &CStr) -> Option<&'static CFString> {
        // SAFETY: the name is a valid C string. dlsym returns null when there is no such
        // symbol, which is checked below.
        let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        if symbol.is_null() {
            return None;
        }
        // SAFETY: the header declares both names we look up as `CFStringRef const`, so the
        // address holds a pointer to a constant CFString that lives as long as the process.
        unsafe { (*symbol.cast::<*const CFString>()).as_ref() }
    }

    /// Whether this process may make Accessibility requests to the target. `None`: this
    /// system cannot say. No prompt option is passed, so nothing is shown to the user.
    fn ax_allows(target: &CFString) -> Option<bool> {
        let option = ax_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier")?;
        let options = CFDictionary::from_slices(&[option], &[target]);
        // SAFETY: the dictionary holds the documented key with a CFString value and no
        // prompt option.
        Some(unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) })
    }

    fn may_paste_into(bundle_id: &str) -> Option<bool> {
        ax_allows(&CFString::from_str(bundle_id))
    }

    fn may_paste_anywhere() -> Option<bool> {
        ax_allows(ax_constant(c"kAXTrustedCheckTargetAllApplications")?)
    }

    fn accessibility_trusted() -> bool {
        // SAFETY: the function takes nothing and only reads this process's trust state.
        unsafe { AXIsProcessTrusted() }
    }

    fn microphone() -> &'static str {
        // SAFETY: the constant is an immutable string exported by AVFoundation.
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return "no audio media type";
        };
        // SAFETY: reading the status with a valid media type shows no prompt.
        let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
        match status {
            AVAuthorizationStatus::NotDetermined => "not asked yet",
            AVAuthorizationStatus::Restricted => "restricted",
            AVAuthorizationStatus::Denied => "denied",
            AVAuthorizationStatus::Authorized => "allowed",
            _ => "unknown value",
        }
    }

    fn access_behavior(board: &NSPasteboard) -> String {
        if !board.respondsToSelector(sel!(accessBehavior)) {
            return "not available before macOS 15.4".to_owned();
        }
        match board.accessBehavior().0 {
            0 => "default (never asked)",
            1 => "ask",
            2 => "alwaysAllow",
            3 => "alwaysDeny",
            _ => "unknown value",
        }
        .to_owned()
    }

    fn secure_input() -> bool {
        #[link(name = "Carbon", kind = "framework")]
        // SAFETY: this matches `CarbonEventsCore.h`, where the function returns a Boolean.
        unsafe extern "C" {
            fn IsSecureEventInputEnabled() -> u8;
        }
        // SAFETY: the function takes nothing and returns a Boolean.
        unsafe { IsSecureEventInputEnabled() != 0 }
    }

    fn screen_locked() -> bool {
        let Some(session) = CGSessionCopyCurrentDictionary() else {
            // No login session at all: nothing we post would go where we think.
            return true;
        };
        let name = CFString::from_static_str("CGSSessionScreenIsLocked");
        let pointer: *const CFString = &*name;
        // SAFETY: the dictionary's keys are CFStrings, so a CFString pointer is a valid key.
        // The presence of the key is all that is read.
        unsafe { session.contains_ptr_key(pointer.cast::<c_void>()) }
    }

    fn permission_lines() -> Vec<(&'static str, String)> {
        let yes = |b: bool| if b { "yes" } else { "no" }.to_owned();
        let per_app = |b: Option<bool>| b.map_or_else(|| "cannot ask".to_owned(), yes);
        vec![
            ("microphone", microphone().to_owned()),
            (
                "CGPreflightListenEventAccess (Input Monitoring)",
                yes(CGPreflightListenEventAccess()),
            ),
            (
                "CGPreflightPostEventAccess",
                yes(CGPreflightPostEventAccess()),
            ),
            ("AXIsProcessTrusted", yes(accessibility_trusted())),
            ("may paste into testpad", per_app(may_paste_into(TESTPAD))),
            ("may paste into every app", per_app(may_paste_anywhere())),
        ]
    }

    fn report() -> Result<(), Stop> {
        say(&format!("started: {}", started_how()));
        say(&format!(
            "macOS: {}",
            NSProcessInfo::processInfo().operatingSystemVersionString()
        ));
        for (name, value) in permission_lines() {
            say(&format!("{name}: {value}"));
        }
        let general = NSPasteboard::generalPasteboard();
        say(&format!(
            "NSPasteboard.accessBehavior (general): {}",
            access_behavior(&general)
        ));
        say(&format!("secure input on somewhere: {}", secure_input()));
        say(&format!("screen locked: {}", screen_locked()));
        say("done");
        // `open -W` cannot wait for a program that has already gone, and then fails.
        pump(Duration::from_secs(1));
        Ok(())
    }

    // ---- the hotkey --------------------------------------------------------------------

    fn key_down(state: CGEventSourceStateID, code: u16) -> bool {
        CGEventSource::key_state(state, code)
    }

    fn flag_names(flags: CGEventFlags) -> String {
        let mut names = Vec::new();
        for (mask, name) in [
            (CGEventFlags::MaskAlternate, "opt"),
            (CGEventFlags::MaskShift, "shift"),
            (CGEventFlags::MaskCommand, "cmd"),
            (CGEventFlags::MaskControl, "ctrl"),
        ] {
            if flags.contains(mask) {
                names.push(name);
            }
        }
        if names.is_empty() {
            "-".to_owned()
        } else {
            names.join("+")
        }
    }

    /// What the two key-state tables say now.
    fn key_snapshot() -> String {
        const COMBINED: CGEventSourceStateID = CGEventSourceStateID::CombinedSessionState;
        const HID: CGEventSourceStateID = CGEventSourceStateID::HIDSystemState;
        let held = |code| {
            format!(
                "{}{}",
                u8::from(key_down(COMBINED, code)),
                u8::from(key_down(HID, code))
            )
        };
        format!(
            "space={} esc={} opt={} shift={} rightopt={} flags={}/{}",
            held(key::SPACE),
            held(key::ESCAPE),
            held(key::OPTION),
            held(key::SHIFT),
            held(key::RIGHT_OPTION),
            flag_names(CGEventSource::flags_state(COMBINED)),
            flag_names(CGEventSource::flags_state(HID)),
        )
    }

    fn hotkey(mtm: MainThreadMarker, args: &[String]) -> Result<(), Stop> {
        let seconds = number(args, "--seconds", 15.0)?;
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        say(&format!("started: {}", started_how()));
        for (name, value) in permission_lines() {
            say(&format!("{name}: {value}"));
        }

        let talk = HotKey::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::Space);
        let mut keys = vec![("talk (opt+shift+space)", talk)];
        if !args.iter().any(|a| a == "--no-plain-esc") {
            keys.push(("plain esc", HotKey::new(None, Code::Escape)));
        }
        if !args.iter().any(|a| a == "--no-chord-esc") {
            let chord = HotKey::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::Escape);
            keys.push(("opt+shift+esc", chord));
        }
        let names: HashMap<u32, &str> = keys.iter().map(|(n, k)| (k.id(), *n)).collect();

        // The handler can be set only once, and an event that arrives before it is set
        // fixes "no handler" for good, so it goes first.
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            say(&format!(
                "t={:.1} event {} {:?} [{}]",
                now_ms(),
                names.get(&event.id).copied().unwrap_or("unknown"),
                event.state,
                key_snapshot(),
            ));
        }));

        let manager = GlobalHotKeyManager::new()
            .map_err(|e| Stop::Failed(format!("no hotkey manager: {e}")))?;
        for (name, hotkey) in &keys {
            match manager.register(*hotkey) {
                Ok(()) => say(&format!("registered {name}")),
                Err(error) => return Err(Stop::Failed(format!("{name}: {error}"))),
            }
        }
        say("key state is shown as combined-session, then HID: 10 means only combined says down");

        let manager = Rc::new(manager);
        let registered: Vec<HotKey> = keys.iter().map(|(_, k)| *k).collect();
        let started = Instant::now();
        let last = RefCell::new(String::new());
        let tick = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            let now = key_snapshot();
            if *last.borrow() != now {
                say(&format!("t={:.1} keys [{now}]", now_ms()));
                *last.borrow_mut() = now;
            }
            if started.elapsed().as_secs_f64() >= seconds {
                let removed = manager.unregister_all(&registered);
                say(&format!("done, unregistered: {}", removed.is_ok()));
                std::process::exit(0);
            }
        });
        // SAFETY: the block captures only values that are used on the main thread, and the
        // timer is scheduled on the main run loop.
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.005, true, &tick) };
        say("ready");
        app.run();
        Ok(())
    }

    // ---- sending keys, only into testpad ------------------------------------------------

    /// Seconds since a real or simulated input event of the given kind.
    /// Whether `CGEventSourceKeyState` answers for a process without any permission. It
    /// watches what the user holds while they work, so it looks at modifier keys only and
    /// keeps nothing but yes or no.
    fn modifiers(args: &[String]) -> Result<(), Stop> {
        const HID: CGEventSourceStateID = CGEventSourceStateID::HIDSystemState;
        const COMBINED: CGEventSourceStateID = CGEventSourceStateID::CombinedSessionState;
        // Command, Shift, Option and Control, left and right.
        const MODIFIERS: [u16; 8] = [54, 55, 56, 60, 58, 61, 59, 62];
        let seconds = number(args, "--seconds", 60.0)?;
        say(&format!("started: {}", started_how()));
        say(&format!(
            "Input Monitoring {}, posting {}",
            CGPreflightListenEventAccess(),
            CGPreflightPostEventAccess()
        ));
        let held = |state| MODIFIERS.iter().any(|&code| key_down(state, code));
        let started = Instant::now();
        let (mut hid, mut combined, mut flags) = (false, false, false);
        let mask = CGEventFlags::MaskShift
            | CGEventFlags::MaskCommand
            | CGEventFlags::MaskAlternate
            | CGEventFlags::MaskControl;
        while started.elapsed().as_secs_f64() < seconds && !(hid && combined) {
            hid |= held(HID);
            combined |= held(COMBINED);
            flags |= CGEventSource::flags_state(HID).intersects(mask);
            std::thread::sleep(Duration::from_millis(5));
        }
        // The key state can change a moment before the event is counted.
        std::thread::sleep(Duration::from_millis(200));
        let changed = since(HID, CGEventType::FlagsChanged) < started.elapsed().as_secs_f64();
        say(&format!(
            "after {:.0} s: a modifier key was seen down: hid={hid} combined={combined}; \
             modifier flags seen: {flags}; a modifier changed meanwhile: {changed}",
            started.elapsed().as_secs_f64()
        ));
        say("done");
        Ok(())
    }

    fn since(state: CGEventSourceStateID, kind: CGEventType) -> f64 {
        CGEventSource::seconds_since_last_event_type(state, kind)
    }

    /// `kCGAnyInputEventType`, which the bindings do not name.
    const ANY_INPUT: CGEventType = CGEventType(u32::MAX);

    fn bundle_in_front() -> Option<String> {
        pump(Duration::from_millis(15));
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()?
            .bundleIdentifier()
            .map(|b| b.to_string())
    }

    fn safe_to_type() -> Result<(), String> {
        if screen_locked() {
            return Err("the screen is locked".to_owned());
        }
        if bundle_in_front().as_deref() != Some(TESTPAD) {
            return Err("testpad is not in front".to_owned());
        }
        Ok(())
    }

    /// Where keys go: into the event stream, or straight to one process.
    #[derive(Clone, Copy)]
    enum To {
        Stream(CGEventTapLocation),
        Process(libc::pid_t),
    }

    fn send(to: To, code: u16, down: bool, flags: CGEventFlags) {
        let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
        let event = CGEvent::new_keyboard_event(source.as_deref(), code, down);
        CGEvent::set_flags(event.as_deref(), flags);
        match to {
            To::Stream(tap) => CGEvent::post(tap, event.as_deref()),
            To::Process(pid) => CGEvent::post_to_pid(pid, event.as_deref()),
        }
    }

    fn key_of(name: &str) -> Option<(u16, CGEventFlags)> {
        Some(match name {
            "opt" => (key::OPTION, CGEventFlags::MaskAlternate),
            "shift" => (key::SHIFT, CGEventFlags::MaskShift),
            "cmd" => (key::COMMAND, CGEventFlags::MaskCommand),
            "ctrl" => (key::CONTROL, CGEventFlags::MaskControl),
            "space" => (key::SPACE, CGEventFlags::empty()),
            "esc" => (key::ESCAPE, CGEventFlags::empty()),
            "v" => (key::V, CGEventFlags::empty()),
            "f19" => (key::F19, CGEventFlags::empty()),
            _ => return None,
        })
    }

    /// A key that a step pressed and none has let go. Dropped with its guard, on an early way out, it is let go.
    struct Pressed {
        code: u16,
        flag: CGEventFlags,
        guard: Held,
    }

    fn level_of(to: To) -> Level {
        match to {
            To::Stream(CGEventTapLocation::HIDEventTap) => Level::Hardware,
            To::Stream(_) => Level::Session,
            To::Process(pid) => Level::Process(pid),
        }
    }

    /// Flags of a key event: the modifiers that are held, and Fn for a function key going down, without which the
    /// system ignores a simulated F-key. Not going up: the state would keep Fn down.
    fn flags_for(held: &[Pressed], code: u16, down: bool) -> CGEventFlags {
        let mut flags = held
            .iter()
            .fold(CGEventFlags::empty(), |sum, pressed| sum | pressed.flag);
        if code == key::F19 && down {
            flags |= CGEventFlags::MaskSecondaryFn;
        }
        flags
    }

    /// Lets go of everything still held. Key-ups type nothing, so this is safe anywhere.
    fn release_all(to: To, held: &mut Vec<Pressed>) {
        while let Some(pressed) = held.pop() {
            send(
                to,
                pressed.code,
                false,
                flags_for(held, pressed.code, false),
            );
            pressed.guard.forget();
        }
    }

    fn is_testpad(pid: libc::pid_t) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|app| app.bundleIdentifier())
            .is_some_and(|id| id.to_string() == TESTPAD)
    }

    fn post(args: &[String]) -> Result<(), Stop> {
        let stream = match flag_value(args, "--tap") {
            None | Some("session") => CGEventTapLocation::SessionEventTap,
            Some("hid") => CGEventTapLocation::HIDEventTap,
            Some(other) => return Err(Stop::Usage(format!("unknown tap {other}"))),
        };
        let pid: Option<libc::pid_t> = flag_value(args, "--pid")
            .map(|text| text.parse().map_err(|_| Stop::Usage("--pid".to_owned())))
            .transpose()?;
        let to = pid.map_or(To::Stream(stream), To::Process);
        let min_idle = number(args, "--min-idle", 120.0)?;
        let mut steps = Vec::new();
        let mut skip = false;
        for arg in args {
            if std::mem::take(&mut skip) {
                continue;
            }
            if arg == "--tap" || arg == "--min-idle" || arg == "--pid" {
                skip = true;
            } else {
                steps.push(arg.as_str());
            }
        }

        // Keys in the stream reach whatever has the focus, so the Mac has to be left alone.
        // Keys sent to testpad's own process reach nothing else.
        let idle = since(CGEventSourceStateID::HIDSystemState, ANY_INPUT);
        if pid.is_none() && idle < min_idle {
            return Err(Stop::Blocked(format!(
                "someone used this Mac {idle:.0} s ago, and {min_idle:.0} s of quiet are needed"
            )));
        }
        let started = Instant::now();
        // We never send mouse events, so a mouse that moves during the run is a person.
        let person_here = || {
            pid.is_none()
                && since(
                    CGEventSourceStateID::HIDSystemState,
                    CGEventType::MouseMoved,
                ) < started.elapsed().as_secs_f64()
        };
        let may_send = || match pid {
            None => safe_to_type(),
            Some(pid) if is_testpad(pid) => Ok(()),
            Some(pid) => Err(format!("process {pid} is not testpad")),
        };

        let mut held: Vec<Pressed> = Vec::new();
        for step in steps {
            if person_here() {
                release_all(to, &mut held);
                return Err(Stop::Blocked("the mouse moved, so someone is here".into()));
            }
            if let Some(ms) = step.strip_prefix("wait=") {
                let ms = ms.parse().map_err(|_| Stop::Usage(step.to_owned()))?;
                pump(Duration::from_millis(ms));
            } else if let Some(mark) = step.strip_prefix("mark=") {
                say(&format!("t={:.1} mark {mark}", now_ms()));
            } else if step == "state" {
                say(&format!(
                    "t={:.1} sender sees [{}]",
                    now_ms(),
                    key_snapshot()
                ));
            } else if let Some(name) = step.strip_prefix('+') {
                let (code, flag) = key_of(name).ok_or_else(|| Stop::Usage(step.to_owned()))?;
                if let Err(why) = may_send() {
                    release_all(to, &mut held);
                    return Err(Stop::Blocked(why));
                }
                // Noted first, so that nothing can end the program between the press and the note.
                let guard = Held::note(code, level_of(to));
                held.push(Pressed { code, flag, guard });
                let flags = flags_for(&held, code, true);
                send(to, code, true, flags);
                say(&format!("t={:.1} sent {step}", now_ms()));
            } else if let Some(name) = step.strip_prefix('-') {
                let (code, _) = key_of(name).ok_or_else(|| Stop::Usage(step.to_owned()))?;
                let (gone, kept): (Vec<_>, Vec<_>) =
                    held.into_iter().partition(|pressed| pressed.code == code);
                held = kept;
                let flags = flags_for(&held, code, false);
                send(to, code, false, flags);
                gone.into_iter().for_each(|pressed| pressed.guard.forget());
                say(&format!("t={:.1} sent {step}", now_ms()));
            } else {
                release_all(to, &mut held);
                return Err(Stop::Usage(format!("unknown step {step}")));
            }
        }
        if !held.is_empty() {
            say("releasing keys the steps left down");
            release_all(to, &mut held);
        }
        // A program that ends right after posting can lose what it posted: measured, an F19 posted at the hardware
        // level never arrived 5 times of 8, and always with this wait.
        pump(Duration::from_millis(200));
        Ok(())
    }

    /// Whether a press carries the Command that is down in the session. With `--command no` it posts none of its
    /// own: another process holds one. The press is posted at the hardware
    /// level without flags of its own, as a keyboard's would be, so that macOS fills them in; then once from a
    /// source that knows the session's state, for comparison. Command is let go whatever happens.
    fn merge(args: &[String]) -> Result<(), Stop> {
        let min_idle = number(args, "--min-idle", 120.0)?;
        let idle = since(CGEventSourceStateID::HIDSystemState, ANY_INPUT);
        if idle < min_idle {
            return Err(Stop::Blocked(format!(
                "someone used this Mac {idle:.0} s ago, and {min_idle:.0} s of quiet are needed"
            )));
        }
        safe_to_type().map_err(Stop::Blocked)?;
        let own_command = flag_value(args, "--command") != Some("no");
        // Dropped on any way out but the orderly one, and let go then, also on a signal. The hardware's state takes
        // a Command of the session over, so it is one of them whoever holds that.
        let guards = [
            Held::note(key::RIGHT_OPTION, Level::Hardware),
            Held::note(key::COMMAND, Level::Hardware),
        ];
        let command = own_command.then(|| Held::note(key::COMMAND, Level::Session));
        press_with_command(own_command);
        let_go_at_hardware()?;
        guards.into_iter().chain(command).for_each(Held::forget);
        Ok(())
    }

    /// The presses of [`merge`].
    fn press_with_command(own_command: bool) {
        let hardware = |source: CGEventSourceStateID, down: bool| {
            let source = CGEventSource::new(source);
            let event = CGEvent::new_keyboard_event(source.as_deref(), key::RIGHT_OPTION, down);
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        };
        // The session's state first: a press from a keyboard's source takes the Command out of it again.
        for (name, source) in [
            (
                "from the session's state",
                CGEventSourceStateID::CombinedSessionState,
            ),
            ("as a keyboard's", CGEventSourceStateID::HIDSystemState),
        ] {
            let command = To::Stream(CGEventTapLocation::SessionEventTap);
            if own_command {
                send(command, key::COMMAND, true, CGEventFlags::MaskCommand);
            }
            pump(Duration::from_millis(40));
            say(&format!("t={:.1} press {name}", now_ms()));
            hardware(source, true);
            pump(Duration::from_millis(60));
            hardware(source, false);
            pump(Duration::from_millis(60));
            if own_command {
                send(command, key::COMMAND, false, CGEventFlags::empty());
            }
            pump(Duration::from_millis(300));
        }
    }

    /// Lets go of Command and Right Option in the hardware's state, and fails if one of them stays. A hardware-level
    /// press without flags of its own takes the state's flags, a Command that is down in the session among them, and
    /// the hardware's state keeps that Command after the session's release: [`merge`] left this Mac with Command down
    /// (measured), and whatever was typed next would have been a shortcut.
    fn let_go_at_hardware() -> Result<(), Stop> {
        let ours = CGEventFlags::MaskCommand | CGEventFlags::MaskAlternate;
        let now = || CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState);
        for code in [key::COMMAND, key::RIGHT_OPTION] {
            let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
            let event = CGEvent::new_keyboard_event(source.as_deref(), code, false);
            // Of the modifier keys only these two, and no device bits of theirs.
            let rest = CGEventFlags(now().0 & !(ours.0 | 0x18 | 0x60));
            CGEvent::set_flags(event.as_deref(), rest);
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
            pump(Duration::from_millis(100));
        }
        if now().intersects(ours) {
            return Err(Stop::Failed(
                "Command or Option is still down: press and let go of both".into(),
            ));
        }
        Ok(())
    }

    /// Right Option held at the hardware level, as on a keyboard, and meanwhile the Command of another program, down
    /// and up, the up with empty flags, as text expanders and clipboard managers post theirs. The session's state then
    /// says that Option is up, and the hardware's still has it. Both are let go before this ends.
    fn other_program(args: &[String]) -> Result<(), Stop> {
        let min_idle = number(args, "--min-idle", 60.0)?;
        let idle = since(CGEventSourceStateID::HIDSystemState, ANY_INPUT);
        if idle < min_idle {
            return Err(Stop::Blocked(format!(
                "someone used this Mac {idle:.0} s ago, and {min_idle:.0} s of quiet are needed"
            )));
        }
        safe_to_type().map_err(Stop::Blocked)?;
        let option = |down: bool| {
            let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState);
            let event = CGEvent::new_keyboard_event(source.as_deref(), key::RIGHT_OPTION, down);
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        };
        let command = To::Stream(CGEventTapLocation::SessionEventTap);
        // As in `merge`: let go on any way out.
        let guards = [
            Held::note(key::RIGHT_OPTION, Level::Hardware),
            Held::note(key::COMMAND, Level::Hardware),
            Held::note(key::COMMAND, Level::Session),
        ];
        option(true);
        pump(Duration::from_millis(300));
        send(command, key::COMMAND, true, CGEventFlags::MaskCommand);
        pump(Duration::from_millis(40));
        send(command, key::COMMAND, false, CGEventFlags::empty());
        pump(Duration::from_millis(800));
        option(false);
        pump(Duration::from_millis(200));
        let_go_at_hardware()?;
        guards.into_iter().for_each(Held::forget);
        Ok(())
    }

    /// Which posted keys move macOS's count of the keys typed on the keyboard: F19 from each kind of source into
    /// each level, three times each, with the count of both state tables before and 800 ms after. Only while testpad
    /// is in front. Then whether a program that does not run its run loop sees the count move.
    fn count(args: &[String]) -> Result<(), Stop> {
        let min_idle = number(args, "--min-idle", 60.0)?;
        let idle = since(CGEventSourceStateID::HIDSystemState, ANY_INPUT);
        if idle < min_idle {
            return Err(Stop::Blocked(format!(
                "someone used this Mac {idle:.0} s ago, and {min_idle:.0} s of quiet are needed"
            )));
        }
        safe_to_type().map_err(Stop::Blocked)?;
        let read = |table| CGEventSource::counter_for_event_type(table, CGEventType::KeyDown);
        let both = || {
            (
                read(CGEventSourceStateID::HIDSystemState),
                read(CGEventSourceStateID::CombinedSessionState),
            )
        };
        let f19 = |source: CGEventSourceStateID, tap: CGEventTapLocation| {
            let state = source;
            let source = CGEventSource::new(source);
            let guard = Held::note(key::F19, level_of(To::Stream(tap)));
            for down in [true, false] {
                let event = CGEvent::new_keyboard_event(source.as_deref(), key::F19, down);
                // Up without the Fn that the press carried, or the state keeps it.
                let flags = if down {
                    CGEventFlags::MaskSecondaryFn
                } else {
                    CGEventFlags(
                        CGEventSource::flags_state(state).0 & !CGEventFlags::MaskSecondaryFn.0,
                    )
                };
                CGEvent::set_flags(event.as_deref(), flags);
                CGEvent::post(tap, event.as_deref());
            }
            guard.forget();
        };
        let cases = [
            (
                "keyboard source, hardware level",
                CGEventSourceStateID::HIDSystemState,
                CGEventTapLocation::HIDEventTap,
            ),
            (
                "session source, hardware level",
                CGEventSourceStateID::CombinedSessionState,
                CGEventTapLocation::HIDEventTap,
            ),
            (
                "session source, session level",
                CGEventSourceStateID::CombinedSessionState,
                CGEventTapLocation::SessionEventTap,
            ),
        ];
        for (name, source, tap) in cases {
            for _ in 0..3 {
                pump(Duration::from_millis(300));
                let before = both();
                safe_to_type().map_err(Stop::Blocked)?;
                f19(source, tap);
                pump(Duration::from_millis(800));
                let after = both();
                say(&format!(
                    "{name}: hardware count +{}, session count +{}",
                    after.0 - before.0,
                    after.1 - before.1
                ));
            }
        }
        for _ in 0..2 {
            pump(Duration::from_millis(300));
            let before = both();
            f19(
                CGEventSourceStateID::HIDSystemState,
                CGEventTapLocation::HIDEventTap,
            );
            std::thread::sleep(Duration::from_millis(1200));
            let asleep = both();
            pump(Duration::from_millis(100));
            let after = both();
            say(&format!(
                "no run loop for 1.2 s: hardware count +{}, then with it +{}",
                asleep.0 - before.0,
                after.0 - before.0
            ));
        }
        Ok(())
    }

    // ---- promised clipboard data --------------------------------------------------------

    const MARKERS: [&str; 3] = [
        "org.nspasteboard.TransientType",
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.AutoGeneratedType",
    ];
    const SAMPLE: &str = "dhvani probe text";

    fn text_type() -> &'static NSPasteboardType {
        // SAFETY: the constant is an immutable string exported by AppKit.
        unsafe { NSPasteboardTypeString }
    }

    fn promised_types() -> Retained<NSArray<NSPasteboardType>> {
        let markers: Vec<Retained<NSString>> =
            MARKERS.iter().map(|m| NSString::from_str(m)).collect();
        let mut types: Vec<&NSString> = vec![text_type()];
        types.extend(markers.iter().map(|m| &**m));
        NSArray::from_slice(&types)
    }

    fn short_type(data_type: &NSString) -> String {
        let full = data_type.to_string();
        if full == "public.utf8-plain-text" {
            "text".to_owned()
        } else {
            full.rsplit('.').next().unwrap_or_default().to_owned()
        }
    }

    #[derive(Default)]
    struct OwnerState {
        calls: RefCell<Vec<(f64, String)>>,
        provide_delay: Cell<Duration>,
        lost_at: Cell<Option<f64>>,
    }

    define_class!(
        // SAFETY:
        // - The superclass NSObject does not have any subclassing requirements.
        // - `Owner` does not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "DhvaniProbeOwner"]
        #[ivars = OwnerState]
        struct Owner;

        /// The informal protocol `NSPasteboardOwner`.
        impl Owner {
            #[unsafe(method(pasteboard:provideDataForType:))]
            fn provide(&self, board: &NSPasteboard, data_type: &NSPasteboardType) {
                let state = self.ivars();
                state
                    .calls
                    .borrow_mut()
                    .push((now_ms(), short_type(data_type)));
                std::thread::sleep(state.provide_delay.get());
                let value = if short_type(data_type) == "text" {
                    SAMPLE
                } else {
                    ""
                };
                board.setString_forType(&NSString::from_str(value), data_type);
            }

            #[unsafe(method(pasteboardChangedOwner:))]
            fn changed_owner(&self, _board: &NSPasteboard) {
                self.ivars().lost_at.set(Some(now_ms()));
            }
        }
    );

    impl Owner {
        fn new(mtm: MainThreadMarker) -> Retained<Owner> {
            let this = Owner::alloc(mtm).set_ivars(OwnerState::default());
            // SAFETY: NSObject's `init` takes no arguments and returns the object.
            unsafe { msg_send![super(this), init] }
        }

        fn reset(&self, delay: Duration) {
            self.ivars().calls.borrow_mut().clear();
            self.ivars().lost_at.set(None);
            self.ivars().provide_delay.set(delay);
        }

        /// The callbacks since `zero`, as `type@ms`.
        fn calls_since(&self, zero: f64) -> String {
            let calls = self.ivars().calls.borrow();
            if calls.is_empty() {
                return "0".to_owned();
            }
            let list: Vec<String> = calls
                .iter()
                .map(|(at, name)| format!("{name}@{:.0}ms", at - zero))
                .collect();
            format!("{} ({})", calls.len(), list.join(", "))
        }
    }

    fn owner_object(owner: &Owner) -> &AnyObject {
        owner
    }

    fn declare(board: &NSPasteboard, owner: &Owner) -> isize {
        // SAFETY: the owner implements pasteboard:provideDataForType: and outlives the
        // promise: it is kept until the scenario ends and the board is released.
        unsafe { board.declareTypes_owner(&promised_types(), Some(owner_object(owner))) }
    }

    /// Declares the same promise for this Mac only.
    fn declare_on_this_mac(board: &NSPasteboard, owner: &Owner) -> isize {
        board.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
        // SAFETY: as in `declare`.
        unsafe { board.addTypes_owner(&promised_types(), Some(owner_object(owner))) }
    }

    fn spawn_reader(board: &str, after_ms: u64, what: &str) -> Result<Child, Stop> {
        spawn_self(&["promise-read", board, &after_ms.to_string(), what])
    }

    fn spawn_self(args: &[&str]) -> Result<Child, Stop> {
        let exe = std::env::current_exe().map_err(|e| Stop::Failed(e.to_string()))?;
        Command::new(exe)
            .args(args)
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| Stop::Failed(e.to_string()))
    }

    /// Serves the pasteboard until the children have ended, and returns what they printed.
    fn serve(children: Vec<Child>) -> Result<Vec<String>, Stop> {
        let mut children = children;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let mut running = false;
            for child in &mut children {
                let ended = child.try_wait().map_err(|e| Stop::Failed(e.to_string()))?;
                running |= ended.is_none();
            }
            if !running {
                break;
            }
            if Instant::now() > deadline {
                for child in &mut children {
                    let _ = child.kill();
                }
                return Err(Stop::Failed("a reader hung for 20 s".to_owned()));
            }
            pump(Duration::from_millis(5));
        }
        children
            .into_iter()
            .map(|child| {
                let output = child
                    .wait_with_output()
                    .map_err(|e| Stop::Failed(e.to_string()))?;
                Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
            })
            .collect()
    }

    fn row(scenario: &str, calls: &str, readers: &[String]) {
        say(&format!(
            "| {scenario} | {calls} | {} |",
            readers.join("; ")
        ));
    }

    fn promises(mtm: MainThreadMarker) -> Result<(), Stop> {
        say(&format!("started: {}", started_how()));
        say(
            "| Scenario (private pasteboard, reader is another process) | Promise callbacks | What the reader got |",
        );
        say("|---|---|---|");
        let owner = Owner::new(mtm);
        let mut used = Vec::new();
        let mut board = || {
            let name = format!("dev.dhvani.probe.{}.{}", std::process::id(), used.len());
            used.push(name.clone());
            let board = NSPasteboard::pasteboardWithName(&NSString::from_str(&name));
            (name, board)
        };

        // One reader, at once.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        let count = declare(&pb, &owner);
        let zero = now_ms();
        let got = serve(vec![spawn_reader(&name, 0, "text")?])?;
        row("one reader", &owner.calls_since(zero), &got);
        say(&format!(
            "|   change count after declare {count}, after the read {} | | |",
            pb.changeCount()
        ));

        // A reader that comes late.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        declare(&pb, &owner);
        let zero = now_ms();
        let got = serve(vec![spawn_reader(&name, 700, "text")?])?;
        row(
            "slow reader, asks after 700 ms",
            &owner.calls_since(zero),
            &got,
        );

        // Three readers, one after another.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        declare(&pb, &owner);
        let zero = now_ms();
        let mut got = Vec::new();
        for _ in 0..3 {
            got.extend(serve(vec![spawn_reader(&name, 0, "text")?])?);
        }
        row("three readers in turn", &owner.calls_since(zero), &got);

        // Two readers at once, while providing takes a while.
        let (name, pb) = board();
        owner.reset(Duration::from_millis(300));
        declare(&pb, &owner);
        let zero = now_ms();
        let pair = vec![
            spawn_reader(&name, 100, "text")?,
            spawn_reader(&name, 100, "text")?,
        ];
        let got = serve(pair)?;
        row(
            "two readers at once, providing takes 300 ms",
            &owner.calls_since(zero),
            &got,
        );

        // A clipboard manager that only looks.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        declare(&pb, &owner);
        let zero = now_ms();
        let got = serve(vec![spawn_reader(&name, 0, "types")?])?;
        row(
            "a reader that only lists types",
            &owner.calls_since(zero),
            &got,
        );

        // A marker first, then the text.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        declare(&pb, &owner);
        let zero = now_ms();
        let mut got = serve(vec![spawn_reader(&name, 0, "marker")?])?;
        got.extend(serve(vec![spawn_reader(&name, 0, "text")?])?);
        row(
            "a marker is read, then the text",
            &owner.calls_since(zero),
            &got,
        );

        // The owner does not serve while the reader asks.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        declare(&pb, &owner);
        let zero = now_ms();
        let child = spawn_reader(&name, 100, "text")?;
        std::thread::sleep(Duration::from_millis(1600));
        let got = serve(vec![child])?;
        row(
            "owner's main thread asleep for 1.6 s",
            &owner.calls_since(zero),
            &got,
        );

        // Someone else takes the clipboard.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        let count = declare(&pb, &owner);
        let zero = now_ms();
        let got = serve(vec![spawn_reader(&name, 0, "write")?])?;
        pump(Duration::from_millis(300));
        let told = |owner: &Owner| {
            owner.ivars().lost_at.get().map_or_else(
                || "not told".to_owned(),
                |at| format!("told at {:.0}ms", at - zero),
            )
        };
        let before_looking = told(&owner);
        let after_count = pb.changeCount();
        pump(Duration::from_millis(300));
        row(
            "another program writes to the board",
            &format!(
                "{}; pasteboardChangedOwner: {before_looking}, after reading changeCount: {}; \
                 change count {count} to {after_count}",
                owner.calls_since(zero),
                told(&owner),
            ),
            &got,
        );

        // Step 8 of the paste: the promise becomes ordinary text.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        let count = declare(&pb, &owner);
        let zero = now_ms();
        for data_type in [
            text_type().to_string(),
            MARKERS[0].to_string(),
            MARKERS[1].to_string(),
            MARKERS[2].to_string(),
        ] {
            let value = if data_type.contains("plain-text") {
                SAMPLE
            } else {
                ""
            };
            pb.setString_forType(&NSString::from_str(value), &NSString::from_str(&data_type));
        }
        let got = serve(vec![spawn_reader(&name, 0, "text")?])?;
        row(
            "owner fills in the promise with setString",
            &format!(
                "{}; change count {count} to {}",
                owner.calls_since(zero),
                pb.changeCount()
            ),
            &got,
        );

        // For this Mac only.
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        let count = declare_on_this_mac(&pb, &owner);
        let zero = now_ms();
        let mut got = serve(vec![spawn_reader(&name, 0, "types")?])?;
        got.extend(serve(vec![spawn_reader(&name, 0, "text")?])?);
        row(
            "prepareForNewContents(currentHostOnly) then addTypes:owner:",
            &format!("{} (change count {count})", owner.calls_since(zero)),
            &got,
        );
        let (name, pb) = board();
        owner.reset(Duration::ZERO);
        let count = declare(&pb, &owner);
        let zero = now_ms();
        let mut got = serve(vec![spawn_reader(&name, 0, "types")?])?;
        got.extend(serve(vec![spawn_reader(&name, 0, "text")?])?);
        row(
            "control: declareTypes:owner:",
            &format!("{} (change count {count})", owner.calls_since(zero)),
            &got,
        );

        // The owner is gone before anyone reads.
        let (name, _pb) = board();
        serve(vec![spawn_self(&["promise-owner", &name, "exit"])?])?;
        let got = serve(vec![spawn_reader(&name, 200, "text")?])?;
        row("owner declares and quits, then a read", "-", &got);
        let (name, _pb) = board();
        serve(vec![spawn_self(&[
            "promise-owner",
            &name,
            "fill-then-exit",
        ])?])?;
        let got = serve(vec![spawn_reader(&name, 200, "text")?])?;
        row("owner declares, fills in, quits, then a read", "-", &got);

        for name in &used {
            release_board(name);
        }
        say(&format!(
            "pasteboards used: dev.dhvani.probe.{}.0 to .{}",
            std::process::id(),
            used.len() - 1
        ));
        Ok(())
    }

    fn release_board(name: &str) {
        let board = NSPasteboard::pasteboardWithName(&NSString::from_str(name));
        // SAFETY: `releaseGlobally` takes no argument and returns nothing. The bindings
        // leave it out because it is oneway, and we do not use the board afterwards.
        let () = unsafe { msg_send![&board, releaseGlobally] };
    }

    fn promise_owner(mtm: MainThreadMarker, args: &[String]) -> Result<(), Stop> {
        let [name, mode] = args else {
            return Err(Stop::Usage("promise-owner <pasteboard> <mode>".into()));
        };
        let pb = NSPasteboard::pasteboardWithName(&NSString::from_str(name));
        let owner = Owner::new(mtm);
        declare(&pb, &owner);
        if mode == "fill-then-exit" {
            pb.setString_forType(&NSString::from_str(SAMPLE), text_type());
        }
        Ok(())
    }

    /// Lets a test watch when another program, such as testpad, reads a promise.
    fn promise_hold(mtm: MainThreadMarker, args: &[String]) -> Result<(), Stop> {
        let [name, seconds] = args else {
            return Err(Stop::Usage("promise-hold <pasteboard> <seconds>".into()));
        };
        let seconds: f64 = seconds
            .parse()
            .map_err(|_| Stop::Usage(seconds.to_owned()))?;
        let board = NSPasteboard::pasteboardWithName(&NSString::from_str(name));
        let owner = Owner::new(mtm);
        declare(&board, &owner);
        say(&format!("t={:.1} promised", now_ms()));
        let started = Instant::now();
        let mut seen = 0;
        while started.elapsed().as_secs_f64() < seconds {
            pump(Duration::from_millis(10));
            let calls = owner.ivars().calls.borrow();
            for (at, data_type) in calls.iter().skip(seen) {
                say(&format!("t={at:.1} asked for {data_type}"));
            }
            seen = calls.len();
        }
        say(&format!("callbacks: {seen}"));
        release_board(name);
        Ok(())
    }

    fn promise_read(args: &[String]) -> Result<(), Stop> {
        let [name, after, what] = args else {
            return Err(Stop::Usage(
                "promise-read <pasteboard> <after ms> <what>".into(),
            ));
        };
        let after: u64 = after.parse().map_err(|_| Stop::Usage(after.clone()))?;
        std::thread::sleep(Duration::from_millis(after));
        let board = NSPasteboard::pasteboardWithName(&NSString::from_str(name));
        let started = Instant::now();
        let got = match what.as_str() {
            "text" => describe(board.stringForType(text_type())),
            "marker" => describe(board.stringForType(&NSString::from_str(MARKERS[0]))),
            "types" => board.types().map_or_else(
                || "no types".to_owned(),
                |types| {
                    let names: Vec<String> = types.iter().map(|t| short_type(&t)).collect();
                    format!("types {}", names.join(" "))
                },
            ),
            "write" => {
                board.clearContents();
                let done = board.setString_forType(&NSString::from_str("other"), text_type());
                format!("wrote: {done}")
            }
            other => return Err(Stop::Usage(format!("cannot read {other}"))),
        };
        say(&format!(
            "{what}: {got} in {:.0}ms",
            started.elapsed().as_secs_f64() * 1e3
        ));
        Ok(())
    }

    /// Never the text itself.
    fn describe(text: Option<Retained<NSString>>) -> String {
        match text {
            None => "nothing".to_owned(),
            Some(text) if text.to_string() == SAMPLE => "the promised text".to_owned(),
            Some(text) if text.length() == 0 => "empty".to_owned(),
            Some(_) => "something else".to_owned(),
        }
    }

    // ---- the user has to be there for these --------------------------------------------

    /// Reports `flagsChanged` with its key code, and only that a key went down otherwise.
    // SAFETY: only the event tap made in `tap` may call this: `tap` points to the port that
    // lives for as long as the tap's run loop source does.
    unsafe extern "C-unwind" fn on_tap(
        _proxy: CGEventTapProxy,
        kind: CGEventType,
        event: NonNull<CGEvent>,
        tap: *mut c_void,
    ) -> *mut CGEvent {
        // SAFETY: the event pointer is valid for the duration of the callback.
        let seen = unsafe { event.as_ref() };
        if kind == CGEventType::FlagsChanged {
            let code = CGEvent::integer_value_field(Some(seen), CGEventField::KeyboardEventKeycode);
            say(&format!(
                "t={:.1} flagsChanged keycode {code} flags {}",
                now_ms(),
                flag_names(CGEvent::flags(Some(seen)))
            ));
        } else if kind == CGEventType::KeyDown {
            say(&format!("t={:.1} another key went down", now_ms()));
        } else {
            say("the system switched the tap off; switching it on again");
            // SAFETY: `tap` is null or points at the port stored by `tap()`, which stays
            // alive as long as the run loop that calls us.
            if let Some(port) = unsafe { tap.cast::<Option<CFRetained<CFMachPort>>>().as_ref() }
                .and_then(Option::as_ref)
            {
                CGEvent::tap_enable(port, true);
            }
        }
        event.as_ptr()
    }

    fn tap(args: &[String]) -> Result<(), Stop> {
        let seconds = number(args, "--seconds", 20.0)?;
        say(&format!("started: {}", started_how()));
        let allowed = CGPreflightListenEventAccess();
        say(&format!("CGPreflightListenEventAccess: {allowed}"));
        if !allowed && !args.iter().any(|a| a == "--try-anyway") {
            return Err(Stop::Blocked(
                "Input Monitoring is not allowed (--try-anyway may make macOS ask)".into(),
            ));
        }
        let mask = (1u64 << CGEventType::FlagsChanged.0) | (1u64 << CGEventType::KeyDown.0);
        let mut port: Box<Option<CFRetained<CFMachPort>>> = Box::new(None);
        let user_info: *mut Option<CFRetained<CFMachPort>> = &mut *port;
        // SAFETY: the callback has the required signature, and `user_info` points into a box
        // that lives until this function returns, after the run loop has stopped.
        let created = unsafe {
            CGEvent::tap_create(
                CGEventTapLocation::SessionEventTap,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::ListenOnly,
                mask,
                Some(on_tap),
                user_info.cast(),
            )
        };
        let Some(created) = created else {
            return Err(Stop::Blocked("the event tap was refused".into()));
        };
        let Some(source) = CFMachPort::new_run_loop_source(None, Some(&created), 0) else {
            return Err(Stop::Failed("no run loop source for the tap".into()));
        };
        let Some(run_loop) = CFRunLoop::current() else {
            return Err(Stop::Failed("no run loop".into()));
        };
        // SAFETY: the mode constant is an immutable string exported by CoreFoundation.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        *port = Some(created);
        say("tap is on: hold Right Option, then type a letter while holding it");
        let started = Instant::now();
        while started.elapsed().as_secs_f64() < seconds {
            // SAFETY: the mode constant is an immutable string exported by CoreFoundation.
            CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, 0.25, false);
        }
        say("done");
        Ok(())
    }

    /// Makes macOS show its question for one permission. The app has to be on the list
    /// before the user can switch it on there, and only asking puts it on the list.
    fn ask(args: &[String]) -> Result<(), Stop> {
        let what = args.first().map(String::as_str).unwrap_or_default();
        if !args.iter().any(|a| a == "--user-is-here") {
            return Err(Stop::Usage(
                "this opens a macOS question: add --user-is-here".into(),
            ));
        }
        say(&format!("started: {}", started_how()));
        match what {
            "microphone" => ask_microphone()?,
            "paste" => ask_to_paste_into_testpad()?,
            "input-monitoring" => {
                say(&format!(
                    "CGRequestListenEventAccess: {}",
                    CGRequestListenEventAccess()
                ));
            }
            other => {
                return Err(Stop::Usage(format!(
                    "ask microphone|paste|input-monitoring, not {other}"
                )));
            }
        }
        say("waiting 60 s for the answer");
        pump(Duration::from_secs(60));
        for (name, value) in permission_lines() {
            say(&format!("{name}: {value}"));
        }
        say("done");
        Ok(())
    }

    fn ask_microphone() -> Result<(), Stop> {
        // SAFETY: the constant is an immutable string exported by AVFoundation.
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return Err(Stop::Failed("no audio media type".into()));
        };
        let answer = RcBlock::new(|granted: Bool| {
            say(&format!("microphone answered: {}", granted.as_bool()));
        });
        // SAFETY: the media type is valid, and the block may run on any thread: it only
        // prints.
        unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answer) };
        Ok(())
    }

    /// The question names testpad alone, so that the user allows no more than the tests need.
    fn ask_to_paste_into_testpad() -> Result<(), Stop> {
        let (Some(prompt), Some(target)) = (
            ax_constant(c"kAXTrustedCheckOptionPrompt"),
            ax_constant(c"kAXTrustedCheckOptionTargetBundleIdentifier"),
        ) else {
            return Err(Stop::Blocked("this macOS cannot ask about one app".into()));
        };
        let testpad = CFString::from_str(TESTPAD);
        let yes: &CFType = CFBoolean::new(true);
        let name: &CFType = &testpad;
        let options = CFDictionary::from_slices(&[prompt, target], &[yes, name]);
        // SAFETY: both keys are documented for this call, with a boolean and a string.
        let allowed = unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
        say(&format!("already allowed: {allowed}"));
        Ok(())
    }

    fn clipboard_read(args: &[String]) -> Result<(), Stop> {
        if !args.iter().any(|a| a == "--user-is-here") {
            return Err(Stop::Usage(
                "this reads the clipboard and may show a macOS question: add --user-is-here".into(),
            ));
        }
        say(&format!("started: {}", started_how()));
        let general = NSPasteboard::generalPasteboard();
        say(&format!("before: {}", access_behavior(&general)));
        let started = Instant::now();
        let got = general.stringForType(text_type()).is_some();
        say(&format!(
            "read returned text: {got}, after {:.0} ms (a long time means a question was shown)",
            started.elapsed().as_secs_f64() * 1e3
        ));
        say(&format!("after: {}", access_behavior(&general)));
        Ok(())
    }

    fn paste(mtm: MainThreadMarker, args: &[String]) -> Result<(), Stop> {
        let level = match flag_value(args, "--level") {
            None | Some("session") => CGEventTapLocation::SessionEventTap,
            Some("hid") => CGEventTapLocation::HIDEventTap,
            Some(other) => return Err(Stop::Usage(format!("unknown level {other}"))),
        };
        if !args.iter().any(|a| a == "--replace-clipboard") {
            return Err(Stop::Usage(
                "this puts probe text on the clipboard: add --replace-clipboard".into(),
            ));
        }
        say(&format!("started: {}", started_how()));
        for (name, value) in permission_lines() {
            say(&format!("{name}: {value}"));
        }
        safe_to_type().map_err(Stop::Blocked)?;
        let allowed = may_paste_into(TESTPAD).unwrap_or_else(accessibility_trusted);
        if !allowed && !args.iter().any(|a| a == "--send-anyway") {
            return Err(Stop::Blocked(
                "pasting into testpad is not allowed, nothing sent (--send-anyway tries it)".into(),
            ));
        }
        let owner = Owner::new(mtm);
        let general = NSPasteboard::generalPasteboard();
        owner.reset(Duration::ZERO);
        let count = declare_on_this_mac(&general, &owner);
        let zero = now_ms();
        let command = CGEventFlags::MaskCommand;
        let to = To::Stream(level);
        let guard = Held::note(key::COMMAND, level_of(to));
        send(to, key::COMMAND, true, command);
        send(to, key::V, true, command);
        send(to, key::V, false, command);
        pump(Duration::from_millis(100));
        send(to, key::COMMAND, false, CGEventFlags::empty());
        guard.forget();
        pump(Duration::from_secs(3));
        say(&format!(
            "promise callbacks after Command+V: {}",
            owner.calls_since(zero)
        ));
        // A promise dies with its owner, so leave ordinary text behind.
        if general.changeCount() == count {
            general.clearContents();
            general.setString_forType(&NSString::from_str(SAMPLE), text_type());
        }
        say("testpad's --out file is the evidence that the text arrived");
        Ok(())
    }
}
