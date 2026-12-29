#!/bin/bash
# timeout: 600
# No text of the first 100 FLEURS dev clips of each language has a quote mark without its partner, a doubled mark
# or a space before a mark. Word error rates see none of these. Prove: one such fault is put into each language.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"

counter=$DHVANI_ROOT/scripts/checks/accuracy/lib/punct.pl
/usr/bin/perl "$counter" --self-test >/dev/null || die "the counter is wrong on its own cases"

first=$CHECK_TMP/first
for lang in en_us te_in hi_in; do
  from=$TESTSETS/fleurs/data/$lang
  to=$first/fleurs/data/$lang
  mkdir -p "$to/audio" && ln -s "$from/audio/dev" "$to/audio/dev" || die "cannot copy the lists"
  head -n 100 "$from/dev.tsv" >"$to/dev.tsv" || die "cannot write a list"
done
"$DHVANI_CLI" eval fleurs-en fleurs-te fleurs-hi --testsets "$first" --outputs "$CHECK_TMP/out.tsv" --json \
  >/dev/null 2>"$CHECK_TMP/eval.err" || die "eval failed: $(tail -n 1 "$CHECK_TMP/eval.err")"

if breaking; then
  awk -F '\t' 'BEGIN { OFS = "\t" } NR > 1 && !done[$2] { done[$2] = 1
    if ($2 == "te") $5 = $5 "\047"; else if ($2 == "en") $5 = $5 "."; else $5 = $5 " ." } { print }' \
    "$CHECK_TMP/out.tsv" >"$CHECK_TMP/spoiled.tsv" && mv "$CHECK_TMP/spoiled.tsv" "$CHECK_TMP/out.tsv"
fi

bad=
while read -r lang texts quote doubled spaced; do
  [ "$texts" = 100 ] || die "$lang has $texts texts, not 100"
  metric "${lang}_unpaired_quote" "$quote"
  metric "${lang}_doubled_mark" "$doubled"
  metric "${lang}_space_before_mark" "$spaced"
  [ "$quote$doubled$spaced" = 000 ] || bad="$bad $lang: $quote unpaired quote, $doubled doubled, $spaced spaced;"
done < <(/usr/bin/perl "$counter" "$CHECK_TMP/out.tsv")
[ -z "$bad" ] || fail "texts with punctuation faults:$bad"
ok "no punctuation faults in 100 texts of each language"
