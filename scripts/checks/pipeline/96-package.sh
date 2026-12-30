#!/bin/bash
# What package-mac.sh makes can be given out. The image verifies, is not signed, and mounts unseen with the app, a
# link to /Applications and the read-me in it and nothing else; the app is signed ad hoc with no name and with the
# hardened runtime, asks for macOS 13 in its property list and in its program, has no test controls, and has the
# licence, the credits and the list of changes. The read-me asks to eject the image only at its end. The source has
# TinyASR, the libraries as they were published with the hashes of Cargo.lock, an index line for every library and no
# plans, drawings or notes, and no link to where the drawings were; cargo resolves both systems from it with an empty
# CARGO_HOME, its README names the Rust it needs, and its zip carries no user or group numbers and no time zone.
# Neither holds a name of this Mac or of its owner, but for the lines in which the owner shows theirs as the maker, the
# sums fit, and both name the same commit. The real project is packaged into a folder of this check's, and what lay in
# target/package/ lies there afterwards. A helper that mounted the image and is stopped leaves nothing mounted.
# package-mac.sh is first run on small made-up projects with the real bundle-mac.sh, so these tests run where the
# real package cannot be made: it must obey --out, refuse private files, a kind of file it does not know, a library
# that is not the published one or not there, a search that does not work, a signature that is not ad hoc and the
# test controls, leave nothing behind, and clear nothing through the link. In the folder for the three files it
# replaces those three names and nothing else, together: somebody's files and an older image survive a good run, a
# failed one and a stopped one, whose last line says that nothing was made; a signal between the moves, or a move
# that fails, leaves the three as they were or all new, and what cannot be moved back is kept and named; and a folder
# named through ".." is refused.
# Prove: an authority in the signature, the test controls, no hardened runtime, macOS 11 in the property list or the
# program, plan/, design/, a link into it, .claude/, agent notes, .git, local.env, the home path (in a file, and in a
# file's attributes), the e-mail, the account's name outside the maker's lines, no licence, no list of changes, no
# TinyASR, a .crate missing or changed, an index line missing, another commit, a README that points to what is gone or names another Rust, a script that cannot be run, a zip with extra
# fields or with local times, a read-me without "Always", "Move to Trash" or the words on the source, or that asks to
# eject too soon, a changed byte in the image, a link that goes elsewhere, a fourth file, a signed image, a wrong sum,
# a script that ignores --out, a helper that does not eject, and package-mac.sh without its clean-up, clearing what
# is in the folder first, taking "..", hearing signals between the moves, not putting back after a failed move,
# removing what it could not put back, giving up after one such move, or without its last line. All must be caught.
# alone: yes
# timeout: 900
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
. "$DHVANI_CHECKS/pipeline/lib/package.sh"
[ "$(uname -s)" = Darwin ] || blocked "needs a Mac"
need_workspace
for tool in git ditto codesign rustup scutil diskutil hdiutil shasum zip vtool plutil; do
  command -v "$tool" >/dev/null 2>&1 || blocked "$tool is missing"
done
need_real_cargo
make_tmp
export CARGO_NET_OFFLINE=true
# Images are ejected first, and quickly: a stopped check has two seconds.
trap 'signal_group TERM; eject_image "$CHECK_TMP/mnt"; eject_image "$CHECK_TMP/helper-mnt"
  eject_under "$CHECK_TMP"; _cleanup' EXIT

# For the real package it is git's idea of who works here, as package-mac.sh takes it; it is never printed.
ident=$(git -C "$DHVANI_ROOT" var GIT_AUTHOR_IDENT 2>/dev/null || true)
real_mail=${ident#*<}
real_mail=${real_mail%%>*}
[ -n "$ident" ] || real_mail=""
# Built in halves, so that this file holds nothing that package-mac.sh or quick/40 would stop at.
planted_home="/Us""ers/someone/cache"
planted_capitals="/US""ERS/Someone/cache"
planted_linux="/ho""me/anybody/cache"

# Stand-ins for the made-up runs: names of nobody's, and a codesign that can be told to say something else about a
# signature.
stubs=$CHECK_TMP/stubs
made_up_names "$stubs"
cat >"$stubs/codesign" <<'EOF'
#!/bin/bash
if [ "${1:-}" = -dvvv ]; then
  case ${STUB_SIGNATURE:-} in
    named) /usr/bin/codesign "$@" || exit; echo "Authority=Somebody" >&2; exit 0 ;;
    not-adhoc) /usr/bin/codesign "$@" 2>&1 | grep -v '^Signature=' >&2; exit 0 ;;
    none) exit 1 ;;
  esac
fi
exec /usr/bin/codesign "$@"
EOF
# An image that takes long to make, so that a run can be stopped before anything reaches the folder.
cat >"$stubs/diskutil" <<'EOF'
#!/bin/bash
case "$*" in "image create from --format UDZO"*)
  if [ -n "${STUB_SLOW_IMAGE:-}" ]; then
    echo waiting >>"$STUB_SLOW_IMAGE"
    sleep 30
  fi
  ;;
esac
exec /usr/sbin/diskutil "$@"
EOF
# A move into or out of the folder for the three files (STUB_OUT) takes its time, or fails on the way in, when told
# to. What moves within this run's own folder in there is left alone.
cat >"$stubs/mv" <<'EOF'
#!/bin/bash
direct=
if [ -n "${STUB_OUT:-}" ]; then
  for a in "$@"; do
    case $a in "$STUB_OUT"/.*) ;; "$STUB_OUT"/*) direct=$a ;; esac
  done
fi
if [ -n "$direct" ]; then
  echo "move ${direct##*/}" >>"$STUB_MOVES"
  [ -z "${STUB_SLOW_MOVE:-}" ] || sleep 1
  case $1 in
    */new/"${STUB_FAIL_MOVE:-none}" | */old/"${STUB_FAIL_RESTORE:-none}") echo "mv: made to fail" >&2; exit 1 ;;
  esac
fi
exec /bin/mv "$@"
EOF
chmod +x "$stubs/codesign" "$stubs/diskutil" "$stubs/mv"

# ---- what is looked for --------------------------------------------------------------------------------------

# account_lines <name> <file or folder>: the lines that hold the account's name, but for those in which the owner
# chose to show theirs: the maker's lines of site/site.toml, and in the README the sentence that begins with it and
# the links to the maker's own pages, each at the start of its line. They are read from this repository's site.toml.
account_lines() {
  { /usr/bin/grep -r -a -i -F -H -e "$1" "$2" || true; } |
    WORD=$1 PLACE=$2 SETTINGS=$DHVANI_ROOT/site/site.toml /usr/bin/perl -ne '
      BEGIN {
        open my $h, "<", $ENV{SETTINGS} or die "site.toml: $!";
        while (<$h>) { $shown{$1} = $2 if /^(maker(?:_[a-z]+)?) = "([^"]+)"$/ }
      }
      my $rest = $_;
      for my $key (keys %shown) {
        my $value = $shown{$key};
        my $start = $key eq "maker" ? "I am $value," : "<a href=\"$value\">";
        $rest = "" if $_ eq "$ENV{PLACE}/site/site.toml:$key = \"$value\"\n";
        $rest =~ s/^\Q$ENV{PLACE}\E\/README\.md:\Q$start\E//;
      }
      $rest =~ s/^\Q$ENV{PLACE}\E//;
      print $rest if $rest =~ /\Q$ENV{WORD}\E/i;'
}

