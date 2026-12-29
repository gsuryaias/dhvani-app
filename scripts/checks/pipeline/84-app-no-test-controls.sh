#!/bin/bash
# The normal release program holds nothing of the test controls.
# Prove: the test build is searched in its place.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" controls
