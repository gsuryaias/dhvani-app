#!/bin/bash
# A recording ends when the Mac sleeps, the screen locks or another user takes over, the words kept. With nothing
# recorded only a cancel goes out, which does nothing and takes back a press the app had not come to. The
# observers are the real ones and the notices are made up: the workspace ones stay inside the harness, and the
# screen's go out under private names, never the real ones. Nothing sleeps or locks, no key is sent and no
# microphone is opened; the hotkey and Esc are registered for a few seconds.
# Prove: nothing watches for the notices.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
take_the_screen
need_harness

flags=""
breaking && flags=--no-observers
# shellcheck disable=SC2086
"$HARNESS" hotkey --away $flags >"$CHECK_TMP/away" 2>&1 || die "the run broke: $(cat "$CHECK_TMP/away")"
cat >"$CHECK_TMP/expected" <<'END'
idle: [Cancel, Cancel, Cancel]
held, then sleep: [KeyUp]
held, then another user: [KeyUp]
held, then lock: [KeyUp]
hands-free, then lock: [KeyDown { release_visible: false }, Cancel]
just pressed, then lock: [Cancel]
held, then sleep and lock: [KeyUp]
a release lost, then wake: [KeyUp]
the next press: [KeyDown { release_visible: true }]
a release lost, then the user is back: [KeyUp]
the next press: [KeyDown { release_visible: true }]
just pressed, then wake: []
a release lost, then unlock: [KeyUp]
END
diff "$CHECK_TMP/expected" "$CHECK_TMP/away" >"$CHECK_TMP/diff" ||
  fail "not what a user leaving should send: $(tr '\n' ' ' <"$CHECK_TMP/diff")"
ok "sleep, lock and another user each end a recording once; a release lost behind the lock is made up for"
