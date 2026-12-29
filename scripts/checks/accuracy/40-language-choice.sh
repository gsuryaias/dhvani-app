#!/bin/bash
# timeout: 600
# The language chosen among English, Telugu and Hindi for the first 0.5 s and 3 s of speech of every FLEURS dev
# clip, with nothing spoken before, the same language before, and another. At 0.5 s the speech detector hears
# nothing in some clips until silence is put around them; without that, English is 8 points lower. Prove: each
# language's list names another's clips.
. "$(cd "$(dirname "$0")" && pwd -P)/lib/eval.sh"

folder=$TESTSETS
if breaking; then
  folder=$(shifted_texts)
  # As many lines as before, so that only what is heard changes.
  for pair in en_us:te_in te_in:hi_in hi_in:en_us; do
    said=${pair%%:*} heard=${pair##*:}
    awk -F '\t' -v heard="$heard" 'BEGIN { OFS = "\t" } NR == FNR { file[NR] = $2; n = NR; next }
      { $2 = "../../../" heard "/audio/dev/" file[FNR % n + 1]; print }' \
      "$TESTSETS/fleurs/data/$heard/dev.tsv" "$TESTSETS/fleurs/data/$said/dev.tsv" \
      >"$folder/fleurs/data/$said/dev.tsv" || die "cannot write a list"
  done
fi
measure "$folder" right detect-0.5s detect-3s
