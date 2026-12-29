#!/bin/bash
# The settings window: switches, key, microphone, Listen for and Quit act; a dictionary word changes the text.
# Prove: the clicks on a key, a microphone, Listen for and Quit are left out, and the word is not in the dictionary.
# timeout: 600
set -euo pipefail
exec "$(cd "$(dirname "$0")/../.." && pwd -P)/e2e-mac.sh" switches
