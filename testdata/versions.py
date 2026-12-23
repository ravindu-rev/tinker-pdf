"""Write testdata/versions/: two versions of one document.

Layout aid only, as form-fields.py is: every object, every line and where each
stands is written out by hand here, and what this program computes is where each
object landed, so the cross-reference table (7.5.4) names real offsets. It
adjudicates nothing (ruling 13): what the second version changed is listed at its
text below, and the tests that compare the two are what hold it.
"""

import sys
from pathlib import Path

# A lease of a page and a half, in lines as they are set, a paragraph each list.
LEASE_1 = [
    [
        [
            "The landlord lets the house at 4 Mill Lane to the",
            "tenant for one year, from the first of March.",
        ],
        [
            "The rent is 1,150 a month. It is paid on the first",
            "day of each month, to the account the landlord",
            "names.",
        ],
        [
            "The tenant pays for gas, water and electricity. The",
            "telephone is in the tenant's name.",
        ],
        [
            "The landlord keeps the roof, the gutters and the",
            "outer walls in good repair.",
        ],
    ],
    [
        ["The tenant may keep a cat in the house, but no dog."],
        [
            "Either of them may end this lease by three months'",
            "notice in writing.",
        ],
        ["Signed in two copies, one for each of them."],
    ],
]

# The same lease with, in the order of its text: "one year" now "two years";
# "1,150" now "1,200"; "in advance," put in; the sentence about the telephone
# taken out; the paragraph about the roof moved to stand after the one about the
# notice, and "the outer" in it now "all"; the one about the notice set in bold;
# and a paragraph about the garden put in. So the lines break in other places,
# and the pages too.
LEASE_2 = [
    [
        [
            "The landlord lets the house at 4 Mill Lane to the",
            "tenant for two years, from the first of March.",
        ],
        [
            "The rent is 1,200 a month. It is paid in advance,",
            "on the first day of each month, to the account the",
            "landlord names.",
        ],
        ["The tenant pays for gas, water and electricity."],
        ["The tenant may keep a cat in the house, but no dog."],
        [
            "*Either of them may end this lease by three",
            "*months' notice in writing.",
        ],
    ],
    [
        [
            "The landlord keeps the roof, the gutters and all",
            "walls in good repair.",
        ],
        [
            "The garden is for both houses, and each of them",
            "cuts half of the grass.",
        ],
        ["Signed in two copies, one for each of them."],
    ],
]

HEAD = "Lease of 4 Mill Lane"

# 14.4's identifiers: the document's own, which both versions have, and each
# version's. Fixed rather than random, so the bytes are the same wherever this
# is run.
LEASE_ID = b"<0123456789abcdef0123456789abcdef>"
SECOND_ID = b"<fedcba9876543210fedcba9876543210>"


def shown(font, size, x, y, text):
    """One line of text, 9.4.3's Tj, a literal string with nothing to escape."""
    return b"BT /%s %d Tf %d %d Td (%s) Tj ET\n" % (font, size, x, y, text.encode("ascii"))


def content(paragraphs, number, count):
    """A page: its running head, its paragraphs and its number."""
    out = shown(b"F1", 9, 50, 270, HEAD)
    y = 230
    for paragraph in paragraphs:
        for line in paragraph:
            font, line = (b"F2", line[1:]) if line.startswith("*") else (b"F1", line)
            out += shown(font, 11, 50, y, line)
            y -= 14
        y -= 6
    return out + shown(b"F1", 9, 156, 16, "Page %d of %d" % (number, count))


def build(pages, version):
    kids = [5 + 2 * at for at in range(len(pages))]
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Count %d /Kids [%s] >>"
        % (len(pages), b" ".join(b"%d 0 R" % kid for kid in kids)),
        3: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica "
        b"/Encoding /WinAnsiEncoding >>",
        4: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold "
        b"/Encoding /WinAnsiEncoding >>",
    }
    for at, paragraphs in enumerate(pages):
        kid = kids[at]
        objects[kid] = (
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 360 288]\n"
            b"   /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >>\n"
            b"   /Contents %d 0 R >>" % (kid + 1)
        )
        data = content(paragraphs, at + 1, len(pages))
        objects[kid + 1] = b"<< /Length %d >>\nstream\n%sendstream" % (len(data), data)

    out = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, objects[number])
    start = len(out)
    size = len(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for number in range(1, size):
        out += b"%010d 00000 n \n" % offsets[number]
    out += b"trailer\n<< /Size %d /Root 1 0 R /ID [%s %s] >>\n" % (size, LEASE_ID, version)
    out += b"startxref\n%d\n%%%%EOF\n" % start
    return bytes(out)


def main():
    if len(sys.argv) != 2:
        print("usage: versions.py <directory>", file=sys.stderr)
        return 2
    directory = Path(sys.argv[1])
    directory.mkdir(parents=True, exist_ok=True)
    versions = [
        ("lease-1.pdf", LEASE_1, LEASE_ID),
        ("lease-2.pdf", LEASE_2, SECOND_ID),
    ]
    for name, pages, version in versions:
        data = build(pages, version)
        (directory / name).write_bytes(data)
        print("wrote %s, %d bytes" % (name, len(data)))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
