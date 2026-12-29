#!/bin/bash
# The guide only shows. No file of it sends a key or a click to another program, presses or sets anything in
# another app, moves the pointer, runs a script or resets a permission. The CGRequest…Access questions are
# allowed: they ask macOS and do nothing. (`click_card_by_mouse` in mac/setup.rs hands an NSEvent to Dhvani's
# own panel, for the harness; it reaches no other program.)
# Prove: a copy with one such line added.
# timeout: 60
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"

files="crates/platform/src/mac/setup.rs crates/platform/src/mac/guide_card.rs
crates/platform/src/mac/permissions.rs crates/app/src/setup.rs crates/app/src/app_guide.rs"
words='new_keyboard_event|new_mouse_event|CGEvent::post|post_to_pid|CGEventPost|keys::|AXUIElementPerformAction|AXUIElementSetAttributeValue|CGWarpMouseCursorPosition|NSAppleScript|osascript|tccutil'

make_tmp
for file in $files; do
  mkdir -p "$CHECK_TMP/tree/$(dirname "$file")" || die "cannot make a folder"
  cp "$DHVANI_ROOT/$file" "$CHECK_TMP/tree/$file" || die "no file $file"
done
if breaking; then
  printf '\n// CGWarpMouseCursorPosition\n' >>"$CHECK_TMP/tree/crates/app/src/app_guide.rs"
fi
status=0
# shellcheck disable=SC2086
found=$(cd "$CHECK_TMP/tree" && grep -nE "$words" $files) || status=$?
[ "$status" -le 1 ] || die "grep failed"
[ -z "$found" ] || { printf '%s\n' "$found" >&2; fail "the guide holds a way to act on the Mac by itself"; }
ok "no key, click, pointer, script or reset in the guide's five files"
