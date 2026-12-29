//! Test controls, only in a build made with `--features e2e` (scripts/checks/pipeline/84-app-no-test-controls.sh shows
//! that a normal build has none of this). A test talks to the app over a socket in a folder only it can read:
//! it plays the hotkey and the setup window, chooses the sound of the next recording and reads back what
//! happened. Such a build never opens a real microphone, never asks for a permission, keeps its settings in
//! the test's folder, fetches from a folder and not from the network, uses a pasteboard of its own and pastes
//! into testpad only. The setup window and the settings window are stand-ins that record, so that no test opens a
//! window in front, unless `DHVANI_E2E_REAL_SETUP=1` or `DHVANI_E2E_REAL_SETTINGS=1`. A start counts as one made
//! at login unless `DHVANI_E2E_PLAIN_START=1`.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use anyhow::Context;
use dhvani_asr::Catalog;
use dhvani_asr::store::{Answer, Source};
use dhvani_audio::{
    Backend, Capture, CaptureMic, Format, Microphone, Pace, Rules, Transport, WavClip,
};
use dhvani_core::fakes::{FakeHotkeys, FakePermissions, FakeSetupWindow};
use dhvani_core::settings_view::{Notice, SettingsClick, SettingsState};
use dhvani_core::{
    Access, AppId, Event, EventSender, HotkeyError, Inserter, Lang, Mic, MicChoice, MicError,
    Overlay, OverlayState, Permission, SessionId, SetupDownload, SetupEvent, SetupWindow, Spoken,
};
use dhvani_platform::mac::overlay;
use dhvani_platform::mac::paste::{MacInserter, PasteOptions};
use dhvani_platform::mac::settings::{self, MacSettingsWindow};
use dhvani_platform::mac::setup::{self, MacSetupWindow};
use objc2::MainThreadMarker;

use crate::Setting;
use crate::app::{App, GuideWindow, LoginItem, Msg, Parts};
use crate::menu::Action;
use crate::paths::Paths;
use crate::shared::{FakeSettingsWindow, FakeSystem, Shared};
use crate::tray::Tray;
use crate::workers::Post;

/// The one app a test build pastes into.
const TESTPAD: &str = "dev.dhvani.testpad";
const FOLDER: &str = "DHVANI_E2E_DIR";

pub type Reply = mpsc::Sender<String>;

/// The test's folder instead of the user's, and its files instead of the network.
pub(crate) fn redirect(mut setting: Setting) -> anyhow::Result<Setting> {
    let dir = std::env::var_os(FOLDER)
        .map(PathBuf::from)
        .context("this is a test build: set DHVANI_E2E_DIR")?;
    setting.paths.support = dir.join("support");
    setting.paths.logs = dir.join("logs");
    setting.paths.models = dir.join("models");
    if let Some(file) = std::env::var_os("DHVANI_E2E_CATALOG") {
        let text = fs::read_to_string(file).context("the test's list of files")?;
        setting.catalog = Arc::new(Catalog::parse(&text)?);
    }
    let served = std::env::var_os("DHVANI_E2E_SOURCE").map(PathBuf::from);
    setting.source = Arc::new(FolderSource(served));
    Ok(setting)
}

/// Downloads out of a folder. A file in it named `fail` breaks the connection; one named `rate` holds how many
/// bytes a second arrive.
struct FolderSource(Option<PathBuf>);

impl Source for FolderSource {
    fn get(&self, url: &str, from: u64) -> Result<Answer, String> {
        let folder = self.0.as_ref().ok_or("no network in a test")?;
        if folder.join("fail").exists() {
            return Err("could not connect".into());
        }
        let name = url.rsplit('/').next().unwrap_or(url);
        let mut file =
            File::open(folder.join(name)).map_err(|_| "the server answered 404".to_owned())?;
        file.seek(SeekFrom::Start(from))
            .map_err(|e| e.to_string())?;
        let rate = fs::read_to_string(folder.join("rate"))
            .ok()
            .and_then(|text| text.trim().parse().ok());
        Ok(Answer {
            from,
            body: Box::new(Slow { file, rate }),
        })
    }
}

struct Slow {
    file: File,
    rate: Option<u64>,
}

