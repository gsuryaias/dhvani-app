#!/bin/bash
# The English clip gives the expected words with the English pack.
# Prove: the pack gets another language's clip instead.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
audio=en-1
breaking && audio=te-1
check_words "$audio" en-1 en 1
