#!/bin/bash
# The steps of an approved package (package-mac.sh --approved), tried on a made-up project with stand-ins for
# codesign, xcrun, syspolicy_check, spctl and openssl that write down how they were called. Nothing talks to Apple.
# Every time: the order of the steps (the app signed with a time stamp, looked at, sent, stapled, put into the image,
# the image signed, sent, stapled, judged); each refusal (something private in the source or among the libraries,
# Apple says Invalid, its log does not say Accepted or complains, notarytool fails, no answer in time: 77, signing
# fails, no time stamp, a development certificate, a ticket that cannot be attached, an image or a signature that does
# not verify, Gatekeeper rejects, and the rest) leaves nothing behind and no image mounted or attached; neither the
# identity nor the profile is ever printed; no ad hoc copy is signed after signing failed; the approved read-me has
# no Open Anyway. --judge stopped by TERM while the image is mounted, or by Ctrl-C while it is being attached, leaves
# nothing mounted or attached, also when a listing of the images misses one, and never ejects an image that somebody
# else has open; what diskutil left attached while it made the image is ejected too. Check 99 asks Apple nothing
# about an image that is not approved.
# Prove: each of these rules is taken out of a copy of the scripts, one at a time, "no fallback to ad hoc", "print
# neither" and the order of the two uploads among them. Every one must be noticed.
# alone: yes
# timeout: 900
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/package.sh"
[ "$(uname -s)" = Darwin ] || blocked "needs a Mac"
need_workspace
for tool in git ditto codesign rustup scutil diskutil hdiutil shasum jq; do
  command -v "$tool" >/dev/null 2>&1 || blocked "$tool is missing"
done
need_real_cargo
make_tmp
export CARGO_NET_OFFLINE=true

# A mount that a failed test left is ejected before the folders are removed.
eject_all() {
  local point
  mount | sed -n "s|^.* on \($CHECK_TMP/[^ ]*\) (.*|\1|p" | while read -r point; do eject_image "$point"; done
}
trap 'signal_group TERM; eject_all; eject_under "$CHECK_TMP"; _cleanup' EXIT
CHECK_TMP=$(cd "$CHECK_TMP" && pwd -P)

# Made-up values in place of the owner's, which lib.sh may have read from local.env. The release identity is a
# hash of the right shape, put together here so that this file holds none.
release_id=$(printf 'AB12%.0s' 1 2 3 4 5 6 7 8 9 10)
profile=made-up-notary-profile
export DHVANI_SIGN_ID=made-up-everyday-identity DHVANI_RELEASE_SIGN_ID=$release_id DHVANI_NOTARY_PROFILE=$profile
export DHVANI_APPROVED_DIR=

# ---- the stand-ins -------------------------------------------------------------------------------------------

stubs=$CHECK_TMP/stubs
made_up_names "$stubs"

cat >"$stubs/codesign" <<'EOF'
#!/bin/bash
# Signs the app ad hoc in place of the Developer ID, and then says what a signature of that kind would say.
# Never asks Apple: no time stamp is ever fetched.
real=/usr/bin/codesign
note() { echo "$*" >>"$STUB_LOG"; }
target=${!#}
case $target in *.app) kind=app ;; *.dmg) kind=image ;; *) kind=other ;; esac
signing=
for a in "$@"; do [ "$a" != --sign ] || signing=1; done
if [ -n "$signing" ]; then
  identity= stamped= previous=
  for a in "$@"; do
    [ "$previous" != --sign ] || identity=$a
    [ "$a" != --timestamp ] || stamped=" with a time stamp"
    previous=$a
  done
  args=() skip=
  for a in "$@"; do
    if [ -n "$skip" ]; then args+=(-); skip=; continue; fi
    case $a in
      --sign) args+=(--sign); skip=1 ;;
      --timestamp) args+=(--timestamp=none) ;;
      *) args+=("$a") ;;
    esac
  done
  if [ "$identity" = - ]; then
    note "codesign sign $kind ad hoc"
    rm -f "$STUB_STATE/$kind-released"
    exec $real "${args[@]}"
  fi
  [ "$identity" = "$STUB_IDENTITY" ] || note "codesign sign $kind with another identity"
  image_name=
  case " $* " in *" -i dev.dhvani.app.image "*) image_name=" as dev.dhvani.app.image" ;; esac
  note "codesign sign $kind$stamped$image_name"
  if [ "${STUB_SIGN_FAILS:-}" = "$kind" ]; then
    echo "error: The specified item could not be found in the keychain: $identity" >&2
    exit 1
  fi
  [ "$kind" != app ] || $real "${args[@]}" || exit
  : >"$STUB_STATE/$kind-released"
  exit 0
fi
# The app that --judge copies out of the image can be told apart from the one that was just built.
case $target in */judged/Dhvani.app) judged=1 ;; *) judged= ;; esac
case " $* " in
  *" --verify "*) [ -z "$judged" ] || [ -z "${STUB_VERIFY_APP_FAILS:-}" ] || exit 1 ;;
esac
if [ "${1:-}" = -dvvv ] && [ -e "$STUB_STATE/$kind-released" ]; then
  note "codesign read $kind"
  eval "certificate=\${STUB_CERT_$kind:-developer-id}"
  [ -z "$judged" ] || certificate=${STUB_CERT_judged:-$certificate}
  authority="Developer ID Application"
  [ "$certificate" != development ] || authority="Apple Development"
  {
    echo "Identifier=dev.dhvani.app"
    echo "Authority=$authority: Made Up Person (ABCDE""12345)"
    echo "Authority=Developer ID Certification Authority"
    if [ "$certificate" = unstamped ]; then echo "Signed Time=29 Dec 2026"; else echo "Timestamp=29 Dec 2026"; fi
    echo "TeamIdentifier=ABCDE""12345"
  } >&2
  exit 0
fi
case " $* " in
  *" --extract-certificates="*)
    for a in "$@"; do
      case $a in --extract-certificates=*) echo made-up >"${a#*=}0" ;; esac
    done
    exit 0
    ;;
  *" --entitlements "*)
    [ -z "${STUB_OTHER_ENTITLEMENT:-}" ] || {
      echo '<dict><key>com.apple.security.cs.allow-jit</key><true/></dict>'
      exit 0
    }
    [ -z "${STUB_TWO_ENTITLEMENTS:-}" ] || {
      echo '<dict><key>com.apple.security.device.audio-input</key><true/><key>com.apple.security.cs.allow-jit</key><true/></dict>'
      exit 0
    }
    ;;
