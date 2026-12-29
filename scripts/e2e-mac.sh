#!/bin/bash
# Usage: scripts/e2e-mac.sh <scenario>... | all | list
#
# Drives the real app, built with the e2e feature, through its test socket: a WAV file is the microphone, the
# socket is the hotkey, the setup window and the settings window, and testpad takes the text through a pasteboard of
# the test's own
# (never the clipboard, never another window). The checks in scripts/checks/{app,pipeline}/8*.sh each run one
# scenario. Exit 0 passed, 1 failed, 77 could not run (the reason says what to do). BREAK=1 spoils the input,
# and the scenario must then fail.
#
# Scenarios without testpad:   guard words settings quit setup log controls size
# Scenarios into testpad:      languages quick double-tap esc silence refused user-copies fifty
# Without testpad, slow:       idle memory
# Awkward moments:             offline disk-full second-copy pulled quit-midway
# By hand, not part of "all":  soak (SOAK_RUNS dictations in a row, 500 unless set; about 8 minutes)
# The app's own permission:    own-permission
# The real settings window:    settings-reopen settings-start settings-try settings-memory
# The real setup window:       guide-memory
#
# The app is started from this shell, so it borrows the permission of the program running it to post keys; what
# the app may do with its own permissions is the scenario own-permission.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd -P)
# shellcheck source=checks/lib.sh
. "$HERE/checks/lib.sh"
# shellcheck source=checks/app/lib/mac.sh
. "$DHVANI_CHECKS/app/lib/mac.sh"
# The setup window's scenarios, in a file of their own.
# shellcheck source=e2e-setup.sh
. "$HERE/e2e-setup.sh"

SPEECH=$DHVANI_CACHE/speech
SHARE_THE_SCREEN="languages quick double-tap esc silence refused user-copies fifty own-permission opened-again soak"
SHARE_THE_SCREEN="$SHARE_THE_SCREEN settings-reopen settings-start settings-try settings-memory guide-memory"
ALL="guard words settings quit setup setup-until-done switches log controls size offline disk-full second-copy pulled"
ALL="$ALL quit-midway languages quick double-tap esc silence refused user-copies fifty own-permission opened-again"
ALL="$ALL settings-reopen settings-start settings-try settings-memory guide-memory idle memory"
APP_BIN=""
APP_PID=""
E2E=""

# ---- scenarios with several assertions ----------------------------------------
#
# A prove run spoils every input at once, and the scenario fails only if each spoiled one was caught: one that
# cannot fail would otherwise hide behind another.

CAUGHT=0
PROBLEMS=""
problem() {
  PROBLEMS="${PROBLEMS:+$PROBLEMS; }$*"
  CAUGHT=$((CAUGHT + 1))
}
# verdict <number of inputs BREAK=1 spoils>
verdict() {
  if breaking && [ "$CAUGHT" -lt "$1" ]; then
    printf 'prove: only %s of %s spoiled inputs were caught: %s\n' "$CAUGHT" "$1" "${PROBLEMS:-none}"
    exit 0
  fi
  [ -z "$PROBLEMS" ] || fail "$PROBLEMS"
}

# ---- what a scenario needs --------------------------------------------------

need_clips() {
  local name
  for name in "$@"; do
    need "$SPEECH/$name.wav" "the test speech is missing: run scripts/make-speech.sh"
  done
}

need_models() {
  local file
  for file in $REQUIRED_MODELS; do
    need "$(models_dir)/$file" "the language files are missing in the shared cache"
  done
}

# with_build_lock <command...>: checks run side by side and both kinds of build write the same file, so one
# builds and takes what it built at a time.
with_build_lock() {
  mkdir -p "$DHVANI_ROOT/target"
  exec 9>"$DHVANI_ROOT/target/app-build.lock"
  /usr/bin/perl -e 'use Fcntl ":flock"; open(my $h, ">&=", 9) or die; flock($h, LOCK_EX) or die' ||
    die "no build lock"
  "$@"
  exec 9>&-
}

# release_binary <features or ""> <copy to>: builds the app and copies the program, so that a later build of
# the other kind cannot change what is being tested.
release_binary() { with_build_lock build_and_copy "$@"; }
build_and_copy() {
  local flags=() built
  [ -n "$1" ] && flags=(--features "$1")
  (cd "$DHVANI_ROOT" && cargo build --release -p dhvani-app ${flags[@]+"${flags[@]}"} \
    --message-format=json-render-diagnostics) >"$CHECK_TMP/build.json" 2>"$CHECK_TMP/build.log" ||
    { tail -n 20 "$CHECK_TMP/build.log" >&2; fail "the app does not build"; }
  built=$(jq -r 'select(.reason == "compiler-artifact" and .target.name == "dhvani-app" and .executable != null) | .executable' \
    "$CHECK_TMP/build.json" | tail -n 1)
  [ -x "$built" ] || die "the build did not produce the app"
  cp -c "$built" "$2" 2>/dev/null || cp "$built" "$2"
}

need_app() {
  need_mac
  need_workspace
  make_tmp
  APP_BIN=$CHECK_TMP/dhvani-app
  release_binary e2e "$APP_BIN"
  /usr/bin/grep -q DHVANI_E2E_DIR "$APP_BIN" || die "this is not a test build"
}

# ---- the app ----------------------------------------------------------------

# may_start <program>: a build without the test controls keeps its settings and log in your own folders and pastes
# into whatever is in front, so a script starts one only when you say you are there.
may_start() {
  /usr/bin/grep -q -a -F DHVANI_E2E_DIR "$1" && return 0
  [ "${DHVANI_ATTENDED:-}" = 1 ] && return 0
  die "not starting $1: it is a normal build, which uses your own folders (DHVANI_ATTENDED=1 allows it)"
}

# new_app_folder [--empty]: sets E2E to a folder for one run of the app, with a copy of the language files.
new_app_folder() {
  local file from
  E2E=$CHECK_TMP/e2e
  rm -rf "$E2E"
  mkdir -p "$E2E/home" "$E2E/models"
  [ "${1:-}" = --empty ] && return 0
  need_models
  from=$(models_dir)
  for file in $REQUIRED_MODELS; do
    # A clone that keeps the time, so that the check of the files takes its stamps at their word.
    cp -c -p "$from/$file" "$E2E/models/" 2>/dev/null || cp -p "$from/$file" "$E2E/models/"
    [ -f "$from/$file.sha256" ] && cp -p "$from/$file.sha256" "$E2E/models/"
  done
}

wait_socket() {
  local i
  for i in $(seq 150); do
    [ -S "$E2E/s.sock" ] && return 0
    sleep 0.1
  done
  cat "$E2E/stderr" >&2 2>/dev/null
  fail "the app did not open its test socket"
}

# start_app [NAME=value ...]: in the folder of new_app_folder, as a child of this shell.
# open_bundle <bundle.app> <options of open...>: as `open`, for a test build only.
open_bundle() {
  local bundle=$1
  shift
  may_start "$bundle/Contents/MacOS/Dhvani"
  open "$@" "$bundle"
}
start_app() {
  may_start "$APP_BIN"
  # One left by an earlier run would answer the wait below before this app listens.
  rm -f "$E2E/s.sock"
  env HOME="$E2E/home" DHVANI_E2E_DIR="$E2E" "$@" "$APP_BIN" >"$E2E/stdout" 2>"$E2E/stderr" &
  APP_PID=$!
  STARTED="$STARTED $APP_PID"
  wait_socket
}

# app <command>: sends one command and prints what came back.
app() {
  local out
  out=$(printf '%s\n' "$1" | nc -w 40 -U "$E2E/s.sock") || die "the app did not answer '$1'"
  case $out in
    *"error: "*) die "the app refused '$1': $out" ;;
    *ok) printf '%s' "$out" | sed '$d' ;;
    *) die "the app's answer to '$1' is cut short: $out" ;;
  esac
}

state() { app state | sed -n "s/^$1=//p"; }
setup_state() { app "setup state" | sed -n "s/^$1=//p"; }
settings_state() { app "settings state" | sed -n "s/^$1=//p"; }

# settings_wait <key> <value>: within 5 s. Says no rather than failing, so that the caller can name what broke.
settings_wait() {
  local i
  for i in $(seq 50); do
    [ "$(settings_state "$1")" = "$2" ] && return 0
    sleep 0.1
  done
  return 1
}

# gone <pid>: within 20 s.
gone() {
  local i
  for i in $(seq 200); do
    kill -0 "$1" 2>/dev/null || return 0
    sleep 0.1
  done
  return 1
}

# wait_for <key> <value> [seconds]
wait_for() {
  local i got=""
  for i in $(seq $((${3:-20} * 10))); do
    got=$(state "$1")
    [ "$got" = "$2" ] && return 0
    sleep 0.1
  done
  fail "the app's $1 is '$got', not '$2', after ${3:-20} s"
}

wait_loaded() { wait_for loaded "${1:-en,te,hi}" 40; }

stop_app() {
  local i
  app quit >/dev/null
  for i in $(seq 200); do
    kill -0 "$APP_PID" 2>/dev/null || break
    sleep 0.1
  done
  kill -0 "$APP_PID" 2>/dev/null && fail "the app did not quit in 20 s"
  wait "$APP_PID" || fail "the app ended with an error when asked to quit"
  APP_PID=""
}

now_ms() { /usr/bin/perl -MTime::HiRes=time -e 'printf "%d", time() * 1000'; }

# quit_timed: as stop_app, and sets QUIT_MS to how long the app took to be gone.
quit_timed() {
  local i started
  started=$(now_ms)
  app quit >/dev/null
  for i in $(seq 1000); do
    kill -0 "$APP_PID" 2>/dev/null || break
    sleep 0.02
  done
  QUIT_MS=$(($(now_ms) - started))
  kill -0 "$APP_PID" 2>/dev/null && fail "the app did not quit in 20 s"
  wait "$APP_PID" || fail "the app ended with an error when asked to quit"
  APP_PID=""
}

# press_and_release [seconds held]
press_and_release() {
  app down >/dev/null
  sleep "${1:-0.45}"
  app up >/dev/null
}

# dictate <clip> [seconds held]: one dictation, until its outcome is final.
dictate() {
  local before
  before=$(state finished)
  app "wav $SPEECH/$1.wav" >/dev/null
  press_and_release "${2:-0.45}"
  wait_for finished $((before + 1)) 30
}

# What the engine makes of a clip, as the developer tool writes it.
expect_of() {
  need_cli
  "$DHVANI_CLI" transcribe --lang auto "$SPEECH/$1.wav" | sed -e 's/[[:space:]]*$//'
}

# ---- the test's own pasteboard ------------------------------------------------

_board() {
  osascript -l JavaScript - "$@" <<'JXA'
function run(argv) {
  ObjC.import('AppKit');
  var board = $.NSPasteboard.pasteboardWithName(argv[1]);
  if (argv[0] === 'set') {
    board.clearContents;
    board.setStringForType($(argv[2]), $.NSPasteboardTypeString);
    return '';
  }
  if (argv[0] === 'release') {
    board.releaseGlobally;
    return '';
  }
  var text = board.stringForType($.NSPasteboardTypeString);
  return text.isNil() ? '' : text.js;
}
JXA
}
board_get() { _board get "$BOARD"; }
board_set() { _board set "$BOARD" "$1"; }

