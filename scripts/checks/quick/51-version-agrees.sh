#!/bin/bash
# Cargo's version, the one macOS shows for the app and the newest heading in CHANGELOG.md are one number.
# Prove: a copy of the property list with another number.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_workspace
command -v plutil >/dev/null 2>&1 || blocked "plutil is missing (a Mac has it)"
make_tmp

plist=$DHVANI_ROOT/assets/mac/Dhvani-Info.plist
[ -f "$plist" ] || fail "there is no assets/mac/Dhvani-Info.plist"
[ -f "$DHVANI_ROOT/CHANGELOG.md" ] || fail "there is no CHANGELOG.md"
if breaking; then
  cp "$plist" "$CHECK_TMP/other.plist"
  plist=$CHECK_TMP/other.plist
  plutil -replace CFBundleShortVersionString -string 9.9.9 "$plist" >/dev/null || die "cannot spoil a copy"
fi

cargo_version=$(cargo metadata --offline --no-deps --format-version 1 --manifest-path "$DHVANI_ROOT/Cargo.toml" |
  jq -r '.packages[] | select(.name == "dhvani-app") | .version') || die "cargo metadata failed"
[ -n "$cargo_version" ] || die "cargo knows no dhvani-app"
shown=$(plutil -extract CFBundleShortVersionString raw -o - "$plist") || die "the property list has no version"
newest=$(awk '/^## / { sub(/^## /, ""); print; exit }' "$DHVANI_ROOT/CHANGELOG.md")

[ "$shown" = "$cargo_version" ] && [ "$newest" = "$cargo_version" ] ||
  fail "Cargo says $cargo_version, the property list says $shown, CHANGELOG.md begins with '$newest'"
ok "version $cargo_version in Cargo, in the property list and at the top of CHANGELOG.md"
