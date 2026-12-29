#!/bin/bash
# The real microphone, after the owner allowed it. No check opens it, so this is always blocked.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
blocked "needs a person: the first press of the key asks for the microphone; allow it and dictate once (plan/status/S4.md, owner steps)"
