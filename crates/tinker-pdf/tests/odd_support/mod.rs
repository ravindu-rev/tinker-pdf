//! A file with every value that is easily spelled as another, written by hand as no
//! writer here writes one: strings that look like comments and like the end of an object,
//! line ends in them, bytes that are no text, names of any bytes, reals of any size, a
//! comment inside an object, streams that hold objects or have a filter that nothing
//! undoes, and an object at another generation than the first.

#![allow(dead_code)]

/// The objects of [`odd`]: each with its number, its generation and its text.
const OBJECTS: [(u32, u16, &[u8]); 9] = [
    (
        1,
        0,
        b"<< /Type /Catalog /Pages 2 0 R /Odd 5 0 R /Kept [6 0 R 7 0 R 8 0 R 9 3 R 40 0 R] >>",
    ),
    (2, 0, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
    (
        3,
        0,
        b"<< /Type /Page % (of) << three >> endobj\r\n/Parent 2 0 R\r\n/MediaBox [0 0 200 100.0]\r\n\
          /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>\r\n\
          /Contents 4 0 R >>",
    ),
    // Its text ends in no line, and has in it what ends an object.
    (
        4,
        0,
        b"<< /Length 86 >>\nstream\nBT /F1 12 Tf 20 50 Td (odd) Tj ET\n% endstream endobj % was 9 9\n\
          %5 0 obj << >> endobj\r%\nendstream",
    ),
    (
        5,
        0,
        b"[ (% was 9 9) (endobj % was 1 0) (a\\r\\nb) (one\ntwo\r\nthree\rfour) (tab\tand \\(one\\) (two))\n\
          (\\000\\0011\\377\\b\\f) (\x00\x7F\x80\xFF) (back\\\\slash) () <0A0D25> <> (goes \\\non)\n\
          /A#20B /#25#20was /Caf#C3#A9 /p#28 / /n#23 /K\n\
          5.0 5. -.5 +7 7 -0.0 0.1234567890123456789 595.2755905511811 90271859097.674279\n\
          1234567890123 .00000000000000000001 123456789012345678901234567890.\n\
          true false null << /K null /L [] /M << >> /N [[(a) /B] << /C 1.0 >>] >> ]",
    ),
    // A filter that no reader has.
    (6, 0, b"<< /Filter /Mystery /Length 9 >>\nstream\nmystery\r\n\nendstream"),
    // Its data in hexadecimal digits, and then in a codec of images.
    (
        7,
        0,
        b"<< /Filter [/AHx /CCF] /DecodeParms [null << /K 0 /Columns 8 /Rows 1 >>] /Length 5 >>\n\
          stream\n35 9>\nendstream",
    ),
    // No digits, which leaves what is read of it a guess.
    (8, 0, b"<< /Filter /ASCIIHexDecode /Length 6 >>\nstream\n41zz4>\nendstream"),
    (9, 3, b"<< /Of 5 0 R /And [9 3 R (three)] >>"),
];

/// A file of one page, of [`OBJECTS`].
pub fn odd() -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", OBJECTS.len() + 1);
    for (num, generation, text) in OBJECTS {
        table += &format!("{:010} {generation:05} n \n", out.len());
        out.extend_from_slice(format!("{num} {generation} obj\n").as_bytes());
        out.extend_from_slice(text);
        out.extend_from_slice(b"\nendobj\n");
    }
    let at = out.len();
    let id = "<00112233445566778899AABBCCDDEEFF>";
    table += &format!(
        "trailer\n<< /Size {} /Root 1 0 R /ID [{id} {id}] >>\nstartxref\n{at}\n%%EOF\n",
        OBJECTS.len() + 1
    );
    out.extend_from_slice(table.as_bytes());
    out
}
