#!/bin/bash
# A change of the Right Option key reaches the app through the local monitor, the one for its own windows, as one
# press and one release. The events are made up here and put into the harness's own queue, so no key is pressed.
# And one the app posts to itself, as our Command+V is posted, is ignored. The count of typed keys is read after a
# press and no longer 1.8 s later, and another hotkey in its place takes the monitors away.
# Prove: the event is the left key's; the event posted to itself is told as another program's; the key is pressed
# again in the time when nothing should be read; no other hotkey takes its place.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

# run_button <flags>: the problems found, one to a line.
run_button() {
  "$HARNESS" hotkey --button "$@" >"$CHECK_TMP/button" 2>&1 || die "the run broke: $(cat "$CHECK_TMP/button")"
  grep -qx 'screen locked: yes' "$CHECK_TMP/button" && blocked "the screen is locked: a press behind it is nothing"
  grep -qx 'press and release: \[KeyDown { release_visible: true }, KeyUp\]' "$CHECK_TMP/button" ||
    echo "the event did not arrive as one press and one release"
  # The same event without the rules proves that it came through the monitor, and that ours say they are ours.
  grep -qx 'posted by ourselves: \[\]' "$CHECK_TMP/button" || echo "an event posted by the app itself was not ignored"
  [ "$(grep -cx 'heard of it: \[(61, true), (61, true)\]' "$CHECK_TMP/button")" = 1 ] ||
    echo "the event posted by the app itself did not arrive at all, or does not say it is ours"
  grep -qx 'the count was read: true' "$CHECK_TMP/button" || echo "the count was not read after a press"
  grep -qx 'and is read no more: true' "$CHECK_TMP/button" || echo "the count is still read 1.8 s after the last press"
  grep -qx 'with another hotkey: \[\]' "$CHECK_TMP/button" || echo "the monitors are still there under another hotkey"
  return 0
}

# spoiled <flag> <words of the problem it must cause>
spoiled() {
  local problems
  problems=$(run_button "$1")
  case $problems in
    *"$2"*) caught="$caught $1 ($(printf '%s' "$problems" | tr '\n' ';'))" ;;
    *) die "$1 was not caught: $problems" ;;
  esac
}

if breaking; then
  caught=""
  spoiled --left "did not arrive as one press"
  spoiled --stranger "posted by the app itself was not ignored"
  spoiled --press-again "still read"
  spoiled --keep-button "monitors are still there"
  fail "all four spoils caught:$caught"
fi
problems=$(run_button)
[ -z "$problems" ] || { cat "$CHECK_TMP/button" >&2; fail "$problems"; }
ok "Right Option through the local monitor: one down, one up, our own ignored; the timer stops, the monitors go"
