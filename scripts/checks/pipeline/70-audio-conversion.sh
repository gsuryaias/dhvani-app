#!/bin/bash
# A 1 kHz tone at any rate and channel count comes out as 16 kHz mono with its pitch, level and length, and its
# last 10 ms are still there.
# Prove: each case gets a tone that is wrong in one of those ways.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_cli
make_tmp
tone=$DHVANI_CHECKS/pipeline/70-tones/tone.pl
in=$CHECK_TMP/in.wav
out=$CHECK_TMP/out.wav
cases=0
caught=0
wrong=""
# rate channels, and the fault prove mode puts into the tone
while read -r rate channels fault; do
  cases=$((cases + 1))
  hz=1000 amplitude=0.5 seconds=1.5 silent=0
  if breaking; then
    case $fault in
      pitch) hz=1005 ;;
      level) amplitude=0.45 ;;
      short) seconds=1.47 ;;
      tail) silent=0.03 ;;
    esac
  fi
  /usr/bin/perl "$tone" make "$in" "$rate" "$channels" "$seconds" "$hz" "$amplitude" "$silent" ||
    die "could not make a tone"
  run_cli convert "$in" "$out" >/dev/null
  status=0
  result=$(/usr/bin/perl "$tone" verify "$out" 1.5) || status=$?
  [ "$status" -le 1 ] || die "tone.pl could not measure the result"
  printf '%s Hz, %s channels: %s\n' "$rate" "$channels" "$result"
  if [ "$status" = 1 ]; then
    caught=$((caught + 1))
    wrong="$wrong $rate/$channels"
  fi
done <<'CASES'
8000 1 pitch
16000 2 level
22050 1 short
24000 2 tail
44100 2 pitch
48000 1 tail
48000 6 level
96000 2 short
CASES
if breaking && [ "$caught" != "$cases" ]; then
  die "only $caught of $cases spoiled tones were caught"
fi
[ -z "$wrong" ] || fail "conversion is wrong for:$wrong"
ok "$cases rates and channel counts keep pitch, level, length and tail"