# private_problems <what> <file or folder> <e-mail>: the names of this Mac and its owner. Only the fact is
# printed, never what was found.
private_problems() {
  local value
  ! /usr/bin/grep -r -q -a -F -e "$HOME" "$2" || echo "$1 holds the home folder's path"
  [ -z "$3" ] || ! /usr/bin/grep -r -q -a -i -F -e "$3" "$2" || echo "$1 holds the e-mail address"
  value=$(/usr/bin/id -un)
  [ "${#value}" -lt 5 ] || [ -z "$(account_lines "$value" "$2")" ] || echo "$1 holds the account's name"
  for value in "$(/usr/sbin/scutil --get ComputerName 2>/dev/null || true)" \
    "$(/usr/sbin/scutil --get LocalHostName 2>/dev/null || true)"; do
    case $value in "" | Mac | iMac | "MacBook Air" | "MacBook Pro" | "Mac mini" | MacBook-Air | MacBook-Pro) continue ;; esac
    [ "${#value}" -lt 4 ] || ! /usr/bin/grep -r -q -a -i -F -e "$value" "$2" || echo "$1 holds this computer's name"
  done
  for value in "${DHVANI_SIGN_ID:-}" "${DHVANI_RELEASE_SIGN_ID:-}"; do
    [ "${#value}" -lt 8 ] || ! /usr/bin/grep -r -q -a -i -F -e "$value" "$2" || echo "$1 holds a signing identity"
  done
}

# files_problems <out folder>: the three files and their sums.
files_problems() {
  local dmg src names
  dmg=$(echo "$1"/Dhvani-*.dmg)
  src=$(echo "$1"/Dhvani-*-source.zip)
  [ -f "$dmg" ] && [ -f "$src" ] && [ -f "$1/SHA256SUMS.txt" ] || {
    echo "there are not the three files"
    return 0
  }
  names=$(cd "$1" && ls -A | LC_ALL=C sort)
  [ "$names" = "$(printf '%s\n' "${dmg##*/}" "${src##*/}" SHA256SUMS.txt | LC_ALL=C sort)" ] ||
    echo "the folder holds other than the three files"
  # One line for each file, as shasum -a 256 writes it: the sum, two spaces, the bare name. N12 reads it.
  names=$(sed -n 's/^[0-9a-f]\{64\}  \([^/]*\)$/\1/p' "$1/SHA256SUMS.txt" | LC_ALL=C sort)
  [ "$(wc -l <"$1/SHA256SUMS.txt" | tr -d ' ')" = 2 ] &&
    [ "$names" = "$(printf '%s\n' "${dmg##*/}" "${src##*/}" | LC_ALL=C sort)" ] ||
    echo "SHA256SUMS.txt does not hold one line for each file"
  (cd "$1" && shasum -a 256 -c SHA256SUMS.txt >/dev/null 2>&1) || echo "a sum does not fit its file"
}

# Can cargo resolve both systems with nothing but the folder? An empty CARGO_HOME has nowhere else to look.
resolves() { # <source folder>
  local empty=$CHECK_TMP/empty-cargo-home system
  rm -rf "$empty" && mkdir -p "$empty"
  for system in aarch64-apple-darwin x86_64-pc-windows-msvc; do
    (cd "$1" && env -u CARGO_TARGET_DIR CARGO_HOME="$empty" RUSTC="$rustc_bin" "$cargo_bin" tree --offline --locked \
      -p dhvani-app -e normal,build --prefix none --target "$system") >/dev/null 2>&1 || return 1
  done
}

# Every library is the published one, by the hashes of Cargo.lock, and every library of the lock has its line in
# the index. The lock is read here, not by what made the folder.
crate_problems() { # <source folder>
  local lock=$CHECK_TMP/lock file base sum name version at
  perl -ne 'if (/^\[\[package\]\]/) { print "$n $v $c\n" if $c; ($n, $v, $c) = () }
    elsif (/^name = "(.*)"/) { $n = $1 } elsif (/^version = "(.*)"/) { $v = $1 }
    elsif (/^checksum = "(.*)"/) { $c = $1 } END { print "$n $v $c\n" if $c }' "$1/Cargo.lock" >"$lock"
  for file in "$1"/third-party/*.crate; do
    [ -f "$file" ] || { echo "the source has no library"; return 0; }
    base=${file##*/}
    base=${base%.crate}
    sum=$(shasum -a 256 <"$file" | cut -d ' ' -f 1)
    awk -v want="$base" -v sum="$sum" '$1 "-" $2 == want && $3 == sum { ok = 1 } END { exit !ok }' "$lock" ||
      echo "a library is not the published one: $base"
  done
  while read -r name version sum; do
    case ${#name} in
      1 | 2) at=${#name}/$name ;;
      3) at=3/${name:0:1}/$name ;;
      *) at=${name:0:2}/${name:2:2}/$name ;;
    esac
    at=$(printf '%s' "$at" | tr '[:upper:]' '[:lower:]')
    grep -q -F -e "\"cksum\":\"$sum\"" "$1/third-party/index/$at" 2>/dev/null ||
      echo "the index has no line for $name $version"
  done <"$lock"
}

# design/ is not part of the source, so no page in it may link there.
links_to_design() { # <unpacked source>
  (cd "$1" && find . -name '*.md' ! -path './third-party/*' -print0 | xargs -0 perl -ne '
    while (/(?:\]\(|(?:src|href)="|^\s*\[[^\]]+\]:\s*)<?([^)"#>\s]+)/g) {
      my $to = $1;
      print "a page in the source links to design/: $ARGV\n"
        if $to !~ /^(?:https?|mailto):/ && $to =~ m{(^|/)design(/|$)};
    }')
}

# source_problems <folder that holds the unpacked source> <e-mail> <commit>
source_problems() {
  local src file rust words
  src=$(echo "$1"/Dhvani-*-source)
  [ -d "$src" ] || { echo "there is no source folder"; return 0; }
  [ -f "$src/vendor/tinyasr/src/lib.rs" ] || echo "the source lacks TinyASR"
  [ -n "$(ls -A "$src/third-party" 2>/dev/null)" ] || echo "the source has no third-party/"
  [ -f "$src/Cargo.lock" ] || echo "the source lacks Cargo.lock"
  for file in plan design .claude AGENTS.md CLAUDE.md .worktreeinclude; do
    [ ! -e "$src/$file" ] || echo "the source holds $file"
  done
  for file in $(links "$src/README.md"); do
    [ -e "$src/$file" ] || echo "the source's README points to a file that is not there: $file"
  done
  ! grep -q -e 'AGENTS\.md' -e 'CLAUDE\.md' "$src/README.md" || echo "the source's README names agents' notes"
  links_to_design "$src"
  [ -z "$(find "$1" -name .git -print -quit)" ] || echo "the source holds a .git"
  [ -z "$(find "$1" -name local.env -print -quit)" ] || echo "the source holds local.env"
  [ "$(cat "$src/COMMIT.txt" 2>/dev/null)" = "$3" ] || echo "COMMIT.txt does not name the commit"
  [ -x "$src/scripts/bundle-mac.sh" ] || echo "the source's scripts cannot be run as they are"
  rust=$(sed -n 's/^channel *= *"\([^"]*\)".*/\1/p' "$src/rust-toolchain.toml" 2>/dev/null || true)
  for words in "With Rust $rust (" 'macOS before 15 also needs `jq`' '`COMMIT.txt` names the commit' \
    'which you cannot look up'; do
    grep -q -F -e "$words" "$src/README.md" || echo "the source's README does not say '$words'"
  done
  crate_problems "$src"
  resolves "$src" || echo "the source cannot be built: cargo does not find every library"
  private_problems "the source" "$src" "$2"
}

# zip_problems <zip> <the commit's time>: no extra fields (they carry user and group numbers, and times) and no
# comments, and the times in it are UTC. LICENSE is as git archive wrote it, so its time is the commit's.
zip_problems() {
  perl -MTime::Local=timegm -e '
    use strict;
    use warnings;
    my ($path, $when) = @ARGV;
    open my $h, "<:raw", $path or die "cannot read the zip\n";
    local $/;
    my $zip = <$h>;
    my $end = rindex($zip, "PK\x05\x06");
    die "no end of the zip\n" if $end < 0;
    my ($count, $at, $comment) = unpack("x10 v x4 V v", substr($zip, $end, 22));
    print "the source zip has a comment\n" if $comment;
    my ($extra, $noted, $licence) = (0, 0);
    for (1 .. $count) {
      my ($time, $date, $name, $more, $note, $local) = unpack("x12 v v x12 v v v x8 V", substr($zip, $at, 46));
      $extra++ if $more || unpack("v", substr($zip, $local + 28, 2));
      $noted++ if $note;
      $licence = [$time, $date] if substr($zip, $at + 46, $name) =~ m{^[^/]+/LICENSE$};
      $at += 46 + $name + $more + $note;
    }
    print "the source zip carries extra fields, with user and group numbers ($extra files)\n" if $extra;
    print "the source zip has comments on files\n" if $noted;
    if (!$licence) { print "the source zip has no LICENSE\n"; exit }
    my ($t, $d) = @$licence;
    my $stamp = timegm(($t & 31) * 2, ($t >> 5) & 63, $t >> 11, $d & 31, (($d >> 5) & 15) - 1, ($d >> 9) + 1980);
    print "the times in the source zip are not UTC\n" if abs($stamp - $when) > 2;
  ' "$1" "$2"
}

# image_problems <image> <unpacked source> <e-mail>. FAKE_SIGNATURE stands for what codesign says of the app.
image_problems() {
  local m=$CHECK_TMP/mnt app signature words readme commit version raw=$CHECK_TMP/image.raw file
  hdiutil verify "$1" >/dev/null 2>&1 || echo "the image does not verify"
  # A downloaded image signed with a home-made certificate is refused, so ours has no signature at all.
  case $(codesign -dv "$1" 2>&1) in *"not signed at all"*) ;; *) echo "the image is signed" ;; esac
  eject_image "$m"
  mount_image "$1" "$m" || { echo "the image does not mount"; return 0; }
  [ "$(cd "$m" && ls -A | LC_ALL=C sort)" = "$(printf 'Applications\nDhvani.app\nREAD ME FIRST.txt')" ] ||
    echo "the image holds other than the app, the link and the read-me"
  [ "$(readlink "$m/Applications")" = /Applications ] || echo "the link does not go to /Applications"

  app=$m/Dhvani.app
  readme="$m/READ ME FIRST.txt"
  codesign --verify --strict "$app" >/dev/null 2>&1 || echo "the app's signature does not verify"
  signature=${FAKE_SIGNATURE:-$(codesign -dvvv "$app" 2>&1 || true)}
  case $signature in *Signature=adhoc*) ;; *) echo "the app is not signed ad hoc" ;; esac
  case $signature in *Authority=*) echo "the signature names an authority" ;; esac
  grep -q 'flags=0x[0-9a-f]*([^)]*runtime' <<<"$(codesign -dv "$app" 2>&1)" || echo "the app has no hardened runtime"
  [ "$(plutil -extract LSMinimumSystemVersion raw "$app/Contents/Info.plist" 2>/dev/null)" = 13.0 ] ||
    echo "the property list does not ask for macOS 13.0"
  [ "$(vtool -show-build "$app"/Contents/MacOS/* 2>/dev/null | awk '$1 == "minos" { print $2 }' | sort -u)" = 13.0 ] ||
    echo "the program is not built for macOS 13.0"
  ! /usr/bin/grep -r -q -a DHVANI_E2E_DIR "$app" 2>/dev/null || echo "the app holds DHVANI_E2E_DIR"
  src=$(echo "$2"/Dhvani-*-source)
  for file in LICENSE THIRD-PARTY.md CHANGELOG.md; do
    cmp -s "$app/Contents/Resources/$file" "$src/$file" || echo "the app lacks $file, or it is not the source's"
  done
  version=${src##*/Dhvani-}
  version=${version%-source}
  # Each app must be Always, and the page has a name of its own on each system.
  for words in Always "Ask First" "Choose Apps" "System & App Protection Override" "Device Control and Data Access" \
    Accessibility "Move to Trash" "Open Anyway" "Eject" "macOS 13 or later" \
    "2. Open Dhvani from your Applications folder, not from here." \
    "The source of this copy is Dhvani-$version-source.zip, offered beside this image." \
    "If you pass Dhvani on, pass both on."; do
    grep -q -F -e "$words" "$readme" 2>/dev/null || echo "READ ME FIRST.txt does not say '$words'"
  done
  # Ejecting closes the window with the read-me in it.
  awk '$0 == "THE SOURCE" { source = NR } /[Ee]ject/ && !first { first = NR }
    END { exit !(source && first > source) }' "$readme" 2>/dev/null || echo "the read-me asks to eject before its end"
  commit=$(cat "$src/COMMIT.txt" 2>/dev/null || true)
  grep -q -F -e "from commit $commit." "$readme" 2>/dev/null || echo "the read-me does not name the source's commit"
  eject_image "$m"

  # A .dmg is packed and a search of it finds nothing: unpack it and search that.
  rm -f "$raw"
  if diskutil image create from --format RAW "$1" "$raw" >/dev/null 2>&1; then
    private_problems "the image" "$raw" "$3"
  else
    echo "the image cannot be unpacked"
  fi
}

