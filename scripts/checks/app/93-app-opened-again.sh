#!/bin/bash
# Opening the app again while it runs shows its settings window.
# Prove: it is not opened again.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" opened-again
