//! The AppKit window. Every `unsafe` block is small and says which rule it relies on.

use std::cell::{Cell, OnceCell};
use std::ffi::c_int;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSAutoresizingMaskOptions,
    NSBackingStoreType, NSFont, NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString,
    NSScrollView, NSTextDelegate, NSTextInputClient, NSTextView, NSTextViewDelegate,
    NSValidatedUserInterfaceItem, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer,
};

use crate::options::{Options, write_atomically};

/// Set by SIGTERM and SIGINT, read by the timer on the main thread.
static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_number: c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// Turns SIGTERM into a normal quit, so the output file is complete and the exit code is 0.
fn stop_on_signals() {
    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;
    // SAFETY: this matches the C declaration of `signal`; the returned old handler is a
    // pointer, which we take as a number and never use.
    unsafe extern "C" {
        fn signal(number: c_int, handler: extern "C" fn(c_int)) -> usize;
    }
    for number in [SIGINT, SIGTERM] {
        // SAFETY: `signal` is the C library function and `on_signal` only stores to an
        // atomic, which is async-signal-safe.
        unsafe { signal(number, on_signal) };
    }
}

/// How the text box answers Command+V.
struct Behaviour {
    refuse: bool,
    delay: Option<Duration>,
    pasteboard: Option<Retained<NSString>>,
}

define_class!(
    // SAFETY:
    // - AppKit allows subclassing NSTextView and overriding `paste:` to change pasting.
    // - `PadView` does not implement `Drop`.
    #[unsafe(super(
        NSTextView,
        objc2_app_kit::NSText,
        objc2_app_kit::NSView,
        objc2_app_kit::NSResponder,
        NSObject
    ))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniTestpadTextView"]
    #[ivars = Behaviour]
    struct PadView;

    impl PadView {
        // NSTextView enables Paste by looking at the general clipboard. A paste from
        // another board, or a test with an empty clipboard, must not depend on that.
        #[unsafe(method(validateUserInterfaceItem:))]
        fn validate(&self, item: &ProtocolObject<dyn NSValidatedUserInterfaceItem>) -> bool {
            // No early return: the macro turns the value of the whole body into a `Bool`.
            if item.action() == Some(sel!(paste:)) {
                true
            } else {
                // SAFETY: this forwards the message we override to the superclass with the
                // argument it declares.
                unsafe { msg_send![super(self), validateUserInterfaceItem: item] }
            }
        }

        #[unsafe(method(paste:))]
        fn paste(&self, sender: Option<&AnyObject>) {
            let behaviour = self.ivars();
            if behaviour.refuse {
                return;
            }
            // A slow app is busy when the key arrives and reads the clipboard later, inside
            // the same user-started paste. Sleeping here does exactly that. Reading from a
            // timer instead could count as a read the user did not start, and macOS may then
            // ask before the general clipboard is read.
            if let Some(delay) = behaviour.delay {
                std::thread::sleep(delay);
            }
            match &behaviour.pasteboard {
                Some(name) => self.paste_from(name),
                None => {
                    // SAFETY: this forwards the message we override to the superclass with
                    // the argument it declares.
                    let () = unsafe { msg_send![super(self), paste: sender] };
                }
            }
        }
    }
);

