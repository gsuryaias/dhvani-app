#!/bin/bash
# The setup window opens by itself at every start until Done, at the step that is left, and then no more.
# Prove: the note that Done was pressed is removed, so the window comes back.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" setup-until-done
