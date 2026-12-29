#!/bin/bash
# The names, sizes, checksums and version on the download page are those of the files that are given out: on a
# made-up package, and on target/package/ when it holds one of this version. A missing or changed file writes
# nothing. After publishing, `site.py live` notices a page or a file that differs, tried here with a stand-in for
# the fetching and an invented clock: no address is opened.
# Prove: one byte of the image changed; the source missing; a package of version 9.9.9; mac_approved = true while
# the stand-in for Apple's tool refuses. Each must be caught.
# timeout: 300
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
make_tmp

python=""
for p in python3 /opt/homebrew/bin/python3; do
  if command -v "$p" >/dev/null 2>&1 && "$p" -c 'import tomllib' >/dev/null 2>&1; then
    python=$p
    break
  fi
done
[ -n "$python" ] || blocked "needs Python 3.11 or later, for tomllib"
command -v shasum >/dev/null 2>&1 || blocked "shasum is missing"

# site.py is told which program to ask in place of Apple's, which no check may ask. STAPLER_SAYS is its answer.
# And a tripwire: xcrun in PATH notes that it was reached for.
mkdir -p "$CHECK_TMP/bin"
cat >"$CHECK_TMP/bin/stapler" <<'EOF'
#!/bin/bash
printf '%s\n' "$*" >>"$STAPLER_LOG"
[ "$1" = validate ] || exit 99
exit "${STAPLER_SAYS:-0}"
EOF
printf '#!/bin/bash\necho "$*" >>"%s"\nexit 99\n' "$CHECK_TMP/tripped" >"$CHECK_TMP/bin/xcrun"
chmod +x "$CHECK_TMP/bin/stapler" "$CHECK_TMP/bin/xcrun"
export PATH="$CHECK_TMP/bin:$PATH" DHVANI_SITE_STAPLER=$CHECK_TMP/bin/stapler STAPLER_LOG=$CHECK_TMP/stapler.log
: >"$STAPLER_LOG"

version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p' "$DHVANI_ROOT/Cargo.toml")
[ -n "$version" ] || die "Cargo.toml names no version"

# make_package <folder> <version>: in the form scripts/package-mac.sh makes.
make_package() {
  mkdir -p "$1"
  head -c 2812345 /dev/zero >"$1/Dhvani-$2.dmg"
  head -c 41600000 /dev/zero >"$1/Dhvani-$2-source.zip"
  (cd "$1" && shasum -a 256 "Dhvani-$2.dmg" "Dhvani-$2-source.zip" >SHA256SUMS.txt)
}

# config <file> <approved> [repo] [page_url]
config() {
  printf 'mac_approved = %s\nwindows = "none"\nrepo = "%s"\npage_url = "%s"\nstore_url = ""\nmaker = ""\n' \
    "$2" "${3:-}" "${4:-}" >"$1"
}

# mb <file>: whole megabytes of a million bytes, at least 1.
mb() {
  local bytes
  bytes=$(wc -c <"$1" | tr -d ' ')
  bytes=$(((bytes + 500000) / 1000000))
  [ "$bytes" -ge 1 ] || bytes=1
  printf '%s' "$bytes"
}

