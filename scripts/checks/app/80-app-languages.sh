#!/bin/bash
# English, Telugu and Hindi into testpad: right text, language heard, clipboard put back, front app kept.
# Prove: silence is played.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" languages
