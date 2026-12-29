#!/bin/bash
# The app, opened by macOS, gets its sprout into the menu bar, runs without the allocator's cache and has its main
# menu. macOS refused the sprout when the app had restarted itself first, and said so only in its own log.
# Prove: the test build restarts once, and another input leaves the main menu out. Both must be caught.
# alone: yes
# timeout: 900
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"

need_mac
need_workspace
take_the_screen
pgrep -x Dhvani >/dev/null && blocked "a Dhvani is running: it would be in the way, so quit it first"
make_tmp
# The check is about what the app gets by itself, so nothing may hand it the variable.
unset MallocLargeCache

APP=$DHVANI_ROOT/target/Dhvani.app
E2E=$CHECK_TMP/e2e
APP_PID=""
REBUNDLE=""

# A line to the app's test socket; the first line of the answer.
ask() { printf '%s\n' "$1" | nc -w 20 -U "$E2E/s.sock" 2>/dev/null | sed -n '1p' || true; }

# Ends only the app this check opened.
end_app() {
  local i
  [ -n "$APP_PID" ] || return 0
  kill -0 "$APP_PID" 2>/dev/null || { APP_PID=""; return 0; }
  ask quit >/dev/null || true
  for i in $(seq 100); do kill -0 "$APP_PID" 2>/dev/null || break; sleep 0.1; done
  kill -0 "$APP_PID" 2>/dev/null && kill "$APP_PID" 2>/dev/null
  APP_PID=""
  return 0
}

# Leaves the normal app where the next step looks for it.
normal_app_again() {
  "$DHVANI_ROOT/scripts/bundle-mac.sh" dhvani >"$CHECK_TMP/bundle" 2>&1 || return 1
  ! /usr/bin/grep -q -a -F DHVANI_E2E_DIR "$APP/Contents/MacOS/Dhvani" || return 1
  REBUNDLE=""
}

# In place of mac.sh's: it also ends the app and puts the normal build back, however the check ends.
_cleanup() {
  end_app
  [ -n "$REBUNDLE" ] && { normal_app_again || echo "warning: the normal app was not bundled again" >&2; }
  [ -n "$CHECK_TMP" ] && rm -rf "$CHECK_TMP"
  return 0
}

"$DHVANI_ROOT/scripts/bundle-mac.sh" dhvani --features e2e >"$CHECK_TMP/bundle" 2>&1 ||
  { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "the test build could not be bundled"; }
REBUNDLE=1
# Without the test controls it would use the owner's own folders.
/usr/bin/grep -q -a -F DHVANI_E2E_DIR "$APP/Contents/MacOS/Dhvani" || die "this is not a test build: not opening it"

mkdir -p "$E2E"
switches=()
if breaking; then switches=(--env DHVANI_E2E_RESTART=1 --env DHVANI_E2E_NO_MENU=1); fi
start=$(date '+%Y-%m-%d %H:%M:%S')
# Opened as a person opens it. -g leaves the focus where it is.
open -n -g --env DHVANI_E2E_DIR="$E2E" ${switches[@]+"${switches[@]}"} \
  --stdout "$E2E/stdout" --stderr "$E2E/stderr" "$APP" || fail "open could not start the app"
for _ in $(seq 150); do [ -S "$E2E/s.sock" ] && break; sleep 0.1; done
[ -S "$E2E/s.sock" ] || { cat "$E2E/stderr" >&2 2>/dev/null; fail "the app did not open its test socket"; }
APP_PID=$(ask pid)
case $APP_PID in '' | *[!0-9]*) APP_PID=""; fail "the app did not say which process it is" ;; esac

# The system's own words about this process. A request for the icon's place says that it was asked for; a failed
# one says that macOS refused it. Silence proves neither.
system_log() {
  /usr/bin/log show --start "$start" --style compact \
    --predicate "processID == $APP_PID AND (eventMessage CONTAINS \"Requesting scene\" OR eventMessage CONTAINS \"scene activation failed\")" \
    >"$CHECK_TMP/system" 2>"$CHECK_TMP/system.err" ||
    blocked "the system log cannot be read: $(head -n 1 "$CHECK_TMP/system.err")"
  asked=$(grep -c 'Requesting scene .*com\.apple\.appkit\.status-items' "$CHECK_TMP/system" || true)
  refused=$(grep -c 'scene activation failed' "$CHECK_TMP/system" || true)
}
asked=0
for _ in $(seq 30); do
  system_log
  [ "$asked" -gt 0 ] && break
  sleep 1
done
[ "$asked" -gt 0 ] || blocked "the system log holds no request for a menu-bar item from the app after 30 s"
# A refused item is asked for again every second, and the line that says so comes a moment after the request.
sleep 4
system_log

place=$(ask icon)
logged=$E2E/logs/dhvani.log

problems=""
problem() { problems="${problems:+$problems; }$*"; }
# Each spoiled input has its own mark: two signs of one input must not stand for both.
saw_refusal=""
saw_no_menu=""
if [ "$refused" -gt 0 ]; then
  saw_refusal=1
  problem "macOS refused the menu-bar item: $refused of $asked requests failed"
  grep -m1 'scene activation failed' "$CHECK_TMP/system" | cut -c1-220 >&2
fi
# At the very top, and about as high as a menu bar. A refused icon sits below the screen with no height.
printf '%s' "$place" | awk -F, '{ exit !($2 >= 0 && $2 < 10 && $3 > 20 && $4 > 20 && $4 < 100) }' ||
  problem "the icon is not at the top of the screen (x,y,width,height: $place)"
grep -q 'cache off' "$logged" 2>/dev/null || problem "the app's log does not say that the cache is off"
menu_line=$(grep -m1 'main menu: ' "$logged" 2>/dev/null || true)
for title in "Settings…" "Close Window" "Quit Dhvani"; do
  case $menu_line in
    *"$title"*) ;;
    *) saw_no_menu=1; problem "the main menu has no line '$title'" ;;
  esac
done

end_app
normal_app_again || die "the normal app could not be bundled again"

if breaking; then
  if [ -z "$saw_refusal" ] || [ -z "$saw_no_menu" ]; then
    echo "prove: not every spoiled input was caught: ${problems:-none}"
    exit 0
  fi
fi
[ -z "$problems" ] || fail "$problems"
ok "macOS took the menu-bar item ($asked request, none refused), the icon is at $place, the cache is off and the main menu has its three lines"
