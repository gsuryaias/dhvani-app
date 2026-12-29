#!/bin/bash
# A dictation that stayed on the clipboard is what a later paste saves. It comes back with its private marks,
# so that clipboard managers keep passing it by and it is not sent to other devices. The first run pastes with
# "put back what I had copied" off and ends, so its marks were declared and hold nothing.
# Prove: the first run puts back too, so what comes back is not a dictation.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

restore=off
breaking && restore=on
start_testpad marks
paste_into_testpad --texts 1 --restore "$restore" --keep-board
paste_into_testpad --texts 1 --no-seed --keep-board
outcome_at 1 'Pasted(Restored)' >/dev/null
testpad_holds "p001;p001;"
left_behind "left: text=p001;" "marks: 3"
focus_stayed
ok "the dictation came back with its three marks, $FOCUS"
