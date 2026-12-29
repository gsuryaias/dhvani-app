#!/bin/bash
# A start with the setup finished shows the settings in front, and a start at login shows nothing, also when only
# the freshness of the login tells it, with Open at Login on.
# Prove: each start is given the other's marks.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" settings-start
