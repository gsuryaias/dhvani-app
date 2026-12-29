#!/bin/bash
# Copying a clipboard that another program only promised, ten formats of it, does not hold the main thread for
# all of them together: they are read over several turns, and every one of them comes back, whole. Read in one
# go they held it 105 ms; a few at a time, 13 ms (measured).
# Prove: the owner takes 500 ms over each format, which nothing on the main thread can cut short.
# alone: yes
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

delay=0
breaking && delay=500
start_testpad yields
"$HARNESS" own --board "$BOARD" --what provider --formats 10 --delay-ms "$delay" --seconds 60 \
  >"$CHECK_TMP/own" 2>&1 &
STARTED="$STARTED $!"
for _ in $(seq 100); do
  grep -q '^owning$' "$CHECK_TMP/own" 2>/dev/null && break
  sleep 0.1
done
grep -q '^owning$' "$CHECK_TMP/own" || die "the owner did not start: $(cat "$CHECK_TMP/own")"
paste_into_testpad --no-seed --linger 1500 --keep-board
main_thread_held 60
testpad_holds "p001;"
# A budget of 300 ms of reading ends a save of slow formats, so only the quick owner gets everything back.
outcome_at 1 'Pasted(Restored)' >/dev/null
# Ten formats of one megabyte each.
left_behind "holds: 1 items, 10 formats, 10485760 bytes"
focus_stayed
ok "the main thread was held at most $HELD ms, and the earlier copy came back, $FOCUS"