# judge <package> <config>: builds the page and prints what does not fit the files. Nothing means it fits.
judge() {
  local pkg=$1 cfg=$2 out=$CHECK_TMP/judged status=0 page name sum
  rm -rf "$out"
  : >"$STAPLER_LOG"
  "$python" -B "$DHVANI_ROOT/scripts/site.py" --package "$pkg" --config "$cfg" --out "$out" \
    >"$CHECK_TMP/site.out" 2>&1 || status=$?
  case $status in
    0) ;;
    1) printf 'refused: %s\n' "$(grep -m 1 '^site:' "$CHECK_TMP/site.out" || echo 'no message')"; return 0 ;;
    *) cat "$CHECK_TMP/site.out" >&2; die "site.py ended with $status" ;;
  esac
  page=$(tr '\n' ' ' <"$out/index.html")
  for name in "Dhvani-$version.dmg" "Dhvani-$version-source.zip"; do
    [ -f "$pkg/$name" ] || { echo "the page was made without $name"; continue; }
    sum=$(shasum -a 256 "$pkg/$name" | cut -d ' ' -f 1)
    printf '%s' "$page" | grep -q -F ">$name<" || echo "the page does not name $name"
    printf '%s' "$page" | grep -q -F "<code>$sum</code>" || echo "the page does not show the checksum of $name"
    printf '%s' "$page" | grep -q -E "$name</(a|span)><br><span>[^<]*, $(mb "$pkg/$name") MB</span>" ||
      echo "the page does not show $(mb "$pkg/$name") MB for $name"
  done
  printf '%s' "$page" | grep -q -F "<span>Dhvani $version, $(mb "$pkg/Dhvani-$version.dmg") MB</span>" ||
    echo "the button does not show version $version and the image's size"
  if grep -q '^mac_approved = true' "$cfg"; then
    grep -q "^validate .*/Dhvani-$version.dmg\$" "$STAPLER_LOG" ||
      echo "Apple was not asked about mac_approved"
    printf '%s' "$page" | grep -q -F 'macOS asks once whether you are sure' || echo "approved, but the steps are not easy"
    printf '%s' "$page" | grep -q -F 'Open Anyway' && echo "approved, but the page still says Open Anyway"
  else
    printf '%s' "$page" | grep -q -F 'Open Anyway' || echo "not approved, but the page has no Open Anyway step"
    printf '%s' "$page" | grep -q -F 'macOS asks once whether you are sure' && echo "not approved, but the easy steps"
  fi
  return 0
}

good=$CHECK_TMP/package
make_package "$good" "$version"

if breaking; then
  caught=0
  total=0
  missed=""
  # spoil <name> <what the judge must say> <package> <config> <what Apple's stand-in answers>
  spoil() {
    local name=$1 want=$2 found
    total=$((total + 1))
    found=$(STAPLER_SAYS=$5 judge "$3" "$4")
    if printf '%s\n' "$found" | grep -q -e "$want"; then
      caught=$((caught + 1))
      echo "caught: $name ($(printf '%s\n' "$found" | head -n 1 | cut -c 1-160))"
    else
      missed="$missed [$name: ${found:-nothing}]"
    fi
  }
  config "$CHECK_TMP/plain.toml" false
  config "$CHECK_TMP/approved.toml" true
  cp -c -R "$good" "$CHECK_TMP/byte" 2>/dev/null || cp -R "$good" "$CHECK_TMP/byte"
  change_one_byte "$CHECK_TMP/byte/Dhvani-$version.dmg"
  spoil "one byte of the image changed" 'is not the file SHA256SUMS' "$CHECK_TMP/byte" "$CHECK_TMP/plain.toml" 0
  make_package "$CHECK_TMP/no-source" "$version"
  rm "$CHECK_TMP/no-source/Dhvani-$version-source.zip"
  spoil "the source missing" "there is no Dhvani-$version-source.zip" "$CHECK_TMP/no-source" "$CHECK_TMP/plain.toml" 0
  make_package "$CHECK_TMP/other-version" 9.9.9
  spoil "a package of version 9.9.9" "there is no Dhvani-$version.dmg" "$CHECK_TMP/other-version" \
    "$CHECK_TMP/plain.toml" 0
  spoil "approved while the stand-in refuses" 'does not accept' "$good" "$CHECK_TMP/approved.toml" 1
  [ ! -e "$CHECK_TMP/tripped" ] || die "site.py reached for xcrun although a stand-in was named"
  if [ "$caught" = "$total" ] && [ "$total" = 4 ]; then
    fail "every one of the $total spoils was caught"
  fi
  echo "prove: only $caught of $total spoils were caught:$missed"
  exit 0
fi

