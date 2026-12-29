#!/bin/bash
# The setup window's events: download progress, cancel, resume, errors, Start Now, the practice box.
# Prove: the language file served is damaged and stays so.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" setup
