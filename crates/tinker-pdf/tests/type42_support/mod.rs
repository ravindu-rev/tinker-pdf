//! Type 42 programs around a synthesised face, as Adobe's TN #5012 writes
//! them, and the pages that embed them
//! (`docs/design/type42-and-multiple-master.md`): what `type42_fonts.rs` holds
//! to their `/FontFile2` twins and `determinism.rs` fingerprints.
//!
//! The face is `render_support`'s [`curvy_font`], handed in by the caller,
//! so nothing here is vendored. A program's `/CharStrings` are read off the
//! face's own `cmap`, so a glyph a name reaches is the glyph the character
//! that name stands for reaches in a `/FontFile2` twin.
//!
//! [`curvy_font`]: ../render_support/fn.curvy_font.html

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

use tinker_pdf_font::{base_glyph_name, BaseEncoding, Sfnt};

/// How a program's `/sfnts` strings are written (TN #5012 section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strings {
    /// `<…>`, thirty-two hexadecimal digits a line.
    Hex,
    /// `<n> RD` and one space, then the `n` bytes.
    Binary,
}

/// A program's built-in `/Encoding` (TN #5012 Table 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltIn {
    /// `StandardEncoding`.
    Standard,
    /// A 256-entry array, `.notdef` but for the codes `WinAnsiEncoding`
    /// names from 32 to 126, set by `dup <code> /<name> put`.
    WinAnsi,
}

/// The glyph name `WinAnsiEncoding` gives `code` (Annex D.2), where it gives
/// one.
pub fn win_ansi_name(code: u8) -> Option<&'static str> {
    base_glyph_name(BaseEncoding::WinAnsi, code)
}

/// A Type 42 program around `face`, its `/sfnts` written as `strings` and cut
/// in two at an even offset inside the face, each string padded to an odd
/// length as section 4.2 pads one; `/Encoding` the `built_in` one; and
/// `/CharStrings` naming `.notdef` glyph 0 and, for each code from 32 to 126
/// that `WinAnsiEncoding` names, that name the glyph the face's `cmap` gives
/// the code's character, so a code reaches through its name the glyph its
/// character reaches through the `cmap`.
pub fn program(face: &[u8], strings: Strings, built_in: BuiltIn) -> Vec<u8> {
    program_named(face, face, strings, built_in)
}

/// [`program`] wrapping `face` with the `/CharStrings` `named_by`'s `cmap`
/// gives, for a face that carries none of its own.
pub fn program_named(face: &[u8], named_by: &[u8], strings: Strings, built_in: BuiltIn) -> Vec<u8> {
    let sfnt = Sfnt::parse(named_by).expect("the face parses");
    // Section 4.2: a string's face data is of even length. The face is padded
    // to an even length, which adds a byte past its last table, and cut at an
    // even offset.
    let mut whole = face.to_vec();
    if whole.len() % 2 == 1 {
        whole.push(0);
    }
    let cut = (whole.len() / 2) & !1;
    let mut sfnts = Vec::new();
    for piece in [&whole[..cut], &whole[cut..]] {
        let mut padded = piece.to_vec();
        padded.push(0);
        match strings {
            Strings::Hex => {
                sfnts.push(b'<');
                for (at, byte) in padded.iter().enumerate() {
                    if at > 0 && at % 16 == 0 {
                        sfnts.push(b'\n');
                    }
                    sfnts.extend_from_slice(format!("{byte:02X}").as_bytes());
                }
                sfnts.extend_from_slice(b">\n");
            }
            Strings::Binary => {
                sfnts.extend_from_slice(format!("{} RD ", padded.len()).as_bytes());
                sfnts.extend_from_slice(&padded);
                sfnts.push(b'\n');
            }
        }
    }

    let encoding = match built_in {
        BuiltIn::Standard => "/Encoding StandardEncoding def\n".to_string(),
        BuiltIn::WinAnsi => {
            let mut out = "/Encoding 256 array\n0 1 255{1 index exch/.notdef put}for\n".to_string();
            for code in 32u8..=126 {
                if let Some(name) = win_ansi_name(code) {
                    out.push_str(&format!("dup {code} /{name} put\n"));
                }
            }
            out.push_str("readonly def\n");
            out
        }
    };

    let mut charstrings = vec![(".notdef".to_string(), 0u16)];
    for code in 32u8..=126 {
        let (Some(name), Some(glyph)) =
            (win_ansi_name(code), sfnt.glyph_for_char(char::from(code)))
        else {
            continue;
        };
        charstrings.push((name.to_string(), glyph));
    }
    // StandardEncoding's names the WinAnsi ones above do not give, so a
    // program read through its built-in StandardEncoding reaches the same
    // glyphs: its quotes.
    for (name, character) in [("quoteright", '\''), ("quoteleft", '`')] {
        if let Some(glyph) = sfnt.glyph_for_char(character) {
            charstrings.push((name.to_string(), glyph));
        }
    }

    let mut out = Vec::new();
    out.extend_from_slice(
        b"%!PS-TrueTypeFont-65536-65536-1\n\
          11 dict begin\n\
          /FontName /Curvy42 def\n",
    );
    out.extend_from_slice(encoding.as_bytes());
    out.extend_from_slice(
        b"/PaintType 0 def\n\
          /FontMatrix [1 0 0 1 0 0] def\n\
          /FontBBox [-500 -300 1500 1000] def\n\
          /FontType 42 def\n\
          /sfnts [\n",
    );
    out.extend_from_slice(&sfnts);
    out.extend_from_slice(
        format!("] def\n/CharStrings {} dict dup begin\n", charstrings.len()).as_bytes(),
    );
    for (name, glyph) in &charstrings {
        out.extend_from_slice(format!("/{name} {glyph} def\n").as_bytes());
    }
    out.extend_from_slice(b"end readonly def\nFontName currentdict end definefont pop\n");
    out
}

