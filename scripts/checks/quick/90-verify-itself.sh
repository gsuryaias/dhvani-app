#!/bin/bash
# verify.sh gives the right exit code for a passing, failing, blocked, silent,
# crashing, hanging and non-executable check, and `prove` reports a check that
# cannot fail. A copy of verify.sh runs over made-up checks in a temporary tree
# with spaces in its path.
# Prove: the copy is replaced by one that always passes.
# timeout: 200
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
make_tmp
TREE="$CHECK_TMP/a tree with spaces"
mkdir -p "$TREE/scripts/checks"
cp "$DHVANI_ROOT/scripts/verify.sh" "$TREE/scripts/"
cp "$DHVANI_CHECKS/lib.sh" "$DHVANI_CHECKS/run-with-timeout.pl" "$TREE/scripts/checks/"
git -C "$TREE" init -q
if breaking; then
  printf '#!/bin/bash\necho "RESULT: PASS"\nexit 0\n' >"$TREE/scripts/verify.sh"
fi
# Nothing from the outer run may steer the inner ones.
unset BREAK DHVANI_CHECK_TIMEOUT DHVANI_CHECK_METRICS
cases=0
LOG=$CHECK_TMP/last.log

level() { rm -rf "$TREE/scripts/checks/$1"; mkdir -p "$TREE/scripts/checks/$1"; }

# add <level> <name> <body>
add() {
  {
    printf '#!/bin/bash\nset -euo pipefail\n. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"\n'
    printf '%s\n' "$3"
  } >"$TREE/scripts/checks/$1/$2"
  chmod +x "$TREE/scripts/checks/$1/$2"
}

# expect <what> <exit code> <text in the output, or ''> <arguments of verify.sh...>
expect() {
  local what=$1 want=$2 text=$3 got=0
  shift 3
  "$TREE/scripts/verify.sh" "$@" >"$LOG" 2>&1 || got=$?
  # Indented, so that an inner "fail:" line is not taken for this check's own.
  if [ "$got" != "$want" ]; then
    sed 's/^/    /' "$LOG"
    fail "$what: expected exit $want, got $got"
  fi
  if [ -n "$text" ] && ! grep -qF -- "$text" "$LOG"; then
    sed 's/^/    /' "$LOG"
    fail "$what: the output does not say '$text'"
  fi
  cases=$((cases + 1))
  ok "$what -> exit $got"
}

# one <what> <exit> <text> <body>: a quick level with just this check.
one() {
  level quick
  add quick "10-only check.sh" "$4"
  expect "$1" "$2" "$3" quick
}

level quick
expect "a level without checks is blocked" 77 "no checks yet" quick
one "a passing check" 0 "RESULT quick: PASS" 'ok "fine"'
one "a failing check" 1 "the answer was wrong" 'fail "the answer was wrong"'
one "a blocked check" 77 "nothing to test with" 'blocked "nothing to test with"'
one "a silent check that exits 0" 1 "printed nothing" 'exit 0'
one "a silent check that exits 77" 1 "printed nothing" 'exit 77'
one "a check that only writes to stderr" 1 "nothing on stdout" 'echo hello >&2'
one "a check that swallowed a failure" 1 "although it printed" '(fail "lost in a subshell") || true; echo done'
one "a failure hidden behind a blocked exit" 1 "then exited 77" '(fail "wrong") || true; blocked "later"'
one "a check that crashes by signal" 1 "crashed with signal" 'echo started; kill -SEGV $$'
one "a check that crashes with a code" 1 "exited 3" 'echo started; exit 3'
one "a check that dies on a missing command" 1 "exited 127" 'echo started; no_such_command_here'

level quick
add quick 10-hang.sh "echo started; sleep 60 & echo \$! >'$CHECK_TMP/child'; wait"
export DHVANI_CHECK_TIMEOUT=2
expect "a hanging check" 1 "timed out after 2 s" quick
unset DHVANI_CHECK_TIMEOUT
if ! breaking; then
  sleep 1
  ! kill -0 "$(cat "$CHECK_TMP/child")" 2>/dev/null || fail "the hanging check's child is still running"
  ok "what the hanging check started was stopped too"
fi

level quick
add quick 10-pass.sh 'ok "fine"'
add quick 20-forgotten.sh 'ok "fine"'
chmod -x "$TREE/scripts/checks/quick/20-forgotten.sh"
expect "a check that is not executable" 1 "not executable" quick

level quick
add quick 10-pass.sh 'ok "fine"'
add quick 20-blocked.sh 'blocked "not here"'
expect "blocked beats passed" 77 "RESULT quick: BLOCKED" quick
add quick 30-fail.sh 'fail "no"'
expect "failed beats blocked" 1 "RESULT quick: FAIL" quick

