#!/bin/bash
# A recognition that fails says so, and the next dictation works.
# Prove: it does not fail.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of engine-error)
breaking && change "$script" 's/do = "engine_fails"/do = "release"/'
run_case "engine error" "$script"
holds '[.pills[].pill] | index("problem: Could not write that") != null' "the failure was not said"
expect '[.inserted[].id] | join(",")' 2 "texts, by dictation"
said '.inserted[0].text // ""' en-1 1
end_case
verdict "said, and the next one typed"
