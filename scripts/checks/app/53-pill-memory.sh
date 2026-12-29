#!/bin/bash
# The pill adds next to nothing to the memory of the program that shows it. The first pill, painted straight into
# its window of 418 by 148 points, made the system take buffers the size of the display: 213 MB on a 3456 by 2234
# one. Only an unlocked screen shows that, so behind a locked one this is blocked. A small display would take
# 31 MB, so the limit is well under that. The pill is shown with no autorelease pool around it, so pictures it did
# not let go of would be counted too (137 MB for the 48 shown here).
# This does not tell how today's small pill is painted: straight into a window of its size it costs only a few MB,
# well under the limit.
# It shows the pill for a few seconds; it takes no focus.
# Prove: the pill is painted straight into a window of the first pill's size.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

flags=""
breaking && flags=--in-place
# shellcheck disable=SC2086
"$HARNESS" weigh $flags >"$CHECK_TMP/weigh" 2>&1 || die "the weighing broke: $(cat "$CHECK_TMP/weigh")"
grep -qx 'screen locked: yes' "$CHECK_TMP/weigh" && blocked "the screen is locked: nothing is drawn, so nothing is taken"
grep -qx 'shown: true' "$CHECK_TMP/weigh" || { cat "$CHECK_TMP/weigh" >&2; fail "the pill was not shown"; }
grep -qx 'painted: true' "$CHECK_TMP/weigh" || { cat "$CHECK_TMP/weigh" >&2; fail "there is nothing in the pill's window"; }
added=$(sed -n 's/^added while shown: \([0-9]*\) MB$/\1/p' "$CHECK_TMP/weigh")
[ -n "$added" ] || die "no figure for the memory: $(cat "$CHECK_TMP/weigh")"
metric pill_added_mb "$added"
[ "$added" -le 20 ] || fail "the pill added $added MB"
ok "the pill was shown and added $added MB"
