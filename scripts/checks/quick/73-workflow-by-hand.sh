#!/bin/bash
# Every workflow starts by hand only, may only read, holds no secret and names each action by its commit.
# A run costs the owner's minutes, and a tag of an action can be moved to other code.
# Prove: four copies (a start on push, a right to write, a secret, an action named by version), each to be caught.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
command -v python3 >/dev/null || blocked "python3 is not installed"
make_tmp
folder=$DHVANI_ROOT/.github/workflows
workflow=$folder/windows.yml
[ -f "$workflow" ] || fail "there is no .github/workflows/windows.yml"

# check_file <file>: prints what is wrong, nothing if all is well. Plain text rules, as there is no YAML reader
# here: they are strict, so another way of writing the same thing fails and is looked at.
check_file() {
  python3 -I - "$1" <<'PY'
import re, sys

lines = []
for line in open(sys.argv[1], encoding="utf-8"):
    bare = re.sub(r"(^|\s)#.*", "", line.rstrip("\n")).rstrip()
    if bare:
        lines.append(bare)


def block(name):
    """The lines under a key at the left edge, or None."""
    if f"{name}:" not in lines:
        return None
    inside = []
    for line in lines[lines.index(f"{name}:") + 1 :]:
        if not line.startswith(" "):
            break
        inside.append(line)
    return inside


bad = []
starts = block("on")
if starts is None:
    bad.append("there is no plain 'on:' block")
else:
    keys = [line.strip().split(":")[0] for line in starts if re.match(r"  [^ ]", line)]
    if keys != ["workflow_dispatch"]:
        bad.append(f"it starts on {keys}, not by hand only")

if block("permissions") != ["  contents: read"]:
    bad.append("the permissions are not just 'contents: read'")
if sum("permissions" in line for line in lines) != 1:
    bad.append("permissions are given more than once")
if any(re.search(r":\s*write\b|write-all", line) for line in lines):
    bad.append("something may write")
if any(re.search(r"\bsecrets\b|github\.token|GITHUB_TOKEN", line, re.IGNORECASE) for line in lines):
    bad.append("it uses a secret or the token")

uses = [line.split("uses:", 1)[1].strip() for line in lines if "uses:" in line]
loose = [name for name in uses if not re.fullmatch(r"[\w.-]+/[\w./-]+@[0-9a-f]{40}", name)]
if loose:
    bad.append(f"not named by commit: {loose}")
print("; ".join(bad))
PY
}

if breaking; then
  python3 -I - "$workflow" "$CHECK_TMP" <<'PY' || die "cannot make the spoiled copies"
import re, sys

text = open(sys.argv[1], encoding="utf-8").read()


def copy(name, old, new):
    if old not in text:
        raise SystemExit(f"nothing to spoil for {name}")
    open(f"{sys.argv[2]}/{name}.yml", "w", encoding="utf-8").write(text.replace(old, new, 1))


copy("push", "  workflow_dispatch:\n", "  push:\n  workflow_dispatch:\n")
copy("write", "  contents: read\n", "  contents: write\n")
copy("secret", "      - run: rustup toolchain install\n",
     "      - run: rustup toolchain install\n        env:\n          KEY: ${{ secrets.KEY }}\n")
commit = re.search(r"actions/checkout@[0-9a-f]{40}", text).group(0)
copy("version", commit, "actions/checkout@v7")
PY
  caught=0
  for spoiled in push write secret version; do
    [ -s "$CHECK_TMP/$spoiled.yml" ] || die "cannot make the spoiled copy $spoiled"
    problems=$(check_file "$CHECK_TMP/$spoiled.yml") || die "the reader broke"
    if [ -n "$problems" ]; then
      caught=$((caught + 1))
      echo "  $spoiled: $problems"
    fi
  done
  if [ "$caught" -lt 4 ]; then
    echo "prove: only $caught of 4 spoiled copies were caught"
    exit 0
  fi
  fail "all 4 spoiled copies were caught"
fi

count=0
for file in "$folder"/*.yml "$folder"/*.yaml; do
  [ -f "$file" ] || continue
  problems=$(check_file "$file") || die "the reader broke"
  [ -z "$problems" ] || fail "${file#"$DHVANI_ROOT"/}: $problems"
  count=$((count + 1))
done
ok "$count workflow, started by hand only, reading only, no secret, actions named by commit"
