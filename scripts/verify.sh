#!/bin/bash
# Usage: scripts/verify.sh <quick|engine|accuracy|pipeline|app|all>
#        scripts/verify.sh prove <level>
#
# Runs every script in scripts/checks/<level>/. To add a check, add a file.
# Exit 0: everything ran and passed. 1: something failed. 77: something could
# not run. In prove mode every check spoils its own input (BREAK=1) and must
# then fail.
#
# A check's header may say:
#   # alone: yes      run by itself, after the others (speed checks)
#   # timeout: 600    seconds, when the level's default is too short
# DHVANI_CHECK_TIMEOUT overrides every timeout.
set -uo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd -P)
cd "$ROOT" || exit 1
# shellcheck source=checks/lib.sh
. "$ROOT/scripts/checks/lib.sh"

LEVELS="quick engine accuracy pipeline app"
usage() {
  echo "usage: scripts/verify.sh <quick|engine|accuracy|pipeline|app|all>" >&2
  echo "       scripts/verify.sh prove <level>" >&2
  exit 2
}

MODE=run
if [ "${1:-}" = prove ]; then MODE=prove; shift; fi
[ $# = 1 ] || usage
LEVEL=$1
case " $LEVELS all " in *" $LEVEL "*) ;; *) usage ;; esac

for tool in /usr/bin/perl jq git; do
  command -v "$tool" >/dev/null 2>&1 || { echo "blocked: $tool is missing" >&2; exit 77; }
done
command -v cargo >/dev/null 2>&1 || { [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"; }

# BREAK spoils inputs. It must come from this script alone.
if [ "$MODE" = prove ]; then export BREAK=1; else unset BREAK; fi
# A dhvani-cli named in the environment could be an old one.
unset DHVANI_CLI
DHVANI_LOAD_AT_START=$(load_1m 2>/dev/null || echo 0)
export DHVANI_LOAD_AT_START

OUT=$ROOT/target/verify
RUNNER=$ROOT/scripts/checks/run-with-timeout.pl
PIDS=""
stop_all() {
  local p
  for p in $PIDS; do kill -TERM "$p" 2>/dev/null; done
  wait
  echo "stopped before the end: nothing is proven" >&2
  exit 130
}
trap stop_all INT TERM HUP

default_timeout() {
  case $1 in quick) echo 900 ;; engine | pipeline) echo 300 ;; *) echo 600 ;; esac
}
level_limit() {
  case $1 in accuracy) echo 180 ;; app) echo 600 ;; *) echo 60 ;; esac
}

# header <file> <key>: from the first 20 lines, or the comment the file begins with, however long that is.
header() {
  { head -n 20 "$1"; sed '/^#/!q' "$1"; } 2>/dev/null | sed -n "s/^#[[:space:]]*$2:[[:space:]]*\([A-Za-z0-9]*\).*/\1/p" | head -n 1
}

# start_check <level> <file>: starts it in the background.
start_check() {
  local level=$1 file=$2 name limit
  name=$(basename "$file")
  limit=${DHVANI_CHECK_TIMEOUT:-$(header "$file" timeout)}
  case $limit in '' | *[!0-9]*) limit=$(default_timeout "$level") ;; esac
  echo "$limit" >"$LOGS/$name.limit"
  DHVANI_CHECK_METRICS="$LOGS/$name.metrics" /usr/bin/perl "$RUNNER" "$limit" "$LOGS/$name.result" "$file" \
    </dev/null >"$LOGS/$name.out" 2>"$LOGS/$name.err" &
  PIDS="$PIDS $!"
}

first_line() { # first_line <prefix> <files...>
  local prefix=$1
  shift
  grep -h -m 1 "^$prefix" "$@" 2>/dev/null | head -n 1
}

