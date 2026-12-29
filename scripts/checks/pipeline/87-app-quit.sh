#!/bin/bash
# Quit with nothing going on is at once; Quit while the engine is writing 60 s of speech keeps the words.
# Prove: the app is stopped for two seconds, and the key is still down at the second Quit; both must be caught.
# alone: yes
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" quit