# unpack <out folder> <into>: the source, for a closer look.
unpack() {
  local src
  src=$(echo "$1"/Dhvani-*-source.zip)
  [ -f "$src" ] || fail "package-mac.sh did not make the source zip"
  rm -rf "$2" && mkdir -p "$2"
  ditto -x -k "$src" "$2" || fail "the source zip does not unpack"
}

# all_problems <out folder> <unpacked source> <e-mail> <commit> <the commit's time>
all_problems() {
  files_problems "$1"
  zip_problems "$(echo "$1"/Dhvani-*-source.zip)" "$5"
  source_problems "$2" "$3" "$4"
  image_problems "$(echo "$1"/Dhvani-*.dmg)" "$2" "$3"
}

# helper_problems <trap command>: a script that mounts the image, sets that trap and is then stopped with TERM
# must leave nothing mounted, and quickly: a check is killed for good two seconds after TERM.
helper_problems() { # <image> <trap>
  local script=$CHECK_TMP/helper.sh pid waited=0 before after
  cat >"$script" <<EOF
. "$DHVANI_CHECKS/pipeline/lib/package.sh"
trap $2 EXIT
mount_image "\$1" "\$2" || exit 2
: >"\$3"
while :; do sleep 0.1; done
EOF
  rm -f "$CHECK_TMP/ready"
  eject_image "$CHECK_TMP/helper-mnt"
  /bin/bash "$script" "$1" "$CHECK_TMP/helper-mnt" "$CHECK_TMP/ready" >/dev/null 2>&1 &
  pid=$!
  while [ ! -e "$CHECK_TMP/ready" ] && [ "$waited" -lt 200 ]; do
    sleep 0.1
    waited=$((waited + 1))
  done
  image_mounted "$CHECK_TMP/helper-mnt" || die "the helper could not mount the image"
  before=$(perl -MTime::HiRes=time -e 'printf "%.2f", time')
  kill -TERM "$pid"
  wait "$pid" 2>/dev/null || true
  after=$(perl -MTime::HiRes=time -e 'printf "%.2f", time')
  ! image_mounted "$CHECK_TMP/helper-mnt" || echo "a stopped helper leaves the image mounted"
  awk -v a="$after" -v b="$before" 'BEGIN { exit !(a - b < 1.8) }' || echo "a stopped helper takes too long to eject"
  eject_image "$CHECK_TMP/helper-mnt"
}

# What lies in target/package/, by name, size and time.
default_folder() {
  find "$DHVANI_ROOT/target/package" -exec /usr/bin/stat -f '%N %z %m' {} + 2>/dev/null | LC_ALL=C sort || true
}

