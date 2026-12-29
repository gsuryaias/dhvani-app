#!/bin/bash
# Gets the test recordings into $DHVANI_CACHE/testsets, checks their size and hash,
# and unpacks them. Quiet when everything is already there.
#
#   scripts/fetch-testsets.sh            download what is missing, check, unpack
#   scripts/fetch-testsets.sh --check    only check what is there; changes nothing
#
# Exit codes: 0 all there and right, 1 something is wrong, 77 could not run (no
# network, or with --check, something is missing).
#
# What is downloaded is listed in tests/mixed/testsets.manifest.tsv, which pins one
# revision of each data set. Licences: FLEURS is CC BY 4.0, CS-FLEURS is CC BY-NC 4.0.
# The audio is never committed, published or used for training.
#
# Written for macOS's bash 3.2 and BSD tools.

set -eu

SELF="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
ROOT="$(dirname "$(dirname "$SELF")")"
MANIFEST="$ROOT/tests/mixed/testsets.manifest.tsv"

# One file, called from xargs below. Resumes a half-done download, then checks it
# before giving it its real name, so a broken file is never taken for a good one.
fetch_one() {
  url="$1" dest="$2" bytes="$3" algo="$4" hash="$5"
  part="$dest.part"
  mkdir -p "$(dirname "$dest")"
  have=0
  [ -f "$part" ] && have=$(wc -c < "$part" | tr -d ' ')
  if [ "$have" -gt "$bytes" ]; then rm -f "$part"; have=0; fi
  if [ "$have" -lt "$bytes" ]; then
    # curl's exit status is not trusted: macOS's curl 8.14.1 returns 0 for a refused
    # connection when -C - is given (seen 2026-12-27). The size and hash below decide.
    curl -sSL --fail --retry 3 --retry-delay 2 --connect-timeout 30 -C - -o "$part" "$url" || true
  fi
  have=0
  [ -f "$part" ] && have=$(wc -c < "$part" | tr -d ' ')
  if [ "$have" -lt "$bytes" ]; then
    # Keep the half file: the next run carries on from it.
    echo "fetch-testsets: $dest is not complete ($have of $bytes bytes) from $url" >&2
    return 77
  fi
  if [ "$have" != "$bytes" ] || ! hash_is "$part" "$bytes" "$algo" "$hash"; then
    echo "fetch-testsets: $dest does not match its pinned size and $algo; deleted" >&2
    rm -f "$part"
    return 1
  fi
  mv -f "$part" "$dest"
}

# hash_is FILE BYTES ALGO HASH
hash_is() {
  case "$3" in
    sha256) [ "$(shasum -a 256 < "$1" | cut -d' ' -f1)" = "$4" ] ;;
    # git names a blob by the SHA-1 of "blob <size>\0" followed by its bytes. That is
    # the only hash Hugging Face publishes for its small text files.
    gitblob) [ "$( (printf 'blob %s\0' "$2"; cat "$1") | shasum -a 1 | cut -d' ' -f1)" = "$4" ] ;;
    *) echo "fetch-testsets: unknown hash kind $3" >&2; return 1 ;;
  esac
}

if [ "${1:-}" = "--fetch-one" ]; then
  shift
  rc=0
  fetch_one "$@" || rc=$?
  # xargs stops handing out work after a status of 255, and forgets which code a
  # child returned, so the reason is written to a file that the parent reads.
  if [ "$rc" != 0 ]; then echo "$rc" >> "$DHVANI_FETCH_FAILS"; fi
  exit 0
fi

CHECK_ONLY=
case "${1:-}" in
  "") ;;
  --check) CHECK_ONLY=1 ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

