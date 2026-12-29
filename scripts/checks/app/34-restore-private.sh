#!/bin/bash
# An earlier copy marked as private, as a password is, comes back after a paste. (It is put back for this Mac
# only, which cannot be seen from one Mac.)
# Prove: testpad refuses to paste.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_paste

flags=""
breaking && flags=--refuse-paste
# shellcheck disable=SC2086
start_testpad private $flags
paste_into_testpad --texts 1 --seed-private --keep-board

testpad_holds "p001;"
left_behind "left: as before" "marks: 1"
focus_stayed
ok "a marked earlier copy came back with its mark, $FOCUS"
