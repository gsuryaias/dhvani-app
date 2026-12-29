#!/bin/bash
# English, Telugu and Hindi clips are each named correctly among the three.
# Prove: the clips are swapped, and then every one of the three must be caught.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
wrong=""
caught=0
for lang in en te hi; do
  audio=$lang-1
  if breaking; then
    case $lang in en) audio=te-1 ;; te) audio=hi-1 ;; hi) audio=en-1 ;; esac
  fi
  out=$(run_cli detect "$(clip "$audio")" --among en,te,hi)
  code=${out%% *}
  score=${out#* }
  printf '%s: %s\n' "$audio" "$out"
  is_number "$score" && metric "score_$lang" "$score"
  if [ "$code" != "$lang" ]; then
    wrong="$wrong $lang-taken-for-$code"
    caught=$((caught + 1))
  fi
done
if breaking; then
  [ "$caught" = 3 ] || die "only $caught of 3 swapped clips were caught"
fi
[ -z "$wrong" ] || fail "wrong language:$wrong"
ok "en, te and hi all detected"
