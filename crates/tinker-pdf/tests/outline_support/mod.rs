//! Documents whose fonts do not say what their glyphs are
//! (`docs/design/glyph-matching.md`): programs with what names their glyphs
//! taken out, and pages of fonts that embed them, with no `/ToUnicode` but
//! where one is asked for.
//!
//! Every document is written with a cross-reference table, so nothing in a
//! program's bytes is read as an object, and is one the strict validator finds
//! nothing in.

#![allow(
    dead_code,
    reason = "shared by several test binaries; each uses a different subset"
)]

use std::collections::BTreeSet;

use tinker_pdf_font::subset::{glyphs_for, subset, subset_with, Reshape};
use tinker_pdf_font::{Outline, Segment, Sfnt};

/// The committed Liberation Sans, 2 048 units an em.
pub const SANS: &[u8] =
    include_bytes!("../../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

/// Text of glyphs whose numbers one byte holds: letters of each case,
/// figures, marks, letters with accents, and spaces.
pub const TEXT: &str = "Sphinx of black quartz, judge my vow: 0147 (D\u{E9}j\u{E0} VU?)";

// ---- programs -------------------------------------------------------------

/// The sfnt `face` with the tables `dropped` taken out and `added` put in.
pub fn rebuilt(face: &[u8], dropped: &[&[u8; 4]], added: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let sfnt = Sfnt::parse(face).expect("the face parses");
    let kept = sfnt
        .tags()
        .into_iter()
        .filter(|tag| !dropped.contains(&tag));
    let mut tables: Vec<([u8; 4], Vec<u8>)> = kept
        .map(|tag| {
            let table = sfnt.table(u32::from_be_bytes(tag));
            (tag, table.expect("the directory lists it").to_vec())
        })
        .collect();
    tables.extend(added.iter().map(|(tag, data)| (**tag, data.clone())));
    tables.sort();

    let mut out = face[..4].to_vec();
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]); // searchRange and the two after it, unread
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&[0; 4]); // the checksum, unread
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        body.resize(body.len().div_ceil(4) * 4, 0);
        offset = 12 + 16 * tables.len() + body.len();
    }
    out.extend(body);
    out
}

