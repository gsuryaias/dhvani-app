#!/bin/bash
# Each button of the card, the close button too, sends its event: in every state of its foot and when it is
# there to add an app. Nothing is shown.
# Prove: every card is told that macOS says yes, so a waiting one has no "I will press ⌘V".
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

flags=""
breaking && flags=--allowed
# shellcheck disable=SC2086
"$HARNESS" guide clicks $flags >"$CHECK_TMP/clicks" 2>&1 || die "the card run broke: $(cat "$CHECK_TMP/clicks")"
while IFS= read -r line; do
  grep -qxF "$line" "$CHECK_TMP/clicks" || { cat "$CHECK_TMP/clicks" >&2; fail "expected '$line'"; }
done <<'END'
waiting I will press: SkipPasting
waiting Open the page again: OpenSettings(Paste)
waiting Close: Closed
listed Open the page again: OpenSettings(Paste)
listed Continue: Continue
listed Close: Closed
nearly Continue: Continue
pasted Continue: Continue
missed Continue: Continue
missed-unallowed I will press: SkipPasting
missed-unallowed Open the page again: OpenSettings(Paste)
adding Open the page again: OpenSettings(Paste)
adding Done: Done
adding Close: Closed
adding-missed Done: Done
before-27 I will press: SkipPasting
before-27-allowed Continue: Continue
shown: false
END
ok "17 buttons of the card send their events, and nothing was shown"
