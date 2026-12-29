#!/bin/bash
# A press too short to be a dictation is dropped quietly, even with speech around.
# Prove: the key is held for a second and a half.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of too-short)
breaking && change "$script" 's/after = 0\.15 # too short/after = 1.5/'
run_case "too short" "$script"
expect '.inserted | length' 0 "texts"
expect '.recognized | length' 0 "recordings recognised"
expect "$MIC" "start 1, cancel 1" "microphone"
expect '.pills | last | .pill' hidden "pill at the end"
holds '[.pills[].pill] | index("nothing-heard") == null' "it complained about a slip of the finger"
end_case
verdict "dropped without a word"
