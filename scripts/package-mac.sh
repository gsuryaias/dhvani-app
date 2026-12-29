#!/bin/bash
# Makes what can be passed on to somebody else, into target/package/:
#
#   Dhvani-<version>.dmg          the app, a link to Applications and READ ME FIRST.txt
#   Dhvani-<version>-source.zip   the source that builds it, libraries included (GPL-3.0, section 6)
#   SHA256SUMS.txt                the sums of those two, one line each, as `shasum -a 256` writes them
#
# usage: scripts/package-mac.sh [--out <folder>] [--approved]
#        scripts/package-mac.sh --judge <image>
#
#   --out <folder>   make the three files there instead (a folder named without "..")
#   --approved       sign with the Developer ID and have Apple approve the app and the image. THIS SENDS THE APP TO
#                    APPLE: only with the owner's yes, for each upload. It needs DHVANI_RELEASE_SIGN_ID and
#                    DHVANI_NOTARY_PROFILE in local.env, and ends with 77 without them. Neither is ever printed.
#   --judge <image>  ask of an approved image what somebody else's Mac will ask, and print the facts. --approved
#                    ends with this, and check 99 calls it. It asks Apple, so only of a Developer ID image.
#
# Without --approved the app is signed ad hoc (no name in the signature) and the image is not signed at all. Whoever
# gets it must allow it once in Privacy & Security.
#
# It packages what is committed (git archive HEAD), never a clone, so that no history and no unfinished file gets in.
# Plans, drawings and agents' notes are left out, and what is left is searched: a private file, a kind of file that
# the repository is not known to hold, or a line or a name with an address, a home folder or a name of this Mac or
# its owner, stops it, and the file is named. A search that does not work stops it too. The finished image is
# unpacked and searched as well. Everything happens in a temporary folder that is removed at the end, so no .app is
# left behind, and /Applications and target/Dhvani.app are not touched. The image holds a link to /Applications, so
# nothing here writes, deletes or changes permissions through the folder that holds that link.
#
# In the folder for the three files, only those three names are ever replaced, together, at the very end. Whatever
# else is there stays, an older version's image too. A run that fails or is stopped says in its last line that
# nothing was made, and which of the three names are there from an earlier run.
#
# The libraries go into the source as crates.io published them, as cargo's "local registry": the .crate files that
# building Dhvani for the Mac and for Windows needs, and the index lines of every library in Cargo.lock. A copy of
# a library with another hash than Cargo.lock names stops it. The app is built from that folder alone, with an empty
# CARGO_HOME, so what is handed out is known to build. Nothing is downloaded: when a file is not on this Mac, it
# ends with 77 and makes nothing, because the app may not be passed on without its source. It takes a full release
# build, so give it time.
#
# Exit codes: 0 made (or judged), 1 failed or something private was found, 77 cannot be done here.
set -euo pipefail
caller=$PWD
cd "$(dirname "$0")/.."

die() { echo "package-mac: $*" >&2; exit 1; }
blocked() { echo "package-mac: blocked: $*" >&2; exit 77; }
fact() { echo "package-mac: $*"; }
# The home folder written as ~, so that what is shown can be pasted.
short() { sed "s|${HOME}|~|g"; }
version_in() { sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p'; }

approved=
judge_only=
out=
image=
version=
tmp=
staging=  # a folder of this run's in the folder for the three files, while they are moved into place
complete= # set once the three files are where they were asked for
kept=     # where the files from before are, if they could not be put back

# The devices of every image whose file is in this run's temporary folder, mounted or only attached: what --judge
# attached, and anything diskutil left attached while it made an image. hdiutil names each image by the path it was
# given. While other images come and go, a listing can miss one and still end with 0, so two are taken.
ours_attached() {
  { hdiutil info; hdiutil info; } 2>/dev/null |
    awk -v ours="$tmp/" '/^=+$/ { mine = 0 } /^image-path/ { sub(/^image-path *: */, ""); mine = (index($0, ours) == 1) }
      mine && /^\/dev\/disk[0-9]+[ \t]/ { print $1; mine = 0 }' | sort -u
}
# Ejects those. Nothing else is ever ejected.
eject() {
  local device
  [ -n "$tmp" ] || return 0
  for device in $(ours_attached); do
    diskutil eject "$device" >/dev/null 2>&1 || hdiutil detach -force "$device" >/dev/null 2>&1 || true
  done
}
# What is still in old/ could not be put back: it is kept, and the last line names it.
clear_staging() {
  [ -n "$staging" ] || return 0
  if [ -z "$complete" ] && [ -n "$(ls -A "$staging/old" 2>/dev/null)" ]; then
    kept=$staging/old
  else
    rm -rf "${staging:?}"
  fi
  staging=
}
# The last line of a run that made nothing: what is in the folder under the three names is from before.
nothing_made() {
  local name there= v=$version
  if [ -n "$kept" ]; then
    echo "package-mac: nothing was made, and not all could be put back: files from before are in $(short <<<"$kept")." >&2
    return
  fi
  [ -n "$v" ] || v=$(git show HEAD:Cargo.toml 2>/dev/null | version_in) || v=
  if [ -n "$v" ] && [ -n "$out" ]; then
    for name in "Dhvani-$v.dmg" "Dhvani-$v-source.zip" SHA256SUMS.txt; do
      [ ! -e "$out/$name" ] || there="$there${there:+, }$name"
    done
  fi
  if [ -n "$there" ]; then
    echo "package-mac: nothing was made. In $(short <<<"$out"), $there: from an earlier run." >&2
  else
    echo "package-mac: nothing was made." >&2
  fi
}
# Runs however the script ends, also when it is stopped. A second Ctrl-C does not stop the tidying.
finish() {
  set +e
  trap '' INT TERM HUP
  eject
  clear_staging
  [ -z "$tmp" ] || rm -rf "${tmp:?}"
  [ -n "$complete$judge_only" ] || nothing_made
}
trap finish EXIT

while [ $# -gt 0 ]; do
  case $1 in
    --out) out=${2:?--out needs a folder}; shift ;;
    --approved) approved=1 ;;
    --judge) judge_only=1; image=${2:?--judge needs an image}; shift ;;
    -h | --help) sed -n '2,/^set -/p' "$0" | sed '$d; s/^# \{0,1\}//'; complete=1; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
  shift
