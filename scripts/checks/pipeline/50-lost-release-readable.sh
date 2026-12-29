#!/bin/bash
# A release that never arrives, with a key state that can be read: the
# recording ends within a second and is typed.
# Prove: the key state says "held" until the key is pressed and let go again.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of lost-release)
if breaking; then
  change "$script" 's/"readable"/"stuck"/'
  printf '[[step]]\nafter = 10\ndo = "release"\n' >>"$script"
fi
run_case "lost release" "$script"
expect '.inserted | length' 1 "texts"
said '.inserted[0].text // ""' en-1 1
holds '([.keys[] | select(.key == "release unnoticed") | .at][0]) as $lost
  | [.mic[] | select(.op == "stop") | .at][0] - $lost <= 0.6' "the recording did not end soon after the key went up"
end_case
verdict "ended by reading the key, and typed"
