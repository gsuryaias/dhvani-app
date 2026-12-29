#!/bin/bash
# A key typed with the single key: within 1.5 s of the press the recording is dropped without a word, and "Cancelled"
# is said only to who still holds 1 s later. Typed later, or before the press and told late, it changes nothing.
# Prove: the typing left out; the late key typed early; the key before the press told as one after it.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup

no_typing='s/\[\[step\]\]\nafter = 0\.8\ndo = "typed"\n//'

# Let go at 1.4 s: nothing arrives and nothing is said.
script=$(script_of typed-with-the-key)
breaking && change "$script" "$no_typing"
run_case "typed with the key" "$script"
expect '.inserted | length' 0 "texts"
expect '.recognized | length' 0 "recordings recognised"
expect "$MIC" "start 1, cancel 1" "microphone"
holds '[.pills[].pill] | index("cancelled") == null and index("nothing-heard") == null and index("hands-free") == null' \
  "something was said to who typed a letter"
end_case

# Still held 1 s after the key: "Cancelled".
script=$(script_of typed-with-the-key)
change "$script" 's/after = 0\.6\n/after = 2.0\n/'
breaking && change "$script" "$no_typing"
run_case "typed, and still held" "$script"
expect '.inserted | length' 0 "texts"
expect "$MIC" "start 1, cancel 1" "microphone"
holds '[.pills[].pill] | index("cancelled") != null' "who still held the key was not told"
holds '[.pills[].pill] | index("nothing-heard") == null and index("hands-free") == null' "something else was said"
end_case

# Typed 3 s after the press: the words arrive.
script=$(script_of typed-with-the-key)
change "$script" 's/after = 0\.8\n/after = 3.0\n/'
change "$script" 's/after = 0\.6\n/after_speech = 0.3\n/'
breaking && change "$script" 's/after = 3\.0\n/after = 0.8\n/'
run_case "typed after 3 s" "$script"
expect '.inserted | length' 1 "texts"
said '.inserted[0].text // ""' en-1 1
end_case

# A key from before the press, which the system only tells 0.2 s after it, as one gone down after 0.35 s before the
# press: the words arrive.
script=$(script_of typed-with-the-key)
change "$script" 's/after = 0\.8\ndo = "typed"\n/after = 0.2\ndo = "typed"\nsince = 0.55\n/'
change "$script" 's/after = 0\.6\n/after_speech = 0.3\n/'
breaking && change "$script" 's/since = 0\.55\n//'
run_case "typed just before the press" "$script"
expect '.inserted | length' 1 "texts"
said '.inserted[0].text // ""' en-1 1
end_case

verdict "a key typed with the key drops the recording, and one typed before it or long after changes nothing"