esac
exec $real "$@"
EOF

cat >"$stubs/xcrun" <<'EOF'
#!/bin/bash
# notarytool and stapler are answered here and never run; the rest goes to the real xcrun, which cargo needs.
note() { echo "$*" >>"$STUB_LOG"; }
case "${1:-} ${2:-}" in
  "notarytool submit")
    case $3 in *.zip) kind=app id=aaaaaaaa-1111-4111-8111-111111111111 ;; *) kind=image id=bbbbbbbb-2222-4222-8222-222222222222 ;; esac
    note "notarytool submit $kind"
    profile= previous=
    for a in "$@"; do [ "$previous" != --keychain-profile ] || profile=$a; previous=$a; done
    [ "$profile" = "$STUB_PROFILE" ] || note "notarytool with another profile"
    [ -s "$3" ] || { echo "Error: there is no such file" >&2; exit 64; }
    eval "answer=\${STUB_APPLE_$kind:-accepted}"
    case $answer in
      accepted) echo "{\"id\":\"$id\",\"status\":\"Accepted\",\"message\":\"Processing complete\"}" ;;
      accepted-fails)
        echo "{\"id\":\"$id\",\"status\":\"Accepted\",\"message\":\"Processing complete\"}"
        exit 1
        ;;
      invalid) echo "{\"id\":\"$id\",\"status\":\"Invalid\",\"message\":\"Processing complete\"}" ;;
      silent)
        echo "{\"id\":\"$id\",\"message\":\"Timeout\"}"
        echo "Error: Timeout of 3600 second(s) was reached before processing completed (profile $profile)." >&2
        exit 1
        ;;
      offline)
        echo "Error: The request timed out." >&2
        exit 1
        ;;
      refused)
        echo "Error: HTTP status code 401. Check the profile $profile. Identity $STUB_IDENTITY." >&2
        exit 1
        ;;
    esac
    exit 0
    ;;
  "notarytool log")
    case $3 in aaaaaaaa-*) kind=app ;; *) kind=image ;; esac
    note "notarytool log $kind"
    eval "answer=\${STUB_APPLE_LOG_$kind:-}"
    case $answer in
      complaint)
        echo '{"status":"Accepted","issues":[{"severity":"warning","path":"Dhvani.app/x","message":"Something."}]}' >"${!#}"
        ;;
      not-accepted) echo '{"status":"Invalid","issues":null}' >"${!#}" ;;
      *) echo '{"status":"Accepted","issues":null}' >"${!#}" ;;
    esac
    exit 0
    ;;
  "stapler staple" | "stapler validate")
    case $3 in *.app) kind=app ;; *) kind=image ;; esac
    note "stapler $2 $kind"
    if [ "$2" = staple ]; then
      [ "${STUB_STAPLE_FAILS:-}" != "$kind" ] || exit 65
      [ $kind != app ] || echo made-up-ticket >"$3/Contents/CodeResources"
    else
      [ "${STUB_VALIDATE_FAILS:-}" != "$kind" ] || exit 65
      # An app without its ticket is what a real stapler would refuse.
      [ $kind != app ] || [ -f "$3/Contents/CodeResources" ] || exit 65
    fi
    exit 0
    ;;
  notarytool* | stapler*)
    note "xcrun $*"
    exit 64
    ;;
esac
exec /usr/bin/xcrun "$@"
EOF

cat >"$stubs/syspolicy_check" <<'EOF'
#!/bin/bash
echo "syspolicy_check $1" >>"$STUB_LOG"
if [ "${STUB_SYSPOLICY_FAILS:-}" = "$1" ]; then
  echo "Developer ID Application: Made Up ($STUB_IDENTITY) is not right"
  exit 70
fi
exit 0
EOF

cat >"$stubs/spctl" <<'EOF'
#!/bin/bash
echo "spctl" >>"$STUB_LOG"
case ${STUB_SPCTL:-notarized} in
  rejected) echo "x.dmg: rejected" >&2; exit 3 ;;
  plain) printf 'x.dmg: accepted\nsource=Developer ID\n' >&2 ;;
  *) printf 'x.dmg: accepted\nsource=Notarized Developer ID\n' >&2 ;;
esac
EOF

cat >"$stubs/openssl" <<'EOF'
#!/bin/bash
[ -z "${STUB_OPENSSL_FAILS:-}" ] || exit 1
echo "subject= /CN=a certificate that is made up"
[ -z "${STUB_CERTIFICATE_ADDRESS:-}" ] || echo "someone@""planted-domain.dev"
EOF

cat >"$stubs/diskutil" <<'EOF'
#!/bin/bash
image=${!#}
case "$*" in
  "image create from --format UDZO"*)
    echo "image make" >>"$STUB_LOG"
    if [ -n "${STUB_CREATE_LEAVES:-}" ]; then
      # As if diskutil left the image it worked on attached.
      /usr/sbin/diskutil "$@" >/dev/null 2>&1 || exit
      mkdir -p "$STUB_STATE/left"
      /usr/sbin/diskutil image attach --readOnly --nobrowse --mountPoint "$STUB_STATE/left" "$image" >/dev/null 2>&1
      exit
    fi
    ;;
  "image create from --format RAW"*) [ -z "${STUB_RAW_FAILS:-}" ] || exit 1 ;;
  "image attach"*)
    previous= mnt=
    for a in "$@"; do [ "$previous" != --mountPoint ] || mnt=$a; previous=$a; done
    if [ -n "${STUB_ATTACH_UNMOUNTED:-}" ]; then
      /usr/sbin/diskutil "$@" >/dev/null 2>&1
      /usr/sbin/diskutil unmount "$mnt" >/dev/null 2>&1
      exit 1
    fi
    if [ -n "${STUB_SLOW_ATTACH:-}" ]; then
      # As the system does it: what it has begun it finishes, also when whoever asked for it is gone, and it has the
      # image file open, so removing the folder does not stop it.
      (
        trap '' INT TERM HUP
        cp -c "$image" "$STUB_SLOW_ATTACH.dmg" 2>/dev/null || cp "$image" "$STUB_SLOW_ATTACH.dmg"
        echo started >"$STUB_SLOW_ATTACH.started"
        sleep 1
        [ -e "$image" ] || { mkdir -p "$(dirname "$image")" && cp "$STUB_SLOW_ATTACH.dmg" "$image"; }
        mkdir -p "$mnt"
        status=0
        /usr/sbin/diskutil "$@" >/dev/null 2>&1 || status=$?
        echo "$status" >"$STUB_SLOW_ATTACH.done"
        exit "$status"
      ) &
      wait $!
      exit
    fi
    ;;