/// How a font of a page is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dictionary {
    /// `/Subtype /TrueType`, `/Encoding /WinAnsiEncoding`.
    TrueType,
    /// `/Subtype /Type1`, `/Encoding /WinAnsiEncoding`.
    Type1,
    /// `/Subtype /Type1` naming no `/Encoding`: the program's built-in one.
    Type1BuiltIn,
    /// `/Subtype /Type0`, `/Identity-H`, over a `/CIDFontType2` descendant
    /// with an `/Identity` `/CIDToGIDMap`: a code is a CID is a glyph.
    Cid,
    /// [`Dictionary::Cid`] with a `/CIDFontType0` descendant, a CIDFont whose
    /// program is CFF: no route reaches a Type 42 program's glyph.
    CidType0,
}

/// One font of a page: its resource name, its dictionary, the descriptor key
/// its program is embedded under — `FontFile`, `FontFile2` or `FontFile3` —
/// and the program.
pub struct Embedded<'a> {
    pub name: &'a str,
    pub dictionary: Dictionary,
    pub key: &'a str,
    pub program: Vec<u8>,
}

/// The advance the curvy face gives `code` in a simple font, in thousandths
/// of an em: its `hmtx`'s, over its 1000 units per em.
fn width(face: &Sfnt<'_>, code: u8) -> u16 {
    face.glyph_for_char(char::from(code))
        .and_then(|glyph| face.advance(glyph))
        .unwrap_or(0)
}

/// A document of one `width` by `height` page drawing `content` in `fonts`,
/// each a font of its own with its descriptor and program, `face` the face
/// every program wraps or is, read for the widths each font states; with a
/// cross-reference table.
pub fn page(face: &[u8], fonts: &[Embedded<'_>], content: &str, size: (u32, u32)) -> Vec<u8> {
    let sfnt = Sfnt::parse(face).expect("the face parses");
    let widths: Vec<String> = (32u8..=126)
        .map(|code| width(&sfnt, code).to_string())
        .collect();
    let widths = widths.join(" ");
    let glyphs = sfnt.glyph_count().expect("a glyph count");
    let cid_widths: Vec<String> = (0..glyphs)
        .map(|glyph| sfnt.advance(glyph).unwrap_or(0).to_string())
        .collect();
    let cid_widths = cid_widths.join(" ");

    // 1 the catalog, 2 the page tree, 3 the page, 4 its content; then each
    // font's dictionary, descriptor, program and, for a composite font, its
    // descendant, four objects a font.
    let mut resources = String::new();
    let mut font_objects: Vec<Vec<u8>> = Vec::new();
    for (index, font) in fonts.iter().enumerate() {
        let at = 5 + 4 * index;
        let (dict, descriptor, program, descendant) = (at, at + 1, at + 2, at + 3);
        resources.push_str(&format!("/{} {dict} 0 R ", font.name));
        let simple = |subtype: &str, encoding: &str| {
            format!(
                "<< /Type /Font /Subtype /{subtype} /BaseFont /Curvy {encoding}\
                 /FirstChar 32 /LastChar 126 /Widths [{widths}] /FontDescriptor {descriptor} 0 R >>"
            )
        };
        let dictionary = match font.dictionary {
            Dictionary::TrueType => simple("TrueType", "/Encoding /WinAnsiEncoding "),
            Dictionary::Type1 => simple("Type1", "/Encoding /WinAnsiEncoding "),
            Dictionary::Type1BuiltIn => simple("Type1", ""),
            Dictionary::Cid | Dictionary::CidType0 => format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /Curvy /Encoding /Identity-H \
                 /DescendantFonts [{descendant} 0 R] >>"
            ),
        };
        let cid_subtype = match font.dictionary {
            Dictionary::Cid => Some("CIDFontType2"),
            Dictionary::CidType0 => Some("CIDFontType0"),
            Dictionary::TrueType | Dictionary::Type1 | Dictionary::Type1BuiltIn => None,
        };
        font_objects.push(dictionary.into_bytes());
        font_objects.push(
            format!(
                "<< /Type /FontDescriptor /FontName /Curvy /Flags 32 \
                 /FontBBox [-500 -300 1500 1000] /ItalicAngle 0 /Ascent 750 \
                 /Descent -250 /CapHeight 700 /StemV 80 /{} {program} 0 R >>",
                font.key
            )
            .into_bytes(),
        );
        let mut stream = format!("<< /Length {} >>\nstream\n", font.program.len()).into_bytes();
        stream.extend_from_slice(&font.program);
        stream.extend_from_slice(b"\nendstream");
        font_objects.push(stream);
        // A simple font has no descendant, and its fourth object is a null,
        // so that no font object stands unshown beside it.
        font_objects.push(match cid_subtype {
            Some(cid_subtype) => format!(
                "<< /Type /Font /Subtype /{cid_subtype} /BaseFont /Curvy \
                 /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
                 /FontDescriptor {descriptor} 0 R /CIDToGIDMap /Identity /DW 0 \
                 /W [0 [{cid_widths}]] >>"
            )
            .into_bytes(),
            None => b"null".to_vec(),
        });
    }

    let (w, h) = size;
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] \
             /Resources << /Font << {resources}>> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
    ];
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(content.as_bytes());
    stream.extend_from_slice(b"\nendstream");
    objects.push(stream);
    objects.extend(font_objects);

    let mut out = b"%PDF-1.7\n".to_vec();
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

