#!/usr/bin/env python3
"""Fills site/page.html with what is true of the files that are given out, and writes target/site/.

    scripts/site.py [--package <folder>] [--config <file>] [--out <folder>]
    scripts/site.py live [the same three]      after publishing: fetch the page and every link and compare

Every number on the page comes from the file that decides it: the version from Cargo.toml, the word errors from
tests/baselines/speech.tsv, the size of the speech files from assets/models.toml, the oldest macOS from the
property list, and names, sizes and checksums from the packaged files, which must agree with SHA256SUMS.txt.
Nothing is typed by hand, and when something is missing or does not agree, nothing is written.

`build` never talks to anybody, except that `mac_approved = true` asks Apple through `xcrun stapler validate`.
The checks name a stand-in for that tool in DHVANI_SITE_STAPLER; with it set, target/site/ is not written.
`live` is the only part that uses the internet; no check calls it against a real address.

Exit codes: 0 made, 1 refused or wrong, 2 used wrongly, 77 cannot be done here.
"""

import sys

if sys.version_info < (3, 11):
    print("site: blocked: needs Python 3.11 or later, for tomllib (Homebrew's python3 has it)", file=sys.stderr)
    sys.exit(77)

import argparse
import decimal
import hashlib
import html
import http.client
import os
import plistlib
import re
import subprocess
import tempfile
import time
import tomllib
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parent.parent
TITLE = "Dhvani: say it, and it is typed"
DESCRIPTION = ("Dhvani writes what you say where your cursor is, in English, Telugu and Hindi. "
               "Your voice stays on your {device}.")
# The maker's own pages: the line in site.toml, its name, what the address looks like. Each is shown as a small drawing.
MAKER_PAGES = (("maker_linkedin", "LinkedIn", r"https://www\.linkedin\.com/in/[A-Za-z0-9-]+/?"),
               ("maker_x", "X", r"https://x\.com/[A-Za-z0-9_]+"),
               ("maker_instagram", "Instagram", r"https://www\.instagram\.com/[A-Za-z0-9._]+/?"))
# X's sign is the path of Simple Icons (CC0). The other two are drawn here.
MAKER_SIGNS = {
    "LinkedIn": '<g fill="currentColor"><circle cx="5" cy="4.6" r="2.4"/><path d="M3 9h4v12H3zM9.600 9h3.800v1.700c.7-1.200 2.100-2 3.900-2 '
                '3.500 0 4.700 2.200 4.700 5.500V21h-4v-6.100c0-1.700-.5-2.800-2.100-2.800-1.600 0-2.300 1.100-2.300 2.900v6h-4z"/></g>',
    "X": '<path fill="currentColor" d="M18.901 1.153h3.680l-8.040 9.190L24 22.846h-7.406l-5.800-7.584-6.638 7.584H.474l8.600-9.830'
         'L0 1.154h7.594l5.243 6.932ZM17.610 20.644h2.039L6.486 3.240H4.298Z"/>',
    "Instagram": '<g fill="none" stroke="currentColor" stroke-width="2.2"><rect x="2" y="2" width="20" height="20" rx="6"/>'
                 '<circle cx="12" cy="12" r="4.600"/></g><circle cx="17.500" cy="6.500" r="1.500" fill="currentColor"/>',
}
CONFIG_KEYS = ("mac_approved", "windows", "repo", "page_url", "store_url", "maker") + tuple(p[0] for p in MAKER_PAGES)
# A program that answers `validate <image>` in place of `xcrun stapler`, which asks Apple. For the checks.
STAPLER = "DHVANI_SITE_STAPLER"
# What `fn default()` may hold, without spaces, for a Mac to start with the right Option key.
RIGHT_OPTION_FORMS = (
    "KeySpec::Button(Button::RightOption)",
    "KeySpec::Button(ifcfg!(windows){Button::RightControl}else{Button::RightOption})",
    "ifcfg!(windows){KeySpec::Button(Button::RightControl)}else{KeySpec::Button(Button::RightOption)}",
)


class Refused(Exception):
    """The page cannot be made truthfully."""


class Blocked(Exception):
    """Something this Mac does not have."""


def short(path):
    """A path with the home folder written as ~, so that what is printed can be pasted."""
    return str(path).replace(str(Path.home()), "~")


