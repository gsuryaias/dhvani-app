#!/bin/bash
# Fifty pastes of ten seconds of speech, and the time from release to text by stage, within 300 ms.
# Prove: testpad reads slowly and the last paste is refused; each of the four assertions must catch it.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" fifty
