#!/bin/bash
# The workspace is formatted. Our own packages only: never `--all`, which would
# also visit vendor/tinyasr.
# timeout: 120
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_workspace
cd "$DHVANI_ROOT"
if breaking; then
  spoil_workspace format
  printf '\nfn   dhvani_planted ( ){ }\n' >>"$(planted_file)"
  cd "$SPOIL_DIR"
fi
status=0
out=$(cargo fmt --check 2>&1) || status=$?
if [ "$status" != 0 ]; then
  if breaking; then
    grep -q dhvani_planted <<<"$out" || die "cargo fmt failed for another reason: $out"
  fi
  printf '%s\n' "$out" | head -n 40
  fail "cargo fmt --check: the code is not formatted"
fi
ok "formatted"
