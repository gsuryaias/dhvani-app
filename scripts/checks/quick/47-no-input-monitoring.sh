#!/bin/bash
# The app itself neither watches keys in a way that needs macOS's Input Monitoring nor asks for that permission: a
# single key is heard without it. The harness and the probe, which measure with and without it, are not the app.
# Prove: a copy of the source with each of the ways put back, one at a time. Every one must be caught.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
make_tmp

ways='ListenEventAccess|Privacy_ListenEvent|InputMonitoring|input_monitoring|IOHIDRequestAccess|IOHIDCheckAccess|CGEventTapCreate|tap_create'

# found <folder>: the lines of the app's source that name one of the ways.
found() {
  (cd "$1" && grep -rnE "$ways" --include='*.rs' crates/app/src crates/core/src crates/audio/src crates/platform/src) || true
}

if breaking; then
  mkdir "$CHECK_TMP/copy" "$CHECK_TMP/copy/crates"
  for crate in app core audio platform; do
    mkdir "$CHECK_TMP/copy/crates/$crate"
    cp -R "$DHVANI_ROOT/crates/$crate/src" "$CHECK_TMP/copy/crates/$crate/src" || die "cannot copy the source"
  done
  spoiled=$CHECK_TMP/copy/crates/platform/src/mac/permissions.rs
  [ -f "$spoiled" ] || die "there is no mac/permissions.rs to spoil"
  cp "$spoiled" "$CHECK_TMP/whole"
  tried=0
  caught=0
  while IFS= read -r way; do
    cp "$CHECK_TMP/whole" "$spoiled"
    printf 'fn spoiled() { %s(); }\n' "$way" >>"$spoiled"
    tried=$((tried + 1))
    [ -z "$(found "$CHECK_TMP/copy")" ] || caught=$((caught + 1))
  done < <(tr '|' '\n' <<<"$ways")
  [ "$tried" -gt 0 ] && [ "$caught" -eq "$tried" ] || { echo "prove: only $caught of $tried were caught"; exit 0; }
  fail "all $tried ways that need Input Monitoring were caught"
fi

lines=$(found "$DHVANI_ROOT")
[ -z "$lines" ] || fail "the app names Input Monitoring again: $(head -n 3 <<<"$lines" | cut -c1-200)"
ok "the app watches its key without Input Monitoring and never asks for it"
