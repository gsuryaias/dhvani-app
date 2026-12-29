# shellcheck shell=bash
# Shared helpers for the checks and for scripts/verify.sh.
# Works with macOS's bash 3.2. Source it, it runs nothing but the reading of local.env:
#
#   . "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
#
# A check ends in exactly one of these ways:
#   ok "..."       and exit 0   passed (it must print something on stdout)
#   fail "..."     exit 1       the thing under test is wrong
#   blocked "..."  exit 77      it could not run
#   die "..."      exit 2       the check itself broke

unset CDPATH
DHVANI_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
DHVANI_CHECKS=$DHVANI_ROOT/scripts/checks
# The five files that English, Telugu and Hindi need, as they are named once unpacked.
REQUIRED_MODELS="en-ru-uk.tzf ta-te-kn-ml.tzf hi-mr-ur.tzf silero_vad.onnx tinylid.bin"
CHECK_TMP=""
SPOIL_DIR=""

# Reads KEY=VALUE lines from local.env. A variable that is already set wins.
# Nothing is executed: only surrounding quotes are removed and $HOME is filled in.
load_local_env() {
  local file=$DHVANI_ROOT/local.env line key value
  [ -f "$file" ] || return 0
  while IFS= read -r line || [ -n "$line" ]; do
    line=${line%$'\r'}
    line=${line#export }
    case $line in '' | '#'*) continue ;; *=*) ;; *) continue ;; esac
    key=${line%%=*}
    value=${line#*=}
    case $key in '' | [0-9]* | *[!A-Za-z0-9_]*) continue ;; esac
    [ -n "${!key+set}" ] && continue
    case $value in
      \"*\") value=${value#\"}; value=${value%\"} ;;
      \'*\') value=${value#\'}; value=${value%\'} ;;
      *) value=${value%%[[:space:]]#*} ;;
    esac
    value=${value//'${HOME}'/$HOME}
    value=${value//'$HOME'/$HOME}
    printf -v "$key" '%s' "$value"
    export "$key"
  done <"$file"
}

load_local_env
: "${DHVANI_CACHE:=$HOME/.dhvani-dev}"
export DHVANI_CACHE

# ---- ending a check ---------------------------------------------------------

ok() { printf 'ok: %s\n' "$*"; }
# stderr, so that the line survives when it is printed inside $( ... ).
fail() { printf 'fail: %s\n' "$*" >&2; exit 1; }
blocked() { printf 'blocked: %s\n' "$*" >&2; exit 77; }
die() { printf 'error: %s\n' "$*" >&2; exit 2; }
breaking() { [ -n "${BREAK:-}" ]; }
need() { [ -e "$1" ] || blocked "$2"; }

# Home folder written as ~, so that pasted output holds no account name.
short_path() { printf '%s' "${1//"$HOME"/~}"; }

_cleanup() {
  [ -n "$CHECK_TMP" ] && rm -rf "$CHECK_TMP"
  [ -n "$SPOIL_DIR" ] && rm -rf "$SPOIL_DIR"
  return 0
}

# Sets CHECK_TMP to a new folder that is removed when the check ends.
# Do not set another EXIT trap in a check, it would replace this one.
make_tmp() {
  [ -n "$CHECK_TMP" ] && return 0
  CHECK_TMP=$(mktemp -d "${TMPDIR:-/tmp}/dhvani-check.XXXXXX") || die "no temporary folder"
  trap _cleanup EXIT
}

# ---- numbers ----------------------------------------------------------------

# metric <name> <number>: shown in the table and written into the JSON report.
metric() {
  printf 'metric: %s %s\n' "$1" "$2"
  [ -n "${DHVANI_CHECK_METRICS:-}" ] && printf '%s\t%s\n' "$1" "$2" >>"$DHVANI_CHECK_METRICS"
  return 0
}

is_number() {
  case $1 in '' | . | *[!0-9.]* | *.*.*) return 1 ;; *) return 0 ;; esac
}

# within_budget <name> <value> <budget> <unit>
within_budget() {
  is_number "$2" || die "$1 is not a number: '$2'"
  metric "$1" "$2"
  awk -v v="$2" -v b="$3" 'BEGIN { exit !(v + 0 <= b + 0) }' || fail "$1 is $2 $4, the budget is $3 $4"
  ok "$1 is $2 $4, budget $3 $4"
}

perf_cores() { sysctl -n hw.perflevel0.physicalcpu 2>/dev/null || sysctl -n hw.physicalcpu; }
load_1m() { sysctl -n vm.loadavg | awk '{ print $2 }'; }

# Processors in use during the last second.
busy_cpus() {
  top -l 2 -n 0 -s 1 | awk -v n="$(sysctl -n hw.ncpu)" '
    /^CPU usage/ { for (i = 1; i <= NF; i++) if ($i == "idle") idle = $(i - 1) }
    END { sub(/%/, "", idle); printf "%.1f\n", n * (100 - idle) / 100 }'
}

