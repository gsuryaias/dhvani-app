#!/bin/bash
# With all three packs loaded, peak memory stays within 250 MB (plan/01-scope.md): in each language, on real speech
# (FLEURS dev clips joined to 60, 75 and 120 s), detection included. Measured from outside with /usr/bin/time, not
# taken from the program's word. The synthetic clips of the other checks are too kind: they need less memory.
# Prove: macOS is told to keep its cache of freed blocks, which dhvani-cli otherwise turns off.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
BUDGET_MB=250
# Three packs and the language detector cannot fit in less than this.
FLOOR_MB=90
need_models
make_tmp
fleurs=$DHVANI_CACHE/testsets/fleurs/data
[ -d "$fleurs" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
# The program leaves a setting it finds alone, so this is what the caller's shell may not decide.
unset MallocLargeCache
if breaking; then
  export MallocLargeCache=1
fi
worst=0
over=
for pair in en:en_us te:te_in hi:hi_in; do
  lang=${pair%%:*}
  for seconds in 60 75 120; do
    /usr/bin/perl "$DHVANI_CHECKS/engine/lib/join.pl" "$fleurs/${pair##*:}" "$seconds" "$CHECK_TMP/long.wav" ||
      die "cannot join $seconds s of $lang"
    peak_footprint_mb "$CHECK_TMP/bench.json" "$DHVANI_CLI" bench "$CHECK_TMP/long.wav" --lang auto --runs 2
    metric "peak_mb_${lang}_${seconds}s" "$PEAK_MB"
    awk -v v="$PEAK_MB" -v f="$FLOOR_MB" 'BEGIN { exit !(v >= f) }' ||
      die "peak was only $PEAK_MB MB, so bench did not load all three packs and nothing is measured"
    worst=$(awk -v a="$worst" -v b="$PEAK_MB" 'BEGIN { print (b > a) ? b : a }')
    awk -v v="$PEAK_MB" -v b="$BUDGET_MB" 'BEGIN { exit !(v <= b) }' || over="$over $lang-${seconds}s=${PEAK_MB}MB"
  done
done
[ -z "$over" ] || fail "peak memory over $BUDGET_MB MB:$over"
within_budget peak_footprint_mb "$worst" "$BUDGET_MB" MB
