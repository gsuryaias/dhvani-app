#!/bin/bash
# Three dictations close together: all three reach the app. The second is handed
# over while the first is still settling, and comes due under the held key: the
# inserter keeps it and pastes it once the keys are up.
# Prove: pasting into the app in front is not allowed, so nothing reaches it.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
script=$(script_of three-in-a-row)
breaking && change "$script" 's/read_ms = 1400/paste = "blocked"/'
run_case "three in a row" "$script"
PRESSES='[.keys[] | select(.key == "press") | .at]'
expect '[.inserted[].id] | join(",")' 1,2,3 "texts, by dictation"
holds '[.inserted[].key_down] | any | not' "a text was handed over while the key was down"
holds '.document == ([.inserted[].text] | join(""))' "the app in front did not get all three"
holds "$PRESSES as \$p | \$p[2] < .inserted[0].at + 2.4 and $RELEASES[2] > .inserted[0].at + 3.4" \
  "the script no longer holds the key while the first paste settles"
holds '.inserted[1].at < .inserted[0].at + 0.5' "the second was held back for the first to settle"
holds "$RELEASES as \$r | .inserted[2].at < \$r[2] + 0.5" "the third was held back"
said '.inserted[0].text // ""' en-short 1
said '.inserted[1].text // ""' hi-short 1
said '.inserted[2].text // ""' en-1 1
end_case
verdict "all three typed, none held back for the one before"
