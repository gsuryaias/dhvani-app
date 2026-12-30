#!/bin/bash
# The download page says only what is true and asks nothing of anybody: built in every state from a made-up
# package and judged on what comes out, not on the code that made it. No script, form, frame or cookie, nothing
# loaded from elsewhere, links to two hosts and the maker's own pages only, colours that can be read, numbers from
# the files that decide them, "Draft" while the default key is not the right Option key or no repository is named,
# nothing private.
# Prove: fifteen spoils of a copy. Each must be caught by the rule meant for it.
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
for tool in shasum perl plutil; do
  command -v "$tool" >/dev/null 2>&1 || blocked "$tool is missing"
done

# A copy of what site.py reads, so that the default key and the spoils can be set.
reads="scripts/site.py Cargo.toml crates/core/src/contracts.rs assets/models.toml assets/mac/Dhvani-Info.plist
tests/baselines/speech.tsv site/page.html site/site.toml site/card.png site/README.md"
copy_root() { # copy_root <folder>
  local f
  for f in $reads; do
    [ -f "$DHVANI_ROOT/$f" ] || fail "there is no $f"
    mkdir -p "$1/$(dirname "$f")"
    cp "$DHVANI_ROOT/$f" "$1/$f"
  done
}

# set_key <root> right|other: the default key of contracts.rs, written as N8 may write it.
set_key() {
  local body
  if [ "$2" = right ]; then
    body='        KeySpec::Button(if cfg!(windows) { Button::RightControl } else { Button::RightOption })'
  else
    body='        KeySpec::Chord(Chord { mods: Modifiers::default(), key: Key::Space })'
  fi
  BODY=$body perl -0pi -e 's/^impl Default for KeySpec \{\n.*?^\}\n/impl Default for KeySpec {\n    fn default() -> KeySpec {\n$ENV{BODY}\n    }\n}\n/ms or die "no impl\n"' \
    "$1/crates/core/src/contracts.rs" || die "could not set the default key"
}

# site.py is told which program to ask in place of Apple's, which no check may ask. And a tripwire: xcrun in
# PATH notes that it was reached for.
mkdir -p "$CHECK_TMP/bin"
cat >"$CHECK_TMP/bin/stapler" <<'EOF'
#!/bin/bash
printf '%s\n' "$*" >>"$STAPLER_LOG"
[ "$1" = validate ]
EOF
printf '#!/bin/bash\necho "$*" >>"%s"\nexit 99\n' "$CHECK_TMP/tripped" >"$CHECK_TMP/bin/xcrun"
chmod +x "$CHECK_TMP/bin/stapler" "$CHECK_TMP/bin/xcrun"
export PATH="$CHECK_TMP/bin:$PATH" DHVANI_SITE_STAPLER=$CHECK_TMP/bin/stapler STAPLER_LOG=$CHECK_TMP/stapler.log
: >"$STAPLER_LOG"

# A made-up package, in the form scripts/package-mac.sh makes.
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p' "$DHVANI_ROOT/Cargo.toml")
[ -n "$version" ] || die "Cargo.toml names no version"
pkg=$CHECK_TMP/package
mkdir -p "$pkg"
head -c 2812345 /dev/zero >"$pkg/Dhvani-$version.dmg"
head -c 41600000 /dev/zero >"$pkg/Dhvani-$version-source.zip"
(cd "$pkg" && shasum -a 256 "Dhvani-$version.dmg" "Dhvani-$version-source.zip" >SHA256SUMS.txt)

# The judge: reads the facts from the files itself and looks at the page. Prints one "rule: what" for each problem.
cat >"$CHECK_TMP/judge.py" <<'PY'
import decimal, hashlib, plistlib, re, sys, tomllib
from html.parser import HTMLParser
from pathlib import Path

root, package, page_file, config_file, key = map(Path, sys.argv[1:6])
key = str(key)
config = tomllib.loads(config_file.read_text())
page = page_file.read_text()
problems = []
def wrong(rule, what):
    problems.append("%s: %s" % (rule, what))

repo = config.get("repo", "")
windows = config.get("windows", "none")
approved = config.get("mac_approved", False)
page_url = config.get("page_url", "")
maker = config.get("maker", "")
maker_pages = [config[k] for k in ("maker_linkedin", "maker_instagram", "maker_x") if config.get(k)]
draft_due = not repo or key != "right"