# Text on the pasteboard or in testpad, without the space the app puts after a dictation.
trimmed() { sed -e 's/[[:space:]]*$//'; }

board_holds() {
  local got
  got=$(board_get | trimmed)
  [ "$got" = "$1" ] || fail "the pasteboard holds '$got', not '$1'"
}

# pad_holds_text <text>: testpad's box holds exactly this, trailing space aside. Waits a moment for the file.
pad_holds_text() {
  local got="" i
  for i in $(seq 30); do
    got=$(trimmed <"$PAD_TEXT" 2>/dev/null || true)
    [ "$got" = "$1" ] && return 0
    sleep 0.1
  done
  # What the app made of the dictations, to tell a paste that failed from a recording that did not happen.
  # No words are in either.
  if [ -S "$E2E/s.sock" ]; then
    app timings | awk -F '\t' '{ print "dictation " $1 ": sound " $2 " ms, read " $9 " ms, " $11 " chars, " $12 }' >&2
    app pills | tail -n 6 >&2
  fi
  fail "testpad holds '$got', not '$1'"
}

front_app() { lsappinfo info -only bundleid "$(lsappinfo front)" | sed -n 's/.*bundleID="\([^"]*\)".*/\1/p'; }

# ---- testpad ------------------------------------------------------------------

# into_testpad <name> [testpad flags]: testpad in the background and the app aimed at it.
into_testpad() {
  start_testpad "$@"
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_TARGET="$PAD_PID"
  app "pace fast" >/dev/null
  wait_loaded
  FRONT_BEFORE=$(front_app)
}

front_unchanged() {
  local now
  now=$(front_app)
  [ "$now" = "$FRONT_BEFORE" ] || fail "the app in front changed from '$FRONT_BEFORE' to '$now'"
}

need_testpad_and_app() {
  need_paste
  need_app
  need_cli
}

# ---- scenarios ----------------------------------------------------------------

s_guard() {
  local bundle
  need_mac
  make_tmp
  E2E=$CHECK_TMP/e2e
  mkdir -p "$E2E/home"
  # A stand-in that only says it ran. `open` is stood in for too, so nothing is ever launched here.
  APP_BIN=$CHECK_TMP/normal
  bundle=$CHECK_TMP/Normal.app
  printf '#!/bin/sh\ntouch "%s"\n' "$CHECK_TMP/ran" >"$APP_BIN"
  if breaking; then printf '# DHVANI_E2E_DIR\n' >>"$APP_BIN"; fi
  chmod +x "$APP_BIN"
  mkdir -p "$bundle/Contents/MacOS"
  cp "$APP_BIN" "$bundle/Contents/MacOS/Dhvani"
  (DHVANI_ATTENDED='' start_app) >/dev/null 2>&1 || true
  [ ! -e "$CHECK_TMP/ran" ] || problem "a script started a build without the test controls"
  (
    open() { touch "$CHECK_TMP/opened"; }
    DHVANI_ATTENDED='' open_bundle "$bundle"
  ) >/dev/null 2>&1 || true
  [ ! -e "$CHECK_TMP/opened" ] || problem "a script opened a build without the test controls"
  verdict 2
  ok "the scripts refuse to start or open a build without the test controls"
}

# Without testpad nothing may be typed anywhere, so the words stay on the test's pasteboard.
s_words() {
  local clip expect place
  need_app
  need_clips en-1 silence-3s
  need_cli
  BOARD=dev.dhvani.test.words.$$
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  # The icon is in the menu bar: at the very top, and as high as a menu bar. The system puts it there a moment
  # after the app has made it.
  for _ in $(seq 100); do
    place=$(app icon)
    printf '%s' "$place" | awk -F, '{ exit !($2 >= 0 && $2 < 10 && $3 > 20 && $4 > 20 && $4 < 100) }' && break
    place=""
    sleep 0.1
  done
  [ -n "$place" ] || fail "no icon in the menu bar: $(app icon)"
  app "pace fast" >/dev/null
  wait_loaded
  expect=$(expect_of en-1)
  clip=en-1
  if breaking; then clip=silence-3s; fi
  app "wav $SPEECH/$clip.wav" >/dev/null
  press_and_release
  wait_for finished 1 30
  board_holds "$expect"
  [ "$(state outcome)" = "on clipboard: no app to paste into" ] || fail "outcome: $(state outcome)"
  app pills | grep -q '^PressToPaste' || fail "no notice to paste by hand"

  board_set earlier
  # Held past 0.6 s: a shorter silent press is taken for a letter typed with the key, and says nothing.
  dictate silence-3s 0.8
  [ "$(state outcome)" = "nothing heard" ] || fail "silence ended as: $(state outcome)"
  app pills | grep -q '^NothingHeard' || fail "nothing said after silence"
  board_holds earlier
  wait_for recording -
  stop_app
  _board release "$BOARD"
  ok "without an app to paste into, the words stay on the pasteboard; silence gives nothing"
}

# A settings file saved during a dictation takes effect in it; Quit at any moment keeps the text.
s_settings() {
  local config first text
  need_app
  need_clips en-1
  need_cli
  BOARD=dev.dhvani.test.settings.$$
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  app "pace fast" >/dev/null
  wait_loaded
  config=$E2E/support/config.toml
  [ -f "$config" ] || fail "no settings file was made"

  app "wav $SPEECH/en-1.wav" >/dev/null
  app down >/dev/null
  sleep 0.4
  if ! breaking; then
    sed -i '' -e 's/^forced = .*/forced = "te"/' -e 's/^hotkey = .*/hotkey = "Ctrl+Shift+Space"/' "$config"
  fi
  app look >/dev/null
  [ "$(state forced)" = te ] || fail "the forced language did not take effect: $(state forced)"
  [ "$(state hotkey)" = Ctrl+Shift+Space ] || fail "the hotkey did not take effect: $(state hotkey)"
  app up >/dev/null
  wait_for finished 1 30
  app pills | grep -q 'Done { languages: \[Lang(te)\] }\|PressToPaste' || fail "no result"
  # Nothing has taken it, so it waits, and what is said next joins it rather than pushing it off.
  first=$(board_get | trimmed)
  [ -n "$first" ] || fail "the first words are not on the clipboard"

  cp "$config" "$CHECK_TMP/good.toml"
  printf 'languages = [\n' >"$config"
  app look >/dev/null
  [ "$(state forced)" = te ] || fail "a broken file changed the settings"
  app menu | grep -q 'settings file has a mistake' || fail "the menu does not say the file has a mistake"
  app "choose force:auto" >/dev/null
  [ "$(state forced)" = - ] || fail "a choice made while the file has a mistake was lost"
  [ "$(cat "$config")" = 'languages = [' ] || fail "the file with the mistake was changed"
  cp "$CHECK_TMP/good.toml" "$config"
  app look >/dev/null
  [ "$(state forced)" = te ] || fail "the mended file was not read"
  app "choose force:auto" >/dev/null
  [ "$(state forced)" = - ] || fail "after the file was mended, the menu does not change settings"
  text=$(expect_of en-1)
  app "wav $SPEECH/en-1.wav" >/dev/null
  press_and_release
  for _ in $(seq 100); do
    case $(state outcome) in waiting*) break ;; esac
    sleep 0.1
  done
  app "wav $SPEECH/en-1.wav" >/dev/null
  app down >/dev/null
  sleep 0.4
  stop_app
  board_holds "$first $text"
  grep -q 'quitting' "$E2E/logs/dhvani.log" || fail "the log does not say it quit"
  _board release "$BOARD"
  ok "settings saved in the middle of a dictation took effect; Quit during one ended cleanly and kept the text"
}

# Quit with nothing going on is at once; Quit while the engine is still writing keeps the words for the user.
s_quit() {
  local sets expect idle_ms writing_ms got
  need_app
  sets=$DHVANI_CACHE/testsets/fleurs/data
  [ -d "$sets" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
  # Long, so that writing it takes long enough to quit in the middle.
  /usr/bin/perl "$DHVANI_CHECKS/engine/lib/join.pl" "$sets/en_us" 60 "$CHECK_TMP/long.wav" ||
    die "cannot join 60 s of English"
  BOARD=dev.dhvani.test.quit.$$

  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  app "pace fast" >/dev/null
  wait_loaded
  app "wav $CHECK_TMP/long.wav" >/dev/null
  press_and_release
  wait_for finished 1 60
  expect=$(board_get | trimmed)
  [ "${#expect}" -gt 200 ] || fail "60 s of speech gave ${#expect} characters"
  if breaking; then
    # An app that does not react for two seconds.
    kill -STOP "$APP_PID"
    (sleep 2 && kill -CONT "$APP_PID") &
  fi
  quit_timed
  idle_ms=$QUIT_MS

  board_set earlier
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  app "pace fast" >/dev/null
  wait_loaded
  app "wav $CHECK_TMP/long.wav" >/dev/null
  if breaking; then
    # The key is still down: what is being recorded is not wanted yet.
    app down >/dev/null
    sleep 0.45
  else
    press_and_release
    [ "$(state finished)" = 0 ] || fail "written before Quit could be asked for: nothing is tested"
    case $(state pill) in Writing*) ;; *) fail "not writing when Quit is asked for: $(state pill)" ;; esac
  fi
  quit_timed
  writing_ms=$QUIT_MS
  got=$(board_get | trimmed)
  [ "$got" = "$expect" ] || problem "after Quit the clipboard holds ${#got} characters, not the ${#expect} said"
  grep -q 'without waiting any longer' "$E2E/logs/dhvani.log" && fail "the app gave up waiting"
  _board release "$BOARD"
  metric quit_idle_ms "$idle_ms"
  metric quit_while_writing_ms "$writing_ms"
  [ "$idle_ms" -le 1000 ] || problem "Quit with nothing going on took $idle_ms ms"
  [ "$writing_ms" -le 5000 ] || problem "Quit while writing took $writing_ms ms"
  verdict 2
  ok "Quit with nothing going on took $idle_ms ms; during writing it took $writing_ms ms and kept the words"
}

