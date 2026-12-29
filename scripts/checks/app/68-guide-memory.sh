#!/bin/bash
# The setup guide's window and card add little to the memory of the program that shows them, however often they are
# drawn again, and give most of it back when closed: each added 11 MB on a display of 3456 by 2234. Drawn by views
# of their own they did not: after twenty redraws the window weighed 225 MB more and the card 208 MB, and closing
# gave next to none of it back. A display of one pixel to the point takes a quarter as much, so the limits are under
# that. Only an unlocked screen shows any of it, so behind a locked one this is blocked.
# The window and the card are each on the screen for a few seconds; they take no focus.
# Prove: they are drawn by views of their own again, as they were first built.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

flags=""
breaking && flags=--in-place
problems=""
# figure <line of the report>: the megabytes on it.
figure() {
  sed -n "s/^$1: \([0-9-]*\) MB\$/\1/p" "$CHECK_TMP/weigh"
}
# shape <name> <most while open> <most left> [harness flag]
shape() {
  local name=$1 while_open=$2 left=$3 highest after again
  shift 3
  # As the app runs: it turns off macOS's cache of freed blocks, which would otherwise keep every old picture.
  # shellcheck disable=SC2086
  MallocLargeCache=0 "$HARNESS" guide weigh "$@" $flags >"$CHECK_TMP/weigh" 2>&1 ||
    die "weighing the $name broke: $(cat "$CHECK_TMP/weigh")"
  grep -qx 'screen locked: yes' "$CHECK_TMP/weigh" && blocked "the screen is locked: nothing is drawn, so nothing is taken"
  grep -qx 'shown: true' "$CHECK_TMP/weigh" || { cat "$CHECK_TMP/weigh" >&2; fail "the $name was not shown"; }
  grep -qx 'front app unchanged: true' "$CHECK_TMP/weigh" ||
    { cat "$CHECK_TMP/weigh" >&2; fail "weighing the $name changed the app in front"; }
  highest=$(figure 'added at the highest of 20 redraws')
  after=$(figure 'left after closing')
  again=$(figure 'left after five more openings')
  [ -n "$highest" ] && [ -n "$after" ] && [ -n "$again" ] || die "no figures for the $name: $(cat "$CHECK_TMP/weigh")"
  metric "guide_${name}_added_mb" "$highest"
  metric "guide_${name}_left_mb" "$after"
  metric "guide_${name}_left_after_six_openings_mb" "$again"
  metric "guide_${name}_system_peak_added_mb" "$(figure 'added at the highest the system saw')"
  [ "$highest" -le "$while_open" ] || problems="$problems the $name added $highest MB (most $while_open);"
  [ "$after" -le "$left" ] || problems="$problems $after MB stayed after the $name closed (most $left);"
  [ "$again" -le "$left" ] || problems="$problems $again MB stayed after six openings of the $name (most $left);"
}

shape window 25 25
shape card 25 25 --card
[ -z "$problems" ] || fail "${problems# }"
ok "the window and the card were drawn twenty times each and stayed small"
