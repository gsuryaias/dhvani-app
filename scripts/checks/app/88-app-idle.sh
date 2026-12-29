#!/bin/bash
# An idle minute without a timer uses under 0.5% of a core.
# Prove: the app is asked for its state again and again while it is measured.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" idle
