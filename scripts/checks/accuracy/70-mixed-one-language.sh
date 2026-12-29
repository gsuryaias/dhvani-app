#!/bin/bash
# timeout: 600
# Mixing::ByPause must not touch speech in one language, in two ways. The words: recordings of about a minute, which
# have pauses in them, are written the same with and without it. The pauses: in every FLEURS dev recording and every
# recording of a minute they must show no change of language; one Telugu sentence of the odd-numbered half is known
# to be heard as changing.
# Prove: the second run of the words puts English words back, so they differ, and a change of language costs
# nothing, so single unsure pieces flip.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"
cost=()
second=(--mixing by_pause)
if breaking; then
  cost=(--costs 0)
  second=(--mixing within_sentence --inside te,hi)
fi
worse=

# heard <name> <options of eval>...: the words of the recordings of a minute, into $CHECK_TMP/<name>.tsv.
heard() {
  local name=$1 status=0
  shift
  "$DHVANI_CLI" eval long-en long-te long-hi --auto "$@" --outputs "$CHECK_TMP/$name.tsv" --testsets "$TESTSETS" \
    >"$CHECK_TMP/eval.txt" 2>"$CHECK_TMP/err" || status=$?
  [ "$status" = 77 ] && blocked "$(tail -n 1 "$CHECK_TMP/err")"
  [ "$status" = 0 ] || die "eval exited $status: $(tail -n 1 "$CHECK_TMP/err")"
}
heard off
heard mixed "${second[@]}"
# A line of each file is one recording, after a line of headings.
recordings=$(($(wc -l <"$CHECK_TMP/off.tsv") - 1))
[ "$recordings" -ge 100 ] && [ "$(wc -l <"$CHECK_TMP/mixed.tsv")" -eq "$((recordings + 1))" ] ||
  die "only $recordings recordings of a minute were written, or not the same ones twice"
different=$(diff "$CHECK_TMP/off.tsv" "$CHECK_TMP/mixed.tsv" | grep -c '^>' || true)
metric long_texts_changed "$different"
[ "$different" = 0 ] || worse="$worse the words of $different of $recordings recordings of a minute differ."

total=0
for half in even odd; do
  # The recordings of a minute hold both halves, so they are looked at once.
  flag=(--long)
  expected="en long_en te long_te hi long_hi "
  [ "$half" = odd ] && flag=(--check-half) expected="en te hi "
  json=$CHECK_TMP/$half.json
  status=0
  # ${a[@]+"${a[@]}"}: an empty array is an error for `set -u` in the old bash of macOS.
  "$DHVANI_CLI" mixed change-cost --count 0 --testsets "$TESTSETS" --json "${flag[@]}" \
    ${cost[@]+"${cost[@]}"} >"$json" 2>"$CHECK_TMP/err" || status=$?
  [ "$status" = 77 ] && blocked "$(tail -n 1 "$CHECK_TMP/err")"
  [ "$status" = 0 ] || die "mixed change-cost exited $status: $(tail -n 1 "$CHECK_TMP/err")"
  seen=
  while read -r name wrong of; do
    seen="$seen$name "
    allowed=0
    [ "$half:$name" = odd:te ] && allowed=1
    [[ $wrong =~ ^[0-9]+$ && $of =~ ^[0-9]+$ ]] || die "$name came without its two numbers"
    [ "$of" -gt 30 ] || die "$name has only $of recordings"
    total=$((total + of))
    metric "${half}_${name}_changed" "$wrong"
    [ "$wrong" -le "$allowed" ] || worse="$worse $half $name: a change heard in $wrong of $of."
  done < <(jq -r '.[0].changed[] | "\(.set | sub(" "; "_")) \(.wrong) \(.of)"' "$json")
  [ "$seen" = "$expected" ] || die "the $half half gave: ${seen:-nothing}, and not: $expected"
done
[ -z "$worse" ] || fail "mixing by pause touched speech in one language:$worse"
ok "$recordings recordings of a minute written the same; $total recordings with no change heard but the one known"
