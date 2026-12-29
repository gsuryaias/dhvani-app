#!/bin/bash
# Asking which of the open apps Dhvani may paste into takes under 16 ms, so the window can ask as it opens. The
# first question of a program takes longer and is printed apart. Prints times only, never the name of an app.
# Prove: 20 ms are added to every answer.
# Run under the processor lock, as everything that measures time.
# timeout: 300
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

flags=""
breaking && flags=--slow
# shellcheck disable=SC2086
"$HARNESS" settings apps $flags >"$CHECK_TMP/apps" 2>&1 || die "the timing broke: $(cat "$CHECK_TMP/apps")"
open=$(sed -n 's/^apps open: //p' "$CHECK_TMP/apps")
first=$(sed -n 's/^first: \([0-9.]*\) ms$/\1/p' "$CHECK_TMP/apps")
median=$(sed -n 's/^later median: \([0-9.]*\) ms$/\1/p' "$CHECK_TMP/apps")
worst=$(sed -n 's/^later worst: \([0-9.]*\) ms$/\1/p' "$CHECK_TMP/apps")
[ -n "$open" ] && [ -n "$first" ] && [ -n "$median" ] && [ -n "$worst" ] ||
  die "no times in: $(cat "$CHECK_TMP/apps")"
[ "$open" -ge 1 ] || blocked "no app with a place in the Dock is open"
metric apps_open "$open"
metric apps_first_ask_ms "$first"
metric apps_later_median_ms "$median"
within_budget apps_later_worst_ms "$worst" 16 ms
ok "$open apps asked: $worst ms at worst after the first, which took $first ms"
