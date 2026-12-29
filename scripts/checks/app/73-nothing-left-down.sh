#!/bin/bash
# No way of ending a test tool leaves a key down: told to end by SIGTERM, SIGINT or SIGHUP it lets go of what it holds
# and then ends by that signal, and on a return and on a panic the key goes up as well. And a second SIGTERM to the
# app, whose main thread is stuck, lets go before it ends it. The key here is a Command that only the holder's own
# process hears of, so nothing reaches the Mac and no window opens.
# Prove: the key is held unguarded.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

unguarded=""
breaking && unguarded=--unguarded
problems=""

for ending in TERM:143 INT:130 HUP:129; do
  signal=${ending%:*}
  # shellcheck disable=SC2086
  "$HARNESS" hold $unguarded >"$CHECK_TMP/$signal" 2>&1 &
  pid=$!
  STARTED="$STARTED $pid"
  for _ in $(seq 100); do
    grep -qx holding "$CHECK_TMP/$signal" && break
    sleep 0.05
  done
  grep -qx holding "$CHECK_TMP/$signal" || die "the run held nothing: $(cat "$CHECK_TMP/$signal")"
  kill "-$signal" "$pid" || die "the run is gone"
  status=0
  wait "$pid" 2>/dev/null || status=$?
  [ "$status" = "${ending#*:}" ] || problems="$problems SIG$signal ended it with status $status, not ${ending#*:};"
  grep -qx 'let go of 1' "$CHECK_TMP/$signal" || problems="$problems SIG$signal left the key down;"
done

# As the app takes it: the first SIGTERM is for its main thread, which here never turns. The second does not wait.
"$HARNESS" hold --as-the-app $unguarded >"$CHECK_TMP/twice" 2>&1 &
pid=$!
STARTED="$STARTED $pid"
for _ in $(seq 100); do
  grep -qx holding "$CHECK_TMP/twice" && break
  sleep 0.05
done
grep -qx holding "$CHECK_TMP/twice" || die "the run held nothing: $(cat "$CHECK_TMP/twice")"
kill -TERM "$pid" || die "the run is gone"
sleep 0.5
kill -0 "$pid" 2>/dev/null || die "the first SIGTERM ended it, as it must not: $(cat "$CHECK_TMP/twice")"
kill -TERM "$pid" || die "the run is gone"
status=0
wait "$pid" 2>/dev/null || status=$?
[ "$status" = 143 ] || problems="$problems the second SIGTERM ended the stuck app with status $status, not 143;"
grep -qx 'let go of 1' "$CHECK_TMP/twice" || problems="$problems the stuck app left the key down;"

for end in return panic; do
  status=0
  # shellcheck disable=SC2086
  "$HARNESS" hold --end "$end" $unguarded >"$CHECK_TMP/$end" 2>&1 || status=$?
  [ "$status" = 0 ] || die "the run broke: $(cat "$CHECK_TMP/$end")"
  grep -qx 'still held: 0' "$CHECK_TMP/$end" || problems="$problems a $end left the key down;"
done
grep -qx 'panicked: true' "$CHECK_TMP/panic" || die "nothing panicked: $(cat "$CHECK_TMP/panic")"

if breaking; then
  for way in SIGTERM SIGINT SIGHUP "stuck app" return panic; do
    case $problems in
      *"$way left the key down"*) ;;
      *) die "holding it unguarded was not caught for $way: $problems" ;;
    esac
  done
  fail "a key held unguarded is left down:$problems"
fi
[ -z "$problems" ] || fail "$problems"
ok "a held key goes up on SIGTERM, SIGINT, SIGHUP, a second SIGTERM to a stuck app, a return and a panic"
