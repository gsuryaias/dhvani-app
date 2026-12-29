#!/usr/bin/env python3
"""Writes THIRD-PARTY.md: whose work is inside Dhvani, and under which terms.

usage: scripts/third-party.py [--target <triple>] [--list]

Without `--target` it is the list for the Mac app, at the top of the repository. With
`--target x86_64-pc-windows-msvc` it is the Windows one, `assets/windows/THIRD-PARTY.md`, which goes into the zip.
Run both again when a dependency changes (checks quick/45 and quick/72 say when).

The libraries are what `cargo tree` says is linked into the app, with their licence files read from the local
registry. Nothing is downloaded: a library that is not there yet ends the script. `--list` prints the names and
versions only, for those checks.
"""

import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent

MAC = "aarch64-apple-darwin"
WINDOWS = "x86_64-pc-windows-msvc"
# What differs between the two lists: where it is written, the licence's file as it comes with the app, and what
# the computer is called.
SYSTEMS = {
    MAC: {"file": "THIRD-PARTY.md", "licence": "LICENSE", "computer": "Mac"},
    WINDOWS: {"file": "assets/windows/THIRD-PARTY.md", "licence": "LICENSE.txt", "computer": "PC"},
}


def cargo(*args):
    return subprocess.run(["cargo", *args], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def linked(target):
    """Name and version of every package linked into the app: no build scripts' or macros' own libraries."""
    tree = cargo("tree", "--offline", "-p", "dhvani-app", "-e", "normal,no-proc-macro",
                 "--target", target, "--prefix", "none", "--format", "{p}")
    found = set()
    for line in tree.splitlines():
        if line.strip():
            name, version = line.split()[:2]
            found.add((name, version.lstrip("v")))
    return sorted(found)


def ours(name):
    return name.startswith("dhvani") or name == "tinyasr"


# --- licence files ------------------------------------------------------------------------------------------

def chosen(expression):
    """Which of the offered licences Dhvani takes it under, as the names to look for."""
    expression = expression.replace("/", " OR ")
    if " AND " in expression:
        parts = re.findall(r"MIT|Apache-2\.0|Unicode-3\.0", expression.split(" AND ", 1)[0])[:1]
        rest = re.findall(r"MIT|Apache-2\.0|Unicode-3\.0", expression.split(" AND ", 1)[1])
        return parts + rest
    for name in ("MIT", "Apache-2.0", "Unicode-3.0", "MPL-2.0"):
        if name in expression:
            return [name]
    return [expression]


def licence_files(folder, licences):
    present = sorted(
        f for f in folder.iterdir()
        if f.is_file() and re.match(r"(?i)(licen[cs]e|copying|notice|copyright)", f.name)
        and not f.name.lower().endswith(".spdx")
    )
    always = [f for f in present if re.match(r"(?i)(notice|copyright|license-third-party|license-libm)", f.name)]
    plain = [f for f in present if re.fullmatch(r"(?i)licen[cs]e(\.(md|txt))?", f.name)]
    picked = []
    for licence in licences:
        word = {"MIT": "mit", "Apache-2.0": "apache"}.get(licence)
        named = [f for f in present if word and re.match(rf"(?i)licen[cs]e-{word}", f.name)]
        picked += named or plain
    return list(dict.fromkeys(picked + always))


def no_addresses(text):
    text = re.sub(r"[ \t]*<[^<>\s]*@[^<>\s]*>", "", text)
    return re.sub(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+", "", text)


COPYRIGHT = re.compile(r"^\W{0,4}(Copyright\s+(\(c\)|\(C\)|©|\d|[A-Z])|\(c\)\s+\d|©\s*\d)")


def split_notice(text):
    """The copyright lines, and the terms without them."""
    notices, terms = [], []
    for line in no_addresses(text).splitlines():
        if COPYRIGHT.match(line) and "[yyyy]" not in line:
            notices.append(line.strip(" #*-/"))
        else:
            terms.append(line.rstrip())
    return notices, "\n".join(terms).strip("\n")


def same_terms(terms):
    body = [l for l in terms.splitlines()
            if not re.match(r"(?i)^\W*(the )?(mit|zlib) license( \(mit\))?\W*$|^\W*all rights reserved\W*$", l.strip())]
    return " ".join(" ".join(body).split()).lower()


# --- the file -----------------------------------------------------------------------------------------------

HEAD = """\
# Whose work is in Dhvani

Dhvani is free software under the GNU General Public License, version 3 or later, because the speech engine in
it is. The licence is in [{licence}]({licence}). It comes with no warranty.

**The source.** If you give anyone a copy of the app, give them its source too, or keep it offered to them
wherever they got the app (GPL-3.0, section 6). The source archive beside the download holds these libraries, as
published.

This file is written by `scripts/third-party.py`. Do not edit it by hand.

## The speech engine

**TinyASR**, by its authors, <https://github.com/dkaraush/tinyasr>. GPL-3.0-or-later. A copy of its source, with
the changes listed there, is in `vendor/tinyasr/` (`VENDORED.md`).

## The speech files

Dhvani downloads these when you first choose your languages. They are not inside the app.

- **The language packs and `tinylid`**, which tells languages apart, from
  <https://huggingface.co/TelegramMessenger/TinyASR>: GPL-3.0-or-later. TinyASR's README says `tinylid` is built
  on the encoder of OpenAI's Whisper-tiny (MIT licence).
- **Silero VAD**, which finds the speech in a recording, by the Silero team,
  <https://github.com/snakers4/silero-vad>: MIT licence.

## Word lists inside the app

- The lists of everyday English, Telugu and Hindi words were made from the sentences of **FLEURS** (the
  even-numbered sentences of its development set): Conneau et al., "FLEURS: Few-shot Learning Evaluation of
  Universal Representations of Speech", <https://huggingface.co/datasets/google/fleurs>, licensed
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Changes: single words were taken from the sentences.
- The two English dictionary filters were made from `/usr/share/dict/words`, the word list of Webster's Second
  International Dictionary of 1934, whose copyright has lapsed.

## Ideas taken from others

The way Dhvani learns that a paste arrived, by handing the text over only when a program asks for it, is the
method of **Handy** (MIT licence, <https://github.com/cjpais/Handy>). Dhvani's code for it was written anew; none
of Handy's code is in it.

## Not included

Dhvani uses the fonts, sounds and speech of your {computer} and ships none of them.
"""


def target_asked(args):
    if "--target" not in args:
        return MAC
    after = args[args.index("--target") + 1 :]
    if not after or after[0] not in SYSTEMS:
        sys.exit(f"--target takes one of: {', '.join(SYSTEMS)}")
    return after[0]


def main():
    target = target_asked(sys.argv[1:])
    system = SYSTEMS[target]
    packages = [p for p in linked(target) if not ours(p[0])]
    if "--list" in sys.argv:
        for name, version in packages:
            print(f"{name} {version}")
        return
    data = json.loads(cargo("metadata", "--offline", "--format-version", "1", "--filter-platform", target))
    info = {(p["name"], p["version"]): p for p in data["packages"]}

    rows, texts, bare = [], {}, []
    for name, version in packages:
        package = info[(name, version)]
        folder = pathlib.Path(package["manifest_path"]).parent
        expression = package["license"] or "see its licence file"
        licences = chosen(expression)
        notices = []
        files = licence_files(folder, licences)
        for path in files:
            found, terms = split_notice(path.read_text(encoding="utf-8", errors="replace"))
            notices += found
            if terms.strip():
                entry = texts.setdefault(same_terms(terms), [terms, []])
                if f"{name} {version}" not in entry[1]:
                    entry[1].append(f"{name} {version}")
        if not files:
            bare.append((name, version, licences))
        # None at all, or only a year: the authors the library names are added.
        if all(re.fullmatch(r"Copyright\s*(\(c\)|©)?\s*[\d\s,-]+", n) for n in notices):
            authors = [a.strip() for a in (no_addresses(a) for a in package["authors"]) if a.strip()]
            notices.append("by " + ", ".join(authors) if authors else f"by the authors of {name}")
        link = package["repository"] or f"https://crates.io/crates/{name}"
        rows.append((name, version, " and ".join(licences), expression, list(dict.fromkeys(notices)), link))

    # A library published without its licence file is under the usual text of the licence taken.
    usual = max((e for k, e in texts.items() if k.startswith("permission is hereby granted, free of charge")),
                key=lambda e: len(e[1]))
    for name, version, licences in bare:
        if licences != ["MIT"]:
            sys.exit(f"{name} {version}: no licence file, and it is not offered under MIT")
        usual[1].append(f"{name} {version}")

    head = HEAD.replace("{licence}", system["licence"]).replace("{computer}", system["computer"])
    # The one library under a licence that asks for its source to be named.
    mozilla = " `option-ext` is under the Mozilla Public License: its source is at the address beside it."
    out = [head, f"## The libraries linked into the app ({len(rows)})\n",
           "Unmodified, from <https://crates.io>. The Rust standard library is linked in too: copyright the Rust "
           "Project contributors, MIT licence.\n",
           "Where a library offers several licences, Dhvani takes it under the one in the third column."
           + (mozilla if any(row[0] == "option-ext" for row in rows) else "") + "\n",
           "| Library | Version | Licence | Copyright | Source |", "|---|---|---|---|---|"]
    for name, version, licence, _, notices, link in rows:
        holders = "; ".join(notices).replace("|", "/")
        out.append(f"| {name} | {version} | {licence} | {holders} | <{link}> |")
    out.append("\n## The licence texts\n")
    out.append("Each text once, with the libraries it covers. Their copyright lines are in the table above.\n")
    for number, (terms, users) in enumerate(sorted(texts.values(), key=lambda e: (-len(e[1]), e[1])), 1):
        out.append(f"### Text {number}\n\nFor {', '.join(sorted(users))}.\n\n~~~text\n{terms}\n~~~\n")
    (ROOT / system["file"]).write_text("\n".join(out), encoding="utf-8")
    print(f"{system['file']}: {len(rows)} libraries, {len(texts)} licence texts, {len(bare)} without a file")


if __name__ == "__main__":
    main()
