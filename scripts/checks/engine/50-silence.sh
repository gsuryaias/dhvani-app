#!/bin/bash
# Silence and faint hiss give no text, with each pack and with auto.
# Prove: spoken clips are given instead, and every one must produce text.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
spoke=""
cases=0
texts=0
for quiet in silence-3s noise-3s; do
  for lang in en te hi auto; do
    audio=$quiet
    if breaking; then
      case $lang in auto) audio=en-1 ;; *) audio=$lang-1 ;; esac
    fi
    if [ "$lang" = auto ]; then
      got=$(run_cli transcribe "$(clip "$audio")" --lang auto --among en,te,hi)
    else
      got=$(run_cli transcribe "$(clip "$audio")" --lang "$lang")
    fi
    cases=$((cases + 1))
    if [ -n "$(printf '%s' "$got" | tr -d '[:space:]')" ]; then
      texts=$((texts + 1))
      spoke="$spoke $audio/$lang"
      printf '%s with %s gave: %s\n' "$audio" "$lang" "$got"
    fi
  done
done
if breaking; then
  [ "$texts" = "$cases" ] || die "only $texts of $cases spoken clips gave text"
fi
metric cases "$cases"
[ "$texts" = 0 ] || fail "text from what should be silent:$spoke"
ok "no text from silence or hiss, $cases cases"
