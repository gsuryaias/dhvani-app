#!/bin/bash
# Settings saved in the middle of a dictation take effect; Quit at any moment keeps the text.
# Prove: the settings file is not changed, and the change is expected.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" settings