tried=0
missed=""
miss() { missed="${missed:+$missed, }$1"; }

# refused <name> <project> <words> [VAR=value...]: package-mac.sh must stop, say the words and leave nothing.
# Stops with 1, or with $expected when that is set.
refused() {
  local name=$1 dir=$2 words=$3
  shift 3
  tried=$((tried + 1))
  package "$dir" "$CHECK_TMP/refused-out" "$CHECK_TMP/refused.log" PATH="$stubs:$PATH" "$@"
  if [ "$PACKAGED" != "${expected:-1}" ] || [ -n "$LEFT" ] || [ -n "$(left_in "$CHECK_TMP/refused-out")" ] ||
    ! grep -q -F -e "$words" "$CHECK_TMP/refused.log"; then
    miss "$name"
  fi
}

# ---- a made-up project that is as it should be ---------------------------------------------------------------

# Somebody's files in the folder for ours: one of theirs, an older version's image and source, and a read-me.
theirs="theirs.txt Dhvani-0.0.0.dmg Dhvani-0.0.0-source.zip READ-ME-FIRST"
put_theirs() {
  local name
  mkdir -p "$1"
  for name in $theirs; do echo "theirs: $name" >"$1/$name"; done
  echo "theirs: read-me" >"$1/READ ME FIRST.txt"
}
theirs_kept() {
  local name
  for name in $theirs; do [ "$(cat "$1/$name" 2>/dev/null)" = "theirs: $name" ] || return 1; done
  [ "$(cat "$1/READ ME FIRST.txt" 2>/dev/null)" = "theirs: read-me" ]
}
# The three names, from an earlier run of the made-up project.
earlier="Dhvani-0.0.1.dmg Dhvani-0.0.1-source.zip SHA256SUMS.txt"
put_earlier() {
  local name
  mkdir -p "$1"
  for name in $earlier; do echo "earlier: $name" >"$1/$name"; done
}
earlier_kept() {
  local name
  for name in $earlier; do [ "$(cat "$1/$name" 2>/dev/null)" = "earlier: $name" ] || return 1; done
}
no_staging() { [ -z "$(find "$1" -maxdepth 1 -name '.package-mac.*')" ]; }

make_project "$CHECK_TMP/made" ""
made_commit=$(git -C "$CHECK_TMP/made" rev-parse HEAD)
made_when=$(git -C "$CHECK_TMP/made" log -1 --format=%ct)
# The folder asked for holds somebody's files and an earlier run's: theirs stay, the three names are replaced. And
# what lies in the project's own target/package/ is not touched. A time zone that is not UTC, so that a zip with
# local times is caught on any Mac.
made_out=$CHECK_TMP/made-out
mkdir -p "$CHECK_TMP/made/target/package"
put_theirs "$made_out"
put_earlier "$made_out"
echo "kept" >"$CHECK_TMP/made/target/package/keep"
package "$CHECK_TMP/made" "$made_out" "$CHECK_TMP/made.log" PATH="$stubs:$PATH" TZ=Asia/Kathmandu
[ "$PACKAGED" != 77 ] || blocked "package-mac.sh cannot package even the made-up project: $(said "$CHECK_TMP/made.log")"
[ "$PACKAGED" = 0 ] || fail "package-mac.sh failed on the made-up project: $(said "$CHECK_TMP/made.log")"
[ -z "$LEFT" ] || fail "package-mac.sh left $LEFT"
theirs_kept "$made_out" || fail "a good run removed or changed somebody's file in the folder"
no_staging "$made_out" || fail "package-mac.sh left its folder for moving in the folder"
for name in $theirs; do rm "${made_out:?}/${name:?}"; done
rm "${made_out:?}/READ ME FIRST.txt"
[ "$(cat "$CHECK_TMP/made/target/package/keep" 2>/dev/null)" = kept ] &&
  [ "$(ls -A "$CHECK_TMP/made/target/package")" = keep ] || fail "package-mac.sh did not obey --out"
unpack "$made_out" "$CHECK_TMP/made-source"
found=$(all_problems "$made_out" "$CHECK_TMP/made-source" "$made_up_mail" "$made_commit" "$made_when")
[ -z "$found" ] || fail "the made-up package is wrong: $found"
found=$(helper_problems "$(echo "$made_out"/Dhvani-*.dmg)" "'eject_image \"\$2\"'")
[ -z "$found" ] || fail "$found"

# The link goes to /Applications, which holds the owner's apps: nothing may be cleared, written or removed through
# it. A copy of the script links to a folder of the check's instead, and that folder must be as it was.
pretend=$CHECK_TMP/pretend-applications
mkdir -p "$pretend/Theirs.app"
: >"$pretend/Theirs.app/file"
xattr -w com.example.mark kept "$pretend"
linked_to() { # <project> [sed expression]: package-mac.sh links to the pretend folder
  copy_project "$CHECK_TMP/made" "$1"
  sed -i '' -e "s|ln -s /Applications |ln -s \"$pretend\" |" ${2:+-e "$2"} "$1/scripts/package-mac.sh"
  ! cmp -s "$1/scripts/package-mac.sh" "$CHECK_TMP/made/scripts/package-mac.sh" || die "could not change the link"
  commit "$1"
  package "$1" "$CHECK_TMP/link-out" "$CHECK_TMP/link.log" PATH="$stubs:$PATH"
}
untouched() {
  [ "$(xattr -p com.example.mark "$pretend" 2>/dev/null)" = kept ] && [ -f "$pretend/Theirs.app/file" ]
}
linked_to "$CHECK_TMP/linked"
[ "$PACKAGED" = 0 ] || fail "package-mac.sh failed with a link to another folder: $(said "$CHECK_TMP/link.log")"
untouched || fail "package-mac.sh touched the folder behind the link"

# ---- what package-mac.sh must refuse -------------------------------------------------------------------------

refused "a signature with a name" "$CHECK_TMP/made" "signed with a name" STUB_SIGNATURE=named
refused "a signature that is not ad hoc" "$CHECK_TMP/made" "not signed ad hoc" STUB_SIGNATURE=not-adhoc
refused "no signature" "$CHECK_TMP/made" "has no signature" STUB_SIGNATURE=none
# A name of this Mac in the libraries' index, and one that only the finished image holds.
refused "this computer's name in third-party/" "$CHECK_TMP/made" \
  "name of this computer: third-party/index/ad/le/adler2" STUB_COMPUTER=rustc-std-workspace-core
refused "this computer's name in the image" "$CHECK_TMP/made" "name of this computer: third-party/image.raw" \
  STUB_COMPUTER=newfs_apfs

