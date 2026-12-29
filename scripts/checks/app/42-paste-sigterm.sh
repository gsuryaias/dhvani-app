#!/bin/bash
# Told to end (logout, `kill`) while a text is only promised on the pasteboard, the process leaves it there as
# ordinary text.
# Prove: it gets SIGHUP, which nothing watches for, and the words die with it.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

signal=TERM
breaking && signal=HUP
start_testpad term
"$HARNESS" paste --board "$BOARD" --pid "$PAD_PID" --allowed no --until-term --keep-board >"$CHECK_TMP/paste" 2>&1 &
pid=$!
STARTED="$STARTED $pid"
for _ in $(seq 100); do
  grep -q 'Waiting(NotAllowed)' "$CHECK_TMP/paste" && grep -qx 'waiting to be told to end' "$CHECK_TMP/paste" && break
  sleep 0.1
done
grep -q 'Waiting(NotAllowed)' "$CHECK_TMP/paste" || { cat "$CHECK_TMP/paste" >&2; fail "the text never waited"; }
kill "-$signal" "$pid" || die "the run is gone"
status=0
wait "$pid" || status=$?
left_behind "left: text=p001;" "marks: 3"
[ "$status" = 0 ] || fail "the process ended with status $status"
ok "told to end, it left its text on the pasteboard"
