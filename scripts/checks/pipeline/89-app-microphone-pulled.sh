#!/bin/bash
# A microphone pulled out while the key is held: what was caught is written, and the next dictation works.
# Prove: it is pulled before any sound.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" pulled