# A cargo cache that holds only what the made-up project needs, then spoiled: the .crate is another file, is not
# there at all, or the index has no line for it.
mini_cargo_home() { # <folder>
  local home=${CARGO_HOME:-$HOME/.cargo} at=registry index file
  rm -rf "$1"
  for index in "$home"/registry/index/*; do
    [ -f "$index/.cache/ad/le/adler2" ] || continue
    index=${index##*/}
    mkdir -p "$1/$at/index/$index/.cache/ad/le" "$1/$at/cache/$index" "$1/$at/src/$index"
    cp "$home/$at/index/$index/config.json" "$1/$at/index/$index/"
    cp "$home/$at/index/$index/.cache/ad/le/adler2" "$1/$at/index/$index/.cache/ad/le/"
    cp "$home/$at/cache/$index/adler2-2.0.1.crate" "$1/$at/cache/$index/"
    cp -R "$home/$at/src/$index/adler2-2.0.1" "$1/$at/src/$index/"
    return 0
  done
  die "adler2 is not in cargo's cache"
}
mini_cargo_home "$CHECK_TMP/changed-home"
file=$(echo "$CHECK_TMP"/changed-home/registry/cache/*/adler2-2.0.1.crate)
change_one_byte "$file"
refused "a library that is not the published one" "$CHECK_TMP/made" "is not the file that Cargo.lock names" \
  CARGO_HOME="$CHECK_TMP/changed-home"
mini_cargo_home "$CHECK_TMP/empty-home"
rm -f "$CHECK_TMP"/empty-home/registry/cache/*/adler2-2.0.1.crate
expected=77
refused "a library that is not on this Mac" "$CHECK_TMP/made" "blocked: the source of adler2 2.0.1 is not on this Mac" \
  CARGO_HOME="$CHECK_TMP/empty-home"
unset expected
mini_cargo_home "$CHECK_TMP/unindexed-home"
for file in "$CHECK_TMP"/unindexed-home/registry/index/*/.cache/ad/le/adler2; do
  perl -0777 -pi -e 's/2\.0\.1\0\{[^\0]*\0//' "$file"
  ! grep -q -a -F -e '"vers":"2.0.1"' "$file" || die "the index line was not taken out"
done
expected=77
refused "a library with no line in the index" "$CHECK_TMP/made" "nothing was made" \
  CARGO_HOME="$CHECK_TMP/unindexed-home"
unset expected
mini_cargo_home "$CHECK_TMP/other-home"
for file in "$CHECK_TMP"/other-home/registry/index/*/.cache/ad/le/adler2; do
  perl -pi -e 's/320119579fcad9c2/0000000000000000/' "$file"
done
refused "an index line with another checksum" "$CHECK_TMP/made" "nothing was made" \
  CARGO_HOME="$CHECK_TMP/other-home"

# The test controls in the program.
make_project "$CHECK_TMP/e2e" 'println!("DHVANI_E2E_DIR");'
refused "a program with the test controls" "$CHECK_TMP/e2e" "holds the test controls"

# ---- the folder for the three files --------------------------------------------------------------------------
# Each of these takes a project and says by its end whether package-mac.sh there does what it must.

# The last line of a run that made nothing names what is there from before.
last_line() {
  echo "package-mac: nothing was made. In $1, Dhvani-0.0.1.dmg, Dhvani-0.0.1-source.zip, SHA256SUMS.txt:" \
    "from an earlier run." | sed "s|${HOME}|~|g"
}

a_failed_run() { # <project>
  local out=$CHECK_TMP/case-failed
  rm -rf "${out:?}" && put_theirs "$out" && put_earlier "$out"
  package "$1" "$out" "$CHECK_TMP/case.log" PATH="$stubs:$PATH" STUB_SIGNATURE=named
  [ "$PACKAGED" = 1 ] && [ -z "$LEFT" ] && theirs_kept "$out" && earlier_kept "$out" && no_staging "$out" &&
    [ "$(tail -n 1 "$CHECK_TMP/case.log")" = "$(last_line "$out")" ]
}
a_stopped_run() { # <project> <signal>: stopped while the image is made, before anything reaches the folder
  local out=$CHECK_TMP/case-stopped
  rm -rf "${out:?}" && rm -f "${CHECK_TMP:?}/waiting" && put_theirs "$out" && put_earlier "$out"
  start_package "$1" "$out" "$CHECK_TMP/case.log" PATH="$stubs:$PATH" STUB_SLOW_IMAGE="$CHECK_TMP/waiting"
  wait_for "$CHECK_TMP/waiting" || die "package-mac.sh did not come to making the image: $(said "$CHECK_TMP/case.log")"
  signal_group "$2"
  ended_package
  [ "$PACKAGED" != 0 ] && [ -z "$LEFT" ] && theirs_kept "$out" && earlier_kept "$out" && no_staging "$out" &&
    [ "$(tail -n 1 "$CHECK_TMP/case.log")" = "$(last_line "$out")" ]
}
# The three are all as they were, or all new with sums that fit.
together() { earlier_kept "$1" || (cd "$1" && shasum -a 256 -c SHA256SUMS.txt >/dev/null 2>&1); }
# Six renames: three out of the way, three in. The signal comes while the one named by its number runs.
a_signal_between_the_moves() { # <project> <signal> <number of the move>
  local out=$CHECK_TMP/case-moves
  rm -rf "${out:?}" && rm -f "${CHECK_TMP:?}/moves" && put_theirs "$out" && put_earlier "$out"
  start_package "$1" "$out" "$CHECK_TMP/case.log" PATH="$stubs:$PATH" STUB_OUT="$out" \
    STUB_MOVES="$CHECK_TMP/moves" STUB_SLOW_MOVE=1
  wait_for "$CHECK_TMP/moves" "$3" || die "package-mac.sh did not come to move $3: $(said "$CHECK_TMP/case.log")"
  signal_group "$2"
  ended_package
  together "$out" && theirs_kept "$out" && [ -z "$LEFT" ]
}
a_move_that_fails() { # <project>
  local out=$CHECK_TMP/case-move-fails
  rm -rf "${out:?}" && rm -f "${CHECK_TMP:?}/moves" && put_theirs "$out" && put_earlier "$out"
  package "$1" "$out" "$CHECK_TMP/case.log" PATH="$stubs:$PATH" STUB_OUT="$out" STUB_MOVES="$CHECK_TMP/moves" \
    STUB_FAIL_MOVE=SHA256SUMS.txt
  [ "$PACKAGED" = 1 ] && [ -z "$LEFT" ] && theirs_kept "$out" && earlier_kept "$out" && no_staging "$out" &&
    grep -q -F -e "could not be put into the folder" "$CHECK_TMP/case.log" &&
    [ "$(tail -n 1 "$CHECK_TMP/case.log")" = "$(last_line "$out")" ]
}
# The sums cannot be moved in, and the old image cannot be moved back: it stays where it is, which the last line says,
# and the other two return.
a_move_that_cannot_be_undone() { # <project>
  local out=$CHECK_TMP/case-stuck old name=Dhvani-0.0.1.dmg
  rm -rf "${out:?}" && rm -f "${CHECK_TMP:?}/moves" && put_theirs "$out" && put_earlier "$out"
  package "$1" "$out" "$CHECK_TMP/case.log" PATH="$stubs:$PATH" STUB_OUT="$out" STUB_MOVES="$CHECK_TMP/moves" \
    STUB_FAIL_MOVE=SHA256SUMS.txt STUB_FAIL_RESTORE="$name"
  old=$(echo "$out"/.package-mac.*/old)
  [ "$PACKAGED" = 1 ] && [ -z "$LEFT" ] && theirs_kept "$out" &&
    [ "$(cat "$old/$name" 2>/dev/null)" = "earlier: $name" ] &&
    [ "$(cat "$out/SHA256SUMS.txt" 2>/dev/null)" = "earlier: SHA256SUMS.txt" ] &&
    [ "$(cat "$out/Dhvani-0.0.1-source.zip" 2>/dev/null)" = "earlier: Dhvani-0.0.1-source.zip" ] &&
    [ "$(tail -n 1 "$CHECK_TMP/case.log")" = "$(sed "s|${HOME}|~|g" <<<"package-mac: nothing was made, and not all\
 could be put back: files from before are in $old.")" ]
}
a_folder_through_dots() { # <project>
  local dir=$CHECK_TMP/case-dots
  rm -rf "${dir:?}" && put_theirs "$dir" && put_earlier "$dir"
  package "$1" "$dir/new/.." "$CHECK_TMP/case.log" PATH="$stubs:$PATH"
  [ "$PACKAGED" = 1 ] && [ -z "$LEFT" ] && theirs_kept "$dir" && earlier_kept "$dir" && [ ! -e "$dir/new" ] &&
    grep -q -F -e "may not go through '..'" "$CHECK_TMP/case.log"
}
# holds_to <name> <case...>
holds_to() {
  local name=$1
  shift
  tried=$((tried + 1))
  "$@" || miss "$name"
}
made=$CHECK_TMP/made
holds_to "a failed run keeps what is in the folder and says so" a_failed_run "$made"
holds_to "a run stopped with TERM keeps what is in the folder" a_stopped_run "$made" TERM
holds_to "a run stopped with Ctrl-C keeps what is in the folder" a_stopped_run "$made" INT
holds_to "TERM while the old files are moved leaves the three together" a_signal_between_the_moves "$made" TERM 2
holds_to "Ctrl-C while the new files are moved leaves the three together" a_signal_between_the_moves "$made" INT 5
holds_to "a move that fails leaves the three as they were" a_move_that_fails "$made"
holds_to "a file that cannot be moved back is kept and named" a_move_that_cannot_be_undone "$made"
holds_to "a folder named through '..' is refused" a_folder_through_dots "$made"

# Private files that somebody committed. Every one is named, and what was found is not repeated.
private=$CHECK_TMP/private
make_project "$private" ""
printf 'KEY=value\n' >"$private/local.env"
printf 'RIFF\0\0\0\0WAVEfmt ' >"$private/clip.wav"
printf 'RIFF\0\0\0\0WAVEfmt ' >"$private/renamed.dat"
printf 'weights' >"$private/pack.tzf"
printf 'kept in %s\n' "$planted_home" >"$private/note-home.md"
printf 'write to %s\n' "$planted_mail" >"$private/note-mail.md"
printf 'logged in as madeupuser\n' >"$private/note-user.md"
printf 'copied from Made-Up-Computer\n' >"$private/note-computer.md"
printf 'by Made Up Person\n' >"$private/note-name.md"
printf 'ask %s\n' "$made_up_mail" >"$private/note-address.md"
printf 'signed by made-up-identity-of-local-env\n' >"$private/note-identity.md"
printf 'released by made-up-release-of-local-env\n' >"$private/note-release.md"
printf '// %s\n' "$planted_mail" >>"$private/vendor/tinyasr/src/lib.rs"
ln -s "$planted_home" "$private/shortcut"
# Capitals, a Linux home, and the names of files.
mkdir -p "$private/sub"
printf 'KEY=value\n' >"$private/sub/Local.Env"
printf 'kept in %s\n' "$planted_capitals" >"$private/note-capitals.md"
printf 'kept in %s\n' "$planted_linux" >"$private/note-linux.md"
for file in about-madeupuser.md Made-Up-Computer.md "by Made Up Person.md" "$made_up_mail.md"; do
  printf 'nothing to see\n' >"$private/$file"
done
# Kinds of files the repository does not hold, and texts that are not plain.
for file in .env local.env.bak key.p12 stuff.zip stuff.tar.gz; do
  printf 'something\n' >"$private/$file"
done
printf 'a\0b\n' >"$private/nul.md"
printf '\377\376\005\014' >"$private/wide.txt"
commit "$private" || die "cannot commit the private files"
# Written after the commit, which would take it in: package-mac.sh reads the identities from it.
printf 'DHVANI_SIGN_ID=made-up-identity-of-local-env\nDHVANI_RELEASE_SIGN_ID=made-up-release-of-local-env\n' \
  >"$private/local.env"
refused "private files" "$private" "the source holds what may not be passed on" \
  DHVANI_SIGN_ID= DHVANI_RELEASE_SIGN_ID=
for line in "local settings file: local.env" "audio file: clip.wav" "audio content: renamed.dat" \
  "model file: pack.tzf" "home folder path: note-home.md:1" "e-mail address: note-mail.md:1" \
  "account name of this Mac: note-user.md:1" "name of this computer: note-computer.md:1" \
  "git user name of this Mac: note-name.md:1" "git e-mail address of this Mac: note-address.md:1" \
  "signing identity of this Mac: note-identity.md:1" "release signing identity of this Mac: note-release.md:1" \
  "e-mail address: vendor/tinyasr/src/lib.rs:2" "a link: shortcut" \
  "local settings file: sub/Local.Env" "home folder path: note-capitals.md:1" "home folder path: note-linux.md:1" \
  "account name of this Mac in a file's name: about-<hidden>.md" \
  "name of this computer in a file's name: <hidden>.md" \
  "git user name of this Mac in a file's name: by <hidden>.md" \
  "git e-mail address of this Mac in a file's name: <hidden>.md" \
  "not a kind of file that is passed on: .env" "not a kind of file that is passed on: local.env.bak" \
  "not a kind of file that is passed on: key.p12" "not a kind of file that is passed on: stuff.zip" \
  "not a kind of file that is passed on: stuff.tar.gz" "not plain text: nul.md" "not plain text: wide.txt"; do
  tried=$((tried + 1))
  grep -q -F -x -e "package-mac: $line" "$CHECK_TMP/refused.log" || miss "not named: $line"
done
for value in "$planted_home" "$planted_capitals" "$planted_linux" "$planted_mail" madeupuser Made-Up-Computer \
  "Made Up Person" "$made_up_mail" made-up-identity-of-local-env made-up-release-of-local-env; do
  ! grep -q -F -e "$value" "$CHECK_TMP/refused.log" || miss "package-mac.sh printed what it found"
done

# A search that does not work: a good project with a local.env committed, which must not get out.
blind() { # <name> <command, run in the project>
  local dir=$CHECK_TMP/blind
  copy_project "$CHECK_TMP/made" "$dir"
  printf 'KEY=value\n' >"$dir/local.env"
  (cd "$dir" && eval "$2") || die "could not break the search: $1"
  commit "$dir" || die "cannot commit: $1"
  refused "$1" "$dir" "the search for private things does not work"
}
blind "the search missing" 'rm scripts/checks/private-scan.pl'
blind "the search broken" 'echo "this is not Perl (" >scripts/checks/private-scan.pl'
blind "the search finding nothing" 'echo "exit 0;" >scripts/checks/private-scan.pl'

breaking || [ -z "$missed" ] || fail "package-mac.sh did not do what it must: $missed"

# ---- the real package ----------------------------------------------------------------------------------------

before=$(default_folder)
real_out=$CHECK_TMP/real-out
# Read first, as package-mac.sh reads it: a commit that lands while it builds is not its business.
real_commit=$(git -C "$DHVANI_ROOT" rev-parse HEAD)
real_when=$(git -C "$DHVANI_ROOT" log -1 --format=%ct "$real_commit")
package "$DHVANI_ROOT" "$real_out" "$CHECK_TMP/real.log" TZ=Asia/Kathmandu
real=$PACKAGED
[ -z "$LEFT" ] || fail "package-mac.sh left $LEFT"
[ "$(default_folder)" = "$before" ] || fail "package-mac.sh changed target/package/ though a folder was named"
why=""
case $real in
  0) ;;
  77)
    why=$(sed -n 's/^package-mac: blocked: //p' "$CHECK_TMP/real.log")
    why=${why%%$'\n'*}
    [ -z "$(left_in "$real_out")" ] || fail "package-mac.sh could not finish, and still left files"
    ;;
  *) fail "package-mac.sh failed: $(said "$CHECK_TMP/real.log")" ;;
