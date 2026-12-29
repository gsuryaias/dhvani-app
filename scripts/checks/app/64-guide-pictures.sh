#!/bin/bash
# Every state of the card the guide turns into renders, at its size, with no blue in it. Whether they look right
# is for a person: `harness guide render <folder>` and open them.
# Prove: one picture gets a blue border.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

"$HARNESS" guide render "$CHECK_TMP/pictures" >"$CHECK_TMP/render" 2>&1 || fail "rendering failed: $(tail -n 3 "$CHECK_TMP/render")"
cards=0
for png in "$CHECK_TMP"/pictures/card-*.png; do
  size=$(sips -g pixelWidth -g pixelHeight "$png" | awk '/pixel/ { printf "%s ", $2 }')
  read -r w h <<<"$size"
  want="720 1476"
  # The two cards of screens with less room than 738 points.
  case "$(basename "$png")" in
    card-short-screen.png) want="720 1400" ;;
    card-low-screen.png) want="720 1120" ;;
  esac
  [ "$w $h" = "$want" ] || fail "$(basename "$png") is ${w}x$h, not ${want/ /x}"
  cards=$((cards + 1))
done
[ "$cards" -ge 13 ] || fail "only $cards pictures of the card"
if breaking; then
  one=$CHECK_TMP/pictures/card-waiting.png
  sips -p 1496 740 --padColor 3A6FD8 "$one" >/dev/null || die "sips could not spoil the picture"
fi
# Counted from the files themselves, not by the code that drew them: uncompressed pixels, every other row.
for png in "$CHECK_TMP"/pictures/*.png; do
  sips -s format bmp "$png" --out "$CHECK_TMP/one.bmp" >/dev/null || die "sips could not read $(basename "$png")"
  blue=$(/usr/bin/perl "$DHVANI_CHECKS/app/lib/blue.pl" "$CHECK_TMP/one.bmp") || die "blue.pl failed on $(basename "$png")"
  [ "$blue" = 0 ] || fail "$(basename "$png") has $blue blue pixels"
done
metric cards "$cards"
ok "$cards pictures of the card, all the right size, no blue pixel"
