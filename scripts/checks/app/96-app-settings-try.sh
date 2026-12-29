#!/bin/bash
# With the settings window in front, what is said lands in its box and not in testpad.
# Prove: the window is closed first.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" settings-try
