#!/bin/bash
# The test build started over the files 0.1.0 left: the person finds their settings and languages, nothing is
# downloaded or rewritten, and the right window opens, with the note that the setup was done kept and with it
# renamed, as at an install that is to show the guide again.
# Prove: a language pack left out; the note removed where it should be there. Each is caught in a run of its own.
# timeout: 900
#
# The test build keeps `models` beside `support`, so this does not show the real folders under ~/Library.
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

fixture=$DHVANI_ROOT/crates/core/src/config/config-0.1.0.toml
[ -f "$fixture" ] || die "the settings file of 0.1.0 is missing from the tree"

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

# start_app [NAME=value ...]
start_app() {
  local i
  rm -f "$E2E/s.sock"
  env HOME="$E2E/home" DHVANI_E2E_DIR="$E2E" DHVANI_E2E_SOURCE="$E2E/source" \
    DHVANI_E2E_BOARD="dev.dhvani.test.over.$$" "$@" "$APP_BIN" >"$E2E/stdout" 2>"$E2E/stderr" &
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

# ---- the folder 0.1.0 left ----------------------------------------------------

# left_by_0_1_0 <folder>: sets E2E. What an install of 0.1.0 had after its setup was done. The download source
# stays empty, so that anything asked of it is refused.
left_by_0_1_0() {
  local file
  E2E=$CHECK_TMP/$1
  mkdir -p "$E2E/home" "$E2E/models" "$E2E/support" "$E2E/source"
  cp "$fixture" "$E2E/support/config.toml"
  # An old time, so that a rewrite within the same second would show.
  touch -t 202601010000 "$E2E/support/config.toml"
  : >"$E2E/support/setup-done"
  : >"$E2E/support/instance.lock"
  : >"$E2E/support/open"
  for file in $REQUIRED_MODELS; do
    cp -c -p "$from/$file" "$E2E/models/" 2>/dev/null || cp -p "$from/$file" "$E2E/models/"
    [ -f "$from/$file.sha256" ] && cp -p "$from/$file.sha256" "$E2E/models/"
  done
}

# The person's settings and the files of the languages: names, sizes, times, and the settings' own words.
kept() {
  (cd "$E2E" && stat -f '%N %z %Fm' support/config.toml models/*)
  shasum -a 256 <"$E2E/support/config.toml"
}

PROBLEMS=""
problem() { PROBLEMS="${PROBLEMS:+$PROBLEMS; }$*"; }
# want <key> <value> <what is wrong otherwise>: a line of $SEEN.
want() {
  local got
  got=$(value "$1")
  [ "$got" = "$2" ] || problem "$3 ($1 is '$got', not '$2')"
}
# mine <languages line>: the person's three are ticked and on this Mac.
mine() {
  local code
  for code in te en hi; do
    case " $1 " in *" $code:ticked:ready "*) ;; *) return 1 ;; esac
  done
  [ "$(printf '%s\n' "$1" | tr ' ' '\n' | grep -c ':ticked:')" = 3 ]
}

# Waits for the person's languages to be loaded; the files are looked at before that.
their_languages_load() {
  local i
  for i in $(seq 300); do
    SEEN=$(app state)
    [ "$(value loaded)" = te,en,hi ] && break
    sleep 0.1
  done
  want loaded te,en,hi "not all of the person's languages loaded"
}

# same_files <before> : nothing was written, fetched or removed.
same_files() {
  [ "$(kept)" = "$1" ] || problem "the settings file or the language files changed"
}

# The note kept: a start a person makes shows the settings, with everything as they left it, and no setup.
# run_kept [leave-out-a-pack | no-note]
run_kept() {
  local before i
  PROBLEMS=""
  left_by_0_1_0 "kept-${1:-whole}"
  case ${1:-} in
    leave-out-a-pack) rm "$E2E/models/ta-te-kn-ml.tzf" "$E2E/models/ta-te-kn-ml.tzf.sha256" ;;
    no-note) rm "$E2E/support/setup-done" ;;
  esac
  before=$(kept)
  # Open at Login on, as the file says.
  start_app DHVANI_E2E_PLAIN_START=1 DHVANI_E2E_LOGIN_ON=1
  their_languages_load
  want languages te,en,hi "the languages are not the file's"
  want forced te "the language to listen for is not the file's"
  want hotkey Ctrl+Alt+Shift+D "the key is not the file's"
  for i in $(seq 50); do
    SEEN=$(app "settings state")
    [ "$(value open)" = true ] && break
    sleep 0.1
  done
  want open true "the settings window did not open"
  if [ "$(value open)" = true ]; then
    mine "$(value languages)" || problem "the settings show other languages: $(value languages)"
    want needs 0 "the settings ask something of the person"
    want listen "Telugu Only" "the settings show another language to listen for"
    want key "⌃ ⌥ ⇧ D" "the settings show another key"
    want remove_fillers off "leaving out um and uh came back on"
    want put_back off "putting back the clipboard came back on"
    # Two words and one replacement.
    want dictionary "3 words" "the dictionary is not the file's"
    want login on "Open at Login is not on"
  fi
  SEEN=$(app "setup state")
  want open false "the setup ran again"
  [ -f "$E2E/support/setup-done" ] || problem "the note that the setup was done is gone"
  stop_app
  same_files "$before"
}

# The note renamed: the setup shows itself, past the languages, with them ticked and nothing to fetch.
run_renamed() {
  local before i step
  PROBLEMS=""
  left_by_0_1_0 renamed
  mv "$E2E/support/setup-done" "$E2E/support/setup-done.0.1.0"
  before=$(kept)
  start_app DHVANI_E2E_PLAIN_START=1 DHVANI_E2E_LOGIN_ON=1
  their_languages_load
  want hotkey Ctrl+Alt+Shift+D "the key is not the file's"
  for i in $(seq 50); do
    SEEN=$(app "setup state")
    [ "$(value open)" = true ] && break
    sleep 0.1
  done
  want open true "the setup window did not open"
  if [ "$(value open)" = true ]; then
    step=$(value step)
    { [ -n "$step" ] && [ "$step" != Languages ]; } || problem "the setup opened at the languages"
    mine "$(value languages)" || problem "the setup shows other languages: $(value languages)"
    want bytes 0 "the setup wants to download"
    case $(value download) in
      not-started | finished) ;;
      *) problem "a download was begun: $(value download)" ;;
    esac
  fi
  SEEN=$(app "settings state")
  want open false "the settings opened as well as the setup"
  stop_app
  same_files "$before"
}

if breaking; then
  run_kept leave-out-a-pack
  case $PROBLEMS in
    *"not all of the person's languages loaded"*) pack=$PROBLEMS ;;
    *)
      printf 'prove: a pack left out was not caught: %s\n' "${PROBLEMS:-nothing was wrong}"
      exit 0
      ;;
  esac
  run_kept no-note
  case $PROBLEMS in
    *"the settings window did not open"*"the setup ran again"*) ;;
    *)
      printf 'prove: the note removed was not caught: %s\n' "${PROBLEMS:-nothing was wrong}"
      exit 0
      ;;
  esac
  fail "both spoils were caught. A pack left out: $pack. The note removed: $PROBLEMS"
fi

run_kept
[ -z "$PROBLEMS" ] || fail "with the note kept: $PROBLEMS"
run_renamed
[ -z "$PROBLEMS" ] || fail "with the note renamed: $PROBLEMS"
ok "over the files of 0.1.0 the settings, key and languages are kept and nothing is fetched or rewritten; the settings open, or with the note renamed the setup, past the languages"