impl Read for Slow {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let Some(rate) = self.rate.filter(|&rate| rate > 0) else {
            return self.file.read(into);
        };
        let piece = usize::try_from((rate / 20).max(1)).unwrap_or(usize::MAX);
        std::thread::sleep(Duration::from_millis(50));
        let take = into.len().min(piece);
        self.file.read(&mut into[..take])
    }
}

/// The real capture path, fed from WAV files.
struct WavMic {
    events: EventSender,
    inner: Option<CaptureMic>,
    pace: Pace,
}

impl Mic for WavMic {
    fn choose(&mut self, choice: &MicChoice) {
        if let Some(mic) = &mut self.inner {
            mic.choose(choice);
        }
    }

    fn start(&mut self, id: SessionId) {
        match &mut self.inner {
            Some(mic) => mic.start(id),
            None => (self.events)(Event::MicLost(id, MicError::NoDevice, None)),
        }
    }

    fn stop(&mut self, id: SessionId) {
        if let Some(mic) = &mut self.inner {
            mic.stop(id);
        }
    }

    fn cancel(&mut self, id: SessionId) {
        if let Some(mic) = &mut self.inner {
            mic.cancel(id);
        }
    }
}

/// A microphone that is pulled out: it plays a file at the pace of sound and, after a while, reports that it is
/// gone, as a headset does. The real recorder keeps what it had caught.
struct Unplugged {
    clip: Arc<WavClip>,
    after: Duration,
}

struct Pulled {
    clip: Arc<WavClip>,
    after: Duration,
    opened: Instant,
    /// Samples handed over.
    at: usize,
}

impl Backend for Unplugged {
    fn resolve(&mut self, _: &MicChoice, _: Instant) -> Result<String, MicError> {
        Ok("unplugged".into())
    }

    fn open(&mut self, _: &str, now: Instant) -> Result<Box<dyn Capture>, MicError> {
        Ok(Box::new(Pulled {
            clip: self.clip.clone(),
            after: self.after,
            opened: now,
            at: 0,
        }))
    }
}

impl Capture for Pulled {
    fn format(&mut self) -> Option<Format> {
        Some(self.clip.format)
    }

    fn read(&mut self, now: Instant, into: &mut Vec<f32>) -> bool {
        let played = now.saturating_duration_since(self.opened).min(self.after);
        let channels = usize::from(self.clip.format.channels.max(1));
        let frames = (played.as_secs_f64() * f64::from(self.clip.format.rate)) as usize;
        let due = (frames * channels).min(self.clip.samples.len());
        if due > self.at {
            into.extend_from_slice(&self.clip.samples[self.at..due]);
            self.at = due;
        }
        false
    }

    fn trouble(&mut self) -> Option<MicError> {
        (self.opened.elapsed() >= self.after).then_some(MicError::Disconnected)
    }

    fn rules(&self) -> Rules {
        Rules {
            tail: Duration::from_millis(100),
            start_timeout: Some(Duration::from_secs(5)),
            stall_timeout: None,
            wait_for_sound: None,
            zeros_mean_denied: false,
        }
    }
}

/// The Mac's own paste, held to testpad and to a pasteboard of the test's.
struct GuardedInserter {
    mtm: MainThreadMarker,
    events: EventSender,
    board: String,
    process: Option<i32>,
    allowed: Option<bool>,
    restore: bool,
    inner: MacInserter,
}

impl GuardedInserter {
    fn make(
        mtm: MainThreadMarker,
        events: &EventSender,
        board: &str,
        process: Option<i32>,
        allowed: Option<bool>,
    ) -> MacInserter {
        MacInserter::with(
            mtm,
            events.clone(),
            PasteOptions {
                pasteboard: Some(board.to_owned()),
                process,
                only_into: Some(AppId(TESTPAD.into())),
                assume_allowed: allowed,
            },
        )
    }

    fn remake(&mut self) {
        self.inner.finish();
        self.inner = GuardedInserter::make(
            self.mtm,
            &self.events,
            &self.board,
            self.process,
            self.allowed,
        );
        self.inner.restore_clipboard(self.restore);
    }
}

impl Inserter for GuardedInserter {
    fn insert(&mut self, id: SessionId, text: &Spoken) {
        self.inner.insert(id, text);
    }

    fn copy(&mut self, text: &Spoken) {
        self.inner.copy(text);
    }

    fn restore_clipboard(&mut self, on: bool) {
        self.restore = on;
        self.inner.restore_clipboard(on);
    }

