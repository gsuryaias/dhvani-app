#!/bin/bash
# The app told to end by SIGTERM quits as it does from its menu: words only promised on the pasteboard are still
# there afterwards. The test build, a WAV file for the microphone, a pasteboard of its own and no app to paste
# into, so no key is sent anywhere.
# Prove: it gets SIGHUP instead, which nothing watches for, and the words die with it.
# timeout: 900
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

signal=TERM
breaking && signal=HUP
CLIP=$(clip en-1)
need "$CLIP" "the test speech is missing: run scripts/make-speech.sh"

# The test build, taken under the lock that the other app checks build under.
APP_BIN=$CHECK_TMP/dhvani-app
mkdir -p "$DHVANI_ROOT/target"
exec 9>"$DHVANI_ROOT/target/app-build.lock"
/usr/bin/perl -e 'use Fcntl ":flock"; open(my $h, ">&=", 9) or die; flock($h, LOCK_EX) or die' || die "no build lock"
(cd "$DHVANI_ROOT" && cargo build -q --release -p dhvani-app --features e2e) >"$CHECK_TMP/build.log" 2>&1 ||
  { tail -n 20 "$CHECK_TMP/build.log" >&2; fail "the app does not build"; }
cp "$(dirname "$(dirname "$(dirname "$HARNESS")")")/release/dhvani-app" "$APP_BIN" || die "no app was built"
exec 9>&-
# A build without the test controls would use the user's own folders and clipboard.
/usr/bin/grep -q -a -F DHVANI_E2E_DIR "$APP_BIN" || die "this is not a test build"

E2E=$CHECK_TMP/e2e
mkdir -p "$E2E/home" "$E2E/models"
for file in $REQUIRED_MODELS; do
  need "$(models_dir)/$file" "the language files are missing in the shared cache"
  cp -c -p "$(models_dir)/$file" "$E2E/models/" 2>/dev/null || cp -p "$(models_dir)/$file" "$E2E/models/"
  [ ! -f "$(models_dir)/$file.sha256" ] || cp -p "$(models_dir)/$file.sha256" "$E2E/models/"
done

board=dev.dhvani.test.sigterm.$$
env HOME="$E2E/home" DHVANI_E2E_DIR="$E2E" DHVANI_E2E_BOARD="$board" "$APP_BIN" >"$E2E/stdout" 2>"$E2E/stderr" &
pid=$!
STARTED="$STARTED $pid"
for _ in $(seq 150); do
  [ -S "$E2E/s.sock" ] && break
  sleep 0.1
done
[ -S "$E2E/s.sock" ] || fail "the app did not open its test socket: $(cat "$E2E/stderr")"

app() {
  local out
  out=$(printf '%s\n' "$1" | nc -w 40 -U "$E2E/s.sock") || die "the app did not answer '$1'"
  case $out in
    *"error: "*) die "the app refused '$1': $out" ;;
    *ok) printf '%s' "$out" | sed '$d' ;;
    *) die "the app's answer to '$1' is cut short: $out" ;;
  esac
}

# wait_for <key> <value> <seconds>
wait_for() {
  local got=""
  for _ in $(seq $(($3 * 10))); do
    got=$(app state | sed -n "s/^$1=//p")
    [ "$got" = "$2" ] && return 0
    sleep 0.1
  done
  fail "the app's $1 is '$got', not '$2', after $3 s"
}

wait_for loaded en,te,hi 60
app "wav $CLIP" >/dev/null
app down >/dev/null
sleep 0.45
app up >/dev/null
# It waits for the user's own paste for eight seconds, and until then it is only promised.
wait_for outcome "waiting: no app to paste into" 30
kill "-$signal" "$pid" || die "the app is gone"
for _ in $(seq 100); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
kill -0 "$pid" 2>/dev/null && fail "the app did not end in 10 s"
status=0
wait "$pid" || status=$?

"$HARNESS" left --board "$board" >"$CHECK_TMP/left" 2>&1 || die "the pasteboard cannot be looked at"
held=$(sed -n 's/^left: text=//p' "$CHECK_TMP/left")
[ "${#held}" -ge 5 ] || fail "the pasteboard holds '$held': the words are gone"
[ "$status" = 0 ] || fail "the app ended with status $status, not as from its menu"
ok "told to end, the app left the words on the pasteboard and ended with status 0"
