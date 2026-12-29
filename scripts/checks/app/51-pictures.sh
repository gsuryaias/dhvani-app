#!/bin/bash
# Every state of the pill and every view of the setup window renders, at its size, with no blue in it.
# Whether they look right is for a person: `harness render <folder>` and open them.
# Prove: one picture gets a blue border.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

"$HARNESS" render "$CHECK_TMP/pictures" >"$CHECK_TMP/render" 2>&1 || fail "rendering failed: $(tail -n 3 "$CHECK_TMP/render")"
pills=0 views=0
for png in "$CHECK_TMP"/pictures/*.png; do
  size=$(sips -g pixelWidth -g pixelHeight "$png" | awk '/pixel/ { printf "%s ", $2 }')
  read -r w h <<<"$size"
  case $(basename "$png") in
  pill-*)
    pills=$((pills + 1))
    { [ "$h" -ge 120 ] && [ "$h" -le 190 ] && [ "$w" -ge 140 ] && [ "$w" -le 700 ]; } || fail "$(basename "$png") is ${w}x$h"
    ;;
  setup-*)
    views=$((views + 1))
    [ "$w $h" = "1920 1280" ] || fail "$(basename "$png") is ${w}x$h"
    ;;
  *) die "a picture of neither: $(basename "$png")" ;;
  esac
done
[ "$pills" -ge 20 ] && [ "$views" -ge 11 ] || fail "only $pills pill pictures and $views setup pictures"
# One key drawn as one cap and a combination beside it, on the guide and from the parrot.
for name in setup-2-first-words setup-2-first-words-felt setup-2-first-words-fn setup-2-first-words-keys \
  setup-4-ready setup-4-ready-unfelt pill-hands-free pill-hands-free-keys; do
  [ -f "$CHECK_TMP/pictures/$name.png" ] || fail "no picture of $name"
done
if breaking; then
  one=$CHECK_TMP/pictures/pill-done.png
  sips -p 320 760 --padColor 3A6FD8 "$one" >/dev/null || die "sips could not spoil the picture"
fi
# Counted from the files themselves, not by the code that drew them: uncompressed pixels, every other row.
for png in "$CHECK_TMP"/pictures/*.png; do
  sips -s format bmp "$png" --out "$CHECK_TMP/one.bmp" >/dev/null || die "sips could not read $(basename "$png")"
  blue=$(/usr/bin/perl "$DHVANI_CHECKS/app/lib/blue.pl" "$CHECK_TMP/one.bmp") || die "blue.pl failed on $(basename "$png")"
  [ "$blue" = 0 ] || fail "$(basename "$png") has $blue blue pixels"
done
metric pictures "$((pills + views))"
ok "$pills pill pictures and $views setup pictures, all the right size, no blue pixel"