done
# A folder named on the command line is the caller's, not this repository's.
if [ -n "$out" ]; then
  case $out in /*) ;; *) out=$caller/$out ;; esac
else
  out=target/package
fi
case $image in "" | /*) ;; *) image=$caller/$image ;; esac
# A path through ".." can lead anywhere, also into a folder that somebody else filled.
case "/$out/" in */../*) die "--out may not go through '..'" ;; esac

[ "$(uname -s)" = Darwin ] || blocked "needs a Mac"
need() {
  local tool
  for tool in "$@"; do
    command -v "$tool" >/dev/null 2>&1 || blocked "$tool not found"
  done
}
need codesign hdiutil diskutil ditto

# A value of the environment or else of local.env, never printed.
setting() {
  if [ -n "${!1:-}" ]; then
    printf '%s' "${!1}"
  elif [ -f local.env ]; then
    (set +u; . ./local.env >/dev/null 2>&1; printf '%s' "${!1:-}")
  fi
}
sign_id=$(setting DHVANI_SIGN_ID)
release_id=$(setting DHVANI_RELEASE_SIGN_ID)
profile=$(setting DHVANI_NOTARY_PROFILE)

# What a tool said, without the identities, the profile, a team or a certificate's name.
redact() {
  HIDE="$sign_id
$release_id
$profile" /usr/bin/perl -pe 'BEGIN { @hide = grep { length } split /\n/, $ENV{HIDE} }
    for my $value (@hide) { s/\Q$value\E/<hidden>/g }
    s/(Apple Development|Apple Distribution|Developer ID[^:\n]*|Mac Developer|iPhone Developer):[^"\n]*/$1: <hidden>/g;
    s/(TeamIdentifier=).*/$1<hidden>/' | short
}
# Runs a command and ends it after so many seconds, because a keychain window would leave the script waiting.
limited() { /usr/bin/perl -e 'alarm shift; exec @ARGV or die "cannot start\n"' "$@"; }

if [ -n "$approved$judge_only" ]; then
  need xcrun spctl syspolicy_check openssl
fi
if [ -n "$approved" ]; then
  need jq
  [ -n "$release_id" ] && [ -n "$profile" ] ||
    blocked "--approved needs DHVANI_RELEASE_SIGN_ID and DHVANI_NOTARY_PROFILE in local.env, and they are not there"
fi

tmp=$(mktemp -d "${TMPDIR:-/tmp}/dhvani-package.XXXXXX") || die "no temporary folder"
tmp=$(cd "$tmp" && pwd -P)
# The one place where an image is mounted, always unseen and read-only.
mnt=$tmp/mnt
# attach <image file in this run's folder>: mounts it. A Ctrl-C that ends diskutil early leaves the system to attach the
# image after this run has tidied up, so diskutil does not hear it, and this run acts on it once diskutil is done.
stopped=
attach() {
  local status=0
  trap 'stopped=1' INT TERM HUP
  (trap '' INT TERM HUP; diskutil image attach --readOnly --nobrowse --mountPoint "$mnt" "$1" >/dev/null 2>&1) ||
    status=$?
  trap - INT TERM HUP
  [ -z "$stopped" ] || { echo "package-mac: stopped" >&2; exit 130; }
  return $status
}

# ---- signatures, and what an approved image answers ----------------------------------------------------------

