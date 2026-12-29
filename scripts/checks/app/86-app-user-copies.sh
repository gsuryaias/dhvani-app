#!/bin/bash
# What the user copies during a paste stays on the clipboard.
# Prove: nothing is copied, and the copy is expected.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" user-copies
