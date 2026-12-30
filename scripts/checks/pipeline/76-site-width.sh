#!/bin/bash
# The download page fits: drawn without a window at 320, 390, 860 and 1280 px, also with text twice as large,
# nothing sticks out sideways, no text and not the highlighted key is cut off by its box, the note stays in the
# drawing's row, no word of the install steps breaks, and the download button is in the first screen at
# 1280x800, 390x844 and 320x640. It measures a copy without the policy line, which would stop the measuring script.
# Prove: a table 700 px wide; the policy line left in; a block 900 px high above the button; the first drawing at
# a fixed height; the drawings' row at a fixed height; the steps never stacked. Each must be caught.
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

# A browser that draws without a window. DHVANI_HEADLESS names another one.
browser=${DHVANI_HEADLESS:-}
if [ -z "$browser" ]; then
  browser=$(ls -d "$HOME"/Library/Caches/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-*/chrome-headless-shell 2>/dev/null |
    sort -V | tail -n 1 || true)
fi
[ -n "$browser" ] && [ -x "$browser" ] || blocked "no headless browser (Playwright's chrome-headless-shell is not there)"

version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([^"]*\)".*/\1/p' "$DHVANI_ROOT/Cargo.toml")
[ -n "$version" ] || die "Cargo.toml names no version"
pkg=$CHECK_TMP/package
mkdir -p "$pkg"
head -c 2812345 /dev/zero >"$pkg/Dhvani-$version.dmg"
head -c 41600000 /dev/zero >"$pkg/Dhvani-$version-source.zip"
(cd "$pkg" && shasum -a 256 "Dhvani-$version.dmg" "Dhvani-$version-source.zip" >SHA256SUMS.txt) ||
  blocked "shasum is missing"

# The stand-in that site.py is told to ask instead of Apple, so that the approved page can be built. And a
# tripwire: xcrun in PATH notes that it was reached for, which nothing here may do.
mkdir -p "$CHECK_TMP/bin"
printf '#!/bin/bash\n[ "$1" = validate ]\n' >"$CHECK_TMP/bin/stapler"
printf '#!/bin/bash\necho "$*" >>"%s"\nexit 99\n' "$CHECK_TMP/tripped" >"$CHECK_TMP/bin/xcrun"
chmod +x "$CHECK_TMP/bin/stapler" "$CHECK_TMP/bin/xcrun"
export PATH="$CHECK_TMP/bin:$PATH" DHVANI_SITE_STAPLER=$CHECK_TMP/bin/stapler

# The page as site.toml says it today, and the fullest it can be.
printf 'mac_approved = true\nwindows = "store"\nrepo = "https://github.com/made-up-account/dhvani"\n' >"$CHECK_TMP/full.toml"
printf 'page_url = ""\nstore_url = "https://apps.microsoft.com/detail/made-up"\nmaker = "Some One"\nmaker_linkedin = "https://www.linkedin.com/in/made-up/"\nmaker_instagram = "https://www.instagram.com/made.up/"\nmaker_x = "https://x.com/made_up"\n' >>"$CHECK_TMP/full.toml"
for page in today full; do
  config=$CHECK_TMP/full.toml
  [ "$page" = full ] || config=$DHVANI_ROOT/site/site.toml
  "$python" -B "$DHVANI_ROOT/scripts/site.py" --package "$pkg" --config "$config" --out "$CHECK_TMP/$page" \
    >"$CHECK_TMP/site.out" 2>&1 || { cat "$CHECK_TMP/site.out" >&2; fail "site.py made no page ($page)"; }
done
# The same without the line "Draft", as it will be once it is not one: the line takes room at the top.
mkdir -p "$CHECK_TMP/final"
sed 's|<p class="draft">Draft</p>||' "$CHECK_TMP/full/index.html" >"$CHECK_TMP/final/index.html"

[ ! -e "$CHECK_TMP/tripped" ] || fail "site.py reached for xcrun although a stand-in was named"

# The measuring script: one line in the page, which --dump-dom prints.
cat >"$CHECK_TMP/measure.js" <<'EOF'
<script>
window.addEventListener("load", function () {
  var wide = innerWidth, out = [], words = function (e) {
    return Array.prototype.some.call(e.childNodes, function (n) { return n.nodeType === 3 && n.textContent.trim(); });
  };
  Array.prototype.forEach.call(document.body.querySelectorAll("*"), function (e) {
    if (e.closest("svg") && !e.matches("svg.shot")) return;
    if (e.id === "measured" || !(words(e) || e.matches(".get, table, .note, svg.shot"))) return;
    var r = e.getBoundingClientRect();
    if ((r.width === 0 && r.height === 0) || (r.left >= -0.5 && r.right <= wide + 0.5)) return;
    out.push(e.tagName.toLowerCase() + "." + e.getAttribute("class") + " " + Math.round(r.left) + " to " + Math.round(r.right));
  });
  // What an ancestor that hides its overflow leaves of a rectangle: all of it, or not.
  var cut = [], hidden = function (r, from) {
    for (var a = from; a && a !== document.body; a = a.parentElement) {
      var style = getComputedStyle(a);
      if (style.overflowX === "visible" && style.overflowY === "visible") continue;
      var b = a.getBoundingClientRect();
      if (r.top < b.top - 2 || r.bottom > b.bottom + 2 || r.left < b.left - 2 || r.right > b.right + 2) return true;
    }
    return false;
  };
  var broken = [], walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT), node;
  while ((node = walker.nextNode())) {
    var parent = node.parentElement, pattern = /\S+/g, word;
    if (parent.closest("svg, script, style, pre#measured")) continue;
    while ((word = pattern.exec(node.textContent))) {
      var range = document.createRange(), tops = [];
      range.setStart(node, word.index);
      range.setEnd(node, word.index + word[0].length);
      Array.prototype.forEach.call(range.getClientRects(), function (r) {
        if (!r.width) return;
        if (!tops.some(function (t) { return Math.abs(t - r.top) < 4; })) tops.push(r.top);
        if (hidden(r, parent)) cut.push(word[0]);
      });
      if (tops.length > 1 && parent.closest(".steps")) broken.push(word[0]);
    }
  }
  // The key that is held, drawn in the parrot's yellow, right of the space bar.
  var keys = document.querySelectorAll('.kb [fill="#e2a32b"]');
  if (!keys.length) cut.push("there is no highlighted key");
  Array.prototype.forEach.call(keys, function (e) {
    var r = e.getBoundingClientRect();
    if (r.height && hidden(r, e.closest("svg").parentElement)) cut.push("the highlighted key");
  });
  var row = document.querySelector(".strip"), note = document.querySelector(".strip .note"), hangs = "";
  if (row && note) {
    var by = note.getBoundingClientRect().bottom - row.getBoundingClientRect().bottom;
    if (by > 1) hangs = "the note hangs " + Math.round(by) + " px below the drawing's row";
  }
  var button = document.querySelector(".get"), box = button && button.getBoundingClientRect();
  var line = document.createElement("pre");
  var list = function (of) { return of.slice(0, 4).join("; ").replace(/\|/g, "/"); };
  line.id = "measured";
  line.textContent = "MEASURED wide=" + wide + " high=" + innerHeight + " scroll=" + document.documentElement.scrollWidth +
    " button=" + (box ? Math.round(box.top) + "," + Math.round(box.bottom + 5) : "none") +
    " |out=" + list(out) + "|cut=" + list(cut) + "|hangs=" + hangs + "|broken=" + list(broken) + "|";
  document.body.appendChild(line);
});
</script>
EOF

# look <page> <width> <height> <text size in %> <keep the policy line: yes|no>: prints the MEASURED line, or nothing.
look() {
  local folder copy
  folder=$(mktemp -d "$CHECK_TMP/drawing.XXXXXX")
  copy=$folder/page.html
  if [ "$5" = yes ]; then cp "$1" "$copy"; else sed 's/<meta http-equiv="Content-Security-Policy"[^>]*>//' "$1" >"$copy"; fi
  { printf '<style>html{font-size:%s%%}</style>' "$4"; cat "$CHECK_TMP/measure.js"; } >>"$copy"
  "$browser" --headless --disable-gpu --hide-scrollbars --no-first-run --disable-background-networking \
    --disable-component-update --disable-sync --no-pings --host-resolver-rules="MAP * ~NOTFOUND" \
    --user-data-dir="$folder/profile" --window-size="$2,$3" --dump-dom "file://$copy" 2>"$CHECK_TMP/browser.err" |
    sed -n 's/.*<pre id="measured">\(MEASURED [^<]*\)<.*/\1/p' | head -n 1
}

value() { printf '%s' "$1" | sed -n "s/.* $2=\([^ ]*\).*/\1/p"; }
listed() { printf '%s' "$1" | sed -n "s/.*|$2=\([^|]*\)|.*/\1/p"; }

# fits <page> <width> <keep the policy line>: prints what sticks out, is cut off or breaks, at both text sizes.
fits() {
  local size got scroll found
  for size in 100 200; do
    got=$(look "$1" "$2" 800 "$size" "$3")
    if [ -z "$got" ]; then
      echo "$2 px: no width came back"
      continue
    fi
    [ "$(value "$got" wide)" = "$2" ] || echo "$2 px: the browser drew $(value "$got" wide) px wide"
    scroll=$(value "$got" scroll)
    [ "$scroll" -le "$2" ] || echo "$2 px, text at $size%: sideways: the page is $scroll px wide"
    found=$(listed "$got" out)
    [ -z "$found" ] || echo "$2 px, text at $size%: sticks out sideways: $found"
    found=$(listed "$got" cut)
    [ -z "$found" ] || echo "$2 px, text at $size%: cut off by its box: $found"
    found=$(listed "$got" hangs)
    [ -z "$found" ] || echo "$2 px, text at $size%: $found"
    found=$(listed "$got" broken)
    [ -z "$found" ] || echo "$2 px, text at $size%: a word of the steps breaks inside: $found"
  done
}

# first <page> <width> <height> <keep the policy line>: prints why the button is not in the first screen.
first() {
  local got button top bottom
  got=$(look "$1" "$2" "$3" 100 "$4")
  if [ -z "$got" ]; then
    echo "${2}x$3: no width came back"
    return 0
  fi
  [ "$(value "$got" wide)x$(value "$got" high)" = "${2}x$3" ] ||
    echo "${2}x$3: the browser drew $(value "$got" wide)x$(value "$got" high)"
  button=$(value "$got" button)
  if [ "$button" = none ]; then
    echo "${2}x$3: there is no button"
    return 0
  fi
  top=${button%,*}
  bottom=${button#*,}
  [ "$top" -ge 0 ] && [ "$bottom" -le "$3" ] ||
    echo "${2}x$3: the button is not in the first screen (from $top to $bottom of $3)"
}

measure() { # measure <page> <keep the policy line: yes|no>
  local width
  for width in 320 390 860 1280; do fits "$1" "$width" "$2"; done
  first "$1" 1280 800 "$2"
  first "$1" 390 844 "$2"
  first "$1" 320 640 "$2"
}

if breaking; then
  caught=0
  total=0
  missed=""
  # spoil <name> <what must be said> <keep the policy line> <perl that changes the page>
  spoil() {
    local name=$1 want=$2 copy found
    total=$((total + 1))
    copy=$CHECK_TMP/spoiled-$total.html
    cp "$CHECK_TMP/today/index.html" "$copy"
    if [ -n "$4" ]; then
      perl -0pi -e "$4" "$copy" || die "could not spoil: $name"
      cmp -s "$CHECK_TMP/today/index.html" "$copy" && die "the spoil changed nothing: $name"
    fi
    found=$(measure "$copy" "$3")
    if printf '%s\n' "$found" | grep -q -e "$want"; then
      caught=$((caught + 1))
      echo "caught: $name ($(printf '%s\n' "$found" | grep -m 1 -e "$want" | cut -c 1-150))"
    else
      missed="$missed [$name: ${found:-nothing}]"
    fi
  }
  spoil "a table 700 px wide" 'sideways' no 's{<main>}{<main><table style="width:700px"><tr><td>x</td></tr></table>}'
  spoil "the policy line left in" 'no width came back' yes ''
  spoil "a block 900 px high above the button" 'not in the first screen' no \
    's{<div id="get">}{<div id="get"><div style="height:900px"></div>}'
  spoil "the first drawing at a fixed height" 'cut off by its box: .*the highlighted key' no \
    's{(\.strip figure:first-child\{padding-bottom:0)\}}{$1;height:338px\}}'
  spoil "the drawings' row at a fixed height" 'the note hangs' no 's{min-height:322px}{height:322px}'
  spoil "the steps never stacked" 'breaks inside' no 's{max-width:8\.5em}{max-width:1em}'
  if [ "$caught" = "$total" ] && [ "$total" = 6 ]; then
    fail "every one of the $total spoils was caught"
  fi
  echo "prove: only $caught of $total spoils were caught:$missed"
  exit 0
fi

problems=""
for page in today full final; do
  found=$(measure "$CHECK_TMP/$page/index.html" no)
  [ -z "$found" ] || problems=$(printf '%s\n%s' "$problems" "$(printf '%s\n' "$found" | sed "s/^/$page: /")")
done
if [ -n "$problems" ]; then
  printf '%s\n' "$problems" | sed '/^$/d' | head -n 30
  fail "the page does not fit"
fi
metric drawings "$(ls -d "$CHECK_TMP"/drawing.* | wc -l | tr -d ' ')"
ok "nothing sticks out or is cut off at 320, 390, 860 or 1280 px, also with doubled text; the button is in the first screen"