# The kind of certificate is read from the signature itself, not asked of the keychain. What codesign says holds
# the owner's legal name, so it is looked at and never shown.
developer_id() { # <path> <what it is, for the message>
  local said
  said=$(codesign -dvvv "$1" 2>&1) || die "$2 has no signature"
  grep -q '^Authority=Developer ID Application:' <<<"$said" ||
    die "$2 is not signed with a Developer ID Application certificate"
  grep -q '^Timestamp=' <<<"$said" || die "$2's signature has no time stamp from Apple"
}

# What somebody else's Mac will ask of an approved image, asked here. Only facts are printed.
judge() { # <image>
  local said entitlements file app=$tmp/judged/Dhvani.app
  developer_id "$1" "the image"
  hdiutil verify "$1" >/dev/null 2>&1 || die "the image does not verify"
  xcrun stapler validate "$1" >/dev/null 2>&1 || die "the image carries no ticket from Apple"
  said=$(spctl -a -t open --context context:primary-signature -vv "$1" 2>&1) || die "Gatekeeper rejects the image"
  grep -q 'source=Notarized Developer ID' <<<"$said" || die "Gatekeeper does not call the image notarized"
  fact "the image: Developer ID, time stamp, ticket attached, and Gatekeeper says Notarized Developer ID"

  mkdir -p "$mnt" "$tmp/judged"
  # A copy in this run's own folder, which nobody else has open: attaching it mounts it here, and it is ours to eject.
  cp -c "$1" "$tmp/judged/image.dmg" 2>/dev/null || cp "$1" "$tmp/judged/image.dmg" || die "the image cannot be copied"
  attach "$tmp/judged/image.dmg" || die "the image does not mount"
  ditto "$mnt/Dhvani.app" "$app" || die "the app cannot be copied out of the image"
  eject
  xcrun stapler validate "$app" >/dev/null 2>&1 || die "the app carries no ticket from Apple"
  syspolicy_check distribution "$app" >/dev/null 2>&1 || die "syspolicy_check finds the app not fit to be given out"
  developer_id "$app" "the app"
  codesign --verify --strict "$app" >/dev/null 2>&1 || die "the app's signature does not verify"
  fact "the app: Developer ID, time stamp, ticket attached, fit to be given out"

  entitlements=$(codesign -d --entitlements - --xml "$app" 2>/dev/null) || die "the app's entitlements cannot be read"
  [ "$(grep -o '<key>' <<<"$entitlements" | wc -l | tr -d ' ')" = 1 ] &&
    grep -q '<key>com\.apple\.security\.device\.audio-input</key>' <<<"$entitlements" ||
    die "the app asks for other than its one entitlement, the microphone"
  fact "the app's one entitlement is the microphone"

  codesign -d --extract-certificates="$tmp/judged/cert" "$app" >/dev/null 2>&1 || die "the certificates cannot be read"
  [ -e "$tmp/judged/cert0" ] || die "the app's signature carries no certificate"
  for file in "$tmp"/judged/cert*; do
    said=$(openssl x509 -inform DER -in "$file" -noout -email -subject -issuer 2>/dev/null) ||
      die "a certificate cannot be read"
    case $said in *@*) die "a certificate holds an e-mail address" ;; esac
  done
  fact "no e-mail address in the certificates"
}

if [ -n "$judge_only" ]; then
  [ -f "$image" ] || blocked "there is no image to judge"
  # Read here, from the file: nothing is asked of Apple about an image that was never signed for it.
  said=$(codesign -dvvv "$image" 2>&1 || true)
  grep -q '^Authority=Developer ID Application:' <<<"$said" ||
    blocked "the image is not signed with a Developer ID, so there is nothing to ask Apple about it"
  judge "$image"
  exit 0
fi

command -v cargo >/dev/null 2>&1 || . "$HOME/.cargo/env" 2>/dev/null || true
command -v cargo >/dev/null 2>&1 || blocked "cargo not found"
need git shasum jq zip

# Holds for every cargo call below, and for those of bundle-mac.sh.
export CARGO_NET_OFFLINE=true

[ ! -e "$out" ] || [ -d "$out" ] || die "--out is not a folder"

commit=$(git rev-parse --verify -q HEAD) || die "there is no commit to package"
version=$(git show "$commit:Cargo.toml" | version_in)
[ -n "$version" ] || die "Cargo.toml of HEAD names no version"
# The three names, none with a space. Nothing else in the folder is ever written or removed.
names="Dhvani-$version.dmg Dhvani-$version-source.zip SHA256SUMS.txt"
not_a_folder() {
  local name
  for name in $names; do
    [ -L "$out/$name" ] || [ ! -d "$out/$name" ] || die "$name in the folder is a folder, so nothing was made"
  done
}
not_a_folder # said now, not after a long build

# ---- the source, without plans, drawings and notes -----------------------------------------------------------

