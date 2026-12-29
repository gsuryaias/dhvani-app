#!/bin/bash
# The real key on a real keyboard, held in another app, with the real app. Nothing here may press keys for the
# owner, so this is always blocked and says what to do.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
blocked "needs a person: scripts/bundle-mac.sh dhvani && open target/Dhvani.app, then hold the Right Option key in a text box, speak, let go, and tap it twice for hands-free"
