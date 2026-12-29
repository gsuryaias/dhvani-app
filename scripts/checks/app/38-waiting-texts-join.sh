#!/bin/bash
# A text that comes while another waits for the user's own paste joins it: they are one paste from then on,
# given up on at the same moment, and neither replaces the other.
# Prove: the second comes after the first has been given up on, so they are two pastes.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

gap=300
breaking && gap=9000
start_testpad join
paste_into_testpad --texts 2 --gap "$gap" --allowed no --keep-board
first=$(outcome_at 1 'OnClipboard(NotAllowed)')
second=$(outcome_at 2 'OnClipboard(NotAllowed)')
apart=$((second > first ? second - first : first - second))
[ "$apart" -lt 100 ] || fail "the two were given up on $apart ms apart, so they were not one paste"
left_behind "left: text=p001; p002;" "marks: 3"
testpad_holds ""
focus_stayed
ok "both texts are on the pasteboard together, $FOCUS"
