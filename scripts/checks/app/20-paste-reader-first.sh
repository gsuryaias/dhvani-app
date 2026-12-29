#!/bin/bash
# Another program reads the text first and testpad reads 0.7 s later: testpad still gets it.
# Prove: testpad reads 1.5 s later, after the old copy is back.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

slow=700
breaking && slow=1500
start_testpad first --slow-paste "$slow"
"$HARNESS" read --board "$BOARD" --seconds 8 >"$CHECK_TMP/reader" 2>&1 &
reader=$!
STARTED="$STARTED $reader"
sleep 0.5
paste_into_testpad --texts 1 --linger 1800
wait "$reader" || die "the reader did not finish"

grep -qx 'read p001;' "$CHECK_TMP/reader" || die "the other program did not read: $(cat "$CHECK_TMP/reader")"
at=$(outcome_at 1 Read)
[ "$at" -lt 500 ] || die "the first read came after $at ms, so it was not the other program's"
testpad_holds "p001;"
said "board: as before"
focus_stayed
ok "read by another program at $at ms and by testpad $slow ms after the keys: delivered, then put back, $FOCUS"