impl PadView {
    fn new(mtm: MainThreadMarker, behaviour: Behaviour, frame: NSRect) -> Retained<PadView> {
        let this = PadView::alloc(mtm).set_ivars(behaviour);
        // SAFETY: `initWithFrame:` is NSTextView's designated initializer for this use.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// The `--pasteboard` path. Inserting through the text input client keeps the change
    /// notification that writes the output file.
    fn paste_from(&self, name: &NSString) {
        let board = NSPasteboard::pasteboardWithName(name);
        // SAFETY: the constant is an immutable string exported by AppKit.
        let string_type = unsafe { NSPasteboardTypeString };
        let Some(text) = board.stringForType(string_type) else {
            return;
        };
        let range = self.selectedRange();
        // SAFETY: the object is an NSString, which `insertText:replacementRange:` accepts.
        unsafe { self.insertText_replacementRange(&text, range) };
    }
}

struct State {
    options: Options,
    window: OnceCell<Retained<NSWindow>>,
    view: OnceCell<Retained<PadView>>,
    started: Cell<Option<Instant>>,
    announced: Cell<bool>,
    warned: Cell<bool>,
}

define_class!(
    // SAFETY:
    // - The superclass NSObject does not have any subclassing requirements.
    // - `Controller` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DhvaniTestpadController"]
    #[ivars = State]
    struct Controller;

    // SAFETY: NSObjectProtocol has no safety requirements.
    unsafe impl NSObjectProtocol for Controller {}

    // SAFETY: the method signatures match the protocol.
    unsafe impl NSApplicationDelegate for Controller {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _notification: &NSNotification) {
            self.build();
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn closes_with_window(&self, _app: &NSApplication) -> bool {
            true
        }
    }

    // SAFETY: the method signature matches the protocol.
    unsafe impl NSTextDelegate for Controller {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _notification: &NSNotification) {
            self.write_out();
        }
    }

    // SAFETY: every method of this protocol is optional.
    unsafe impl NSTextViewDelegate for Controller {}

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            self.on_tick();
        }
    }
);

impl Controller {
    fn new(mtm: MainThreadMarker, options: Options) -> Retained<Controller> {
        let this = Controller::alloc(mtm).set_ivars(State {
            options,
            window: OnceCell::new(),
            view: OnceCell::new(),
            started: Cell::new(None),
            announced: Cell::new(false),
            warned: Cell::new(false),
        });
        // SAFETY: NSObject's `init` takes no arguments and returns the object.
        unsafe { msg_send![super(this), init] }
    }

    fn build(&self) {
        let mtm = self.mtm();
        let state = self.ivars();
        let app = NSApplication::sharedApplication(mtm);
        app.setMainMenu(Some(&main_menu(mtm)));

        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(520.0, 260.0));
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable;
        // SAFETY: the initializer is called once on a fresh allocation, on the main thread.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // SAFETY: we keep the only owning reference, so AppKit must not release it on close.
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str("testpad"));
        window.setRestorable(false);

        let behaviour = Behaviour {
            refuse: state.options.refuse_paste,
            delay: state.options.slow_paste,
            pasteboard: state.options.pasteboard.as_deref().map(NSString::from_str),
        };
        let view = PadView::new(mtm, behaviour, frame);
        make_plain(&view);
        view.setDelegate(Some(ProtocolObject::from_ref(self)));

        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setHasVerticalScroller(true);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        view.setVerticallyResizable(true);
        scroll.setDocumentView(Some(&view));
        window.setContentView(Some(&scroll));
        window.makeFirstResponder(Some(&view));
        window.center();
        if state.options.background {
            window.orderBack(None);
            // With no key window, the menu would not find the text box by itself.
            if let Some(paste) = paste_item(&app) {
                // SAFETY: the view lives as long as the menu, which the app owns.
                unsafe { paste.setTarget(Some(&view)) };
            }
        } else {
            window.makeKeyAndOrderFront(None);
            activate(&app);
        }

        // `build` runs once, so these cells are empty.
        let _ = state.window.set(window);
        let _ = state.view.set(view);
        state.started.set(Some(Instant::now()));
        // SAFETY: `tick:` exists on `self` with the signature a timer calls, and the timer
        // keeps `self` alive for as long as it fires.
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                0.02,
                self,
                sel!(tick:),
                None,
                true,
            )
        };
    }

    fn on_tick(&self) {
        let state = self.ivars();
        let elapsed = state.started.get().map_or(Duration::ZERO, |t| t.elapsed());
        let expired = state
            .options
            .quit_after
            .is_some_and(|limit| elapsed >= limit);
        if STOP.load(Ordering::SeqCst) || expired {
            self.write_out();
            NSApplication::sharedApplication(self.mtm()).terminate(None);
            return;
        }
        if state.announced.get() {
            return;
        }
        if state.options.background || self.is_in_front() {
            state.announced.set(true);
            let place = if state.options.background {
                " background"
            } else {
                ""
            };
            println!("ready pid={}{place}", std::process::id());
            // A test waits for this line, and standard output is buffered when redirected.
            let _ = std::io::stdout().flush();
        } else if elapsed >= Duration::from_secs(5) && !state.warned.replace(true) {
            eprintln!("testpad: not in front after 5 s, still waiting");
        }
    }

    /// True when a key press would reach the text box.
    fn is_in_front(&self) -> bool {
        let app = NSApplication::sharedApplication(self.mtm());
        let Some(window) = self.ivars().window.get() else {
            return false;
        };
        let frontmost = NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .is_some_and(|front| {
                u32::try_from(front.processIdentifier()) == Ok(std::process::id())
            });
        app.isActive() && window.isKeyWindow() && frontmost
    }

    fn write_out(&self) {
        let state = self.ivars();
        let (Some(path), Some(view)) = (&state.options.out, state.view.get()) else {
            return;
        };
        let text = view.string().to_string();
        if let Err(error) = write_atomically(path, &text) {
            eprintln!("testpad: cannot write {}: {error}", path.display());
        }
    }
}

