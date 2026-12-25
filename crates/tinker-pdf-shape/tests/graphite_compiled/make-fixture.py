#!/usr/bin/env python3
"""Writes the box face justify.gdl is compiled over, and compiles it.

    python3 -I make-fixture.py grcompiler gdlpp stddef.gdh

Its arguments are the compiler, its preprocessor and the header of names a
program includes, each a path. Nothing here runs at test time: this writes
justify.ttf once, it is committed, and tests/graphite.rs reads it. README.md
beside this file names the compiler, its version and what its output is read
for.

The face is this repository's own: a glyph a character, each a box as wide as
its advance less a margin, the space empty; TrueType outlines, and no table
of any layout but the ones the compiler adds.
"""

import os
import shutil
import struct
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))

# Each glyph's character and advance, in glyph order: .notdef first.
GLYPHS = [
    (None, 500),
    (" ", 250),
    ("a", 500),
    ("e", 550),
    ("n", 410),
    ("o", 420),
    ("p", 430),
    ("q", 440),
    ("\u00e6", 900),
]
UNITS_PER_EM = 1000
MARGIN = 50
HEIGHT = 500


def u16(*values):
    return b"".join(struct.pack(">H", v & 0xFFFF) for v in values)


def u32(*values):
    return b"".join(struct.pack(">I", v & 0xFFFFFFFF) for v in values)


def outlines():
    """`glyf` and `loca`: a box a glyph, the space's entry empty."""
    glyf, loca = b"", [0]
    for character, advance in GLYPHS:
        if character != " ":
            left, right = MARGIN, advance - MARGIN
            glyf += u16(1, left, 0, right, HEIGHT) + u16(3, 0) + bytes([1, 1, 1, 1])
            glyf += u16(left, 0, right - left, 0) + u16(0, HEIGHT, 0, -HEIGHT)
            glyf += b"\0" * (-len(glyf) % 4)
        loca.append(len(glyf))
    return glyf, u32(*loca)


def character_map():
    """`cmap`, one format 4 subtable for the Windows Unicode encoding."""
    mapped = sorted((ord(c), g) for g, (c, _) in enumerate(GLYPHS) if c is not None)
    segments = [(code, code, glyph - code) for code, glyph in mapped] + [(0xFFFF, 0xFFFF, 1)]
    count = len(segments)
    power = 1 << (count.bit_length() - 1)
    body = u16(count * 2, power * 2, power.bit_length() - 1, (count - power) * 2)
    body += u16(*[end for _, end, _ in segments]) + u16(0)
    body += u16(*[start for start, _, _ in segments])
    body += u16(*[delta for _, _, delta in segments]) + u16(*[0] * count)
    return u16(0, 1, 3, 1) + u32(12) + u16(4, len(body) + 6, 0) + body


def names():
    """`name`: the six entries a compiler expects a face to state."""
    entries = {
        1: "Tinker Justify",
        2: "Regular",
        3: "Tinker Justify Regular",
        4: "Tinker Justify Regular",
        5: "Version 1.000",
        6: "TinkerJustify-Regular",
    }
    records, strings = b"", b""
    for name, value in entries.items():
        text = value.encode("utf-16-be")
        records += u16(3, 1, 0x409, name, len(text), len(strings))
        strings += text
    return u16(0, len(entries), 6 + len(records)) + records + strings


def checksum(data):
    data += b"\0" * (-len(data) % 4)
    return sum(struct.unpack(">%dI" % (len(data) // 4), data)) & 0xFFFFFFFF


def sfnt(tables):
    count = len(tables)
    power = 1 << (count.bit_length() - 1)
    head = u32(0x00010000) + u16(count, power * 16, power.bit_length() - 1, (count - power) * 16)
    records, body = b"", b""
    for tag in sorted(tables):
        data = tables[tag]
        records += tag + u32(checksum(data), 12 + 16 * count + len(body), len(data))
        body += data + b"\0" * (-len(data) % 4)
    return head + records + body


def face():
    count = len(GLYPHS)
    widest = max(advance for _, advance in GLYPHS)
    glyf, loca = outlines()
    head = u32(0x00010000, 0x00010000, 0, 0x5F0F3CF5) + u16(0, UNITS_PER_EM) + b"\0" * 16
    head += u16(0, 0, widest - MARGIN, HEIGHT) + u16(0, 8, 2, 1, 0)
    bearings = [0 if c == " " else MARGIN for c, _ in GLYPHS]
    os2 = u16(4, 500, 400, 5, 0) + u16(*[0] * 11) + b"\0" * 10 + u32(0, 0, 0, 0) + b"    "
    os2 += u16(0x40, 0x20, 0x77) + u16(800, -200, 0, 800, 200) + u32(1, 0) + u16(500, 700, 0, 0x20, 1)
    tables = {
        b"OS/2": os2,
        b"cmap": character_map(),
        b"glyf": glyf,
        b"head": head,
        b"hhea": u32(0x00010000) + u16(800, -200, 0, widest, 0, 0, widest - MARGIN, 1, 0, 0)
        + b"\0" * 8 + u16(0, count),
        b"hmtx": b"".join(u16(a, b) for (_, a), b in zip(GLYPHS, bearings)),
        b"loca": loca,
        b"maxp": u32(0x00010000) + u16(count, 4, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0),
        b"name": names(),
        b"post": u32(0x00030000, 0) + u16(-100, 50) + u32(0, 0, 0, 0, 0),
    }
    adjustment = 0xB1B0AFBA - checksum(sfnt(tables))
    tables[b"head"] = head[:8] + u32(adjustment) + head[12:]
    return sfnt(tables)


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    compiler, preprocessor, header = (os.path.abspath(path) for path in sys.argv[1:])
    with tempfile.TemporaryDirectory() as work:
        with open(os.path.join(work, "boxes.ttf"), "wb") as out:
            out.write(face())
        shutil.copy(os.path.join(HERE, "justify.gdl"), work)
        shutil.copy(header, work)
        subprocess.run(
            [compiler, "-D", "-wall", "justify.gdl", "boxes.ttf", "justify.ttf"],
            cwd=work,
            env={**os.environ, "GDLPP": preprocessor},
            check=True,
        )
        shutil.copy(os.path.join(work, "justify.ttf"), HERE)


if __name__ == "__main__":
    main()
