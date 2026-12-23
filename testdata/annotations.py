"""Write testdata/annotations.pdf.

Layout aid only: every byte of every object below is written out by hand here,
the lengths and the checksums of the embedded files among them; all this
program computes is where each object landed, so the cross-reference table
(7.5.4) names real offsets. Ruling 13's line is between supplying and
adjudicating -- nothing here says whether the result is right. What says that
is the_committed_fixture_is_the_document_these_tests_assume in
tools/tpdf/src/annots.rs, which opens the committed bytes with this engine and
holds them to the strict validator and to the annotations and files below.

The document: two pages somebody has marked up. On the first a link, a
highlight, a note with its pop-up window and a hidden reply to it, a stamp, a
square that is shown and not printed, a circle that is printed and not shown,
an attached file, and an underline that the page holds in place (an entry of
/Annots is any dictionary, an object of its own or not). On the second a line
and a link to a URI. The underline and the line have no appearance, and the
rest that a reader draws have. Two files are embedded in the document besides
the one that is attached to the page.
"""

import sys
from pathlib import Path

OBJECTS = {}


def stream(entries, data):
    return (
        b"<< " + entries + b" /Length " + str(len(data)).encode() + b" >>\nstream\n"
        + data
        + b"\nendstream"
    )


OBJECTS[1] = b"<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 5 0 R >> >>"

OBJECTS[2] = b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>"

# The underline is held in place, so nothing can refer to it.
OBJECTS[3] = (
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200]\n"
    b"   /Resources << /Font << /Helv 6 0 R >> >>\n"
    b"   /Contents 7 0 R\n"
    b"   /Annots [9 0 R 10 0 R 12 0 R 14 0 R 15 0 R 16 0 R 18 0 R 20 0 R 22 0 R\n"
    b"            << /Type /Annot /Subtype /Underline /Rect [20 106 120 122] /F 4\n"
    b"               /QuadPoints [20 122 120 122 20 106 120 106] /C [0 0.5 0.2]\n"
    b"               /T (Ben) >>] >>"
)

OBJECTS[4] = (
    b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200]\n"
    b"   /Resources << /Font << /Helv 6 0 R >> >>\n"
    b"   /Contents 8 0 R /Annots [24 0 R 25 0 R] >>"
)

# The keys of a name tree are in order (7.9.6).
OBJECTS[5] = b"<< /Names [(readings) 26 0 R (remarks) 28 0 R] >>"

OBJECTS[6] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"

OBJECTS[7] = stream(
    b"",
    b"BT /Helv 12 Tf 20 163 Td (The figures are overleaf) Tj\n"
    b"0 -27 Td (The river was high at noon) Tj\n"
    b"0 -26 Td (and fell by night) Tj ET\n"
    b"0.7 0.85 1 rg 170 90 110 30 re f",
)

OBJECTS[8] = stream(
    b"",
    b"BT /Helv 12 Tf 20 163 Td (Levels by the hour) Tj ET\n"
    b"0.7 0.85 1 rg 40 40 40 42 re 100 40 40 47 re 160 40 40 51 re f",
)

# A link to the second page (12.5.6.5), with no border.
OBJECTS[9] = (
    b"<< /Type /Annot /Subtype /Link /Rect [20 158 170 176] /F 4\n"
    b"   /Border [0 0 0] /Dest [4 0 R /Fit] >>"
)

# A highlight (12.5.6.10), its quadrilateral upper left, upper right, lower
# left, lower right, and its look, which multiplies the text under it.
OBJECTS[10] = (
    b"<< /Type /Annot /Subtype /Highlight /Rect [20 132 180 148] /F 4\n"
    b"   /QuadPoints [20 148 180 148 20 132 180 132] /C [1 0.9 0.2]\n"
    b"   /T (Ada) /Contents (Which day was this?) /M (D:20260301090000Z)\n"
    b"   /AP << /N 11 0 R >> >>"
)

OBJECTS[11] = stream(
    b"/Type /XObject /Subtype /Form /BBox [20 132 180 148]\n"
    b"   /Resources << /ExtGState << /Over << /BM /Multiply >> >> >>",
    b"/Over gs 1 0.9 0.2 rg 20 132 160 16 re f",
)

