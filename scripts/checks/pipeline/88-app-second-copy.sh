#!/bin/bash
# A second copy of the app ends at once; the first one shows its settings and goes on working.
# Prove: the second is given folders of its own, so it stays.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" second-copy