# ---- the facts, from the files that decide them
version = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["version"]
def half_up(text):
    return str(decimal.Decimal(text).quantize(decimal.Decimal(1), rounding=decimal.ROUND_HALF_UP))
errors = {}
for line in (root / "tests/baselines/speech.tsv").read_text().splitlines():
    c = line.split("\t")
    if not line.startswith("#") and len(c) > 4 and c[3] == "wer":
        errors[c[0]] = half_up(c[4])
models = tomllib.loads((root / "assets/models.toml").read_text())
fetched = [h["bytes"] for h in models["helper"] if h["kind"] in ("vad", "language-id")]
for language in models["default_languages"]:
    wanted = models["preferred_pack"].get(language)
    packs = [p for p in models["pack"] if p["file"] == wanted] or [p for p in models["pack"] if language in p["languages"]]
    fetched.append(packs[0]["bytes"])
speech_mb = str((sum(fetched) + 500000) // 1000000)
oldest = plistlib.loads((root / "assets/mac/Dhvani-Info.plist").read_bytes())["LSMinimumSystemVersion"]
oldest = re.sub(r"(\.0)+$", "", oldest)
names = ["Dhvani-%s.dmg" % version, "Dhvani-%s-source.zip" % version]
mb = [str(max(1, ((package / n).stat().st_size + 500000) // 1000000)) for n in names]
sums = dict((l.split("  ")[1], l.split("  ")[0]) for l in (package / "SHA256SUMS.txt").read_text().splitlines())

# ---- the page taken apart
VOID = {"meta", "br", "img", "link", "input", "hr", "base", "source"}
class Page(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.tags, self.ids, self.links, self.styles, self.words = [], set(), [], [], []
        self.drawings, self.stack = [], []
        self.drawing = None
        self.draft = []
        self.header_at = None
    def handle_starttag(self, tag, attrs):
        a = {k: (v if v is not None else "") for k, v in attrs}
        self.tags.append((tag, a))
        if "id" in a: self.ids.add(a["id"])
        if tag == "a" and "href" in a: self.links.append(a["href"])
        if "style" in a: self.styles.append(a["style"])
        if tag == "header" and self.header_at is None: self.header_at = len(self.words)
        if tag == "p" and a.get("class") == "draft": self.draft.append(len(self.words))
        if tag == "svg":
            self.drawing = {"attrs": a, "items": []}
            self.drawings.append(self.drawing)
        if self.drawing is not None and tag in ("rect", "text"):
            self.drawing["items"].append((tag, a))
        if tag not in VOID:
            self.stack.append(tag)
    def handle_startendtag(self, tag, attrs):
        self.handle_starttag(tag, attrs)
        if tag not in VOID: self.handle_endtag(tag)
    def handle_endtag(self, tag):
        if tag == "svg": self.drawing = None
        while self.stack:
            if self.stack.pop() == tag: break
    def handle_data(self, data):
        if "style" in self.stack:
            self.styles.append(data)
        elif "svg" not in self.stack and "title" not in self.stack and data.strip():
            self.words.append(data)

p = Page()
p.feed(page)
text = re.sub(r"\s+", " ", " ".join(p.words))
text = re.sub(r" ([.,;:])", r"\1", text)
css = re.sub(r"/\*.*?\*/", "", "\n".join(p.styles), flags=re.S)

# ---- nothing that runs, asks or fetches
for tag, a in p.tags:
    if tag == "script": wrong("script", "a script")
    if tag in ("form", "input", "button", "select", "textarea"): wrong("form", "a <%s>" % tag)
    if tag in ("iframe", "frame", "object", "embed"): wrong("form", "a <%s>" % tag)
    for name, value in a.items():
        if name.startswith("on"): wrong("handler", "%s on <%s>" % (name, tag))
        if name == "ping": wrong("elsewhere", "<%s ping> tells another address about a click" % tag)
        # A link is followed when asked. Every other href, an SVG <image> among them, is fetched by itself.
        if name == "href" and tag != "a" and not value.startswith(("#", "data:")):
            wrong("elsewhere", "<%s href> takes something from elsewhere" % tag)
        if name in ("src", "srcset", "data", "poster", "background") and not value.startswith("data:"):
            wrong("elsewhere", "<%s %s>" % (tag, name))
        if name == "xlink:href" and not value.startswith("#"): wrong("elsewhere", "<%s> takes a drawing from elsewhere" % tag)
    if tag == "link": wrong("elsewhere", "a <link>")
    if tag == "base": wrong("elsewhere", "a <base>")
    if tag == "meta" and a.get("http-equiv", "").lower() in ("set-cookie", "refresh"): wrong("form", "a cookie or a refresh")
for url in re.findall(r"url\(\s*['\"]?([^)'\"]*)", css):
    if not url.startswith(("data:", "#")): wrong("elsewhere", "url() loads something")
if "@import" in css or "@font-face" in css: wrong("elsewhere", "a font or a sheet of its own")
policy = [a.get("content") for t, a in p.tags if t == "meta" and a.get("http-equiv") == "Content-Security-Policy"]
if policy != ["default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; form-action 'none'; base-uri 'none'"]:
    wrong("elsewhere", "the policy line is not the one that forbids everything but its own styles")

# ---- links and places
for href in p.links:
    if href.startswith("#"):
        if href[1:] not in p.ids: wrong("place", "no element has the id of " + href)
    elif not re.match(r"https://(github\.com|apps\.microsoft\.com)/", href) and href not in maker_pages:
        wrong("link", "a link to another host: " + href)
for tag, a in p.tags:
    for name, value in a.items():
        if "://" in value and name not in ("href", "xmlns", "xmlns:xlink"):
            if not (tag == "meta" and name == "content" and page_url and value == page_url + "/card.png"):
                wrong("link", "an address in <%s %s>" % (tag, name))
og = {a["property"]: a.get("content") for t, a in p.tags if t == "meta" and "property" in a}
if page_url:
    if og.get("og:image") != page_url + "/card.png" or not og.get("og:title") or not og.get("og:description"):
        wrong("link", "og:title, og:description and og:image are not right for " + page_url)
elif og:
    wrong("link", "og tags without a page_url")

# ---- drawings
for d in p.drawings:
    a = d["attrs"]
    if a.get("aria-hidden") != "true" and not (a.get("role") == "img" and a.get("aria-label")):
        wrong("drawing", "a drawing with neither a description nor aria-hidden")
if len(p.drawings) < 8: wrong("drawing", "drawings are missing")

# ---- colours, light and dark
def blocks(sheet):
    """(media condition or "", selector, body) for each rule."""
    out, i = [], 0
    while True:
        brace = sheet.find("{", i)
        if brace < 0: return out
        head = sheet[i:brace].strip()
        depth, j = 1, brace + 1
        while depth:
            depth += {"{": 1, "}": -1}.get(sheet[j], 0)
            j += 1
        body = sheet[brace + 1:j - 1]
        if head.startswith("@media"):
            out += [(head, s, b) for _, s, b in blocks(body)]
        else:
            out.append(("", head, body))
        i = j
rules = blocks(css)
def declarations(body):
    return dict((d.split(":", 1)[0].strip(), d.split(":", 1)[1].strip()) for d in body.split(";") if ":" in d)
light, dark = {}, {}
for media, selector, body in rules:
    if selector == ":root":
        chosen = dark if "prefers-color-scheme:dark" in media else light
        chosen.update({k: v for k, v in declarations(body).items() if k.startswith("--")})
dark = {**light, **dark}
def rgb(value, variables, under=None):
    value = re.sub(r"var\((--[\w-]+)\)", lambda m: variables.get(m.group(1), "?"), value.strip())
    m = re.match(r"#([0-9a-fA-F]{6}|[0-9a-fA-F]{3})$", value)
    if m:
        h = m.group(1)
        if len(h) == 3: h = "".join(c * 2 for c in h)
        return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))
    m = re.match(r"rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?\)$", value)
    if m and under:
        alpha = float(m.group(4) or 1)
        return tuple(round(float(m.group(i + 1)) * alpha + under[i] * (1 - alpha)) for i in range(3))
    return None
def ratio(a, b):
    def lum(c):
        x = [v / 255 for v in c]
        x = [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4 for v in x]
        return 0.2126 * x[0] + 0.7152 * x[1] + 0.0722 * x[2]
    hi, lo = sorted((lum(a), lum(b)), reverse=True)
    return (hi + 0.05) / (lo + 0.05)
def readable(where, theme, fg, bg):
    variables = light if theme == "light" else dark
    under = rgb(bg, variables)
    over = rgb(fg, variables, under)
    if under is None or over is None:
        wrong("contrast", "%s has a colour this check cannot read (%s on %s)" % (where, fg, bg))
    elif ratio(over, under) < 4.5:
        wrong("contrast", "%s in %s: %s on %s is %.1f to 1" % (where, theme, fg, bg, ratio(over, under)))
# What sits on something other than the page's own ground, without saying so in its own rule.
sits_on = {"figcaption": "var(--band)"}
for theme in ("light", "dark"):
    colours = {}
    for media, selector, body in rules:
        if "prefers-color-scheme:dark" in media and theme == "light": continue
        d = declarations(body)
        for one in selector.split(","):
            entry = colours.setdefault(one.strip(), {})
            if "color" in d: entry["fg"] = d["color"]
            for name in ("background", "background-color"):
                if name in d and not d[name].startswith("none"): entry["bg"] = d[name]
    for selector, entry in colours.items():
        if "fg" in entry and selector != ":root":
            readable(selector, theme, entry["fg"], entry.get("bg", sits_on.get(selector, "var(--ground)")))
    for d in p.drawings:
        behind = "var(--band)" if d["attrs"].get("class") == "kb" else "var(--ground)"
        rects = []
        for tag, a in d["items"]:
            if tag == "rect":
                rects.append(a)
                continue
            x, y = float(a.get("x", 0)), float(a.get("y", 0))
            bg = behind
            for r in rects:
                rx, ry = float(r.get("x", 0)), float(r.get("y", 0))
                if r.get("fill", "none") != "none" and rx <= x <= rx + float(r["width"]) and ry <= y <= ry + float(r["height"]):
                    bg = r["fill"]
            readable("a label in a drawing", theme, a.get("fill", "#000000"), bg)

# ---- the numbers
def expect(rule, pattern, value, what):
    m = re.search(pattern, text)
    if not m or list(m.groups()) != value:
        wrong(rule, "%s: the page says %s, the files say %s" % (what, m.groups() if m else "nothing", value))
expect("numbers", r"words in 100 came out wrong: English (\S+) Telugu (\S+) Hindi (\S+)",
       [errors["fleurs-en"], errors["fleurs-te"], errors["fleurs-hi"]], "word errors")
expect("numbers", r"mixed into Telugu it was about (\d+)\.", [errors["cs-tel"]], "mixed speech")
expect("numbers", r"speech files: (\d+) MB for all three languages", [speech_mb], "size of the speech files")
expect("numbers", r"and macOS ([\d.]+) or later\. About This Mac", [oldest], "oldest macOS")
expect("numbers", r"Dhvani ([\d.]+), (\d+) MB", [version, mb[0]], "version and size at the button")
expect("numbers", r"%s for Mac, (\d+) MB ([0-9a-f]{64})" % re.escape(names[0]), [mb[0], sums[names[0]]], "the image")
expect("numbers", r"%s the source, (\d+) MB ([0-9a-f]{64})" % re.escape(names[1]), [mb[1], sums[names[1]]], "the source")
# The page's sentences about macOS 13 and 14 are fixed words, written for an app that runs from 13 on.
if oldest != "13":
    wrong("numbers", "the sentences on macOS 13 and 14 were written for an oldest macOS of 13; the property list says " + oldest)

# ---- the sentences that must be there, or must not
def must(rule, sentence, here=True):
    if (sentence in text) != here:
        wrong(rule, ("missing: " if here else "there, but must not be: ") + sentence)
must("sentence", "In recordings of people reading aloud, with the language already chosen")
must("sentence", "Very short sentences are the hardest.")
must("sentence", "For a Mac with an Apple chip (M1 or later) and macOS")
must("sentence", "On macOS 27.3 or later you choose the apps Dhvani may type into")
must("sentence", "So far it has been tried on macOS 27.3 only.")
device = "computer" if windows == "store" else "Mac"
must("sentence", "Your %s turns the sound into words itself." % device)
must("sentence", "The microphone is on while you hold the key, and after a double-tap until you press the key again.")
must("sentence", "So it is on for a moment too when you use that key for something else, such as typing é.")
must("sentence", "The parrot shows when it is on.")
# A recording also runs when the key is used with another one, so this would promise too much.
must("sentence", "only while you dictate", False)
must("sentence", "each is usually written in its own letters.")
must("sentence", "The sound is kept in memory meanwhile and is never saved.")
must("sentence", "Dhvani goes online for one thing")
must("sentence", "తెలుగులో మాట్లాడండి, తెలుగులోనే రాస్తుంది.")
must("sentence", "हिंदी में बोलिए, हिंदी में लिखा मिलेगा।")
must("sentence", "macOS stops it the first time.", not approved)
must("sentence", "Press Done, not Move to Trash.", not approved)
must("sentence", "press Open Anyway.", not approved)
must("sentence", "macOS will stop it once more", not approved)
must("sentence", "macOS asks once whether you are sure. Press Open.", approved)
must("windows", "Windows: not yet. It is being built and has not run on a Windows PC. When it is ready, you will find it here.",
     windows == "none")
must("windows", "Windows: not yet. A few people are trying it now.", windows == "testing")
must("windows", "Get it for Windows", windows == "store")
must("windows", "On Windows, the right Ctrl key", windows == "store")
if windows == "store" and config.get("store_url") not in p.links:
    wrong("windows", "no link to the Microsoft Store")
must("sentence", "I am %s, an" % maker if maker else "IAS officer", bool(maker))
must("sentence", "Made by %s." % maker if maker else "Made by", bool(maker))
for address in maker_pages:
    if address not in p.links: wrong("link", "no link to the maker's own page")

# ---- links that belong to the repository
base = repo + "/blob/v" + version + "/"
due = [repo + "/releases/download/v%s/%s" % (version, n) for n in names] + [
    base + "LICENSE", base + "THIRD-PARTY.md", base + "CHANGELOG.md", repo + "/releases", repo + "/issues"]
if repo:
    for address in due:
        if address not in p.links: wrong("link", "no link to " + address)
else:
    for href in p.links:
        if href.startswith("https://github.com/") and href != "https://github.com/dkaraush/tinyasr":
            wrong("link", "a link into a repository although none is named")
if "https://github.com/dkaraush/tinyasr" not in p.links: wrong("link", "no link to TinyASR")

# ---- Draft
shown = bool(p.draft) and re.search(r'<p class="draft">Draft</p>', page) is not None
if shown != draft_due:
    wrong("draft", "Draft is %s, although the repository is %s and the default key is %s"
          % ("shown" if shown else "missing", "named" if repo else "not named", "right Option" if key == "right" else "another"))
if shown and (p.header_at is None or p.draft[0] > p.header_at):
    wrong("draft", "Draft is not at the top")

print("\n".join(problems))
PY

judge() { # judge <root> <page> <config> <right|other>
  "$python" -B "$CHECK_TMP/judge.py" "$1" "$pkg" "$2" "$3" "$4" || die "the judge broke"
}

# config <file> <approved> <windows> <repo> <page_url> <maker>
config() {
  local store=""
  [ "$3" = store ] && store=https://apps.microsoft.com/detail/made-up
  printf 'mac_approved = %s\nwindows = "%s"\nrepo = "%s"\npage_url = "%s"\nstore_url = "%s"\nmaker = "%s"\n' \
    "$2" "$3" "$4" "$5" "$store" "$6" >"$1"
  [ -z "$6" ] || printf 'maker_linkedin = "%s"\nmaker_instagram = "%s"\nmaker_x = "%s"\n' \
    https://www.linkedin.com/in/made-up/ https://www.instagram.com/made.up/ https://x.com/made_up >>"$1"
}

build() { # build <root> <config> <out>: the page as site.py makes it
  "$python" -B "$1/scripts/site.py" --package "$pkg" --config "$2" --out "$3" >"$CHECK_TMP/site.out" 2>&1
}

repo_name=https://github.com/made-up-account/dhvani

# nothing private in <folder>: private-scan.pl with this Mac's own names, as scripts/package-mac.sh runs it.
scan() {
  (cd "$1" && find . -type f -print0 | perl -0pe 's{^\./}{}') >"$CHECK_TMP/scan.names"
  local ident name address
  ident=$(git -C "$DHVANI_ROOT" var GIT_AUTHOR_IDENT 2>/dev/null || true)
  name=${ident%% <*}
  address=${ident#*<}
  address=${address%%>*}
  [ -n "$ident" ] || name="" address=""
  SCAN_PACKAGE=1 SCAN_HOME=$HOME SCAN_USER=$(id -un) \
    SCAN_HOSTS=$(scutil --get ComputerName 2>/dev/null || true; scutil --get LocalHostName 2>/dev/null || true) \
    SCAN_GIT_NAME=$name SCAN_GIT_EMAIL=$address \
    perl "$DHVANI_CHECKS/private-scan.pl" "$1" <"$CHECK_TMP/scan.names" || die "the search for private things failed"
}

if breaking; then
  # spoil <name> <rule> <approved> <windows> <repo> <key> <file in the copy> <perl that changes it>
  caught=0
  missed=""
  total=0
  spoil() {
    local name=$1 rule=$2 root out found
    total=$((total + 1))
    root=$CHECK_TMP/spoil-$total
    out=$root/out
    copy_root "$root"
    set_key "$root" "$6"
    cp "$root/$7" "$CHECK_TMP/before"
    perl -0pi -e "$8" "$root/$7" || die "could not spoil: $name"
    cmp -s "$CHECK_TMP/before" "$root/$7" && die "the spoil changed nothing: $name"
    config "$root/config.toml" "$3" "$4" "$5" "" ""
    if ! build "$root" "$root/config.toml" "$out"; then
      cat "$CHECK_TMP/site.out" >&2
      die "site.py refused the spoiled copy, so nothing was judged: $name"
    fi
    if [ "$rule" = private ]; then
      found=$(scan "$out")
      [ -z "$found" ] || found="private: $found"
    else
      found=$(judge "$root" "$out/index.html" "$root/config.toml" "$6")
    fi
    if printf '%s\n' "$found" | grep -q "^$rule:"; then
      caught=$((caught + 1))
      echo "caught: $name ($(printf '%s\n' "$found" | grep -m 1 "^$rule:" | cut -c 1-150))"
    else
      missed="$missed [$name]"
    fi
  }
  spoil "a script" script false none "$repo_name" right site/page.html \
    's{</body>}{<script>1</script></body>}'
  spoil "an onclick" handler false none "$repo_name" right site/page.html \
    's{<p class="name">}{<p class="name" onclick="go()">}'
  spoil "a font from another site" elsewhere false none "$repo_name" right site/page.html \
    's{</style>}{\@font-face{font-family:x;src:url(https://fonts.example.com/x.woff2)}</style>}'
  spoil "a link to another host" link false none "$repo_name" right site/page.html \
    's{</footer>}{<a href="https://example.com/">x</a></footer>}'
  spoil "a dead #place" place false none "$repo_name" right site/page.html \
    's{href="#install"}{href="#nowhere"}'
  spoil "a drawing with neither" drawing false none "$repo_name" right site/page.html \
    's{ aria-hidden="true"><path d="M12 22}{><path d="M12 22}; s{(<svg class="thread"[^>]*?) aria-hidden="true"}{$1}'
  spoil "pale grey text" contrast false none "$repo_name" right site/page.html \
    's{</style>}{.small{color:#b9ada0}</style>}'
  spoil "5 words in 100" numbers false none "$repo_name" right site/page.html \
    's{\{\{wer_en\}\}}{5}'
  spoil "no Windows sentence" windows false none "$repo_name" right site/page.html \
    's{<!--only:windows-none-->.*?<!--/only-->}{}s'
  spoil "a home folder" private false none "$repo_name" right site/page.html \
    's{</footer>}{<p>/Us''ers/somebody/x</p></footer>}'
  spoil "no Draft while the default key is another" draft false none "$repo_name" other scripts/site.py \
    's{if not mac_default_is_right_option}{if False and not mac_default_is_right_option}'
  spoil "a picture of another host's in a drawing" elsewhere false none "$repo_name" right site/page.html \
    's{</footer>}{<svg aria-hidden="true"><image href="https://example.com/x.png"/></svg></footer>}'
  spoil "a ping on a link" elsewhere false none "$repo_name" right site/page.html \
    's{<a class="get"}{<a ping="https://example.com/p" class="get"}'
  spoil "only while you dictate" sentence false none "$repo_name" right site/page.html \
    's{The parrot shows when it is on\.}{The parrot shows when it is on. The microphone is on only while you dictate.}'
  spoil "an oldest macOS the sentences were not written for" numbers false none "$repo_name" right \
    assets/mac/Dhvani-Info.plist 's{<string>13\.0</string>}{<string>14.0</string>}'
  [ ! -e "$CHECK_TMP/tripped" ] || die "site.py reached for xcrun although a stand-in was named"
  if [ "$caught" = "$total" ] && [ "$total" = 15 ]; then
    fail "every one of the $total spoils was caught"
  fi
  echo "prove: only $caught of $total spoils were caught:$missed"
  exit 0
fi

# Every state the page can be in, from one copy.
root=$CHECK_TMP/root
copy_root "$root"
pages=$CHECK_TMP/pages
mkdir -p "$pages"
states=0
problems=""
one() { # one <label> <key> <approved> <windows> <repo> <page_url> <maker>
  local label=$1 key=$2 out found
  shift 2
  set_key "$root" "$key"
  config "$CHECK_TMP/config.toml" "$@"
  out=$pages/$states
  states=$((states + 1))
  if ! build "$root" "$CHECK_TMP/config.toml" "$out"; then
    cat "$CHECK_TMP/site.out" >&2
    fail "site.py made no page: $label"
  fi
  found=$(judge "$root" "$out/index.html" "$CHECK_TMP/config.toml" "$key")
  if [ -n "$found" ]; then
    problems=$(printf '%s\n%s' "$problems" "$(printf '%s\n' "$found" | sed "s/^/[$label] /")")
  fi
}
for approved in false true; do
  for windows in none testing store; do
    for repo in "" "$repo_name"; do
      for key in right other; do
        one "approved=$approved windows=$windows repo=$([ -n "$repo" ] && echo named || echo none) key=$key" \
          "$key" "$approved" "$windows" "$repo" "" ""
      done
    done
  done
done
one "a page address and a maker" right false none "$repo_name" https://made-up-account.github.io "Some One"
grep -q '^validate ' "$STAPLER_LOG" || fail "site.py did not ask the stand-in about mac_approved"
# And as site.toml says today, with the key as it is today.
cp "$DHVANI_ROOT/crates/core/src/contracts.rs" "$root/crates/core/src/contracts.rs"
key=other
# Read here by itself: the Mac's default names RightOption and no chord. If N8 writes it in a form that site.py
# does not know, the page would stay a draft for good, so that fails here and site.py gets a line.
default=$(awk '/^impl Default for KeySpec/,/^}/' "$root/crates/core/src/contracts.rs" | sed 's|//.*||')
if printf '%s' "$default" | grep -q RightOption && ! printf '%s' "$default" | grep -q Chord; then
  key=right
  "$python" -B -c 'import sys, importlib.util
spec = importlib.util.spec_from_file_location("site_py", sys.argv[1]); m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
sys.exit(0 if m.mac_default_is_right_option(open(sys.argv[2]).read()) else 3)' \
    "$root/scripts/site.py" "$root/crates/core/src/contracts.rs" ||
    fail "contracts.rs names the right Option key, but not in a form site.py reads (RIGHT_OPTION_FORMS): a draft for good"
fi
build "$root" "$root/site/site.toml" "$CHECK_TMP/today" ||
  { cat "$CHECK_TMP/site.out" >&2; fail "site.py makes no page from site.toml as it is"; }
found=$(judge "$root" "$CHECK_TMP/today/index.html" "$root/site/site.toml" "$key")
[ -z "$found" ] || problems=$(printf '%s\n%s' "$problems" "$(printf '%s\n' "$found" | sed 's/^/[site.toml] /')")
states=$((states + 1))

# What the default key may look like in contracts.rs, and what counts as the right Option key.
"$python" -B - "$root/scripts/site.py" <<'PY' || fail "site.py reads the default key wrongly"
import importlib.util, sys
spec = importlib.util.spec_from_file_location("site_py", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
def impl(body):
    return "pub enum KeySpec {}\n/// RightOption\nimpl Default for KeySpec {\n    fn default() -> KeySpec {\n%s\n    }\n}\n" % body
B = "KeySpec::Button(Button::%s)"
either = "KeySpec::Button(if %s { Button::%s } else { Button::%s })"
cases = [
    (True, B % "RightOption"),
    (True, either % ("cfg!(windows)", "RightControl", "RightOption")),
    # As rustfmt breaks it.
    (True, "KeySpec::Button(if cfg!(windows) {\n            Button::RightControl\n        } else {\n"
           "            Button::RightOption\n        })"),
    (True, "if cfg!(windows) { %s } else { %s }" % (B % "RightControl", B % "RightOption")),
    # Negated: these give the Mac the right Control key.
    (False, either % ("!cfg!(windows)", "RightControl", "RightOption")),
    (False, either % ("cfg!(not(windows))", "RightControl", "RightOption")),
    (False, "if !cfg!(windows) { %s } else { %s }" % (B % "RightControl", B % "RightOption")),
    # These mean the right thing, but are not forms that were taught to it.
    (False, either % ("!cfg!(windows)", "RightOption", "RightControl")),
    (False, either % ('cfg!(target_os = "macos")', "RightOption", "RightControl")),
    (False, either % ("cfg!(windows)", "RightOption", "RightControl")),
    (False, "let _ = Button::RightOption; " + B % "RightControl"),
    (False, B % "RightControl"),
    (False, B % "Fn"),
    (False, "KeySpec::Chord(Chord { key: Key::Space }) // RightOption"),
    (False, "something_else()"),
]
bad = [body for want, body in cases if m.mac_default_is_right_option(impl(body)) != want]
if m.mac_default_is_right_option("fn nothing() {}"):
    bad.append("a file without the impl")
for body in bad:
    print("read wrongly: " + body)
sys.exit(1 if bad else 0)
PY

# The command that asks Apple when no stand-in is named, seen without starting anything.
"$python" -B - "$root/scripts/site.py" <<'PY' || fail "site.py does not ask stapler as it should"
import importlib.util, os, subprocess, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location("site_py", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
asked = []
m.subprocess.run = lambda command, **more: asked.append(command) or subprocess.CompletedProcess(command, 0)
os.environ.pop("DHVANI_SITE_STAPLER", None)
m.apple_accepts(Path("x.dmg"))
os.environ["DHVANI_SITE_STAPLER"] = "stand-in"
m.apple_accepts(Path("x.dmg"))
if asked != [["xcrun", "stapler", "validate", "x.dmg"], ["stand-in", "validate", "x.dmg"]]:
    sys.exit("asked: %r" % asked)
PY
[ ! -e "$CHECK_TMP/tripped" ] || fail "site.py reached for xcrun although a stand-in was named"

# Nothing private on any page, nor in what is in site/.
found=$(scan "$pages")
[ -z "$found" ] || problems=$(printf '%s\nprivate: %s' "$problems" "$found")
# The maker is the one name the owner may put on the real page, so that one sentence is taken out before the scan.
"$python" -B -c 'import html, sys, tomllib
from pathlib import Path
maker = tomllib.loads(Path(sys.argv[1]).read_text()).get("maker", "")
page = Path(sys.argv[2])
if maker:
    text = page.read_text().replace("I am %s," % html.escape(maker), "")
    page.write_text(text.replace(">%s</a>." % html.escape(maker), ""))' \
  "$root/site/site.toml" "$CHECK_TMP/today/index.html"
found=$(scan "$CHECK_TMP/today")
[ -z "$found" ] || problems=$(printf '%s\nprivate: site.toml: %s' "$problems" "$found")
mkdir -p "$CHECK_TMP/sources/site"
cp "$DHVANI_ROOT"/site/{page.html,README.md,card.png} "$CHECK_TMP/sources/site/"
cp "$DHVANI_ROOT/scripts/site.py" "$CHECK_TMP/sources/"
found=$(scan "$CHECK_TMP/sources")
[ -z "$found" ] || problems=$(printf '%s\nprivate: %s' "$problems" "$found")

if [ -n "$problems" ]; then
  printf '%s\n' "$problems" | sed '/^$/d' | head -n 40
  fail "the page is not right in $(printf '%s\n' "$problems" | sed '/^$/d' | wc -l | tr -d ' ') places"
fi
metric states "$states"
ok "$states states of the page: nothing runs or loads, two hosts only, colours readable, numbers from the files"