source=$tmp/Dhvani-$version-source
made=$tmp/made
mkdir -p "$source" "$made"
git archive "$commit" | tar -x -C "$source"
# Plans, drawings and agents' notes are not part of the source. third-party/ is made below.
rm -rf "${source:?}/plan" "${source:?}/design" "${source:?}/.claude" "${source:?}/AGENTS.md" \
  "${source:?}/CLAUDE.md" "${source:?}/.worktreeinclude" "${source:?}/third-party"
# The README's last part is for those who work here and points to what is gone. How to build takes its place.
if [ -f "$source/README.md" ]; then
  rust=$(sed -n 's/^channel *= *"\([^"]*\)".*/\1/p' "$source/rust-toolchain.toml" 2>/dev/null) || rust=
  [ -n "$rust" ] || die "rust-toolchain.toml names no version of Rust, so nothing was made"
  RUST=$rust /usr/bin/perl -0pi -e 's/^## For checks with Claude\n.*?(?=^## |\z)/## Building it\n\nWith Rust $ENV{RUST} (the version `rust-toolchain.toml` names) and Apple\x27s command line tools,\n`scripts\/bundle-mac.sh dhvani` builds `target\/Dhvani.app`. macOS before 15 also needs `jq`, which later versions\nbring. The libraries are in `third-party\/`, for the Mac and for Windows, so none has to be fetched. To build for\nanother system or to change a library, take the four lines for `third-party` out of `.cargo\/config.toml`; cargo then\nfetches them.\n\n`COMMIT.txt` names the commit this source was made from. It is a commit of the project\x27s own repository,\nwhich you cannot look up from here.\n/ms;
    s/\[For checks with Claude\]\(#for-checks-with-claude\)/[Building it](#building-it)/' "$source/README.md"
fi
# The read-me in the image names the same commit.
printf '%s\n' "$commit" >"$source/COMMIT.txt"

# "Name <address> time": the identity git would sign with here, set by its owner or guessed by git.
ident=$(git var GIT_AUTHOR_IDENT 2>/dev/null || true)
git_name=${ident%% <*}
git_address=${ident#*<}
git_address=${git_address%%>*}
[ -n "$ident" ] || git_name="" git_address=""
computer=$(scutil --get ComputerName 2>/dev/null || true; scutil --get LocalHostName 2>/dev/null || true)

# search <root> <folders in it>: what in them may not be passed on, as "kind: file:line". Never the text found.
# Every step is looked at: a search that failed must not pass for one that found nothing.
search() {
  local root=$1
  shift
  (cd "$root" && find "$@" ! -type d -print0) >"$tmp/list" || return 1
  /usr/bin/perl -0pe 's{^\./}{}' "$tmp/list" >"$tmp/names" || return 1
  DHVANI_SIGN_ID=$sign_id DHVANI_RELEASE_SIGN_ID=$release_id SCAN_PACKAGE=1 SCAN_HOME=$HOME SCAN_USER=$(id -un) \
    SCAN_HOSTS=$computer SCAN_GIT_NAME=$git_name SCAN_GIT_EMAIL=$git_address \
    /usr/bin/perl "$source/scripts/checks/private-scan.pl" "$root" <"$tmp/names" || return 1
}
refuse_if() { # <what search found> <what was searched>
  [ -n "$1" ] || return 0
  # From a here-string, not a pipe: head leaves early, and pipefail would end the script before it says why.
  head -n 200 <<<"$1" | sed 's/^/package-mac: /' >&2
  die "$2 holds what may not be passed on, so nothing was made"
}

# The search is tried before it is trusted, every time: it must report what is planted for it, in our files, by
# the kind of a file and in third-party/, where the image is searched as well.
trial=$tmp/trial
mkdir -p "$trial/third-party"
printf 'write to somebody@''made-up-domain.dev\n' >"$trial/trial.md"
: >"$trial/trial.p12"
printf '%s\n' "$HOME/trial" >"$trial/third-party/trial.txt"
printf '\0\0\0made-up-sign-identity\0made-up-release-identity\0' >"$trial/third-party/trial.raw"
said=$(sign_id=made-up-sign-identity release_id=made-up-release-identity search "$trial" .) || said=""
for line in "e-mail address: trial.md:1" "not a kind of file that is passed on: trial.p12" \
  "home folder of this Mac: third-party/trial.txt" "signing identity of this Mac: third-party/trial.raw" \
  "release signing identity of this Mac: third-party/trial.raw"; do
  grep -q -x -F -e "$line" <<<"$said" || die "the search for private things does not work, so nothing was made"
done

found=$(search "$source" .) || die "the search for private things failed"
refuse_if "$found" "the source"

# ---- the libraries, as crates.io published them --------------------------------------------------------------

cargo_home=${CARGO_HOME:-$HOME/.cargo}
# The toolchain's own cargo, never the rustup proxy: with an empty CARGO_HOME it must not fetch anything.
if command -v rustup >/dev/null 2>&1; then
  cargo_bin=$(rustup which cargo) && rustc_bin=$(rustup which rustc) || blocked "rustup knows no cargo"
else
  cargo_bin=$(command -v cargo) && rustc_bin=$(command -v rustc) || blocked "cargo not found"
fi
systems="aarch64-apple-darwin x86_64-pc-windows-msvc"

# cargo_tree <CARGO_HOME> <system>: what cargo links and builds there for dhvani-app, into $tmp/tree. The tree
# names home folders, so it is never shown.
cargo_tree() {
  (cd "$source" && env -u CARGO_TARGET_DIR CARGO_HOME="$1" RUSTC="$rustc_bin" "$cargo_bin" tree --offline --locked \
    -p dhvani-app -e normal,build --prefix none --target "$2") >"$tmp/tree" 2>"$tmp/tree.err"
}
why_cargo_stopped() { grep -m 1 '^error' "$tmp/tree.err" | short >&2 || true; }
# The first library cargo could not get, as "name version", or nothing. Without a pipe into head, which pipefail
# could fail by chance.
first_missing() {
  local all
  all=$(sed -n 's/^error: failed to download `\([^ ]*\) v\([^`]*\)`.*/\1 \2/p' "$tmp/tree.err")
  printf '%s' "${all%%$'\n'*}"
}

: >"$tmp/wanted"
for system in $systems; do
  if ! cargo_tree "$cargo_home" "$system"; then
    why_cargo_stopped
    name=$(first_missing)
    [ -z "$name" ] ||
      blocked "the source of $name is not on this Mac, so the app may not be passed on and nothing was made"
    ! grep -q -e '--offline' "$tmp/tree.err" ||
      blocked "the source of some libraries is not on this Mac, so the app may not be passed on and nothing was made"
    die "cargo cannot list the libraries, so nothing was made"
  fi
  awk '{ sub(/^v/, "", $2); print $1, $2 }' "$tmp/tree" >>"$tmp/wanted"
done
# "name version checksum" of every library that comes from crates.io; our own have no checksum.
/usr/bin/perl -ne 'sub emit { print "$p{name} $p{version} $p{checksum}\n" if $p{checksum}; %p = () }
  if (/^\[\[package\]\]/) { emit() } elsif (/^(name|version|checksum) = "([^"]*)"/) { $p{$1} = $2 }
  END { emit() }' "$source/Cargo.lock" >"$tmp/lock"
sort -u "$tmp/wanted" |
  awk 'NR == FNR { sum[$1 " " $2] = $3; next } ($1 " " $2) in sum { print $1, $2, sum[$1 " " $2] }' \
    "$tmp/lock" - >"$tmp/take"

# take <name> <version> <checksum>: the .crate file out of cargo's cache, if it is the one Cargo.lock names.
take() {
  local file found=
  for file in "$cargo_home"/registry/cache/*/"$1-$2.crate"; do
    [ -f "$file" ] || continue
    found=1
    if [ "$(shasum -a 256 <"$file" | cut -d ' ' -f 1)" = "$3" ]; then
      cp "$file" "$source/third-party/" || die "cannot copy $1 $2"
      return 0
    fi
  done
  [ -z "$found" ] || die "$1 $2 in cargo's cache is not the file that Cargo.lock names, so nothing was made"
  blocked "the source of $1 $2 is not on this Mac, so the app may not be passed on and nothing was made"
}
mkdir -p "$source/third-party"
while read -r name vers sum; do
  take "$name" "$vers" "$sum"
done <"$tmp/take"

# The index line of every library in Cargo.lock, taken from cargo's own cache and held to the lock's checksum.
# With fewer, cargo stops at libraries that no system of ours ever builds.
/usr/bin/perl -e '
  use strict;
  use warnings;
  use File::Basename qw(dirname);
  use File::Glob qw(bsd_glob);
  use File::Path qw(make_path);
  use JSON::PP qw(decode_json);
  my ($home, $out) = @ARGV;
  while (my $wanted = <STDIN>) {
    my ($name, $version, $sum) = split " ", $wanted;
    my $low = lc $name;
    my $at = length($low) <= 2 ? length($low) . "/$low"
      : length($low) == 3 ? "3/" . substr($low, 0, 1) . "/$low"
      : substr($low, 0, 2) . "/" . substr($low, 2, 2) . "/$low";
    my ($line, $other);
    for my $file (bsd_glob("$home/registry/index/*/.cache/$at")) {
      open my $h, "<:raw", $file or next;
      local $/;
      for my $part (split /\0/, <$h> // "") {
        next unless $part =~ /^\{/;
        my $entry = eval { decode_json($part) } or next;
        next unless $entry->{name} eq $name && $entry->{vers} eq $version;
        if (($entry->{cksum} // "") eq $sum) { $line = $part } else { $other = 1 }
      }
      last if defined $line;
    }
    die "$name $version: cargo\x27s index names another checksum than Cargo.lock\n" if !defined $line && $other;
    die "$name $version: cargo\x27s index has no line for it\n" unless defined $line;
    make_path(dirname("$out/$at"));
    open my $o, ">>:raw", "$out/$at" or die "cannot write $at: $!\n";
    print {$o} "$line\n";
    close $o or die "cannot write $at: $!\n";
  }' "$cargo_home" "$source/third-party/index" <"$tmp/lock" 2>"$tmp/index.err" || {
  short <"$tmp/index.err" >&2
  die "the index of the libraries could not be written, so nothing was made"
}

mkdir -p "$source/.cargo"
printf '[source.third-party]\nlocal-registry = "third-party"\n[source.crates-io]\nreplace-with = "third-party"\n' \
  >>"$source/.cargo/config.toml"

# Cargo also wants some libraries it never compiles. Ask with an empty CARGO_HOME, which has nowhere else to look,
# and add what it names until both systems resolve.
empty=$tmp/cargo-home
mkdir -p "$empty"
named=" "
while :; do
  missing=""
  for system in $systems; do
    if ! cargo_tree "$empty" "$system"; then
      missing=$(first_missing)
      [ -n "$missing" ] || {
        why_cargo_stopped
        die "cargo cannot read the source archive on its own, so nothing was made"
      }
      break
    fi
  done
  [ -n "$missing" ] || break
  name=${missing% *} vers=${missing#* }
  case $named in *" $name-$vers "*) die "cargo names $name $vers again after it was added, so nothing was made" ;; esac
  named="$named$name-$vers "
  sum=$(awk -v n="$name" -v v="$vers" '$1 == n && $2 == v { print $3 }' "$tmp/lock")
  [ -n "$sum" ] || die "cargo wants $name $vers, which Cargo.lock does not have, so nothing was made"
  take "$name" "$vers" "$sum"
done

found=$(search "$source" third-party .cargo) || die "the search for private things failed"
refuse_if "$found" "the source"

zip_up() { # <folder> <zip>
  # -X: no extra fields, which carry the user's and the group's numbers. UTC: local times would name the time zone.
  (cd "$(dirname "$1")" && env -u ZIP -u ZIPOPT TZ=UTC zip -q -X -r -y "$2" "$(basename "$1")") >"$tmp/zip.log" 2>&1 ||
    die "could not zip $(basename "$2"), so nothing was made"
}
# Before the build, so that nothing the build makes is in it.
zip_up "$source" "$made/Dhvani-$version-source.zip"

# ---- the app, built from the folder that is passed on --------------------------------------------------------

status=0
build() { # <1 for an approved build, or nothing>
  # The program is built for the oldest macOS that the property list names: without this, Rust takes 11.0.
  local oldest
  oldest=$(plutil -extract LSMinimumSystemVersion raw "$source/assets/mac/Dhvani-Info.plist") ||
    die "the property list names no oldest macOS, so nothing was made"
  # An empty DHVANI_SIGN_ID means ad hoc. The release identity goes by the environment, not by a command line.
  MACOSX_DEPLOYMENT_TARGET=$oldest DHVANI_RELEASE=$1 DHVANI_RELEASE_SIGN_ID=${1:+$release_id} DHVANI_SIGN_ID= \
    env -u CARGO_TARGET_DIR CARGO_HOME="$empty" PATH="$(dirname "$cargo_bin"):$PATH" RUSTC="$rustc_bin" \
    bash "$source/scripts/bundle-mac.sh" dhvani >&2
}
build "$approved" || status=$?
[ "$status" != 77 ] || blocked "the app cannot be built here"
[ "$status" = 0 ] || die "the app did not build, so nothing was made"
app=$source/target/Dhvani.app

if grep -r -q -a DHVANI_E2E_DIR "$app"; then
  die "the program holds the test controls, so nothing was made"
fi
if [ -n "$approved" ]; then
  developer_id "$app" "the app"
else
  # A signature with a name carries the signer's e-mail address to whoever gets the app.
  signature=$(codesign -dvvv "$app" 2>&1) || die "the app has no signature"
  case $signature in *Authority=*) die "the app is signed with a name, so nothing was made" ;; esac
  case $signature in *Signature=adhoc*) ;; *) die "the app is not signed ad hoc, so nothing was made" ;; esac