    fn finish(&mut self) {
        self.inner.finish();
    }
}

/// The real pill, and a list of what it was asked to show.
struct RecordingOverlay {
    inner: Box<dyn Overlay>,
    shown: Vec<OverlayState>,
}

impl Overlay for RecordingOverlay {
    fn show(&mut self, state: OverlayState) {
        self.shown.push(state.clone());
        self.inner.show(state);
    }
}

/// The setup window a test has: the stand-in, or the real one.
enum SetupWindows {
    Fake(Shared<FakeSetupWindow>),
    Real(Shared<MacSetupWindow>),
}

/// The settings window a test has: the stand-in, or the real one.
enum SettingsWindows {
    Fake(Shared<FakeSettingsWindow>),
    Real(Shared<MacSettingsWindow>),
}

pub(crate) struct Controls {
    mtm: MainThreadMarker,
    post: Post,
    events: EventSender,
    mic: Shared<WavMic>,
    hotkeys: Shared<FakeHotkeys>,
    inserter: Shared<GuardedInserter>,
    overlay: Shared<RecordingOverlay>,
    window: SetupWindows,
    permissions: Shared<FakePermissions>,
    system: Shared<FakeSystem>,
    settings: SettingsWindows,
}

/// Swaps the parts a test must not use for ones it can steer, and opens the socket.
pub(crate) fn take_over(
    parts: Parts,
    paths: &Paths,
    events: EventSender,
    post: Post,
) -> anyhow::Result<(Parts, Controls)> {
    let mtm = MainThreadMarker::new().context("not on the main thread")?;
    let dir = paths.support.parent().context("the test folder")?;
    listen(dir, post.clone())?;

    let board = std::env::var("DHVANI_E2E_BOARD")
        .unwrap_or_else(|_| format!("dev.dhvani.test.e2e.{}", std::process::id()));
    let process = std::env::var("DHVANI_E2E_TARGET")
        .ok()
        .and_then(|pid| pid.parse().ok());
    let inserter = Shared::new(GuardedInserter {
        mtm,
        events: events.clone(),
        inner: GuardedInserter::make(mtm, &events, &board, process, None),
        board,
        process,
        allowed: None,
        restore: true,
    });
    let mut report = FakePermissions::new();
    report.report.microphone = Access::Allowed;
    report.report.paste = Access::Allowed;
    report.report.read_clipboard = Access::Allowed;
    // What the test wants the system to have said before the app looks for the first time.
    for pair in std::env::var("DHVANI_E2E_PERM")
        .unwrap_or_default()
        .split_whitespace()
    {
        let (what, answer) = pair
            .split_once('=')
            .context("DHVANI_E2E_PERM wants what=answer")?;
        let answer = access(answer).map_err(anyhow::Error::msg)?;
        set(
            &mut report,
            permission(what).map_err(anyhow::Error::msg)?,
            answer,
        );
    }
    let permissions = Shared::new(report);
    let switch = |name: &str| std::env::var_os(name).is_some_and(|value| value == "1");
    let seconds = std::env::var("DHVANI_E2E_SINCE_LOGIN")
        .ok()
        .and_then(|value| value.parse().ok());
    let system = Shared::new(FakeSystem {
        front: Some(AppId(TESTPAD.into())),
        at_login: Some(!switch("DHVANI_E2E_PLAIN_START")),
        since_login: seconds.map(Duration::from_secs),
        login: if switch("DHVANI_E2E_LOGIN_ON") {
            LoginItem::On
        } else {
            LoginItem::Off
        },
        ..FakeSystem::default()
    });
    // The fake system lists nothing when asked, so the one microphone of the test build, the WAV file, is named
    // at the start.
    post(Msg::Microphones(vec![Microphone {
        id: "wav".into(),
        name: "Test Microphone".into(),
        transport: Transport::BuiltIn,
        is_default: true,
    }]));
    let settings = if switch("DHVANI_E2E_REAL_SETTINGS") {
        let post = post.clone();
        SettingsWindows::Real(Shared::new(MacSettingsWindow::new(mtm, move |click| {
            post(Msg::Settings(click));
        })))
    } else {
        SettingsWindows::Fake(Shared::new(FakeSettingsWindow::default()))
    };
    let mic = Shared::new(WavMic {
        events: events.clone(),
        inner: None,
        pace: Pace::RealTime,
    });
    let hotkeys = Shared::new(FakeHotkeys::new(events.clone()));
    let overlay = Shared::new(RecordingOverlay {
        inner: parts.overlay,
        shown: Vec::new(),
    });
    let window = if switch("DHVANI_E2E_REAL_SETUP") {
        SetupWindows::Real(Shared::new(MacSetupWindow::new(mtm, events.clone())))
    } else {
        SetupWindows::Fake(Shared::new(FakeSetupWindow::new()))
    };
    let controls = Controls {
        mtm,
        post,
        events,
        mic: mic.clone(),
        hotkeys: hotkeys.clone(),
        inserter: inserter.clone(),
        overlay: overlay.clone(),
        window,
        permissions: permissions.clone(),
        system: system.clone(),
        settings,
    };
    let settings: Box<dyn dhvani_core::settings_view::SettingsWindow> = match &controls.settings {
        SettingsWindows::Fake(window) => Box::new(window.clone()),
        SettingsWindows::Real(window) => Box::new(window.clone()),
    };
    let window: Box<dyn GuideWindow> = match &controls.window {
        SetupWindows::Fake(window) => Box::new(window.clone()),
        SetupWindows::Real(window) => Box::new(window.clone()),
    };
    let parts = Parts {
        settings,
        window,
        mic: Box::new(mic),
        hotkeys: Box::new(hotkeys),
        inserter: Box::new(inserter),
        overlay: Box::new(overlay),
        permissions: Box::new(permissions),
        speech: parts.speech,
        store: parts.store,
        system: Box::new(system),
    };
    Ok((parts, controls))
}

