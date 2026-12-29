#!/bin/bash
# Fifty texts paste into testpad, each once and in order, and after each the earlier copy is back.
# Prove: testpad refuses to paste (two texts are enough to see it).
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

n=50 flags=""
breaking && { n=2; flags=--refuse-paste; }
# shellcheck disable=SC2086
start_testpad fifty $flags
paste_into_testpad --texts "$n"

want=$(for i in $(seq "$n"); do printf 'p%03d;' "$i"; done)
testpad_holds "$want"
said "put back after $n of $n"
said "board: as before"
[ "$(grep -c ' Pasted(Restored)$' "$CHECK_TMP/paste")" = "$n" ] || fail "not every text ended as Pasted(Restored)"
focus_stayed
metric pasted "$n"
ok "$n of $n pastes, each once, the earlier copy put back after each, $FOCUS"
