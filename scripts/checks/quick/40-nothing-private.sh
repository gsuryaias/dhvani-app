#!/bin/bash
# No e-mail address, home folder path, signing identity, audio or model file in
# anything git tracks or is about to track (new files that are not ignored).
# Looks at the files as they are now, not at the history.
# timeout: 120
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
make_tmp
# The address git really writes into a commit. Without `user.email` it makes one up from the account and the
# computer, and asking only for the setting would leave this rule off without a word.
SCAN_GIT_EMAIL=$(git -C "$DHVANI_ROOT" var GIT_AUTHOR_IDENT 2>/dev/null | sed -n 's/.*<\(.*\)>.*/\1/p' || true)
[ -n "$SCAN_GIT_EMAIL" ] || die "git names no address, so its rule would be off"
SCAN_USER=$(id -un)
export SCAN_GIT_EMAIL SCAN_USER

scan() { # scan <folder>
  (cd "$1" && git ls-files -z -co --exclude-standard) >"$CHECK_TMP/names"
  [ -s "$CHECK_TMP/names" ] || die "git listed no files in $(short_path "$1")"
  /usr/bin/perl "$DHVANI_CHECKS/private-scan.pl" "$1" <"$CHECK_TMP/names"
}

dir=$DHVANI_ROOT
if breaking; then
  dir=$CHECK_TMP/copy
  copy_checkout "$dir"
  mkdir -p "$dir/planted"
  # Built in two halves, so that this file is not a finding itself.
  printf 'write to someone@''planted-domain.dev\n' >"$dir/planted/mail.md"
  printf 'cache = "/Us''ers/someone/cache"\n' >"$dir/planted/path.toml"
  printf 'identity = "Apple Dev''elopment: Some One (ABCDE12345)"\n' >"$dir/planted/name.txt"
  printf 'DHVANI_SIGN_''ID=0123456789012345678901234567890123456789\n' >"$dir/planted/hash.txt"
  printf 'RIFF\0\0\0\0WAVEfmt ' >"$dir/planted/clip.wav"
  printf 'RIFF\0\0\0\0WAVEfmt ' >"$dir/planted/renamed.dat"
  printf 'weights' >"$dir/planted/pack.tzf"
  printf 'by %s\n' "$SCAN_GIT_EMAIL" >"$dir/planted/author.md"
  # The owner's name may stand in one line of site.toml and begin one of the README's: nowhere else, there or in
  # another file.
  SCAN_USER=plantedname
  printf 'maker = "Some Plantedname"\n' >"$dir/planted/site.toml"
  printf 'maker = "Some Plantedname"\n# by Some Plantedname\nmaker = "Plantedname" # more\n' >"$dir/site/site.toml"
  printf 'I am Some Plantedname, and so on.\nby Some Plantedname\nI am Plantedname, too.\n' >"$dir/README.md"
  git -C "$dir" init -q
  # Forced, as a file that .gitignore names can only get in this way.
  git -C "$dir" add -f planted
fi

found=$(scan "$dir") || die "the scan itself failed"
if breaking; then
  for want in "e-mail address: planted/mail.md" "home folder path: planted/path.toml" \
    "signing identity: planted/name.txt" "signing identity: planted/hash.txt" \
    "audio file: planted/clip.wav" "audio content: planted/renamed.dat" "model file: planted/pack.tzf" \
    "git e-mail address of this Mac: planted/author.md" "account name of this Mac: planted/site.toml:1" \
    "account name of this Mac: site/site.toml:2" "account name of this Mac: site/site.toml:3" \
    "account name of this Mac: README.md:2" "account name of this Mac: README.md:3"; do
    grep -q "^$want" <<<"$found" || die "a planted item was missed: $want"
  done
  ! grep -Eq ": (site/site.toml|README.md):1$" <<<"$found" || die "the name the owner shows counts as private"
fi
if [ -n "$found" ]; then
  printf '%s\n' "$found" | head -n 40
  fail "$(printf '%s\n' "$found" | wc -l | tr -d ' ') things that must not be committed"
fi
ok "$(tr -cd '\0' <"$CHECK_TMP/names" | wc -c | tr -d ' ') files, nothing private"
