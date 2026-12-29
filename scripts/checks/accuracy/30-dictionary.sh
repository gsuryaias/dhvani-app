#!/bin/bash
# timeout: 600
# A name the engine gets wrong comes out right with its dictionary entry, and a full dictionary leaves ordinary
# sentences as they were. The name is in one FLEURS sentence with three readers. Prove: the entry is left out.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"

name=Vinson
entry=(--word "$name")
breaking && entry=()
audio=$TESTSETS/fleurs/data/en_us/audio/dev
clips=0 without=0 with=0
while read -r file; do
  clips=$((clips + 1))
  run_cli transcribe "$audio/$file" --lang en >"$CHECK_TMP/without.txt"
  run_cli transcribe "$audio/$file" --lang en ${entry[@]+"${entry[@]}"} >"$CHECK_TMP/with.txt"
  grep -q "$name" "$CHECK_TMP/without.txt" && without=$((without + 1))
  grep -q "$name" "$CHECK_TMP/with.txt" && with=$((with + 1))
done < <(awk -F '\t' -v name="$name" 'index($3, name) { print $2 }' "$TESTSETS/fleurs/data/en_us/dev.tsv")
[ "$clips" -ge 3 ] || die "only $clips clips say $name"
metric name_right_without "$without"
metric name_right_with "$with"
[ "$without" = 0 ] || die "$name is right without the entry in $without clips, so this proves nothing"
[ "$with" -ge 2 ] || fail "$name is right in $with of $clips clips with the entry, and 2 are needed"

# Why an entry is ignored is said: letters that none of the three packs has.
ignored=$(run_cli dictionary こんにちは)
case $ignored in
  ignored*"cannot"* | ignored*"can write it"*) ;;
  *) fail "an entry no pack can write is reported as: $ignored" ;;
esac

measure "$TESTSETS" wer fleurs-en --dictionary "$DHVANI_ROOT/scripts/checks/accuracy/lib/dictionary-entries.txt"
