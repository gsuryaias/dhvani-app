#!/bin/bash
# The unit tests pass, and there are some.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_workspace
cd "$DHVANI_ROOT"
if breaking; then
  spoil_workspace unit-tests
  printf '\n#[test]\nfn dhvani_planted() {\n    panic!("planted failure");\n}\n' >>"$(planted_file)"
  cd "$SPOIL_DIR"
fi
status=0
out=$(cargo test --workspace --no-fail-fast 2>&1) || status=$?
# Only tests that passed count: an ignored one proves nothing.
ran=$(printf '%s\n' "$out" | awk '/^test result:/ { n += $4 } END { print n + 0 }')
if [ "$status" != 0 ]; then
  printf '%s\n' "$out" | grep -E '(^error|FAILED|panicked|^failures)' | head -n 30 || true
  printf '%s\n' "$out" | tail -n 15
  if breaking; then
    grep -q 'dhvani_planted.*FAILED' <<<"$out" || die "cargo test failed for another reason"
  fi
  fail "cargo test failed"
fi
metric tests_run "$ran"
[ "$ran" -gt 0 ] || fail "cargo test ran no tests at all"
ok "$ran tests passed"
