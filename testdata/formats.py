"""Write the packaged documents of testdata/formats/.

Layout aid only, as form-fields.py is: every part of every package is written
out by hand here, and what this program computes is where each one landed in
the archive and the checksums the containers ask for. Nothing here says whether
a document is right (ruling 13). What says that is this engine, which the tests
that open them hold to what they are said to be.

Every entry is stored and every date is 1 January 1980, the earliest a ZIP can
state, so a run writes the same bytes wherever it is made: a compressor's
output is its version's, and there is none here. A picture's zlib stream is one
stored block for the same reason.
"""

import struct
import sys
import zipfile
import zlib
from pathlib import Path


def chunk(kind, data):
    """PNG 5.3: a length, a type, the data and the CRC-32 of the last two."""
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))


def stored(data):
    """RFC 1950 around RFC 1951 3.2.4's one block of `data` as it stands."""
    size = struct.pack("<HH", len(data), len(data) ^ 0xFFFF)
    return b"\x78\x01\x01" + size + data + struct.pack(">I", zlib.adler32(data))


def picture(width, height, pixel):
    """A PNG of eight-bit RGB, `pixel(x, y)` its samples, every row unfiltered."""
    rows = b"".join(
        b"\0" + b"".join(bytes(pixel(x, y)) for x in range(width))
        for y in range(height)
    )
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", stored(rows))
        + chunk(b"IEND", b"")
    )


def package(path, parts):
    """A ZIP of `parts`, stored, in the order given."""
    with zipfile.ZipFile(path, "w") as archive:
        for name, data in parts:
            entry = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            entry.compress_type = zipfile.ZIP_STORED
            entry.create_system = 0
            entry.external_attr = 0
            archive.writestr(entry, data)


def ramp(x, y):
    """Red across and green down, over a blue that neither changes."""
    return (x * 5, y * 5, 128)


