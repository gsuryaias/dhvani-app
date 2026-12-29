#!/bin/bash
# Opened again, the settings window comes to the front, and Command with comma, W and Q work in it.
# Prove: it is not opened again, the window is ordered behind, and the main menu is left out.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" settings-reopen
