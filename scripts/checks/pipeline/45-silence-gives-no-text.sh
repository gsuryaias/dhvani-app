#!/bin/bash
# Twenty holds of silence and faint noise give no text, not once.
# Prove: speech is played instead, and all twenty must give text.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$CHECK_TMP/silence.toml
: >"$script"
i=0
while [ "$i" -lt 20 ]; do
  if [ $((i % 2)) = 0 ]; then clip=silence-3s; else clip=noise-3s; fi
  if breaking; then
    case $((i % 3)) in 0) clip=en-1 ;; 1) clip=te-1 ;; *) clip=hi-1 ;; esac
  fi
  printf '[[step]]\nafter = 2.0\ndo = "press"\n[[step]]\nsay = "%s"\n[[step]]\nafter_speech = 0.1\ndo = "release"\n' \
    "$clip" >>"$script"
  i=$((i + 1))
done
run_case "silence" "$script"
texts=$(q '.inserted | length')
if breaking; then
  [ "$texts" = 20 ] || die "only $texts of 20 spoken clips gave text"
fi
expect '.recognized | length' 20 "recordings recognised"
expect '.inserted | length' 0 "texts from silence"
expect '[.pills[] | select(.pill == "nothing-heard")] | length' 20 "times it said that no words were heard"
metric cases "$(q '.recognized | length')"
end_case
verdict "20 of 20 gave no text"
