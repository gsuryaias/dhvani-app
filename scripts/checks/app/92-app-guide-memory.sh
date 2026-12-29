#!/bin/bash
# With the first-words page of the setup window open and 60 s of Telugu and of Hindi spoken into its box, the app
# stays within 250 MB at its highest, costs next to no processor time while the page just stays open, and once the
# window is closed weighs at most 25 MB more than it did before anything was said.
# Prove: a copy of the app lacks what its Info.plist sets, so macOS keeps its cache of freed blocks.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" guide-memory
