#!/bin/bash
# The download that Apple approved, as somebody else's Mac meets it: package-mac.sh --judge on the image in
# target/package/. The image and the app have their tickets, Gatekeeper calls the image Notarized Developer ID, the
# app may be given out, its signature has Apple's time stamp, it asks for one entitlement and its certificates hold
# no e-mail address. Only for an image that was approved (package-mac.sh --approved): without one, and without the
# internet, which stapler needs to ask Apple's server, this is blocked and nothing of Apple's is called. It prints
# facts and never what the tools say, which holds the owner's legal name.
# Prove: with an approved image, a byte of it changed, and the app's ticket taken out of a copy of the app, where
# only stapler is asked. Without one there is nothing to spoil: it ends with 77 under BREAK=1 too. Check 98 spoils
# these rules with stand-ins.
# alone: yes
# timeout: 300
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/package.sh"
[ "$(uname -s)" = Darwin ] || blocked "needs a Mac"
for tool in codesign diskutil hdiutil ditto xcrun route; do
  command -v "$tool" >/dev/null 2>&1 || blocked "$tool is missing"
done

version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p' "$DHVANI_ROOT/Cargo.toml")
# Check 98 names a folder of its own.
folder=${DHVANI_APPROVED_DIR:-$DHVANI_ROOT/target/package}
image=$folder/Dhvani-$version.dmg
[ -f "$image" ] ||
  blocked "there is no image of version $version in target/package/: scripts/package-mac.sh has not made one there"
# Read from the file, which asks nobody. Only an image signed for it is put to Apple.
said=$(codesign -dvvv "$image" 2>&1 || true)
grep -q '^Authority=Developer ID Application:' <<<"$said" ||
  blocked "the image in target/package/ is not signed with a Developer ID (not approved), so nothing is asked of Apple"
route -n get default >/dev/null 2>&1 || blocked "no way to the internet, and stapler asks Apple's server"

make_tmp
trap 'eject_image "$CHECK_TMP/mnt"; _cleanup' EXIT

judge() { bash "$DHVANI_ROOT/scripts/package-mac.sh" --judge "$1" >"$CHECK_TMP/judge.log" 2>&1; }

if ! breaking; then
  status=0
  judge "$image" || status=$?
  # package-mac.sh says only facts of its own, never what a tool said.
  grep '^package-mac: ' "$CHECK_TMP/judge.log" || true
  [ "$status" != 77 ] || blocked "the image cannot be judged here"
  [ "$status" = 0 ] ||
    fail "$(sed -n 's/^package-mac: //p' "$CHECK_TMP/judge.log" | tail -n 1)"
  ok "approved, as another Mac will find it"
  exit 0
fi

missed=""
cp "$image" "$CHECK_TMP/changed.dmg"
change_one_byte "$CHECK_TMP/changed.dmg"
status=0
judge "$CHECK_TMP/changed.dmg" || status=$?
[ "$status" = 1 ] || missed="a changed byte"
mount_image "$image" "$CHECK_TMP/mnt" || die "cannot mount the image"
ditto "$CHECK_TMP/mnt/Dhvani.app" "$CHECK_TMP/Dhvani.app" || die "cannot copy the app out"
eject_image "$CHECK_TMP/mnt"
rm "$CHECK_TMP/Dhvani.app/Contents/CodeResources" || die "the app in the image has no ticket to take out"
! xcrun stapler validate "$CHECK_TMP/Dhvani.app" >/dev/null 2>&1 ||
  missed="${missed:+$missed, }an app without its ticket"
if [ -n "$missed" ]; then
  echo "prove: not caught: $missed"
  exit 0
fi
fail "both spoils were caught: a changed byte, and an app without its ticket"
