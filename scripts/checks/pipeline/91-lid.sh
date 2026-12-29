#!/bin/bash
# `dhvani-cli mics` calls the built-in microphone "lid closed" exactly when the I/O registry says the lid is shut.
# It reads properties only and opens no microphone. Run with the lid open this shows only that "open" is read
# correctly; "closed" rests on the unit tests of crates/audio. Names of microphones are never printed.
# Prove: the registry's answer is turned round.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
[ "$(uname)" = Darwin ] || blocked "this check needs a Mac"
make_tmp

closed=$(ioreg -r -c IOPMrootDomain -d 1 | sed -En 's/.*"AppleClamshellState" = (Yes|No).*/\1/p' | head -n 1)
[ -n "$closed" ] || blocked "this Mac has no lid"
if breaking; then
  if [ "$closed" = Yes ]; then closed=No; else closed=Yes; fi
fi

need_cli
run_cli mics >"$CHECK_TMP/mics"
# The line under each name says how it is connected.
grep '^    built-in' "$CHECK_TMP/mics" >"$CHECK_TMP/built-in" || blocked "this Mac has no built-in microphone"
said=No
grep -q '^    built-in, lid closed' "$CHECK_TMP/built-in" && said=Yes
[ "$said" = "$closed" ] || fail "the lid is closed: $closed by the I/O registry, $said by dhvani-cli mics"
ok "lid closed: $closed, by the I/O registry and by dhvani-cli mics"
