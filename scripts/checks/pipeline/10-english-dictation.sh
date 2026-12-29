#!/bin/bash
# A held English dictation is typed once, after the release, with its words.
# Prove: another English clip is spoken.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
clip=en-1
breaking && clip=en-in-2
dictation_case "$clip" en-1 en 1
verdict "typed once, after the release"
