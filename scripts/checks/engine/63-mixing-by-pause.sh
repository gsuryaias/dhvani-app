#!/bin/bash
# Mixing as wired into the engine, with the language chosen automatically.
# By pause: a recording in one language is written exactly as without it, also one with a pause in it, and a Telugu
# clip followed by an English one is written as two stretches, in that order.
# Inside a sentence: English words are put back where the language is switched on, and only there, and a name the
# user listed keeps its capitals.
# Prove: the second clip is Telugu too, so there is nothing to change to.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
need_cli
make_tmp
for name in en-10s te-10s hi-10s; do
  off=$(run_cli transcribe "$(clip "$name")" --lang auto --mixing off)
  by_pause=$(run_cli transcribe "$(clip "$name")" --lang auto --mixing by_pause)
  [ -n "$off" ] || die "nothing was written for $name"
  [ "$off" = "$by_pause" ] || fail "mixing by pause changed the text of $name, which is in one language"
done

# Two FLEURS clips each with a second between them, chosen because the word rule changes several of their words
# (even-numbered sentences). The pause makes two pieces, which have to be decoded as one.
fleurs=$DHVANI_CACHE/testsets/fleurs/data
[ -d "$fleurs" ] || blocked "test recordings missing, run: scripts/fetch-testsets.sh"
listed=$(sed -n 's/^pub const INSIDE_SENTENCES: &\[Lang\] = &\[\(.*\)\];$/\1/p' "$DHVANI_ROOT/crates/asr/src/mixed/mod.rs")
grep -q '^pub const INSIDE_SENTENCES: &\[Lang\] = &\[.*\];$' "$DHVANI_ROOT/crates/asr/src/mixed/mod.rs" ||
  die "the list of languages that may mix is not where this check reads it"
for row in te:te_in:12452007323283953235:3773096217330277145:TELUGU \
  hi:hi_in:4009454275929853161:18166264438718137474:HINDI; do
  IFS=: read -r lang folder first_clip second_clip name <<<"$row"
  two=$CHECK_TMP/two-$lang.wav
  /usr/bin/perl "$DHVANI_CHECKS/engine/lib/concat.pl" "$two" "$fleurs/$folder/audio/dev/$first_clip.wav" \
    "$fleurs/$folder/audio/dev/$second_clip.wav" || die "cannot join two $lang clips"
  off=$(run_cli transcribe "$two" --lang auto --mixing off)
  by_pause=$(run_cli transcribe "$two" --lang auto --mixing by_pause)
  switched_on=$(run_cli transcribe "$two" --lang auto --mixing within_sentence --inside te,hi)
  shipped=$(run_cli transcribe "$two" --lang auto --mixing within_sentence)
  [ -n "$off" ] || die "nothing was written for the $lang clips"
  [ "$off" = "$by_pause" ] || fail "mixing by pause changed the text of two $lang clips with a pause between them"
  [ "$switched_on" != "$by_pause" ] || fail "no English word was put back into the $lang sentences"
  if [[ $listed == *"Lang::$name"* ]]; then
    [ "$shipped" = "$switched_on" ] || fail "$lang is on the list, and its English words were not put back"
  else
    [ "$shipped" = "$by_pause" ] || fail "$lang is not on the list, and its words were changed all the same"
  fi
  # The Hindi pair says this name twice. The word rule writes ordinary words small, but not a name from the dictionary.
  if [ "$lang" = hi ]; then
    title="Sporting Shooters Association"
    named=$(run_cli transcribe "$two" --lang auto --mixing within_sentence --inside te,hi --word "$title")
    [[ $named == *"$title"* ]] || fail "a listed name was not written with its capitals among the words put back"
  fi
done

second=en-10s
breaking && second=te-10s
/usr/bin/perl "$DHVANI_CHECKS/engine/lib/concat.pl" "$CHECK_TMP/two.wav" "$(clip te-10s)" "$(clip "$second")" ||
  die "cannot join two clips"
json=$(run_cli transcribe "$CHECK_TMP/two.wav" --lang auto --mixing by_pause --json)
heard=$(json_get "$json" '[.segments[].lang] | join(",")')
[ "$heard" = te,en ] || fail "a Telugu clip and then an English one were heard as: ${heard:-nothing}"
ok "one language: the same text; Telugu then English: two stretches; English words only where switched on"
