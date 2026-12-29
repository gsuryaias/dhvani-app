#!/bin/bash
# With the settings window open and 60 s of Telugu and of Hindi spoken into its box, the app stays within 250 MB
# at its highest, and costs next to no processor time while the window just stays open.
# Prove: a copy of the app lacks what its Info.plist sets, so macOS keeps its cache of freed blocks.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" settings-memory
