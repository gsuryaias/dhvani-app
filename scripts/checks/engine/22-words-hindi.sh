#!/bin/bash
# The Hindi clip gives the expected words with the Hindi pack.
# Prove: the pack gets another language's clip instead.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
need_speech
audio=hi-1
breaking && audio=te-1
check_words "$audio" hi-1 hi 2