esac

if ! breaking; then
  [ "$real" = 0 ] ||
    blocked "the real package cannot be made: $why. The made-up package passed every test"
  [ -n "$real_mail" ] || blocked "git has no e-mail address here, so the package cannot be searched for it"
  unpack "$real_out" "$CHECK_TMP/real-source"
  found=$(all_problems "$real_out" "$CHECK_TMP/real-source" "$real_mail" "$real_commit" "$real_when")
  [ -z "$found" ] || fail "$found"
  metric dmg_kb "$(du -k "$real_out"/Dhvani-*.dmg | cut -f1)"
  metric source_zip_kb "$(du -k "$real_out"/Dhvani-*-source.zip | cut -f1)"
  metric libraries "$(ls "$CHECK_TMP"/real-source/Dhvani-*-source/third-party/*.crate | wc -l | tr -d ' ')"
  ok "the image and the source are as they should be: unsigned, complete, nothing private, the sums fit"
  exit 0
fi

# ---- spoiled, for prove mode ---------------------------------------------------------------------------------

out=$made_out
unpacked=$CHECK_TMP/made-source
mail=$made_up_mail
commit_=$made_commit
when=$made_when
on="a made-up package, because the real one is blocked here"
if [ "$real" = 0 ] && [ -n "$real_mail" ]; then
  unpack "$real_out" "$CHECK_TMP/real-source"
  out=$real_out
  unpacked=$CHECK_TMP/real-source
  mail=$real_mail
  commit_=$real_commit
  when=$real_when
  on="the real package"
  found=$(all_problems "$out" "$unpacked" "$mail" "$commit_" "$when")
  [ -z "$found" ] || die "the package is wrong before anything was spoiled: $found"
