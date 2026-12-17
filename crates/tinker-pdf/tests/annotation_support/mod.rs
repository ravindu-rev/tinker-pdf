//! The subtype fixture page FT-27.1's tests read and FT-27.3's fingerprint
//! hashes: one annotation of each subtype `AnnotationKind` names but
//! `/Popup`, each appearance writing its subtype's name, then a pop-up, a
//! hidden annotation, a two-state one and one whose text is a marked
//! sequence. `annotation_text.rs` and `determinism.rs` share it, so the
//! fingerprint is over the page the tests read. The page is written out byte
//! by byte, so each appearance and where 12.5.5 puts it is visible here.
//!
//! # Why the allow
//!
//! Each test binary that takes this module compiles its own copy and uses a
//! different subset of it.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

/// The 27 subtypes `AnnotationKind` names but `/Popup`, each as `/Subtype`
/// spells it.
pub const SUBTYPES: [&str; 27] = [
    "Text",
    "Link",
    "FreeText",
    "Line",
    "Square",
    "Circle",
    "Polygon",
    "PolyLine",
    "Highlight",
    "Underline",
    "Squiggly",
    "StrikeOut",
    "Caret",
    "Stamp",
    "Ink",
    "FileAttachment",
    "Sound",
    "Movie",
    "Screen",
    "Widget",
    "PrinterMark",
    "TrapNet",
    "Watermark",
    "Redact",
    "3D",
    "Projection",
    "RichMedia",
];

/// A document of `objects`, numbered from one, the first its catalog.
pub fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A form XObject of box `[0 0 50 10]` drawing `content`, its font `/F0`
/// object 4.
pub fn appearance(content: &str) -> Vec<u8> {
    let mut out = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 50 10] \
         /Resources << /Font << /F0 4 0 R >> >> /Length {} >>\nstream\n",
        content.len()
    )
    .into_bytes();
    out.extend_from_slice(content.as_bytes());
    out.extend_from_slice(b"\nendstream");
    out
}

/// The appearance that writes `text` at 8 points, two units in and three up
/// in its box.
pub fn writing(text: &str) -> Vec<u8> {
    appearance(&format!("BT /F0 8 Tf 2 3 Td ({text}) Tj ET"))
}

/// Where annotation `at`'s `/Rect` starts: a grid of four columns, each
/// rectangle twice its appearance's box, 100 by 20.
pub fn corner(at: usize) -> (f64, f64) {
    (
        10.0 + 140.0 * (at % 4) as f64,
        740.0 - 40.0 * (at / 4) as f64,
    )
}

/// The annotations of [`page_of_every_kind`], in `/Annots` order after the
/// 27 subtypes: a pop-up, a hidden one, one of two states showing `/On`, and
/// one whose text is a marked sequence.
pub const POPUP: usize = 27;
pub const HIDDEN: usize = 28;
pub const STATES: usize = 29;
pub const MARKED: usize = 30;

/// The object number of annotation `at`'s appearance: annotations from 10,
/// each followed by its appearance.
pub fn appearance_object(at: usize) -> u32 {
    11 + 2 * at as u32
}

/// A page of 600 by 800 points whose content writes `Page` and whose
/// `/Annots` are one annotation of each subtype, each appearance writing
/// its subtype's name, then [`POPUP`], [`HIDDEN`], [`STATES`] and
/// [`MARKED`]. The two-state annotation's `/Off` appearance is the last
/// object.
pub fn page_of_every_kind() -> Vec<u8> {
    let count = MARKED + 1;
    let off_object = 10 + 2 * count;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] \
             /Resources << /Font << /F0 4 0 R >> >> /Contents 5 0 R /Annots [{}] >>",
            (0..count)
                .map(|at| format!("{} 0 R", 10 + 2 * at))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        {
            let content = "BT /F0 12 Tf 10 780 Td (Page) Tj ET";
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .into_bytes()
        },
    ];
    // Objects 6 to 9 are unused, so annotation `at` is object 10 + 2 at.
    for _ in 6..10 {
        objects.push(b"null".to_vec());
    }
    for at in 0..count {
        let (x, y) = corner(at);
        let rect = format!("/Rect [{x} {y} {} {}]", x + 100.0, y + 20.0);
        let ap = appearance_object(at);
        let (subtype, extra, drawn) = match at {
            POPUP => ("Popup", String::new(), writing("Popup")),
            HIDDEN => ("Square", " /F 2".to_owned(), writing("Hidden")),
            STATES => (
                "Widget",
                format!(" /AS /On /AP << /N << /On {ap} 0 R /Off {off_object} 0 R >> >>"),
                writing("On state"),
            ),
            MARKED => (
                "Square",
                String::new(),
                appearance("/Span << /MCID 7 >> BDC BT /F0 8 Tf 2 3 Td (Marked) Tj ET EMC"),
            ),
            _ => {
                let subtype = SUBTYPES.get(at).copied().unwrap_or("Square");
                (subtype, String::new(), writing(subtype))
            }
        };
        let ap_entry = if at == STATES {
            String::new()
        } else {
            format!(" /AP << /N {ap} 0 R >>")
        };
        objects.push(
            format!("<< /Type /Annot /Subtype /{subtype} {rect}{ap_entry}{extra} >>").into_bytes(),
        );
        objects.push(drawn);
    }
    objects.push(writing("Off state"));
    pdf(&objects)
}