# judge <name>: sets VERDICT, REASON, CODE and SECONDS_TAKEN.
judge() {
  local name=$1 out=$LOGS/$1.out err=$LOGS/$1.err code signal timed_out
  CODE=null
  SECONDS_TAKEN=0
  REASON=""
  if [ -f "$LOGS/$name.noexec" ]; then
    VERDICT=fail
    REASON="not executable (chmod +x), so it did not run"
  elif ! read -r code signal timed_out SECONDS_TAKEN 2>/dev/null <"$LOGS/$name.result"; then
    VERDICT=fail
    SECONDS_TAKEN=0
    REASON="the runner gave no result"
  elif [ "$timed_out" = 1 ]; then
    VERDICT=fail
    REASON="timed out after $(cat "$LOGS/$name.limit") s"
  elif [ "$signal" != 0 ]; then
    CODE=$((128 + signal))
    VERDICT=fail
    REASON="crashed with signal $signal"
  else
    CODE=$code
    if ! grep -q '[^[:space:]]' "$out" "$err" 2>/dev/null; then
      VERDICT=fail
      REASON="printed nothing (exit $code)"
    elif [ "$code" = 77 ] && grep -q '^fail: ' "$out" "$err" 2>/dev/null; then
      VERDICT=fail
      REASON="printed a failure and then exited 77"
    elif [ "$code" = 77 ]; then
      VERDICT=blocked
      REASON=$(grep -h '^blocked: ' "$err" "$out" 2>/dev/null | tail -n 1)
      REASON=${REASON#blocked: }
      REASON=${REASON:-no reason given}
    elif [ "$code" = 0 ]; then
      if ! grep -q '[^[:space:]]' "$out" 2>/dev/null; then
        VERDICT=fail
        REASON="exited 0 but printed nothing on stdout"
      elif grep -q -e '^fail: ' -e '^blocked: ' -e '^error: ' "$out" "$err" 2>/dev/null; then
        VERDICT=fail
        REASON="exited 0 although it printed a failure or blocked line"
      else
        VERDICT=pass
      fi
    else
      VERDICT=fail
      REASON=$(first_line 'fail: ' "$err" "$out")
      REASON=${REASON:-$(first_line 'error: ' "$err" "$out")}
      REASON=${REASON:-exited $code}
      REASON=${REASON#fail: }
    fi
  fi

  [ "$MODE" = prove ] || return 0
  # A spoiled check must say what it caught. Crashing is not catching.
  case $VERDICT in
    pass)
      VERDICT=cannot-fail
      REASON="still passed with spoiled input"
      ;;
    blocked) ;;
    fail)
      if [ "$CODE" = 1 ] && grep -q '^fail: ' "$out" "$err" 2>/dev/null; then
        VERDICT=caught
      else
        VERDICT=not-proven
        REASON="broke for another reason: $REASON"
      fi
      ;;
  esac
}

