#!/bin/bash
# A script does not start a build without the test controls: it would use the user's own folders.
# Prove: the made-up program carries the mark of a test build, so it is let through.
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" guard