esac
exec /usr/sbin/diskutil "$@"
EOF
# Fails the verification whose number STUB_VERIFY_FAILS names. With STUB_BLIND_LISTING, the first listing of the
# images shows nothing and ends with 0, as a real one can while images come and go.
cat >"$stubs/hdiutil" <<'EOF'
#!/bin/bash
if [ "${1:-}" = info ] && [ -n "${STUB_BLIND_LISTING:-}" ] && [ ! -e "$STUB_STATE/listed" ]; then
  : >"$STUB_STATE/listed"
  echo "hdiutil: info: cannot find IO media" >&2
  exit 0
fi
if [ "${1:-}" = verify ] && [ -n "${STUB_VERIFY_FAILS:-}" ]; then
  n=$(($(cat "$STUB_STATE/verifies" 2>/dev/null || echo 0) + 1))
  echo "$n" >"$STUB_STATE/verifies"
  [ "$n" != "$STUB_VERIFY_FAILS" ] || exit 1
fi
exec /usr/bin/hdiutil "$@"
EOF

# A copy out of a mounted image that takes its time, so that a run can be stopped while the image is mounted.
cat >"$stubs/ditto" <<'EOF'
#!/bin/bash
if [ -n "${STUB_SLOW_COPY:-}" ]; then
  case ${1:-} in */mnt/Dhvani.app) sleep 5 ;; esac
