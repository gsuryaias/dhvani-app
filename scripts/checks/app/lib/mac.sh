# shellcheck shell=bash
# Shared by the Mac app checks (this folder is not a check). Source it after ../lib.sh.
#
# The checks that paste send their keys to a testpad that stays behind all other windows, through a pasteboard
# of their own. So they neither take the focus nor touch the clipboard.

STARTED=""
# The name of a key this check pressed and has not let go, as `dhvani-cli key --keys` takes it.
KEY_HELD=""
# Set just before a check presses its first key. From then on, however it ends, every modifier that macOS holds to be
# down is let go, as a keyboard's and in the session: KEY_HELD does not know of all, since the probe and the harness
# press keys of their own, some at a level that `dhvani-cli key up` does not reach.
PRESSES_KEYS=""

# Replaces lib.sh's, which make_tmp traps: programs a check started are stopped first.
_cleanup() {
  local pid
  # A key left down would upset the whole Mac. It has to be named: `key up` alone lets go of another one, and a
  # single key, Right Option, would stay down. In a subshell, since run_cli ends the script when it fails.
  [ -n "$KEY_HELD" ] && { (run_cli key up --keys "$KEY_HELD") >/dev/null 2>&1 || true; }
  # One that has already ended must not turn a passed check into a failed one.
  for pid in $STARTED; do
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
    # testpad is started by the system and is no child of ours, so `wait` returns at once. While it lives it
    # may still write into the folder that is removed below.
    for _ in $(seq 50); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
  done
  # After them: each lets go of its own as it ends.
  [ -z "$PRESSES_KEYS" ] || "$HARNESS" let-go >/dev/null 2>&1 || true
  [ -n "$CHECK_TMP" ] && rm -rf "$CHECK_TMP"
  [ -n "$SPOIL_DIR" ] && rm -rf "$SPOIL_DIR"
  return 0
}

need_mac() {
  [ "$(uname)" = Darwin ] || blocked "this check needs a Mac"
}

# Sets HARNESS (the driver of the Mac platform code) and builds it.
need_harness() {
  need_mac
  need_workspace
  make_tmp
  (cd "$DHVANI_ROOT" && cargo build -q -p dhvani-platform --example harness) >"$CHECK_TMP/build" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/build" >&2; fail "the harness does not build"; }
  HARNESS=$(cd "$DHVANI_ROOT" && cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug/examples/harness
  [ -x "$HARNESS" ] || die "the build did not produce the harness"
}

# bundle <testpad|dhvani> [bundle-mac.sh flags]: builds and signs one of the bundles.
bundle() {
  "$DHVANI_ROOT/scripts/bundle-mac.sh" "$@" --debug >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "bundling $1 failed"; }
}

# Blocked unless this shell may post key events: without that nothing can be sent to testpad.
need_posting() {
  "$HARNESS" report >"$CHECK_TMP/here" 2>&1 || die "the harness cannot report"
  grep -q '^post events: yes$' "$CHECK_TMP/here" ||
    blocked "the program running this may not post key events (allow it under System & App Protection Override)"
}

# Everything a paste check needs.
need_paste() {
  need_harness
  need_posting
  bundle testpad
}

# start_testpad <name> [testpad flags]: in the background. Sets PAD_PID, PAD_TEXT and BOARD.
start_testpad() {
  local name=$1 dir i
  shift
  dir=$CHECK_TMP/$name
  mkdir -p "$dir" || die "cannot make $dir"
  BOARD=dev.dhvani.test.$name.$$
  PAD_TEXT=$dir/pad.txt
  # -g leaves the focus where it is. -n so that no other testpad is taken for this one.
  open -n -g --stdout "$dir/pad.out" --stderr "$dir/pad.err" "$DHVANI_ROOT/target/Testpad.app" --args \
    --out "$PAD_TEXT" --background --pasteboard "$BOARD" --quit-after 200 "$@" || die "testpad did not start"
  PAD_PID=""
  for i in $(seq 100); do
    PAD_PID=$(sed -n 's/^ready pid=\([0-9]*\).*/\1/p' "$dir/pad.out" 2>/dev/null)
    [ -n "$PAD_PID" ] && break
    sleep 0.1
  done
  [ -n "$PAD_PID" ] || die "testpad was not ready in 10 s: $(cat "$dir/pad.err" 2>/dev/null)"
  STARTED="$STARTED $PAD_PID"
}

