#!/usr/bin/env python3
"""Makes dhvani.ico, the icon of Dhvani.exe, from the Mac's icon. Run on a Mac, from anywhere:

    python3 assets/windows/make-ico.py

`sips`, which comes with macOS, scales the icon; this script only joins the sizes. Run it again when the Mac's icon
changes. The layout of an .ico file: <https://learn.microsoft.com/en-us/previous-versions/ms997538(v=msdn.10)>
"""

import pathlib
import struct
import subprocess
import tempfile
import zlib

HERE = pathlib.Path(__file__).resolve().parent
SOURCE = HERE.parent / "mac" / "Dhvani.icns"
SIZES = (16, 24, 32, 48, 64, 128, 256)


def chunks(png):
    at = 8
    while at < len(png):
        (length,) = struct.unpack_from(">I", png, at)
        yield png[at + 4 : at + 8], png[at + 8 : at + 8 + length]
        at += 12 + length


def pixels(png):
    """The rows of an 8-bit RGBA PNG without interlacing, which is what sips writes, top row first."""
    data = b""
    for kind, body in chunks(png):
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
            if (depth, colour, interlace) != (8, 6, 0):
                raise SystemExit("sips gave a PNG that is not plain RGBA")
        elif kind == b"IDAT":
            data += body
    raw = zlib.decompress(data)
    stride = width * 4
    rows, above = [], bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        how, row = raw[start], bytearray(raw[start + 1 : start + 1 + stride])
        for x in range(stride):
            left = row[x - 4] if x >= 4 else 0
            up = above[x]
            corner = above[x - 4] if x >= 4 else 0
            if how == 1:
                row[x] = (row[x] + left) & 255
            elif how == 2:
                row[x] = (row[x] + up) & 255
            elif how == 3:
                row[x] = (row[x] + (left + up) // 2) & 255
            elif how == 4:
                guess = left + up - corner
                near = min((left, up, corner), key=lambda v: abs(guess - v))
                row[x] = (row[x] + near) & 255
        rows.append(bytes(row))
        above = row
    return rows


def bitmap(rows):
    """One image the old way, which every Windows tool reads: a header, BGRA from the bottom row up, and a mask
    of the clear pixels."""
    size = len(rows)
    colours = bytearray()
    mask = bytearray()
    for row in reversed(rows):
        bits = bytearray((size + 31) // 32 * 4)
        for x in range(size):
            r, g, b, a = row[x * 4 : x * 4 + 4]
            colours += bytes((b, g, r, a))
            if a == 0:
                bits[x // 8] |= 0x80 >> (x % 8)
        mask += bits
    # The height counts the colours and the mask together.
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, len(colours) + len(mask), 0, 0, 0, 0)
    return header + bytes(colours) + bytes(mask)


def join(images):
    """`images` is [(size, bytes)]. A size of 256 is written as 0."""
    directory = struct.pack("<HHH", 0, 1, len(images))
    offset = len(directory) + 16 * len(images)
    for size, data in images:
        directory += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return directory + b"".join(data for _, data in images)


def main():
    images = []
    with tempfile.TemporaryDirectory() as folder:
        for size in SIZES:
            out = pathlib.Path(folder) / f"{size}.png"
            subprocess.run(
                ["sips", "-s", "format", "png", "-z", str(size), str(size), str(SOURCE), "--out", str(out)],
                check=True,
                stdout=subprocess.DEVNULL,
            )
            png = out.read_bytes()
            # The largest stays a PNG, which keeps the file small; Windows has read that since Vista.
            images.append((size, png if size == 256 else bitmap(pixels(png))))
    target = HERE / "dhvani.ico"
    target.write_bytes(join(images))
    print(f"wrote {target.name}: {', '.join(str(s) for s in SIZES)} px, {target.stat().st_size} bytes")


if __name__ == "__main__":
    main()
