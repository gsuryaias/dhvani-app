# shellcheck shell=bash
# For the checks that play a script through `dhvani-cli sim`: the real state
# machine and the real recogniser, a pretend key, microphone and inserter.
# Source after lib.sh. Not a check itself.
#
#   sim_setup
#   script=$(script_of dictation)      # a copy, that may be changed
#   run_case "english" "$script"
#   expect '.inserted | length' 1 "texts"
#   end_case
#   verdict "what was shown"
#
# A check may run several cases. In prove mode every one must be found wrong.

CASES=$DHVANI_CHECKS/pipeline/cases
REPORT=""
CASE=""
CASE_WRONG=""
WRONG=""
RAN=0
CAUGHT=0

sim_setup() {
  need_models
  need_speech
  need_cli
  make_tmp
}

script_of() {
  cp "$CASES/$1.toml" "$CHECK_TMP/$1.toml" || die "there is no case $1"
  printf '%s' "$CHECK_TMP/$1.toml"
}

# change <script> <perl substitution over the whole file>. It must change something.
change() {
  cp "$1" "$1.before" || die "cannot copy $1"
  /usr/bin/perl -0pi -e "$2" "$1" || die "cannot change $1"
  ! cmp -s "$1" "$1.before" || die "nothing to change: $2"
}

# run_case <name> <script>: sets REPORT. A run that does not come to rest is a wrong case.
run_case() {
  local status=0
  CASE=$1
  CASE_WRONG=""
  RAN=$((RAN + 1))
  REPORT=$("$DHVANI_CLI" --models "$(models_dir)" sim "$2" --json 2>"$CHECK_TMP/sim.err") || status=$?
  case $status in
    0) ;;
    1) wrong "$(tail -n 1 "$CHECK_TMP/sim.err")" ;;
    77)
      cat "$CHECK_TMP/sim.err" >&2
      exit 77
      ;;
    *)
      cat "$CHECK_TMP/sim.err" >&2
      die "sim exited $status"
      ;;
  esac
  [ -n "$REPORT" ] || REPORT='{"inserted":[],"pills":[],"keys":[],"mic":[],"recognized":[],"history":[]}'
}

wrong() { CASE_WRONG="$CASE_WRONG [$*]"; }

end_case() {
  [ -n "$CASE_WRONG" ] || return 0
  CAUGHT=$((CAUGHT + 1))
  WRONG="$WRONG $CASE:$CASE_WRONG"
}

verdict() {
  [ "$RAN" -gt 0 ] || die "no case ran"
  if breaking; then
    [ "$CAUGHT" = "$RAN" ] || die "only $CAUGHT of $RAN spoiled cases were caught"
  fi
  [ "$CAUGHT" = 0 ] || fail "$WRONG"
  ok "$*"
}

# q <jq filter> on the report.
q() { printf '%s' "$REPORT" | jq -r "$1" || die "jq cannot do: $1"; }

# expect <jq filter> <value> <what it is>
expect() {
  local got
  got=$(q "$1") || exit $?
  [ "$got" = "$2" ] || wrong "$3: expected $2, got $got"
}

# holds <jq condition> <what is wrong when it does not>
holds() {
  local got
  got=$(q "$1") || exit $?
  [ "$got" = true ] || wrong "$2"
}

# said <jq filter giving a text> <clip> <allowed word errors>
said() {
  local got
  got=$(q "$1") || exit $?
  count_word_errors "$got" "$(clip_text "$2")"
  [ "$WORD_ERRORS" -le "$3" ] || wrong "$WORD_ERRORS word errors in $WORDS against $2, got: ${got:-(nothing)}"
}

# jq: the times of the key's steps, and the pills and microphone calls as text.
RELEASES='[.keys[] | select(.key == "release") | .at]'
PILLS='[.pills[].pill] | join(" ")'
MIC='[.mic[] | "\(.op) \(.id)"] | join(", ")'

# A held dictation of one clip: the words arrive once, after the release.
# dictation_case <clip to say> <clip expected> <language> <allowed word errors>
dictation_case() {
  local script
  script=$(script_of dictation)
  [ "$1" = en-1 ] || change "$script" "s/en-1/$1/"
  run_case "$2" "$script"
  expect '.inserted | length' 1 "texts"
  expect '.inserted[0].languages | join("+")' "$3" "language"
  said '.inserted[0].text // ""' "$2" "$4"
  holds "$RELEASES as \$r | .inserted[0].at > \$r[0]" "typed before the key was let go"
  holds '.document == .inserted[0].text' "the app in front did not get the text"
  holds '.inserted[0].text | endswith(" ")' "no space after the text"
  expect "$PILLS" "starting listening writing done hidden" "pill"
  expect "$MIC" "start 1, stop 1" "microphone"
  if ! breaking; then
    metric recognize_real_ms "$(q '.recognized[0].real_ms')"
  fi
  end_case
}
