#!/bin/bash
# A dictation while an earlier one waits to be pasted by hand goes to the
# inserter at once, and one paste by hand brings both.
# Prove: recognition is slow, so the second is not written when it should be.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of behind-a-paste-by-hand)
breaking && change "$script" 's/recognize_ms = 100/recognize_ms = 3000/'
run_case "behind a paste by hand" "$script"
expect '[.inserted[].id] | join(",")' 1,2 "texts, by dictation"
holds "$RELEASES as \$r | .inserted[1].at < \$r[1] + 0.5" "the second waited for the first to be pasted"
holds '[.pills[].pill] | index("press-to-paste") != null' "nothing said to paste by hand"
holds '.document == ([.inserted[].text] | join(""))' "one paste by hand did not bring both"
said '.inserted[0].text // ""' en-short 1
said '.inserted[1].text // ""' en-1 1
end_case
verdict "the second joined the first, and both were pasted by hand"