# The environment wins over local.env, so a test can point at its own folder.
given="${DHVANI_CACHE:-}"
# shellcheck disable=SC1091
[ -f "$ROOT/local.env" ] && . "$ROOT/local.env"
[ -n "$given" ] && DHVANI_CACHE="$given"
DEST="${DHVANI_CACHE:-$HOME/.dhvani-dev}/testsets"
[ -f "$MANIFEST" ] || { echo "fetch-testsets: no manifest at $MANIFEST" >&2; exit 1; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/dhvani-fetch.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT

# local path of a manifest entry: <data set name>/<path in its repository>
local_path() { echo "$DEST/${1##*/}/$2"; }

# Pass 1: what is missing or the wrong size.
: > "$WORK/todo"
missing=0
missing_bytes=0
wrong_size=0
while IFS=$'\t' read -r repo rev path bytes algo hash; do
  case "$repo" in ""|\#*) continue ;; esac
  f="$(local_path "$repo" "$path")"
  if [ ! -f "$f" ] || [ "$(wc -c < "$f" | tr -d ' ')" != "$bytes" ]; then
    if [ -f "$f" ]; then
      # --check only reports. It never removes what is there.
      if [ -n "$CHECK_ONLY" ]; then echo "fetch-testsets: wrong size: $f" >&2; wrong_size=1
      else rm -f "$f"; fi
    fi
    printf '%s\n%s\n%s\n%s\n%s\n' \
      "https://huggingface.co/datasets/$repo/resolve/$rev/$path" "$f" "$bytes" "$algo" "$hash" >> "$WORK/todo"
    missing=$((missing + 1))
    missing_bytes=$((missing_bytes + bytes))
  fi
done < "$MANIFEST"

if [ "$wrong_size" != 0 ]; then exit 1; fi
if [ "$missing" -gt 0 ]; then
  if [ -n "$CHECK_ONLY" ]; then
    echo "fetch-testsets: $missing files missing under $DEST (run scripts/fetch-testsets.sh)" >&2
    exit 77
  fi
  echo "fetch-testsets: getting $missing files, $((missing_bytes / 1000000)) MB, into $DEST" >&2
  : > "$WORK/fails"
  export DHVANI_FETCH_FAILS="$WORK/fails"
  # Five lines of the list are the five arguments of one download; six run at once.
  tr '\n' '\0' < "$WORK/todo" | xargs -0 -n 5 -P 6 "$SELF" --fetch-one
  if grep -qx 1 "$WORK/fails"; then exit 1; fi
  if [ -s "$WORK/fails" ]; then exit 77; fi
fi

# Pass 2: every hash, on every run. shasum checks the whole SHA-256 list in one
# process, which takes a few seconds for 630 MB.
: > "$WORK/sha256"
bad=0
while IFS=$'\t' read -r repo rev path bytes algo hash; do
  case "$repo" in ""|\#*) continue ;; esac
  f="$(local_path "$repo" "$path")"
  if [ "$algo" = sha256 ]; then
    printf '%s  %s\n' "$hash" "$f" >> "$WORK/sha256"
  elif ! hash_is "$f" "$bytes" "$algo" "$hash"; then
    echo "fetch-testsets: wrong $algo for $f" >&2
    bad=1
  fi
done < "$MANIFEST"
if [ -s "$WORK/sha256" ] && ! shasum -a 256 -c "$WORK/sha256" > "$WORK/report" 2>&1; then
  grep -v ': OK$' "$WORK/report" | head -20 >&2
  bad=1
fi
if [ "$bad" != 0 ]; then
  echo "fetch-testsets: delete the files named above and run again" >&2
  exit 1
fi

# Pass 3: unpack the FLEURS audio and check what was unpacked. The marker holds the
# hash of the archive it came from, so a changed pin unpacks again. Beside it is a
# list of the hash of every unpacked file, checked on every run: the recordings that
# are measured are these, not the archive.
unpacked_is_right() {
  [ -f "$1/.unpacked" ] && [ "$(cat "$1/.unpacked")" = "$2" ] && [ -s "$1/.unpacked.sha256" ] &&
    [ -d "$1/dev" ] && (cd "$1/dev" && shasum -a 256 -c ../.unpacked.sha256 > "$WORK/report" 2>&1)
}
while IFS=$'\t' read -r repo rev path bytes algo hash; do
  case "$path" in */audio/dev.tar.gz) ;; *) continue ;; esac
  tarball="$(local_path "$repo" "$path")"
  dir="$(dirname "$tarball")"                 # .../data/<lang>/audio
  : > "$WORK/report"
  if unpacked_is_right "$dir" "$hash"; then continue; fi
  if [ -n "$CHECK_ONLY" ]; then
    if [ -s "$WORK/report" ]; then
      grep -v ': OK$' "$WORK/report" | head -5 >&2
      echo "fetch-testsets: unpacked recordings in $dir/dev are not as they were unpacked" >&2
      exit 1
    fi
    echo "fetch-testsets: $tarball is not unpacked" >&2
    exit 77
  fi
  # The archive is data from outside: refuse names that would leave the folder,
  # and anything that is not a plain file or folder.
  tar -tzf "$tarball" > "$WORK/names"
  if grep -E '^/|(^|/)\.\.(/|$)' "$WORK/names" >/dev/null || tar -tvzf "$tarball" | grep -v '^[-d]' >/dev/null; then
    echo "fetch-testsets: unexpected entry in $tarball" >&2
    exit 1
  fi
  rm -rf "$dir/unpack.tmp" "$dir/dev" "$dir/.unpacked" "$dir/.unpacked.sha256"
  mkdir "$dir/unpack.tmp"
  tar -xzf "$tarball" -C "$dir/unpack.tmp"
  if [ -d "$dir/unpack.tmp/dev" ]; then mv "$dir/unpack.tmp/dev" "$dir/dev"; rmdir "$dir/unpack.tmp"
  else mv "$dir/unpack.tmp" "$dir/dev"; fi
  # Every recording the list names must be there.
  tsv="$(dirname "$dir")/dev.tsv"
  cut -f2 "$tsv" | while read -r wav; do
    [ -f "$dir/dev/$wav" ] || echo "$wav"
  done > "$WORK/absent"
  if [ -s "$WORK/absent" ]; then
    echo "fetch-testsets: $(wc -l < "$WORK/absent" | tr -d ' ') recordings in $tsv are not in the archive" >&2
    exit 1
  fi
  (cd "$dir/dev" && find . -type f -print0 | xargs -0 shasum -a 256) > "$dir/.unpacked.sha256"
  echo "$hash" > "$dir/.unpacked"
done < "$MANIFEST"
