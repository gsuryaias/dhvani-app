#!/bin/bash
# A held Hindi dictation is recognised as Hindi and typed once.
# Prove: the Telugu clip is spoken.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
clip=hi-1
breaking && clip=te-1
dictation_case "$clip" hi-1 hi 2
verdict "typed once, after the release"
