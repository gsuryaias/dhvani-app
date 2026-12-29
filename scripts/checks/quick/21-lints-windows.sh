#!/bin/bash
# The Windows code compiles and has no warning. This says "compiles", not "works".
# If it fails in a build script, something wants a C compiler for Windows:
# cargo tree --target x86_64-pc-windows-msvc -i cc
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
TARGET=x86_64-pc-windows-msvc
need_workspace
cd "$DHVANI_ROOT"
rustup target list --installed 2>/dev/null | grep -qx "$TARGET" || blocked "the Rust target $TARGET is not installed"
if breaking; then
  spoil_workspace lints-windows
  # Only a check for Windows can see this one.
  printf '\n#[cfg(windows)]\npub fn dhvani_planted_probe() {\n    let dhvani_planted = 1;\n}\n' >>"$(planted_file)"
  cd "$SPOIL_DIR"
fi
status=0
out=$(cargo clippy --workspace --all-targets --target "$TARGET" -- -D warnings 2>&1) || status=$?
if [ "$status" != 0 ]; then
  printf '%s\n' "$out" | tail -n 60
  if breaking; then
    grep -q 'unused variable.*dhvani_planted' <<<"$out" || die "clippy failed for another reason"
  fi
  fail "clippy for $TARGET found problems"
fi
ok "compiles for Windows without warnings (not run)"
