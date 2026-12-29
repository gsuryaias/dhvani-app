#!/bin/bash
# macOS starts the Mac app with the allocator's cache off, so that it never restarts itself and keeps its menu-bar
# icon; and the question about the microphone is true of hands-free too.
# Prove: a copy of the list without LSEnvironment, and one with the old question. Both must be caught.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
command -v plutil >/dev/null 2>&1 || blocked "plutil is missing (a Mac has it)"
make_tmp

plist=$DHVANI_ROOT/assets/mac/Dhvani-Info.plist
[ -f "$plist" ] || fail "there is no assets/mac/Dhvani-Info.plist"
for_cache=$plist
for_question=$plist
if breaking; then
  for_cache=$CHECK_TMP/no-environment.plist
  for_question=$CHECK_TMP/old-question.plist
  cp "$plist" "$for_cache" && plutil -remove LSEnvironment "$for_cache" >/dev/null || die "cannot spoil a copy"
  cp "$plist" "$for_question" && plutil -replace NSMicrophoneUsageDescription -string \
    "Dhvani listens only while you hold its key, and turns what you say into text on this Mac." \
    "$for_question" >/dev/null || die "cannot spoil a copy"
fi

problems=""
caught=0
value=$(plutil -extract LSEnvironment.MallocLargeCache raw -o - "$for_cache" 2>/dev/null) || value=missing
if [ "$value" != 0 ]; then
  problems="LSEnvironment.MallocLargeCache is $value, not 0"
  caught=$((caught + 1))
fi
said=$(plutil -extract NSMicrophoneUsageDescription raw -o - "$for_question" 2>/dev/null) || said=""
case $said in
  *"only when you use its key"*) ;;
  *)
    problems="${problems:+$problems; }the question about the microphone does not say 'only when you use its key'"
    caught=$((caught + 1))
    ;;
esac

if breaking && [ "$caught" -lt 2 ]; then
  echo "prove: only $caught of 2 spoiled copies were caught: ${problems:-none}"
  exit 0
fi
[ -z "$problems" ] || fail "$problems"
ok "macOS starts the app with MallocLargeCache=0, and asks for the microphone 'only when you use its key'"
