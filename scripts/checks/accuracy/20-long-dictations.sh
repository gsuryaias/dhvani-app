#!/bin/bash
# timeout: 600
# The same FLEURS clips joined into recordings of a minute, where the engine used to lose whole sentences.
# Prove: each clip gets the next clip's text.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"

folder=$TESTSETS
breaking && folder=$(shifted_texts)
measure "$folder" wer long-en long-te long-hi