# Prints why the machine is too busy to time anything, or nothing.
# The load average is taken at the start of the run, so that our own build does not count.
machine_busy() {
  local cores before now
  cores=$(perf_cores)
  before=${DHVANI_LOAD_AT_START:-$(load_1m)}
  now=$(busy_cpus)
  if awk -v l="$before" -v c="$cores" 'BEGIN { exit !(l > c) }'; then
    printf 'load was %s when the run started, above %s performance cores' "$before" "$cores"
  elif awk -v b="$now" -v c="$cores" 'BEGIN { exit !(b > c / 2) }'; then
    printf 'other programs are using about %s processors' "$now"
  fi
}

require_quiet_machine() {
  local why
  why=$(machine_busy)
  [ -z "$why" ] || blocked "machine busy: $why. Run it again later"
}

# peak_footprint_mb <output file> <command...>: runs it and sets PEAK_MB (10^6 bytes)
# from the "peak memory footprint" line of /usr/bin/time -l.
peak_footprint_mb() {
  local out=$1 status=0 bytes
  shift
  make_tmp
  /usr/bin/time -l -o "$CHECK_TMP/time.txt" "$@" >"$out" || status=$?
  [ "$status" = 77 ] && exit 77
  [ "$status" = 0 ] || die "the measured command exited $status"
  bytes=$(awk '/peak memory footprint/ { print $1 }' "$CHECK_TMP/time.txt")
  is_number "$bytes" || die "/usr/bin/time gave no peak memory footprint"
  PEAK_MB=$(awk -v b="$bytes" 'BEGIN { printf "%.1f", b / 1000000 }')
}

# ---- cargo and dhvani-cli ---------------------------------------------------

need_cargo() {
  command -v cargo >/dev/null 2>&1 && return 0
  # shellcheck disable=SC1091
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
  command -v cargo >/dev/null 2>&1 || blocked "cargo is missing"
}

need_workspace() {
  [ -f "$DHVANI_ROOT/Cargo.toml" ] || blocked "there is no Cargo.toml yet"
  need_cargo
}

# Builds dhvani-cli in release mode and prints the path of the program.
build_cli() {
  local messages status=0
  messages=$(mktemp "${TMPDIR:-/tmp}/dhvani-build.XXXXXX") || return 1
  (cd "$DHVANI_ROOT" && cargo build --release -p dhvani-cli --message-format=json-render-diagnostics) >"$messages" || status=$?
  if [ "$status" = 0 ]; then
    jq -r 'select(.reason == "compiler-artifact" and .target.name == "dhvani-cli" and .executable != null) | .executable' \
      "$messages" | tail -n 1
  fi
  rm -f "$messages"
  return "$status"
}

# Sets DHVANI_CLI. verify.sh builds it once per run and hands it down.
# There is no falling back to a dhvani-cli found on the PATH: it could be old.
need_cli() {
  if [ -n "${DHVANI_CLI:-}" ]; then
    [ -x "$DHVANI_CLI" ] || die "DHVANI_CLI is not a program: $(short_path "$DHVANI_CLI")"
    return 0
  fi
  [ -f "$DHVANI_ROOT/crates/cli/Cargo.toml" ] || blocked "dhvani-cli is not there yet: crates/cli does not exist"
  need_cargo
  DHVANI_CLI=$(build_cli) || fail "dhvani-cli does not build"
  [ -x "$DHVANI_CLI" ] || die "the build did not produce dhvani-cli"
  export DHVANI_CLI
}

# Runs dhvani-cli where only success is expected. 77 passes through as blocked,
# anything else is the check breaking, not the check catching something.
run_cli() {
  local status=0
  need_cli
  "$DHVANI_CLI" "$@" || status=$?
  [ "$status" = 0 ] && return 0
  [ "$status" = 77 ] && exit 77
  die "dhvani-cli $* exited $status"
}

# json_get <json> <jq filter>
json_get() { printf '%s' "$1" | jq -r "$2" || die "not the expected JSON: $1"; }

# ---- models and speech ------------------------------------------------------

# The same order as dhvani-cli uses, after --models.
models_dir() { printf '%s' "${DHVANI_MODELS:-$DHVANI_CACHE/models}"; }

# 77 when a pack or helper is not there. A damaged one is left for the hash check.
need_models() {
  local dir report status=0 m missing=""
  dir=$(models_dir)
  if [ ! -d "$dir" ] || [ -z "$(ls -A "$dir" 2>/dev/null)" ]; then
    blocked "models missing: $(short_path "$dir") is empty, run: dhvani-cli models fetch"
  fi
  need_cli
  make_tmp
  report=$("$DHVANI_CLI" --models "$dir" models verify 2>"$CHECK_TMP/verify.err") || status=$?
  for m in $REQUIRED_MODELS; do
    grep -q "^missing .*$m" <<<"$report" && missing="$missing $m"
  done
  [ -z "$missing" ] || blocked "models missing:$missing, run: dhvani-cli models fetch"
  if [ -z "$report" ]; then
    cat "$CHECK_TMP/verify.err" >&2
    [ "$status" = 77 ] && blocked "models missing, run: dhvani-cli models fetch"
    die "dhvani-cli models verify printed nothing and exited $status"
  fi
}

