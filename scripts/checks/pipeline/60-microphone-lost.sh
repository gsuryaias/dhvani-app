#!/bin/bash
# The microphone goes away: what was caught is still typed, after the release.
# A refused microphone says so and types nothing.
# Prove: it goes away before anything is said; nothing is refused.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of mic-lost)
breaking && change "$script" 's/after = 4\.0 # the clip is over/after = 0.0/'
run_case "lost" "$script"
expect '.inserted | length' 1 "texts"
said '.inserted[0].text // ""' en-1 1
holds '[.pills[].pill] | index("mic-lost") != null' "nothing said that the microphone was lost"
holds "$RELEASES as \$r | .inserted[0].at >= \$r[0]" "typed while the key was down"
expect "$MIC" "start 1" "microphone"
end_case

script=$(script_of mic-denied)
breaking && change "$script" 's/do = "mic_denied"/do = "release"/'
run_case "refused" "$script"
expect '.inserted | length' 0 "texts"
expect '.recognized | length' 0 "recordings recognised"
holds '[.pills[].pill] | index("mic-denied") != null' "nothing said that the microphone is not allowed"
holds '.listening_for_cancel | not' "Esc is still taken"
end_case
verdict "kept what was caught; said when refused"