/// One line in, a few lines out, per connection. The folder is closed to everybody else.
fn listen(dir: &Path, post: Post) -> anyhow::Result<()> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let path = dir.join("s.sock");
    if path.exists() {
        fs::remove_file(&path)?;
    }
    let listener =
        UnixListener::bind(&path).context("the test socket (is the folder's name too long?)")?;
    std::thread::Builder::new()
        .name("dhvani-test".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if let Err(error) = serve(&stream, &post) {
                    tracing::warn!("a test command failed: {error}");
                }
            }
        })?;
    Ok(())
}

fn serve(mut stream: &UnixStream, post: &Post) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut line = String::new();
    BufReader::new(stream.take(4096)).read_line(&mut line)?;
    let (reply, answer) = mpsc::channel();
    post(Msg::Control(line.trim_end_matches('\n').to_owned(), reply));
    let answer = answer
        .recv_timeout(Duration::from_secs(30))
        .unwrap_or_else(|_| "error: no answer\n".into());
    stream.write_all(answer.as_bytes())
}

fn lang(code: &str) -> Result<Lang, String> {
    Lang::new(code).ok_or_else(|| format!("not a language: {code}"))
}

fn on_off(word: &str) -> Result<bool, String> {
    match word {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("on or off, not {word}")),
    }
}

fn set(fake: &mut FakePermissions, what: Permission, answer: Access) {
    match what {
        Permission::Microphone => fake.report.microphone = answer,
        Permission::Paste => fake.report.paste = answer,
        Permission::ReadClipboard => fake.report.read_clipboard = answer,
    }
}

fn permission(word: &str) -> Result<Permission, String> {
    match word {
        "microphone" => Ok(Permission::Microphone),
        "paste" => Ok(Permission::Paste),
        "clipboard" => Ok(Permission::ReadClipboard),
        _ => Err(format!("not a permission: {word}")),
    }
}

fn access(word: &str) -> Result<Access, String> {
    match word {
        "allowed" => Ok(Access::Allowed),
        "notasked" => Ok(Access::NotAsked),
        "denied" => Ok(Access::Denied),
        _ => Err(format!("not an answer: {word}")),
    }
}

