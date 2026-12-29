#!/bin/bash
# With nothing typed, another program that reads at once does not make the words leave the clipboard: taking
# that read for a paste by hand would put the old clipboard back before anyone had pressed Command+V.
# Prove: it reads 1.5 s later, as a hand would.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

after=0
breaking && after=1500
start_testpad watcher
read_first --after "$after"
paste_into_testpad --texts 1 --allowed no --keep-board
wait "$READER" || die "the reader did not finish"
grep -qx 'read p001;' "$CHECK_TMP/reader" || die "the other program did not read: $(cat "$CHECK_TMP/reader")"

outcome_at 1 'OnClipboard(NotAllowed)' >/dev/null
testpad_holds ""
left_behind "left: text=p001;" "marks: 3"
focus_stayed
ok "read at once by another program, and the words are still on the pasteboard, $FOCUS"