fi
exec /usr/bin/ditto "$@"
EOF
chmod +x "$stubs"/*

# The stand-ins must be the ones that are called, or a run would talk to Apple.
for tool in codesign xcrun syspolicy_check spctl openssl; do
  [ "$(PATH="$stubs:$PATH" command -v "$tool")" = "$stubs/$tool" ] || die "the stand-in for $tool is not found first"
done

# ---- running one case ----------------------------------------------------------------------------------------

# attempt <case> <project> [VAR=value...]: one --approved run, with its calls written down.
attempt() {
  local d=$CHECK_TMP/cases/$1 project=$2 rc=0
  shift 2
  rm -rf "$d" && mkdir -p "$d/state" "$d/tmp"
  : >"$d/calls"
  env -u CARGO_TARGET_DIR -u GIT_AUTHOR_NAME -u GIT_AUTHOR_EMAIL TMPDIR="$d/tmp" PATH="$stubs:$PATH" \
    STUB_LOG="$d/calls" STUB_STATE="$d/state" STUB_IDENTITY="$release_id" STUB_PROFILE="$profile" "$@" \
    bash "$project/scripts/package-mac.sh" --approved --out "$d/out" >"$d/log" 2>&1 || rc=$?
  echo "$rc" >"$d/rc"
}

# made_ready <case>: the folders of a --judge case, where every signature is an approved one.
made_ready() {
  local d=$CHECK_TMP/cases/$1
  rm -rf "${d:?}" && mkdir -p "$d/state" "$d/tmp"
  : >"$d/calls"
  : >"$d/state/image-released"
  : >"$d/state/app-released"
}
# judged <case> <project> <image> [VAR=value...]: --judge, as somebody asks it of an approved image later.
judged() {
  local d=$CHECK_TMP/cases/$1 project=$2 image=$3 rc=0
  made_ready "$1"
  shift 3
  env -u CARGO_TARGET_DIR TMPDIR="$d/tmp" PATH="$stubs:$PATH" STUB_LOG="$d/calls" STUB_STATE="$d/state" \
    STUB_IDENTITY="$release_id" STUB_PROFILE="$profile" "$@" \
    bash "$project/scripts/package-mac.sh" --judge "$image" >"$d/log" 2>&1 || rc=$?
  echo "$rc" >"$d/rc"
}

# holds <case> <exit> <words it says> [a call that must not have been made]: what a refusal leaves behind, and says.
holds() {
  local d=$CHECK_TMP/cases/$1
  [ "$(cat "$d/rc")" = "$2" ] || { echo "$1: ended with $(cat "$d/rc"), not $2: $(said "$d/log")"; return 1; }
  grep -q -F -e "$3" "$d/log" || { echo "$1: does not say '$3'"; return 1; }
  [ -z "${4:-}" ] || ! grep -q -x -F -e "$4" "$d/calls" || { echo "$1: called '$4'"; return 1; }
  [ "$2" = 0 ] || [ -z "$(left_in "$d/out")" ] || { echo "$1: something is left in the folder"; return 1; }
  [ -z "$(ls -A "$d/tmp")" ] || { echo "$1: left files in its temporary folder"; return 1; }
  [ "$(mounts_under "$d/tmp")" = 0 ] || { echo "$1: left an image mounted"; return 1; }
  ! still_attached "$d/tmp" || { echo "$1: left an image attached"; eject_under "$d/tmp"; return 1; }
  ! grep -q -a -F -e "$release_id" -e "$profile" "$d/log" || { echo "$1: printed the identity or the profile"; return 1; }
}

# The steps of a good run, in order. Looking at signatures is not a step, so it is left out.
good_steps='codesign sign app with a time stamp
syspolicy_check notary-submission
notarytool submit app
notarytool log app
stapler staple app
image make
codesign sign image with a time stamp as dev.dhvani.app.image
notarytool submit image
notarytool log image
stapler staple image
stapler validate image
spctl
stapler validate app
syspolicy_check distribution'

# good <case>: an approved package that is as it should be.
good() {
  local d=$CHECK_TMP/cases/$1 steps image
  holds "$1" 0 "made in" || return 1
  steps=$(grep -v '^codesign read ' "$d/calls" || true)
  [ "$steps" = "$good_steps" ] || { echo "$1: the steps are not in order"; return 1; }
  [ -f "$d/out/SHA256SUMS.txt" ] && (cd "$d/out" && shasum -a 256 -c SHA256SUMS.txt >/dev/null 2>&1) ||
    { echo "$1: the three files are not there or their sums do not fit"; return 1; }
  image=$(echo "$d"/out/Dhvani-*.dmg)
  mount_image "$image" "$d/mnt" || { echo "$1: the image does not mount"; return 1; }
  cp "$d/mnt/READ ME FIRST.txt" "$d/read-me"
  eject_image "$d/mnt"
  ! grep -q -e 'Open Anyway' "$d/read-me" || { echo "$1: the approved read-me still says Open Anyway"; return 1; }
  grep -q -F -e 'Press Open.' "$d/read-me" && grep -q -F -e 'The permissions you gave stay.' "$d/read-me" ||
    { echo "$1: the approved read-me does not say what happens"; return 1; }
  grep -q -F -e "If you pass Dhvani on, pass both on." "$d/read-me" ||
    { echo "$1: the approved read-me lacks the words on the source"; return 1; }
}

# untouched_by_apple <case>: it stopped before anything was signed or sent.
untouched_by_apple() {
  [ ! -s "$CHECK_TMP/cases/$1/calls" ] || { echo "$1: went on after finding it"; return 1; }
}

# judge_stopped <case> <project> <TERM|INT> <mounted|attaching>: --judge is stopped, with all it started, while the
# image is mounted or while it is being attached. It must leave nothing mounted or attached.
judge_stopped() {
  local d=$CHECK_TMP/cases/$1 rc=0 waited=0 slow
  made_ready "$1"
  if [ "$4" = mounted ]; then slow=STUB_SLOW_COPY=1; else slow=STUB_SLOW_ATTACH=$d/attach; fi
  group_run "$d/log" env -u CARGO_TARGET_DIR TMPDIR="$d/tmp" PATH="$stubs:$PATH" STUB_LOG="$d/calls" \
    STUB_STATE="$d/state" STUB_IDENTITY="$release_id" STUB_PROFILE="$profile" "$slow" \
    bash "$2/scripts/package-mac.sh" --judge "$approved_image"
  if [ "$4" = mounted ]; then
    while [ "$(mounts_under "$d/tmp")" = 0 ] && [ "$waited" -lt 300 ]; do
      sleep 0.1
      waited=$((waited + 1))
    done
    [ "$(mounts_under "$d/tmp")" != 0 ] || { echo "$1: --judge never mounted the image: $(said "$d/log")"; return 1; }
  else
    wait_for "$d/attach.started" || { echo "$1: --judge never attached the image: $(said "$d/log")"; return 1; }
  fi
  signal_group "$3"
  wait "$RUNNER" 2>/dev/null || rc=$?
  RUNNER=""
  # What the stand-in began for the system ends a little later.
  [ "$4" = mounted ] || wait_for "$d/attach.done" || { echo "$1: the attach never ended"; return 1; }
  if [ "$rc" = 0 ] || [ "$(mounts_under "$d/tmp")" != 0 ] || still_attached "$d/tmp" ||
    [ -n "$(ls -A "$d/tmp")" ]; then
    echo "$1: a stopped run ends with $rc and leaves: $(ls -A "$d/tmp") $(attached_under "$d/tmp")"
    eject_under "$d/tmp"
    return 1
  fi
}

# judge_own_attach <case> <project>: somebody has the image open, and asks --judge about it.
judge_own_attach() {
  local image=$CHECK_TMP/cases/$1.dmg mine=$CHECK_TMP/cases/$1-mine status=0
  cp -c "$approved_image" "$image" 2>/dev/null || cp "$approved_image" "$image" || die "cannot copy the image"
  mount_image "$image" "$mine" || { echo "$1: the image does not mount"; return 1; }
  judged "$1" "$2" "$image"
  holds "$1" 0 "no e-mail address in the certificates" || status=1
  image_mounted "$mine" || { echo "$1: ejected the image that somebody else had open"; status=1; }
  eject_image "$mine"
  return $status
}

# planted_source <project> <case>: a copy of the project with the release identity in a committed file.
planted_source() {
  local dir=$CHECK_TMP/cases/$2-project
  copy_project "$1" "$dir"
  printf 'sign with %s\n' "$release_id" >"$dir/notes-planted.md"
  commit "$dir" || die "cannot commit the planted file"
  echo "$dir"
}

# scenario <name> <project> [case]: runs it and says why, if the rule does not hold.
scenario() {
  local name=$1 project=$2 id=${3:-$1}
  case $name in
    good) attempt "$id" "$project"; good "$id" ;;
    source-private)
      attempt "$id" "$(planted_source "$project" "$id")"
      holds "$id" 1 "release signing identity of this Mac: notes-planted.md:1" && untouched_by_apple "$id" ;;
    library-private)
      attempt "$id" "$project" STUB_COMPUTER=rustc-std-workspace-core
      holds "$id" 1 "name of this computer: third-party/index/ad/le/adler2" && untouched_by_apple "$id" ;;
    log-not-accepted)
      attempt "$id" "$project" STUB_APPLE_LOG_app=not-accepted
      holds "$id" 1 "has complaints" "stapler staple app" ;;
    notarytool-fails)
      attempt "$id" "$project" STUB_APPLE_app=accepted-fails
      holds "$id" 1 "notarytool failed for the app" "stapler staple app" ;;
    image-unverified)
      attempt "$id" "$project" STUB_VERIFY_FAILS=1
      holds "$id" 1 "the image does not verify, so nothing was made" ;;
    raw-unpack-fails)
      attempt "$id" "$project" STUB_RAW_FAILS=1
      holds "$id" 1 "cannot be unpacked to be searched" ;;
    judged-image-unstamped)
      judged "$id" "$project" "$approved_image" STUB_CERT_image=unstamped
      holds "$id" 1 "the image's signature has no time stamp" spctl ;;
    judged-image-unverified)
      judged "$id" "$project" "$approved_image" STUB_VERIFY_FAILS=1
      holds "$id" 1 "the image does not verify" spctl ;;
    judged-app-unstamped)
      judged "$id" "$project" "$approved_image" STUB_CERT_judged=unstamped
      holds "$id" 1 "the app's signature has no time stamp" ;;
    judged-app-unverified)
      judged "$id" "$project" "$approved_image" STUB_VERIFY_APP_FAILS=1
      holds "$id" 1 "the app's signature does not verify" ;;
    judged-other-entitlement)
      judged "$id" "$project" "$approved_image" STUB_OTHER_ENTITLEMENT=1
      holds "$id" 1 "other than its one entitlement" ;;
    judged-unreadable-certificate)
      judged "$id" "$project" "$approved_image" STUB_OPENSSL_FAILS=1
      holds "$id" 1 "a certificate cannot be read" ;;
    judge-stopped-mounted) judge_stopped "$id" "$project" TERM mounted ;;
    judge-stopped-attaching) judge_stopped "$id" "$project" INT attaching ;;
    judge-unmounted)
      judged "$id" "$project" "$approved_image" STUB_ATTACH_UNMOUNTED=1
      holds "$id" 1 "the image does not mount" ;;
    judge-own-attach) judge_own_attach "$id" "$project" ;;
    judge-blind-listing)
      judged "$id" "$project" "$approved_image" STUB_ATTACH_UNMOUNTED=1 STUB_BLIND_LISTING=1
      holds "$id" 1 "the image does not mount" ;;
    left-by-create)
      attempt "$id" "$project" STUB_CREATE_LEAVES=1 STUB_STAPLE_FAILS=image
      holds "$id" 1 "could not be attached to the image" ;;
    apple-app-invalid)
      attempt "$id" "$project" STUB_APPLE_app=invalid
      holds "$id" 1 "Apple says Invalid" "stapler staple app" ;;
    apple-image-invalid)
      attempt "$id" "$project" STUB_APPLE_image=invalid
      holds "$id" 1 "Apple says Invalid" "stapler staple image" ;;
    app-complaint)
      attempt "$id" "$project" STUB_APPLE_LOG_app=complaint
      holds "$id" 1 "has complaints" "stapler staple app" ;;
    image-complaint)
      attempt "$id" "$project" STUB_APPLE_LOG_image=complaint
      holds "$id" 1 "has complaints" "stapler staple image" ;;
    app-silent)
      attempt "$id" "$project" STUB_APPLE_app=silent
      holds "$id" 77 "has not answered within the hour for the app, submission aaaaaaaa-1111" "stapler staple app" ;;
    image-silent)
      attempt "$id" "$project" STUB_APPLE_image=silent
      holds "$id" 77 "has not answered within the hour for the image, submission bbbbbbbb-2222" ;;
    app-refused)
      attempt "$id" "$project" STUB_APPLE_app=refused
      holds "$id" 1 "could not be asked about the app" "stapler staple app" ;;
    app-offline)
      attempt "$id" "$project" STUB_APPLE_app=offline
      holds "$id" 1 "could not be asked about the app" "stapler staple app" ;;
    app-sign-fails)
      attempt "$id" "$project" STUB_SIGN_FAILS=app
      holds "$id" 1 "no ad hoc copy is made" "codesign sign app ad hoc" ;;
    image-sign-fails)
      attempt "$id" "$project" STUB_SIGN_FAILS=image
      holds "$id" 1 "the image could not be signed" "notarytool submit image" ;;
    app-unstamped)
      attempt "$id" "$project" STUB_CERT_app=unstamped
      holds "$id" 1 "no time stamp" "notarytool submit app" ;;
    app-development)
      attempt "$id" "$project" STUB_CERT_app=development
      holds "$id" 1 "not signed with a Developer ID Application certificate" "notarytool submit app" ;;
    image-unstamped)
      attempt "$id" "$project" STUB_CERT_image=unstamped
      holds "$id" 1 "no time stamp" "notarytool submit image" ;;
    staple-app)
      attempt "$id" "$project" STUB_STAPLE_FAILS=app
      holds "$id" 1 "could not be attached to the app" "image make" ;;
    staple-image)
      attempt "$id" "$project" STUB_STAPLE_FAILS=image
      holds "$id" 1 "could not be attached to the image" ;;
    spctl-rejected)
      attempt "$id" "$project" STUB_SPCTL=rejected
      holds "$id" 1 "Gatekeeper rejects the image" ;;
    spctl-plain)
      attempt "$id" "$project" STUB_SPCTL=plain
      holds "$id" 1 "does not call the image notarized" ;;
    syspolicy-submission)
      attempt "$id" "$project" STUB_SYSPOLICY_FAILS=notary-submission
      holds "$id" 1 "not ready to be sent to Apple" "notarytool submit app" ;;
    syspolicy-distribution)
      attempt "$id" "$project" STUB_SYSPOLICY_FAILS=distribution
      holds "$id" 1 "not fit to be given out" ;;
    validate-app)
      attempt "$id" "$project" STUB_VALIDATE_FAILS=app
      holds "$id" 1 "the app carries no ticket" ;;
    validate-image)
      attempt "$id" "$project" STUB_VALIDATE_FAILS=image
      holds "$id" 1 "the image carries no ticket" ;;
    two-entitlements)
      attempt "$id" "$project" STUB_TWO_ENTITLEMENTS=1
      holds "$id" 1 "other than its one entitlement" ;;
    certificate-address)
      attempt "$id" "$project" STUB_CERTIFICATE_ADDRESS=1
      holds "$id" 1 "a certificate holds an e-mail address" ;;
    name-in-image)
      attempt "$id" "$project" STUB_COMPUTER=newfs_apfs
      holds "$id" 1 "name of this computer: third-party/image.raw" ;;
    no-profile)
      attempt "$id" "$project" DHVANI_NOTARY_PROFILE=
      holds "$id" 77 "needs DHVANI_RELEASE_SIGN_ID and DHVANI_NOTARY_PROFILE" &&
        { [ ! -s "$CHECK_TMP/cases/$id/calls" ] || { echo "$id: called something without the profile"; return 1; }; } ;;
    no-identity)
      attempt "$id" "$project" DHVANI_RELEASE_SIGN_ID=
      holds "$id" 77 "needs DHVANI_RELEASE_SIGN_ID and DHVANI_NOTARY_PROFILE" &&
        { [ ! -s "$CHECK_TMP/cases/$id/calls" ] || { echo "$id: called something without the identity"; return 1; }; } ;;
    *) die "no scenario $name" ;;
  esac
}

# ---- check 99, and --judge on a plain image ------------------------------------------------------------------

# guard <check 99> <approved folder> <BREAK or nothing>: must end with 77 and ask Apple nothing.
guard() {
  local d=$CHECK_TMP/cases/guard rc=0
  rm -rf "$d" && mkdir -p "$d/state"
  : >"$d/calls"
  env -u BREAK PATH="$stubs:$PATH" STUB_LOG="$d/calls" STUB_STATE="$d/state" STUB_IDENTITY="$release_id" \
    STUB_PROFILE="$profile" DHVANI_APPROVED_DIR="$2" ${3:+BREAK="$3"} "$1" >"$d/log" 2>&1 || rc=$?
  [ "$rc" = 77 ] || { echo "99 ended with $rc on an image that is not approved: $(said "$d/log")"; return 1; }
  ! grep -q -e '^spctl' -e '^stapler' -e '^notarytool' -e '^syspolicy' "$d/calls" ||
    { echo "99 asked Apple about an image that is not approved"; return 1; }
}

# judge_guard <project> <plain image>: --judge on an image that is not approved must end with 77 and ask nothing.
judge_guard() {
  local d=$CHECK_TMP/cases/judge-guard rc=0
  rm -rf "$d" && mkdir -p "$d/state"
  : >"$d/calls"
  env PATH="$stubs:$PATH" STUB_LOG="$d/calls" STUB_STATE="$d/state" STUB_IDENTITY="$release_id" \
    STUB_PROFILE="$profile" bash "$1/scripts/package-mac.sh" --judge "$2" >"$d/log" 2>&1 || rc=$?
  [ "$rc" = 77 ] || { echo "--judge ended with $rc on an image that is not approved: $(said "$d/log")"; return 1; }
  ! grep -q -e '^spctl' -e '^stapler' -e '^notarytool' -e '^syspolicy' "$d/calls" ||
    { echo "--judge asked Apple about an image that is not approved"; return 1; }
}

# A tree of its own for check 99, where package-mac.sh only writes down that it was called: 99 must not even call it
# for an image that is not approved.
fake_tree() { # <folder> [sed expression for 99]
  local fake=$1
  rm -rf "$fake" && mkdir -p "$fake/scripts/checks/pipeline/lib"
  cp "$DHVANI_ROOT/Cargo.toml" "$fake/"
  cp "$DHVANI_CHECKS/lib.sh" "$fake/scripts/checks/"
  cp "$DHVANI_CHECKS/pipeline/lib/package.sh" "$fake/scripts/checks/pipeline/lib/"
  printf '#!/bin/bash\necho "package-mac.sh called" >>"$STUB_LOG"\nexit 1\n' >"$fake/scripts/package-mac.sh"
  # An empty expression changes nothing.
  sed -e "${2:-}" "$DHVANI_CHECKS/pipeline/99-approved-download.sh" \
    >"$fake/scripts/checks/pipeline/99-approved-download.sh"
  chmod +x "$fake/scripts/checks/pipeline/99-approved-download.sh"
}
guard_alone() { # <folder of the fake tree> <plain images>
  guard "$1/scripts/checks/pipeline/99-approved-download.sh" "$2" "" || return 1
  ! grep -q 'package-mac.sh called' "$CHECK_TMP/cases/guard/calls" ||
    { echo "99 called package-mac.sh for an image that is not approved"; return 1; }
}

# ---- the plain run -------------------------------------------------------------------------------------------

make_project "$CHECK_TMP/made" ""
results=$CHECK_TMP/results
mkdir -p "$results" "$CHECK_TMP/cases"

# The first one runs alone: if nothing can be packaged, the rest would only repeat it.
attempt first "$CHECK_TMP/made"
[ "$(cat "$CHECK_TMP/cases/first/rc")" != 77 ] ||
  blocked "package-mac.sh cannot run here: $(said "$CHECK_TMP/cases/first/log")"

# run_scenarios <project> <name...>: a few at a time, each in folders of its own. A file for each in $results says
# ok or why not.
run_scenarios() {
  local project=$1 name running=0
  shift
  for name in "$@"; do
    (
      if why=$(scenario "$name" "$project"); then echo ok >"$results/$name"; else printf '%s\n' "${why:-failed}" >"$results/$name"; fi
    ) &
    running=$((running + 1))
    [ $((running % 3)) != 0 ] || wait
  done
  wait
}

all="good apple-app-invalid apple-image-invalid app-complaint image-complaint app-silent image-silent app-refused
  app-offline
  app-sign-fails image-sign-fails app-unstamped app-development image-unstamped staple-app staple-image
  spctl-rejected spctl-plain syspolicy-submission syspolicy-distribution validate-app validate-image
  two-entitlements certificate-address name-in-image no-profile no-identity source-private library-private
  log-not-accepted notarytool-fails image-unverified raw-unpack-fails judged-image-unstamped judged-image-unverified
  judged-app-unstamped judged-app-unverified judged-other-entitlement judged-unreadable-certificate
  judge-stopped-mounted judge-stopped-attaching judge-unmounted judge-own-attach judge-blind-listing left-by-create"

# The approved image of one good run, and a plain one, for what comes after.
scenario good "$CHECK_TMP/made" good-image >"$CHECK_TMP/good.why" 2>&1 || {
  breaking || fail "$(cat "$CHECK_TMP/good.why")"
  die "the good run is not good before anything was taken out: $(cat "$CHECK_TMP/good.why")"
}
approved_image=$(echo "$CHECK_TMP"/cases/good-image/out/Dhvani-*.dmg)
package "$CHECK_TMP/made" "$CHECK_TMP/plain-out" "$CHECK_TMP/plain.log" PATH="$stubs:$PATH" \
  STUB_LOG="$CHECK_TMP/plain.calls" STUB_STATE="$CHECK_TMP/plain.state"
[ "$PACKAGED" = 0 ] || die "cannot make a plain image: $(said "$CHECK_TMP/plain.log")"
! grep -q -e '^spctl' -e '^notarytool' -e '^stapler' -e '^syspolicy' "$CHECK_TMP/plain.calls" 2>/dev/null ||
  fail "a package without --approved asked Apple"

# check 99 names the image after the real version, not after the made-up one.
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p' "$DHVANI_ROOT/Cargo.toml")
mkdir -p "$CHECK_TMP/for99/plain" "$CHECK_TMP/for99/approved" "$CHECK_TMP/for99/none"
cp "$(echo "$CHECK_TMP"/plain-out/Dhvani-*.dmg)" "$CHECK_TMP/for99/plain/Dhvani-$version.dmg"
cp "$approved_image" "$CHECK_TMP/for99/approved/Dhvani-$version.dmg"
check99=$DHVANI_CHECKS/pipeline/99-approved-download.sh

if ! breaking; then
  # shellcheck disable=SC2086  # the names have no spaces
  run_scenarios "$CHECK_TMP/made" $all
  for name in $all; do
    why=$(cat "$results/$name" 2>/dev/null || echo "$name did not finish")
    [ "$why" = ok ] || fail "$why"
  done
  why=$(judge_guard "$CHECK_TMP/made" "$(echo "$CHECK_TMP"/plain-out/Dhvani-*.dmg)") || fail "$why"
  fake_tree "$CHECK_TMP/guardroot"
  why=$(guard_alone "$CHECK_TMP/guardroot" "$CHECK_TMP/for99/plain") || fail "$why"
  # Without an approved image, check 99 is blocked and asks nothing, whether or not it is spoiled.
  for brk in "" 1; do
    why=$(guard "$check99" "$CHECK_TMP/for99/plain" "$brk") || fail "$why"
    why=$(guard "$check99" "$CHECK_TMP/for99/none" "$brk") || fail "$why"
  done
  # And with an approved one, under the stand-ins, its rules hold and its spoils are caught.
  mkdir -p "$CHECK_TMP/state99"
  : >"$CHECK_TMP/state99/image-released"
  : >"$CHECK_TMP/state99/app-released"
  for brk in "" 1; do
    rc=0
    env -u BREAK PATH="$stubs:$PATH" STUB_LOG="$CHECK_TMP/99.calls" STUB_STATE="$CHECK_TMP/state99" \
      STUB_IDENTITY="$release_id" STUB_PROFILE="$profile" DHVANI_APPROVED_DIR="$CHECK_TMP/for99/approved" \
      ${brk:+BREAK=1} "$check99" >"$CHECK_TMP/99.log" 2>&1 || rc=$?
    [ "$rc" = "${brk:-0}" ] || fail "check 99 on an approved image ended with $rc${brk:+ when spoiled}: $(said "$CHECK_TMP/99.log")"
  done
  ok "$(echo $all | wc -w | tr -d ' ') cases: the steps in order, every refusal leaves nothing, nothing private printed, nothing asked of Apple"
  exit 0
fi

# ---- spoiled, for prove mode: one rule at a time taken out of a copy of the scripts ---------------------------

tried=0
missed=""

# without <rule> <scenario> <file in scripts/> <sed expression>...: the scenario must notice that the rule is gone.
# Run a few at a time. With author set, that is the copy's git user name when it runs.
author=
without() {
  local rule=$1 name=$2 file=$3 copy=$CHECK_TMP/without/$((tried + 1))
  shift 3
  tried=$((tried + 1))
  mkdir -p "$CHECK_TMP/without"
  copy_project "$CHECK_TMP/made" "$copy"
  for expression in "$@"; do
    sed -i '' -e "$expression" "$copy/scripts/$file"
  done
  ! cmp -s "$copy/scripts/$file" "$CHECK_TMP/made/scripts/$file" || die "could not take out: $rule"
  bash -n "$copy/scripts/$file" || die "the script without $rule does not parse"
  commit "$copy" || die "cannot commit without $rule"
  # Before the run starts: it reads the name in its first moments.
  [ -z "$author" ] || git -C "$copy" config user.name "$author"
  (
    if scenario "$name" "$copy" "without-$tried" >"$results/without-$tried" 2>&1; then
      echo "not noticed" >"$results/without-$tried"
    else
      printf 'noticed: ' >"$results/without-$tried.seen"
    fi
  ) &
  rules[tried]=$rule
  [ $((tried % 3)) != 0 ] || wait
}

without "the search of the source stopping an approved run" source-private package-mac.sh \
  '/^found=\$(search "\$source" \.) ||/{n;s/^refuse_if.*/:/;}'
