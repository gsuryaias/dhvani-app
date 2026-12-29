#!/bin/bash
# The manifest and the version block of Dhvani.exe carry Cargo's version.
# Prove: 9.9.9 in a copy of the manifest, and 9.9.9 in a copy of the .rc file. Both must be caught.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_workspace
command -v jq >/dev/null 2>&1 || blocked "jq is missing"
make_tmp

manifest=$DHVANI_ROOT/assets/windows/dhvani.manifest
resource=$DHVANI_ROOT/assets/windows/dhvani.rc
[ -f "$manifest" ] || fail "there is no assets/windows/dhvani.manifest"
[ -f "$resource" ] || fail "there is no assets/windows/dhvani.rc"

version=$(cargo metadata --offline --no-deps --format-version 1 --manifest-path "$DHVANI_ROOT/Cargo.toml" |
  jq -r '.packages[] | select(.name == "dhvani-app") | .version') || die "cargo metadata failed"
[ -n "$version" ] || die "cargo knows no dhvani-app"

if breaking; then
  sed "s/name=\"dev\.dhvani\.app\" version=\"[0-9.]*\"/name=\"dev.dhvani.app\" version=\"9.9.9.0\"/" \
    "$manifest" >"$CHECK_TMP/other.manifest"
  sed "s/^FILEVERSION .*/FILEVERSION 9,9,9,0/" "$resource" >"$CHECK_TMP/other.rc"
  cmp -s "$manifest" "$CHECK_TMP/other.manifest" && die "the copy of the manifest was not spoiled"
  cmp -s "$resource" "$CHECK_TMP/other.rc" && die "the copy of the .rc file was not spoiled"
  manifest=$CHECK_TMP/other.manifest
  resource=$CHECK_TMP/other.rc
fi

problems=""
caught=0

# Windows wants four numbers; ours end in 0.
said=$(sed -n 's/.*name="dev\.dhvani\.app" version="\([0-9.]*\)".*/\1/p' "$manifest")
if [ "$said" != "$version.0" ]; then
  problems="the manifest says ${said:-nothing}, not $version.0"
  caught=$((caught + 1))
fi

commas=$(printf '%s' "$version" | tr . ,),0
wrong=""
for word in FILEVERSION PRODUCTVERSION; do
  said=$(awk -v w="$word" '$1 == w { print $2 }' "$resource")
  [ "$said" = "$commas" ] || wrong="$wrong $word is ${said:-missing}."
done
for word in FileVersion ProductVersion; do
  said=$(sed -n "s/.*VALUE \"$word\", *\"\\([^\"]*\\)\".*/\\1/p" "$resource")
  [ "$said" = "$version" ] || wrong="$wrong $word is ${said:-missing}."
done
if [ -n "$wrong" ]; then
  problems="${problems:+$problems; }in dhvani.rc, for Cargo's $version:$wrong"
  caught=$((caught + 1))
fi

if breaking && [ "$caught" -lt 2 ]; then
  echo "prove: only $caught of 2 spoiled copies were caught: ${problems:-none}"
  exit 0
fi
[ -z "$problems" ] || fail "$problems"
ok "version $version in Cargo, in the manifest and in dhvani.rc"
