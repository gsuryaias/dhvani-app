#!/bin/bash
# A tap followed by a hold is an ordinary hold, not hands-free.
# Prove: a double-tap is played instead.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
name=tap-then-hold
breaking && name=double-tap
run_case "tap then hold" "$(script_of "$name")"
holds "[.pills[].pill] | index(\"hands-free\") == null" "went hands-free"
expect '.inserted | length' 1 "texts"
expect '.inserted[0].id' 2 "the dictation is the recording of the second press"
said '.inserted[0].text // ""' en-1 1
expect "$MIC" "start 1, cancel 1, start 2, stop 2" "microphone"
expect '.keys | length' 4 "key moves"
end_case
verdict "an ordinary hold, typed once"
