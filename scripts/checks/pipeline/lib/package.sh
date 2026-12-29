# shellcheck shell=bash
# Shared by the checks of what is given out: 96, 98 and 99. Source it after lib.sh. CHECK_TMP must be made before a
# function here that writes is used.

# ---- disk images ---------------------------------------------------------------------------------------------
# An image holds a link to /Applications, where the owner's apps are. Nothing here goes through it: images are
# mounted unseen and read-only at a folder of the check's, and always ejected.

# A signal that ends diskutil early leaves the system to attach the image after the clean-up has run, so diskutil
# does not hear it, and the check ends once diskutil is done.
mount_image() { # <image> <folder>
  local status=0
  mkdir -p "$2" || return 1
  MOUNT_STOPPED=
  trap 'MOUNT_STOPPED=1' INT TERM HUP
  (trap '' INT TERM HUP; diskutil image attach --readOnly --nobrowse --mountPoint "$2" "$1" >/dev/null 2>&1) ||
    status=$?
  trap - INT TERM HUP
  [ -z "$MOUNT_STOPPED" ] || exit 130
  return $status
}
image_mounted() { [ -d "$1" ] && [ "$(/usr/bin/stat -f %d "$1")" != "$(/usr/bin/stat -f %d "$1/..")" ]; }
eject_image() { # <folder>
  image_mounted "$1" || return 0
  diskutil eject "$1" >/dev/null 2>&1 || hdiutil detach -force "$1" >/dev/null 2>&1 || true
}

# Every mount under a folder, so that a stopped script can be asked whether it left one behind.
mounts_under() { mount | grep -c -F " on $(cd "$1" && pwd -P)/" || true; }

# The devices of every image file under a folder that hdiutil lists: mounted, or only attached. It names each image
# by the path it was attached with, resolved or not. Two listings: one can miss an image while others come and go.
attached_under() { # <folder>
  local real
  # An empty name would stand for the folder we are in, and then for every image on this Mac.
  case ${1:-} in /?*/?*) ;; *) return 0 ;; esac
  real=$(cd "$1" 2>/dev/null && pwd -P) || real=$1
  { hdiutil info; hdiutil info; } 2>/dev/null | awk -v a="$1/" -v b="$real/" '/^=+$/ { ours = 0 }
    /^image-path/ { sub(/^image-path *: */, ""); ours = (index($0, a) == 1 || index($0, b) == 1) }
    ours && /^\/dev\/disk[0-9]+[ \t]/ { print $1; ours = 0 }' | sort -u
}
# The system can let go of an image a moment after the command that had it has returned. What is still listed after
# ten seconds was left behind.
still_attached() { # <folder>
  local look=0
  while [ -n "$(attached_under "$1")" ]; do
    [ "$look" -lt 20 ] || return 0
    [ "$look" != 0 ] || echo "note: an image from ${1##*/} is still listed, so this waits" >&2
    sleep 0.5
    look=$((look + 1))
  done
  return 1
}
eject_under() { # <folder>: ejects every image whose file is in it
  local device
  for device in $(attached_under "$1"); do
    diskutil eject "$device" >/dev/null 2>&1 || hdiutil detach -force "$device" >/dev/null 2>&1 || true
  done
}

# ---- a made-up project ---------------------------------------------------------------------------------------

made_up_mail=made.up@example.com
planted_mail="someone@""planted-domain.dev"

# A folder's own cargo, never the rustup proxy: that one would fetch whatever a toolchain file asks for.
need_real_cargo() {
  cargo_bin=$(cd "$DHVANI_ROOT" && rustup which cargo) || blocked "rustup knows no cargo"
  rustc_bin=$(cd "$DHVANI_ROOT" && rustup which rustc) || blocked "rustup knows no rustc"
}

