#!/bin/bash
# The packs and helpers in the model folder match their hashes.
# Prove: one byte is changed in a copy of one pack. The shared folder is not touched.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_models
dir=$(models_dir)
if breaking; then
  make_tmp
  copy_models "$CHECK_TMP/models"
  dir=$CHECK_TMP/models
  change_one_byte "$dir/ta-te-kn-ml.tzf"
fi
status=0
report=$("$DHVANI_CLI" --models "$dir" models verify) || status=$?
printf '%s\n' "$report"
bad=$(printf '%s\n' "$report" | grep '^bad ' || true)
if [ -n "$bad" ]; then
  if breaking; then
    grep -q 'ta-te-kn-ml' <<<"$bad" || die "another file is bad, not the changed one: $bad"
  fi
  fail "wrong hash: $(printf '%s' "$bad" | tr '\n' ' ')"
fi
for m in $REQUIRED_MODELS; do
  grep -q "^ok .*$m" <<<"$report" || die "models verify said nothing about $m"
done
[ "$status" = 0 ] || die "models verify exited $status although every line is ok"
ok "every pack and helper matches its hash"
