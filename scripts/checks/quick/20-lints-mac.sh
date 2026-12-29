#!/bin/bash
# No compiler or clippy warning on this Mac, tests and examples included.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_workspace
cargo clippy --version >/dev/null 2>&1 || blocked "clippy is not installed"
cd "$DHVANI_ROOT"
if breaking; then
  spoil_workspace lints-mac
  printf '\npub fn dhvani_planted_probe() {\n    let dhvani_planted = 1;\n}\n' >>"$(planted_file)"
  cd "$SPOIL_DIR"
fi
status=0
out=$(cargo clippy --workspace --all-targets -- -D warnings 2>&1) || status=$?
if [ "$status" != 0 ]; then
  printf '%s\n' "$out" | tail -n 60
  if breaking; then
    grep -q 'unused variable.*dhvani_planted' <<<"$out" || die "clippy failed for another reason"
  fi
  fail "clippy -D warnings found problems"
fi
ok "no warnings on the Mac"
