#!/bin/bash
# An app that refuses the paste, or no permission to paste: the text stays on the clipboard with a notice.
# Prove: testpad does not refuse.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" refused