# ---- what the files say ------------------------------------------------------


def version_from(cargo_toml):
    version = tomllib.loads(cargo_toml).get("workspace", {}).get("package", {}).get("version", "")
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise Refused("Cargo.toml names no version of the form 1.2.3")
    return version


def macos_from(plist_bytes):
    """The oldest macOS the app runs on, written as people say it: 13, not 13.0."""
    oldest = plistlib.loads(plist_bytes).get("LSMinimumSystemVersion", "")
    if not re.fullmatch(r"\d+(\.\d+)*", oldest):
        raise Refused("the property list names no oldest macOS")
    return re.sub(r"(\.0)+$", "", oldest)


def whole_mb(size):
    """Whole megabytes of a million bytes, as the Finder counts them, and at least 1."""
    return max(1, (size + 500_000) // 1_000_000)


def speech_mb(models_toml):
    """What the first download of the three languages fetches: the two helpers and one pack for each language.
    A pack is chosen as crates/asr/src/catalog.rs chooses it."""
    data = tomllib.loads(models_toml)
    languages = data["default_languages"]
    if languages != ["en", "te", "hi"]:
        raise Refused("the page names English, Telugu and Hindi, but models.toml starts with %s" % ", ".join(languages))
    preferred = data.get("preferred_pack", {})

    def pack_for(language):
        packs = data["pack"]
        for pack in packs:
            if pack["file"] == preferred.get(language):
                return pack
        for pack in packs:
            if language in pack["languages"]:
                return pack
        for pack in packs:
            if any(re.split("[-_]", code)[0] == language for code in pack["languages"]):
                return pack
        raise Refused("no pack in models.toml serves " + language)

    files = {h["file"]: h["bytes"] for h in data["helper"] if h["kind"] in ("vad", "language-id")}
    for language in languages:
        pack = pack_for(language)
        files[pack["file"]] = pack["bytes"]
    return whole_mb(sum(files.values()))


def word_errors(tsv):
    """Words in 100 that came out wrong, rounded half up, from the baselines."""
    wanted = {"fleurs-en": "wer_en", "fleurs-te": "wer_te", "fleurs-hi": "wer_hi", "cs-tel": "wer_mixed"}
    found = {}
    for line in tsv.splitlines():
        columns = line.split("\t")
        if line.startswith("#") or len(columns) < 5 or columns[3] != "wer" or columns[0] not in wanted:
            continue
        rounded = decimal.Decimal(columns[4]).quantize(decimal.Decimal(1), rounding=decimal.ROUND_HALF_UP)
        found[wanted[columns[0]]] = str(rounded)
    missing = sorted(set(wanted.values()) - set(found))
    if missing:
        raise Refused("tests/baselines/speech.tsv has no word error for " + ", ".join(missing))
    return found


def mac_default_is_right_option(contracts):
    """Whether the key a new Mac starts with is the right Option key, as `impl Default for KeySpec` says.

    Only the forms in RIGHT_OPTION_FORMS count, word for word. Anything else is "no", also a form that means
    the same, which leaves the page a draft: a page that wrongly tells people which key to hold is worse than
    one that says it is not finished."""
    text = re.sub(r"/\*.*?\*/|//[^\n]*", "", contracts, flags=re.S)
    start = re.search(r"impl\s+Default\s+for\s+KeySpec\s*\{", text)
    if not start:
        return False
    depth = 0
    for at in range(start.end() - 1, len(text)):
        depth += {"{": 1, "}": -1}.get(text[at], 0)
        if depth == 0:
            body = re.sub(r"\s+", "", text[start.end():at])
            return body in {"fndefault()->KeySpec{%s}" % form for form in RIGHT_OPTION_FORMS}
    return False


# ---- the packaged files ------------------------------------------------------


def parse_sums(text):
    """SHA256SUMS.txt: one line for each file, as `shasum -a 256` writes it."""
    sums = {}
    for number, line in enumerate(text.splitlines(), 1):
        match = re.fullmatch(r"([0-9a-f]{64})  ([^/\\]+)", line)
        if not match:
            raise Refused("SHA256SUMS.txt line %d is not a sum, two spaces and a bare file name" % number)
        if match.group(2) in sums:
            raise Refused("SHA256SUMS.txt names %s twice" % match.group(2))
        sums[match.group(2)] = match.group(1)
    return sums


def packaged_files(folder, version):
    """Name, size and checksum of the image and of the source, after comparing both with SHA256SUMS.txt."""
    sums_file = folder / "SHA256SUMS.txt"
    if not sums_file.is_file():
        raise Refused("there is no SHA256SUMS.txt in %s (scripts/package-mac.sh makes it)" % short(folder))
    sums = parse_sums(sums_file.read_text(encoding="utf-8"))
    files = {}
    for key, name in (("dmg", "Dhvani-%s.dmg" % version), ("source", "Dhvani-%s-source.zip" % version)):
        path = folder / name
        if not path.is_file():
            raise Refused("there is no %s in %s" % (name, short(folder)))
        if name not in sums:
            raise Refused("SHA256SUMS.txt does not name " + name)
        digest, size = hashlib.sha256(), 0
        with path.open("rb") as handle:
            while block := handle.read(1 << 20):
                digest.update(block)
                size += len(block)
        if digest.hexdigest() != sums[name]:
            raise Refused("%s is not the file SHA256SUMS.txt was made from" % name)
        files[key] = {"name": name, "mb": whole_mb(size), "sum": sums[name], "path": path}
    return files


def apple_accepts(image):
    """Whether Apple's ticket is on the image. What the tool says is never shown: it can hold a legal name."""
    stand_in = os.environ.get(STAPLER)
    command = [stand_in] if stand_in else ["xcrun", "stapler"]
    try:
        done = subprocess.run(command + ["validate", str(image)], capture_output=True, timeout=300)
    except FileNotFoundError:
        raise Blocked("%s is missing, so mac_approved = true cannot be confirmed" % Path(command[0]).name) from None
    except subprocess.TimeoutExpired:
        raise Blocked("stapler gave no answer, so mac_approved = true cannot be confirmed") from None
    return done.returncode == 0


# ---- the settings ------------------------------------------------------------


def read_config(text):
    try:
        given = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        raise Refused("site.toml cannot be read: %s" % error) from None
    unknown = sorted(set(given) - set(CONFIG_KEYS))
    if unknown:
        raise Refused("site.toml has a line this script does not know: " + ", ".join(unknown))
    config = {"mac_approved": False, "windows": "none", "repo": "", "page_url": "", "store_url": "", "maker": ""}
    config.update((key, "") for key, _, _ in MAKER_PAGES)
    config.update(given)
    if not isinstance(config["mac_approved"], bool):
        raise Refused("mac_approved is true or false")
    if config["windows"] not in ("none", "testing", "store"):
        raise Refused('windows is "none", "testing" or "store"')
    for key in ("repo", "page_url", "store_url", "maker") + tuple(p[0] for p in MAKER_PAGES):
        if not isinstance(config[key], str) or "\n" in config[key]:
            raise Refused(key + " is one line of text, or empty")
    config["repo"] = config["repo"].rstrip("/")
    config["page_url"] = config["page_url"].rstrip("/")
    if config["repo"] and not re.fullmatch(r"https://github\.com/[A-Za-z0-9-]+/[A-Za-z0-9._-]+", config["repo"]):
        raise Refused("repo is https://github.com/<account>/<name>, or empty")
    if config["page_url"] and not re.fullmatch(r"https://[A-Za-z0-9.-]+(/[A-Za-z0-9._~/-]*)?", config["page_url"]):
        raise Refused("page_url is an https address without a query, or empty")
    if config["store_url"] and not re.fullmatch(r"https://apps\.microsoft\.com/[A-Za-z0-9._~/?=&%-]+",
                                                config["store_url"]):
        raise Refused("store_url is an address on https://apps.microsoft.com, or empty")
    for key, where, form in MAKER_PAGES:
        if config[key] and not (config["maker"] and re.fullmatch(form, config[key])):
            raise Refused("%s is a person's page on %s, and needs `maker`; or it is empty" % (key, where))
    if config["windows"] == "store" and not config["store_url"]:
        raise Refused('windows = "store" needs store_url')
    return config


# ---- filling the page --------------------------------------------------------


def fill(template, values, shown, repo):
    """The template with the blocks of `shown` kept, the links to the repository made or dropped, and every
    {{place}} filled."""
    page = re.sub(r"<!--only:([a-z-]+)-->(.*?)<!--/only-->",
                  lambda m: m.group(2) if m.group(1) in shown else "", template, flags=re.S)

    def link(match):
        before, target, after, inner = match.groups()
        if repo:
            return '<a%s href="%s%s"%s>%s</a>' % (before, html.escape(repo), target, after, inner)
        return "<span%s%s>%s</span>" % (before, after, inner)

    page = re.sub(r'<a([^>]*?) href="repo:([^"]*)"([^>]*)>(.*?)</a>', link, page, flags=re.S)

    def place(match):
        name = match.group(1)
        if name not in values:
            raise Refused("site/page.html has a place nothing fills: " + name)
        return values[name]

    page = re.sub(r"\{\{(\w+)\}\}", place, page)
    if "<!--only:" in page or "<!--/only-->" in page or 'href="repo:' in page:
        raise Refused("site/page.html has a block or a link that was not understood")
    return page


def build(root, package, config_file):
    """Everything `target/site/` will hold, and a line that says what it is. Nothing is written here."""

    def read(relative):
        try:
            return (root / relative).read_text(encoding="utf-8")
        except OSError:
            raise Refused(relative + " is missing") from None

    config = read_config(config_file.read_text(encoding="utf-8"))
    version = version_from(read("Cargo.toml"))
    files = packaged_files(package, version)
    if config["mac_approved"] and not apple_accepts(files["dmg"]["path"]):
        raise Refused("xcrun stapler validate does not accept %s (it asks Apple, so it needs the internet), "
                      "so mac_approved = true is not allowed" % files["dmg"]["name"])

    why_draft = []
    if not config["repo"]:
        why_draft.append("no repository is named")
    if not mac_default_is_right_option(read("crates/core/src/contracts.rs")):
        why_draft.append("the Mac's default key is not the right Option key")

    device = "computer" if config["windows"] == "store" else "Mac"
    text = {
        "version": version,
        "device": device,
        "macos": macos_from((root / "assets/mac/Dhvani-Info.plist").read_bytes()),
        "speech_mb": str(speech_mb(read("assets/models.toml"))),
        "maker": config["maker"],
        "store_url": config["store_url"],
    }
    text.update(word_errors(read("tests/baselines/speech.tsv")))
    for key in ("dmg", "source"):
        text[key + "_name"] = files[key]["name"]
        text[key + "_mb"] = str(files[key]["mb"])
        text[key + "_sum"] = files[key]["sum"]
    values = {key: html.escape(value) for key, value in text.items()}

    own = "".join('<a href="%s" aria-label="%s" title="%s"><svg viewBox="0 0 24 24" width="24" height="24" '
                  'aria-hidden="true">%s</svg></a>' % (html.escape(config[key]), where, where, MAKER_SIGNS[where])
                  for key, where, _ in MAKER_PAGES if config[key])
    values["maker_links"] = '<p class="me">%s</p>' % own if own else ""
    values["og"] = ""
    if config["page_url"]:
        tags = (("og:title", TITLE), ("og:description", DESCRIPTION.format(device=device)),
                ("og:image", config["page_url"] + "/card.png"))
        values["og"] = "".join('<meta property="%s" content="%s">' % (name, html.escape(value))
                               for name, value in tags)

    shown = {"windows-" + config["windows"], "approved" if config["mac_approved"] else "unapproved"}
    if why_draft:
        shown.add("draft")
    if config["maker"]:
        shown.add("maker")

    page = fill(read("site/page.html"), values, shown, config["repo"])
    card = (root / "site/card.png").read_bytes()
    said = "Dhvani %s, %s MB and %s MB of source. %s" % (
        version, files["dmg"]["mb"], files["source"]["mb"],
        "Draft: " + " and ".join(why_draft) + "." if why_draft else "Not a draft.")
    return {"index.html": page.encode("utf-8"), "card.png": card}, said


def write(out, made):
    """Each file is written beside its place and then moved there, so that no half page is left."""
    out.mkdir(parents=True, exist_ok=True)
    for name, data in made.items():
        handle, temporary = tempfile.mkstemp(dir=out, prefix=".writing-")
        with os.fdopen(handle, "wb") as file:
            file.write(data)
        os.chmod(temporary, 0o644)
        os.replace(temporary, out / name)


# ---- after publishing --------------------------------------------------------


def live_links(page):
    """Every outside address the page links to, each once."""
    return sorted(set(html.unescape(a) for a in re.findall(r'<a [^>]*?href="(https://[^"]*)"', page)))


def live_sums(page):
    """The checksum the page shows beside each file name."""
    rows = re.findall(r">(Dhvani-[^<>/]+)</(?:a|span)>.*?<code>([0-9a-f]{64})</code>", page, flags=re.S)
    return dict(rows)


def live_problems(page_url, expected, fetch):
    """What on the net differs from what was built. `expected` is what `build` made, `fetch(address)` gives
    (status, content) and raises OSError when there is no answer."""
    problems = []
    page = expected["index.html"].decode("utf-8")
    sums = live_sums(page)

    def get(address):
        try:
            status, content = fetch(address)
        except OSError as error:
            problems.append("%s: no answer (%s)" % (address, type(error).__name__))
            return None
        if status != 200:
            problems.append("%s: answered %d" % (address, status))
            return None
        return content

    for name, address in (("index.html", page_url + "/"), ("card.png", page_url + "/card.png")):
        content = get(address)
        if content is not None and content != expected[name]:
            problems.append("%s: not the %s that was built" % (address, name))
    for address in live_links(page):
        content = get(address)
        name = address.rsplit("/", 1)[-1]
        if content is not None and name in sums and hashlib.sha256(content).hexdigest() != sums[name]:
            problems.append("%s: its checksum is not the one on the page" % address)
    return problems


def live_wait(look, clock, pause, limit=900, every=30):
    """Looks until nothing differs or the time is up. Pages keeps old copies for ten minutes, so give it fifteen."""
    started = clock()
    while True:
        problems = look()
        if not problems or clock() - started >= limit:
            return problems
        pause(every)


def fetch_from_net(address):
    request = Request(address, headers={"User-Agent": "dhvani-site-check", "Cache-Control": "no-cache"})
    try:
        with urlopen(request, timeout=120) as answer:
            return answer.status, answer.read()
    except HTTPError as error:
        return error.code, b""
    except http.client.HTTPException as error:  # a connection cut half way, for one
        raise OSError(type(error).__name__) from None


def live(config_file, out):
    config = read_config(config_file.read_text(encoding="utf-8"))
    if not config["page_url"]:
        raise Refused("page_url is empty, so there is nothing to look at")
    if not (out / "index.html").is_file():
        raise Refused("there is no %s: build the page first" % short(out / "index.html"))
    built = {name: (out / name).read_bytes() for name in ("index.html", "card.png")}
    problems = live_wait(lambda: live_problems(config["page_url"], built, fetch_from_net),
                         time.monotonic, time.sleep)
    for problem in problems:
        print("site: " + problem, file=sys.stderr)
    if problems:
        return 1
    print("site: the page, its picture and every link answer, and the files have the page's checksums")
    return 0


# ---- the command -------------------------------------------------------------


def main(argv):
    parser = argparse.ArgumentParser(prog="scripts/site.py", description="Makes the download page.")
    parser.add_argument("what", nargs="?", choices=["build", "live"], default="build")
    parser.add_argument("--package", type=Path, default=ROOT / "target/package")
    parser.add_argument("--config", type=Path, default=ROOT / "site/site.toml")
    parser.add_argument("--out", type=Path, default=ROOT / "target/site")
    args = parser.parse_args(argv)
    try:
        if args.what == "live":
            return live(args.config, args.out)
        if os.environ.get(STAPLER) and args.out.resolve() == (ROOT / "target/site").resolve():
            raise Refused(STAPLER + " is set, which is for the checks: the page that goes out is not made with it")
        made, said = build(ROOT, args.package, args.config)
        write(args.out, made)
    except Refused as error:
        print("site: %s. Nothing was written." % error, file=sys.stderr)
        return 1
    except Blocked as error:
        print("site: blocked: %s. Nothing was written." % error, file=sys.stderr)
        return 77
    except OSError as error:
        print("site: %s: %s. " % (error.strerror, short(error.filename)), file=sys.stderr)
        return 1
    print("site: wrote %s and card.png. %s" % (short(args.out / "index.html"), said))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
