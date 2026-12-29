#!/bin/bash
# macOS does not always say what is in front. With every third lookup unanswered, every text is still typed.
# Prove: no lookup is ever answered.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

blind=3
breaking && blind=1
start_testpad blind
paste_into_testpad --texts 20 --blind-every "$blind" --restore on
said "put back after 20 of 20"
want=""
for i in $(seq 20); do want="$want$(printf 'p%03d;' "$i")"; done
testpad_holds "$want"
focus_stayed
ok "20 texts typed with every third lookup unanswered, $FOCUS"
