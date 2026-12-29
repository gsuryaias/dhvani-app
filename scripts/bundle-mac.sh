#!/bin/bash
# Builds, bundles and signs Dhvani.app (dev.dhvani.app) and Testpad.app (dev.dhvani.testpad)
# into target/.
#
# usage: scripts/bundle-mac.sh [dhvani|testpad] [--example <name>] [--features <list>] [--debug]
#
#   dhvani | testpad   build only this one (default: both)
#   --example <name>   bundle this example of dhvani-platform as Dhvani.app, for probing
#   --features <list>  cargo features for the Dhvani build, for example e2e
#   --debug            debug build instead of release
#
# Both apps are signed with DHVANI_SIGN_ID, from the environment or from local.env. It can
# hold a personal name, so it is never printed. Without one, or if signing does not finish
# within 20 seconds, the apps are signed ad hoc: macOS then forgets their permissions at
# every build.
#
# DHVANI_RELEASE=1 is for the build that Apple is asked to approve (package-mac.sh --approved): it signs with
# DHVANI_RELEASE_SIGN_ID and a time stamp from Apple's server, gives codesign longer, and never falls back to ad
# hoc. It builds Dhvani alone, and plain: no example, features or debug build. The identity is never printed.
#
# Exit codes: 0 done, 1 failed, 77 cannot run here.
set -euo pipefail
cd "$(dirname "$0")/.."

die() { echo "bundle-mac: $*" >&2; exit 1; }
warn() { echo "bundle-mac: WARNING: $*" >&2; }

want=both
example=
features=
release=1
while [ $# -gt 0 ]; do
  case $1 in
    dhvani | testpad) want=$1 ;;
    --example) example=${2:?--example needs a name}; shift ;;
    --features) features=${2:?--features needs a list}; shift ;;
    --debug) release= ;;
    -h | --help) sed -n '2,/^set -/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
  shift
done
if [ -n "$example" ] && [ "$want" = testpad ]; then die "--example goes into Dhvani.app"; fi

approved=
[ "${DHVANI_RELEASE:-}" != 1 ] || approved=1
if [ -n "$approved" ] && { [ "$want" != dhvani ] || [ -n "$example$features" ] || [ -z "$release" ]; }; then
  die "an approved build is the plain Dhvani app and nothing else"
fi

[ "$(uname -s)" = Darwin ] || { echo "bundle-mac: blocked: needs a Mac" >&2; exit 77; }
command -v cargo >/dev/null || . "$HOME/.cargo/env" 2>/dev/null || true
command -v cargo >/dev/null || { echo "bundle-mac: blocked: cargo not found" >&2; exit 77; }
command -v jq >/dev/null || { echo "bundle-mac: blocked: jq not found (part of macOS 15 and later)" >&2; exit 77; }

# Only the identity of this mode is read from local.env. A variable that is already set wins, even an empty one,
# which forces an ad hoc signature (and ends an approved build).
if [ -n "$approved" ]; then
  if [ -z "${DHVANI_RELEASE_SIGN_ID+set}" ] && [ -f local.env ]; then
    DHVANI_RELEASE_SIGN_ID=$(set +u; . ./local.env >/dev/null 2>&1; printf '%s' "${DHVANI_RELEASE_SIGN_ID:-}")
  fi
  identity=${DHVANI_RELEASE_SIGN_ID:-}
  [ -n "$identity" ] || { echo "bundle-mac: blocked: an approved build needs DHVANI_RELEASE_SIGN_ID" >&2; exit 77; }
else
  if [ -z "${DHVANI_SIGN_ID+set}" ] && [ -f local.env ]; then
    DHVANI_SIGN_ID=$(set +u; . ./local.env >/dev/null 2>&1; printf '%s' "${DHVANI_SIGN_ID:-}")
  fi
  identity=${DHVANI_SIGN_ID:-}
fi

# codesign's messages can repeat the identity, so they are filtered before they are shown.
escaped=$(printf '%s' "${identity:-no-identity-here}" | sed -e 's/[][\.*^$+?(){}|/]/\\&/g')
redact() {
  sed -E -e "s/$escaped/<identity>/g" \
    -e 's/(Apple Development|Apple Distribution|Developer ID[^:]*|Mac Developer|iPhone Developer):[^"]*/\1: <hidden>/g'
}