fn settings_click(words: &[&str]) -> Result<SettingsClick, String> {
    Ok(match words {
        ["key", keys] => {
            SettingsClick::Key(keys.parse().map_err(|_| format!("not a key: {keys}"))?)
        }
        ["mic", "auto"] => SettingsClick::Microphone(MicChoice::Auto),
        ["mic", id] => SettingsClick::Microphone(MicChoice::Device((*id).to_owned())),
        ["language", code, on] => SettingsClick::Language(lang(code)?, on_off(on)?),
        ["add"] => SettingsClick::AddLanguage,
        ["listen", "auto"] => SettingsClick::Listen(None),
        ["listen", code] => SettingsClick::Listen(Some(lang(code)?)),
        ["pause", on] => SettingsClick::FollowPause(on_off(on)?),
        ["put-back", on] => SettingsClick::PutBack(on_off(on)?),
        ["fillers", on] => SettingsClick::LeaveOutFillers(on_off(on)?),
        ["dictionary"] => SettingsClick::EditDictionary,
        ["login", on] => SettingsClick::OpenAtLogin(on_off(on)?),
        ["whats-new"] => SettingsClick::WhatsNew,
        ["licences"] => SettingsClick::Licences,
        ["file"] => SettingsClick::SettingsFile,
        ["quit"] => SettingsClick::Quit,
        ["show-me-how", what] => SettingsClick::ShowMeHow {
            what: permission(what)?,
            adding: false,
        },
        ["add-apps"] => SettingsClick::ShowMeHow {
            what: Permission::Paste,
            adding: true,
        },
        ["open-settings", what] => SettingsClick::OpenSettings(permission(what)?),
        ["download"] => SettingsClick::Download,
        ["retry"] => SettingsClick::RetryDownload,
        ["update"] => SettingsClick::Update,
        ["front"] => SettingsClick::Front,
        ["closed"] => SettingsClick::Closed,
        _ => return Err("not a settings click".into()),
    })
}

/// The settings window as it is shown, a line to a thing, without a word that was said.
fn settings_text(open: bool, front: bool, state: &SettingsState) -> String {
    let tick = |on: bool| if on { "on" } else { "off" };
    let or_dash = |words: &Option<String>| words.clone().unwrap_or_else(|| "-".into());
    let notice = |kind: &str, n: &Notice| {
        let button = n.button.as_ref().map_or("-", |b| b.0.as_str());
        let bar = n
            .bar
            .map_or_else(String::new, |(done, total)| format!(" {done}/{total}"));
        format!("{kind}={}: {} [{button}]{bar}", n.title, n.body)
    };
    let languages: Vec<String> = state
        .languages
        .iter()
        .map(|l| {
            let ticked = if l.on { "ticked" } else { "-" };
            let ready = if l.ready { "ready" } else { "-" };
            format!("{}:{ticked}:{ready}", l.lang)
        })
        .collect();
    let mut lines = vec![
        format!("open={open}"),
        format!("front={front}"),
        format!("heading={}", state.heading),
        format!("sentence={}", or_dash(&state.sentence)),
        format!("needs={}", state.needs),
    ];
    lines.extend(state.cards.iter().map(|card| notice("card", card)));
    lines.extend(state.rows.iter().map(|row| notice("row", row)));
    let chars = state
        .try_box
        .as_ref()
        .and_then(|b| b.words.as_ref())
        .map_or(0, Spoken::char_count);
    let key_note = state.key_note.as_ref().map(|n| n.body.clone());
    let put_back = state.restore_clipboard && state.read_clipboard == Access::Allowed;
    lines.extend([
        format!("try_box={}", state.try_box.is_some()),
        format!("try_chars={chars}"),
        format!("note={}", or_dash(&state.note)),
        format!("key={}", state.key.shown),
        format!("key_note={}", or_dash(&key_note)),
        format!("microphone={}", state.microphone.shown),
        format!("languages={}", languages.join(" ")),
        format!("listen={}", state.listen.shown),
        format!("follow_pause={}", tick(state.follow_pause)),
        format!("put_back={}", tick(put_back)),
        format!("remove_fillers={}", tick(state.remove_fillers)),
        format!("dictionary={}", state.dictionary),
        format!("ignored={}", or_dash(&state.ignored_words)),
        format!("login={}", state.login.map_or("-", tick)),
        format!("login_note={}", or_dash(&state.login_note)),
        format!("version={}", state.version),
        format!("whats_new={}", state.whats_new),
        format!("licences={}", state.licences),
    ]);
    lines.join("\n")
}

