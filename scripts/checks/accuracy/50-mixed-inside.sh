#!/bin/bash
# timeout: 600
# English words inside Telugu and Hindi sentences: the word rule, switched on for both here whatever the shipped
# list says, on the CS-FLEURS tuning half (words kept in English, word errors, damage to the language) and on
# FLEURS dev (what it costs speech in one language), against tests/baselines/mixed.tsv.
# Prove: no language is switched on, so no English word comes back.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"
BASELINE=$DHVANI_ROOT/tests/baselines/mixed.tsv
inside=te,hi
breaking && inside=en
json=$CHECK_TMP/eval.json
status=0
"$DHVANI_CLI" eval fleurs-te fleurs-hi cs-tel cs-hin --mixing within_sentence --inside "$inside" \
  --testsets "$TESTSETS" --baseline "$BASELINE" --require-limits --json >"$json" 2>"$CHECK_TMP/eval.err" || status=$?
[ "$status" = 77 ] && blocked "$(tail -n 1 "$CHECK_TMP/eval.err")"
[ -s "$json" ] || die "eval printed nothing and exited $status: $(tail -n 1 "$CHECK_TMP/eval.err")"
while read -r name value; do
  metric "$name" "$value"
done < <(jq -r '.rows[] | . as $row | .values[] | select((.name == "wer" or .name == "en_kept") and .value != null
  and .limit != null) | "\($row.set)_\(.name) \(.value)"' "$json")
[ "$status" = 1 ] && fail "$(jq -r '.worse | join("; ")' "$json")"
[ "$status" = 0 ] || die "eval exited $status"
ok "$(jq -r '"\(.rows | length) rows within the limits of tests/baselines/mixed.tsv, \(.wall_s) s"' "$json")"