def stripes(x, y):
    """Bands of two greens, four pixels each."""
    return (0, 160, 60) if (y // 4) % 2 else (200, 240, 210)


XML = '<?xml version="1.0" encoding="utf-8"?>\n'

# ---- book.epub: EPUB 3.3, two chapters that refer to each other ------------

CONTAINER = (
    XML
    + '<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">\n'
    '  <rootfiles>\n'
    '    <rootfile full-path="EPUB/package.opf" media-type="application/oebps-package+xml"/>\n'
    '  </rootfiles>\n'
    '</container>\n'
)

OPF = (
    XML
    + '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">\n'
    '  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">\n'
    '    <dc:identifier id="id">urn:uuid:00000000-0000-4000-8000-000000000001</dc:identifier>\n'
    '    <dc:title>Two Chapters</dc:title>\n'
    '    <dc:language>en</dc:language>\n'
    '    <dc:creator>Somebody</dc:creator>\n'
    '    <meta property="dcterms:modified">2026-01-01T00:00:00Z</meta>\n'
    '  </metadata>\n'
    '  <manifest>\n'
    '    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>\n'
    '    <item id="one" href="one.xhtml" media-type="application/xhtml+xml"/>\n'
    '    <item id="two" href="two.xhtml" media-type="application/xhtml+xml"/>\n'
    '    <item id="style" href="style.css" media-type="text/css"/>\n'
    '    <item id="figure" href="figure.png" media-type="image/png"/>\n'
    '  </manifest>\n'
    '  <spine>\n'
    '    <itemref idref="one"/>\n'
    '    <itemref idref="two"/>\n'
    '  </spine>\n'
    '</package>\n'
)

NAV = (
    XML
    + '<html xmlns="http://www.w3.org/1999/xhtml" '
    'xmlns:epub="http://www.idpf.org/2007/ops" lang="en" xml:lang="en">\n'
    '<head><title>Contents</title></head>\n'
    '<body><nav epub:type="toc"><h1>Contents</h1><ol>\n'
    '<li><a href="one.xhtml">The First Chapter</a></li>\n'
    '<li><a href="two.xhtml">The Second Chapter</a>\n'
    '<ol><li><a href="two.xhtml#figure">A Figure</a></li></ol></li>\n'
    '</ol></nav></body>\n'
    '</html>\n'
)


def chapter(title, body):
    return (
        XML
        + '<html xmlns="http://www.w3.org/1999/xhtml" lang="en" xml:lang="en">\n'
        f'<head><title>{title}</title>'
        '<link rel="stylesheet" type="text/css" href="style.css"/></head>\n'
        f'<body>\n<h1>{title}</h1>\n{body}</body>\n'
        '</html>\n'
    )


ONE = chapter(
    "The First Chapter",
    '<p>It begins here, and the figure is <a href="two.xhtml#figure">in the next one</a>.</p>\n'
    '<p>There is more <a href="https://example.com/">elsewhere</a>.</p>\n',
)

TWO = chapter(
    "The Second Chapter",
    '<p>It goes on here, after <a href="one.xhtml">the first</a>.</p>\n'
    '<p id="figure"><img src="figure.png" alt="A ramp of colour"/></p>\n',
)

STYLE = "h1 { color: #603; font-size: 1.4em }\np { margin: 0.5em 0 }\n"

# ---- pages.xps: ECMA-388, two fixed pages ----------------------------------

XPS = "http://schemas.microsoft.com/xps/2005/06"
RELATIONSHIPS = "http://schemas.openxmlformats.org/package/2006/relationships"

CONTENT_TYPES = (
    XML
    + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">\n'
    '  <Default Extension="rels" '
    'ContentType="application/vnd.openxmlformats-package.relationships+xml"/>\n'
    '  <Default Extension="fdseq" '
    'ContentType="application/vnd.ms-package.xps-fixeddocumentsequence+xml"/>\n'
    '  <Default Extension="fdoc" '
    'ContentType="application/vnd.ms-package.xps-fixeddocument+xml"/>\n'
    '  <Default Extension="fpage" '
    'ContentType="application/vnd.ms-package.xps-fixedpage+xml"/>\n'
    '  <Default Extension="png" ContentType="image/png"/>\n'
    '</Types>\n'
)


def relationships(kind, target):
    return (
        XML
        + f'<Relationships xmlns="{RELATIONSHIPS}">\n'
        f'  <Relationship Type="{XPS}/{kind}" Target="{target}" Id="R0"/>\n'
        '</Relationships>\n'
    )


SEQUENCE = (
    XML
    + f'<FixedDocumentSequence xmlns="{XPS}">\n'
    '  <DocumentReference Source="Documents/1/FixedDocument.fdoc"/>\n'
    '</FixedDocumentSequence>\n'
)

FIXED = (
    XML
    + f'<FixedDocument xmlns="{XPS}">\n'
    '  <PageContent Source="Pages/1.fpage"/>\n'
    '  <PageContent Source="Pages/2.fpage"/>\n'
    '</FixedDocument>\n'
)


def fixed_page(width, height, body):
    return (
        XML
        + f'<FixedPage xmlns="{XPS}" Width="{width}" Height="{height}" xml:lang="en">\n'
        f'{body}</FixedPage>\n'
    )


# An L of one colour, and a triangle filled along its base.
FIRST = fixed_page(
    240,
    160,
    '  <Path Data="M 20,20 L 60,20 60,100 140,100 140,140 20,140 Z" Fill="#FF2050A0"/>\n'
    '  <Path Data="M 160,140 L 220,140 190,40 Z" Stroke="#FF000000" StrokeThickness="2">\n'
    '    <Path.Fill>\n'
    '      <LinearGradientBrush MappingMode="Absolute" StartPoint="160,140" EndPoint="220,140">\n'
    '        <LinearGradientBrush.GradientStops>\n'
    '          <GradientStop Color="#FFE04000" Offset="0"/>\n'
    '          <GradientStop Color="#FFF0D000" Offset="1"/>\n'
    '        </LinearGradientBrush.GradientStops>\n'
    '      </LinearGradientBrush>\n'
    '    </Path.Fill>\n'
    '  </Path>\n',
)

# The picture, at three times its size.
SECOND = fixed_page(
    200,
    140,
    '  <Path Data="M 20,20 L 164,20 164,116 20,116 Z">\n'
    '    <Path.Fill>\n'
    '      <ImageBrush ImageSource="/Resources/picture.png" ViewboxUnits="Absolute" '
    'ViewportUnits="Absolute" Viewbox="0,0,48,32" Viewport="20,20,144,96"/>\n'
    '    </Path.Fill>\n'
    '  </Path>\n',
)


# ---- colour.ttf: a TrueType font of one letter in two colours --------------


def table_sum(data):
    """OpenType's checksum: a table's 32-bit words added up."""
    padded = data + b"\0" * (-len(data) % 4)
    return sum(struct.unpack(f">{len(padded) // 4}I", padded)) & 0xFFFFFFFF


def box(x0, y0, x1, y1):
    """A glyph of one contour, a rectangle with its corners as points on it."""
    points = [(x0, y0), (x0, y1), (x1, y1), (x1, y0)]
    out = struct.pack(">hhhhh", 1, x0, y0, x1, y1)
    # The contour's last point, no instructions, and each point's flag.
    out += struct.pack(">HH", 3, 0) + b"\1" * 4
    for axis in (0, 1):
        last = 0
        for point in points:
            out += struct.pack(">h", point[axis] - last)
            last = point[axis]
    return out + b"\0" * (-len(out) % 4)


def font():
    """`A` is glyph 1, a square drawn as glyphs 2 and 3 over each other in the
    two colours of either palette; a space is glyph 4 and nothing."""
    glyphs = [box(100, 0, 500, 700), box(50, 0, 750, 700), box(50, 0, 750, 700),
              box(200, 150, 600, 550), b""]
    places = [sum(map(len, glyphs[:count])) for count in range(len(glyphs) + 1)]
    names = [(1, "Two Colours"), (2, "Regular"), (6, "TwoColours-Regular")]
    texts = [text.encode("utf-16-be") for _, text in names]
    records = b"".join(
        struct.pack(">HHHHHH", 3, 1, 0x409, names[at][0], len(texts[at]),
                    sum(map(len, texts[:at])))
        for at in range(len(names))
    )
    # A segment for the space, one for the letter and the one that ends them.
    segments = [(32, 32, 4 - 32), (65, 65, 1 - 65), (0xFFFF, 0xFFFF, 1)]
    count = len(segments)
    mapping = struct.pack(">HHHHHHH", 4, 16 + 8 * count, 0, 2 * count, 4, 1, 2 * count - 4)
    mapping += b"".join(struct.pack(">H", last) for _, last, _ in segments) + b"\0\0"
    mapping += b"".join(struct.pack(">H", first) for first, _, _ in segments)
    mapping += b"".join(struct.pack(">H", delta & 0xFFFF) for _, _, delta in segments)
    mapping += b"\0\0" * count
    tables = {
        # A glyph's layers, each a glyph and its place in the palette.
        b"COLR": struct.pack(">HHIIH", 0, 1, 14, 20, 2)
        + struct.pack(">HHH", 1, 0, 2)
        + struct.pack(">HHHH", 2, 0, 3, 1),
        # Two palettes of two colours, blue, green, red and alpha each.
        b"CPAL": struct.pack(">HHHHIHH", 0, 2, 2, 4, 16, 0, 2)
        + bytes([160, 80, 32, 255, 0, 200, 240, 255, 0, 0, 0, 255, 255, 255, 255, 128]),
        b"cmap": struct.pack(">HHHHI", 0, 1, 3, 1, 12) + mapping,
        b"glyf": b"".join(glyphs),
        b"head": struct.pack(">IIIIHHQQhhhhHHhhh", 0x10000, 0x10000, 0, 0x5F0F3CF5, 11, 1000,
                             3818448000, 3818448000, 50, 0, 750, 700, 0, 8, 2, 1, 0),
        b"hhea": struct.pack(">IhhhHhhhhhhhhhhhH", 0x10000, 800, -200, 0, 800, 0, 0, 750,
                             1, 0, 0, 0, 0, 0, 0, 0, 5),
        b"hmtx": b"".join(struct.pack(">Hh", *one)
                          for one in [(600, 100), (800, 50), (800, 50), (800, 200), (300, 0)]),
        b"loca": b"".join(struct.pack(">I", place) for place in places),
        b"maxp": struct.pack(">IHHHHHHHHHHHHHH", 0x10000, 5, 4, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0),
        b"name": struct.pack(">HHH", 0, len(names), 6 + len(records)) + records + b"".join(texts),
        b"post": struct.pack(">IIhhIIIII", 0x30000, 0, -100, 50, 0, 0, 0, 0, 0),
    }
    head = struct.pack(">IHHHH", 0x10000, len(tables), 128, 3, 16 * len(tables) - 128)
    listed, body = b"", b""
    at = len(head) + 16 * len(tables)
    for tag, data in tables.items():
        listed += tag + struct.pack(">III", table_sum(data), at + len(body), len(data))
        body += data + b"\0" * (-len(data) % 4)
    whole = bytearray(head + listed + body)
    # `head`'s checkSumAdjustment, which makes the whole font's sum a constant.
    adjusted = (0xB1B0AFBA - table_sum(bytes(whole))) & 0xFFFFFFFF
    place = whole.index(struct.pack(">I", 0x5F0F3CF5)) - 4
    whole[place:place + 4] = struct.pack(">I", adjusted)
    return bytes(whole)


def main(folder):
    folder = Path(folder)
    (folder / "colour.ttf").write_bytes(font())
    drawn = picture(48, 32, ramp)
    (folder / "picture.png").write_bytes(drawn)
    package(
        folder / "book.epub",
        [
            # OCF 3.3 4.3.2: the first entry, stored, twenty bytes.
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("EPUB/package.opf", OPF),
            ("EPUB/nav.xhtml", NAV),
            ("EPUB/one.xhtml", ONE),
            ("EPUB/two.xhtml", TWO),
            ("EPUB/style.css", STYLE),
            ("EPUB/figure.png", drawn),
        ],
    )
    package(
        folder / "pages.xps",
        [
            ("[Content_Types].xml", CONTENT_TYPES),
            ("_rels/.rels", relationships("fixedrepresentation", "/Sequence.fdseq")),
            ("Sequence.fdseq", SEQUENCE),
            ("Documents/1/FixedDocument.fdoc", FIXED),
            ("Documents/1/Pages/1.fpage", FIRST),
            ("Documents/1/Pages/2.fpage", SECOND),
            (
                "Documents/1/Pages/_rels/2.fpage.rels",
                relationships("required-resource", "/Resources/picture.png"),
            ),
            ("Resources/picture.png", drawn),
        ],
    )
    package(
        folder / "comic.cbz",
        [
            ("ComicInfo.xml", XML + "<ComicInfo><Title>Two Panels</Title></ComicInfo>\n"),
            ("panel 1.png", picture(40, 30, stripes)),
            ("panel 2.png", picture(30, 44, ramp)),
        ],
    )


if __name__ == "__main__":
    main(sys.argv[1])
