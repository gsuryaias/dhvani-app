#!/bin/bash
# Two texts given 0.3 s apart to a testpad that takes 0.7 s to read: both arrive once, and the earlier copy is back.
# Prove: testpad takes 1.7 s, longer than a paste is waited for.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

slow=700
breaking && slow=1700
start_testpad twice --slow-paste "$slow"
paste_into_testpad --texts 2 --gap 300 --linger 4000

testpad_holds "p001;p002;"
said "board: as before"
second=$(outcome_at 2 'Pasted(Restored)')
focus_stayed
ok "both arrived once into a testpad that reads after $slow ms; the earlier copy was back by $((second)) ms, $FOCUS"
