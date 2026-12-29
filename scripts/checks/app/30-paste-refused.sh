#!/bin/bash
# A testpad that does not paste: after 1.5 s the user is to paste by hand, after 8 s the text stays on the clipboard.
# Prove: testpad does paste.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

flags=--refuse-paste
breaking && flags=""
# shellcheck disable=SC2086
start_testpad refused $flags
paste_into_testpad --texts 1 --keep-board

waiting=$(outcome_at 1 'Waiting(NotRead)')
left=$(outcome_at 1 'OnClipboard(NotRead)')
{ [ "$waiting" -ge 1400 ] && [ "$waiting" -le 2500 ]; } || fail "told to paste by hand after $waiting ms, not 1.5 s"
{ [ "$left" -ge 7900 ] && [ "$left" -le 9500 ]; } || fail "gave up after $left ms, not 8 s"
testpad_holds ""
left_behind "left: text=p001;" "marks: 3"
focus_stayed
ok "nothing read: told to paste by hand at $waiting ms, the text left on the pasteboard at $left ms, $FOCUS"
