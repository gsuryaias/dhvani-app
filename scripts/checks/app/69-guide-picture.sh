#!/bin/bash
# What the setup guide's window and card hand to the screen is the picture of their state: not blank, not upside
# down, and no other state's. Neither is shown.
# Prove: each is held against the picture of another state.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

for pair in 1-languages:2-first-words 2-first-words:4-ready 4-ready:1-languages waiting:listed listed:waiting; do
  state=${pair%%:*}
  against=$state
  breaking && against=${pair##*:}
  "$HARNESS" guide held "$state" "$against" >"$CHECK_TMP/held" 2>&1 || die "it broke: $(cat "$CHECK_TMP/held")"
  read -r differ all < <(awk '$1 == "held:" { print $2, $4 }' "$CHECK_TMP/held")
  [ -n "${all:-}" ] || die "no answer: $(cat "$CHECK_TMP/held")"
  # A thousandth of the pixels: less than any line of words.
  [ $((differ * 1000)) -lt "$all" ] || fail "$state: $differ of $all pixels are not the picture of $against"
  metric "guide_pixels_off_$state" "$differ"
done
ok "the window and the card hold the picture of their state, for five states"