# served_files <folder> <list>: the two helpers and English, gzipped, and the list of files rewritten to match,
# for a download that a test serves from a folder.
served_files() {
  local from file
  from=$(models_dir)
  mkdir -p "$1"
  for file in silero_vad.onnx tinylid.bin en-ru-uk.tzf; do
    gzip -1 -c "$from/$file" >"$1/$file.gz"
  done
  /usr/bin/perl -e '
    my ($in, $dir) = @ARGV;
    open my $f, "<", $in or die; local $/; my $text = <$f>;
    for my $name ("silero_vad.onnx.gz", "tinylid.bin.gz", "en-ru-uk.tzf.gz") {
      my $size = -s "$dir/$name";
      my ($hash) = split / /, `shasum -a 256 "$dir/$name"`;
      $text =~ s/(file = "\Q$name\E"[^\n]*\n(?:(?!\[\[)[^\n]*\n)*?bytes = )\d+(\nsha256 = ")[0-9a-f]+/$1$size$2$hash/
        or die "no $name";
    }
    print $text' "$DHVANI_ROOT/assets/models.toml" "$1" >"$2" || die "no test list of files"
}

# window_shows <step>: the setup window is open there, within 5 s.
window_shows() {
  local i
  for i in $(seq 50); do [ "$(setup_state open)" = true ] && break; sleep 0.1; done
  [ "$(setup_state open)" = true ] && [ "$(setup_state step)" = "$1" ]
}

menu_has() { app menu | grep -q -x -F -- "$1" || problem "the menu has no line '$1', but: $(app menu | head -n 4)"; }
# said <wav>: one dictation of a file of the test's own.
said() {
  local before
  before=$(state finished)
  app "wav $1" >/dev/null
  press_and_release
  wait_for finished $((before + 1)) 30
}

# settings_is <key> <value>: what the settings window shows.
settings_is() { [ "$(settings_state "$1")" = "$2" ] || problem "the settings show $1=$(settings_state "$1"), not $2"; }

# Every switch and list of the settings window changes what the app does, and a dictionary word changes what is
# written. A spoiled run leaves out one click of the key, the microphone, "Listen for" and Quit each.
s_switches() {
  local config word=Kalamkari other=こんにちは entries before
  need_app
  need_cli
  command -v say >/dev/null 2>&1 || blocked "say is missing"
  say -v Samantha -o "$CHECK_TMP/name.wav" --data-format=LEI16@16000 \
    "Please ask $word about the report tomorrow." 2>/dev/null || blocked "the voice Samantha is not installed"
  BOARD=dev.dhvani.test.switches.$$
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_PERM=clipboard=notasked DHVANI_LOG=trace
  app "pace fast" >/dev/null
  wait_loaded
  config=$E2E/support/config.toml
  app "setup closed" >/dev/null
  app "choose settings" >/dev/null
  [ "$(settings_state open)" = true ] || fail "the menu line did not open the settings"
  # The person goes back to what they were typing into: what is said goes there, not into the window's box.
  app "settings front off" >/dev/null

  # What had been copied: not ticked until macOS allows it, and a click asks.
  settings_is put_back off
  app "settings put-back on" >/dev/null
  app asked | grep -q '^ask ReadClipboard' || problem "the click did not ask to read the clipboard"
  app "perm clipboard allowed" >/dev/null
  # The window on screen may still be the one without the tick: the box must not switch it off.
  app "settings put-back on" >/dev/null
  settings_is put_back on
  app "settings put-back off" >/dev/null
  settings_is put_back off
  grep -q -x 'restore_clipboard = false' "$config" || problem "switching it off was not saved"
  app "settings put-back on" >/dev/null
  grep -q -x 'restore_clipboard = true' "$config" || problem "switching it on was not saved"

  settings_is follow_pause on
  app "settings pause off" >/dev/null
  settings_is follow_pause off
  grep -q -x 'mixing = "off"' "$config" || problem "switching it off was not saved"
  app "settings pause on" >/dev/null
  grep -q -x 'mixing = "by_pause"' "$config" || problem "switching it on was not saved"

  # The key, the microphone and "Listen for": what the app uses after the click. One finding for each click, so
  # that a spoiled run counts each click that was left out once.
  [ "$(state hotkey)" = RightOption ] || fail "the key at the start is $(state hotkey)"
  breaking || app "settings key Control+Alt+Space" >/dev/null
  [ "$(state hotkey)" = Ctrl+Alt+Space ] || problem "the key was not changed: $(state hotkey)"
  breaking || settings_is key "⌃ ⌥ Space"
  app "mics Desk	Headset" >/dev/null
  app look >/dev/null
  breaking || app "settings mic test-1" >/dev/null
  settings_wait microphone Headset || problem "the microphone was not changed: $(settings_state microphone)"
  breaking || grep -q 'test-1' "$config" || problem "the chosen microphone was not saved"
  breaking || app "settings listen te" >/dev/null
  [ "$(state forced)" = te ] || problem "Listen for did not change what is listened for: $(state forced)"
  breaking || settings_is listen "Telugu Only"
  app "settings listen auto" >/dev/null
  [ "$(state forced)" = - ] || problem "Listen for did not go back to automatic"

  # The engine mishears the name until the dictionary holds it. No language here can write the other entry.
  said "$CHECK_TMP/name.wav"
  if board_get | grep -q -w "$word"; then die "$word is right without the entry, so this proves nothing"; fi
  entries="\"$word\", \"$other\""
  if breaking; then entries="\"$other\""; fi
  sed -i '' -e "s/^dictionary = .*/dictionary = [$entries]/" "$config"
  app look >/dev/null
  said "$CHECK_TMP/name.wav"
  board_get | grep -q -w "$word" || problem "the dictionary word did not change the text: $(board_get)"
  menu_has "No effect from the dictionary: “$other”. (off)"
  settings_is ignored "No effect from the dictionary: “$other”."
  if grep -q -w "$word" "$E2E/logs/dhvani.log"; then fail "a dictionary word reached the log"; fi

  before=$APP_PID
  breaking || app "settings quit" >/dev/null
  if gone "$before"; then
    wait "$before" || problem "Quit Dhvani ended the app with an error"
    APP_PID=""
  else
    problem "Quit Dhvani did not end the app"
    stop_app
  fi
  _board release "$BOARD"
  verdict 5
  ok "the switches, the key, the microphone, Listen for and Quit act and are saved; a dictionary word works"
}

# Opened again, the running app shows its settings. On a Mac this starts no second copy.
s_opened_again() {
  local other i
  need_mac
  need_workspace
  make_tmp
  for other in $(pgrep -x Dhvani || true); do
    blocked "a Dhvani is running (process $other), which would be the one that is opened; quit it first"
  done
  BOARD=dev.dhvani.test.again.$$
  new_app_folder
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani --features e2e) >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "bundling failed"; }
  open_bundle "$DHVANI_ROOT/target/Dhvani.app" -n -g --env DHVANI_E2E_DIR="$E2E" \
    --env DHVANI_E2E_BOARD="$BOARD" --stdout "$E2E/stdout" --stderr "$E2E/stderr" || die "open failed"
  wait_socket
  APP_PID=$(app pid)
  STARTED="$STARTED $APP_PID"
  wait_loaded
  app "setup done" >/dev/null
  [ "$(setup_state open)" = false ] || fail "Done did not close the window"
  # Without --env: the system finds the running app and tells it.
  if ! breaking; then
    open -g "$DHVANI_ROOT/target/Dhvani.app" || die "opening it again failed"
  fi
  settings_wait open true || problem "opened again, the app showed nothing"
  [ "$(setup_state open)" = false ] || problem "opened again, the setup window came back though it was finished"
  [ "$(pgrep -x Dhvani | wc -l | tr -d ' ')" = 1 ] || problem "there is more than one Dhvani running"
  app quit >/dev/null
  for i in $(seq 100); do kill -0 "$APP_PID" 2>/dev/null || break; sleep 0.1; done
  kill -0 "$APP_PID" 2>/dev/null && fail "the app did not quit"
  _board release "$BOARD"
  # Leave the real app where the next step looks for it.
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani) >"$CHECK_TMP/bundle" 2>&1 || die "bundling the app again failed"
  verdict 1
  ok "opening the app again shows the settings of the one that runs"
}

# Nothing said, no device name and no home folder reaches the log, stdout or stderr, at the most detailed level.
s_log() {
  local words word found text
  need_app
  command -v say >/dev/null 2>&1 || blocked "say is missing"
  BOARD=dev.dhvani.test.log.$$
  words="Quokka marmalade xylophone kettle."
  say -v Samantha -o "$CHECK_TMP/rare.wav" --data-format=LEI16@16000 "$words" 2>/dev/null ||
    blocked "the voice Samantha is not installed"
  new_app_folder
  # With the home folder above everything the app knows, any path it writes out in full is seen.
  start_app DHVANI_E2E_BOARD="$BOARD" DHVANI_LOG=trace HOME="$E2E"
  app "pace fast" >/dev/null
  app "mics Zyxxel Persons Microphone	Second Qwop Device" >/dev/null
  wait_loaded
  app "wav $CHECK_TMP/rare.wav" >/dev/null
  press_and_release
  wait_for finished 1 30
  app "choose copy" >/dev/null
  app "choose mic:test-1" >/dev/null
  text=$(board_get | trimmed)
  [ -n "$text" ] || fail "nothing was transcribed, so there is nothing to look for"
  stop_app
  if breaking; then
    printf 'said: %s\nZyxxel\n%s/support/x\n' "$text" "$E2E" >>"$E2E/logs/dhvani.log"
  fi
  grep -q 'dictation 1:' "$E2E/logs/dhvani.log" || fail "the log does not record the dictation"
  cat "$E2E"/logs/* "$E2E/stdout" "$E2E/stderr" >"$CHECK_TMP/all-output"
  found=""
  for word in $(printf '%s %s' "$text" "$words" | tr -c '[:alpha:]' ' '); do
    [ "${#word}" -ge 5 ] || continue
    if grep -q -i -w -- "$word" "$CHECK_TMP/all-output"; then found="$found $word"; fi
  done
  [ -z "$found" ] || problem "said words reached the output:$found"
  if grep -q -i 'zyxxel\|qwop' "$CHECK_TMP/all-output"; then problem "a microphone's name reached the output"; fi
  if grep -q -F -e "${CHECK_TMP##*/}/e2e" -e '/Users/' -e "$HOME" "$CHECK_TMP/all-output"; then
    problem "a folder's full path reached the output"
  fi
  verdict 3
  _board release "$BOARD"
  metric log_lines "$(wc -l <"$E2E/logs/dhvani.log" | tr -d ' ')"
  ok "a dictation of rare words at the most detailed level left none of them, no device name and no path out"
}

# The normal program carries nothing of the test controls.
s_controls() {
  local normal test_build looked mark
  need_mac
  need_workspace
  make_tmp
  normal=$CHECK_TMP/normal
  test_build=$CHECK_TMP/test-build
  release_binary "" "$normal"
  release_binary e2e "$test_build"
  looked=$normal
  if breaking; then looked=$test_build; fi
  for mark in DHVANI_E2E s.sock 'this is a test build' 'no network in a test' DHVANI_E2E_SOURCE; do
    /usr/bin/grep -q -a -F -- "$mark" "$test_build" || die "the search finds nothing in a test build: $mark"
    /usr/bin/grep -q -a -F -- "$mark" "$looked" && fail "the normal app contains '$mark'"
  done
  ok "the normal release program holds no trace of the test controls"
}

# The size of the program and of the bundle. The budget of plan/01-scope.md is for the app without models.
bundle_and_copy() {
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani) >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "bundling failed"; }
  cp -R "$DHVANI_ROOT/target/Dhvani.app" "$CHECK_TMP/Dhvani.app"
}

