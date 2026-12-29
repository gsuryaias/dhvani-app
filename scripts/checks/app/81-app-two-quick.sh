#!/bin/bash
# Two dictations in quick succession both arrive once, in order, also in a slow app.
# Prove: testpad refuses to paste.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" quick
