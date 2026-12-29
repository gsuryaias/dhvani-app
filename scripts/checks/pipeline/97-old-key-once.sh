#!/bin/bash
# The test build started over the settings file of 0.2.0, as at a login: the key is Right Option, one line of the
# file has changed, and the settings window says so without taking the keyboard. Option+Shift+Space, picked again,
# stays at the next start.
# Prove: the mark is there before the first start; the mark is removed before the second.
# timeout: 900
#
# Nothing outside a temporary folder is read or written: the app gets a home folder of its own.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd -P)
# shellcheck source=../lib.sh
. "$HERE/../lib.sh"
# shellcheck source=../app/lib/mac.sh
. "$DHVANI_CHECKS/app/lib/mac.sh"

need_mac
need_workspace
command -v jq >/dev/null 2>&1 || blocked "jq is missing"
from=$(models_dir)
for file in $REQUIRED_MODELS; do
  need "$from/$file" "the language files are missing in the shared cache"
done
take_the_screen
make_tmp

fixture=$DHVANI_ROOT/crates/core/src/config/config-0.2.0.toml
[ -f "$fixture" ] || die "the settings file of 0.2.0 is missing from the tree"

# The helpers below are those of scripts/e2e-mac.sh, which cannot be sourced.

build_and_copy() {
  local built
  (cd "$DHVANI_ROOT" && cargo build --release -p dhvani-app --features e2e \
    --message-format=json-render-diagnostics) >"$CHECK_TMP/build.json" 2>"$CHECK_TMP/build.log" ||
    { tail -n 20 "$CHECK_TMP/build.log" >&2; fail "the app does not build"; }
  built=$(jq -r 'select(.reason == "compiler-artifact" and .target.name == "dhvani-app" and .executable != null) | .executable' \
    "$CHECK_TMP/build.json" | tail -n 1)
  [ -x "$built" ] || die "the build did not produce the app"
  cp -c "$built" "$APP_BIN" 2>/dev/null || cp "$built" "$APP_BIN"
}

# Both kinds of build write the same file, so one builds and takes what it built at a time.
APP_BIN=$CHECK_TMP/dhvani-app
mkdir -p "$DHVANI_ROOT/target"
exec 9>"$DHVANI_ROOT/target/app-build.lock"
/usr/bin/perl -e 'use Fcntl ":flock"; open(my $h, ">&=", 9) or die; flock($h, LOCK_EX) or die' || die "no build lock"
build_and_copy
exec 9>&-
/usr/bin/grep -q -a -F DHVANI_E2E_DIR "$APP_BIN" || die "this is not a test build"

app() {
  local out
  out=$(printf '%s\n' "$1" | nc -w 40 -U "$E2E/s.sock") || die "the app did not answer '$1'"
  case $out in
    *"error: "*) die "the app refused '$1': $out" ;;
    *ok) printf '%s' "$out" | sed '$d' ;;
    *) die "the app's answer to '$1' is cut short: $out" ;;
  esac
}
# value <key>: the value of one line of what was asked last, in $SEEN.
value() { printf '%s\n' "$SEEN" | sed -n "s/^$1=//p"; }

# A start as at a login, with the real settings window, which stays behind.
start_app() {
  local i
  rm -f "$E2E/s.sock"
  env HOME="$E2E/home" DHVANI_E2E_DIR="$E2E" DHVANI_E2E_SOURCE="$E2E/source" \
    DHVANI_E2E_BOARD="dev.dhvani.test.key.$$" DHVANI_E2E_REAL_SETTINGS=1 \
    "$APP_BIN" >"$E2E/stdout" 2>"$E2E/stderr" &
  APP_PID=$!
  STARTED="$STARTED $APP_PID"
  for i in $(seq 150); do
    [ -S "$E2E/s.sock" ] && return 0
    sleep 0.1
  done
  cat "$E2E/stderr" >&2 2>/dev/null
  fail "the app did not open its test socket"
}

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

# ---- the folder 0.2.0 left ----------------------------------------------------

# left_by_0_2_0 <folder>: sets E2E. What an install of 0.2.0 had after its setup was done: no mark for the key.
left_by_0_2_0() {
  local file
  E2E=$CHECK_TMP/$1
  mkdir -p "$E2E/home" "$E2E/models" "$E2E/support" "$E2E/source"
  cp "$fixture" "$E2E/support/config.toml"
  : >"$E2E/support/setup-done"
  : >"$E2E/support/instance.lock"
  : >"$E2E/support/open"
  for file in $REQUIRED_MODELS; do
    cp -c -p "$from/$file" "$E2E/models/" 2>/dev/null || cp -p "$from/$file" "$E2E/models/"
    [ -f "$from/$file.sha256" ] && cp -p "$from/$file.sha256" "$E2E/models/"
  done
}