fi

# ---- Apple's approval, only with --approved ------------------------------------------------------------------

# approve <file to send> <what it is>: Apple's check of it, and its log without one complaint.
approve() {
  local status=0 id state
  xcrun notarytool submit "$1" --keychain-profile "$profile" --wait --timeout 1h --output-format json \
    >"$tmp/submit.json" 2>"$tmp/submit.err" || status=$?
  id=$(jq -r '.id // empty' "$tmp/submit.json" 2>/dev/null || true)
  [ -n "$id" ] ||
    id=$(grep -E -o '[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}' "$tmp/submit.err" | head -n 1 || true)
  state=$(jq -r '.status // empty' "$tmp/submit.json" 2>/dev/null || true)
  if [ "$state" != Accepted ]; then
    case $state in
      Invalid | Rejected) show_log "$id"; die "Apple says $state to $2, so nothing was made (submission $id)" ;;
    esac
    # Without a submission number Apple has not got it, and a slow line is not an hour without an answer.
    if [ -n "$id" ] &&
      { [ "$state" = "In Progress" ] || grep -q -i -e 'timeout' -e 'timed out' "$tmp/submit.json" "$tmp/submit.err"; }; then
      blocked "Apple has not answered within the hour for $2, submission $id. 'xcrun notarytool log" \
        "<submission> --keychain-profile <your profile>' shows the answer later. Nothing was made, and a later run" \
        "begins anew"
    fi
    redact <"$tmp/submit.err" | tail -n 3 >&2
    die "Apple could not be asked about $2, so nothing was made"
  fi
  [ "$status" = 0 ] || die "notarytool failed for $2, so nothing was made (submission $id)"

  xcrun notarytool log "$id" --keychain-profile "$profile" "$tmp/log.json" >/dev/null 2>&1 ||
    die "Apple's log about $2 could not be fetched, so nothing was made (submission $id)"
  [ "$(jq -r '.status // empty' "$tmp/log.json")" = Accepted ] &&
    [ "$(jq '(.issues // []) | length' "$tmp/log.json")" = 0 ] || {
    show_log "$id"
    die "Apple's log about $2 has complaints, so nothing was made (submission $id)"
  }
  fact "Apple approved $2, with no complaint in its log"
}
# What Apple's log complains of. It names files inside the upload and what is wrong with them.
show_log() { # <submission>
  [ -s "$tmp/log.json" ] || xcrun notarytool log "$1" --keychain-profile "$profile" "$tmp/log.json" >/dev/null 2>&1 ||
    return 0
  jq -r '.issues // [] | .[] | "\(.severity): \(.path): \(.message)"' "$tmp/log.json" 2>/dev/null |
    head -n 20 | redact >&2 || true
}
approve_app() {
  syspolicy_check notary-submission "$app" >/dev/null 2>&1 ||
    die "syspolicy_check finds the app not ready to be sent to Apple, so nothing was made"
  ditto -c -k --keepParent "$app" "$tmp/notary.zip" || die "could not zip the app for Apple"
  approve "$tmp/notary.zip" "the app"
  xcrun stapler staple "$app" >/dev/null 2>&1 || die "the ticket could not be attached to the app, so nothing was made"
}
approve_image() {
  rm -f "$tmp/log.json"
  approve "$dmg" "the image"
  xcrun stapler staple "$dmg" >/dev/null 2>&1 || die "the ticket could not be attached to the image, so nothing was made"
}
[ -z "$approved" ] || approve_app

