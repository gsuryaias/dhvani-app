#!/bin/bash
# Quitting closes the microphone and frees Esc. A dictation that is still being
# recognised is written first, for at most 15 seconds. A text that was ready and
# held back is still handed over. No text written by the quit is typed: it is
# left on the clipboard.
# Prove: the key is let go instead of quitting; the inserter begins the paste
# inside insert, as it once did; recognition is quicker than the case that never
# ends needs.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
for name in quit-recording quit-with-text-held quit-while-writing quit-never-written; do
  script=$(script_of "$name")
  if breaking; then
    case $name in
      quit-while-writing) change "$script" 's/recognize_ms = 1000/recognize_ms = 1000\npaste_from_insert = true/' ;;
      quit-never-written) change "$script" 's/recognize_ms = 25000/recognize_ms = 100/' ;;
      *) change "$script" 's/do = "quit"/do = "release"/' ;;
    esac
  fi
  run_case "$name" "$script"
  holds '.quit' "it did not quit"
  holds '(.mic_open or .listening_for_cancel) | not' "the microphone or Esc is still taken"
  expect '.pills | last | .pill' hidden "pill at the end"
  expect '.document' "" "typed by the quit"
  holds '.clipboard == ([.inserted[].text] | join(""))' "what was written is not on the clipboard"
  case $name in
    quit-recording)
      expect '.inserted | length' 0 "texts"
      expect "$MIC" "start 1, cancel 1" "microphone"
      ;;
    quit-with-text-held)
      expect '.inserted | length' 1 "texts"
      said '.inserted[0].text // ""' en-1 1
      holds '.inserted[0].key_down // false' "the text was not handed over by the quit"
      expect "$MIC" "start 1, stop 1, start 2, cancel 2" "microphone"
      ;;
    quit-while-writing)
      expect '.inserted | length' 1 "texts"
      said '.inserted[0].text // ""' en-1 1
      holds "$RELEASES as \$r | .quit_at > \$r[0] + 0.9 and .quit_at < \$r[0] + 1.2" \
        "it did not end as soon as the words were written"
      expect "$MIC" "start 1, stop 1" "microphone, with the key pressed again while quitting"
      ;;
    quit-never-written)
      expect '.inserted | length' 0 "texts"
      # The quit is 0.1 s after the release.
      holds "$RELEASES as \$r | .quit_at > \$r[0] + 15.05 and .quit_at < \$r[0] + 15.15" \
        "it did not give up after 15 seconds"
      ;;
  esac
  end_case
done
verdict "closed down, with what could be written in 15 seconds"
