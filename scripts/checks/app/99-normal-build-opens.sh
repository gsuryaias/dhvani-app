#!/bin/bash
# The build that ships opens: it stays running, writes its log in its home folder and gets its menu-bar item.
# Nothing had ever started it. It runs with a home folder of its own, which holds what 0.2.0 left, so that the key
# is changed once: one line of the settings file, and the mark `single-key`. The owner's two folders must not
# change. DHVANI_BUNDLE=<Dhvani.app> takes a finished bundle instead of building one.
# Prove: the program in a copy of the bundle is one that ends at once; the mark is there before.
# alone: yes
# timeout: 900
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/app/lib/mac.sh"

need_mac
need_workspace
# 1. With another home folder a second copy would not find the first, and both would take the key.
pgrep -x Dhvani >/dev/null && blocked "a Dhvani is running: it would not be seen from another home folder, so quit it first"
# 2. It runs this check again under the lock, so what is above is asked once more while the screen is held.
take_the_screen
make_tmp
unset MallocLargeCache

LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/Support/lsregister
APP=$DHVANI_ROOT/target/Dhvani.app
FIXTURE=$DHVANI_ROOT/crates/core/src/config/config-0.2.0.toml
[ -f "$FIXTURE" ] || die "the settings file of 0.2.0 is missing from the tree"
OTHER_HOME=$CHECK_TMP/home
APP_PID=""

# Ends only the process this check found running from the bundle it opened.
end_app() {
  local i
  [ -n "$APP_PID" ] || return 0
  kill "$APP_PID" 2>/dev/null || true
  for i in $(seq 150); do kill -0 "$APP_PID" 2>/dev/null || break; sleep 0.1; done
  if kill -0 "$APP_PID" 2>/dev/null; then
    kill -9 "$APP_PID" 2>/dev/null || true
    return 1
  fi
  APP_PID=""
}

# In place of mac.sh's.
_cleanup() {
  end_app || true
  # The throw-away bundles are forgotten by the system before they are removed.
  for bundle in "$CHECK_TMP/Home.app" "$CHECK_TMP/Broken.app"; do
    [ -d "$bundle" ] && { "$LSREGISTER" -u "$bundle" >/dev/null 2>&1 || true; }
  done
  [ -n "$CHECK_TMP" ] && rm -rf "$CHECK_TMP"
  return 0
}

# compile <name> <C source>: a small program in CHECK_TMP.
compile() {
  command -v cc >/dev/null 2>&1 || blocked "cc is missing (Xcode's command line tools have it)"
  printf '%s\n' "$2" >"$CHECK_TMP/$1.c"
  cc -o "$CHECK_TMP/$1" "$CHECK_TMP/$1.c" || die "cannot compile $1"
}

mkdir -p "$OTHER_HOME"

# 3. Before anything of ours runs with it: does a program opened like this really get that home folder?
compile says-home '#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
int main(void) { const char *home = getenv("HOME"); printf("%s\n", home ? home : ""); fflush(stdout); sleep(1); return 0; }'
mkdir -p "$CHECK_TMP/Home.app/Contents/MacOS"
cp "$CHECK_TMP/says-home" "$CHECK_TMP/Home.app/Contents/MacOS/home"
cat >"$CHECK_TMP/Home.app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>dev.dhvani.probe.home$$</string>
<key>CFBundleExecutable</key><string>home</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$CHECK_TMP/Home.app" >/dev/null 2>&1 || die "cannot sign the small program"
open -n -g --env HOME="$OTHER_HOME" --stdout "$CHECK_TMP/home.out" --stderr "$CHECK_TMP/home.err" "$CHECK_TMP/Home.app" ||
  blocked "open cannot start a small program of our own"
for _ in $(seq 100); do [ -s "$CHECK_TMP/home.out" ] && break; sleep 0.1; done
[ "$(cat "$CHECK_TMP/home.out" 2>/dev/null)" = "$OTHER_HOME" ] ||
  blocked "a program opened with another HOME does not get it, so the owner's folders could be touched: Dhvani is not opened"

# 4. Every file of the two folders that are the owner's, with the time it was last written.
owner_folders() {
  local folder
  for folder in "$HOME/Library/Application Support/Dhvani" "$HOME/Library/Logs/Dhvani"; do
    if [ -e "$folder" ]; then
      /usr/bin/find "$folder" -exec stat -f '%Fm %z %N' {} + | LC_ALL=C sort -k3
    else
      printf 'absent %s\n' "$folder"
    fi
  done
}
owner_folders >"$CHECK_TMP/before"

# 5. The normal build, or the bundle given, opened the same way.
if [ -n "${DHVANI_BUNDLE:-}" ]; then
  need "$DHVANI_BUNDLE/Contents/MacOS/Dhvani" "there is no app at DHVANI_BUNDLE"
  APP=$(cd "$DHVANI_BUNDLE" && pwd -P)
else
  "$DHVANI_ROOT/scripts/bundle-mac.sh" dhvani >"$CHECK_TMP/bundle" 2>&1 ||
    { tail -n 20 "$CHECK_TMP/bundle" >&2; fail "the normal build could not be bundled"; }
