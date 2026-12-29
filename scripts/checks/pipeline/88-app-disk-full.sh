#!/bin/bash
# A download onto a full disk (a small disk image of the test's own) stops with what to do, and finishes once
# there is room.
# Prove: no room is made.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" disk-full
