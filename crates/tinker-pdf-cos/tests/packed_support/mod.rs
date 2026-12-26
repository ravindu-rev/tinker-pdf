//! A file whose objects lie in object streams (7.5.7), written by hand as no
//! writer here writes one: two streams with numbers among those of the objects,
//! each with its objects in no order of their numbers, and one that says that it
//! extends the other.

#![allow(dead_code)]

use std::collections::BTreeMap;

/// An object of a file: its number, and its text without the lines that frame it.
pub type Numbered = (u32, &'static str);

/// The objects of [`packed`] that lie by themselves in the file.
pub const LOOSE: [Numbered; 3] = [
    (
        3,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources 10 0 R /Contents 4 0 R >>",
    ),
    (
        4,
        "<< /Length 58 >>\nstream\n/G1 gs BT /F1 12 Tf 20 50 Td (packed and kept) Tj ET 0 g   \nendstream",
    ),
    (9, "<< /Type /ExtGState /CA 0.5 /ca 0.5 >>"),
];

/// The object streams of [`packed`], each with its number and its objects in the
/// order it has them.
pub const STREAMS: [(u32, &[Numbered]); 2] = [
    (
        5,
        &[
            (
                7,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            ),
            (1, "<< /Type /Catalog /Pages 2 0 R /Lang (en) >>"),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        ],
    ),
    (
        6,
        &[
            (10, "<< /Font << /F1 7 0 R >> /ExtGState << /G1 9 0 R >> >>"),
            (8, "<< /Title (Of a few parts) /Producer (by hand) >>"),
        ],
    ),
];

/// A file of one page, of [`LOOSE`] and [`STREAMS`].
pub fn packed() -> Vec<u8> {
    let mut out = b"%PDF-1.5\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut rows = BTreeMap::from([(0u32, (0u8, 0u32, 65_535u16))]);
    for (num, text) in LOOSE {
        rows.insert(num, (1, out.len() as u32, 0));
        out.extend_from_slice(format!("{num} 0 obj\n{text}\nendobj\n").as_bytes());
    }
    for (stream, objects) in STREAMS {
        let (mut prologue, mut body) = (String::new(), String::new());
        for (index, (num, text)) in objects.iter().enumerate() {
            rows.insert(*num, (2, stream, index as u16));
            prologue.push_str(&format!("{num} {}\n", body.len()));
            body.push_str(text);
            body.push('\n');
        }
        let extends = if stream == 6 { " /Extends 5 0 R" } else { "" };
        rows.insert(stream, (1, out.len() as u32, 0));
        out.extend_from_slice(
            format!(
                "{stream} 0 obj\n<< /Type /ObjStm /N {} /First {}{extends} /Length {} >>\n\
                 stream\n{prologue}{body}\nendstream\nendobj\n",
                objects.len(),
                prologue.len(),
                prologue.len() + body.len()
            )
            .as_bytes(),
        );
    }
    let (num, at) = (11u32, out.len());
    rows.insert(num, (1, at as u32, 0));
    let mut table = Vec::new();
    for (kind, second, third) in rows.values() {
        table.push(*kind);
        table.extend_from_slice(&second.to_be_bytes());
        table.extend_from_slice(&third.to_be_bytes());
    }
    let id = "<00112233445566778899AABBCCDDEEFF>";
    out.extend_from_slice(
        format!(
            "{num} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Root 1 0 R /Info 8 0 R \
             /ID [{id} {id}] /Length {} >>\nstream\n",
            rows.len(),
            table.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(&table);
    out.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}