fi
! /usr/bin/grep -q -a -F DHVANI_E2E_DIR "$APP/Contents/MacOS/Dhvani" || die "this is a test build, not the normal one"

problems=""
problem() { problems="${problems:+$problems; }$*"; }
asked=0
ran=""

# open_and_look <bundle> [mark-first]: one start over what 0.2.0 left. Sets problems, asked and ran.
open_and_look() {
  local app=$1 support start pid refused changed
  problems=""
  asked=0
  rm -rf "$OTHER_HOME"
  support="$OTHER_HOME/Library/Application Support/Dhvani"
  mkdir -p "$support"
  cp "$FIXTURE" "$support/config.toml"
  : >"$support/setup-done"
  [ "${2:-}" = mark-first ] && : >"$support/single-key"

  start=$(date '+%Y-%m-%d %H:%M:%S')
  open -n -g --env HOME="$OTHER_HOME" --stdout "$CHECK_TMP/app.out" --stderr "$CHECK_TMP/app.err" "$app" ||
    problem "open could not start it"
  # The one that runs from this bundle, and no other.
  for _ in $(seq 50); do
    for pid in $(pgrep -x Dhvani || true); do
      case $(ps -o command= -p "$pid" 2>/dev/null) in
        "$app/Contents/MacOS/Dhvani"*) APP_PID=$pid ;;
      esac
    done
    [ -n "$APP_PID" ] && break
    sleep 0.1
  done

  # 6. After 10 s it is alive, its log is in the other home folder, and macOS was asked for the menu-bar item and
  # did not refuse it.
  sleep 10
  ran=$APP_PID
  if [ -z "$APP_PID" ] || ! kill -0 "$APP_PID" 2>/dev/null; then
    APP_PID=""
    problem "the app is not running 10 s after it was opened"
  else
    /usr/bin/log show --start "$start" --style compact \
      --predicate "processID == $APP_PID AND (eventMessage CONTAINS \"Requesting scene\" OR eventMessage CONTAINS \"scene activation failed\")" \
      >"$CHECK_TMP/system" 2>"$CHECK_TMP/system.err" ||
      blocked "the system log cannot be read: $(head -n 1 "$CHECK_TMP/system.err")"
    asked=$(grep -c 'Requesting scene .*com\.apple\.appkit\.status-items' "$CHECK_TMP/system" || true)
    refused=$(grep -c 'scene activation failed' "$CHECK_TMP/system" || true)
    if [ "$refused" -gt 0 ]; then
      problem "macOS refused the menu-bar item: $refused of $asked requests failed"
    fi
  fi
  grep -q 'starting ' "$OTHER_HOME/Library/Logs/Dhvani/dhvani.log" 2>/dev/null ||
    problem "the app wrote no log in the home folder it was given"

  # 7. Only that process.
  end_app || problem "the app did not end when asked to"

  # The key was changed once: one line of the settings file, and the mark.
  # diff ends with 1 where the files differ, as they are meant to.
  changed=$({ diff "$FIXTURE" "$support/config.toml" || true; } | sed -n 's/^> //p')
  [ "$changed" = 'hotkey = "RightOption"' ] ||
    problem "not exactly the key's line of the settings file changed: '$changed'"
  [ -f "$support/single-key" ] || problem "there is no mark"

  # 8. Nothing of the owner's was touched.
  owner_folders >"$CHECK_TMP/after"
  if ! cmp -s "$CHECK_TMP/before" "$CHECK_TMP/after"; then
    diff "$CHECK_TMP/before" "$CHECK_TMP/after" | sed "s|$HOME|~|g" >&2 || true
    problem "the owner's Dhvani folders changed"
  fi
}

if breaking; then
  compile ends 'int main(void) { return 0; }'
  cp -R "$APP" "$CHECK_TMP/Broken.app"
  cp "$CHECK_TMP/ends" "$CHECK_TMP/Broken.app/Contents/MacOS/Dhvani"
  codesign --force --sign - "$CHECK_TMP/Broken.app" >/dev/null 2>&1 || die "cannot sign the spoiled copy"
  open_and_look "$(cd "$CHECK_TMP/Broken.app" && pwd -P)"
  case $problems in
    *"is not running"*) first=$problems ;;
    *)
      printf 'prove: a program that ends at once was not caught: %s\n' "${problems:-nothing was wrong}"
      exit 0
      ;;
  esac
  open_and_look "$APP" mark-first
  case $problems in
    *"not exactly the key's line"*) ;;
    *)
      printf 'prove: a mark that is there before was not caught: %s\n' "${problems:-nothing was wrong}"
      exit 0
      ;;
  esac
  fail "both spoils were caught. A program that ends at once: $first. A mark before: $problems"
fi

open_and_look "$APP"
[ -z "$problems" ] || fail "$problems"
# A running app that was never seen to ask for its item proves nothing about the icon.
[ "$asked" -gt 0 ] || blocked "the system log holds no request for a menu-bar item from process $ran"
ok "the normal build opened and stayed, logged in the home folder it was given, got its menu-bar item ($asked request, none refused), changed the old key once, and the owner's folders are as before"
