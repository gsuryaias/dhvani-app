#!/bin/bash
# The pill costs nothing while nothing moves: a steady voice paints no new frames, writing keeps a timer, and no
# timer is left 0.3 s after it is hidden or 0.5 s after "done". With Reduce Motion a loud voice keeps no timer,
# and its stroke still goes when the voice falls. It shows the pill for a few seconds; no focus.
# Prove: a pill whose timer never stops, one with Reduce Motion, whose seeds are still while writing, and one
# whose timer runs while a stroke is up.
# alone: yes
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

# rests <file> [flags]
rests() {
  local out=$1
  shift
  "$HARNESS" pill --rests "$@" >"$out" 2>&1 || die "the pill run broke: $(cat "$out")"
}
figure() { sed -n "s/^$2: //p" "$1"; }

if breaking; then
  rests "$CHECK_TMP/never" --never-rests
  rests "$CHECK_TMP/still" --still
  rests "$CHECK_TMP/ticks" --ticks-while-held
  held=$(figure "$CHECK_TMP/never" "frames while the level held")
  caught=""
  [ -n "$held" ] && [ "$held" != 0 ] && caught="$caught held"
  [ "$(figure "$CHECK_TMP/never" "timer running 0.3 s after hidden")" = true ] && caught="$caught hidden"
  [ "$(figure "$CHECK_TMP/never" "timer running 0.5 s after done")" = true ] && caught="$caught done"
  [ "$(figure "$CHECK_TMP/still" "timer running while writing")" = false ] && caught="$caught writing"
  [ "$(figure "$CHECK_TMP/ticks" "timer running with Reduce Motion at a loud level")" = true ] && caught="$caught calm"
  [ "$caught" = " held hidden done writing calm" ] || die "only these spoiled claims were caught:${caught:- none}"
  fail "a timer that never stops, seeds that never move, and a timer for a stroke that stands were all seen"
fi
rests "$CHECK_TMP/rests"
for line in "frames while the level held: 0" "timer running while writing: true" \
  "timer running 0.3 s after hidden: false" "timer running 0.5 s after done: false" "shown after done: true" \
  "timer running with Reduce Motion at a loud level: false" "stroke still up 0.2 s after the voice fell: true" \
  "stroke gone 0.7 s after the voice fell: true" "timer running 0.7 s after the voice fell: false"; do
  grep -qx "$line" "$CHECK_TMP/rests" || { cat "$CHECK_TMP/rests" >&2; fail "expected '$line'"; }
done
writing=$(figure "$CHECK_TMP/rests" "frames in a second of writing")
is_number "$writing" || die "no frames figure: $(cat "$CHECK_TMP/rests")"
[ "$writing" -ge 15 ] && [ "$writing" -le 31 ] || fail "$writing frames in a second of writing"
metric pill_writing_fps "$writing"
ok "no frames at a steady level, $writing a second while writing, no timer after hidden, done or a loud still voice"
