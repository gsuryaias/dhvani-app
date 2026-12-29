#!/bin/bash
# assets/windows/THIRD-PARTY.md, which goes into the Windows zip, names every library linked into Dhvani.exe, at
# its version, and no other.
# Prove: the row of a library that only Windows links is taken out of a copy of the file.
# timeout: 300
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_cargo
command -v python3 >/dev/null || blocked "python3 is not installed"
make_tmp
file=$DHVANI_ROOT/assets/windows/THIRD-PARTY.md
[ -f "$file" ] || fail "there is no assets/windows/THIRD-PARTY.md: run scripts/third-party.py --target x86_64-pc-windows-msvc"
if breaking; then
  file=$CHECK_TMP/spoiled.md
  sed '/^| windows | /d' "$DHVANI_ROOT/assets/windows/THIRD-PARTY.md" >"$file"
  cmp -s "$file" "$DHVANI_ROOT/assets/windows/THIRD-PARTY.md" && die "the copy was not spoiled"
fi
status=0
CARGO_NET_OFFLINE=true python3 "$DHVANI_ROOT/scripts/third-party.py" --list --target x86_64-pc-windows-msvc \
  >"$CHECK_TMP/list" 2>"$CHECK_TMP/error" || status=$?
if [ "$status" != 0 ]; then
  cat "$CHECK_TMP/error" >&2
  # Offline, cargo can only name what has been fetched for Windows before.
  grep -q -e '--offline' "$CHECK_TMP/error" && blocked "a library for Windows is not on this computer"
  die "third-party.py --list exited $status"
fi
LC_ALL=C sort "$CHECK_TMP/list" >"$CHECK_TMP/linked"
[ -s "$CHECK_TMP/linked" ] || die "cargo listed no libraries"
awk -F' *[|] *' '/^[|] [A-Za-z0-9_-]+ [|] [0-9]/ { print $2 " " $3 }' "$file" | LC_ALL=C sort >"$CHECK_TMP/named"
missing=$(LC_ALL=C comm -23 "$CHECK_TMP/linked" "$CHECK_TMP/named" | tr '\n' ',')
gone=$(LC_ALL=C comm -13 "$CHECK_TMP/linked" "$CHECK_TMP/named" | tr '\n' ',')
[ -z "$missing$gone" ] ||
  fail "run scripts/third-party.py --target x86_64-pc-windows-msvc again. Linked and not named: ${missing:-none}. Named and not linked: ${gone:-none}"
ok "assets/windows/THIRD-PARTY.md names all $(wc -l <"$CHECK_TMP/linked" | tr -d ' ') libraries linked into Dhvani.exe"