problems=""
note() { problems="$problems
$*"; }

# The made-up package: the page fits it, with and without Apple's approval.
config "$CHECK_TMP/plain.toml" false
config "$CHECK_TMP/approved.toml" true
found=$(judge "$good" "$CHECK_TMP/plain.toml")
[ -z "$found" ] || note "made-up package: $found"
found=$(STAPLER_SAYS=0 judge "$good" "$CHECK_TMP/approved.toml")
[ -z "$found" ] || note "made-up package, approved: $found"
[ "$(grep -c . "$STAPLER_LOG")" -ge 1 ] || note "the stand-in for Apple's tool was never asked"

# What is missing or different writes nothing, not even beside an earlier page.
# refused <name> <what the message holds> <package> <config> <stand-in's answer>
refused() {
  local name=$1 want=$2 out=$CHECK_TMP/refused status=0
  rm -rf "$out"
  mkdir -p "$out"
  echo "an earlier page" >"$out/index.html"
  STAPLER_SAYS=$5 "$python" -B "$DHVANI_ROOT/scripts/site.py" --package "$3" --config "$4" --out "$out" \
    >"$CHECK_TMP/site.out" 2>&1 || status=$?
  [ "$status" = 1 ] || note "$name: site.py ended with $status, not 1"
  grep -q -e "$want" "$CHECK_TMP/site.out" || note "$name: the message does not say it: $(head -n 1 "$CHECK_TMP/site.out")"
  [ "$(cat "$out/index.html")" = "an earlier page" ] && [ "$(ls -A "$out")" = index.html ] ||
    note "$name: something was written"
}
cp -R "$good" "$CHECK_TMP/byte"
change_one_byte "$CHECK_TMP/byte/Dhvani-$version.dmg"
refused "a changed image" 'is not the file SHA256SUMS' "$CHECK_TMP/byte" "$CHECK_TMP/plain.toml" 0
make_package "$CHECK_TMP/no-source" "$version"
rm "$CHECK_TMP/no-source/Dhvani-$version-source.zip"
refused "a missing source" "there is no Dhvani-$version-source.zip" "$CHECK_TMP/no-source" "$CHECK_TMP/plain.toml" 0
make_package "$CHECK_TMP/no-sums" "$version"
rm "$CHECK_TMP/no-sums/SHA256SUMS.txt"
refused "no SHA256SUMS.txt" 'there is no SHA256SUMS.txt' "$CHECK_TMP/no-sums" "$CHECK_TMP/plain.toml" 0
make_package "$CHECK_TMP/path-sums" "$version"
(cd "$CHECK_TMP" && shasum -a 256 "path-sums/Dhvani-$version.dmg" >"path-sums/SHA256SUMS.txt")
refused "a sum with a path" 'bare file name' "$CHECK_TMP/path-sums" "$CHECK_TMP/plain.toml" 0
make_package "$CHECK_TMP/other-version" 9.9.9
refused "a package of version 9.9.9" "there is no Dhvani-$version.dmg" "$CHECK_TMP/other-version" \
  "$CHECK_TMP/plain.toml" 0
refused "approved while the stand-in refuses" 'does not accept' "$good" "$CHECK_TMP/approved.toml" 1
printf 'mac_approved = false\nwindows = "store"\n' >"$CHECK_TMP/store.toml"
refused "a store without its address" 'needs store_url' "$good" "$CHECK_TMP/store.toml" 0
printf 'mac_aproved = true\n' >"$CHECK_TMP/typo.toml"
refused "a mistyped line in site.toml" 'does not know' "$good" "$CHECK_TMP/typo.toml" 0

# With a stand-in named, the folder a real page is made in is not written: tried in a folder of its own.
mkdir -p "$CHECK_TMP/elsewhere/scripts"
cp "$DHVANI_ROOT/scripts/site.py" "$CHECK_TMP/elsewhere/scripts/"
status=0
"$python" -B "$CHECK_TMP/elsewhere/scripts/site.py" --package "$good" --config "$CHECK_TMP/approved.toml" \
  >"$CHECK_TMP/site.out" 2>&1 || status=$?
[ "$status" = 1 ] && grep -q 'DHVANI_SITE_STAPLER is set' "$CHECK_TMP/site.out" &&
  [ ! -e "$CHECK_TMP/elsewhere/target" ] ||
  note "a stand-in for Apple's tool could make the real page: $status $(head -n 1 "$CHECK_TMP/site.out")"

# `site.py live`, with a stand-in for the fetching and a clock of its own.
config "$CHECK_TMP/live.toml" false https://github.com/made-up-account/dhvani https://made-up-account.github.io
"$python" -B "$DHVANI_ROOT/scripts/site.py" --package "$good" --config "$CHECK_TMP/live.toml" --out "$CHECK_TMP/live" \
  >"$CHECK_TMP/site.out" 2>&1 || { cat "$CHECK_TMP/site.out" >&2; fail "site.py made no page to look at"; }
"$python" -B - "$DHVANI_ROOT/scripts/site.py" "$CHECK_TMP/live" "$good" "$version" <<'PY' || note "site.py live judges wrongly (see above)"
import importlib.util, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location("site_py", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
out, package, version = Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[4]
built = {n: (out / n).read_bytes() for n in ("index.html", "card.png")}
page = "https://made-up-account.github.io"
releases = "https://github.com/made-up-account/dhvani/releases/download/v%s/" % version
links = m.live_links(built["index.html"].decode())
net = {page + "/": built["index.html"], page + "/card.png": built["card.png"]}
for address in links:
    net[address] = b"a page"
for name in ("Dhvani-%s.dmg" % version, "Dhvani-%s-source.zip" % version):
    net[releases + name] = (package / name).read_bytes()

wrong = []
def look(changed=None):
    served = dict(net)
    served.update(changed or {})
    def fetch(address):
        content = served.get(address)
        if isinstance(content, Exception):
            raise content
        return (200, content) if content is not None else (404, b"")
    return m.live_problems(page, built, fetch)

def expect(label, problems, *words):
    if not words and problems:
        wrong.append("%s: %s" % (label, problems))
    for word in words:
        if not any(word in p for p in problems):
            wrong.append("%s: nothing says %r in %s" % (label, word, problems))

sums = m.live_sums(built["index.html"].decode())
if set(sums) != {"Dhvani-%s.dmg" % version, "Dhvani-%s-source.zip" % version}:
    wrong.append("the checksums on the page were not found: %s" % sorted(sums))
if releases + "Dhvani-%s.dmg" % version not in links:
    wrong.append("the download link was not found")
expect("all as built", look())
image = bytearray(net[releases + "Dhvani-%s.dmg" % version])
image[len(image) // 2] ^= 255
expect("a changed image", look({releases + "Dhvani-%s.dmg" % version: bytes(image)}), "checksum")
expect("an older page", look({page + "/": b"<html>yesterday</html>"}), "not the index.html")
expect("a dead link", look({links[0]: None}), "answered 404")
expect("no answer", look({page + "/card.png": OSError("down")}), "no answer")

# The waiting: Pages lets old copies live for ten minutes, so it looks again for up to fifteen.
def wait(until):
    now = [0.0]
    def clock():
        return now[0]
    def pause(seconds):
        now[0] += seconds
    looks = []
    def one():
        looks.append(now[0])
        return [] if now[0] >= until else ["old"]
    return m.live_wait(one, clock, pause), looks
left, looks = wait(600)
if left or looks[-1] < 600:
    wrong.append("did not wait ten minutes for a new page")
left, looks = wait(10_000)
if left != ["old"] or not 900 <= looks[-1] < 1000:
    wrong.append("did not stop after about fifteen minutes: %s" % looks[-1])
for line in wrong:
    print(line)
sys.exit(1 if wrong else 0)
PY

# What lies in target/package/, if it is of this version. It is only read.
real=$DHVANI_ROOT/target/package
if [ -f "$real/Dhvani-$version.dmg" ]; then
  found=$(judge "$real" "$DHVANI_ROOT/site/site.toml")
  [ -z "$found" ] || note "target/package/: $found"
  said="the package in target/package/ is on the page too"
elif ls "$real"/Dhvani-* >/dev/null 2>&1; then
  said="skipped target/package/: it holds no image of version $version"
else
  said="skipped target/package/: there is no package"
fi

[ ! -e "$CHECK_TMP/tripped" ] || note "site.py reached for xcrun although a stand-in was named"

if [ -n "$problems" ]; then
  printf '%s\n' "$problems" | sed -e '/^$/d' -e "s|$HOME|~|g" | head -n 30
  fail "the page and the files do not fit"
fi
ok "names, sizes, checksums and version on the page are the files'; a wrong package writes nothing; $said"
