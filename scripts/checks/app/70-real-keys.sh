#!/bin/bash
# The hotkey as a keyboard presses it, in the signed app: down, up, the sentence is in testpad, and testpad
# is still in front. First the keys pressed together, then the single key: Right Option, or the one in
# DHVANI_SINGLE_KEY (RightControl), for a Mac where another app takes Right Option too. All single keys go through
# the same code; what it said is which one was pressed.
# It takes the focus and presses keys, so it runs only when asked for: DHVANI_ATTENDED=1, hands off the keyboard.
# Prove: testpad refuses to paste, in each of the two rounds by itself.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness
need_posting

bundle testpad
app_may_paste
[ "$APP_MAY" = yes ] ||
  blocked "Dhvani.app may not paste into testpad: allow it under System & App Protection Override (plan/status/S2.md)"
[ -n "${DHVANI_ATTENDED:-}" ] ||
  blocked "takes the focus and presses keys: run it by hand with DHVANI_ATTENDED=1 and do not type meanwhile"
grep -qx 'screen locked: no' "$CHECK_TMP/doctor" || blocked "the screen is locked"
need_nobody_here

PRESSED=""
CAUGHT=""
# one_round <name> <keys> <label>: testpad in front, the app serving <keys>, one press and release, and the
# sentence in testpad. Each round is judged by itself, so that each is spoiled by itself.
one_round() {
  local name=$1 keys=$2 label=$3 flags="" status=0
  local dir=$CHECK_TMP/$name board=dev.dhvani.test.keys.$$.$1
  mkdir -p "$dir"
  PAD_TEXT=$dir/pad.txt
  breaking && flags=--refuse-paste
  # shellcheck disable=SC2086
  open -n --stdout "$dir/pad.out" --stderr "$dir/pad.err" "$DHVANI_ROOT/target/Testpad.app" --args \
    --out "$PAD_TEXT" --pasteboard "$board" --quit-after 60 $flags || die "testpad did not start"
  # It says so only once it is the app in front.
  for _ in $(seq 100); do
    grep -q '^ready pid=' "$dir/pad.out" 2>/dev/null && break
    sleep 0.1
  done
  PAD_PID=$(sed -n 's/^ready pid=\([0-9]*\).*/\1/p' "$dir/pad.out")
  [ -n "$PAD_PID" ] || die "testpad did not come to the front"
  STARTED="$STARTED $PAD_PID"

  open -n -g --stdout "$dir/serve" --stderr "$dir/serve.err" "$DHVANI_ROOT/target/Dhvani.app" --args \
    serve --board "$board" --keys "$keys" --seconds 15 || die "the app did not start"
  for _ in $(seq 100); do
    grep -q '^serving ' "$dir/serve" 2>/dev/null && break
    sleep 0.1
  done
  grep -q '^serving ' "$dir/serve" || fail "the app did not take $label: $(cat "$dir/serve.err")"
  # It ends by itself, and with the check if that is sooner.
  STARTED="$STARTED $(sed -n 's/^serving .* pid=\([0-9]*\)$/\1/p' "$dir/serve")"

  # Asked again here: bundling takes long enough for somebody to come back. A Dhvani was looked for above; ours is
  # one now.
  [ -n "$PRESSED" ] || need_quiet
  PRESSED=1
  PRESSES_KEYS=1
  # Let go whatever happens: a key left down would upset the whole Mac.
  KEY_HELD=$keys
  run_cli key down --keys "$keys" || status=$?
  sleep 0.6
  run_cli key up --keys "$keys" || status=$?
  [ "$status" = 0 ] || die "the keys could not be pressed"
  KEY_HELD=""
  sleep 2.5
  left_no_modifier "$label"

  local problems="" line
  for line in "key down" "key up"; do
    grep -qx "$line" "$dir/serve" || problems="$problems the app did not see '$line';"
  done
  [ "$(cat "$PAD_TEXT" 2>/dev/null)" = "dhvani test sentence " ] ||
    problems="$problems testpad holds '$(cat "$PAD_TEXT" 2>/dev/null)', not the sentence;"
  if ! grep -q '^testpad still in front: ' "$dir/serve"; then
    # In front is not enough: another app's panel can take the keyboard and stay behind it. The Claude app does,
    # 3 to 15 ms after a held Right Option is let go, when its keys for talking are on (29 December 2026).
    problems="$problems nobody read the text, so another app may have taken the keyboard;"
  elif ! grep -qx 'testpad still in front: true' "$dir/serve"; then
    problems="$problems testpad was not in front after the paste;"
  fi
  if breaking; then
    [ -n "$problems" ] || die "testpad refusing to paste was not caught with $label"
    CAUGHT="$CAUGHT [$label:$problems]"
  else
    [ -z "$problems" ] || fail "$label:$problems $(cat "$dir/serve")"
  fi
}

one_round together Control+Alt+F19 "Control+Option+F19"
case "${DHVANI_SINGLE_KEY:-RightOption}" in
RightOption) single="Right Option" ;;
RightControl) single="Right Control" ;;
*) die "DHVANI_SINGLE_KEY is RightOption or RightControl" ;;
esac
one_round single "${single/ /}" "$single"
! breaking || fail "the spoil of each round caught:$CAUGHT"
ok "pressed Control+Option+F19 and then $single, each let go: the app saw both, the sentence is in testpad, which stayed in front"