# A note (12.5.6.4) and its window (12.5.6.14), which name each other.
OBJECTS[12] = (
    b"<< /Type /Annot /Subtype /Text /Rect [250 160 270 180] /F 28 /Name /Comment\n"
    b"   /C [1 0.8 0.3] /T (Ada) /Subj (Readings) /Popup 14 0 R\n"
    b"   /Contents (Check these against the table.)\n"
    b"   /CreationDate (D:20260301090500Z) /M (D:20260301091000Z)\n"
    b"   /AP << /N 13 0 R >> >>"
)

OBJECTS[13] = stream(
    b"/Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << >>",
    b"1 0.8 0.3 rg 0.3 G 1 1 18 18 re B 4 13 m 16 13 l 4 8 m 12 8 l S",
)

OBJECTS[14] = (
    b"<< /Type /Annot /Subtype /Popup /Rect [180 95 290 155] /F 28\n"
    b"   /Parent 12 0 R /Open false >>"
)

# A reply to it (Table 170), hidden, as one that a thread shows is.
OBJECTS[15] = (
    b"<< /Type /Annot /Subtype /Text /Rect [250 160 270 180] /F 30\n"
    b"   /IRT 12 0 R /RT /R /T (Ben) /Contents (They agree.)\n"
    b"   /M (D:20260302080000Z) /AP << /N 13 0 R >> >>"
)

# A stamp (12.5.6.12), its look drawn at half its size.
OBJECTS[16] = (
    b"<< /Type /Annot /Subtype /Stamp /Rect [20 20 100 50] /F 4 /Name /Approved\n"
    b"   /T (Ada) /AP << /N 17 0 R >> >>"
)

OBJECTS[17] = stream(
    b"/Type /XObject /Subtype /Form /BBox [0 0 40 15] /Resources << >>",
    b"0.1 0.6 0.3 RG 2 w 1 1 38 13 re S 0.1 0.6 0.3 rg 5 5 30 5 re f",
)

# Shown and not printed: neither Print, bit 3, nor NoView, bit 6 (12.5.3).
OBJECTS[18] = (
    b"<< /Type /Annot /Subtype /Square /Rect [120 20 160 50] /F 0\n"
    b"   /C [0.8 0.1 0.1] /IC [1 0.8 0.8] /BS << /W 2 >>\n"
    b"   /AP << /N 19 0 R >> >>"
)

OBJECTS[19] = stream(
    b"/Type /XObject /Subtype /Form /BBox [120 20 160 50] /Resources << >>",
    b"0.8 0.1 0.1 RG 1 0.8 0.8 rg 2 w 121 21 38 28 re B",
)

# Printed and not shown: both.
OBJECTS[20] = (
    b"<< /Type /Annot /Subtype /Circle /Rect [180 20 220 50] /F 36\n"
    b"   /C [0.1 0.1 0.8] /IC [0.8 0.8 1] /BS << /W 2 >>\n"
    b"   /AP << /N 21 0 R >> >>"
)

OBJECTS[21] = stream(
    b"/Type /XObject /Subtype /Form /BBox [180 20 220 50] /Resources << >>",
    b"0.1 0.1 0.8 RG 0.8 0.8 1 rg 2 w\n"
    b"219 35 m 219 42.7 210.5 49 200 49 c 189.5 49 181 42.7 181 35 c\n"
    b"181 27.3 189.5 21 200 21 c 210.5 21 219 27.3 219 35 c b",
)

# A file attached to the page (12.5.6.15).
OBJECTS[22] = (
    b"<< /Type /Annot /Subtype /FileAttachment /Rect [250 25 264 45] /F 28\n"
    b"   /Name /Paperclip /C [0.2 0.2 0.2] /T (Ben) /Contents (Where it was read.)\n"
    b"   /FS 30 0 R /AP << /N 23 0 R >> >>"
)

