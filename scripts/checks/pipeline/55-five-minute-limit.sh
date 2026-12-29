#!/bin/bash
# A hands-free recording that is never finished ends at five minutes, with a
# notice before, and keeps its words.
# Prove: it is finished by hand after ten seconds.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of five-minutes)
if breaking; then
  printf '[[step]]\nat = 10\ndo = "press"\n[[step]]\nafter = 0.1\ndo = "release"\n' >>"$script"
fi
run_case "five minutes" "$script"
holds '[.pills[] | select(.pill == "ending-soon") | .at] | length == 1 and .[0] > 270.2 and .[0] < 270.5' \
  "no notice 4:30 after the second press"
holds '[.mic[] | select(.op == "stop") | .at] | length == 1 and .[0] > 300.2 and .[0] < 300.5' \
  "no end 5:00 after the second press"
expect '.inserted | length' 1 "texts"
said '.inserted[0].text // ""' en-1 1
end_case
verdict "notice at 4:30, end at 5:00, typed"