need_speech() {
  local status=0
  "$DHVANI_ROOT/scripts/make-speech.sh" >&2 || status=$?
  [ "$status" = 77 ] && exit 77
  [ "$status" = 0 ] || die "make-speech.sh exited $status"
}

clip() { printf '%s' "$DHVANI_CACHE/speech/$1.wav"; }
clip_text() { cat "$DHVANI_CACHE/speech/$1.txt" || die "no text for clip $1"; }
wav() { /usr/bin/perl "$DHVANI_CHECKS/wav.pl" "$@" || die "wav.pl $1 failed"; }

# ---- comparing text ---------------------------------------------------------

# count_word_errors <got> <expected>: sets WORD_ERRORS and WORDS, after
# lower-casing and removing punctuation.
count_word_errors() {
  local out
  out=$(/usr/bin/perl "$DHVANI_CHECKS/words.pl" "$1" "$2") || die "cannot compare texts"
  WORD_ERRORS=${out%% *}
  WORDS=${out##* }
  [ "$WORDS" -gt 0 ] || die "the expected text has no words"
}

# expect_words <got> <expected> [allowed word errors]
expect_words() {
  local allowed=${3:-0}
  count_word_errors "$1" "$2"
  [ "$allowed" -lt "$WORDS" ] || die "allowing $allowed errors in $WORDS words proves nothing"
  metric word_errors "$WORD_ERRORS"
  [ "$WORD_ERRORS" -le "$allowed" ] ||
    fail "$WORD_ERRORS word errors in $WORDS, allowed $allowed. Expected: $2 | got: ${1:-(nothing)}"
  ok "$WORD_ERRORS word errors in $WORDS, allowed $allowed"
}

# ---- spoiling, for prove mode -----------------------------------------------
# Spoil a copy. Never the checkout, never the shared cache.

# Copies what is tracked, and new files git does not ignore. Times are not
# copied, so that cargo sees every file as new.
copy_checkout() {
  mkdir -p "$1" || die "cannot make $1"
  (
    cd "$DHVANI_ROOT" || exit 1
    git ls-files -z -co --exclude-standard | while IFS= read -r -d '' f; do
      if [ -e "$f" ] || [ -L "$f" ]; then printf '%s\0' "$f"; fi
    done | tar --null -T - -cf - | tar -xmf - -C "$1"
  ) || die "cannot copy the checkout"
}

# spoil_workspace <label>: a copy in SPOIL_DIR with its own build folder.
spoil_workspace() {
  make_tmp
  SPOIL_DIR=$DHVANI_ROOT/target/verify/spoil/$1
  rm -rf "$SPOIL_DIR"
  copy_checkout "$SPOIL_DIR"
  export CARGO_TARGET_DIR=$DHVANI_ROOT/target/verify/spoil-target
  # Smaller and quicker. Neither changes what clippy or a test reports.
  export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
}

# The source file in the copy that planted mistakes are appended to.
planted_file() {
  local f
  for f in "$SPOIL_DIR"/crates/core/src/lib.rs "$SPOIL_DIR"/crates/*/src/lib.rs "$SPOIL_DIR"/crates/*/src/main.rs; do
    if [ -f "$f" ]; then
      printf '%s' "$f"
      return 0
    fi
  done
  blocked "no crate to plant a mistake in yet"
}

# copy_models <folder>: links are followed, so writing to the copy cannot
# reach the shared packs. cp -c clones on APFS, which costs no space.
copy_models() {
  mkdir -p "$1" || die "cannot make $1"
  cp -cRL "$(models_dir)/." "$1" 2>/dev/null || cp -RL "$(models_dir)/." "$1" || die "cannot copy the models"
}

change_one_byte() {
  [ -f "$1" ] && [ ! -L "$1" ] || die "will not change $1"
  /usr/bin/perl -e '
    open my $h, "+<", $ARGV[0] or die "$!\n";
    binmode $h;
    my $at = int((-s $h) / 2);
    seek $h, $at, 0; read($h, my $byte, 1) == 1 or die "empty\n";
    seek $h, $at, 0; print {$h} chr(ord($byte) ^ 0xFF);
    close $h or die "$!\n";' "$1" || die "could not change a byte in $1"
}

# ---- engine checks ----------------------------------------------------------

# check_words <audio clip> <clip whose text is expected> <lang> <allowed errors>
check_words() {
  local got
  got=$(run_cli transcribe "$(clip "$1")" --lang "$3")
  expect_words "$got" "$(clip_text "$2")" "$4"
}
