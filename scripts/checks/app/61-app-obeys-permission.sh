#!/bin/bash
# The signed app, with only its own permissions, does what they allow: without the one for pasting it types
# nothing and leaves the text on the clipboard; with it, the text arrives. The pasteboard is a private one.
# Prove: it is pointed at a process that is not testpad.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness
bundle testpad
app_may_paste

start_testpad obeys
pid=$PAD_PID
breaking && pid=1
# Started with open, so that macOS answers for the app and not for this shell.
/usr/bin/perl -e 'alarm 40; exec @ARGV' open -n -g -W --stdout "$CHECK_TMP/paste" --stderr "$CHECK_TMP/paste.err" \
  "$DHVANI_ROOT/target/Dhvani.app" --args paste --board "$BOARD" --pid "$pid" --texts 1 --allowed ask ||
  die "the app did not finish: $(cat "$CHECK_TMP/paste.err" 2>/dev/null)"

focus_stayed
if [ "$APP_MAY" = no ]; then
  outcome_at 1 'Waiting(NotAllowed)' >/dev/null
  outcome_at 1 'OnClipboard(NotAllowed)' >/dev/null
  testpad_holds ""
  said "board: text=p001;"
  ok "the app is not allowed to paste: it typed nothing and left the text on the pasteboard, $FOCUS"
  exit 0
fi
outcome_at 1 'Pasted(Restored)' >/dev/null
testpad_holds "p001;"
said "board: as before"
ok "the app is allowed to paste into testpad, and did, $FOCUS"