fi
dmg=$(echo "$out"/Dhvani-*.dmg)

# What is in the image, taken out once; the link is put back by every spoil that does not make its own.
contents=$CHECK_TMP/contents
mount_image "$dmg" "$CHECK_TMP/mnt" || die "cannot mount the image"
mkdir -p "$contents"
ditto "$CHECK_TMP/mnt/Dhvani.app" "$contents/Dhvani.app" || die "cannot copy the app out"
cp "$CHECK_TMP/mnt/READ ME FIRST.txt" "$contents/" || die "cannot copy the read-me out"
eject_image "$CHECK_TMP/mnt"

caught() { # <name> <expected words> <what was found>
  tried=$((tried + 1))
  case $3 in *"$2"*) ;; *) miss "$1" ;; esac
}
# spoil_image <name> <words> <command>: the command changes a copy of what is in the image, in $c.
spoil_image() {
  local c=$CHECK_TMP/spoiled-contents new=$CHECK_TMP/spoiled.dmg
  rm -rf "$c" "$new"
  cp -cR "$contents" "$c" 2>/dev/null || cp -R "$contents" "$c" || die "cannot copy the image's files"
  eval "$3" || die "could not spoil: $1"
  [ -e "$c/Applications" ] || [ -L "$c/Applications" ] || ln -s /Applications "$c/Applications"
  diskutil image create from --format UDZO --volumeName Dhvani "$c" "$new" >/dev/null 2>&1 || die "cannot make: $1"
  [ -z "${AFTER_IMAGE:-}" ] || eval "$AFTER_IMAGE" || die "could not spoil: $1"
  caught "$1" "$2" "$(image_problems "$new" "$unpacked" "$mail")"
}
# spoil_source <name> <words> <command>: the command changes a copy of the unpacked source, $src.
spoil_source() {
  local copy=$CHECK_TMP/spoiled-source src
  rm -rf "$copy"
  cp -cR "$unpacked" "$copy" 2>/dev/null || cp -R "$unpacked" "$copy" || die "cannot copy the source"
  src=$(echo "$copy"/Dhvani-*-source)
  eval "$3" || die "could not spoil: $1"
  caught "$1" "$2" "$(source_problems "$copy" "$mail" "$commit_")"
}
# spoil_files <name> <words> <command>: the command changes a copy of the three files, in $o.
spoil_files() {
  local o=$CHECK_TMP/spoiled-out
  rm -rf "$o"
  cp -cR "$out" "$o" 2>/dev/null || cp -R "$out" "$o" || die "cannot copy the three files"
  eval "$3" || die "could not spoil: $1"
  caught "$1" "$2" "$(files_problems "$o")"
}

real_signature=$(mount_image "$dmg" "$CHECK_TMP/mnt" && codesign -dvvv "$CHECK_TMP/mnt/Dhvani.app" 2>&1 || true)
eject_image "$CHECK_TMP/mnt"
FAKE_SIGNATURE="$real_signature
Authority=Somebody" spoil_image "an authority" "names an authority" ':'
spoil_image "test controls" "holds DHVANI_E2E_DIR" 'printf DHVANI_E2E_DIR >>"$c/Dhvani.app/Contents/MacOS/Dhvani"'
spoil_image "no licence" "lacks LICENSE" 'rm "$c/Dhvani.app/Contents/Resources/LICENSE"'
spoil_image "no list of changes" "lacks CHANGELOG.md" 'rm "$c/Dhvani.app/Contents/Resources/CHANGELOG.md"'
spoil_image "the e-mail in the app" "the image holds the e-mail" \
  'printf "%s\n" "$mail" >"$c/Dhvani.app/Contents/Resources/note.txt"'
spoil_image "the home path in an attribute" "the image holds the home folder" \
  'xattr -w com.example.where "$HOME/cache" "$c/READ ME FIRST.txt"'
spoil_image "a read-me without Always" "does not say 'Always'" \
  'sed -i "" "s/Always/Sometimes/g" "$c/READ ME FIRST.txt"'
spoil_image "a read-me without Move to Trash" "does not say 'Move to Trash'" \
  'sed -i "" "s/Move to Trash/the other button/g" "$c/READ ME FIRST.txt"'
spoil_image "a read-me without the source" "does not say 'The source of this copy" \
  'sed -i "" "/^The source of this copy/d" "$c/READ ME FIRST.txt"'
spoil_image "no hardened runtime" "has no hardened runtime" \
  'codesign --force --sign - "$c/Dhvani.app" >/dev/null 2>&1'
spoil_image "macOS 11 in the property list" "does not ask for macOS 13.0" \
  'plutil -replace LSMinimumSystemVersion -string 11.0 "$c/Dhvani.app/Contents/Info.plist" &&
    codesign --force --options runtime --sign - "$c/Dhvani.app" >/dev/null 2>&1'
spoil_image "macOS 11 in the program" "not built for macOS 13.0" \
  'program=$(echo "$c"/Dhvani.app/Contents/MacOS/*) &&
    vtool -set-build-version macos 11.0 14.0 -replace -output "$program.new" "$program" >/dev/null 2>&1 &&
    mv "$program.new" "$program" && codesign --force --options runtime --sign - "$c/Dhvani.app" >/dev/null 2>&1'
spoil_image "a read-me that ejects too soon" "asks to eject before its end" \
  'sed -i "" "s/^2\. Open Dhvani/2. Eject this disk image, then open Dhvani/" "$c/READ ME FIRST.txt"'
spoil_image "a link elsewhere" "does not go to /Applications" 'ln -s "$CHECK_TMP/pretend-applications" "$c/Applications"'
spoil_image "a fourth file" "holds other than the app" ': >"$c/another.txt"'
AFTER_IMAGE='codesign --force --sign - "$new" >/dev/null 2>&1' \
  spoil_image "an ad hoc signature on the image" "the image is signed" ':'
# A byte of the finished image changed.
cp "$dmg" "$CHECK_TMP/changed.dmg"
change_one_byte "$CHECK_TMP/changed.dmg"
caught "a changed byte in the image" "does not verify" "$(image_problems "$CHECK_TMP/changed.dmg" "$unpacked" "$mail")"

spoil_source "plan/" "holds plan" 'mkdir -p "$src/plan" && : >"$src/plan/notes.md"'
spoil_source ".claude/" "holds .claude" 'mkdir -p "$src/.claude"'
spoil_source "agents' notes" "holds AGENTS.md" ': >"$src/AGENTS.md"'
spoil_source ".git" "holds a .git" 'mkdir -p "$src/.git"'
spoil_source "local.env" "holds local.env" ': >"$src/local.env"'
spoil_source "the home path" "the source holds the home folder" 'printf "%s\n" "$HOME/cache" >"$src/note.txt"'
spoil_source "the account's name in a file of its own" "the source holds the account's name" \
  'printf "by %s\n" "$(/usr/bin/id -un)" >"$src/note.txt"'
spoil_source "the account's name once more in the README" "the source holds the account's name" \
  'printf "by %s\n" "$(/usr/bin/id -un)" >>"$src/README.md"'