s_size() {
  local bytes kb app_mb
  need_mac
  need_workspace
  make_tmp
  release_binary "" "$CHECK_TMP/normal"
  with_build_lock bundle_and_copy
  if breaking; then
    dd if=/dev/zero bs=1000000 count=13 2>/dev/null >>"$CHECK_TMP/normal"
    dd if=/dev/urandom bs=1000000 count=13 2>/dev/null >"$CHECK_TMP/Dhvani.app/Contents/Resources/spoil"
    rm "$CHECK_TMP/Dhvani.app/Contents/Resources/THIRD-PARTY.md"
    printf '%s' "$HOME/planted" >>"$CHECK_TMP/normal"
  fi
  LC_ALL=C grep -q -a -F "$HOME/" "$CHECK_TMP/normal" && problem "the program holds paths from this home folder"
  cmp -s "$DHVANI_ROOT/THIRD-PARTY.md" "$CHECK_TMP/Dhvani.app/Contents/Resources/THIRD-PARTY.md" &&
    cmp -s "$DHVANI_ROOT/LICENSE" "$CHECK_TMP/Dhvani.app/Contents/Resources/LICENSE" ||
    problem "the bundle does not carry the licence and the list of whose work is inside"
  bytes=$(stat -f %z "$CHECK_TMP/normal")
  app_mb=$(awk -v b="$bytes" 'BEGIN { printf "%.2f", b / 1000000 }')
  kb=$(du -sk "$CHECK_TMP/Dhvani.app" | awk '{ print $1 }')
  metric app_mb "$app_mb"
  metric bundle_kb "$kb"
  awk -v m="$app_mb" 'BEGIN { exit !(m <= 12) }' || problem "the program is $app_mb MB, the budget is 12 MB"
  [ "$kb" -le 12000 ] || problem "the bundle is $kb KB, the budget is 12 MB"
  verdict 4
  ok "the program is $app_mb MB and the bundle $kb KB, within 12 MB, with the licence and no home path inside"
}

s_languages() {
  local lang expect so_far=""
  need_testpad_and_app
  need_clips en-1 te-1 hi-1 silence-3s
  into_testpad languages
  for lang in en te hi; do
    expect=$(expect_of "$lang-1")
    board_set "earlier copy $lang"
    if breaking; then dictate silence-3s; else dictate "$lang-1"; fi
    so_far=${so_far:+$so_far }$expect
    pad_holds_text "$so_far"
    app pills | tail -n 4 | grep -q "Done { languages: \[Lang($lang)\] }" || fail "the language heard was not $lang"
    board_holds "earlier copy $lang"
  done
  front_unchanged
  stop_app
  _board release "$BOARD"
  ok "English, Telugu and Hindi arrived in testpad, the earlier copy came back each time, and the front app stayed"
}

# Two dictations, the second begun before the first is done, also into an app that reads late.
s_quick() {
  local one two refuse="" slow
  need_testpad_and_app
  need_clips en-1 en-in-1
  one=$(expect_of en-1)
  two=$(expect_of en-in-1)
  if breaking; then refuse=--refuse-paste; fi
  for slow in 0 700; do
    # shellcheck disable=SC2086
    if [ "$slow" = 0 ]; then
      into_testpad quick $refuse
    else
      into_testpad quick-slow --slow-paste "$slow" $refuse
    fi
    app "wav $SPEECH/en-1.wav	$SPEECH/en-in-1.wav" >/dev/null
    press_and_release
    sleep 0.05
    press_and_release
    wait_for finished 2 40
    pad_holds_text "$one $two"
    front_unchanged
    stop_app
    kill "$PAD_PID" 2>/dev/null || true
    _board release "$BOARD"
  done
  ok "two quick dictations both arrived, once each and in order, also in a slow app"
}

s_double_tap() {
  local expect gap=0.12
  need_testpad_and_app
  need_clips en-1
  expect=$(expect_of en-1)
  into_testpad doubletap
  if breaking; then gap=0.7; fi
  app "wav $SPEECH/en-1.wav" >/dev/null
  press_and_release 0.1
  sleep "$gap"
  press_and_release 0.1
  sleep 1
  [ "$(state recording)" != - ] || fail "a double tap did not stay recording with the key up"
  app pills | grep -q '^HandsFree' || fail "no hands-free pill"
  press_and_release 0.1
  wait_for finished 1 30
  pad_holds_text "$expect"
  stop_app
  _board release "$BOARD"
  ok "a double tap records hands-free and one press finishes, with the same text as holding"
}

s_esc() {
  local typed cancelled
  need_testpad_and_app
  need_clips en-1
  into_testpad esc
  board_set earlier
  app "wav $SPEECH/en-1.wav" >/dev/null
  # Hands-free.
  press_and_release 0.1
  sleep 0.1
  press_and_release 0.1
  sleep 0.5
  [ "$(state recording)" != - ] || fail "not recording hands-free"
  if ! breaking; then app esc >/dev/null; else press_and_release 0.1; fi
  sleep 1.5
  [ "$(state recording)" = - ] || fail "Esc did not stop the hands-free recording"
  [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "" ] || problem "text was typed after Esc"
  board_holds earlier
  # With the key held. Counted from here, or the first part would answer for this one.
  typed=$(cat "$PAD_TEXT" 2>/dev/null)
  cancelled=$(app pills | grep -c '^Cancelled' || true)
  app down >/dev/null
  sleep 0.6
  if ! breaking; then app esc >/dev/null; fi
  app up >/dev/null
  sleep 1.5
  [ "$(state recording)" = - ] || fail "Esc with the key held did not stop the recording"
  [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "$typed" ] || problem "text was typed after Esc with the key held"
  board_holds earlier
  [ "$(app pills | grep -c '^Cancelled' || true)" -gt "$cancelled" ] ||
    problem "Esc with the key held did not say it was cancelled"
  stop_app
  _board release "$BOARD"
  verdict 3
  ok "Esc, hands-free and with the key held, typed nothing and left the clipboard alone"
}

s_silence() {
  local clip=silence-3s
  need_testpad_and_app
  need_clips silence-3s en-1
  if breaking; then clip=en-1; fi
  into_testpad silence
  board_set earlier
  # Held past 0.6 s: a shorter silent press says nothing.
  dictate "$clip" 0.8
  [ "$(state outcome)" = "nothing heard" ] || fail "outcome: $(state outcome)"
  app pills | grep -q '^NothingHeard' || fail "the pill did not say it heard nothing"
  [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "" ] || fail "something was typed"
  board_holds earlier
  stop_app
  _board release "$BOARD"
  ok "silence typed nothing, said so, and left the clipboard alone"
}

s_refused() {
  local expect refuse=--refuse-paste
  need_testpad_and_app
  need_clips en-1
  expect=$(expect_of en-1)
  if breaking; then refuse=""; fi
  # shellcheck disable=SC2086
  into_testpad refused $refuse
  board_set earlier
  dictate en-1
  [ "$(state outcome)" = "on clipboard: not read" ] || problem "outcome: $(state outcome)"
  [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "" ] || problem "testpad took the text it was to refuse"
  app pills | grep -q '^PressToPaste' || problem "no notice to paste by hand"
  (board_holds "$expect") 2>/dev/null || problem "a refused text is not left on the clipboard"
  stop_app
  kill "$PAD_PID" 2>/dev/null || true
  _board release "$BOARD"

  # And when the app is not allowed to type at all.
  into_testpad notallowed
  if ! breaking; then app "paste-allowed off" >/dev/null; fi
  dictate en-1
  [ "$(state outcome)" = "on clipboard: not allowed" ] || problem "outcome without permission: $(state outcome)"
  [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "" ] || problem "typed without permission"
  (board_holds "$expect") 2>/dev/null || problem "without permission the text is not left on the clipboard"
  stop_app
  _board release "$BOARD"
  verdict 7
  ok "a refused paste, and no permission to paste, both left the text on the clipboard and said so"
}

s_user_copies() {
  local expect i
  need_testpad_and_app
  need_clips en-1
  expect=$(expect_of en-1)
  into_testpad copies
  board_set earlier
  app "wav $SPEECH/en-1.wav" >/dev/null
  press_and_release
  for i in $(seq 200); do
    [ "$(trimmed <"$PAD_TEXT" 2>/dev/null)" = "$expect" ] && break
    sleep 0.02
  done
  pad_holds_text "$expect"
  if ! breaking; then board_set "the user's own copy"; fi
  wait_for finished 1 30
  board_holds "the user's own copy"
  [ "$(state outcome)" = "pasted, user copied since" ] || fail "outcome: $(state outcome)"
  stop_app
  _board release "$BOARD"
  ok "what the user copied during the paste stayed on the clipboard"
}

# percentile <p> <file of numbers>: the nearest rank.
percentile() {
  sort -n "$2" | awk -v p="$1" '{ v[NR] = $1 } END { r = int(p * NR / 100 + 0.999999); if (r < 1) r = 1; print v[r] }'
}

