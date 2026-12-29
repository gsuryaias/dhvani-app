#!/bin/bash
# THIRD-PARTY.md names every library linked into the Mac app, at its version, and no other.
# Prove: one library's row is taken out of a copy of the file.
# timeout: 300
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
need_cargo
command -v python3 >/dev/null || blocked "python3 is not installed"
make_tmp
file=$DHVANI_ROOT/THIRD-PARTY.md
[ -f "$file" ] || fail "there is no THIRD-PARTY.md: run scripts/third-party.py"
if breaking; then
  file=$CHECK_TMP/spoiled.md
  sed '/^| serde | /d' "$DHVANI_ROOT/THIRD-PARTY.md" >"$file"
fi
python3 "$DHVANI_ROOT/scripts/third-party.py" --list | LC_ALL=C sort >"$CHECK_TMP/linked"
[ -s "$CHECK_TMP/linked" ] || die "cargo listed no libraries"
awk -F' *[|] *' '/^[|] [A-Za-z0-9_-]+ [|] [0-9]/ { print $2 " " $3 }' "$file" | LC_ALL=C sort >"$CHECK_TMP/named"
missing=$(LC_ALL=C comm -23 "$CHECK_TMP/linked" "$CHECK_TMP/named" | tr '\n' ',')
gone=$(LC_ALL=C comm -13 "$CHECK_TMP/linked" "$CHECK_TMP/named" | tr '\n' ',')
[ -z "$missing$gone" ] ||
  fail "run scripts/third-party.py again. Linked and not named: ${missing:-none}. Named and not linked: ${gone:-none}"
ok "THIRD-PARTY.md names all $(wc -l <"$CHECK_TMP/linked" | tr -d ' ') libraries linked into the app"