spoil_source "no TinyASR" "lacks TinyASR" 'rm "$src/vendor/tinyasr/src/lib.rs"'
spoil_source "design/" "holds design" 'mkdir -p "$src/design" && : >"$src/design/draft.md"'
spoil_source "a README linking to design/" "links to design/: ./README.md" \
  'echo "[pictures](design/README.md)" >>"$src/README.md"'
spoil_source "the credits showing a drawing" "links to design/: ./THIRD-PARTY.md" \
  'echo "<img src=\"design/leaf.png\">" >>"$src/THIRD-PARTY.md"'
spoil_source "the notes on TinyASR linking there" "links to design/: ./vendor/tinyasr/VENDORED.md" \
  'echo "![a drawing](../../design/leaf.png)" >>"$src/vendor/tinyasr/VENDORED.md"'
spoil_source "no word on who can look the commit up" "does not say 'which you cannot look up" \
  'perl -pi -e "s/which you cannot look up/which anybody can look up/" "$src/README.md"'
spoil_source "another commit" "COMMIT.txt does not name" 'echo 0000000000 >"$src/COMMIT.txt"'
spoil_source "a .crate missing" "cannot be built" 'rm "$(ls "$src"/third-party/*.crate | head -n 1)"'
spoil_source "a library with one byte changed" "is not the published one" \
  'change_one_byte "$(ls "$src"/third-party/*.crate | head -n 1)"'
spoil_source "a line of the index missing" "the index has no line" \
  'rm "$(find "$src/third-party/index" -type f | LC_ALL=C sort | head -n 1)"'
spoil_source "a README pointing to what is gone" "points to a file" 'echo "[plan](plan/README.md)" >>"$src/README.md"'

spoil_source "a README naming another Rust" "does not say 'With Rust" \
  'perl -pi -e "s/With Rust \S+/With Rust 1.0.0/" "$src/README.md"'
spoil_source "a script that cannot be run" "cannot be run" 'chmod -x "$src/scripts/bundle-mac.sh"'

# The zip made again in the two ways that told of the Mac: by ditto, which writes the user's and group's numbers, and
# with local times. Unpacked and packed with TZ=UTC, only the one thing differs.
rezip=$CHECK_TMP/rezip
rm -rf "${rezip:?}" && mkdir -p "$rezip"
(cd "$rezip" && TZ=UTC ditto -x -k "$(echo "$out"/Dhvani-*-source.zip)" .) || die "cannot unpack the zip"
(cd "$rezip" && TZ=UTC ditto -c -k --keepParent Dhvani-*-source "$CHECK_TMP/ditto.zip") || die "ditto cannot zip"
caught "a zip with user and group numbers" "carries extra fields" "$(zip_problems "$CHECK_TMP/ditto.zip" "$when")"
(cd "$rezip" && TZ=Asia/Kolkata zip -q -X -r -y "$CHECK_TMP/local.zip" Dhvani-*-source) || die "zip cannot zip"
caught "a zip with local times" "are not UTC" "$(zip_problems "$CHECK_TMP/local.zip" "$when")"

spoil_files "a wrong sum" "a sum does not fit" 'perl -pi -e "s/^(.)/\$1 eq 0 ? 1 : 0/e if \$. == 1" "$o/SHA256SUMS.txt"'

caught "a helper that does not eject" "leaves the image mounted" "$(helper_problems "$dmg" "':'")"
linked_to "$CHECK_TMP/clearing" 's|^ln -s "\([^"]*\)" \("\$image_dir/Applications"\)$|ln -s "\1" \2; xattr -cr "$image_dir"|'
tried=$((tried + 1))
! untouched || miss "a script that clears through the link"
xattr -w com.example.mark kept "$pretend"

# A copy of the script that ignores --out: it writes to the project's own folder.
ignoring=$CHECK_TMP/ignoring
copy_project "$CHECK_TMP/made" "$ignoring"
sed -i '' 's/--out) out=${2:?--out needs a folder}; shift ;;/--out) shift ;;/' "$ignoring/scripts/package-mac.sh"
! cmp -s "$ignoring/scripts/package-mac.sh" "$CHECK_TMP/made/scripts/package-mac.sh" || die "could not ignore --out"
commit "$ignoring"
mkdir -p "$ignoring/target/package"
echo kept >"$ignoring/target/package/keep"
package "$ignoring" "$CHECK_TMP/ignoring-out" "$CHECK_TMP/ignoring.log" PATH="$stubs:$PATH"
tried=$((tried + 1))
[ -f "$CHECK_TMP/ignoring-out/SHA256SUMS.txt" ] && [ "$(ls -A "$ignoring/target/package")" = keep ] &&
  miss "a script that ignores --out"

# weakened <name> <sed expression>: package-mac.sh without one of its clean-ups, on the program with the test
# controls, where it stops half way. What this check looks for afterwards must then be there.
weakened() {
  local dir=$CHECK_TMP/weak
  copy_project "$CHECK_TMP/e2e" "$dir"
  sed -i '' "$2" "$dir/scripts/package-mac.sh"
  ! cmp -s "$dir/scripts/package-mac.sh" "$CHECK_TMP/e2e/scripts/package-mac.sh" || die "could not weaken: $1"
  commit "$dir"
  rm -rf "${CHECK_TMP:?}/weak-out"
  package "$dir" "$CHECK_TMP/weak-out" "$CHECK_TMP/weak.log" PATH="$stubs:$PATH"
  tried=$((tried + 1))
  [ "$PACKAGED" = 1 ] || miss "$1: package-mac.sh did not stop"
}
weakened "a temporary folder left" '/^trap /d'
[ -n "$LEFT" ] || miss "a temporary folder left"

# without <name> <sed expression> <case...>: package-mac.sh with one of its rules for the folder taken out. The case,
# run on that copy, must then not hold.
without() {
  local name=$1 expression=$2 dir=$CHECK_TMP/without
  shift 2
  copy_project "$CHECK_TMP/made" "$dir"
  sed -i '' -e "$expression" "$dir/scripts/package-mac.sh"
  ! cmp -s "$dir/scripts/package-mac.sh" "$CHECK_TMP/made/scripts/package-mac.sh" || die "could not take out: $name"
  bash -n "$dir/scripts/package-mac.sh" || die "package-mac.sh does not parse without: $name"
  commit "$dir" || die "cannot commit without: $name"
  tried=$((tried + 1))
  ! "$1" "$dir" "${@:2}" || miss "$name"
}
without "old files cleared at the start" \
  's/^\[ ! -e "\$out" \] || \[ -d "\$out" \] || die "--out is not a folder"$/&; rm -f "${out:?}"\/Dhvani-*.dmg "${out:?}"\/SHA256SUMS.txt/' \
  a_failed_run
without "a folder through '..' taken" '/^case "\/\$out\/" in /d' a_folder_through_dots
without "signals heard between the moves" "/^# ---- into the folder/,\$ s/^trap '' INT TERM HUP\$/:/" \
  a_signal_between_the_moves TERM 2
without "no way back after a failed move" 's/^  swap_back$/  :/' a_move_that_fails
without "files that could not be moved back removed" \
  '/^clear_staging() {$/,/^}$/s/^    kept=\$staging\/old$/    rm -rf "${staging:?}"/' a_move_that_cannot_be_undone
without "one failed move back ending the others" \
  's/mv "\$staging\/old\/\$name" "\$out\/\$name" || true; fi$/mv "$staging\/old\/$name" "$out\/$name"; fi/' \
  a_move_that_cannot_be_undone
without "no last line" 's/^  \[ -n "\$complete\$judge_only" \] || nothing_made$/  :/' a_failed_run

if [ -n "$missed" ]; then
  echo "prove: not caught: $missed"
  exit 0
fi
fail "all $tried spoils were caught, on $on"