# paste_into_testpad <harness flags>: runs them; what it says is in $CHECK_TMP/paste.
paste_into_testpad() {
  "$HARNESS" paste --board "$BOARD" --pid "$PAD_PID" "$@" >"$CHECK_TMP/paste" 2>&1 ||
    { cat "$CHECK_TMP/paste" >&2; fail "the paste run did not finish"; }
}

# said <line>: the paste run printed exactly this.
said() {
  grep -qx "$1" "$CHECK_TMP/paste" || { cat "$CHECK_TMP/paste" >&2; fail "expected '$1'"; }
}

# outcome_at <id> <outcome>: the milliseconds at which text <id> got it; fails when it never did.
outcome_at() {
  local at
  at=$(sed -n "s/^\([0-9]*\) ms: $1 $2\$/\1/p" "$CHECK_TMP/paste" | head -n 1)
  [ -n "$at" ] || { cat "$CHECK_TMP/paste" >&2; fail "text $1 never got $2"; }
  printf '%s' "$at"
}

# main_thread_held <limit ms>: the longest the paste run held the main thread was under the limit; it is left in
# HELD. A slow figure on a busy machine says nothing about the code, so that is blocked, and so never passed. Four
# times the limit is more than a busy machine explains.
main_thread_held() {
  HELD=$(sed -n 's/^main thread held at most \([0-9]*\) ms$/\1/p' "$CHECK_TMP/paste")
  [ -n "$HELD" ] || die "the paste run did not say how long the thread was held"
  [ "$HELD" -lt "$1" ] && return 0
  [ "$HELD" -lt $(($1 * 4)) ] && require_quiet_machine
  fail "the main thread was held $HELD ms"
}

# testpad_holds <text>: exactly this is in the text box.
testpad_holds() {
  local got
  got=$(cat "$PAD_TEXT" 2>/dev/null)
  [ "$got" = "$1" ] || fail "testpad holds '$got', not '$1'"
}

# Never, in any paste check. Behind a locked screen nothing can come to the front, so then it shows nothing,
# and FOCUS says so for the check's last line.
FOCUS="testpad never in front"
focus_stayed() {
  said "testpad was ever in front: false"
  if grep -qx 'screen locked: yes' "$CHECK_TMP/here"; then
    FOCUS="focus not looked at: the screen is locked"
  fi
}

# left_behind <line...>: what the pasteboard holds once the run that pasted has ended, so that a promise, which
# dies with its process, cannot pass for text that stays. Needs `--keep-board` on the paste.
left_behind() {
  local line
  "$HARNESS" left --board "$BOARD" >"$CHECK_TMP/left" 2>&1 || die "the pasteboard cannot be looked at"
  for line in "$@"; do
    grep -qx "$line" "$CHECK_TMP/left" || { cat "$CHECK_TMP/left" >&2; fail "expected '$line'"; }
  done
}

# read_first [harness flags]: another program that reads the next dictation on BOARD. Sets READER.
read_first() {
  "$HARNESS" read --board "$BOARD" --seconds 14 "$@" >"$CHECK_TMP/reader" 2>&1 &
  READER=$!
  STARTED="$STARTED $READER"
  sleep 0.5
}

# idle_seconds: how long ago the keyboard or the mouse was last used. Keys posted by a program count too.
idle_seconds() {
  ioreg -c IOHIDSystem -r -d 1 -k HIDIdleTime | awk '/HIDIdleTime/ { print int($NF / 1000000000) }'
}

# Before a check presses a key: nobody at the Mac, and no Dhvani running that would hear Right Option as well.
need_nobody_here() {
  pgrep -x Dhvani >/dev/null 2>&1 && blocked "a Dhvani is running: every one of them hears Right Option"
  need_quiet
  local down
  down=$(modifiers_down)
  [ -n "$down" ] || die "the harness cannot tell which modifiers are down"
  [ "$down" = none ] || blocked "macOS holds $down to be down: press it once on the keyboard and let go"
}

# Command, Option, Control and Shift as macOS holds them: "none", or their names. Needs the harness.
modifiers_down() { "$HARNESS" report 2>/dev/null | sed -n 's/^modifiers down: //p'; }

# left_no_modifier <after what>: a step of a check left no key down. One left down stays down when the check has
# ended, and whatever the person types next is a shortcut.
left_no_modifier() {
  local down
  down=$(modifiers_down)
  [ "$down" = none ] || fail "${down:-an unknown key} is down after $1: press it once on the keyboard and let go"
}

