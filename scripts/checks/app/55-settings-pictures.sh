#!/bin/bash
# Every state of the settings window renders at 1920 by 1280 with no blue in it. Whether it looks right is for a
# person: `harness settings render <folder>` and open them.
# Prove: one picture gets a blue border.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

"$HARNESS" settings render "$CHECK_TMP/pictures" >"$CHECK_TMP/render" 2>&1 ||
  fail "rendering failed: $(tail -n 3 "$CHECK_TMP/render")"
count=0
for png in "$CHECK_TMP"/pictures/*.png; do
  count=$((count + 1))
  size=$(sips -g pixelWidth -g pixelHeight "$png" | awk '/pixel/ { printf "%s ", $2 }')
  read -r w h <<<"$size"
  [ "$w $h" = "1920 1280" ] || fail "$(basename "$png") is ${w}x$h"
done
[ "$count" -ge 15 ] || fail "only $count pictures"
# The one key in the closed list, a combination there, and a key that another app has.
for name in ready three-cards key-taken; do
  [ -f "$CHECK_TMP/pictures/settings-$name.png" ] || fail "no picture of settings-$name"
done
if breaking; then
  one=$CHECK_TMP/pictures/settings-ready.png
  sips -p 1300 1940 --padColor 3A6FD8 "$one" >/dev/null || die "sips could not spoil the picture"
fi
# Counted from the files themselves, not by the code that drew them: uncompressed pixels, every other row.
for png in "$CHECK_TMP"/pictures/*.png; do
  sips -s format bmp "$png" --out "$CHECK_TMP/one.bmp" >/dev/null || die "sips could not read $(basename "$png")"
  blue=$(/usr/bin/perl "$DHVANI_CHECKS/app/lib/blue.pl" "$CHECK_TMP/one.bmp") || die "blue.pl failed on $(basename "$png")"
  [ "$blue" = 0 ] || fail "$(basename "$png") has $blue blue pixels"
done
metric pictures "$count"
ok "$count settings pictures, all 1920 by 1280, no blue pixel"
