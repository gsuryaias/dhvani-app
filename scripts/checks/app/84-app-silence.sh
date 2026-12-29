#!/bin/bash
# Silence types nothing, the pill says nothing was heard, clipboard untouched.
# Prove: speech is played.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" silence
