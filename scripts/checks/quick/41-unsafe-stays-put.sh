#!/bin/bash
# `unsafe` only in crates/platform, crates/audio, crates/testpad and vendor.
# timeout: 120
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
make_tmp
cd "$DHVANI_ROOT"
[ -n "$(git ls-files -co --exclude-standard -- '*.rs' ':!:vendor/')" ] || blocked "there is no Rust code yet"
if breaking; then
  copy_checkout "$CHECK_TMP/copy"
  SPOIL_DIR=$CHECK_TMP/copy
  printf '\npub fn dhvani_planted_probe() {\n    unsafe { core::hint::unreachable_unchecked() }\n}\n' >>"$(planted_file)"
  git -C "$SPOIL_DIR" init -q
  cd "$SPOIL_DIR"
fi
git ls-files -z -co --exclude-standard -- '*.rs' ':!:vendor/' ':!:crates/platform/' ':!:crates/audio/' \
  ':!:crates/testpad/' | while IFS= read -r -d '' f; do
  if [ -f "$f" ]; then printf '%s\0' "$f"; fi
done >"$CHECK_TMP/files"
[ -s "$CHECK_TMP/files" ] || blocked "no Rust file outside the folders that may use unsafe"
found=$(xargs -0 /usr/bin/perl "$DHVANI_CHECKS/rust-scan.pl" unsafe <"$CHECK_TMP/files") || die "the scan itself failed"
if [ -n "$found" ]; then
  printf '%s\n' "$found" | head -n 20
  fail "unsafe code outside crates/platform, crates/audio, crates/testpad and vendor"
fi
ok "$(tr -cd '\0' <"$CHECK_TMP/files" | wc -c | tr -d ' ') files without unsafe"
