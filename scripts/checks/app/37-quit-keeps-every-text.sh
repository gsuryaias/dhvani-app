#!/bin/bash
# Quitting with a text no app has read and two behind it leaves all three on the clipboard, in order.
# Prove: testpad takes the first paste, so that one is not among what is left.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

refuse=--refuse-paste
breaking && refuse=
start_testpad quit $refuse
paste_into_testpad --texts 3 --gap 100 --finish-after 100 --keep-board
left_behind "left: text=p001; p002; p003;" "marks: 3"
testpad_holds ""
focus_stayed
ok "all three texts are on the pasteboard after quitting, $FOCUS"