# stage_table <rows of the app's timings>: where the time after the release went.
# Columns: id sound heard sent detect decode transcribed insert read done chars outcome.
stage_table() {
  local stage column
  printf '  %-34s %7s %7s %7s\n' stage median p95 max
  for stage in "microphone stopped:\$3" "handed to the speech thread:\$4 - \$3" "language named:\$5" \
    "words decoded:\$6" "speech thread, in all:\$7 - \$4" "handed to the paste:\$8 - \$7" \
    "testpad read it:\$9 - \$8" "release to text:\$9"; do
    column=${stage#*:}
    awk -F '\t' "{ print $column }" "$1" >"$CHECK_TMP/column"
    printf '  %-34s %7s %7s %7s\n' "${stage%%:*}" "$(percentile 50 "$CHECK_TMP/column")" \
      "$(percentile 95 "$CHECK_TMP/column")" "$(percentile 100 "$CHECK_TMP/column")"
  done
}

# Fifty dictations of ten seconds of speech, and how long each stage took after the key was let go. The fifty
# are handed to the app at once; five more run at the pace of a real microphone, which is slower to stop.
s_fifty() {
  local expect want="" count=50 real=5 i flags="" med p95 real_med real_p95 why
  need_testpad_and_app
  need_clips en-10s
  expect=$(expect_of en-10s)
  if breaking; then
    # A slow reader spoils the times; refusing the last paste spoils the count, the text and the clipboard.
    count=3
    real=1
    flags="--slow-paste 700"
  fi
  # shellcheck disable=SC2086
  into_testpad fifty $flags
  board_set "earlier copy"
  app "wav $SPEECH/en-10s.wav" >/dev/null
  for i in $(seq "$count"); do
    if breaking && [ "$i" = "$count" ]; then app "paste-allowed off" >/dev/null; fi
    press_and_release 0.35
    wait_for finished "$i" 30
    want=${want:+$want }$expect
  done
  (pad_holds_text "$want") || problem "testpad does not hold the $count texts"
  app timings >"$CHECK_TMP/rows"
  # "pasted" is the outcome only when the earlier copy went back on the clipboard.
  i=$(awk -F '\t' '$12 == "pasted"' "$CHECK_TMP/rows" | wc -l | tr -d ' ')
  metric pasted "$i"
  [ "$i" = "$count" ] || problem "$i of $count pasted with the earlier copy put back"
  (board_holds "earlier copy") || problem "the earlier copy is not back on the clipboard"
  if breaking; then app "paste-allowed real" >/dev/null; fi
  app "pace real" >/dev/null
  app "wav $SPEECH/en-10s.wav" >/dev/null
  for i in $(seq "$real"); do
    press_and_release 10.3
    wait_for finished $((count + i)) 30
  done
  app timings | tail -n "$real" >"$CHECK_TMP/real"
  metric memory_after_all_mb "$(footprint_mb "$APP_PID")"
  stop_app
  _board release "$BOARD"

  printf 'ms after the key was let go, %s runs of %s ms of speech, the file handed over at once\n' \
    "$count" "$(head -n 1 "$CHECK_TMP/rows" | cut -f2)"
  stage_table "$CHECK_TMP/rows"
  printf 'the same, %s runs, the file played at the pace of a microphone\n' "$real"
  stage_table "$CHECK_TMP/real"
  # Only those testpad read have a time.
  awk -F '\t' '$9 != "" { print $9 }' "$CHECK_TMP/rows" >"$CHECK_TMP/column"
  med=$(percentile 50 "$CHECK_TMP/column")
  p95=$(percentile 95 "$CHECK_TMP/column")
  awk -F '\t' '$9 != "" { print $9 }' "$CHECK_TMP/real" >"$CHECK_TMP/column"
  real_med=$(percentile 50 "$CHECK_TMP/column")
  real_p95=$(percentile 95 "$CHECK_TMP/column")
  [ -n "$med" ] && [ -n "$real_med" ] || fail "testpad read none, so there is no time to report"
  metric release_to_text_median_ms "$med"
  metric release_to_text_p95_ms "$p95"
  metric real_pace_median_ms "$real_med"
  metric real_pace_p95_ms "$real_p95"
  if [ "$med" -gt 300 ] || [ "$p95" -gt 500 ] || [ "$real_med" -gt 300 ] || [ "$real_p95" -gt 500 ]; then
    why=$(machine_busy)
    if [ -n "$why" ] && ! breaking; then
      [ -z "$PROBLEMS" ] || fail "$PROBLEMS"
      blocked "over budget ($med, 95% $p95; real pace $real_med, 95% $real_p95 ms) on a busy machine: $why"
    fi
    problem "release to text: median $med ms (budget 300), 95% $p95 ms (budget 500);" \
      "at a microphone's pace $real_med and $real_p95 ms"
  fi
  verdict 4
  ok "$count of $count dictations pasted; release to text median $med ms, 95% $p95 ms, real pace $real_med ms"
}

# join_wavs <out> <clip>...: the clips one after another with 0.8 s of silence between, as one recording.
join_wavs() {
  python3 - "$@" <<'PY'
import sys, wave
out = wave.open(sys.argv[1], "wb")
out.setnchannels(1); out.setsampwidth(2); out.setframerate(16000)
for n, path in enumerate(sys.argv[2:]):
    with wave.open(path) as clip:
        if (clip.getframerate(), clip.getnchannels(), clip.getsampwidth()) != (16000, 1, 2):
            sys.exit(f"{path}: not 16 kHz mono 16-bit")
        if n:
            out.writeframes(bytes(2 * 12800))
        out.writeframes(clip.readframes(clip.getnframes()))
PY
}

# open_files <pid>: how many files, sockets and pipes it holds open.
open_files() { lsof -n -P -p "$1" -F f 2>/dev/null | grep -c '^f[0-9]' || true; }

# say_wav <file>: one dictation of that recording, until its outcome is final.
say_wav() {
  local before
  before=$(state finished)
  app "wav $1" >/dev/null
  press_and_release 0.35
  wait_for finished $((before + 1)) 60
}

# Hundreds of dictations in a row, in three languages and of 1.4 to 32 s, with the real engine into testpad.
# Every word must arrive once, in order; memory must level off; nothing may be left open.
s_soak() {
  local runs=${SOAK_RUNS:-500} every clips=() said=() pieces name i n got="" old="" want at files_start files_end
  local budget=250 grown=20 first="" last="" over="" unpasted=0 differs="" started
  [[ $runs =~ ^[1-9][0-9]*$ ]] || die "SOAK_RUNS is a number of dictations, not '$runs'"
  command -v python3 >/dev/null || blocked "python3 is not installed"
  need_testpad_and_app
  need_clips en-short en-1 en-in-1 en-10s hi-short hi-1 hi-10s te-1 te-10s
  every=$((runs / 10))
  [ "$every" -gt 0 ] || every=1

  into_testpad soak --quit-after 3600
  board_set "earlier copy"
  join_wavs "$CHECK_TMP/three.wav" "$SPEECH/en-10s.wav" "$SPEECH/hi-10s.wav" "$SPEECH/te-10s.wav" ||
    die "the clips could not be joined"
  for name in en-short hi-1 te-10s en-10s hi-short te-1 en-in-1 hi-10s en-1; do
    clips+=("$SPEECH/$name.wav")
  done
  clips+=("$CHECK_TMP/three.wav")
  pieces=${#clips[@]}

  # Twice round first. What each recording adds the second time, with the same one before it as in the run, is what
  # it must add every time.
  for ((i = 0; i < 2 * pieces; i++)); do
    say_wav "${clips[i % pieces]}"
    sleep 0.2
    got=$(cat "$PAD_TEXT" 2>/dev/null || true)
    [ "${#got}" -gt "${#old}" ] && [ "${got:0:${#old}}" = "$old" ] ||
      fail "warm-up dictation $((i + 1)) did not add to testpad's text"
    [ "$i" -ge "$pieces" ] && said[i - pieces]=${got:${#old}}
    old=$got
  done
  want=$old
  files_start=$(open_files "$APP_PID")
  if breaking; then
    budget=1
    files_start=$((files_start - 100))
  fi
  metric open_files_start "$files_start"
  started=$SECONDS

  for ((i = 1; i <= runs; i++)); do
    n=$(((i - 1) % pieces))
    if breaking; then
      # One that is not expected, half way, so that a text comes twice; and the last one refused, so that one
      # is not pasted.
      [ "$i" != $(((runs + 1) / 2)) ] || say_wav "${clips[n]}"
      [ "$i" != "$runs" ] || app "paste-allowed off" >/dev/null
    fi
    say_wav "${clips[n]}"
    want+=${said[n]}
    [ "$(state outcome)" = pasted ] || unpasted=$((unpasted + 1))
    if [ $((i % every)) = 0 ] || [ "$i" = "$runs" ]; then
      sleep 0.3
      at=$(footprint_mb "$APP_PID")
      metric "memory_mb_after_$i" "$at"
      first=${first:-$at}
      last=$at
      awk -v m="$at" -v b="$budget" 'BEGIN { exit !(m > b) }' && over=$at
      got=$(cat "$PAD_TEXT" 2>/dev/null || true)
      [ -z "$differs" ] && [ "$got" != "$want" ] &&
        differs="by dictation $i testpad holds ${#got} characters, not ${#want}"
    fi
  done
  files_end=$(open_files "$APP_PID")
  metric open_files_end "$files_end"
  metric peak_memory_mb "$(footprint_peak_mb "$APP_PID")"
  metric seconds "$((SECONDS - started))"
  stop_app
  _board release "$BOARD"

  [ "$unpasted" = 0 ] || problem "$unpasted dictations were not pasted"
  [ -z "$differs" ] || problem "text was lost or doubled: $differs"
  [ -z "$over" ] || problem "memory reached $over MB, the budget is $budget MB"
  awk -v a="$first" -v b="$last" -v g="$grown" 'BEGIN { exit !(b - a > g) }' &&
    problem "memory did not level off: $first MB at the first mark, $last MB at the last"
  [ "$files_end" -le $((files_start + 5)) ] ||
    problem "open files grew from $files_start to $files_end"
  verdict 4
  ok "$runs dictations, every text once and in order; memory $first to $last MB; open files $files_start and $files_end"
}

# ---- awkward moments ----------------------------------------------------------

# wait_download <pattern> [seconds]: until what the setup window says of the download matches.
wait_download() {
  local i got=""
  for i in $(seq $((${2:-30} * 10))); do
    got=$(setup_state download)
    # shellcheck disable=SC2254
    case $got in $1) return 0 ;; esac
    sleep 0.1
  done
  return 1
}

# downloading <env...>: a first run with nothing downloaded, English alone to fetch, served from $SERVED.
downloading() {
  # A first run is somebody opening the app: a start at login would leave the setup window away.
  start_app DHVANI_E2E_PLAIN_START=1 DHVANI_E2E_CATALOG="$CATALOG" DHVANI_E2E_SOURCE="$SERVED" \
    DHVANI_E2E_BOARD="$BOARD" "$@"
  app "pace fast" >/dev/null
}

first_run_needs() {
  need_app
  need_clips en-1
  need_cli
  need_models
  SERVED=$CHECK_TMP/source
  CATALOG=$CHECK_TMP/models.toml
  served_files "$SERVED" "$CATALOG"
  BOARD=dev.dhvani.test.first.$$
}

english_alone() {
  local i
  for i in $(seq 50); do [ "$(setup_state open)" = true ] && break; sleep 0.1; done
  [ "$(setup_state step)" = Languages ] || fail "the first run did not open the setup window at the languages"
  app "setup tick te off" >/dev/null
  app "setup tick hi off" >/dev/null
}

# First run with no connection. It says so, keeps running, and finishes once there is one.
s_offline() {
  local expect
  first_run_needs
  expect=$(expect_of en-1)
  : >"$SERVED/fail"
  new_app_folder --empty
  downloading
  english_alone
  app "setup download" >/dev/null
  wait_download 'stopped*' || fail "with no connection the download shows: $(setup_state download)"
  case $(setup_state download) in *"could not connect"*) ;; *) fail "it says: $(setup_state download)" ;; esac
  app menu | grep -q 'download stopped' || fail "the menu does not say the download stopped: $(app menu | head -n 1)"
  press_and_release
  app pills | grep -q '^Problem\|^Downloading' || fail "a press with nothing downloaded said nothing"
  [ -z "$(state loaded)" ] || fail "something counts as loaded with no connection: $(state loaded)"

  breaking || rm "$SERVED/fail"
  app "setup retry" >/dev/null
  if wait_download finished 60; then
    wait_loaded en
    dictate en-1
    [ "$(setup_state practice_chars)" -ge "${#expect}" ] || problem "dictation does not work after the download"
  else
    problem "the download did not finish once asked again: $(setup_state download)"
  fi
  stop_app
  _board release "$BOARD"
  verdict 1
  ok "with no connection setup says so; asked again with one it finishes and dictation works"
}

# A download onto a full disk, which is a small disk image of the test's own.
detach_small() {
  local pid
  [ -n "${SMALL:-}" ] || return 0
  for pid in $STARTED; do kill "$pid" 2>/dev/null || true; done
  sleep 0.5
  hdiutil detach -quiet -force "$SMALL" >/dev/null 2>&1 || echo "the test's disk image is still mounted: $SMALL" >&2
  SMALL=""
}
s_disk_full() {
  local expect
  first_run_needs
  expect=$(expect_of en-1)
  new_app_folder --empty
  hdiutil create -quiet -size 100m -fs HFS+ -volname DhvaniTest "$CHECK_TMP/small.dmg" >/dev/null 2>&1 ||
    blocked "no disk image could be made"
  trap 'detach_small; _cleanup' EXIT
  hdiutil attach -quiet -nobrowse -noautoopen -mountpoint "$E2E/models" "$CHECK_TMP/small.dmg" >/dev/null 2>&1 ||
    blocked "the disk image could not be mounted"
  SMALL=$E2E/models
  # Room for the two helpers, and not for the language.
  dd if=/dev/zero of="$SMALL/filler" bs=1000000 count=60 2>/dev/null || die "the disk image could not be filled"

  downloading
  english_alone
  app "setup download" >/dev/null
  wait_download 'stopped*' 60 || fail "on a full disk the download shows: $(setup_state download)"
  case $(setup_state download) in
    *"could not be written"*) ;;
    *) fail "a full disk shows as: $(setup_state download)" ;;
  esac
  app menu | grep -q 'download stopped' || fail "the menu does not say the download stopped: $(app menu | head -n 1)"
  [ -z "$(state loaded)" ] || fail "something counts as loaded on a full disk: $(state loaded)"
  press_and_release
  app pills | grep -q '^Problem\|^Downloading' || fail "a press said nothing"

  breaking || rm "$SMALL/filler"
  app "setup retry" >/dev/null
  if wait_download finished 60; then
    wait_loaded en
    dictate en-1
    [ "$(setup_state practice_chars)" -ge "${#expect}" ] || problem "dictation does not work after the download"
  else
    problem "the download did not finish once asked again: $(setup_state download)"
  fi
  stop_app
  detach_small
  _board release "$BOARD"
  verdict 1
  ok "a full disk stops the download with what to do; with room it finishes and dictation works"
}

