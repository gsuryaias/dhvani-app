#!/bin/bash
# The pill is small. In every picture of it, the box around what is dark enough to be seen is at most 88 pixels
# high (44 points), and for starting and listening at most 112 wide: measured from the pictures, which are at
# twice the size, and not by the code that drew them. It opens no window.
# Prove: two pictures get an ink border, one only to the sides and one only above and below.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

"$HARNESS" render "$CHECK_TMP/pictures" >"$CHECK_TMP/render" 2>&1 || fail "rendering failed: $(tail -n 3 "$CHECK_TMP/render")"
p=$CHECK_TMP/pictures
if breaking; then
  sips -p 132 260 --padColor 231713 "$p/pill-listening.png" >/dev/null || die "sips could not spoil a picture"
  sips -p 200 160 --padColor 231713 "$p/pill-nothing-heard.png" >/dev/null || die "sips could not spoil a picture"
fi
pills=0 small=0 tall=0 wide=0 problems="" biggest_h=0 biggest_w=0
for png in "$p"/pill-*.png; do
  name=$(basename "$png" .png)
  pills=$((pills + 1))
  sips -s format bmp "$png" --out "$CHECK_TMP/one.bmp" >/dev/null || die "sips could not read $name"
  box=$(/usr/bin/perl "$DHVANI_CHECKS/app/lib/dark.pl" "$CHECK_TMP/one.bmp") || die "dark.pl failed on $name"
  read -r w h <<<"$box"
  [ "$h" -gt "$biggest_h" ] && biggest_h=$h
  if [ "$h" -gt 88 ]; then
    problems="$problems; $name is $h pixels high"
    tall=1
  fi
  case $name in
  pill-starting | pill-listening | pill-listening-quiet)
    small=$((small + 1))
    [ "$w" -gt "$biggest_w" ] && biggest_w=$w
    if [ "$w" -gt 112 ]; then
      problems="$problems; $name is $w pixels wide"
      wide=1
    fi
    ;;
  esac
done
[ "$pills" -ge 20 ] && [ "$small" = 3 ] || fail "only $pills pill pictures, $small of starting and listening"
if breaking && { [ "$tall" = 0 ] || [ "$wide" = 0 ]; }; then
  die "only one of the two claims was caught: ${problems:-none}"
fi
[ -z "$problems" ] || fail "${problems#; }"
metric pill_dark_high_px "$biggest_h"
metric pill_dark_wide_px "$biggest_w"
ok "$pills pill pictures at most $biggest_h pixels high, starting and listening at most $biggest_w wide"
