#!/bin/bash
# Right Option, in an app that macOS opened and that has no Input Monitoring: one press, and then a double-tap, are
# each heard once; it counts as held all the time it is down; a key typed while it is held is told as typed, with a
# time after the press. Held as on a keyboard, it stays held when another program's Command goes up with empty flags.
# And it stays held when the Command of our own paste goes up: that round runs in a harness started from the shell,
# because the copy may not post keys.
# It presses keys and takes the focus, so it runs only when asked for: DHVANI_ATTENDED=1, hands off the keyboard.
# It does not run beside a Dhvani, nor until the keyboard and mouse have been quiet for 60 s.
# Prove: the app listens for Right Control; the key goes down twice; the F19 is left out; the app asks whether the key
# is held by its key code; it asks the session's state only; our Command goes up with empty flags.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness
need_posting
[ -n "${DHVANI_ATTENDED:-}" ] ||
  blocked "takes the focus and presses keys: run it by hand with DHVANI_ATTENDED=1 and do not type meanwhile"
need_nobody_here

(cd "$DHVANI_ROOT" && cargo build -q -p dhvani-platform --example probe) >"$CHECK_TMP/build" 2>&1 ||
  { tail -n 20 "$CHECK_TMP/build" >&2; fail "the probe does not build"; }
PROBE=$(dirname "$HARNESS")/probe
[ -x "$PROBE" ] || die "the build did not produce the probe"
# A program just built starts slowly the first time, and the F19 must land between 0.6 and 1.1 s after its press:
# run it once with nothing to press.
"$PROBE" post --tap hid --min-idle 0 wait=1 >/dev/null 2>&1 || true
need_cli
"$HARNESS" report >"$CHECK_TMP/here" 2>&1 || die "the harness cannot report"
grep -qx 'screen locked: no' "$CHECK_TMP/here" || blocked "the screen is locked"
grep -qx 'secure input: no' "$CHECK_TMP/here" || blocked "secure keyboard entry is on: keys would not arrive"
shell_count=$("$HARNESS" serve --watch --seconds 0 | sed -n 's/^hardware keys counted: //p')
bundle testpad
keys_app

# seen <words>: how many lines of the app's output begin so.
seen() { grep -c "^$1" "$SERVE" 2>/dev/null || true; }

PRESSED=""
# first_press: the Mac still quiet, asked again after the building, before the first key this check presses.
first_press() {
  [ -n "$PRESSED" ] || need_quiet
  PRESSED=1
  PRESSES_KEYS=1
}

SERVE_PID=""
# done_with_it: ends the app of the round before, which would hear the next round's keys as well.
done_with_it() {
  [ -z "$SERVE_PID" ] || kill "$SERVE_PID" 2>/dev/null || true
  SERVE_PID=""
}

COUNTED=""
# begin <name> <key the app listens for> [harness flags]: testpad in front and the app watching.
begin() {
  local name=$1 keys=$2
  shift 2
  done_with_it
  testpad_in_front "$name-pad" "dev.dhvani.test.single.$$.$name"
  serve_keys "$name" --keys "$keys" --seconds 40 "$@"
  grep -qx 'input monitoring: no' "$SERVE" || blocked "the copy has Input Monitoring, so it proves nothing"
  count=$(sed -n 's/^hardware keys counted: //p' "$SERVE")
  is_number "$count" || die "no count of keys: $(cat "$SERVE")"
  [ "$count" -gt 0 ] || fail "the count of typed keys reads 0 without Input Monitoring"
  if [ -z "$COUNTED" ]; then
    COUNTED=1
    metric keys_counted_by_the_app "$count"
    metric keys_counted_by_the_shell "$shell_count"
    [ "$count" -ge "$shell_count" ] && [ "$count" -lt $((shell_count + 1000)) ] ||
      fail "the app counts $count keys, the shell $shell_count"
  fi
  sleep 0.5
}

key() { run_cli key "$@" --keys RightOption >/dev/null 2>"$CHECK_TMP/key"; }

# press <twice|once>: down, held, up. "twice" sends the press two times, as a watcher that doubles would hear it.
press() {
  first_press
  KEY_HELD=RightOption
  key down
  [ "$1" = once ] || key down
  sleep 0.6
  key up
  [ "$1" = once ] || key up
  KEY_HELD=""
  sleep 1.5
  left_no_modifier "a press"
}

double_tap() {
  key tap
  sleep 0.15
  key tap
  sleep 1.5
  left_no_modifier "a double-tap"
}

# typed <f19|none>: held for 1.4 s, with an F19 at the hardware level 0.8 s after the press.
typed() {
  local status=0
  first_press
  KEY_HELD=RightOption
  key down
  sleep 0.8
  if [ "$1" = f19 ]; then
    "$PROBE" post --tap hid --min-idle 0 +f19 -f19 >"$CHECK_TMP/f19" 2>&1 || status=$?
  fi
  # The probe stays 0.2 s after its press, so the key is let go about 1.4 s after it went down.
  sleep 0.4
  key up
  KEY_HELD=""
  [ "$status" = 77 ] && blocked "the F19 could not be pressed: $(cat "$CHECK_TMP/f19")"
  [ "$status" = 0 ] || die "the F19 could not be pressed: $(cat "$CHECK_TMP/f19")"
  sleep 1.5
  left_no_modifier "a key typed during a hold"
}

