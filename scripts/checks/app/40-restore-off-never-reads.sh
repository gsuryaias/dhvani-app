#!/bin/bash
# With "put back what I had copied" off, pasting never reads what was on the clipboard.
# Prove: putting back is on, so it is read.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

restore=off
breaking && restore=on
start_testpad unread
# What the user had copied, held as a promise by another program, which says when anything asks for it.
"$HARNESS" promise --board "$BOARD" --seconds 8 >"$CHECK_TMP/promise" 2>&1 &
holder=$!
STARTED="$STARTED $holder"
sleep 0.7
grep -qx promised "$CHECK_TMP/promise" || die "the promise was not made: $(cat "$CHECK_TMP/promise")"
paste_into_testpad --texts 1 --no-seed --restore "$restore"
wait "$holder" || die "the other program did not finish"

testpad_holds "p001;"
outcome_at 1 'Pasted([A-Za-z]*)' >/dev/null
asked=$(grep -cx asked "$CHECK_TMP/promise" || true)
[ "$asked" = 0 ] || fail "what the user had copied was read $asked times"
outcome_at 1 'Pasted(NotWanted)' >/dev/null
focus_stayed
ok "pasted, and the earlier copy was never asked for, $FOCUS"
