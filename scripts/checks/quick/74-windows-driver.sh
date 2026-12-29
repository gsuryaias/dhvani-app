#!/bin/bash
# The Windows driver reads its arguments as the checks under checks/windows give them. cargo test --workspace does
# not run the tests of an example, so they are run here.
# Prove: in a copy, the driver reads "down:" as a key let go.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_workspace
example=crates/platform/examples/drive_windows.rs
cd "$DHVANI_ROOT"
[ -f "$example" ] || fail "there is no $example"
if breaking; then
  spoil_workspace windows-driver
  sed 's/"down" => Step::Down(/"down" => Step::Up(/' "$example" >"$SPOIL_DIR/$example"
  cmp -s "$example" "$SPOIL_DIR/$example" && die "the copy of the driver was not spoiled"
  cd "$SPOIL_DIR"
fi
status=0
out=$(cargo test -p dhvani-platform --example drive_windows 2>&1) || status=$?
ran=$(printf '%s\n' "$out" | awk '/^test result:/ { n += $4 } END { print n + 0 }')
if [ "$status" != 0 ]; then
  printf '%s\n' "$out" | grep -E '(^error|FAILED|panicked|^failures)' | head -n 20 || true
  if breaking; then
    grep -q 'steps_are_read_or_refused.*FAILED' <<<"$out" || die "cargo test failed for another reason"
  fi
  fail "the driver's tests failed"
fi
[ "$ran" -gt 0 ] || fail "the driver has no tests"
metric driver_tests_run "$ran"
ok "$ran tests of the Windows driver passed"
