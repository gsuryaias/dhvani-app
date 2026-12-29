# shellcheck shell=bash
# Shared by the accuracy checks. Source it from a check in the folder above.
. "$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)/lib.sh"

need_cli
need_models
make_tmp
BASELINE=$DHVANI_ROOT/tests/baselines/speech.tsv
TESTSETS=$DHVANI_CACHE/testsets
[ -d "$TESTSETS/fleurs" ] && [ -d "$TESTSETS/cs-fleurs" ] ||
  blocked "test recordings missing, run: scripts/fetch-testsets.sh"

# measure <testsets folder> <value to show> <sets and options of eval>...
# Runs eval against the baseline: within every limit is a pass, worse is a failure.
measure() {
  local folder=$1 shown=$2 status=0 name value json=$CHECK_TMP/eval.json
  shift 2
  "$DHVANI_CLI" eval "$@" --testsets "$folder" --baseline "$BASELINE" --require-limits --json \
    >"$json" 2>"$CHECK_TMP/eval.err" || status=$?
  [ "$status" = 77 ] && blocked "$(tail -n 1 "$CHECK_TMP/eval.err")"
  [ -s "$json" ] || die "eval printed nothing and exited $status: $(tail -n 1 "$CHECK_TMP/eval.err")"
  while read -r name value; do
    metric "$name" "$value"
  done < <(jq -r --arg shown "$shown" '.rows[] | . as $row | .values[] | select(.name == $shown and .value != null)
    | "\($row.set)_\($row.language)_\(.name) \(.value)"' "$json")
  [ "$status" = 1 ] && fail "$(jq -r '.worse | join("; ")' "$json")"
  [ "$status" = 0 ] || die "eval exited $status"
  ok "$(jq -r '"\(.rows | length) rows within the limits of tests/baselines/speech.tsv, \(.wall_s) s"' "$json")"
}

# A copy of the test lists in which every clip carries another clip's text, for prove mode. The recordings are
# linked, not copied.
shifted_texts() {
  local copy=$CHECK_TMP/shifted lang from to
  for lang in en_us te_in hi_in; do
    from=$TESTSETS/fleurs/data/$lang
    to=$copy/fleurs/data/$lang
    mkdir -p "$to/audio" && ln -s "$from/audio/dev" "$to/audio/dev" || die "cannot copy the lists"
    awk -F '\t' 'BEGIN { OFS = "\t" } NR == FNR { text[NR] = $3; n = NR; next } { $3 = text[FNR % n + 1]; print }' \
      "$from/dev.tsv" "$from/dev.tsv" >"$to/dev.tsv" || die "cannot write a list"
  done
  from=$TESTSETS/cs-fleurs/read/test
  to=$copy/cs-fleurs/read/test
  mkdir -p "$to" && ln -s "$from/audio" "$to/audio" || die "cannot link the mixed recordings"
  jq -cs 'group_by(.language)[] | . as $g | range(0; length) as $i | $g[$i] + {text: $g[($i + 1) % length].text}' \
    "$from/metadata.jsonl" >"$to/metadata.jsonl" || die "cannot write the mixed list"
  printf '%s' "$copy"
}