# A second copy ends at once, and the first one goes on.
s_second_copy() {
  local expect folder second i status=0
  need_app
  need_clips en-1
  need_cli
  expect=$(expect_of en-1)
  BOARD=dev.dhvani.test.second.$$
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  app "pace fast" >/dev/null
  wait_loaded
  app "setup done" >/dev/null
  [ "$(setup_state open)" = false ] || fail "Done did not close the window"
  folder=$E2E
  if breaking; then
    folder=$CHECK_TMP/other
    mkdir -p "$folder/home" "$folder/models"
  fi
  may_start "$APP_BIN"
  env HOME="$folder/home" DHVANI_E2E_DIR="$folder" DHVANI_E2E_BOARD="$BOARD" "$APP_BIN" \
    >"$CHECK_TMP/second.out" 2>&1 &
  second=$!
  STARTED="$STARTED $second"
  for i in $(seq 100); do
    kill -0 "$second" 2>/dev/null || break
    sleep 0.1
  done
  if kill -0 "$second" 2>/dev/null; then
    problem "a second copy was still running after 10 s"
    kill "$second"
  else
    wait "$second" || status=$?
    [ "$status" = 0 ] || problem "the second copy ended with status $status"
  fi
  settings_wait open true || problem "the first copy did not show its window"
  # The person goes back to where they were typing.
  app "settings front off" >/dev/null
  dictate en-1
  [ "$(board_get | trimmed)" = "$expect" ] || problem "the first copy no longer writes what is said"
  stop_app
  _board release "$BOARD"
  verdict 2
  ok "a second copy ends at once, and the first shows its window and goes on working"
}

# The microphone is pulled out four seconds into a recording: the real recorder keeps what it caught.
s_pulled() {
  local expect short got i after=4000
  need_app
  need_clips en-10s en-1
  need_cli
  expect=$(expect_of en-10s)
  short=$(expect_of en-1)
  BOARD=dev.dhvani.test.pulled.$$
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  app "pace fast" >/dev/null
  wait_loaded
  if breaking; then after=50; fi
  app "unplug $SPEECH/en-10s.wav"$'\t'"$after" >/dev/null
  app down >/dev/null
  # The key is still held when it goes. The words are written meanwhile and handed over when the key comes up.
  for i in $(seq 100); do [ "$(state recording)" = - ] && break; sleep 0.1; done
  [ "$(state recording)" = - ] || problem "still recording after the microphone went"
  app pills | grep -q '^MicLost' || problem "nothing said that the microphone was lost"
  app up >/dev/null
  for i in $(seq 100); do got=$(board_get | trimmed); [ -n "$got" ] && break; sleep 0.1; done
  [ "${#got}" -gt 20 ] && [ "${got%% *}" = "${expect%% *}" ] ||
    problem "what had been said was not written: ${#got} characters"
  # Letting go started nothing, and the next dictation is an ordinary one.
  sleep 0.5
  [ "$(state recording)" = - ] || problem "letting go started something"
  app "wav $SPEECH/en-1.wav" >/dev/null
  dictate en-1
  # No app has had the first text, so the clipboard still holds it, with the new one after it.
  got=$(board_get | trimmed)
  [ "${got%% *}" = "${expect%% *}" ] && [ "${got%"$short"}" != "$got" ] ||
    problem "the next dictation did not work, or what was caught was dropped"
  stop_app
  _board release "$BOARD"
  verdict 1
  ok "a microphone pulled out mid-sentence: what was caught is written, and the next dictation works"
}