without "the search of the libraries stopping an approved run" library-private package-mac.sh \
  '/^found=\$(search "\$source" third-party \.cargo) ||/{n;s/^refuse_if.*/:/;}'
without "the log saying Accepted" log-not-accepted package-mac.sh \
  's/^  \[ "\$(jq -r .\.status \/\/ empty. "\$tmp\/log\.json")" = Accepted \] &&$/  true \&\&/'
without "a failing notarytool" notarytool-fails package-mac.sh \
  's/^  \[ "\$status" = 0 \] || die "notarytool failed.*$/  :/'
without "the image verifying" image-unverified package-mac.sh \
  's/^hdiutil verify "\$dmg" >\/dev\/null 2>&1 || die "the image does not verify, so nothing was made"$/:/'
without "the image unpacking" raw-unpack-fails package-mac.sh \
  's/^  die "the image cannot be unpacked to be searched, so nothing was made"$/  true/'
without "the image's certificate, judged" judged-image-unstamped package-mac.sh \
  '/^judge() {/,/^}/s/^  developer_id "\$1" "the image"$/  :/'
without "the image verifying, judged" judged-image-unverified package-mac.sh \
  's/^  hdiutil verify "\$1" >\/dev\/null 2>&1 || die "the image does not verify"$/  :/'
