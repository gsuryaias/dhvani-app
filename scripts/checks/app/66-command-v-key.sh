#!/bin/bash
# Command+V is sent with the key that types "v" under Command on the layout in use: 9 on U.S., 47 on Dvorak, 9 on
# Dvorak-QWERTY Command, Telugu and Devanagari. The installed layouts are read without switching to any, and no
# key is sent.
# Prove: the answer is 9 whatever the layout.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

flags=""
breaking && flags=--always-9
# shellcheck disable=SC2086
"$HARNESS" hotkey --layouts $flags >"$CHECK_TMP/layouts" 2>&1 || die "the run broke: $(cat "$CHECK_TMP/layouts")"
cat "$CHECK_TMP/layouts"
unread=$(sed -n 's/: cannot be read$//p' "$CHECK_TMP/layouts" | tr '\n' ' ')
[ -z "$unread" ] || blocked "this Mac cannot read the layouts: $unread"
while IFS= read -r line; do
  grep -qx "$line" "$CHECK_TMP/layouts" || fail "expected '$line'"
done <<'END'
U\.S\.: own 9, used 9
Dvorak: own 47, used 47
Dvorak-QWERTY Command: own 9, used 9
Telugu: own [0-9a-z]*, used 9
Devanagari: own [0-9a-z]*, used 9
END
ok "9 on U.S., 47 on Dvorak, 9 on Dvorak-QWERTY Command, Telugu and Devanagari"
