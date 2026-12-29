#!/bin/bash
# The pill's window shows without taking the focus, lets the mouse through, and is on every space. Its left
# edge and bottom are where the brief says, with the tag and without it, so the parrot stays in place.
# It is on the screen for under two seconds.
# Prove: it is given nothing to show, and the window is moved by 10 points.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

flags="" moved=""
breaking && flags=--hidden && moved=--moved
# shellcheck disable=SC2086
"$HARNESS" pill $flags >"$CHECK_TMP/pill" 2>&1 || die "the pill run broke: $(cat "$CHECK_TMP/pill")"
shown=""
for line in "visible: true" "has focus: false" "ignores the mouse: true" "on every space: true" \
  "front app unchanged: true" "visible after hiding: false"; do
  grep -qx "$line" "$CHECK_TMP/pill" || shown="$shown; expected '$line'"
done

# shellcheck disable=SC2086
"$HARNESS" pill --place $moved >"$CHECK_TMP/place" 2>&1 || die "the place run broke: $(cat "$CHECK_TMP/place")"
figure() { sed -n "s/^$1: //p" "$CHECK_TMP/place"; }
# near <value> <target>: within a point of it, which the rounding of the screen's middle may cost.
near() { awk -v v="$1" -v t="$2" 'BEGIN { d = v - t; exit !(v != "" && d <= 1 && d >= -1) }'; }
place=""
for name in "parrot alone" "with a tag"; do
  near "$(figure "left of the middle, $name")" -35 || place="$place; $name: left edge not 35 left of the middle"
  near "$(figure "above the bottom, $name")" 10 || place="$place; $name: bottom not 10 above the bottom"
done
[ "$(figure "width, parrot alone")" = 80 ] || place="$place; the window without a tag is not 80 wide"
tagged=$(figure "width, with a tag")
[ -n "$tagged" ] && [ "$tagged" -gt 80 ] || place="$place; the window with a tag is not wider"

if breaking && { [ -z "$shown" ] || [ -z "$place" ]; }; then
  die "only one of the two spoiled runs was caught: ${shown:-window passed}${place:-, place passed}"
fi
[ -z "$shown$place" ] || { cat "$CHECK_TMP/pill" "$CHECK_TMP/place" >&2; fail "${shown#; }${place}"; }
"$HARNESS" report >"$CHECK_TMP/here" 2>&1 || die "the harness cannot report"
front="the app in front unchanged"
grep -qx 'screen locked: yes' "$CHECK_TMP/here" && front="which app is in front not looked at: the screen is locked"
ok "shown without focus, mouse passes through, every space, where it belongs with and without the tag, then gone; $front"