without "the app's certificate, judged" judged-app-unstamped package-mac.sh \
  '/^judge() {/,/^}/s/^  developer_id "\$app" "the app"$/  :/'
without "the app's signature verifying" judged-app-unverified package-mac.sh \
  's/|| die "the app.s signature does not verify"$/|| true/'
without "which entitlement it is" judged-other-entitlement package-mac.sh \
  's/^    grep -q .<key>com.*audio-input.*<<<"\$entitlements" ||$/    true ||/'
without "a certificate being readable" judged-unreadable-certificate package-mac.sh \
  's/^      die "a certificate cannot be read"$/      true/'
without "the eject when stopped" judge-stopped-mounted package-mac.sh '/^finish() {$/,/^}$/s/^  eject$/  :/'
without "the hold while the image attaches" judge-stopped-attaching package-mac.sh \
  's/^  trap .stopped=1. INT TERM HUP$/  :/' 's/^  (trap .. INT TERM HUP; diskutil image attach/  (diskutil image attach/'
without "ejecting what is not mounted" judge-unmounted package-mac.sh \
  's/^  \[ -n "\$tmp" \] || return 0$/  grep -q -F " on $mnt " <<<"$(mount)" || return 0/'
without "a second listing of the images" judge-blind-listing package-mac.sh 's/{ hdiutil info; hdiutil info; }/hdiutil info/'
without "ejecting what diskutil left" left-by-create package-mac.sh \
  's/mine = (index(\$0, ours) == 1) }$/mine = (index($0, ours "judged\/") == 1) }/'