# other_program: Right Option held as on a keyboard, while another program's Command goes down, and up with empty
# flags, which tells the session that Option is up.
other_program() {
  local status=0
  first_press
  KEY_HELD=RightOption
  # A name no round has: the app of a round writes into the file of its name.
  "$PROBE" other-program --min-idle 0 >"$CHECK_TMP/held-by-probe" 2>&1 || status=$?
  KEY_HELD=""
  [ "$status" = 77 ] && blocked "the key could not be held: $(cat "$CHECK_TMP/held-by-probe")"
  [ "$status" = 0 ] || die "the key could not be held: $(cat "$CHECK_TMP/held-by-probe")"
  sleep 1
  left_no_modifier "another program's Command"
}

# pasted <name> [harness flags]: a harness of the shell, which may post, holds Command as a paste does; Right Option
# goes down meanwhile, as dhvani-cli presses it, and the Command goes up as the paste lets it go.
pasted() {
  local name=$1 pid
  shift
  done_with_it
  testpad_in_front "$name-pad" "dev.dhvani.test.single.$$.$name"
  first_press
  SERVE=$CHECK_TMP/$name
  # It lets its Command go within 3 s, and also when the check ends before that and ends it.
  "$HARNESS" serve --watch --keys RightOption --seconds 6 --paste-command "$@" >"$SERVE" 2>"$SERVE.err" &
  pid=$!
  STARTED="$STARTED $pid"
  for _ in $(seq 100); do
    grep -q '^command held' "$SERVE" && break
    sleep 0.05
  done
  grep -q '^command held' "$SERVE" || die "the harness held no Command: $(cat "$SERVE.err")"
  KEY_HELD=RightOption
  key down
  sleep 0.8
  key up
  KEY_HELD=""
  wait "$pid" || die "the harness broke: $(cat "$SERVE.err")"
  left_no_modifier "our own paste's Command"
}

# heard <downs> <ups> <what>
heard() {
  [ "$(seen 'key down')" = "$1" ] && [ "$(seen 'key up')" = "$2" ] ||
    problems="$problems $3 was heard as $(seen 'key down') down and $(seen 'key up') up, not $1 and $2;"
}

# held_throughout <what>: at every look while the key was down, and there were at least three, it counted as held.
held_throughout() {
  local no
  no=$(seen 'held: no')
  [ "$no" = 0 ] || problems="$problems $1 counted as let go at $no looks;"
  [ "$no" != 0 ] || [ "$(seen 'held: yes')" -ge 3 ] || problems="$problems $1 was looked at fewer than three times;"
}

# held_after_the_paste: the press during our Command is heard, and counts as held after that Command went up.
held_after_the_paste() {
  local after
  grep -qx 'command let go' "$SERVE" || die "the Command was never let go: $(cat "$SERVE")"
  after=$(sed -n '/^command let go$/,$p' "$SERVE")
  heard 1 1 "a press during our own paste"
  if printf '%s\n' "$after" | grep -q '^held: no'; then
    problems="$problems after our paste's Command went up the key counted as let go;"
  elif [ "$(printf '%s\n' "$after" | grep -c '^held: yes')" -lt 3 ]; then
    problems="$problems after our paste's Command went up the key was looked at fewer than three times;"
  fi
}

# spoil <what was spoiled> <words of the problem it must cause>
spoil() {
  case $problems in
    *"$2"*) caught="$caught [$1:$problems]" ;;
    *) die "$1 was not caught: $problems" ;;
  esac
  problems=""
}

problems=""
if breaking; then
  caught=""
  begin control RightControl
  press once
  heard 1 1 "a press of Right Option"
  spoil "listening for another key" "was heard as 0 down"
  begin twice RightOption
  press twice
  heard 1 1 "a press sent twice"
  spoil "a press sent twice" "was heard as 2 down"
  begin silent RightOption
  typed none
  [ "$(seen 'typed since +')" -gt 0 ] || problems=" nothing was told as typed;"
  spoil "leaving the F19 out" "nothing was told as typed"
  begin bycode RightOption --held-by key
  press once
  held_throughout "a press"
  spoil "asking by the key code" "counted as let go"
  begin session RightOption --held-by session
  other_program
  held_throughout "a press with another program's Command"
  spoil "asking the session's state only" "counted as let go"
  pasted empty --empty-release
  held_after_the_paste
  spoil "our Command up with empty flags" "counted as let go"
  fail "all six spoils caught:$caught"
fi

begin app RightOption
press once
heard 1 1 "a press"
held_throughout "a press of 0.6 s"
double_tap
heard 3 3 "a press and then a double-tap"
before=$(seen 'typed since +')
typed f19
heard 4 4 "a press, a double-tap and a held key"
[ "$(seen 'typed since +')" -gt "$before" ] || problems="$problems the F19 typed while the key was held was not told;"
[ -z "$problems" ] || { cat "$SERVE" >&2; fail "$problems"; }
begin other RightOption
other_program
heard 1 1 "a press held as on a keyboard"
held_throughout "a press with another program's Command"
[ -z "$problems" ] || { cat "$SERVE" >&2; fail "$problems"; }
pasted paste
held_after_the_paste
[ -z "$problems" ] || { cat "$SERVE" >&2; fail "$problems"; }
ok "without Input Monitoring: heard once each, held while down, an F19 told; held through both kinds of Command up"