# ---- the image -----------------------------------------------------------------------------------------------

# The read-me that travels inside the image. An approved app needs no Open Anyway.
read_me() {
  local first updating
  if [ -n "$approved" ]; then
    first="3. The first time, macOS asks whether to open an app downloaded from the internet. Press Open."
    updating="2. The permissions you gave stay. (A copy from before Dhvani was approved by Apple is different: give them once
   more on the page above, as the first time.)"
  else
    first="3. The first time, macOS says \"Dhvani\" Not Opened, and that it cannot check the app.
   Press Done, not Move to Trash. Then open System Settings, Privacy & Security, scroll down and press Open Anyway
   (it is there for about an hour), and type your login password. Do this only if you trust whoever sent it to you.
   On macOS 13 and 14, Control-click Dhvani and choose Open instead."
    updating="2. macOS asks for Open Anyway again, and the permission above has to be given again: on that page select Dhvani,
   press the minus button, then add it again with the plus button (on 27.3, with your apps, each on Always). macOS
   may ask for the microphone again too."
  fi
  cat <<EOF
Dhvani $version: hold a key in any app, speak, let go, and your words are typed.

You need a Mac with an Apple chip (M1 or later) and macOS 13 or later, and an internet connection once, to fetch
the speech files (about 110 MB).

