#!/bin/bash
# The app watching a single key, at rest after a press, takes under 0.5 % of a processor over 30 s, and reads the
# count of typed keys no more. The press is made up and put into its own queue, so no key is pressed. The caller
# takes the screen lock and then the processor lock:
#   DHVANI_APP_LOCKED=1 lockf -k -t 1800 <cache>/app.lock lockf -k -t 1800 <cache>/cpu.lock <this check>
# Prove: the app asks for the state of the modifier keys every millisecond; a press is made up every second.
# alone: yes
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness
keys_app

"$HARNESS" report >"$CHECK_TMP/here" 2>&1 || die "the harness cannot report"
grep -qx 'screen locked: no' "$CHECK_TMP/here" || blocked "the screen is locked: a press behind it is nothing"

# looks: how often the app has read the count so far, by its last line that says so.
looks() { sed -n 's/^looks: //p' "$SERVE" | tail -n 1; }
# cpu_seconds: of the app, as `ps` counts them.
cpu_seconds() {
  ps -o time= -p "$SERVE_PID" | awk -F: '{ s = 0; for (i = 1; i <= NF; i++) s = s * 60 + $i; print s }'
}
# rest <name> <seconds> [harness flags]: opens the app, lets one made-up press and its watch pass, then sets PERCENT
# to what it took over <seconds>, and FROM and TO to how often the count had been read at both ends.
rest() {
  local name=$1 seconds=$2 before after
  shift 2
  serve_keys "$name" --keys RightOption --seconds $((seconds + 15)) --made-up-press "$@"
  sleep 4
  grep -qx 'key down' "$SERVE" && grep -qx 'key up' "$SERVE" || fail "the made-up press did not arrive: $(cat "$SERVE")"
  FROM=$(looks)
  before=$(cpu_seconds)
  sleep "$seconds"
  after=$(cpu_seconds)
  TO=$(looks)
  is_number "$before" && is_number "$after" || die "the app stopped while it was measured: $(cat "$SERVE.err")"
  is_number "$FROM" && is_number "$TO" || die "the app did not say how often it read the count: $(cat "$SERVE")"
  PERCENT=$(awk -v a="$before" -v b="$after" -v s="$seconds" 'BEGIN { printf "%.2f", (b - a) / s * 100 }')
}

if breaking; then
  rest again 6 --press-again
  [ "$TO" -gt "$FROM" ] || die "pressing again every second was not seen: read $FROM times, then $TO"
  metric spoil_looks_while_pressed_again "$((TO - FROM))"
  rest busy 30 --ask-every 1
else
  rest idle 30
  [ "$FROM" -gt 0 ] && [ "$TO" = "$FROM" ] || fail "the count is still read at rest: $FROM times after the press, then $TO"
fi
within_budget idle_cpu_percent "$PERCENT" 0.5 "% of a processor"
