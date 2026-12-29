#!/bin/bash
# Quit while recording drops the recording and ends at once; Quit during a download keeps what has arrived.
# Prove: the download is left unfinished on the next start, and the recording is let go first.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" quit-midway
