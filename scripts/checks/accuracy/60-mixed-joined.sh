#!/bin/bash
# timeout: 600
# Mixing::ByPause finds the change of language in two clips joined with a pause of 0.8 s and of 0.5 s, for all
# three pairs, against tests/baselines/mixed-joined.tsv. Prove: no pause is left between the clips.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"
baseline=$DHVANI_ROOT/tests/baselines/mixed-joined.tsv
gaps=0.8,0.5
breaking && gaps=0,0
json=$CHECK_TMP/joined.json
status=0
"$DHVANI_CLI" mixed joined --check-half --gaps "$gaps" --testsets "$TESTSETS" --json >"$json" 2>"$CHECK_TMP/err" ||
  status=$?
[ "$status" = 77 ] && blocked "$(tail -n 1 "$CHECK_TMP/err")"
[ "$status" = 0 ] || die "mixed joined exited $status: $(tail -n 1 "$CHECK_TMP/err")"
grep -v -e '^#' -e '^pair' "$baseline" >"$CHECK_TMP/limits"
jq -r '.rows[] | [.pair, .clips, .both, .wer] | @tsv' "$json" >"$CHECK_TMP/got"
[ "$(wc -l <"$CHECK_TMP/limits")" -eq 6 ] && [ "$(wc -l <"$CHECK_TMP/got")" -eq 6 ] ||
  die "six rows are expected: a pair and a pause each"
worse=
while IFS=$'\t' read -r pair pause both_min wer_max got_pair clips both wer; do
  [ "$pair" = "$got_pair" ] || die "the rows are not in the order of the baseline"
  [ "$clips" = 60 ] || die "$pair has $clips clips, and the limits were set on 60"
  # A missing figure would compare as text and could pass.
  [[ $both =~ ^[0-9.]+$ && $wer =~ ^[0-9.]+$ ]] || die "$pair at $pause s came without its two figures"
  metric "both_${pair}_$pause" "$both"
  metric "wer_${pair}_$pause" "$wer"
  awk -v v="$both" -v l="$both_min" 'BEGIN { exit !(v >= l) }' ||
    worse="$worse $pair at $pause s: both found $both%, limit $both_min."
  awk -v v="$wer" -v l="$wer_max" 'BEGIN { exit !(v <= l) }' ||
    worse="$worse $pair at $pause s: WER $wer, limit $wer_max."
done < <(paste "$CHECK_TMP/limits" "$CHECK_TMP/got")
[ -z "$worse" ] || fail "worse than tests/baselines/mixed-joined.tsv:$worse"
ok "six rows of joined clips within the limits of tests/baselines/mixed-joined.tsv"
