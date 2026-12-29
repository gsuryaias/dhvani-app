#!/bin/bash
# A refused paste tells the user to paste by hand, and is done when they do.
# Prove: pasting is allowed.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of blocked-paste)
breaking && change "$script" 's/paste = "blocked"/paste = "reads"/'
run_case "blocked" "$script"
holds '[.pills[].pill] | index("press-to-paste") != null' "nothing said to paste by hand"
expect "$PILLS" "starting listening writing press-to-paste done hidden" "pill"
holds '.document == (.inserted[0].text // "-")' "pasting by hand did not give the text"
end_case
verdict "asked to paste by hand, and done"