/// Two-byte hexadecimal codes for `text`'s characters as CIDs of a
/// [`Dictionary::Cid`] font: each character's glyph in `face`.
pub fn cids(face: &[u8], text: &str) -> String {
    let sfnt = Sfnt::parse(face).expect("the face parses");
    text.chars()
        .map(|c| format!("{:04X}", sfnt.glyph_for_char(c).unwrap_or(0)))
        .collect()
}

/// What every page here draws, in `/F0`, `/F1` and `/F2`: the `text` page's
/// two lines at 14 and 9 points, the second on a half point, and a third line
/// in `/F2` at 11 points — `cid` its CIDs, which a composite font shows as
/// two-byte codes — on a 200 by 100 page.
pub fn content(cid: &str) -> String {
    format!(
        "BT /F0 14 Tf 10 70 Td (Determinism, and the) Tj ET \
         BT /F1 9 Tf 10.5 48 Td (quick brown fox jumps 0123456789) Tj ET \
         BT /F2 11 Tf 10 24 Td <{cid}> Tj ET"
    )
}

/// The text the third line shows.
pub const THIRD_LINE: &str = "Type 42, wrapped";

/// The page `determinism.rs` fingerprints: [`content`] in three fonts over
/// Type 42 programs wrapping `face` — `/F0` a `/TrueType` font whose program,
/// in hexadecimal strings, is under `/FontFile2`, read through the face's
/// `cmap`; `/F1` a `/Type1` font whose program, in binary strings, is under
/// `/FontFile`, read by name through `/CharStrings`; and `/F2` a composite
/// font whose program, in hexadecimal strings, is under `/FontFile3`, read by
/// CID through its `/CIDToGIDMap`.
pub fn type42_page(face: &[u8]) -> Vec<u8> {
    page(
        face,
        &[
            Embedded {
                name: "F0",
                dictionary: Dictionary::TrueType,
                key: "FontFile2",
                program: program(face, Strings::Hex, BuiltIn::Standard),
            },
            Embedded {
                name: "F1",
                dictionary: Dictionary::Type1,
                key: "FontFile",
                program: program(face, Strings::Binary, BuiltIn::WinAnsi),
            },
            Embedded {
                name: "F2",
                dictionary: Dictionary::Cid,
                key: "FontFile3",
                program: program(face, Strings::Hex, BuiltIn::Standard),
            },
        ],
        &content(&cids(face, THIRD_LINE)),
        (200, 100),
    )
}

/// [`type42_page`]'s twin: the same dictionaries and content, each font
/// embedding the face itself under `/FontFile2`.
pub fn twin_page(face: &[u8]) -> Vec<u8> {
    page(
        face,
        &[
            Embedded {
                name: "F0",
                dictionary: Dictionary::TrueType,
                key: "FontFile2",
                program: face.to_vec(),
            },
            Embedded {
                name: "F1",
                dictionary: Dictionary::Type1,
                key: "FontFile2",
                program: face.to_vec(),
            },
            Embedded {
                name: "F2",
                dictionary: Dictionary::Cid,
                key: "FontFile2",
                program: face.to_vec(),
            },
        ],
        &content(&cids(face, THIRD_LINE)),
        (200, 100),
    )
}
