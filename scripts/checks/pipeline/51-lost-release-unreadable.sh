#!/bin/bash
# A release that never arrives, with a key state that cannot be read: a notice
# at 4:30, the end at 5:00, and the text is typed.
# Prove: the key state can be read, which ends it early.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of lost-release-unreadable)
breaking && change "$script" 's/"unreadable"/"readable"/'
run_case "unreadable key" "$script"
holds '[.pills[] | select(.pill == "ending-soon") | .at] | length == 1 and .[0] > 269.9 and .[0] < 270.2' \
  "no notice at 4:30"
holds '[.mic[] | select(.op == "stop") | .at] | length == 1 and .[0] > 299.9 and .[0] < 300.2' "no end at 5:00"
expect '.inserted | length' 1 "texts"
holds '.inserted[0].at // 0 | . > 300 and . < 301' "the text was not typed at once after the end"
said '.inserted[0].text // ""' en-1 1
end_case
verdict "notice at 4:30, end at 5:00, typed"
