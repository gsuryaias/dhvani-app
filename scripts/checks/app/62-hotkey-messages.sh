#!/bin/bash
# The hotkey service's message for a press and a release reaches the app as KeyDown and KeyUp, and Esc as
# Cancel only while recording. A report does not silence it, a change while it is held lets go first, and a
# release that never comes does not leave it stuck. The message is made by the harness and put into its own
# queue: no key is pressed, and whether macOS sends it for a real key is check 70's to say.
# Prove: the program runs a run loop without handing out the application's events.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

flags=""
breaking && flags=--run-loop-only
# shellcheck disable=SC2086
"$HARNESS" hotkey --messages $flags >"$CHECK_TMP/messages" 2>&1 || die "the run broke: $(cat "$CHECK_TMP/messages")"
while IFS= read -r line; do
  grep -qxF "$line" "$CHECK_TMP/messages" || { cat "$CHECK_TMP/messages" >&2; fail "expected '$line'"; }
done <<'END'
press and release: [KeyDown { release_visible: true }, KeyUp]
esc while not recording: []
esc twice while recording: [Cancel, Cancel]
after a report: [KeyDown { release_visible: true }, KeyUp]
changed while held: [KeyDown { release_visible: true }, KeyUp]
Control+Alt+F19, a release lost, then another press: [KeyDown { release_visible: true }, KeyUp, KeyDown { release_visible: true }, KeyUp]
F19, a release lost, then another press: [KeyDown { release_visible: true }, KeyUp, KeyDown { release_visible: true }, KeyUp]
END
ok "press, release and Esc arrive; a report, a change while held and a lost release leave no hotkey stuck"
