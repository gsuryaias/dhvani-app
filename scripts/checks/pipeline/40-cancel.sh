#!/bin/bash
# Esc throws a recording away, held or hands-free: nothing is recognised or typed.
# Prove: Esc is replaced by another press of the key.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/sim.sh"
sim_setup
for name in cancel-held cancel-hands-free; do
  script=$(script_of "$name")
  breaking && change "$script" 's/do = "esc"/do = "press"\n[[step]]\nafter = 0.1\ndo = "release"/'
  run_case "$name" "$script"
  expect '.inserted | length' 0 "texts"
  expect '.recognized | length' 0 "recordings recognised"
  expect '.history | length' 0 "texts kept for copying"
  holds '[.pills[].pill] | index("cancelled") != null' "nothing said that it was cancelled"
  holds '[.mic[] | select(.op == "stop")] | length == 0' "the recording was stopped, not cancelled"
  holds '.listening_for_cancel | not' "Esc is still taken"
  end_case
done
verdict "cancelled, held and hands-free"