level quick
add quick 10-slow.sh "sleep 1; : >'$CHECK_TMP/first'; ok done"
add quick 05-alone.sh "# alone: yes
[ -e '$CHECK_TMP/first' ] || fail 'ran beside another check'
ok 'ran after the others'"
rm -f "$CHECK_TMP/first"
# The header must be near the top of the file for verify.sh to see it.
expect "a check marked alone runs after the others" 0 "" quick

# The package check had its limit on line 30, and was stopped at the level's own (29 December 2026).
level quick
{
  echo '#!/bin/bash'
  for _ in $(seq 40); do echo '# What this check looks at.'; done
  printf '# timeout: 1\necho started\nsleep 20\n'
} >"$TREE/scripts/checks/quick/10-long-comment.sh"
chmod +x "$TREE/scripts/checks/quick/10-long-comment.sh"
expect "a limit at the end of a long first comment counts" 1 "timed out after 1 s" quick

level quick
add quick 10-numbers.sh 'metric decode_ms 12.5; ok "measured"'
expect "a metric is shown" 0 "decode_ms=12.5" quick
if ! breaking; then
  jq -e '.result == "pass" and (.checks | length) == 1 and .checks[0].metrics.decode_ms == 12.5
         and has("commit") and has("uncommitted_changes") and has("time")' \
    "$TREE/target/verify/quick.json" >/dev/null || fail "the JSON report lacks a field or a number"
  ok "the JSON report holds the checks, numbers, commit and time"
fi

one "BREAK from outside does not spoil a normal run" 0 "" 'breaking && fail "spoiled"; ok "fine"'
export BREAK=1
expect "BREAK set by the caller is ignored" 0 "" quick
unset BREAK

level quick
add quick 10-good.sh 'x=right; breaking && x=wrong; [ $x = right ] || fail "got $x"; ok "$x"'
expect "prove accepts a check that fails when spoiled" 0 "caught" prove quick
add quick 20-blind.sh 'ok "I never look"'
expect "prove reports a check that cannot fail" 1 "CANNOT FAIL" prove quick

# prove_one <what> <exit> <text> <body>
prove_one() {
  level quick
  add quick 10-only.sh "$4"
  expect "$1" "$2" "$3" prove quick
}
prove_one "prove: a crash is not a proof" 1 "NOT PROVEN" 'if breaking; then echo x; exit 3; fi; ok fine'
prove_one "prove: exit 1 without saying why is not a proof" 1 "NOT PROVEN" 'if breaking; then echo x; exit 1; fi; ok fine'
prove_one "prove: silence is not a proof" 1 "NOT PROVEN" 'if breaking; then exit 1; fi; ok fine'
prove_one "prove: a broken spoil step is not a proof" 1 "NOT PROVEN" 'if breaking; then die "no copy"; fi; ok fine'
prove_one "prove: blocked stays blocked" 77 "BLOCKED" 'blocked "no models"'
level quick
expect "prove: a level without checks is blocked" 77 "no checks yet" prove quick

level quick
add quick 10-pass.sh 'ok "fine"'
expect "all: empty levels keep it from passing" 77 "RESULT all: BLOCKED" all
level engine
add engine 10-fail.sh 'fail "no"'
expect "all: one failure fails it" 1 "RESULT all: FAIL" all
level engine

saved=$DHVANI_CACHE
unset DHVANI_CACHE
printf 'DHVANI_CACHE="$HOME/from-file"\nOTHER=plain # note\nSNEAKY=$(echo ran)\n' >"$TREE/local.env"
one "local.env is read, \$HOME filled in, nothing executed" 0 "" \
  '[ "$DHVANI_CACHE" = "$HOME/from-file" ] || fail "cache is $DHVANI_CACHE"
   [ "$OTHER" = plain ] || fail "OTHER is $OTHER"
   [ "$SNEAKY" = "\$(echo ran)" ] || fail "SNEAKY is $SNEAKY"
   ok read'
export DHVANI_CACHE="$CHECK_TMP/already set"
one "a variable already set wins over local.env" 0 "" "[ \"\$DHVANI_CACHE\" = '$CHECK_TMP/already set' ] || fail \"cache is \$DHVANI_CACHE\"; ok kept"
export DHVANI_CACHE=$saved

status=0
"$TREE/scripts/verify.sh" nonsense >"$LOG" 2>&1 || status=$?
[ "$status" = 2 ] || fail "an unknown level should be bad usage (2), got $status"
ok "an unknown level -> exit 2"

metric cases "$((cases + 1))"
ok "verify.sh behaves"