/// Every automatic edit would change what a test reads back.
fn make_plain(view: &NSTextView) {
    view.setRichText(false);
    view.setSmartInsertDeleteEnabled(false);
    view.setAutomaticQuoteSubstitutionEnabled(false);
    view.setAutomaticDashSubstitutionEnabled(false);
    view.setAutomaticTextReplacementEnabled(false);
    view.setAutomaticSpellingCorrectionEnabled(false);
    view.setAutomaticLinkDetectionEnabled(false);
    view.setAutomaticDataDetectionEnabled(false);
    view.setContinuousSpellCheckingEnabled(false);
    view.setGrammarCheckingEnabled(false);
    view.setFont(NSFont::userFixedPitchFontOfSize(14.0).as_deref());
}

/// Command+V, C, X, A and Q work only when a menu item has that key.
fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let main = NSMenu::new(mtm);
    let app_menu = NSMenu::new(mtm);
    add_item(&app_menu, "Quit testpad", sel!(terminate:), "q");
    add_submenu(mtm, &main, &app_menu);
    let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Edit"));
    add_item(&edit, "Cut", sel!(cut:), "x");
    add_item(&edit, "Copy", sel!(copy:), "c");
    add_item(&edit, "Paste", sel!(paste:), "v");
    add_item(&edit, "Select All", sel!(selectAll:), "a");
    add_submenu(mtm, &main, &edit);
    main
}

/// The Paste item of the menu that `main_menu` made.
fn paste_item(app: &NSApplication) -> Option<Retained<NSMenuItem>> {
    app.mainMenu()?
        .itemAtIndex(1)?
        .submenu()?
        .itemWithTitle(&NSString::from_str("Paste"))
}

fn add_submenu(mtm: MainThreadMarker, main: &NSMenu, submenu: &NSMenu) {
    let item = NSMenuItem::new(mtm);
    item.setSubmenu(Some(submenu));
    main.addItem(&item);
}

/// The item has no target, so AppKit sends its action to whatever has the focus.
fn add_item(menu: &NSMenu, title: &str, action: Sel, key: &str) {
    // SAFETY: the action takes one object argument, which is what a menu item sends.
    unsafe {
        menu.addItemWithTitle_action_keyEquivalent(
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
}

fn activate(app: &NSApplication) {
    // `activate` exists from macOS 14. Older systems only know the call it replaced.
    if app.respondsToSelector(sel!(activate)) {
        app.activate();
    } else {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

pub fn run(options: Options) -> Result<()> {
    let mtm = MainThreadMarker::new().context("testpad must start on the main thread")?;
    if let Some(out) = &options.out {
        write_atomically(out, "").with_context(|| format!("cannot write {}", out.display()))?;
    }
    stop_on_signals();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let controller = Controller::new(mtm, options);
    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    app.run();
    Ok(())
}
