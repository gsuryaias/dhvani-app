#!/bin/bash
# Each control of the settings window sends its click, without the window being shown, and closing it from the
# program sends none.
# Prove: the microphone and the clipboard are refused, so what a click asks for is not the same.
# timeout: 600
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"
need_harness

flags=""
breaking && flags=--refused
# shellcheck disable=SC2086
"$HARNESS" settings click $flags >"$CHECK_TMP/clicks" 2>&1 || die "the clicking broke: $(cat "$CHECK_TMP/clicks")"
while IFS= read -r line; do
  grep -qxF "$line" "$CHECK_TMP/clicks" || { cat "$CHECK_TMP/clicks" >&2; fail "expected '$line'"; }
done <<'END'
ready Follow a change: FollowPause(false)
ready Put back: PutBack(false)
ready Leave out: LeaveOutFillers(false)
ready Open at login: OpenAtLogin(false)
ready Telugu: Language(Lang(te), false)
ready Add a language: AddLanguage
ready Edit dictionary: EditDictionary
ready Add Apps, Pasting: ShowMeHow { what: Paste, adding: true }
ready What's new: WhatsNew
ready Licences: Licences
ready Settings file: SettingsFile
ready Quit Dhvani: Quit
attention Show Me How, Pasting: ShowMeHow { what: Paste, adding: true }
attention Try Again, Hindi: RetryDownload
three-cards Show Me How, Microphone: ShowMeHow { what: Microphone, adding: false }
three-cards Download, Languages: Download
newer-files Update, 34 MB, Speech files: Update
press-to-paste Show Me How, Pasting: ShowMeHow { what: Paste, adding: false }
clipboard-refused Put back: OpenSettings(ReadClipboard)
clipboard-refused Show Me How, Put back: ShowMeHow { what: ReadClipboard, adding: false }
notes Edit dictionary: EditDictionary
ready Key,  > ⌥⇧Space: Key(KeySpec(Alt+Shift+Space))
ready Key,  > Right Option: Key(KeySpec(RightOption))
ready Key,  > Fn: Key(KeySpec(Fn))
ready Microphone,  > Desk Microphone: Microphone(Device(hidden))
ready Listen for,  > Telugu Only: Listen(Some(Lang(te)))
many-languages More languages > اردو: Language(Lang(ur), true)
three-cards Choose Another Key, Key > Right Option: Key(KeySpec(RightOption))
key-taken Choose Another Key, Key > Fn: Key(KeySpec(Fn))
key-taken Choose Another Key, under Key > Right Option: Key(KeySpec(RightOption))
shown: false
after close: 0 clicks
END
ok "30 controls and list lines send their clicks, the window was never shown, and closing it in code said nothing"
