#!/bin/bash
# Each button of the setup window sends its event, without the window being shown, and closing it from the
# program sends none.
# Prove: every view says the microphone is refused, so the buttons of the steps are not there.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

flags=""
breaking && flags=--microphone-denied
# shellcheck disable=SC2086
"$HARNESS" window $flags >"$CHECK_TMP/window" 2>&1 || die "the window run broke: $(cat "$CHECK_TMP/window")"
while IFS= read -r line; do
  grep -qxF "$line" "$CHECK_TMP/window" || { cat "$CHECK_TMP/window" >&2; fail "expected '$line'"; }
done <<'END'
1-languages Hindi: Tick(Lang(hi), false)
1-languages Download: Download
1-downloading Start Now: StartNow
1-stopped Try Again: RetryDownload
2-microphone Not now: Later
2-microphone Allow Microphone: OpenSettings(Microphone)
2-microphone-allowed Continue: Continue
2-no-microphone Open Microphone Settings: OpenSettings(Microphone)
2-first-words Continue: Continue
3-pasting I will press: SkipPasting
3-pasting Open System Settings: OpenSettings(Paste)
3-allowed Continue: Continue
3-clipboard Not now: Later
3-clipboard Keep My Copy: PutBackClipboard(true)
3-clipboard-off Open Clipboard Settings: OpenSettings(ReadClipboard)
4-ready Open Dhvani when: OpenAtLogin(true)
4-ready Add more apps: OpenSettings(Paste)
4-ready Done: Done
4-not-ready Open Microphone Settings: OpenSettings(Microphone)
4-not-ready Not now: Later
3-clipboard-on Continue: Continue
shown: false
after close: 0 events
END
ok "21 buttons send their events, the window was never shown, and closing it in code said nothing"