PROBLEMS=""
problem() { PROBLEMS="${PROBLEMS:+$PROBLEMS; }$*"; }
# want <key> <value> <what is wrong otherwise>: a line of $SEEN.
want() {
  local got
  got=$(value "$1")
  [ "$got" = "$2" ] || problem "$3 ($1 is '$got', not '$2')"
}

# Waits for the person's languages to be loaded, after which the menu says "Ready".
ready() {
  local i
  for i in $(seq 300); do
    SEEN=$(app state)
    case $(value status) in Ready*) return 0 ;; esac
    sleep 0.1
  done
  problem "the app did not become ready: $(value status)"
}

# The lines of the settings file that are not those of 0.2.0, without the marks of diff.
changed_lines() { diff "$fixture" "$E2E/support/config.toml" | sed -n 's/^> //p'; }

NOTE="Your key is now Right Option. To go back, choose ⌥⇧Space under Key."
MENU_NOTE="Your key is now Right Option. To go back, choose ⌥⇧Space under Key in Settings."

# The first start, then the old key picked again, then the second start. [mark-first | mark-removed]
run() {
  local i menu
  PROBLEMS=""
  left_by_0_2_0 "${1:-whole}"
  [ "${1:-}" = mark-first ] && : >"$E2E/support/single-key"

  start_app
  ready
  want hotkey RightOption "the key was not changed"
  want status "Ready. Hold Right Option to talk" "the menu's first line is not as it should be"
  [ -f "$E2E/support/single-key" ] || problem "there is no mark"
  [ "$(changed_lines)" = 'hotkey = "RightOption"' ] ||
    problem "not exactly the key's line of the file changed: '$(changed_lines)'"
  for i in $(seq 50); do
    SEEN=$(app "settings state")
    [ "$(value open)" = true ] && break
    sleep 0.1
  done
  want open true "the settings window did not open"
  if [ "$(value open)" = true ]; then
    want front false "the settings window took the keyboard"
    want note "$NOTE" "the window does not say what changed"
    want key "Right Option" "the window shows another key"
  fi
  menu=$(app menu)
  printf '%s\n' "$menu" | grep -q -x -F "$MENU_NOTE (off)" || problem "the menu does not say what changed"
  SEEN=$(app "setup state")
  want open false "the setup ran again"

  app "settings key Alt+Shift+Space" >/dev/null
  SEEN=$(app state)
  want hotkey Alt+Shift+Space "the old key was not taken again"
  [ -z "$(changed_lines)" ] || problem "the file did not get the old key back: '$(changed_lines)'"
  SEEN=$(app "settings state")
  [ "$(value note)" = - ] || problem "the note stayed after the old key was picked: $(value note)"
  stop_app

  [ "${1:-}" = mark-removed ] && rm -f "$E2E/support/single-key"
  start_app
  ready
  want hotkey Alt+Shift+Space "the old key did not stay at the next start"
  [ -z "$(changed_lines)" ] || problem "the second start changed the file: '$(changed_lines)'"
  SEEN=$(app "settings state")
  want open false "the settings window opened again"
  menu=$(app menu)
  ! printf '%s\n' "$menu" | grep -q "Your key is now" || problem "the menu says it again"
  stop_app
}

if breaking; then
  run mark-first
  case $PROBLEMS in
    *"the key was not changed"*"the settings window did not open"*) first=$PROBLEMS ;;
    *)
      printf 'prove: a mark before the first start was not caught: %s\n' "${PROBLEMS:-nothing was wrong}"
      exit 0
      ;;
  esac
  run mark-removed
  case $PROBLEMS in
    *"the old key did not stay at the next start"*) ;;
    *)
      printf 'prove: a mark removed before the second start was not caught: %s\n' "${PROBLEMS:-nothing was wrong}"
      exit 0
      ;;
  esac
  fail "both spoils were caught. A mark before the first start: $first. A mark removed: $PROBLEMS"
fi

run
[ -z "$PROBLEMS" ] || fail "$PROBLEMS"
ok "over the files of 0.2.0 the key is Right Option, one line changed, said in a window that stays behind and in the menu; the old key, picked again, stays"