# The keyboard and mouse untouched for 60 s. Asked again right before a check's first press: building and opening
# take long enough for somebody to come back. A key the check posts itself may count as use, so only before the first.
need_quiet() {
  local idle wanted=${DHVANI_MIN_IDLE:-60}
  idle=$(idle_seconds)
  is_number "$idle" || die "cannot tell how long the Mac has been idle"
  # The keys of the check before this one count as somebody's. When asked to press keys, wait that long once.
  if [ -n "${DHVANI_ATTENDED:-}" ] && [ "$idle" -lt "$wanted" ]; then
    sleep $((wanted - idle + 1))
    idle=$(idle_seconds)
    is_number "$idle" || die "cannot tell how long the Mac has been idle"
  fi
  [ "$idle" -ge "$wanted" ] || blocked "the keyboard or mouse was used $idle s ago: $wanted s of quiet are needed"
}

# keys_app: Dhvani.app around the harness, as a copy with a bundle id of its own, which macOS has never been
# asked about, so it has no Input Monitoring whatever Dhvani's own app was once allowed. Sets KEYS_APP.
keys_app() {
  bundle dhvani --example harness
  KEYS_APP=$CHECK_TMP/Keys.app
  cp -R "$DHVANI_ROOT/target/Dhvani.app" "$KEYS_APP" || die "cannot copy the app"
  /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier dev.dhvani.keytest' "$KEYS_APP/Contents/Info.plist" ||
    die "cannot give the copy its own id"
  xattr -cr "$KEYS_APP"
  codesign --force --sign - "$KEYS_APP" >"$CHECK_TMP/sign" 2>&1 || die "cannot sign the copy: $(cat "$CHECK_TMP/sign")"
}

# serve_keys <name> [harness flags]: opens the copy made by keys_app with `serve --watch`. Its output is SERVE.
serve_keys() {
  SERVE=$CHECK_TMP/$1
  shift
  open -n -g --stdout "$SERVE" --stderr "$SERVE.err" "$KEYS_APP" --args serve --watch "$@" ||
    die "the app did not start"
  for _ in $(seq 100); do
    grep -q '^serving ' "$SERVE" 2>/dev/null && break
    sleep 0.1
  done
  grep -q '^serving ' "$SERVE" || fail "the app did not take the key: $(cat "$SERVE.err" 2>/dev/null)"
  SERVE_PID=$(sed -n 's/^serving .* pid=\([0-9]*\)$/\1/p' "$SERVE")
  STARTED="$STARTED $SERVE_PID"
}

# testpad_in_front <name> <pasteboard> [testpad flags]: testpad as the app in front. Sets PAD_PID and PAD_TEXT.
testpad_in_front() {
  local dir=$CHECK_TMP/$1 board=$2
  shift 2
  mkdir -p "$dir" || die "cannot make $dir"
  PAD_TEXT=$dir/pad.txt
  open -n --stdout "$dir/pad.out" --stderr "$dir/pad.err" "$DHVANI_ROOT/target/Testpad.app" --args \
    --out "$PAD_TEXT" --pasteboard "$board" --quit-after 60 "$@" || die "testpad did not start"
  # It says so only once it is the app in front.
  for _ in $(seq 100); do
    grep -q '^ready pid=' "$dir/pad.out" 2>/dev/null && break
    sleep 0.1
  done
  PAD_PID=$(sed -n 's/^ready pid=\([0-9]*\).*/\1/p' "$dir/pad.out")
  [ -n "$PAD_PID" ] || die "testpad did not come to the front"
  STARTED="$STARTED $PAD_PID"
}

# Call first in a check that registers keys or shows something: one session at a time may, so the check runs
# again under the lock and this run ends with its verdict.
take_the_screen() {
  local status=0
  [ -n "${DHVANI_APP_LOCKED:-}" ] && return 0
  mkdir -p "$DHVANI_CACHE" || die "cannot make the cache folder"
  DHVANI_APP_LOCKED=1 lockf -k -t 120 "$DHVANI_CACHE/app.lock" "$0" || status=$?
  [ "$status" = 75 ] && blocked "another session holds the screen"
  exit "$status"
}

# app_may_paste: builds Dhvani.app around the harness, asks it what it may do, and sets APP_MAY to yes or no.
# Only the app, started by macOS, can say.
app_may_paste() {
  bundle dhvani --example harness
  "$HARNESS" report >"$CHECK_TMP/here" 2>&1 || die "the harness cannot report"
  need_cli
  run_cli doctor --app >"$CHECK_TMP/doctor"
  APP_MAY=$(sed -n 's/^paste into testpad: //p' "$CHECK_TMP/doctor")
  { [ "$APP_MAY" = yes ] || [ "$APP_MAY" = no ]; } || die "the app's report has no answer: $(cat "$CHECK_TMP/doctor")"
}