/// A `cmap` table of one format 12 subtable giving each character of `pairs`,
/// which are ascending, its glyph.
pub fn cmap(pairs: &[(char, u16)]) -> Vec<u8> {
    let mut out = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0];
    out.extend_from_slice(&(16 + 12 * pairs.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(pairs.len() as u32).to_be_bytes());
    for (c, glyph) in pairs {
        for value in [u32::from(*c), u32::from(*c), u32::from(*glyph)] {
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
    out
}

/// The committed face's glyph for `c`.
pub fn glyph(c: char) -> u16 {
    let sfnt = Sfnt::parse(SANS).expect("the committed face parses");
    sfnt.glyph_for_char(c).expect("it draws the character")
}

/// The committed face cut to `text`'s glyphs, which keep their numbers, with
/// neither the `cmap` nor the glyph names that say what they are.
pub fn stripped(text: &str) -> Vec<u8> {
    let cut = subset(SANS, &glyphs_for(SANS, text)).expect("the face is cut");
    rebuilt(&cut, &[b"cmap", b"post"], &[])
}

/// [`stripped`] with each character's glyph of `drawn` drawing the outline
/// beside it instead, in the face's units.
pub fn redrawn(drawn: &[(u16, Outline)]) -> Vec<u8> {
    let glyphs: BTreeSet<u16> = drawn.iter().map(|(glyph, _)| *glyph).collect();
    let reshape = Reshape {
        outlines: drawn.iter().cloned().collect(),
        ..Reshape::default()
    };
    let cut = subset_with(SANS, &glyphs, &reshape).expect("the face is cut");
    rebuilt(&cut, &[b"cmap", b"post"], &[])
}

/// The polygon through `points`, in the order given.
pub fn polygon(points: &[(f64, f64)]) -> Outline {
    let mut segments: Vec<Segment> = points
        .iter()
        .map(|&(x, y)| Segment::LineTo { x, y })
        .collect();
    if let Some(&(x, y)) = points.first() {
        segments[0] = Segment::MoveTo { x, y };
    }
    segments.push(Segment::Close);
    Outline { segments }
}

/// A stem `height` units high, a small letter's `l` or a capital's `I` by it.
pub fn stem(height: f64) -> Outline {
    polygon(&[(130.0, 0.0), (130.0, height), (310.0, height), (310.0, 0.0)])
}

/// A drawing no committed face has: a saw of four teeth on a slant.
pub fn saw() -> Outline {
    polygon(&[
        (90.0, 0.0),
        (190.0, 1130.0),
        (330.0, 410.0),
        (470.0, 1240.0),
        (610.0, 520.0),
        (750.0, 1350.0),
        (890.0, 630.0),
        (1030.0, 1460.0),
        (1130.0, 200.0),
    ])
}

// ---- fonts ----------------------------------------------------------------

/// The key a program is embedded under (9.9, Table 124), and the stream's
/// `/Subtype` under `/FontFile3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Under {
    FontFile,
    FontFile2,
    FontFile3(&'static str),
}

/// How a font's codes reach the glyphs of its program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Codes {
    /// A composite font under `/Identity-H`, each code a CID and each CID a
    /// glyph's number.
    Glyphs,
    /// A composite font under `/Identity-H` whose `/CIDToGIDMap` sends 0x100,
    /// 0x101 and those after to these glyphs: codes past the one byte a base
    /// encoding names, so that nothing gives them text.
    Mapped(Vec<u16>),
    /// A simple font of this `/Subtype`, with this `/Encoding` as written, or
    /// none, which is symbolic where it has none.
    Simple(&'static str, Option<String>),
}

/// A font of a document, `/F0` the first.
#[derive(Clone, Debug)]
pub struct Font {
    pub codes: Codes,
    pub under: Under,
    pub program: Vec<u8>,
    /// What its `/ToUnicode` says, code by code; no entry, no `/ToUnicode`.
    pub to_unicode: Vec<(u16, String)>,
    /// The sections its `/ToUnicode` has after those, as they are written.
    pub sections: String,
    /// The codes that do not move the pen. Every other is half an em wide.
    pub unmoving: Vec<u16>,
    /// A composite font's collection, of Adobe's registry.
    pub ordering: &'static str,
    /// Whether the dictionary is written into the resources itself, and is no
    /// object.
    pub direct: bool,
}

impl Font {
    /// A font over `program` that says nothing of its codes' text.
    pub fn new(codes: Codes, under: Under, program: Vec<u8>) -> Font {
        Font {
            codes,
            under,
            program,
            to_unicode: Vec::new(),
            sections: String::new(),
            unmoving: Vec::new(),
            ordering: "Identity",
            direct: false,
        }
    }

    /// The same, with a `/ToUnicode` that gives each of `pairs`' codes its
    /// text.
    pub fn reading(mut self, pairs: impl IntoIterator<Item = (u16, String)>) -> Font {
        self.to_unicode = pairs.into_iter().collect();
        self
    }

    fn composite(&self) -> bool {
        !matches!(self.codes, Codes::Simple(..))
    }

    /// `codes` as a string of this font's.
    fn shown(&self, codes: &[u16]) -> String {
        let digits = if self.composite() { 4 } else { 2 };
        let hex: String = codes
            .iter()
            .map(|code| format!("{code:0digits$X}"))
            .collect();
        format!("<{hex}>")
    }
}

/// How the committed face's glyphs are reached in a [`sans`] font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaching {
    /// [`Codes::Mapped`].
    Mapped,
    /// [`Codes::Glyphs`].
    Glyphs,
    /// A simple font whose `/Differences` name each glyph's number `/g` and
    /// the number, which says nothing.
    Named,
    /// A simple, symbolic font with no `/Encoding`.
    Symbolic,
}

/// A font that embeds [`stripped`]'s glyphs for `text`, and the codes that
/// show it.
pub fn sans(text: &str, reaching: Reaching) -> (Font, Vec<u16>) {
    let glyphs: Vec<u16> = text.chars().map(glyph).collect();
    let mut each = glyphs.clone();
    each.sort_unstable();
    each.dedup();
    let codes = match reaching {
        Reaching::Mapped => {
            let place = |glyph: &u16| each.iter().position(|each| each == glyph);
            let codes = glyphs.iter().filter_map(place).map(|at| 0x100 + at as u16);
            let codes = codes.collect();
            return (
                Font::new(Codes::Mapped(each), Under::FontFile2, stripped(text)),
                codes,
            );
        }
        Reaching::Glyphs => Codes::Glyphs,
        Reaching::Named => {
            let names: String = each.iter().map(|at| format!("{at} /g{at} ")).collect();
            let encoding = format!("<< /Type /Encoding /Differences [{names}] >>");
            Codes::Simple("TrueType", Some(encoding))
        }
        Reaching::Symbolic => Codes::Simple("TrueType", None),
    };
    assert!(
        reaching == Reaching::Glyphs || each.iter().all(|glyph| *glyph < 0x100),
        "a simple font's code is one byte: {each:?}"
    );
    (Font::new(codes, Under::FontFile2, stripped(text)), glyphs)
}

// ---- documents ------------------------------------------------------------

/// A page's content: a line of text for each of `lines`, down the page, each
/// the place of its font among `fonts` and the codes it shows.
pub fn page(fonts: &[Font], lines: &[(usize, &[u16])]) -> String {
    let mut content = String::new();
    for (line, (font, codes)) in lines.iter().enumerate() {
        content.push_str(&format!(
            "BT /F{font} 12 Tf 36 {} Td {} Tj ET\n",
            740 - 20 * line,
            fonts[*font].shown(codes)
        ));
    }
    content
}

/// A document of `pages`, the content stream of each, with `fonts` in the
/// resources they share.
pub fn document(fonts: &[Font], pages: &[String]) -> Vec<u8> {
    document_with(fonts, pages, 0)
}

/// [`document`] with `more` fonts in its resources that are drawn with
/// nowhere and embed no program.
pub fn document_with(fonts: &[Font], pages: &[String], more: usize) -> Vec<u8> {
    // The catalog, the page tree and the resources; each page and its
    // content; then each font's objects.
    let mut objects: Vec<Vec<u8>> = vec![Vec::new(); 3 + 2 * pages.len()];
    let mut resources = String::new();
    for (at, font) in fonts.iter().enumerate() {
        let dictionary = font_objects(font, &mut objects);
        if font.direct {
            resources.push_str(&format!("/F{at} {dictionary} "));
        } else {
            objects.push(dictionary.into_bytes());
            resources.push_str(&format!("/F{at} {} 0 R ", objects.len()));
        }
    }
    for at in 0..more {
        objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
        resources.push_str(&format!("/M{at} {} 0 R ", objects.len()));
    }
    let kids: Vec<String> = (0..pages.len())
        .map(|at| format!("{} 0 R", 4 + 2 * at))
        .collect();
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    objects[1] = format!(
        "<< /Type /Pages /Count {} /Kids [{}] >>",
        pages.len(),
        kids.join(" ")
    )
    .into_bytes();
    objects[2] = format!("<< /Font << {resources}>> >>").into_bytes();
    for (at, content) in pages.iter().enumerate() {
        objects[3 + 2 * at] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources 3 0 R \
             /Contents {} 0 R >>",
            5 + 2 * at
        )
        .into_bytes();
        objects[4 + 2 * at] = stream("", content.as_bytes());
    }
    written(&objects)
}

