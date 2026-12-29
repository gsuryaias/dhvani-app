#!/bin/bash
# The app, a WAV file and a key from its test socket: the words come out, silence gives nothing.
# Prove: silence is played where speech is expected.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" words