fn setup_event(words: &[&str]) -> Result<SetupEvent, String> {
    Ok(match words {
        ["tick", code, on] => SetupEvent::Tick(lang(code)?, on_off(on)?),
        ["more"] => SetupEvent::MoreLanguages,
        ["download"] => SetupEvent::Download,
        ["cancel"] => SetupEvent::CancelDownload,
        ["retry"] => SetupEvent::RetryDownload,
        ["start-now"] => SetupEvent::StartNow,
        ["continue"] => SetupEvent::Continue,
        ["use-hotkey", keys] => {
            SetupEvent::UseHotkey(keys.parse().map_err(|_| format!("not a key: {keys}"))?)
        }
        ["open-settings", what] => SetupEvent::OpenSettings(permission(what)?),
        ["put-back", on] => SetupEvent::PutBackClipboard(on_off(on)?),
        ["skip"] => SetupEvent::SkipPasting,
        ["done"] => SetupEvent::Done,
        ["closed"] => SetupEvent::Closed,
        ["look"] => SetupEvent::Look,
        ["later"] => SetupEvent::Later,
        ["open-at-login", on] => SetupEvent::OpenAtLogin(on_off(on)?),
        _ => return Err("not a setup event".into()),
    })
}

impl Controls {
    pub(crate) fn handle(
        &mut self,
        line: &str,
        reply: Reply,
        app: &mut App,
        tray: Option<&Tray>,
        now: Instant,
    ) {
        let answer = match self.run(line, app, tray, now) {
            Ok(text) if text.is_empty() => "ok\n".to_owned(),
            Ok(text) => format!("{}\nok\n", text.trim_end_matches('\n')),
            Err(error) => format!("error: {error}\n"),
        };
        // The test may have gone.
        let _ = reply.send(answer);
    }

