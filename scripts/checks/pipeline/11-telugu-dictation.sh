#!/bin/bash
# A held Telugu dictation is recognised as Telugu and typed once.
# Prove: the Hindi clip is spoken.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
clip=te-1
breaking && clip=hi-1
dictation_case "$clip" te-1 te 2
verdict "typed once, after the release"
