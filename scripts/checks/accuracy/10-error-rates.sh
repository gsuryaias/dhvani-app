#!/bin/bash
# timeout: 600
# Word and character errors of the engine, used as the app uses it, on FLEURS dev (English, Telugu, Hindi) and
# the CS-FLEURS tuning half, against tests/baselines/speech.tsv. Prove: each clip gets the next clip's text.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"

folder=$TESTSETS
breaking && folder=$(shifted_texts)
measure "$folder" wer fleurs-en fleurs-te fleurs-hi cs-tel cs-hin