# run_level <level>: prints the table, writes the report, returns 0, 1 or 77.
run_level() {
  local level=$1 dir=$ROOT/scripts/checks/$1 suffix="" file name later="" names="" count=0
  local started failed=0 held=0 result status metrics commit dirty report seconds shown
  [ "$MODE" = prove ] && suffix=.prove
  LOGS=$OUT/logs/$level$suffix
  rm -rf "$LOGS"
  mkdir -p "$LOGS" || return 1
  report=$OUT/$level$suffix.json
  rm -f "$report"
  started=$(date +%s)
  commit=$(git -C "$ROOT" rev-parse --verify -q HEAD 2>/dev/null || echo unknown)
  dirty=false
  [ -n "$(git -C "$ROOT" status --porcelain 2>/dev/null)" ] && dirty=true

  # Every file in the folder is a check, except hidden files, notes and subfolders.
  for file in "$dir"/*; do
    [ -e "$file" ] || [ -L "$file" ] || continue
    [ -d "$file" ] && continue
    case $file in *.md) continue ;; esac
    count=$((count + 1))
  done

  # Built once per run, before any check, so that none can test an old copy.
  unset DHVANI_CLI
  if [ "$count" -gt 0 ] && [ "$level" != quick ] && [ -f "$ROOT/crates/cli/Cargo.toml" ]; then
    echo "building dhvani-cli (release)..."
    if DHVANI_CLI=$(build_cli 2>"$LOGS/build.log") && [ -x "$DHVANI_CLI" ]; then
      export DHVANI_CLI
      case ":$PATH:" in *":$(dirname "$DHVANI_CLI"):"*) ;; *) PATH=$(dirname "$DHVANI_CLI"):$PATH ;; esac
    else
      unset DHVANI_CLI
      tail -n 20 "$LOGS/build.log" | sed -e "s|$HOME|~|g" -e 's/^/    /'
      echo "FAIL  dhvani-cli does not build, so no check of $level ran"
      write_report "$level" fail "$commit" "$dirty" "$report" 0 "dhvani-cli does not build"
      return 1
    fi
  fi

  PIDS=""
  for file in "$dir"/*; do
    [ -e "$file" ] || [ -L "$file" ] || continue
    [ -d "$file" ] && continue
    case $file in *.md) continue ;; esac
    name=$(basename "$file")
    names="$names$name
"
    if [ ! -x "$file" ]; then
      : >"$LOGS/$name.noexec"
    elif [ "$level" = app ] || [ "$(header "$file" alone)" = yes ]; then
      later="$later$file
"
    else
      start_check "$level" "$file"
    fi
  done
  wait
  PIDS=""
  while IFS= read -r file; do
    [ -n "$file" ] || continue
    start_check "$level" "$file"
    wait
    PIDS=""
  done <<EOF_LATER
$later
EOF_LATER

  echo
  printf 'verify %s%s | commit %s%s\n' "$([ "$MODE" = prove ] && echo 'prove ')" "$level" "${commit:0:12}" \
    "$([ "$dirty" = true ] && echo ' + uncommitted changes')"
  printf '  %-44s %-12s %7s\n' check result seconds
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    judge "$name"
    REASON=$(short_path "$REASON")
    REASON=${REASON:0:400}
    case $VERDICT in
      pass | caught) shown=$VERDICT ;;
      blocked) shown=BLOCKED; held=$((held + 1)) ;;
      fail) shown=FAIL; failed=$((failed + 1)) ;;
      cannot-fail) shown='CANNOT FAIL'; failed=$((failed + 1)) ;;
      not-proven) shown='NOT PROVEN'; failed=$((failed + 1)) ;;
    esac
    printf '  %-44s %-12s %7s\n' "$name" "$shown" "$SECONDS_TAKEN"
    [ -n "$REASON" ] && printf '      %s\n' "$REASON"
    if [ -s "$LOGS/$name.metrics" ]; then
      printf '      %s\n' "$(awk -F '\t' '{ printf "%s%s=%s", (NR > 1 ? " " : ""), $1, $2 }' "$LOGS/$name.metrics")"
    fi
    case $VERDICT in
      fail | not-proven)
        cat "$LOGS/$name.out" "$LOGS/$name.err" 2>/dev/null | tail -n 12 | cut -c 1-300 | sed -e "s|$HOME|~|g" -e 's/^/      | /'
        ;;
    esac
    metrics='{}'
    [ -s "$LOGS/$name.metrics" ] &&
      metrics=$(jq -Rn '[inputs | split("\t") | {(.[0]): (.[1] | tonumber? // .)}] | add // {}' <"$LOGS/$name.metrics")
    jq -n --arg name "$name" --arg result "$VERDICT" --arg reason "$REASON" --argjson exit "$CODE" \
      --argjson seconds "$SECONDS_TAKEN" --argjson metrics "$metrics" \
      '{name: $name, result: $result, exit: $exit, seconds: $seconds, reason: $reason, metrics: $metrics}' \
      >"$LOGS/$name.json"
  done <<EOF_NAMES
$names
EOF_NAMES

  seconds=$(($(date +%s) - started))
  if [ "$count" = 0 ]; then
    result=blocked status=77
    echo "  blocked: no checks yet"
  elif [ "$failed" -gt 0 ]; then
    result=fail status=1
  elif [ "$held" -gt 0 ]; then
    result=blocked status=77
  else
    result=pass status=0
  fi
  write_report "$level" "$result" "$commit" "$dirty" "$report" "$seconds" \
    "$([ "$count" = 0 ] && echo 'no checks yet')"
  [ "$seconds" -gt "$(level_limit "$level")" ] && [ "$MODE" = run ] &&
    echo "  note: took ${seconds} s. The limit for $level is $(level_limit "$level") s once built"
  printf 'RESULT %s: %s (%s checks, %s failed, %s blocked, %s s)\n' \
    "$level" "$(echo "$result" | tr '[:lower:]' '[:upper:]')" "$count" "$failed" "$held" "$seconds"
  [ "$MODE" = prove ] && [ "$result" = pass ] && echo "every check failed when its input was spoiled"
  echo "report: ${report#"$ROOT"/}"
  return "$status"
}

# write_report <level> <result> <commit> <dirty> <file> <seconds> <note>
write_report() {
  local f
  {
    for f in "$LOGS"/*.json; do
      [ -f "$f" ] && cat "$f"
    done
  } | jq -s --arg level "$1" --arg mode "$MODE" --arg result "$2" --arg commit "$3" --argjson dirty "$4" \
    --arg time "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --argjson seconds "$6" --arg note "$7" \
    --argjson load "${DHVANI_LOAD_AT_START:-0}" \
    '{level: $level, mode: $mode, result: $result, commit: $commit, uncommitted_changes: $dirty,
      time: $time, seconds: $seconds, load_at_start: $load, note: $note, checks: .}' >"$5"
}

mkdir -p "$OUT" || exit 1
if [ "$LEVEL" != all ]; then
  run_level "$LEVEL"
  exit $?
fi

overall=0
reports=""
suffix=""
[ "$MODE" = prove ] && suffix=.prove
for level in $LEVELS; do
  status=0
  run_level "$level" || status=$?
  reports="$reports $level$suffix.json"
  if [ "$status" = 77 ]; then
    [ "$overall" = 0 ] && overall=77
  elif [ "$status" != 0 ]; then
    overall=1
  fi
  echo
done
# shellcheck disable=SC2086  # the names have no spaces
(cd "$OUT" && jq -s --argjson exit "$overall" '{level: "all", exit: $exit, levels: .}' $reports >"all$suffix.json")
case $overall in 0) word=PASS ;; 77) word=BLOCKED ;; *) word=FAIL ;; esac
echo "RESULT all: $word"
exit "$overall"