without "judging a copy of its own" judge-own-attach package-mac.sh \
  's/^  attach "\$tmp\/judged\/image\.dmg" ||/  attach "$1" ||/'
without "the Accepted rule" apple-app-invalid package-mac.sh \
  's/^  if \[ "\$state" != Accepted \]; then$/  if false; then/'
without "the rule on complaints" app-complaint package-mac.sh \
  's/length. "\$tmp\/log\.json")" = 0 \]/length'\'' "$tmp\/log.json")" != x ]/'
without "the 77 after no answer" app-silent package-mac.sh \
  's/blocked "Apple has not answered/die "Apple has not answered/'
without "a number before the 77" app-offline package-mac.sh 's/^    if \[ -n "\$id" \] &&$/    if true \&\&/'
without "no fallback to ad hoc" app-sign-fails bundle-mac.sh '/die "no ad hoc copy is made/d'
without "the time stamp" app-unstamped package-mac.sh 's/^  grep -q .\^Timestamp=. <<<"\$said" ||/  true ||/'
without "the Developer ID rule" app-development package-mac.sh \
  "s/^  grep -q '\^Authority=Developer ID Application:' <<<\"\$said\" ||\$/  true ||/"
without "the ticket on the app" staple-app package-mac.sh \
  's/|| die "the ticket could not be attached to the app, so nothing was made"/|| true/'
