#!/bin/bash
# First run without a connection: setup says so, a key press says why, and it finishes once the network is back.
# Prove: the network never comes back.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" offline
