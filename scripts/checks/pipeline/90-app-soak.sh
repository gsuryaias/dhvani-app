#!/bin/bash
# Sixty dictations in a row into testpad with the real engine: each text once and in order, memory level, no
# files left open. Before a release the whole 500 are run by hand: scripts/e2e-mac.sh soak, about 8 minutes.
# Prove: the soak's own spoiling: a budget of 1 MB, a text twice, one not pasted and files counted as open.
# alone: yes
# timeout: 900
set -euo pipefail
SOAK_RUNS=60 exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" soak
