#!/bin/bash
# No said word, device name or home folder in the log, stdout or stderr at the most detailed level.
# Prove: the said words, a device name and a path are written into the log; all three must be caught.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" log
