#!/bin/bash
# A copy of 2000 files is not kept, and the text says so: putting that many items back would hold the main thread
# for 88 ms (measured).
# Prove: only 100 files were copied, which are kept and put back.
# alone: yes
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

items=2000
breaking && items=100
start_testpad many
"$HARNESS" own --board "$BOARD" --what files --items "$items" --seconds 60 >"$CHECK_TMP/own" 2>&1 &
STARTED="$STARTED $!"
for _ in $(seq 100); do
  grep -q '^owning$' "$CHECK_TMP/own" 2>/dev/null && break
  sleep 0.1
done
grep -q '^owning$' "$CHECK_TMP/own" || die "the owner did not start: $(cat "$CHECK_TMP/own")"
paste_into_testpad --no-seed --linger 1500 --keep-board
testpad_holds "p001;"
outcome_at 1 'Pasted(NotKept)' >/dev/null
focus_stayed
main_thread_held 60
ok "2000 copied files are reported as not kept, and the main thread was held at most $HELD ms, $FOCUS"
