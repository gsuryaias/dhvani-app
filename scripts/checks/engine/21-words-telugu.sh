#!/bin/bash
# The Telugu clip gives the expected words with the Telugu pack.
# Prove: the pack gets another language's clip instead.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
audio=te-1
breaking && audio=en-1
check_words "$audio" te-1 te 2
