#!/bin/bash
# A second dictation while the first is still being recognised: both are typed,
# in the order spoken.
# Prove: the two clips are spoken the other way round.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of two-in-a-row)
breaking && change "$script" 's/en-1/@@/; s/te-1/en-1/; s/@@/te-1/'
run_case "two in a row" "$script"
expect '[.inserted[].id] | join(",")' 1,2 "texts, by dictation"
expect '[.inserted[].languages[]] | join(",")' en,te "languages"
said '.inserted[0].text // ""' en-1 1
said '.inserted[1].text // ""' te-1 2
holds '.document == ([.inserted[].text] | join(""))' "the app in front did not get both"
holds "$RELEASES as \$r | .inserted[0].at > \$r[1]" "the first was ready before the second was over: nothing queued"
end_case
verdict "both typed, in the order spoken"
