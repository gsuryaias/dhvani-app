#!/bin/bash
# Started with open, the app does what its own permission allows and asks for nothing by itself.
# Prove: it is aimed at a process that is not testpad.
# timeout: 900
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" own-permission
