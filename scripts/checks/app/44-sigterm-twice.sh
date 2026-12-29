#!/bin/bash
# An app whose main thread is stuck cannot quit when told to. The first SIGTERM leaves it running, to finish if it
# can, and the second ends it.
# Prove: the second signal is one that ends nothing.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

second=TERM
breaking && second=CONT
"$HARNESS" stuck >"$CHECK_TMP/stuck" 2>&1 &
pid=$!
STARTED="$STARTED $pid"
for _ in $(seq 100); do
  grep -qx stuck "$CHECK_TMP/stuck" && break
  sleep 0.1
done
grep -qx stuck "$CHECK_TMP/stuck" || fail "the run never got stuck: $(cat "$CHECK_TMP/stuck")"
kill -TERM "$pid" || die "the run is gone"
sleep 0.5
kill -0 "$pid" 2>/dev/null || fail "the first SIGTERM ended it, with no time to quit"
kill "-$second" "$pid" || die "the run is gone"
for _ in $(seq 30); do
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
kill -0 "$pid" 2>/dev/null && { kill -9 "$pid"; fail "it was still running after the second signal"; }
status=0
wait "$pid" || status=$?
[ "$status" = 143 ] || fail "it ended with status $status, not as SIGTERM ends a program"
ok "one SIGTERM left the stuck run alive, the second ended it"
