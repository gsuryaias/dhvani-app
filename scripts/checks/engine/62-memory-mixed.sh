#!/bin/bash
# The 250 MB budget (plan/01-scope.md) with mixing on: 120 s of real Telugu, the nearest to the budget, where the
# English pack decodes the same audio again, and a recording that changes language, where several packs decode one
# dictation. Measured from outside, as in 61-memory.sh.
# Prove: macOS is told to keep its cache of freed blocks, which dhvani-cli otherwise turns off.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
BUDGET_MB=250
# Three packs and the language detector cannot fit in less than this.
FLOOR_MB=90
need_models
need_cli
make_tmp
fleurs=$DHVANI_CACHE/testsets/fleurs/data
[ -d "$fleurs" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
unset MallocLargeCache
if breaking; then
  export MallocLargeCache=1
fi
# join <language> <folder> <seconds>
join() {
  /usr/bin/perl "$DHVANI_CHECKS/engine/lib/join.pl" "$fleurs/$2" "$3" "$CHECK_TMP/$1-$3.wav" ||
    die "cannot join $3 s of $1"
}
join te te_in 120
join te te_in 40
join en en_us 40
join hi hi_in 40
/usr/bin/perl "$DHVANI_CHECKS/engine/lib/concat.pl" "$CHECK_TMP/switching.wav" "$CHECK_TMP/te-40.wav" \
  "$CHECK_TMP/en-40.wav" "$CHECK_TMP/hi-40.wav" || die "cannot join the two-language recording"

worst=0
over=
# measure <name> <recording> <mixing> <times>: the middle one of the peaks of that many runs. The peak of one run
# moves by 15 MB, and now and then by more, with how the threads happen to overlap (plan/status/S5.md).
measure() {
  local i peaks=
  for i in $(seq "$4"); do
    peak_footprint_mb "$CHECK_TMP/bench.json" "$DHVANI_CLI" bench "$CHECK_TMP/$2.wav" --lang auto --runs 2 \
      --mixing "$3" --inside te,hi
    peaks="$peaks$PEAK_MB
"
  done
  PEAK_MB=$(printf '%s' "$peaks" | sort -n | awk '{ v[NR] = $1 } END { print v[int((NR + 1) / 2)] }')
  metric "peak_mb_$1" "$PEAK_MB"
  awk -v v="$PEAK_MB" -v f="$FLOOR_MB" 'BEGIN { exit !(v >= f) }' ||
    die "peak was only $PEAK_MB MB, so bench did not load all three packs and nothing is measured"
  worst=$(awk -v a="$worst" -v b="$PEAK_MB" 'BEGIN { print (b > a) ? b : a }')
  awk -v v="$PEAK_MB" -v b="$BUDGET_MB" 'BEGIN { exit !(v <= b) }' || over="$over $1=${PEAK_MB}MB"
}
measure inside_te-120s te-120 within_sentence 3
# Within a sentence includes by pause.
measure inside_switching switching within_sentence 1

[ -z "$over" ] || fail "peak memory over $BUDGET_MB MB:$over"
within_budget peak_footprint_mb "$worst" "$BUDGET_MB" MB
