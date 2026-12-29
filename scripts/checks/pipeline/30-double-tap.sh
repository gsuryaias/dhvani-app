#!/bin/bash
# Two taps leave it listening hands-free; a later press writes.
# Prove: the second press is held for a second, so it is no tap.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of double-tap)
breaking && change "$script" 's/after = 0\.1 # second/after = 1.0 # second/'
run_case "double tap" "$script"
holds "[.pills[].pill] | index(\"hands-free\") != null" "never hands-free"
expect '.inserted | length' 1 "texts"
expect '.inserted[0].id' 2 "the dictation is the recording of the second press"
said '.inserted[0].text // ""' en-1 1
expect "$MIC" "start 1, cancel 1, start 2, stop 2" "microphone"
holds "$RELEASES as \$r | .inserted[0].at > (\$r | last)" "typed before the finishing keys were let go"
end_case
verdict "hands-free, and typed once after the finishing press"
