#!/bin/bash
# The WAV microphone plays a file through the microphone's own path: all of it at once when asked to be fast, and
# at the pace of a microphone otherwise.
# Prove: the fast one gets a tone of another pitch; the real-time one has its key held four times as long, and
# not at all.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_cli
make_tmp
tone=$DHVANI_CHECKS/pipeline/70-tones/tone.pl
caught=0
wrong=""

# Fast: two seconds of 48 kHz stereo arrive whole, though the key is let go at once.
hz=1000
breaking && hz=1100
/usr/bin/perl "$tone" make "$CHECK_TMP/fast.wav" 48000 2 2.0 "$hz" 0.5 || die "could not make a tone"
run_cli wav-mic "$CHECK_TMP/fast.wav" "$CHECK_TMP/fast-out.wav" --fast --hold 0 >"$CHECK_TMP/fast.txt"
status=0
result=$(/usr/bin/perl "$tone" verify "$CHECK_TMP/fast-out.wav" 2.0) || status=$?
[ "$status" -le 1 ] || die "tone.pl could not measure the result"
printf 'fast: %s | %s\n' "$result" "$(cat "$CHECK_TMP/fast.txt")"
if [ "$status" = 1 ]; then
  caught=$((caught + 1))
  wrong="$wrong fast"
fi

# Real time: a key held 0.5 s hears about 0.6 s of a longer file, with levels on the way. The bounds are wide,
# because a busy machine wakes late. Prove mode breaks both of them: held far too long, and hardly at all.
/usr/bin/perl "$tone" make "$CHECK_TMP/real.wav" 8000 1 4.0 1000 0.5 || die "could not make a tone"
holds=0.5
breaking && holds="2.0 0"
for hold in $holds; do
  line=$(run_cli wav-mic "$CHECK_TMP/real.wav" "$CHECK_TMP/real-out.wav" --hold "$hold")
  printf 'real time: %s\n' "$line"
  seconds=$(printf '%s' "$line" | sed -n 's/^heard \([0-9.]*\) s; live [a-z]*; .*/\1/p')
  levels=$(printf '%s' "$line" | sed -n 's/.*; \([0-9]*\) levels$/\1/p')
  is_number "$seconds" && is_number "$levels" || die "unexpected output: $line"
  metric real_time_seconds "$seconds"
  metric levels "$levels"
  if ! awk -v s="$seconds" -v l="$levels" 'BEGIN { exit !(s >= 0.55 && s <= 1.5 && l >= 5 && l <= 45) }'; then
    caught=$((caught + 1))
    wrong="$wrong real-time($hold)"
  fi
done

if breaking && [ "$caught" != 3 ]; then
  die "only $caught of 3 spoiled cases were caught"
fi
[ -z "$wrong" ] || fail "the WAV microphone is wrong when:$wrong"
ok "the WAV microphone delivers whole files when fast and $seconds s for a 0.5 s hold"