/// A stream object of `entries` and `data`.
/// A document of one page whose fonts say nothing of their codes.
pub struct Unsaid {
    pub bytes: Vec<u8>,
    /// What each line of the page says, down the page, and the codes that
    /// show it, each line in a font of its own.
    pub lines: Vec<(String, Vec<u16>)>,
}

impl Unsaid {
    /// What the page says.
    pub fn text(&self) -> String {
        let lines = self.lines.iter();
        lines.map(|(text, _)| format!("{text}\n")).collect()
    }
}

/// A page with a line for each way a code reaches its glyph: the dashes, the
/// quotation marks and the letters of other alphabets of the first are glyphs
/// past the number one byte holds.
pub fn unsaid() -> Unsaid {
    let lines = [
        (
            format!("{TEXT} \u{2013} \u{201C}\u{416}\u{3A9}\u{201D}"),
            Reaching::Mapped,
        ),
        (
            "Read by the number of its glyph".to_owned(),
            Reaching::Glyphs,
        ),
        (TEXT.to_owned(), Reaching::Named),
        ("6SKLQ[ is Sphinx".to_owned(), Reaching::Symbolic),
    ];
    let mut fonts = Vec::new();
    let lines = lines.map(|(text, reaching)| {
        let (font, codes) = sans(&text, reaching);
        fonts.push(font);
        (text, codes)
    });
    let codes = lines.iter().map(|(_, codes)| codes.as_slice());
    let shown: Vec<(usize, &[u16])> = codes.enumerate().collect();
    Unsaid {
        bytes: document(&fonts, &[page(&fonts, &shown)]),
        lines: lines.to_vec(),
    }
}

fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Length {} {entries}>>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// `font`'s dictionary, what it refers to added to `objects`.
fn font_objects(font: &Font, objects: &mut Vec<Vec<u8>>) -> String {
    let mut add = |object: Vec<u8>| {
        objects.push(object);
        objects.len()
    };
    let length = font.program.len();
    let (key, entries) = match font.under {
        // Table 125's three lengths, the clear text up to its `eexec` line.
        Under::FontFile => {
            let clear = font
                .program
                .windows(6)
                .position(|window| window == b"eexec\n")
                .map_or(length, |at| at + 6);
            let lengths = format!("/Length1 {clear} /Length2 {} /Length3 0 ", length - clear);
            ("FontFile", lengths)
        }
        Under::FontFile2 => ("FontFile2", format!("/Length1 {length} ")),
        Under::FontFile3(subtype) => ("FontFile3", format!("/Subtype /{subtype} ")),
    };
    let program = add(stream(&entries, &font.program));
    let symbolic = matches!(font.codes, Codes::Simple(_, None));
    let descriptor = add(format!(
        "<< /Type /FontDescriptor /FontName /AAAAAA+Unsaid /Flags {} \
         /FontBBox [-200 -300 1200 1000] /ItalicAngle 0 /Ascent 900 /Descent -200 \
         /CapHeight 700 /StemV 80 /{key} {program} 0 R >>",
        if symbolic { 4 } else { 32 }
    )
    .into_bytes());
    let to_unicode = if font.to_unicode.is_empty() && font.sections.is_empty() {
        String::new()
    } else {
        let map = add(stream("", &to_unicode(font)));
        format!(" /ToUnicode {map} 0 R")
    };
    let width = |code: &u16| {
        if font.unmoving.contains(code) {
            "0 "
        } else {
            "500 "
        }
    };
    if let Codes::Simple(subtype, encoding) = &font.codes {
        let encoding = encoding
            .as_ref()
            .map_or_else(String::new, |encoding| format!(" /Encoding {encoding}"));
        let widths: String = (0..=255).map(|code| width(&code)).collect();
        return format!(
            "<< /Type /Font /Subtype /{subtype} /BaseFont /AAAAAA+Unsaid{encoding} \
             /FirstChar 0 /LastChar 255 /Widths [{widths}] \
             /FontDescriptor {descriptor} 0 R{to_unicode} >>"
        );
    }
    let descendant = match (font.under, &font.codes) {
        (Under::FontFile2, Codes::Mapped(glyphs)) => {
            let mut map = vec![0u8; 0x200];
            map.extend(glyphs.iter().flat_map(|glyph| glyph.to_be_bytes()));
            let map = add(stream("", &map));
            format!("/CIDFontType2 /CIDToGIDMap {map} 0 R")
        }
        (Under::FontFile2, _) => "/CIDFontType2 /CIDToGIDMap /Identity".to_owned(),
        _ => "/CIDFontType0".to_owned(),
    };
    let unmoving: String = font
        .unmoving
        .iter()
        .map(|code| format!("{code} [0] "))
        .collect();
    let descendant = add(format!(
        "<< /Type /Font /Subtype {descendant} /BaseFont /AAAAAA+Unsaid \
         /CIDSystemInfo << /Registry (Adobe) /Ordering ({}) /Supplement 0 >> \
         /FontDescriptor {descriptor} 0 R /DW 500 /W [{unmoving}] >>",
        font.ordering
    )
    .into_bytes());
    format!(
        "<< /Type /Font /Subtype /Type0 /BaseFont /AAAAAA+Unsaid /Encoding /Identity-H \
         /DescendantFonts [{descendant} 0 R]{to_unicode} >>"
    )
}

/// The `/ToUnicode` CMap (9.10.3) of what `font` says its codes are.
fn to_unicode(font: &Font) -> Vec<u8> {
    let (digits, last) = if font.composite() {
        (4, "FFFF")
    } else {
        (2, "FF")
    };
    let mut out = format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CMapName /Said def\n/CMapType 2 def\n\
         1 begincodespacerange\n<{:0digits$X}> <{last}>\nendcodespacerange\n",
        0
    );
    for chunk in font.to_unicode.chunks(100) {
        out.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (code, text) in chunk {
            let units: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            out.push_str(&format!("<{code:0digits$X}> <{units}>\n"));
        }
        out.push_str("endbfchar\n");
    }
    out.push_str(&font.sections);
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out.into_bytes()
}

/// A file of `objects`, each the object its place numbers from 1.
fn written(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (at, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}
