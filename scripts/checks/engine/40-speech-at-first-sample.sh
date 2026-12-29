#!/bin/bash
# Speech that starts at the very first sample is still recognised. TinyASR can
# return nothing for it unless silence is put in front (skill tinyasr-engine).
# Prove: the first half of the speech is cut away, so the first words are lost.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
make_tmp
wrong=""
caught=0
for lang in hi en; do
  name=$lang-first-sample
  audio=$(clip "$name")
  /usr/bin/perl "$DHVANI_CHECKS/wav.pl" starts-loud "$audio" || die "$name does not start with speech, so it tests nothing"
  if breaking; then
    half=$(awk -v s="$(wav seconds "$audio")" 'BEGIN { printf "%.3f", s / 2 }')
    wav cut-start "$audio" "$CHECK_TMP/$name.wav" "$half"
    audio=$CHECK_TMP/$name.wav
  fi
  got=$(run_cli transcribe "$audio" --lang "$lang")
  want=$(clip_text "$name")
  count_word_errors "$got" "$want"
  printf '%s: %s word errors in %s | %s\n' "$name" "$WORD_ERRORS" "$WORDS" "${got:-(nothing)}"
  metric "errors_$lang" "$WORD_ERRORS"
  if [ "$WORD_ERRORS" -gt 1 ]; then
    wrong="$wrong $name"
    caught=$((caught + 1))
  fi
done
if breaking; then
  [ "$caught" = 2 ] || die "only $caught of 2 clips with the start cut off were caught"
fi
[ -z "$wrong" ] || fail "words were lost:$wrong"
ok "speech at the first sample is recognised"