OBJECTS[23] = stream(
    b"/Type /XObject /Subtype /Form /BBox [0 0 14 20] /Resources << >>",
    b"0.2 G 1.5 w 1 J 3 14 m 3 5 l 3 1 11 1 11 5 c 11 16 l 11 19 6 19 6 16 c 6 7 l S",
)

# A line (12.5.6.7), which has no look, and a link to a URI (12.6.4.7).
OBJECTS[24] = (
    b"<< /Type /Annot /Subtype /Line /Rect [35 84 205 100] /F 4\n"
    b"   /L [40 88 200 96] /C [0.8 0.1 0.1] /BS << /W 2 >> /T (Ada)\n"
    b"   /Contents (It rose all day.) >>"
)

OBJECTS[25] = (
    b"<< /Type /Annot /Subtype /Link /Rect [20 158 130 176] /F 4 /Border [0 0 1]\n"
    b"   /A << /S /URI /URI (https://example.org/levels) >> >>"
)

# Three embedded files (7.11.4), each a file specification and its stream,
# whose /CheckSum is the MD5 of its bytes (Table 46).
OBJECTS[26] = (
    b"<< /Type /Filespec /F (readings.csv) /UF (readings.csv)\n"
    b"   /Desc (The level at each hour) /EF << /F 27 0 R /UF 27 0 R >> >>"
)

OBJECTS[27] = stream(
    b"/Type /EmbeddedFile /Subtype /text#2Fcsv /Params << /Size 32\n"
    b"   /CheckSum <5f9cdb29b661cb33591c517f5d6e0675>\n"
    b"   /CreationDate (D:20260301080000Z) /ModDate (D:20260301083000Z) >>",
    b"hour,level\n1,0.42\n2,0.47\n3,0.51\n",
)

OBJECTS[28] = (
    b"<< /Type /Filespec /F (remarks.txt) /UF (remarks.txt)\n"
    b"   /EF << /F 29 0 R >> >>"
)

OBJECTS[29] = stream(
    b"/Type /EmbeddedFile /Subtype /text#2Fplain /Params << /Size 27\n"
    b"   /CheckSum <3bb55b0554936bfdf2b43f78dba9914c> >>",
    b"Read at low tide, by hand.\n",
)

OBJECTS[30] = (
    b"<< /Type /Filespec /F (bank.txt) /UF (bank.txt)\n"
    b"   /EF << /F 31 0 R >> >>"
)

OBJECTS[31] = stream(
    b"/Type /EmbeddedFile /Subtype /text#2Fplain /Params << /Size 28\n"
    b"   /CheckSum <3831db31f155311515eb1a959cb4cde0> >>",
    b"The bank rises to the east.\n",
)

# Two 16-byte identifiers, fixed rather than random: this file is committed, so
# it has to be the same bytes every time anybody regenerates it (ruling 4).
FILE_ID = b"<fedcba9876543210fedcba9876543210>"


def build():
    out = bytearray()
    out += b"%PDF-1.7\n"
    # 7.5.2: four bytes above 127, so transfer software does not treat the
    # file as text.
    out += b"%\xe2\xe3\xcf\xd3\n"

    offsets = {}
    for number in sorted(OBJECTS):
        offsets[number] = len(out)
        out += str(number).encode() + b" 0 obj\n"
        out += OBJECTS[number]
        out += b"\nendobj\n"

    startxref = len(out)
    highest = max(OBJECTS)
    out += b"xref\n"
    out += b"0 " + str(highest + 1).encode() + b"\n"
    out += b"0000000000 65535 f \n"
    for number in range(1, highest + 1):
        out += ("%010d 00000 n \n" % offsets[number]).encode()
    out += b"trailer\n"
    out += (
        b"<< /Size "
        + str(highest + 1).encode()
        + b" /Root 1 0 R /ID ["
        + FILE_ID
        + b" "
        + FILE_ID
        + b"] >>\n"
    )
    out += b"startxref\n"
    out += str(startxref).encode() + b"\n"
    out += b"%%EOF\n"
    return bytes(out)


def main():
    if len(sys.argv) != 2:
        print("usage: annotations.py <out.pdf>", file=sys.stderr)
        return 2
    Path(sys.argv[1]).write_bytes(build())
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
