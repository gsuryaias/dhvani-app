#!/bin/bash
# The first text is ready while the key is held again: it waits for the release.
# Prove: recognition is so quick that the text is typed before the second press.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of held-again)
breaking && change "$script" 's/recognize_ms = 1000/recognize_ms = 1/'
run_case "held again" "$script"
expect '[.inserted[].id] | join(",")' 1,2 "texts, by dictation"
holds '[.inserted[].key_down] | any | not' "a text was typed while the key was down"
holds "$RELEASES as \$r | \$r[1] > \$r[0] + 1.5" "the script no longer holds the key past the first text"
holds "$RELEASES as \$r | .inserted[0].at >= \$r[1]" "the first text did not wait for the release"
said '.inserted[0].text // ""' en-short 1
said '.inserted[1].text // ""' en-1 1
end_case
verdict "the ready text waited for the release"
