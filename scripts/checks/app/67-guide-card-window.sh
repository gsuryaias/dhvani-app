#!/bin/bash
# The real card on the screen, with fake answers: above other windows, at the right edge, never the window typed
# into, Dhvani never the app in front, and a fake answer that changes while nothing is sent is noticed by the
# card's own timer. A click as the mouse makes it and the close button send their events. The card is on the
# screen for a few seconds. Nothing here opens System Settings or asks for anything.
# Prove: an ordinary window level, opened in the middle and a timer never started must each be caught. A fourth,
# Dhvani made the app in front, takes the focus from whatever has it, so it runs only with
# DHVANI_MAY_TAKE_FOCUS=1.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

# show [--spoil <what>]: the card's few seconds; what the harness saw is in $CHECK_TMP/card.
show() {
  "$HARNESS" guide window "$@" >"$CHECK_TMP/card" 2>&1 || die "the card run broke: $(cat "$CHECK_TMP/card")"
  grep -qx 'screen locked: yes' "$CHECK_TMP/card" && blocked "the screen is locked: a card cannot be looked at"
  return 0
}

# The first thing the run saw that it should not have, or nothing.
wrong() {
  local line height
  for line in "above other windows: true" "at the right edge: true" "inside the screen: true" \
    "is typed into: false" "can be dragged: true" "front app unchanged: true" "says it is waiting: true" \
    "noticed by itself: true" "a click sends: Continue" "front app unchanged after the click: true" \
    "the close button sends: Closed" "shown after closing: false" "ticks after closing: 0"; do
    grep -qx "$line" "$CHECK_TMP/card" || { printf '%s' "$line"; return 0; }
  done
  height=$(sed -n 's/^size: 360x\([0-9]*\)$/\1/p' "$CHECK_TMP/card")
  { [ -n "$height" ] && [ "$height" -ge 600 ] && [ "$height" -le 738 ]; } || printf 'size: 360x738'
}

if breaking; then
  # Each spoil must be caught by the line that is about it.
  spoils="level:above other windows: true
middle:at the right edge: true
clock:noticed by itself: true"
  [ -n "${DHVANI_MAY_TAKE_FOCUS:-}" ] && spoils="$spoils
front:front app unchanged: true"
  caught=""
  while IFS=: read -r spoil line; do
    show --spoil "$spoil"
    grep -qx "$line" "$CHECK_TMP/card" && die "the spoil '$spoil' was not caught: $(cat "$CHECK_TMP/card")"
    grep -q "^${line%: true}: false$" "$CHECK_TMP/card" || die "the spoil '$spoil' broke something else: $(cat "$CHECK_TMP/card")"
    caught="$caught $spoil"
  done <<<"$spoils"
  fail "caught:$caught"
fi

show
missing=$(wrong)
[ -z "$missing" ] || { cat "$CHECK_TMP/card" >&2; fail "expected '$missing'"; }
ok "floating at the right edge, never typed into or in front, noticed by its own timer, clicks and closes"
