#!/bin/bash
# What the settings window holds for the screen is the page of its state, painted: not blank, not upside down,
# and no other state's. The window is not shown.
# Prove: it is held against the page of another state.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

for pair in ready:attention attention:ready three-cards:ready; do
  state=${pair%%:*}
  against=$state
  breaking && against=${pair##*:}
  "$HARNESS" settings held "$state" "$against" >"$CHECK_TMP/held" 2>&1 || die "it broke: $(cat "$CHECK_TMP/held")"
  read -r differ all < <(awk '$1 == "held:" { print $2, $4 }' "$CHECK_TMP/held")
  [ -n "${all:-}" ] || die "no answer: $(cat "$CHECK_TMP/held")"
  # A thousandth of the pixels: less than any line of words.
  [ $((differ * 1000)) -lt "$all" ] || fail "$state: $differ of $all pixels are not the page of $against"
  metric "pixels_off_$state" "$differ"
done
ok "the window holds the page of its state, for three states"
