#!/bin/bash
# "Copy last text" while a paste waits: ordinary text with the private marks that stays, and nothing typed.
# Prove: nothing is copied.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

flags="--copy-after 500"
breaking && flags=""
start_testpad copy
# shellcheck disable=SC2086
paste_into_testpad --texts 1 --allowed no --keep-board $flags

outcome_at 1 'OnClipboard(ReplacedByNext)' >/dev/null
testpad_holds ""
left_behind "left: text=copied;" "marks: 3"
focus_stayed
ok "the copied text stays on the pasteboard with its marks, the waiting paste ended, $FOCUS"