# Stand-ins for a user name and computer names that belong to nobody, put first in PATH for the made-up runs.
# The computer can be told to call itself something else.
made_up_names() { # <folder for the stand-ins>
  mkdir -p "$1"
  cat >"$1/id" <<'EOF'
#!/bin/bash
[ "${1:-}" = -un ] && { echo madeupuser; exit 0; }
exec /usr/bin/id "$@"
EOF
  cat >"$1/scutil" <<'EOF'
#!/bin/bash
case "${1:-} ${2:-}" in
  "--get ComputerName") echo "${STUB_COMPUTER:-Made-Up-Computer}"; exit 0 ;;
  "--get LocalHostName") echo Made-Up-Host; exit 0 ;;
esac
exec /usr/sbin/scutil "$@"
EOF
  chmod +x "$1/id" "$1/scutil"
}

# The files a README points to, without web addresses and places within itself.
links() { perl -ne 'while (/\]\((?!https?:|mailto:|#)([^)#\s]+)/g) { print "$1\n" }' "$1"; }

# make_project <folder> <line of Rust>: a small repository that package-mac.sh and bundle-mac.sh take for ours.
make_project() {
  local dir=$1 file
  mkdir -p "$dir/scripts/checks" "$dir/assets" "$dir/crates/app/src" "$dir/vendor/tinyasr/src" "$dir/plan" \
    "$dir/design" "$dir/.claude"
  cp "$DHVANI_ROOT/scripts/package-mac.sh" "$DHVANI_ROOT/scripts/bundle-mac.sh" "$dir/scripts/"
  cp "$DHVANI_ROOT/scripts/checks/private-scan.pl" "$dir/scripts/checks/"
  cp -R "$DHVANI_ROOT/assets/mac" "$dir/assets/"
  cp "$DHVANI_ROOT/README.md" "$DHVANI_ROOT/LICENSE" "$DHVANI_ROOT/THIRD-PARTY.md" "$DHVANI_ROOT/CHANGELOG.md" \
    "$DHVANI_ROOT/rust-toolchain.toml" "$dir/"
  # Whatever else the README points to and is passed on.
  for file in $(links "$DHVANI_ROOT/README.md"); do
    case $file in plan/* | design/* | .claude/* | AGENTS.md | CLAUDE.md) continue ;; esac
    if [ -e "$DHVANI_ROOT/$file" ] && [ ! -e "$dir/$file" ]; then
      mkdir -p "$dir/$(dirname "$file")" && cp -R "$DHVANI_ROOT/$file" "$dir/$file"
    fi
  done
  for file in plan/notes.md design/draft.md .claude/notes.md AGENTS.md CLAUDE.md .worktreeinclude; do
    printf 'a note that is not passed on\n' >"$dir/$file"
  done
  printf '/target/\n' >"$dir/.gitignore"
  cat >"$dir/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"
members = ["crates/*"]
exclude = ["vendor/tinyasr"]

[workspace.package]
version = "0.0.1"

[profile.release]
strip = "symbols"
trim-paths = "all"
EOF
  cat >"$dir/crates/app/Cargo.toml" <<'EOF'
[package]
name = "dhvani-app"
version.workspace = true
edition = "2024"

[dependencies]
tinyasr = { path = "../../vendor/tinyasr" }
# A small library the app already links, so it is on this Mac.
adler2 = "=2.0.1"
EOF
  printf 'fn main() {\n    println!("{} {}", tinyasr::NAME, adler2::adler32_slice(b"made up"));\n    %s\n}\n' "$2" \
    >"$dir/crates/app/src/main.rs"
  printf '[package]\nname = "tinyasr"\nversion = "0.1.0"\nedition = "2024"\n' >"$dir/vendor/tinyasr/Cargo.toml"
  printf 'pub const NAME: &str = "tinyasr";\n' >"$dir/vendor/tinyasr/src/lib.rs"
  # A licence may name its author with an address.
  printf 'Copyright %s\n' "$planted_mail" >"$dir/vendor/tinyasr/LICENSE"
  (cd "$dir" && "$cargo_bin" generate-lockfile --offline -q) >"$dir.lock.log" 2>&1 ||
    blocked "cargo cannot make a lock file offline: $(tail -n 1 "$dir.lock.log")"
  {
    git -C "$dir" init -q &&
      git -C "$dir" config user.name "Made Up Person" &&
      git -C "$dir" config user.email "$made_up_mail" &&
      commit "$dir"
  } || die "cannot make the made-up repository"
}
commit() {
  git -C "$1" add -A -f . ':!target' &&
    git -C "$1" -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm made-up
}
# A copy of a made-up project, to be changed. Its history comes along.
copy_project() { # <from> <to>
  rm -rf "$2"
  cp -cR "$1" "$2" 2>/dev/null || cp -R "$1" "$2" || die "cannot copy the project"
}

# ---- running package-mac.sh ----------------------------------------------------------------------------------

# What a run of package-mac.sh left behind, for LEFT.
left_behind() { # <project> <log>
  LEFT=""
  [ "$(mounts_under "$2.tmp")" = 0 ] || LEFT="an image mounted"
  ! still_attached "$2.tmp" || LEFT="an image attached"
  [ -z "$(ls -A "$2.tmp")" ] || LEFT="${LEFT:-files in its temporary folder}"
  if [ "$1" != "$DHVANI_ROOT" ] && [ -e "$1/target/Dhvani.app" ]; then LEFT="an app in target/"; fi
}
# package <project> <out folder> <log> [VAR=value...]: runs that project's package-mac.sh with temporary files of
# its own, with --approved when APPROVED is set. Sets PACKAGED to how it ended, and LEFT to what should not be
# there afterwards.
package() {
  local dir=$1 out=$2 log=$3
  shift 3
  PACKAGED=0
  rm -rf "${log:?}.tmp" && mkdir -p "$log.tmp"
  env -u CARGO_TARGET_DIR -u GIT_AUTHOR_NAME -u GIT_AUTHOR_EMAIL TMPDIR="$log.tmp" "$@" \
    bash "$dir/scripts/package-mac.sh" --out "$out" ${APPROVED:+--approved} >"$log" 2>&1 || PACKAGED=$?
  left_behind "$dir" "$log"
}

# group_run <log> <command...>: in the background, in a process group of its own, so that a signal reaches it and all
# it started, as Ctrl-C does. A shell starts a background job deaf to INT: perl gives it back its ears. Sets RUNNER.
RUNNER=""
group_run() {
  local log=$1
  shift
  /usr/bin/perl -e '$SIG{INT} = $SIG{QUIT} = "DEFAULT"; setpgrp(0, 0); exec @ARGV or die "cannot run\n"' "$@" \
    >"$log" 2>&1 &
  RUNNER=$!
}
signal_group() { [ -z "$RUNNER" ] || kill -s "$1" -- "-$RUNNER" 2>/dev/null || true; } # <INT|TERM>
# Waits up to a minute for so many lines to be in a file.
wait_for() { # <file> [lines]
  local tenths=0 lines=${2:-1}
  while [ "$(cat "$1" 2>/dev/null | wc -l)" -lt "$lines" ] && [ "$tenths" -lt 600 ]; do
    sleep 0.1
    tenths=$((tenths + 1))
  done
  [ "$(cat "$1" 2>/dev/null | wc -l)" -ge "$lines" ]
}
# start_package: as package, in a process group of its own. ended_package then waits, and sets PACKAGED and LEFT.
start_package() {
  local dir=$1 out=$2 log=$3
  shift 3
  rm -rf "${log:?}.tmp" && mkdir -p "$log.tmp"
  group_run "$log" env -u CARGO_TARGET_DIR -u GIT_AUTHOR_NAME -u GIT_AUTHOR_EMAIL TMPDIR="$log.tmp" "$@" \
    bash "$dir/scripts/package-mac.sh" --out "$out" ${APPROVED:+--approved}
  STARTED_DIR=$dir STARTED_LOG=$log
}
ended_package() {
  PACKAGED=0
  wait "$RUNNER" 2>/dev/null || PACKAGED=$?
  RUNNER=""
  left_behind "$STARTED_DIR" "$STARTED_LOG"
}
said() { tail -n 8 "$1" | sed "s|$HOME|~|g"; }
# What is in a folder that package-mac.sh writes to.
left_in() { find "$1" -mindepth 1 2>/dev/null || true; }
