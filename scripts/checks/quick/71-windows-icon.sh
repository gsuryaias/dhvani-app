#!/bin/bash
# dhvani.ico holds the seven sizes Windows shows, each a whole image of the size the list names.
# Prove: a copy from which the 48 px image is cut out.
set -euo pipefail
. "$(cd "$(dirname "$0")/.." && pwd -P)/lib.sh"
command -v python3 >/dev/null || blocked "python3 is not installed"
make_tmp
icon=$DHVANI_ROOT/assets/windows/dhvani.ico
[ -f "$icon" ] || fail "there is no assets/windows/dhvani.ico: run assets/windows/make-ico.py"

# read_icon <check|cut> <file> [<copy>]
read_icon() {
  python3 -I - "$@" <<'PY'
import struct, sys, zlib

WANTED = [16, 24, 32, 48, 64, 128, 256]


def entries(data):
    zero, kind, count = struct.unpack_from("<HHH", data, 0)
    if (zero, kind) != (0, 1):
        raise ValueError("not an .ico file")
    for i in range(count):
        entry = list(struct.unpack_from("<BBBBHHII", data, 6 + 16 * i))
        offset, length = entry[7], entry[6]
        if offset + length > len(data):
            raise ValueError("an image runs past the end of the file")
        yield entry, data[offset : offset + length]


def readable(size, body):
    """Why the image cannot be read, or None."""
    if body[:8] == b"\x89PNG\r\n\x1a\n":
        width, height = struct.unpack_from(">II", body, 16)
        if (width, height) != (size, size):
            return f"is {width} by {height}"
        packed, at = b"", 8
        while at < len(body):
            (length,) = struct.unpack_from(">I", body, at)
            kind, part = body[at + 4 : at + 8], body[at + 8 : at + 8 + length]
            if len(part) != length or zlib.crc32(kind + part) != struct.unpack_from(">I", body, at + 8 + length)[0]:
                return "is damaged"
            if kind == b"IDAT":
                packed += part
            at += 12 + length
        if len(zlib.decompress(packed)) != size * (size * 4 + 1):
            return "has not all its rows"
        return None
    head, width, height, planes, bits = struct.unpack_from("<IiiHH", body, 0)
    if (head, width, height, bits) != (40, size, size * 2, 32):
        return f"has a header that says {width} by {height} at {bits} bit"
    mask = (size + 31) // 32 * 4 * size
    if len(body) != head + size * size * 4 + mask:
        return "is cut short"
    return None


def main():
    what, path = sys.argv[1], sys.argv[2]
    data = open(path, "rb").read()
    found = list(entries(data))
    if what == "cut":
        kept = [(entry, body) for entry, body in found if entry[0] != 48]
        out = struct.pack("<HHH", 0, 1, len(kept))
        offset = 6 + 16 * len(kept)
        for entry, body in kept:
            entry[7] = offset
            out += struct.pack("<BBBBHHII", *entry)
            offset += len(body)
        open(sys.argv[3], "wb").write(out + b"".join(body for _, body in kept))
        return
    sizes, bad = [], []
    for entry, body in found:
        size = entry[0] or 256
        sizes.append(size)
        why = readable(size, body) if (entry[1] or 256) == size else "is not square"
        if why:
            bad.append(f"the {size} px image {why}")
    if sorted(sizes) != WANTED:
        bad.insert(0, f"the sizes are {sorted(sizes)}, not {WANTED}")
    print("; ".join(bad))


try:
    main()
except (ValueError, struct.error, zlib.error) as error:
    print(f"it cannot be read: {error}")
PY
}

if breaking; then
  read_icon cut "$icon" "$CHECK_TMP/cut.ico" || die "cannot make the spoiled copy"
  [ -s "$CHECK_TMP/cut.ico" ] || die "cannot make the spoiled copy"
  icon=$CHECK_TMP/cut.ico
fi
problems=$(read_icon check "$icon") || die "the reader broke"
[ -z "$problems" ] || fail "$problems"
ok "dhvani.ico holds 16, 24, 32, 48, 64, 128 and 256 px, each readable"
