#!/bin/bash
# The hotkey is registered, moves when it is changed, stays when the new one is taken, and Esc is registered
# only while recording, plain and with the hotkey's modifiers. No key is pressed: a second registration of the
# same keys is refused while the first is there.
# Prove: no other program holds the key that should be refused.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

holder=Control+Alt+F17
if ! breaking; then
  "$HARNESS" hotkey --hold "$holder" --seconds 6 >"$CHECK_TMP/holder" 2>&1 &
  other=$!
  STARTED="$STARTED $other"
  for _ in $(seq 50); do
    grep -qx holding "$CHECK_TMP/holder" 2>/dev/null && break
    sleep 0.1
  done
  grep -qx holding "$CHECK_TMP/holder" || die "the other program holds nothing: $(cat "$CHECK_TMP/holder")"
fi
"$HARNESS" hotkey --held "$holder" >"$CHECK_TMP/hotkey" 2>&1 || fail "the run broke: $(cat "$CHECK_TMP/hotkey")"

while IFS= read -r line; do
  grep -qxF "$line" "$CHECK_TMP/hotkey" || { cat "$CHECK_TMP/hotkey" >&2; fail "expected '$line'"; }
done <<'END'
bound, so taken: true
held: Some(false)
esc free before recording: true
esc taken while recording, alone and with the modifiers: true
rebound: old free true, new taken true
a key another program holds: refused as taken
after the refusal the one before stays: true
esc free after recording: true
free once dropped: true
END
ok "registered, moved, a taken key refused with the old one kept, Esc only while recording, all let go"