# Runs a command and ends it after so many seconds, because a keychain password window
# would otherwise leave the script waiting for ever.
limited() { perl -e 'alarm shift; exec @ARGV or die "cannot start\n"' "$@"; }

# Builds with cargo and prints the path of the one executable it made.
build() {
  local flags=()
  [ -n "$release" ] && flags+=(--release)
  cargo build ${flags[@]+"${flags[@]}"} "$@" --message-format=json-render-diagnostics |
    jq -r 'select(.reason == "compiler-artifact" and .executable != null) | .executable' |
    tail -n 1
}

sign() { # <app> <entitlements or "">
  local app=$1 entitlements=$2 args=(--force --options runtime) output status seconds=20
  if [ -n "$approved" ]; then
    args+=(--timestamp)
    seconds=120 # Apple's time stamp server answers in seconds, and a slow line should not spoil the build
  else
    args+=(--timestamp=none)
  fi
  [ -n "$entitlements" ] && args+=(--entitlements "$entitlements")
  if [ -n "$identity" ]; then
    if output=$(limited "$seconds" codesign "${args[@]}" --sign "$identity" "$app" 2>&1); then
      how="signed with your identity"
    else
      status=$?
      printf '%s\n' "$output" | redact >&2
      warn "signing $app with your identity failed or took over $seconds s (status $status)."
      warn "If macOS shows a keychain window, only you can answer it (Always Allow), then run this again."
      [ -z "$approved" ] || die "no ad hoc copy is made for an approved build"
      identity=
    fi
  fi
  if [ -z "$identity" ]; then
    codesign "${args[@]}" --sign - "$app" 2>&1 | redact >&2
    how="signed ad hoc"
    warn "$app is signed ad hoc: macOS will forget its permissions at the next build."
  fi
  codesign --verify --strict "$app" 2>&1 | redact >&2 || die "the signature of $app does not verify"
}

bundle() { # <name> <executable> <Info.plist> <entitlements or ""> <icon or "">
  local name=$1 app=target/$1.app
  [ -n "$2" ] && [ -x "$2" ] || die "cargo built no executable for $name"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$2" "$app/Contents/MacOS/$name"
  cp "$3" "$app/Contents/Info.plist"
  [ -n "$5" ] && cp "$5" "$app/Contents/Resources/"
  # The licence and whose work is inside travel with the app; its menu opens the second.
  if [ "$name" = Dhvani ]; then
    cp LICENSE THIRD-PARTY.md "$app/Contents/Resources/"
    # What changed in each version, when there is such a list.
    if [ -f CHANGELOG.md ]; then cp CHANGELOG.md "$app/Contents/Resources/"; fi
  fi
  printf 'APPL????' >"$app/Contents/PkgInfo"
  plutil -lint -s "$app/Contents/Info.plist" >/dev/null || die "bad Info.plist for $name"
  xattr -cr "$app" # Finder information and resource forks make codesign refuse
  sign "$app" "$4"
  # The requirement is what macOS ties permissions to. It names the certificate, so only
  # a short hash of it is shown: it must stay the same from one build to the next.
  local requirement size
  requirement=$(codesign -d -r- "$app" 2>/dev/null | shasum | cut -c1-12)
  size=$(du -sk "$app" | cut -f1)
  echo "$app: $how, requirement $requirement, ${size} KB"
}

# Build everything before touching an app, so a compile error leaves the old apps alone.
dhvani_exe=
testpad_exe=
if [ "$want" != testpad ]; then
  if [ -n "$example" ]; then
    dhvani_exe=$(build -p dhvani-platform --example "$example") || die "the build failed"
  elif [ -n "$features" ]; then
    dhvani_exe=$(build -p dhvani-app --features "$features") || die "the build failed"
  else
    dhvani_exe=$(build -p dhvani-app) || die "the build failed"
  fi
fi
if [ "$want" != dhvani ]; then
  testpad_exe=$(build -p dhvani-testpad) || die "the build failed"
fi

if [ "$want" != testpad ]; then
  bundle Dhvani "$dhvani_exe" assets/mac/Dhvani-Info.plist assets/mac/dhvani.entitlements assets/mac/Dhvani.icns
fi
if [ "$want" != dhvani ]; then
  bundle Testpad "$testpad_exe" assets/mac/Testpad-Info.plist "" ""
fi
