#!/bin/bash
# The app, opened as a person opens it, stays within 250 MB at its highest, after 60 s of Telugu and of Hindi.
# Prove: a copy of the app lacks what its Info.plist sets, so macOS keeps its cache of freed blocks.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" memory
