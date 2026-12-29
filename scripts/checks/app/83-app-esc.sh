#!/bin/bash
# Esc, hands-free and while the key is held: nothing typed, clipboard untouched.
# Prove: a press ends the recording where Esc should cancel it.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" esc
