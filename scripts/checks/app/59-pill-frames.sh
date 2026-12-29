#!/bin/bash
# Painting a frame of the pill and handing it over holds the main thread for at most 8 ms in the middle case and
# 16 ms at worst, for the frames that the timer asks for too. 16 ms is the longest anything may hold that thread
# (AGENTS.md); the middle case may take half of it. The first limit for the middle case was 4 ms, a guess made before
# anything was measured. The same code takes 2.4 ms on a busy Mac and up to 5.5 ms on a quiet one, whose processor
# runs slower to save power, so that limit told how busy the Mac was and not what the code costs. Needs an unlocked screen; it shows the pill for a
# few seconds and takes no focus. Run it under the processor lock.
# Prove: every frame takes 20 ms longer.
# alone: yes
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

flags=""
breaking && flags=--slow
# shellcheck disable=SC2086
"$HARNESS" pill --frames $flags >"$CHECK_TMP/frames" 2>&1 || die "the pill run broke: $(cat "$CHECK_TMP/frames")"
grep -qx 'screen locked: yes' "$CHECK_TMP/frames" && blocked "the screen is locked: nothing is drawn on it"
figure() { sed -n "s/^$1: \([0-9.]*\).*/\1/p" "$CHECK_TMP/frames"; }
frames=$(figure "painted frames")
by_timer=$(figure "painted by the timer")
median=$(figure "median")
worst=$(figure "worst")
for n in "$frames" "$by_timer" "$median" "$worst"; do
  is_number "$n" || die "a figure is missing: $(cat "$CHECK_TMP/frames")"
done
[ "$by_timer" -ge 20 ] || fail "only $by_timer of $frames frames came from the timer"
metric pill_frames "$frames"
metric pill_frame_median_ms "$median"
metric pill_frame_worst_ms "$worst"
if awk -v m="$median" -v w="$worst" 'BEGIN { exit !(m > 8 || w > 16) }'; then
  # Twice the limit in the middle case is more than a busy machine explains.
  awk -v m="$median" -v w="$worst" 'BEGIN { exit !(m > 16 || w > 64) }' || require_quiet_machine
  fail "a frame held the main thread $median ms in the middle case and $worst ms at worst"
fi
ok "$frames frames ($by_timer from the timer) held the main thread $median ms in the middle case, $worst at worst"