INSTALLING
1. Drag Dhvani onto Applications, here in this window.
2. Open Dhvani from your Applications folder, not from here.
$first
4. Follow what Dhvani shows you.

LETTING DHVANI TYPE FOR YOU
Without this, you press Command-V yourself after speaking. In System Settings, Privacy & Security, open:
- macOS 27.3 or later: System & App Protection Override. Select Dhvani, press Choose Apps, add each app you write
  in, and set EVERY ONE to Always, not "Ask First".
- macOS 27.0 to 27.2: Device Control and Data Access. Turn Dhvani on.
- macOS 26 or earlier: Accessibility. Turn Dhvani on.

UPDATING
1. Quit Dhvani first, then drag the new one onto Applications and choose Replace.
$updating
Your settings and your downloaded languages are kept.

THE SOURCE
Dhvani is free software under the GNU General Public License, version 3 or later, and comes with no warranty.
The source of this copy is Dhvani-$version-source.zip, offered beside this image.
If you pass Dhvani on, pass both on.
It was made from commit $commit.

WHEN YOU HAVE READ THIS
Eject this disk image: the eject button beside "Dhvani" in a Finder window.
EOF
}

image_dir=$tmp/image
mkdir -p "$image_dir"
ditto "$app" "$image_dir/Dhvani.app" || die "cannot copy the app into the image"
read_me >"$image_dir/READ ME FIRST.txt"
# Attributes, which may say where a file came from, go one by one and before the link is there: xattr -cr over a
# folder that holds the link follows it and clears /Applications itself.
xattr -cr "$image_dir/Dhvani.app"
xattr -c "$image_dir/READ ME FIRST.txt"
ln -s /Applications "$image_dir/Applications"
# From here on only diskutil, which reads the folder, and rm -rf, which does not follow links, go over it.
dmg=$made/Dhvani-$version.dmg
diskutil image create from --format UDZO --volumeName Dhvani "$image_dir" "$dmg" >"$tmp/image.log" 2>&1 || {
  short <"$tmp/image.log" >&2
  die "the image could not be made"
}
if [ -n "$approved" ]; then
  if ! said=$(limited 120 codesign --sign "$release_id" -i dev.dhvani.app.image --timestamp "$dmg" 2>&1); then
    redact <<<"$said" >&2
    die "the image could not be signed, so nothing was made"
  fi
  developer_id "$dmg" "the image"
