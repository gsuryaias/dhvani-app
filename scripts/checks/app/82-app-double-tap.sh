#!/bin/bash
# Double tap, speak, press once: hands-free, with the same text as holding.
# Prove: the two taps are too far apart to count as one double tap.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" double-tap
