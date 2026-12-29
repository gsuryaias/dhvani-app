#!/bin/bash
# When pasting is not allowed, no keys are sent and the text is left on the clipboard.
# Prove: it is allowed, so the keys are sent.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

allowed=no
breaking && allowed=yes
start_testpad unallowed
paste_into_testpad --texts 1 --allowed "$allowed" --keep-board

waiting=$(outcome_at 1 'Waiting(NotAllowed)')
outcome_at 1 'OnClipboard(NotAllowed)' >/dev/null
[ "$waiting" -lt 500 ] || fail "the user was told only after $waiting ms"
testpad_holds ""
left_behind "left: text=p001;" "marks: 3"
focus_stayed
ok "told at once, nothing typed, the text on the pasteboard, $FOCUS"