fi
[ -z "$approved" ] || approve_image
hdiutil verify "$dmg" >/dev/null 2>&1 || die "the image does not verify, so nothing was made"

# A .dmg is packed, so a search of it finds nothing: unpack it and search that, as a file under third-party/,
# where only this Mac's own names are looked for.
mkdir -p "$tmp/unpacked/third-party"
diskutil image create from --format RAW "$dmg" "$tmp/unpacked/third-party/image.raw" >"$tmp/raw.log" 2>&1 ||
  die "the image cannot be unpacked to be searched, so nothing was made"
# An approved signature holds the owner's legal name, which may be git's user name.
image_git_name=$git_name
[ -z "$approved" ] || image_git_name=""
found=$(git_name=$image_git_name search "$tmp/unpacked" third-party) || die "the search for private things failed"
refuse_if "$found" "the image"

(cd "$made" && shasum -a 256 "Dhvani-$version.dmg" "Dhvani-$version-source.zip" >SHA256SUMS.txt) ||
  die "cannot write the sums"
[ -z "$approved" ] || judge "$dmg"

# ---- into the folder, together or not at all -------------------------------------------------------------------

# Each step a rename within the folder's disk. What was there under the three names waits in old/.
swap_in() {
  local name
  for name in $names; do
    if [ -e "$out/$name" ] || [ -L "$out/$name" ]; then mv "$out/$name" "$staging/old/$name" || return 1; fi
  done
  for name in $names; do
    mv "$staging/new/$name" "$out/$name" || return 1
  done
}
swap_back() {
  local name
  for name in $names; do
    # A new one that is already in place goes back first, then the one from before returns. A move that fails does
    # not keep the other files from returning.
    [ -e "$staging/new/$name" ] || [ ! -e "$out/$name" ] || mv "$out/$name" "$staging/new/$name" || true
    if [ -e "$staging/old/$name" ] || [ -L "$staging/old/$name" ]; then mv "$staging/old/$name" "$out/$name" || true; fi
  done
}
mkdir -p "$out" || die "cannot make the folder, so nothing was made"
not_a_folder
# The new files come into the folder first, under a name of their own: from here to their place is renaming only.
staging=$(mktemp -d "$out/.package-mac.XXXXXX") && mkdir "$staging/new" "$staging/old" ||
  die "cannot write into the folder, so nothing was made"
for name in $names; do
  mv "$made/$name" "$staging/new/$name" || die "cannot move $name into the folder, so nothing was made"
done
# No signal is heard from here until all three are in place, or all are as they were.
trap '' INT TERM HUP
if ! swap_in; then
  swap_back
  die "the three files could not be put into the folder, so nothing was made"
fi
complete=1
clear_staging
trap - INT TERM HUP
echo "package-mac: made in $(short <<<"$out") from commit $commit:"
(cd "$out" && du -k "Dhvani-$version.dmg" "Dhvani-$version-source.zip" SHA256SUMS.txt |
  awk -F '\t' '{ printf "  %s (%s KB)\n", $2, $1 }')