# Quit while the key is down, and while a download is under way.
s_quit_midway() {
  local had part now i
  first_run_needs
  need_clips en-10s

  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  wait_loaded
  board_set earlier
  app "wav $SPEECH/en-10s.wav" >/dev/null
  app down >/dev/null
  sleep 2
  [ "$(state recording)" != - ] || fail "not recording when Quit is asked for"
  if breaking; then
    app up >/dev/null
  fi
  quit_timed
  metric quit_while_recording_ms "$QUIT_MS"
  [ "$QUIT_MS" -le 3000 ] || problem "Quit while recording took $QUIT_MS ms"
  [ "$(board_get)" = earlier ] || problem "a recording that was not finished ended up on the clipboard"

  printf '8000000\n' >"$SERVED/rate"
  new_app_folder --empty
  downloading
  english_alone
  app "setup download" >/dev/null
  # Well into the language itself.
  for i in $(seq 300); do
    had=$(setup_state download | sed -n 's|^running \([0-9]*\)/.*|\1|p')
    [ "${had:-0}" -ge 16000000 ] && break
    sleep 0.1
  done
  [ "${had:-0}" -ge 16000000 ] || fail "the download did not get under way: $(setup_state download)"
  quit_timed
  metric quit_while_downloading_ms "$QUIT_MS"
  [ "$QUIT_MS" -le 3000 ] || problem "Quit while downloading took $QUIT_MS ms"
  part=$(stat -f %z "$E2E"/models/*.part 2>/dev/null | head -n 1)
  [ "${part:-0}" -ge 8000000 ] || fail "nothing of the language was kept at Quit: ${part:-0} bytes"

  # The next start carries on from there.
  printf '4000000\n' >"$SERVED/rate"
  if breaking; then : >"$SERVED/fail"; fi
  downloading
  english_alone
  app "setup download" >/dev/null
  for i in $(seq 100); do
    now=$(setup_state download | sed -n 's|^running \([0-9]*\)/.*|\1|p')
    [ -n "$now" ] && [ "$now" -gt 0 ] && break
    sleep 0.1
  done
  [ "${now:-0}" -ge "$part" ] || problem "after Quit the download did not carry on: ${now:-0} of $part bytes kept"
  if wait_download finished 60; then
    wait_loaded en
  else
    problem "the download did not finish after Quit: $(setup_state download)"
  fi
  stop_app
  _board release "$BOARD"
  verdict 2
  ok "Quit while recording drops it and is at once; Quit while downloading keeps what arrived and carries on"
}

# cpu_seconds <pid>: processor time used so far.
cpu_seconds() {
  ps -o time= -p "$1" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; print s }'
}

# footprint_of <pid> <line>: that line of the footprint tool, in 10^6 bytes.
footprint_of() {
  /usr/bin/footprint -p "$1" 2>/dev/null |
    awk -v want="$2:" '$1 == want { f = $2; if ($3 == "KB") f *= 1024; else if ($3 == "MB") f *= 1048576; else if ($3 == "GB") f *= 1073741824; printf "%.1f\n", f / 1000000; exit }'
}
footprint_mb() { footprint_of "$1" phys_footprint; }
footprint_peak_mb() { footprint_of "$1" phys_footprint_peak; }

# Idle for a minute, and memory at rest and after a dictation.
s_idle() {
  local before after cpu seconds=60 end
  need_app
  BOARD=dev.dhvani.test.idle.$$
  new_app_folder
  start_app DHVANI_E2E_BOARD="$BOARD"
  wait_loaded
  app "setup closed" >/dev/null
  wait_for wake false
  sleep 3
  before=$(cpu_seconds "$APP_PID")
  if breaking; then
    # Not idle: asked again and again.
    seconds=15
    end=$((SECONDS + seconds))
    while [ "$SECONDS" -lt "$end" ]; do app state >/dev/null; done
  else
    sleep "$seconds"
  fi
  after=$(cpu_seconds "$APP_PID")
  [ "$(state wake)" = false ] || fail "an idle app has a timer"
  cpu=$(awk -v a="$after" -v b="$before" -v s="$seconds" 'BEGIN { printf "%.3f", (a - b) * 100 / s }')
  stop_app
  _board release "$BOARD"
  within_budget idle_cpu_percent "$cpu" 0.5 "% of one core"
}

# Memory at rest and at its highest, after long dictations in Telugu and Hindi: real speech, since made voices
# need less. The app is opened as a person opens it, so that it gets what its Info.plist sets and does not
# start itself again.
s_memory() {
  local sets pair lang rest peak bundle before
  need_app
  need_clips en-10s
  sets=$DHVANI_CACHE/testsets/fleurs/data
  [ -d "$sets" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
  BOARD=dev.dhvani.test.memory.$$
  new_app_folder
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani --features e2e) >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "bundling failed"; }
  bundle=$CHECK_TMP/Dhvani.app
  cp -R "$DHVANI_ROOT/target/Dhvani.app" "$bundle"
  if breaking; then
    # Without what the Info.plist sets, macOS keeps freed blocks and the app, opened by it, cannot turn that off.
    /usr/libexec/PlistBuddy -c 'Delete :LSEnvironment' "$bundle/Contents/Info.plist" || die "no LSEnvironment"
    codesign --force --sign - "$bundle" >/dev/null 2>&1 || die "the spoiled copy could not be signed"
  fi
  open_bundle "$bundle" -n -g --env DHVANI_E2E_DIR="$E2E" --env DHVANI_E2E_BOARD="$BOARD" \
    --stdout "$E2E/stdout" --stderr "$E2E/stderr" || die "open failed"
  wait_socket
  APP_PID=$(app pid)
  STARTED="$STARTED $APP_PID"
  app "pace fast" >/dev/null
  wait_loaded
  # 1: macOS gave it what the Info.plist sets. So a high reading can be told from one where it did not.
  metric cache_off "$(grep -c 'cache off:' "$E2E/logs/dhvani.log" || true)"
  sleep 3
  rest=$(footprint_mb "$APP_PID")
  for pair in te:te_in:Telugu hi:hi_in:Devanagari; do
    lang=${pair%%:*}
    /usr/bin/perl "$DHVANI_CHECKS/engine/lib/join.pl" "$sets/$(printf '%s' "$pair" | cut -d: -f2)" 60 \
      "$CHECK_TMP/$lang.wav" || die "cannot join 60 s of $lang"
    before=$(state finished)
    app "wav $CHECK_TMP/$lang.wav" >/dev/null
    press_and_release
    wait_for finished $((before + 1)) 60
    # That it was written, and in its own letters. The words are not printed.
    board_get | /usr/bin/perl -CSD -e "local \$/; my \$n = () = <STDIN> =~ /\\p{${pair##*:}}/g; exit(\$n > 100 ? 0 : 1)" ||
      fail "60 s of $lang did not come out as ${pair##*:} text: $(state outcome), $(state chars) characters"
    metric "peak_mb_after_${lang}_60s" "$(footprint_peak_mb "$APP_PID")"
  done
  before=$(state finished)
  app "wav $SPEECH/en-10s.wav" >/dev/null
  press_and_release
  wait_for finished $((before + 1)) 30
  peak=$(footprint_peak_mb "$APP_PID")
  app quit >/dev/null
  gone "$APP_PID" || fail "the app did not quit"
  _board release "$BOARD"
  # Leave the real app where the next step looks for it.
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani) >"$CHECK_TMP/bundle" 2>&1 || die "bundling the app again failed"
  [ -n "$rest" ] && [ -n "$peak" ] || blocked "the footprint tool gave no numbers"
  metric memory_at_rest_mb "$rest"
  awk -v m="$rest" 'BEGIN { exit !(m >= 90) }' || die "only $rest MB at rest: the languages are not loaded"
  within_budget memory_peak_mb "$peak" 250 MB
}

# ---- the real settings window --------------------------------------------------

# macOS does not bring an app forward over somebody who is typing or clicking, so what needs the front waits for
# a pause, and a window left behind while the Mac was in use is blocked, not failed.
idle_s() { ioreg -c IOHIDSystem | awk -F'= ' '/HIDIdleTime/ {printf "%d\n", $2 / 1e9; exit}'; }

wait_for_a_pause() {
  local i
  for i in $(seq 60); do
    [ "$(idle_s)" -ge 15 ] && return 0
    sleep 5
  done
  blocked "the Mac is in use, and macOS keeps a window behind somebody who is working"
}

came_to_front() {
  settings_wait front true && return 0
  [ "$(idle_s)" -ge 8 ] || blocked "the Mac was used just now, so macOS may have kept the window behind"
  return 1
}

# settings_app <name=value>...: the bundle with the real settings window, started with open in the background, as
# a person's Mac starts it. The setup is marked finished first when DONE=1.
settings_app() {
  local args=() pair
  for pair in "$@"; do args+=(--env "$pair"); done
  rm -f "$E2E/s.sock"
  open_bundle "$SETTINGS_APP" -n -g --env DHVANI_E2E_DIR="$E2E" --env DHVANI_E2E_BOARD="$BOARD" \
    --env DHVANI_E2E_REAL_SETTINGS=1 ${args[@]+"${args[@]}"} \
    --stdout "$E2E/stdout" --stderr "$E2E/stderr" || die "open failed"
  wait_socket
  APP_PID=$(app pid)
  STARTED="$STARTED $APP_PID"
}

quit_settings_app() {
  app quit >/dev/null
  gone "$APP_PID" || fail "the app did not quit"
  APP_PID=""
}

# A copy of the test build, so that another check cannot swap it while it runs, and a folder with the setup
# finished.
need_test_bundle() {
  need_mac
  need_workspace
  make_tmp
  local other
  for other in $(pgrep -x Dhvani || true); do
    blocked "a Dhvani is running (process $other); quit it first"
  done
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani --features e2e) >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "bundling failed"; }
  SETTINGS_APP=$CHECK_TMP/Dhvani.app
  cp -R "$DHVANI_ROOT/target/Dhvani.app" "$SETTINGS_APP"
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani) >"$CHECK_TMP/bundle" 2>&1 || die "bundling the app again failed"
  new_app_folder
}

# The same with the setup marked finished.
need_settings_app() {
  need_test_bundle
  settings_app
  app "setup done" >/dev/null
  quit_settings_app
}

# Opened again, the settings come to the front, and Command with comma, W and Q do what they do in any app.
s_settings_reopen() {
  BOARD=dev.dhvani.test.reopen.$$
  need_settings_app
  if breaking; then
    settings_app DHVANI_E2E_NO_MENU=1
  else
    settings_app
  fi
  [ "$(settings_state open)" = false ] || fail "a start at login with the setup finished opened the settings"
  wait_for_a_pause
  # Without -g: opening it from the Finder brings an app to the front.
  breaking || open "$SETTINGS_APP" || die "opening it again failed"
  settings_wait open true || problem "opened again, the app showed no settings"
  if breaking; then
    app "choose settings" >/dev/null
    app "settings order-back" >/dev/null
  fi
  came_to_front || problem "the settings window is not the one typed into"
  app "settings press w" >/dev/null
  settings_wait open false || problem "Command W did not close the window"
  app "settings press ," >/dev/null
  { settings_wait open true && came_to_front; } || problem "Command comma did not bring the settings"
  app "settings press q" >/dev/null
  if gone "$APP_PID"; then
    APP_PID=""
  else
    problem "Command Q did not quit"
    quit_settings_app
  fi
  _board release "$BOARD"
  verdict 5
  ok "opened again, the settings are in front; Command W closes them, comma opens them and Q quits"
}

# A start with the setup finished shows the settings, unless macOS started the app at login, or Open at Login is
# on and the login is so fresh that it must have, whether or not macOS said so.
s_settings_start() {
  BOARD=dev.dhvani.test.start.$$
  need_settings_app
  # The plain start is one a person makes, so the app is opened to the front.
  local plain=(DHVANI_E2E_PLAIN_START=1) marked=() since=30
  if breaking; then
    # Each half spoiled: the plain start is left as the login's, the login's is made plain, and the login that
    # was not marked is an old one.
    plain=()
    marked=(DHVANI_E2E_PLAIN_START=1)
    since=3600
  fi
  wait_for_a_pause
  rm -f "$E2E/s.sock"
  open_bundle "$SETTINGS_APP" -n --env DHVANI_E2E_DIR="$E2E" --env DHVANI_E2E_BOARD="$BOARD" \
    --env DHVANI_E2E_REAL_SETTINGS=1 ${plain[@]+--env "${plain[0]}"} \
    --stdout "$E2E/stdout" --stderr "$E2E/stderr" || die "open failed"
  wait_socket
  APP_PID=$(app pid)
  STARTED="$STARTED $APP_PID"
  { settings_wait open true && came_to_front; } || problem "a plain start did not show the settings in front"
  quit_settings_app
  settings_app ${marked[@]+"${marked[@]}"}
  wait_loaded
  [ "$(settings_state open)" = false ] || problem "a start at login opened the settings"
  [ "$(setup_state open)" = false ] || fail "a start at login opened the setup"
  quit_settings_app
  settings_app DHVANI_E2E_PLAIN_START=1 DHVANI_E2E_LOGIN_ON=1 DHVANI_E2E_SINCE_LOGIN="$since"
  wait_loaded
  [ "$(settings_state open)" = false ] ||
    problem "half a minute after logging in, with Open at Login on, an unmarked start opened the settings"
  quit_settings_app
  _board release "$BOARD"
  verdict 3
  ok "a plain start shows the settings in front; a start at login, marked or just after one, shows nothing"
}

# With the settings window in front, what is said lands in its box and nowhere else.
s_settings_try() {
  need_testpad_and_app
  need_clips en-1
  BOARD=dev.dhvani.test.try.$$
  need_settings_app
  start_testpad try
  # From this shell, so that it may type into testpad: a box that took nothing would leave testpad empty anyway
  # if the app could not type at all.
  start_app DHVANI_E2E_BOARD="$BOARD" DHVANI_E2E_TARGET="$PAD_PID" DHVANI_E2E_REAL_SETTINGS=1
  app "pace fast" >/dev/null
  wait_loaded
  wait_for_a_pause
  app "choose settings" >/dev/null
  came_to_front || fail "the settings window is not the one typed into"
  if breaking; then
    app "settings press w" >/dev/null
    settings_wait open false || die "the window did not close"
  fi
  dictate en-1
  sleep 1
  [ "$(settings_state try_chars)" -gt 0 ] 2>/dev/null || problem "what was said did not land in the box"
  [ -z "$(cat "$PAD_TEXT" 2>/dev/null)" ] || problem "what was said was typed into testpad as well"
  stop_app
  _board release "$BOARD"
  verdict 2
  ok "with the settings in front, what is said lands in the box and not in testpad"
}

# Memory with the settings window open and in front, where what is said lands in its box: after 60 s of Telugu
# and of Hindi, and one more dictation that draws the window again. And the processor while it just stays open.
s_settings_memory() {
  local sets pair lang rest peak before after cpu seconds=30
  need_clips en-10s
  sets=$DHVANI_CACHE/testsets/fleurs/data
  [ -d "$sets" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
  BOARD=dev.dhvani.test.window.$$
  need_settings_app
  if breaking; then
    # As in s_memory: without what the Info.plist sets, the app keeps every block it has freed.
    /usr/libexec/PlistBuddy -c 'Delete :LSEnvironment' "$SETTINGS_APP/Contents/Info.plist" || die "no LSEnvironment"
    codesign --force --sign - "$SETTINGS_APP" >/dev/null 2>&1 || die "the spoiled copy could not be signed"
  fi
  : >"$E2E/logs/dhvani.log" || die "no log"
  settings_app
  app "pace fast" >/dev/null
  wait_loaded
  metric cache_off "$(grep -c 'cache off:' "$E2E/logs/dhvani.log" || true)"
  wait_for_a_pause
  app "choose settings" >/dev/null
  came_to_front || fail "the settings window is not the one typed into"
  sleep 3
  rest=$(footprint_mb "$APP_PID")
  for pair in te:te_in hi:hi_in; do
    lang=${pair%%:*}
    /usr/bin/perl "$DHVANI_CHECKS/engine/lib/join.pl" "$sets/${pair##*:}" 60 "$CHECK_TMP/$lang.wav" ||
      die "cannot join 60 s of $lang"
    before=$(state finished)
    app "wav $CHECK_TMP/$lang.wav" >/dev/null
    press_and_release
    wait_for finished $((before + 1)) 60
    [ "$(settings_state try_chars)" -gt 100 ] 2>/dev/null ||
      fail "60 s of $lang did not land in the box: $(state outcome), $(settings_state try_chars) characters there"
    metric "window_peak_mb_after_${lang}_60s" "$(footprint_peak_mb "$APP_PID")"
  done
  before=$(state finished)
  app "wav $SPEECH/en-10s.wav" >/dev/null
  press_and_release
  wait_for finished $((before + 1)) 30
  [ "$(settings_state open)" = true ] || fail "the window closed during the dictations"
  peak=$(footprint_peak_mb "$APP_PID")
  sleep 3
  before=$(cpu_seconds "$APP_PID")
  sleep "$seconds"
  after=$(cpu_seconds "$APP_PID")
  cpu=$(awk -v a="$after" -v b="$before" -v s="$seconds" 'BEGIN { printf "%.3f", (a - b) * 100 / s }')
  quit_settings_app
  _board release "$BOARD"
  [ -n "$rest" ] && [ -n "$peak" ] || blocked "the footprint tool gave no numbers"
  metric window_open_mb "$rest"
  awk -v m="$rest" 'BEGIN { exit !(m >= 90) }' || die "only $rest MB at rest: the languages are not loaded"
  within_budget window_open_idle_cpu_percent "$cpu" 0.5 "% of one core"
  within_budget window_peak_mb "$peak" 250 MB
}

# ---- the real setup window -----------------------------------------------------

# guide_wait <key> <value>: within 5 s.
guide_wait() {
  local i
  for i in $(seq 50); do
    [ "$(setup_state "$1")" = "$2" ] && return 0
    sleep 0.1
  done
  return 1
}

# With the first-words page of the setup window open and 60 s of Telugu and of Hindi spoken into its box.
s_guide_memory() {
  local sets pair lang rest peak before after cpu seconds=30 shut left
  need_clips en-10s
  sets=$DHVANI_CACHE/testsets/fleurs/data
  [ -d "$sets" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
  BOARD=dev.dhvani.test.guide.$$
  need_test_bundle
  if breaking; then
    # As in s_memory: without what the Info.plist sets, the app keeps every block it has freed.
    /usr/libexec/PlistBuddy -c 'Delete :LSEnvironment' "$SETTINGS_APP/Contents/Info.plist" || die "no LSEnvironment"
    codesign --force --sign - "$SETTINGS_APP" >/dev/null 2>&1 || die "the spoiled copy could not be signed"
  fi
  wait_for_a_pause
  rm -f "$E2E/s.sock"
  # Opened by hand for the first time, with the languages there and the microphone still to be allowed; without
  # -g, as a person opens it. Allowed and gone on from, the page is the first words.
  open_bundle "$SETTINGS_APP" -n --env DHVANI_E2E_DIR="$E2E" --env DHVANI_E2E_BOARD="$BOARD" \
    --env DHVANI_E2E_REAL_SETUP=1 --env DHVANI_E2E_PLAIN_START=1 --env DHVANI_E2E_PERM=microphone=notasked \
    --stdout "$E2E/stdout" --stderr "$E2E/stderr" || die "open failed"
  wait_socket
  APP_PID=$(app pid)
  STARTED="$STARTED $APP_PID"
  app "pace fast" >/dev/null
  wait_loaded
  metric cache_off "$(grep -c 'cache off:' "$E2E/logs/dhvani.log" || true)"
  guide_wait step Microphone || fail "the window did not open at the microphone: $(setup_state step)"
  app "perm microphone allowed" >/dev/null
  app "setup continue" >/dev/null
  guide_wait step FirstWords || fail "the window did not go on to the first words: $(setup_state step)"
  guide_wait front true || {
    [ "$(idle_s)" -ge 8 ] || blocked "the Mac was used just now, so macOS may have kept the window behind"
    fail "the setup window is not the one typed into"
  }
  sleep 3
  rest=$(footprint_mb "$APP_PID")
  for pair in te:te_in hi:hi_in; do
    lang=${pair%%:*}
    /usr/bin/perl "$DHVANI_CHECKS/engine/lib/join.pl" "$sets/${pair##*:}" 60 "$CHECK_TMP/$lang.wav" ||
      die "cannot join 60 s of $lang"
    before=$(state finished)
    app "wav $CHECK_TMP/$lang.wav" >/dev/null
    press_and_release
    wait_for finished $((before + 1)) 60
    [ "$(setup_state practice_chars)" -gt 100 ] 2>/dev/null ||
      fail "60 s of $lang did not land in the box: $(state outcome), $(setup_state practice_chars) characters there"
    metric "page_peak_mb_after_${lang}_60s" "$(footprint_peak_mb "$APP_PID")"
  done
  before=$(state finished)
  app "wav $SPEECH/en-10s.wav" >/dev/null
  press_and_release
  wait_for finished $((before + 1)) 30
  [ "$(setup_state step)" = FirstWords ] || fail "the page was left during the dictations: $(setup_state step)"
  peak=$(footprint_peak_mb "$APP_PID")
  sleep 3
  before=$(cpu_seconds "$APP_PID")
  sleep "$seconds"
  after=$(cpu_seconds "$APP_PID")
  cpu=$(awk -v a="$after" -v b="$before" -v s="$seconds" 'BEGIN { printf "%.3f", (a - b) * 100 / s }')
  app "setup closed" >/dev/null
  sleep 4
  shut=$(footprint_mb "$APP_PID")
  quit_settings_app
  _board release "$BOARD"
  [ -n "$rest" ] && [ -n "$peak" ] && [ -n "$shut" ] || blocked "the footprint tool gave no numbers"
  metric page_open_mb "$rest"
  awk -v m="$rest" 'BEGIN { exit !(m >= 90) }' || die "only $rest MB at rest: the languages are not loaded"
  metric page_closed_mb "$shut"
  within_budget page_open_idle_cpu_percent "$cpu" 0.5 "% of one core"
  within_budget page_peak_mb "$peak" 250 MB
  # What closing does not give back, over what the page weighed before anything was said on it: the limit
  # app/68 puts on the window.
  left=$(awk -v a="$shut" -v b="$rest" 'BEGIN { printf "%.1f", (a > b) ? a - b : 0 }')
  within_budget page_left_after_closing_mb "$left" 25 MB
}

# Started by macOS, the app has only its own permissions: it pastes if it may, and otherwise types nothing and
# leaves the text on the clipboard.
s_own_permission() {
  local expect target i may
  need_testpad_and_app
  need_clips en-1
  app_may_paste
  may=$APP_MAY
  expect=$(expect_of en-1)
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani --features e2e) >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "bundling failed"; }
  start_testpad own
  target=$PAD_PID
  if breaking; then target=1; fi
  new_app_folder
  # Started with open, so that macOS answers for the app and not for this shell.
  open_bundle "$DHVANI_ROOT/target/Dhvani.app" -n -g --env DHVANI_E2E_DIR="$E2E" \
    --env DHVANI_E2E_BOARD="$BOARD" --env DHVANI_E2E_TARGET="$target" \
    --stdout "$E2E/stdout" --stderr "$E2E/stderr" || die "open failed"
  wait_socket
  APP_PID=$(app pid)
  STARTED="$STARTED $APP_PID"
  app "pace fast" >/dev/null
  wait_loaded
  board_set earlier
  dictate en-1
  if [ "$may" = yes ]; then
    pad_holds_text "$expect"
    [ "$(state outcome)" = pasted ] || fail "outcome: $(state outcome)"
  else
    [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "" ] || fail "typed without its own permission"
    [ "$(state outcome)" = "on clipboard: not allowed" ] || fail "outcome: $(state outcome)"
    board_holds "$expect"
  fi
  [ -z "$(app asked)" ] || fail "the app asked for a permission by itself"
  app quit >/dev/null
  for i in $(seq 100); do kill -0 "$APP_PID" 2>/dev/null || break; sleep 0.1; done
  kill -0 "$APP_PID" 2>/dev/null && fail "the app did not quit"
  _board release "$BOARD"
  # Leave the real app where the next step looks for it.
  (cd "$DHVANI_ROOT" && scripts/bundle-mac.sh dhvani) >"$CHECK_TMP/bundle" 2>&1 || die "bundling the app again failed"
  if [ "$may" = yes ]; then
    ok "started with open, the app pasted into testpad with its own permission and asked for nothing"
  else
    ok "started with open, without permission to paste, the app typed nothing, kept the text and asked for nothing"
  fi
}

# -------------------------------------------------------------------------------

run() {
  case $1 in
    guard) s_guard ;;
    words) s_words ;;
    settings) s_settings ;;
    setup) s_setup ;;
    setup-until-done) s_setup_until_done ;;
    switches) s_switches ;;
    log) s_log ;;
    controls) s_controls ;;
    size) s_size ;;
    languages) s_languages ;;
    quick) s_quick ;;
    double-tap) s_double_tap ;;
    esc) s_esc ;;
    silence) s_silence ;;
    refused) s_refused ;;
    user-copies) s_user_copies ;;
    fifty) s_fifty ;;
    quit) s_quit ;;
    idle) s_idle ;;
    memory) s_memory ;;
    soak) s_soak ;;
    offline) s_offline ;;
    disk-full) s_disk_full ;;
    second-copy) s_second_copy ;;
    pulled) s_pulled ;;
    quit-midway) s_quit_midway ;;
    own-permission) s_own_permission ;;
    opened-again) s_opened_again ;;
    settings-reopen) s_settings_reopen ;;
    settings-start) s_settings_start ;;
    settings-try) s_settings_try ;;
    settings-memory) s_settings_memory ;;
    guide-memory) s_guide_memory ;;
    *) die "no scenario $1; see the top of this script" ;;
  esac
}

[ $# -gt 0 ] || die "usage: scripts/e2e-mac.sh <scenario>... | all | list"
if [ "$1" = list ]; then
  echo "$ALL"
  exit 0
fi
if [ "$1" = all ]; then
  overall=0
  for name in $ALL; do
    status=0
    "$0" "$name" || status=$?
    echo "== $name: $status"
    if [ "$status" = 77 ]; then
      [ "$overall" = 0 ] && overall=77
    elif [ "$status" != 0 ]; then
      overall=1
    fi
  done
  exit "$overall"
fi
# One session at a time may have testpad on the screen (plan/05-verification.md).
case " $SHARE_THE_SCREEN " in
  *" $1 "*)
    if [ -z "${DHVANI_APP_LOCKED:-}" ]; then
      mkdir -p "$DHVANI_CACHE"
      status=0
      DHVANI_APP_LOCKED=1 lockf -k -t 300 "$DHVANI_CACHE/app.lock" "$0" "$@" || status=$?
      [ "$status" = 75 ] && blocked "another session holds the screen"
      exit "$status"
    fi
    ;;
esac
for name in "$@"; do run "$name"; done