without "the ticket on the image" staple-image package-mac.sh \
  's/|| die "the ticket could not be attached to the image, so nothing was made"/|| true/'
without "Notarized in Gatekeeper's answer" spctl-plain package-mac.sh \
  "s/^  grep -q 'source=Notarized Developer ID' <<<\"\$said\" ||/  true ||/"
without "print neither, in package-mac.sh" app-refused package-mac.sh \
  's/^    for my \$value (@hide) { s\/\\Q\$value\\E\/<hidden>\/g }$//'
without "print neither, in bundle-mac.sh" app-sign-fails bundle-mac.sh \
  's/sed -E -e "s\/\$escaped\/<identity>\/g" \\$/sed -E \\/'
without "the order of the two uploads" good package-mac.sh \
  '/^\[ -z "\$approved" \] || approve_app$/d' \
  '/^\[ -z "\$approved" \] || approve_image$/a\
[ -z "$approved" ] || approve_app
'
without "the look before sending" syspolicy-submission package-mac.sh \
  's/die "syspolicy_check finds the app not ready.*/true/'
without "the look at the finished app" syspolicy-distribution package-mac.sh \
  's/|| die "syspolicy_check finds the app not fit to be given out"/|| true/'
without "one entitlement" two-entitlements package-mac.sh \
  's/die "the app asks for other than its one entitlement, the microphone"/true/'
without "no address in a certificate" certificate-address package-mac.sh \
  's/\*@\*) die "a certificate holds an e-mail address" ;;/*@*) ;;/'
without "the app's ticket, judged" validate-app package-mac.sh 's/|| die "the app carries no ticket from Apple"/|| true/'
without "the image's ticket, judged" validate-image package-mac.sh \
  's/|| die "the image carries no ticket from Apple"/|| true/'
without "the search of the image" name-in-image package-mac.sh \
  's/^found=\$(git_name=\$image_git_name search "\$tmp\/unpacked".*/found=""/'
without "no values, no run" no-profile package-mac.sh 's/^    blocked "--approved needs.*/    true/'
without "the approved read-me" good package-mac.sh \
  '/^read_me() {$/,/^  cat <<EOF$/s/^  if \[ -n "\$approved" \]; then$/  if false; then/'
without "nothing goes to the folder before the end" spctl-rejected package-mac.sh \
  '/^hdiutil verify "\$dmg" >\/dev\/null 2>&1 || die "the image does not verify/a\
mkdir -p "$out"; cp "$dmg" "$out/"
'

# A git user name that the image holds, as an owner's legal name might: an approved build must still be made.
named=$CHECK_TMP/named
copy_project "$CHECK_TMP/made" "$named"
git -C "$named" config user.name newfs_apfs
package "$named" "$CHECK_TMP/named-out" "$CHECK_TMP/named.log" PATH="$stubs:$PATH" STUB_LOG="$CHECK_TMP/named.calls" \
  STUB_STATE="$CHECK_TMP/named.state"
[ "$PACKAGED" = 1 ] && grep -q -F -e "git user name of this Mac: third-party/image.raw" "$CHECK_TMP/named.log" ||
  die "the made-up name is not found in the image of a plain package: $(said "$CHECK_TMP/named.log")"
author=newfs_apfs
without "git's name left out of the approved image's search" good package-mac.sh \
  '/^\[ -z "\$approved" \] || image_git_name=""$/d'
author=

wait

# --judge without its first look at the signature, and check 99 without its own.
dir=$CHECK_TMP/without/judge
copy_project "$CHECK_TMP/made" "$dir"
sed -i '' '/^  grep -q .\^Authority=Developer ID Application:. <<<"\$said" ||$/{N;/blocked "the image is not signed/d;}' \
  "$dir/scripts/package-mac.sh"
! cmp -s "$dir/scripts/package-mac.sh" "$CHECK_TMP/made/scripts/package-mac.sh" || die "could not take out --judge's look"
bash -n "$dir/scripts/package-mac.sh" || die "package-mac.sh without --judge's look does not parse"
tried=$((tried + 1))
judge_guard "$dir" "$(echo "$CHECK_TMP"/plain-out/Dhvani-*.dmg)" >/dev/null 2>&1 &&
  missed="${missed:+$missed, }--judge's look at the signature"

fake_tree "$CHECK_TMP/guardroot"
guard_alone "$CHECK_TMP/guardroot" "$CHECK_TMP/for99/plain" >/dev/null 2>&1 || die "check 99 is not guarded as it is"
fake_tree "$CHECK_TMP/guardroot" '/^grep -q .\^Authority=Developer ID Application:. <<<"\$said" ||$/,+1d'
! cmp -s "$CHECK_TMP/guardroot/scripts/checks/pipeline/99-approved-download.sh" \
  "$DHVANI_CHECKS/pipeline/99-approved-download.sh" || die "could not take out 99's look"
tried=$((tried + 1))
guard_alone "$CHECK_TMP/guardroot" "$CHECK_TMP/for99/plain" >/dev/null 2>&1 &&
  missed="${missed:+$missed, }check 99's look at the signature"

i=0
for rule in "${rules[@]}"; do
  i=$((i + 1))
  [ -e "$results/without-$i.seen" ] || missed="${missed:+$missed, }$rule"
done

if [ -n "$missed" ]; then
  echo "prove: not noticed: $missed"
  exit 0
fi
fail "all $tried rules taken out of the scripts were noticed"