    fn run(
        &mut self,
        line: &str,
        app: &mut App,
        tray: Option<&Tray>,
        now: Instant,
    ) -> Result<String, String> {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let words: Vec<&str> = rest.split_whitespace().collect();
        match (name, words.as_slice()) {
            ("down", []) => self.hotkeys.0.borrow_mut().press(),
            ("up", []) => self.hotkeys.0.borrow_mut().release(),
            ("lose-release", []) => self.hotkeys.0.borrow_mut().lose_release(),
            ("esc", []) => self.hotkeys.0.borrow().esc(),
            // Another key went down, `seconds` before now; without it, surely after the press.
            ("typed", words) if words.len() <= 1 => {
                let since = words
                    .first()
                    .map(|word| {
                        word.parse()
                            .ok()
                            .and_then(|s| Duration::try_from_secs_f64(s).ok())
                    })
                    .map(|before| before.ok_or("not a number of seconds"))
                    .transpose()?;
                let since = since.map(|before| now.checked_sub(before).unwrap_or(now));
                self.hotkeys.0.borrow().typed(since);
            }
            ("wav", _) if !rest.is_empty() => {
                let files: Vec<PathBuf> = rest.split('\t').map(PathBuf::from).collect();
                let mut mic = self.mic.0.borrow_mut();
                let capture = CaptureMic::wav(self.events.clone(), &files, mic.pace)
                    .map_err(|error| error.to_string())?;
                mic.inner = Some(capture);
            }
            ("no-mic", []) => self.mic.0.borrow_mut().inner = None,
            ("unplug", _) => {
                let (file, ms) = rest
                    .split_once('\t')
                    .ok_or("a file, a tab and milliseconds")?;
                let clip = WavClip::read(Path::new(file)).map_err(|error| error.to_string())?;
                let after = ms.parse().map_err(|_| "not a number of milliseconds")?;
                self.mic.0.borrow_mut().inner = Some(CaptureMic::with_backend(
                    self.events.clone(),
                    Unplugged {
                        clip: Arc::new(clip),
                        after: Duration::from_millis(after),
                    },
                ));
            }
            ("pace", [pace]) => {
                self.mic.0.borrow_mut().pace = match *pace {
                    "fast" => Pace::Fast,
                    "real" => Pace::RealTime,
                    other => return Err(format!("not a pace: {other}")),
                };
            }
            ("target", [pid]) => {
                let mut inserter = self.inserter.0.borrow_mut();
                inserter.process = Some(pid.parse().map_err(|_| "not a process id")?);
                inserter.remake();
            }
            ("paste-allowed", [word]) => {
                let mut inserter = self.inserter.0.borrow_mut();
                inserter.allowed = match *word {
                    "real" => None,
                    word => Some(on_off(word)?),
                };
                inserter.remake();
            }
            ("perm", [what, answer]) => {
                let answer = access(answer)?;
                set(
                    &mut self.permissions.0.borrow_mut(),
                    permission(what)?,
                    answer,
                );
            }
            ("asked", []) => {
                let fake = self.permissions.0.borrow();
                let asked: Vec<String> = fake
                    .asked
                    .iter()
                    .map(|(what, target)| {
                        let app = target.as_ref().map_or("-", |a| a.0.as_str());
                        format!("ask {what:?} {app}")
                    })
                    .collect();
                let opened: Vec<String> = fake
                    .opened
                    .borrow()
                    .iter()
                    .map(|what| format!("open {what:?}"))
                    .collect();
                return Ok([asked, opened].concat().join("\n"));
            }
            // Names, with tabs between them: the apps the fake system says may be typed into.
            ("allowed-apps", _) => {
                self.system.0.borrow_mut().allowed = rest
                    .split('\t')
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            ("hotkey", [word]) => {
                self.hotkeys.0.borrow_mut().refuse = match *word {
                    "taken" => Some(HotkeyError::Taken(app.settings().hotkey)),
                    "free" => None,
                    other => return Err(format!("taken or free, not {other}")),
                };
            }
            ("mics", _) => {
                let found = rest
                    .split('\t')
                    .filter(|name| !name.is_empty())
                    .enumerate()
                    .map(|(n, name)| Microphone {
                        id: format!("test-{n}"),
                        name: name.to_owned(),
                        transport: Transport::Other,
                        is_default: n == 0,
                    })
                    .collect();
                (self.post)(Msg::Microphones(found));
            }
            ("look", []) => app.handle(Msg::Look, now),
            ("front", [word]) => {
                let SetupWindows::Fake(window) = &self.window else {
                    return Err("the real window says for itself".into());
                };
                let front = on_off(word)?;
                window.0.borrow_mut().front = front;
                // The real window says so when it comes to the front.
                if front {
                    app.handle(Msg::Look, now);
                }
            }
            ("settings", ["state"]) => {
                let (open, front, state) = app.settings_for_check();
                return Ok(settings_text(open, front, &state));
            }
            ("settings", ["front", word]) => {
                let SettingsWindows::Fake(window) = &self.settings else {
                    return Err("the real window says for itself".into());
                };
                let front = on_off(word)?;
                window.0.borrow_mut().front = front;
                // The real window says so when it comes to the front.
                if front {
                    app.handle(Msg::Settings(SettingsClick::Front), now);
                }
            }
            ("settings", ["order-back"]) => {
                let SettingsWindows::Real(window) = &self.settings else {
                    return Err("the stand-in has no place on the screen".into());
                };
                window.0.borrow().order_back();
            }
            // Command and a key, through the main menu, inside this app.
            ("settings", ["press", key]) => {
                return Ok(settings::press_in_main_menu(self.mtm, key).to_string());
            }
            ("settings", words) => {
                let click = settings_click(words)?;
                app.handle(Msg::Settings(click), now);
            }
            ("render", ["settings", path]) => {
                let (_, _, state) = app.settings_for_check();
                let picture = settings::render_png(self.mtm, &state, Path::new(path))?;
                return Ok(format!("{picture:?}"));
            }
            ("choose", _) => {
                let action = Action::from_id(rest).ok_or("not a menu line")?;
                app.handle(Msg::Menu(action), now);
            }
            ("menu", []) => {
                return tray
                    .map(Tray::read_back)
                    .ok_or_else(|| "no menu-bar icon".into());
            }
            ("setup", ["state"]) => return Ok(self.setup_text(app)),
            ("setup", words) => {
                let event = setup_event(words)?;
                app.handle(Msg::Event(Event::Setup(event)), now);
            }
            ("render", ["setup", path]) => {
                let (state, way) = (app.setup_state(), app.in_the_way());
                let picture = setup::render_png(self.mtm, &state, &way, Path::new(path))?;
                return Ok(format!("{picture:?}"));
            }
            ("render", ["pill", path]) => {
                let picture = overlay::render_png(self.mtm, &app.pill, Path::new(path))?;
                return Ok(format!("{picture:?}"));
            }
            ("state", []) => return Ok(self.state_text(app)),
            ("pid", []) => return Ok(std::process::id().to_string()),
            ("icon", []) => return tray.and_then(Tray::place).ok_or_else(|| "no icon".into()),
            ("pills", []) => {
                let shown = &self.overlay.0.borrow().shown;
                let lines: Vec<String> = shown.iter().map(|pill| format!("{pill:?}")).collect();
                return Ok(lines.join("\n"));
            }
            ("opened", []) => {
                let system = self.system.0.borrow();
                let files: Vec<String> = system
                    .opened
                    .iter()
                    .filter_map(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .collect();
                return Ok(files.join("\n"));
            }
            ("login", []) => return Ok(format!("{:?}", self.system.0.borrow().login_set)),
            ("timings", []) => return Ok(app.records.rows().join("\n")),
            ("quit", []) => app.handle(Msg::Menu(Action::Quit), now),
            _ => return Err(format!("unknown command: {name}")),
        }
        Ok(String::new())
    }

    fn state_text(&self, app: &App) -> String {
        let last = app.records.last();
        let settings = app.settings();
        let loaded: Vec<&str> = settings
            .languages
            .iter()
            .filter(|&&l| app.packs.is_ready(l))
            .map(|l| l.code())
            .collect();
        let codes: Vec<&str> = settings.languages.iter().map(|l| l.code()).collect();
        format!(
            "recording={}\npill={:?}\nstatus={}\nicon={:?}\nrecords={}\nfinished={}\noutcome={}\nchars={}\n\
             languages={}\nloaded={}\nforced={}\nhotkey={}\nwake={}\n",
            app.recording
                .map_or_else(|| "-".into(), |id| id.to_string()),
            app.pill,
            app.status().0,
            app.icon(),
            app.records.len(),
            app.records.finished(),
            last.and_then(|d| d.outcome).unwrap_or("-"),
            last.map_or(0, |d| d.chars),
            codes.join(","),
            loaded.join(","),
            settings
                .forced
                .map_or_else(|| "-".into(), |l| l.to_string()),
            settings.hotkey,
            app.wake_at().is_some(),
        )
    }

    /// The setup window as it would be shown, without a word that was said.
    fn setup_text(&self, app: &App) -> String {
        let (state, front) = match &self.window {
            SetupWindows::Fake(window) => {
                let window = window.0.borrow();
                (window.state.clone(), window.front)
            }
            SetupWindows::Real(window) => (
                app.setup_is_open().then(|| app.setup_state()),
                window.is_front(),
            ),
        };
        let Some(state) = state else {
            return "open=false".into();
        };
        let languages: Vec<String> = state
            .languages
            .iter()
            .map(|l| {
                let tick = if l.ticked { "ticked" } else { "-" };
                let ready = if l.ready { "ready" } else { "-" };
                format!("{}:{tick}:{ready}", l.lang)
            })
            .collect();
        let download = match &state.download {
            SetupDownload::NotStarted => "not-started".to_owned(),
            SetupDownload::Running {
                done,
                total,
                ready,
                next,
            } => format!("running {done}/{total} ready={ready:?} next={next:?}"),
            SetupDownload::Stopped { done, total, error } => {
                format!("stopped {done}/{total} {error}")
            }
            SetupDownload::Finished => "finished".to_owned(),
        };
        let steps: Vec<String> = state.steps.iter().map(|step| format!("{step:?}")).collect();
        let login = match state.login {
            Some(true) => "on",
            Some(false) => "off",
            None => "-",
        };
        format!(
            "open=true\nfront={front}\nstep={:?}\nlanguages={}\ndownload={download}\nbytes={}\nhotkey={}\nhotkey_error={}\n\
             microphone={:?}\npaste={:?}\nput_back={}\npaste_apps={}\npractice_chars={}\n\
             steps={}\ncard={}\nadding={}\nlisted_apps={}\nmissed_app={}\nkey_felt={}\nlogin={login}\n\
             misplaced={}\n",
            state.step,
            languages.join(" "),
            state.download_bytes,
            state.hotkey,
            state
                .hotkey_error
                .as_ref()
                .map_or_else(|| "-".into(), ToString::to_string),
            state.microphone,
            state.paste,
            state.restore_clipboard,
            state.paste_apps.join(","),
            state.practice.as_ref().map_or(0, Spoken::char_count),
            steps.join(","),
            state.card,
            state.adding,
            state.listed_apps.join(","),
            state.missed_app.as_deref().unwrap_or("-"),
            state.key_felt,
            state.misplaced,
        )
    }
}
