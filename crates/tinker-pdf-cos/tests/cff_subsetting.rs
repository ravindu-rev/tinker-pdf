//! What the writer does with a CFF face (9.9, 9.6.4).
//!
//! Until August 2026 `tinker_pdf_font::subset` answered `None` for every CFF
//! program, both call sites in `build.rs` swallowed that, and the whole face
//! went into the file with **no warning at all** — the only observable
//! difference being the missing `ABCDEF+` tag on `/BaseFont`, which nothing
//! checked. Two things are pinned here: that a CFF face is now cut down and
//! tagged, and that a face which still cannot be cut down says so through a
//! typed value (ruling 10).
//!
//! Every byte of every font is built in this file. `testdata/` is four
//! self-authored PDFs and none of them embeds a CFF, and "the subset draws the
//! same glyph" is only checkable against a fixture whose every glyph is a box
//! of a size chosen here.
//!
//! The composite font's descendant over a `CFF ` table, injected against this
//! file, `validated_output.rs` and the crate's own tests:
//!
//! | Injection | Caught by |
//! | --- | --- |
//! | an `OpenType/CFF` descendant is a CIDFontType2 again | 1 |
//! | a CID-keyed CFF in an OpenType wrapper is let through | 1 |
//! | `/CIDToGIDMap` is written on every descendant | 1 |
//!
//! And a CID-keyed CFF's glyphs written as the CIDs their charset gives them
//! (9.7.4.2), over the same three suites:
//!
//! | Injection | Caught by |
//! | --- | --- |
//! | a glyph's code is its index, as before | 4 |
//! | the OpenType wrapper's charset is not consulted | 2 |
//! | a charset two glyphs share is accepted | 1 |
//! | `/W` measures a CID at the glyph of the same number | 2 |
//! | `/W` is keyed by glyph index | 2 |
//! | `/ToUnicode` is keyed by glyph index | 2 |
//! | a run's pen advances by the glyph of the code's number | 1 |
//! | a glyph past the charset keeps its own number | 1 |
//! | `glyph_run` writes the index | 1 |
//! | `PageBuilder::glyphs` writes the index | 3 |

mod written_support;

use tinker_pdf_cos::{
    CosDocument, Dict, DocumentBuilder, EmbeddedWhole, Glyph, Object, SubsetRefusal,
};

// ---------------------------------------------------------------------------
// Building a CFF font program.
// ---------------------------------------------------------------------------

/// Wraps `items` as a CFF INDEX with four-byte offsets.
fn index(items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return vec![0, 0];
    }
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    out.push(4);
    let mut offset = 1u32;
    out.extend_from_slice(&offset.to_be_bytes());
    for item in items {
        offset += item.len() as u32;
        out.extend_from_slice(&offset.to_be_bytes());
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

/// One DICT entry: operands in the fixed five-byte form, then the operator.
fn entry(op: u16, operands: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in operands {
        out.push(29);
        out.extend_from_slice(&value.to_be_bytes());
    }
    if op > 0xFF {
        out.push(12);
        out.push((op & 0xFF) as u8);
    } else {
        out.push(op as u8);
    }
    out
}

/// A Type 2 operand, in the two forms these fixtures need.
fn t2(value: i32) -> Vec<u8> {
    if (-107..=107).contains(&value) {
        vec![(value + 139) as u8]
    } else {
        let bytes = (value as i16).to_be_bytes();
        vec![28, bytes[0], bytes[1]]
    }
}

/// A subroutine drawing a box `size` units on a side, then returning.
fn box_subr(size: i32) -> Vec<u8> {
    let mut out = Vec::new();
    for (dx, dy) in [(size, 0), (0, size), (-size, 0)] {
        out.extend(t2(dx));
        out.extend(t2(dy));
        out.push(5); // rlineto
    }
    out.push(11); // return
    out
}

/// How many glyphs the fixtures carry, `.notdef` included. Twenty-seven, so
/// that glyphs 1..=26 are `A`..`Z` among the standard strings.
const GLYPHS: usize = 27;

/// The bias for a local subroutine INDEX of `count` entries.
fn bias(count: usize) -> i32 {
    if count < 1240 {
        107
    } else if count < 33900 {
        1131
    } else {
        32768
    }
}

/// A CFF program: twenty-six letters, each drawn by a local subroutine of its
/// own, so that dropping a glyph drops a subroutine and every survivor's
/// `callsubr` operand has to be rewritten.
///
/// `charstrings` may be overridden to build the refusal fixtures.
fn cff_program(charstrings: Option<Vec<Vec<u8>>>) -> Vec<u8> {
    cff_program_naming(charstrings, &[])
}

/// [`cff_program`], whose glyphs after `.notdef` go by `names`, strings of its
/// own, where any are given.
fn cff_program_naming(charstrings: Option<Vec<Vec<u8>>>, names: &[Vec<u8>]) -> Vec<u8> {
    let subrs: Vec<Vec<u8>> = (0..GLYPHS - 1)
        .map(|i| box_subr(200 + i as i32 * 10))
        .collect();
    let charstrings = charstrings.unwrap_or_else(|| {
        let mut out = vec![vec![14u8]];
        for i in 0..GLYPHS - 1 {
            let mut code = t2(0);
            code.extend(t2(0));
            code.push(21); // rmoveto
            code.extend(t2(i as i32 - bias(subrs.len())));
            code.push(10); // callsubr
            code.push(14); // endchar
            out.push(code);
        }
        out
    });

    // defaultWidthX and nominalWidthX, then Subrs six bytes on.
    let mut private = entry(20, &[600]);
    private.extend(entry(21, &[600]));
    private.extend(entry(19, &[private.len() as i32 + 6]));

    let header = [1u8, 0, 4, 4];
    let strings = index(names);
    // The charset in format 0: SIDs 34..59 are `A`..`Z`, and the program's own
    // strings follow the 391 standard ones.
    let first = if names.is_empty() { 34 } else { 391 };
    let names = index(&[b"Fixture".to_vec()]);
    let gsubrs = index(&[]);
    let charstring_index = index(&charstrings);
    let subr_index = index(&subrs);

    let mut charset = vec![0u8];
    for sid in 0..(charstrings.len() as u16 - 1) {
        charset.extend_from_slice(&(first + sid).to_be_bytes());
    }

    let top = |charset_at: i32, charstrings_at: i32, private_at: i32| {
        let mut out = entry(15, &[charset_at]);
        out.extend(entry(16, &[0]));
        out.extend(entry(17, &[charstrings_at]));
        out.extend(entry(18, &[private.len() as i32, private_at]));
        out
    };

    let top_len = top(0, 0, 0).len();
    let mut cursor =
        header.len() + names.len() + (2 + 1 + 8 + top_len) + strings.len() + gsubrs.len();
    let charset_at = cursor;
    cursor += charset.len();
    let charstrings_at = cursor;
    cursor += charstring_index.len();
    let private_at = cursor;

    let mut out = header.to_vec();
    out.extend_from_slice(&names);
    out.extend_from_slice(&index(&[top(
        charset_at as i32,
        charstrings_at as i32,
        private_at as i32,
    )]));
    out.extend_from_slice(&strings);
    out.extend_from_slice(&gsubrs);
    assert_eq!(out.len(), charset_at, "the charset lands where it was put");
    out.extend_from_slice(&charset);
    assert_eq!(out.len(), charstrings_at);
    out.extend_from_slice(&charstring_index);
    assert_eq!(out.len(), private_at);
    out.extend_from_slice(&private);
    out.extend_from_slice(&subr_index);
    out
}

/// Wraps `items` as a CFF INDEX with the **narrowest** offsets that reach the
/// end of the data, which is what a producer writes.
fn compact_index(items: &[Vec<u8>]) -> Vec<u8> {
    if items.is_empty() {
        return vec![0, 0];
    }
    let total: usize = items.iter().map(Vec::len).sum();
    let off_size = match total + 1 {
        0..=0xFF => 1usize,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFF_FFFF => 3,
        _ => 4,
    };
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    out.push(off_size as u8);
    let mut offset = 1u32;
    out.extend_from_slice(&offset.to_be_bytes()[4 - off_size..]);
    for item in items {
        offset += item.len() as u32;
        out.extend_from_slice(&offset.to_be_bytes()[4 - off_size..]);
    }
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

/// A DICT integer in the narrowest form (CFF specification, Table 3).
fn compact_int(value: i32) -> Vec<u8> {
    match value {
        -107..=107 => vec![(value + 139) as u8],
        108..=1131 => {
            let v = value - 108;
            vec![(247 + (v >> 8)) as u8, (v & 0xFF) as u8]
        }
        -1131..=-108 => {
            let v = -value - 108;
            vec![(251 + (v >> 8)) as u8, (v & 0xFF) as u8]
        }
        -32768..=32767 => {
            let bytes = (value as i16).to_be_bytes();
            vec![28, bytes[0], bytes[1]]
        }
        _ => {
            let bytes = value.to_be_bytes();
            vec![29, bytes[0], bytes[1], bytes[2], bytes[3]]
        }
    }
}

/// One DICT entry with compact operands.
fn compact_entry(op: u16, operands: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in operands {
        out.extend(compact_int(*value));
    }
    if op > 0xFF {
        out.push(12);
        out.push((op & 0xFF) as u8);
    } else {
        out.push(op as u8);
    }
    out
}

/// The same twenty-seven glyphs, written the way a producer writes them:
/// narrowest INDEX offsets, narrowest DICT operands.
///
/// The offsets a compact Top DICT holds change its own length, which changes
/// where they point — so the layout is iterated to a fixed point rather than
/// measured once. That is precisely the loop the subsetter refuses to run: it
/// writes every offset at a fixed five bytes so one measuring pass settles the
/// layout, and paying a few bytes for that is what makes a face like this one
/// come out no smaller than it went in.
fn compact_cff_program() -> Vec<u8> {
    let subrs: Vec<Vec<u8>> = (0..GLYPHS - 1)
        .map(|i| box_subr(200 + i as i32 * 10))
        .collect();
    let mut charstrings = vec![vec![14u8]];
    for i in 0..GLYPHS - 1 {
        let mut code = t2(0);
        code.extend(t2(0));
        code.push(21); // rmoveto
        code.extend(t2(i as i32 - bias(subrs.len())));
        code.push(10); // callsubr
        code.push(14); // endchar
        charstrings.push(code);
    }

    let mut private = compact_entry(20, &[600]);
    private.extend(compact_entry(21, &[600]));
    let subrs_operand_len = compact_int(private.len() as i32 + 3).len() as i32;
    private.extend(compact_entry(
        19,
        &[private.len() as i32 + subrs_operand_len + 1],
    ));

    let header = [1u8, 0, 4, 1];
    let names = compact_index(&[b"Fixture".to_vec()]);
    let strings = compact_index(&[]);
    let gsubrs = compact_index(&[]);
    let charstring_index = compact_index(&charstrings);
    let subr_index = compact_index(&subrs);

    let mut charset = vec![0u8];
    for sid in 0..(charstrings.len() as u16 - 1) {
        charset.extend_from_slice(&(34 + sid).to_be_bytes());
    }

    let top = |charset_at: i32, charstrings_at: i32, private_at: i32| {
        let mut out = compact_entry(15, &[charset_at]);
        out.extend(compact_entry(16, &[0]));
        out.extend(compact_entry(17, &[charstrings_at]));
        out.extend(compact_entry(18, &[private.len() as i32, private_at]));
        out
    };

    // Widening an offset lengthens the DICT, which moves the offset. Four
    // rounds is far more than the one step this ever takes.
    let mut top_bytes = top(0, 0, 0);
    let mut layout = (0i32, 0i32, 0i32);
    for _ in 0..8 {
        let top_index_len = compact_index(&[top_bytes.clone()]).len();
        let mut cursor = header.len() + names.len() + top_index_len + strings.len() + gsubrs.len();
        let charset_at = cursor;
        cursor += charset.len();
        let charstrings_at = cursor;
        cursor += charstring_index.len();
        let private_at = cursor;
        layout = (charset_at as i32, charstrings_at as i32, private_at as i32);
        let next = top(layout.0, layout.1, layout.2);
        if next.len() == top_bytes.len() {
            top_bytes = next;
            break;
        }
        top_bytes = next;
    }

    let top_index = compact_index(&[top_bytes]);
    let mut out = header.to_vec();
    out.extend_from_slice(&names);
    out.extend_from_slice(&top_index);
    out.extend_from_slice(&strings);
    out.extend_from_slice(&gsubrs);
    assert_eq!(
        out.len() as i32,
        layout.0,
        "the charset lands where it was put"
    );
    out.extend_from_slice(&charset);
    assert_eq!(out.len() as i32, layout.1);
    out.extend_from_slice(&charstring_index);
    assert_eq!(out.len() as i32, layout.2);
    out.extend_from_slice(&private);
    out.extend_from_slice(&subr_index);
    out
}

/// Wraps a CFF program in an `OTTO` sfnt with the tables a font dictionary's
/// widths and glyph lookups come out of.
fn otto(cff: &[u8]) -> Vec<u8> {
    let count = GLYPHS as u16;

    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm

    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes()); // CFF maxp version
    maxp[4..6].copy_from_slice(&count.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[34..36].copy_from_slice(&count.to_be_bytes()); // numberOfHMetrics

    let mut hmtx = Vec::new();
    for glyph in 0..count {
        hmtx.extend_from_slice(&(500 + glyph).to_be_bytes());
        hmtx.extend_from_slice(&0i16.to_be_bytes());
    }

    // cmap format 4, mapping 'A'..'Z' onto glyphs 1..26 by a constant delta.
    let first = u16::from(b'A');
    let last = first + count - 2;
    let mut sub = Vec::new();
    for value in [
        4u16,
        32,
        0,
        4,
        4,
        1,
        0,
        last,
        0xFFFF,
        0,
        first,
        0xFFFF,
        1u16.wrapping_sub(first),
        1,
        0,
        0,
    ] {
        sub.extend_from_slice(&value.to_be_bytes());
    }
    let mut cmap = Vec::new();
    for value in [0u16, 1, 3, 1] {
        cmap.extend_from_slice(&value.to_be_bytes());
    }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend_from_slice(&sub);

    let tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"CFF ", cff.to_vec()),
        (b"cmap", cmap),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"maxp", maxp),
    ];

    let mut out = Vec::new();
    out.extend_from_slice(b"OTTO");
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]); // the binary-search hints, unread here

    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&0u32.to_be_bytes()); // checksum
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len();
        while offset % 4 != 0 {
            offset += 1;
        }
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
    }
    out.extend_from_slice(&body);
    out
}

/// A CFF whose one drawn glyph takes its subroutine number off the transient
/// array, so the number is not a token the subsetter could rewrite. The reader
/// accepts it; the writer refuses to guess.
fn uncuttable_cff() -> Vec<u8> {
    let mut charstrings = vec![vec![14u8]];
    for _ in 1..GLYPHS {
        let mut code = t2(0);
        code.extend([12, 21]); // get
        code.push(10); // callsubr
        code.push(14);
        charstrings.push(code);
    }
    cff_program(Some(charstrings))
}

// ---------------------------------------------------------------------------
// Reading the written document back.
// ---------------------------------------------------------------------------

fn page_font(doc: &CosDocument, name: &[u8]) -> Dict {
    let pages = tinker_pdf_cos::pages::collect(doc);
    let page = pages.first().expect("a page");
    let resources = page.resources.as_ref().expect("the page has resources");
    let fonts = doc.resolve_key(resources, doc.intern(b"Font"));
    let fonts = fonts.as_dict().expect("a /Font sub-dictionary");
    doc.resolve_key(fonts, doc.intern(name))
        .as_dict()
        .cloned()
        .expect("the font resource")
}

/// The descendant of a Type0 font, or the font itself when it is simple.
fn descendant(doc: &CosDocument, font: &Dict) -> Dict {
    let descendants = doc.resolve_key(font, doc.intern(b"DescendantFonts"));
    match descendants.as_array().and_then(<[Object]>::first) {
        Some(first) => doc
            .resolve(first)
            .as_dict()
            .cloned()
            .expect("the descendant font"),
        None => font.clone(),
    }
}

fn name_of(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<Vec<u8>> {
    doc.resolve_key(dict, doc.intern(key))
        .as_name()
        .and_then(|n| doc.name_bytes(n))
        .map(|bytes| bytes.to_vec())
}

/// The embedded program, the descriptor key it hung off, and the stream's own
/// `/Subtype` where it has one.
fn embedded(doc: &CosDocument, resource: &[u8]) -> (Vec<u8>, Vec<u8>, Option<Vec<u8>>) {
    let font = page_font(doc, resource);
    let descendant = descendant(doc, &font);
    let descriptor = doc.resolve_key(&descendant, doc.intern(b"FontDescriptor"));
    let descriptor = descriptor.as_dict().expect("a font descriptor");

    for key in [b"FontFile2".as_slice(), b"FontFile3"] {
        let Some(reference) = descriptor.get_ref(doc.intern(key)) else {
            continue;
        };
        let bytes = doc.stream_decoded(reference).expect("the program decodes");
        let dict = doc.resolve(&Object::Ref(reference));
        let subtype = dict
            .as_dict()
            .and_then(|dict| name_of(doc, dict, b"Subtype"));
        return (bytes, key.to_vec(), subtype);
    }
    panic!("no font program was embedded");
}

/// Asserts the `/BaseFont` carries the 9.6.4 six-letter tag, and returns the
/// name after it.
#[track_caller]
fn tagged(name: &[u8]) -> Vec<u8> {
    let at = name
        .iter()
        .position(|b| *b == b'+')
        .unwrap_or_else(|| panic!("{} carries no subset tag", String::from_utf8_lossy(name)));
    assert_eq!(at, 6, "9.6.4: six letters and a plus sign");
    assert!(name[..6].iter().all(u8::is_ascii_uppercase));
    name[at + 1..].to_vec()
}

/// Every glyph in `kept` draws in `subset` exactly what it draws in
/// `original`, and the charset still names the same glyphs.
#[track_caller]
fn outlines_agree(original: &[u8], subset: &[u8], kept: &[u16]) {
    let before = tinker_pdf_font::Cff::parse(original).expect("the original parses");
    let after = tinker_pdf_font::Cff::parse(subset).expect("the subset parses");
    assert_eq!(before.glyph_count(), after.glyph_count());
    for &glyph in kept {
        assert_eq!(
            before.outline(glyph).expect("the original").segments,
            after.outline(glyph).expect("the subset").segments,
            "glyph {glyph} draws something else in the subset"
        );
    }
    for name in ["A", "M", "Z"] {
        assert_eq!(
            after.gid_for_name(name),
            before.gid_for_name(name),
            "{name} moved"
        );
    }
}

/// The `CFF ` table of an sfnt, or the bytes themselves when they are bare.
fn cff_of(program: &[u8]) -> Vec<u8> {
    match tinker_pdf_font::Sfnt::parse(program) {
        Some(sfnt) => sfnt.table(0x4346_4620).expect("a CFF table").to_vec(),
        None => program.to_vec(),
    }
}

/// A one-page document drawing `text` with the program under `F0`.
fn simple_document(program: &[u8], text: &str) -> (Vec<u8>, Vec<EmbeddedWhole>) {
    let mut builder = DocumentBuilder::new();
    assert!(
        builder.add_embedded_font(b"F0", b"Fixture", program),
        "the program registers"
    );
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 24.0, 20.0, 40.0, text);
    });
    let (bytes, warnings) = builder.finish_reporting();
    written_support::authored("simple document", &bytes);
    (bytes, warnings)
}

// ---------------------------------------------------------------------------
// The tests.
// ---------------------------------------------------------------------------

#[test]
fn the_fixture_is_a_face_this_engine_reads() {
    let cff = cff_program(None);
    let parsed = tinker_pdf_font::Cff::parse(&cff).expect("it parses");
    assert_eq!(parsed.glyph_count(), GLYPHS);
    assert_eq!(parsed.gid_for_name("A"), Some(1));
    assert_eq!(parsed.gid_for_name("Z"), Some(26));
    assert!(!parsed.outline(3).expect("an outline").segments.is_empty());

    let wrapped = otto(&cff);
    let sfnt = tinker_pdf_font::Sfnt::parse(&wrapped).expect("the wrapper parses");
    assert_eq!(sfnt.glyph_for_char('C'), Some(3));
    assert_eq!(sfnt.advance(3), Some(503));
}

/// The headline for an `OpenType/CFF` face: the program shrinks, the name
/// carries the 9.6.4 tag, and every glyph the pages drew still draws exactly
/// what it drew.
#[test]
fn an_opentype_cff_face_is_subsetted_and_tagged() {
    let cff = cff_program(None);
    let program = otto(&cff);
    let (bytes, warnings) = simple_document(&program, "AC");

    assert!(warnings.is_empty(), "nothing declined: {warnings:?}");
    let doc = CosDocument::open(bytes).expect("the document opens");
    let font = page_font(&doc, b"F0");
    let base = name_of(&doc, &font, b"BaseFont").expect("a /BaseFont");
    assert_eq!(tagged(&base), b"Fixture");
    assert_eq!(
        name_of(&doc, &font, b"Subtype").as_deref(),
        Some(&b"Type1"[..]),
        "9.9 Table 126: a wrapped `CFF ` table goes under a Type 1 font"
    );
    // The charset calls the letters what the encoding does.
    assert_eq!(
        name_of(&doc, &font, b"Encoding").as_deref(),
        Some(&b"WinAnsiEncoding"[..])
    );
    assert!(!font.contains_key(doc.intern(b"ToUnicode")));

    let (embedded_program, key, subtype) = embedded(&doc, b"F0");
    assert_eq!(
        key, b"FontFile3",
        "9.9 Table 126: CFF outlines are FontFile3"
    );
    assert_eq!(subtype.as_deref(), Some(&b"OpenType"[..]));
    assert!(
        embedded_program.len() < program.len(),
        "the subset is smaller: {} vs {}",
        embedded_program.len(),
        program.len()
    );

    // `A` is glyph 1 and `C` is glyph 3; every other letter is gone.
    outlines_agree(&cff, &cff_of(&embedded_program), &[0, 1, 3]);
    let inner = cff_of(&embedded_program);
    let after = tinker_pdf_font::Cff::parse(&inner).expect("it parses");
    assert!(
        after
            .outline(2)
            .expect("glyph 2 answers")
            .segments
            .is_empty(),
        "`B` was not drawn and must draw nothing"
    );
}

/// A bare `/FontFile3` program. Until this work `add_embedded_font` refused
/// one outright — `Sfnt::parse` was the gate — so a CFF face could not be
/// embedded at all, subsetted or otherwise.
#[test]
fn a_bare_cff_program_is_embedded_as_a_type1_font() {
    let cff = cff_program(None);
    let (bytes, warnings) = simple_document(&cff, "AC");
    assert!(warnings.is_empty(), "nothing declined: {warnings:?}");

    let doc = CosDocument::open(bytes).expect("the document opens");
    let font = page_font(&doc, b"F0");
    assert_eq!(
        name_of(&doc, &font, b"Subtype").as_deref(),
        Some(&b"Type1"[..]),
        "9.6.2.1: a bare CFF is a Type 1 font program"
    );

    let (embedded_program, key, subtype) = embedded(&doc, b"F0");
    assert_eq!(key, b"FontFile3");
    assert_eq!(subtype.as_deref(), Some(&b"Type1C"[..]));
    assert!(embedded_program.len() < cff.len());
    outlines_agree(&cff, &embedded_program, &[0, 1, 3]);

    // The widths come from the program's own `defaultWidthX` through its
    // `FontMatrix`, not from the 500 an unresolved glyph falls back to.
    let widths = doc.resolve_key(&font, doc.intern(b"Widths"));
    let widths: Vec<f64> = widths
        .as_array()
        .expect("a /Widths array")
        .iter()
        .filter_map(|value| doc.resolve(value).as_number())
        .collect();
    // /FirstChar is 32, so `A` at code 65 is entry 33.
    assert_eq!(widths.get(33).copied(), Some(600.0), "the advance of `A`");
}

/// **A Type 1 font's reader finds a glyph by the name its charset gives it**
/// (9.6.5.2), so a face that calls its letters something else than the encoding
/// does has those names in `/Differences`, each of which finds its glyph in the
/// embedded program, and says what its codes stand for.
#[test]
fn a_face_with_glyph_names_of_its_own_states_them() {
    let names: Vec<Vec<u8>> = (1..GLYPHS)
        .map(|glyph| format!("letter{glyph}").into_bytes())
        .collect();
    let cff = cff_program_naming(None, &names);
    let parsed = tinker_pdf_font::Cff::parse(&cff).expect("it parses");
    assert_eq!(parsed.gid_for_name("A"), None);
    let (bytes, warnings) = simple_document(&otto(&cff), "AC");
    assert!(warnings.is_empty(), "nothing declined: {warnings:?}");

    let doc = CosDocument::open(bytes).expect("the document opens");
    let font = page_font(&doc, b"F0");
    assert_eq!(
        name_of(&doc, &font, b"Subtype").as_deref(),
        Some(&b"Type1"[..])
    );
    let encoding = doc.resolve_key(&font, doc.intern(b"Encoding"));
    let encoding = encoding.as_dict().expect("an encoding of its own");
    assert_eq!(
        name_of(&doc, encoding, b"BaseEncoding").as_deref(),
        Some(&b"WinAnsiEncoding"[..])
    );
    let differences = doc.resolve_key(encoding, doc.intern(b"Differences"));
    let differences = differences.as_array().expect("its names");
    assert_eq!(differences.len(), GLYPHS, "one code and a name a letter");
    assert_eq!(differences[0].as_int(), Some(i64::from(b'A')));
    let (program, _, _) = embedded(&doc, b"F0");
    let program = cff_of(&program);
    let subset = tinker_pdf_font::Cff::parse(&program).expect("the subset parses");
    for (glyph, name) in (1u16..).zip(&differences[1..]) {
        let name = name.as_name().and_then(|name| doc.name_bytes(name));
        let name = name.expect("a name");
        let name = std::str::from_utf8(&name).expect("ASCII");
        assert_eq!(subset.gid_for_name(name), Some(glyph), "{name}");
    }
    let read = tinker_pdf_cos::font::read(&doc, &font);
    for code in b' '..=b'~' {
        assert_eq!(read.text_of(u32::from(code)), char::from(code).to_string());
    }
}

/// Ruling 10. A face that cannot be cut down is embedded whole — larger and
/// correct — and the refusal is a typed value naming the resource, not a
/// missing tag nobody looks at.
#[test]
fn a_face_that_cannot_be_cut_down_is_embedded_whole_and_says_so() {
    let program = uncuttable_cff();
    assert!(
        tinker_pdf_font::subset(&program, &[1u16].into_iter().collect()).is_none(),
        "the fixture really is one the subsetter refuses"
    );

    let (bytes, warnings) = simple_document(&program, "AC");
    assert_eq!(
        warnings,
        vec![EmbeddedWhole {
            resource: b"F0".to_vec(),
            base_font: b"Fixture".to_vec(),
            bytes: program.len(),
            reason: SubsetRefusal::ProgramNotRebuildable,
        }]
    );

    let doc = CosDocument::open(bytes).expect("the document opens");
    let font = page_font(&doc, b"F0");
    assert_eq!(
        name_of(&doc, &font, b"BaseFont").as_deref(),
        Some(&b"Fixture"[..]),
        "no subset tag, because there is no subset"
    );
    let (embedded_program, _, _) = embedded(&doc, b"F0");
    assert_eq!(embedded_program, program, "the whole face went in");
}

/// The other refusal: the pages drew text and the program claims none of it.
/// Subsetting on that evidence keeps `.notdef` alone and every letter comes
/// out blank, which reads as a rendering bug and gets found far too late.
#[test]
fn a_face_that_claims_none_of_the_text_is_embedded_whole_and_says_so() {
    // A charset of custom SIDs: the glyphs have names, and none of them is a
    // name any character resolves to.
    let mut program = cff_program(None);
    let charset_at = {
        let cff = tinker_pdf_font::Cff::parse(&program).expect("it parses");
        assert_eq!(cff.gid_for_name("A"), Some(1));
        // The charset is the first thing after the global subroutine INDEX,
        // and format 0 begins with a zero byte; find it by its content.
        let mut wanted = vec![0u8];
        for sid in 0..(GLYPHS as u16 - 1) {
            wanted.extend_from_slice(&(34 + sid).to_be_bytes());
        }
        program
            .windows(wanted.len())
            .position(|w| w == wanted)
            .expect("the charset is in the file")
    };
    // SIDs 391 upward index a String INDEX this fixture leaves empty, so no
    // glyph has a resolvable name at all.
    for sid in 0..(GLYPHS - 1) {
        let at = charset_at + 1 + sid * 2;
        program[at..at + 2].copy_from_slice(&(391 + sid as u16).to_be_bytes());
    }
    let cff = tinker_pdf_font::Cff::parse(&program).expect("it still parses");
    assert_eq!(
        cff.gid_for_name("A"),
        None,
        "no glyph is named `A` any more"
    );
    assert!(
        tinker_pdf_font::glyphs_for(&program, "AC").is_empty(),
        "and nothing resolves the text"
    );

    let (_, warnings) = simple_document(&program, "AC");
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].reason, SubsetRefusal::NoGlyphResolved);
    assert_eq!(warnings[0].resource, b"F0");
}

/// A composite font over an `OpenType/CFF` face: the glyphs are addressed by
/// index, so `/W` and `/ToUnicode` both rest on the subset leaving those
/// indices where they were.
///
/// The descendant is a **CIDFontType0**, with no `/CIDToGIDMap`. 9.9 Table
/// 126 lets a `/FontFile3 /Subtype /OpenType` program sit under a CIDFontType2
/// only when it carries `glyf`, and under a CIDFontType0 when it carries
/// `CFF `; 9.7.4.2 then reads a CID as the glyph index because this program
/// is not CID-keyed. *Since October 2026*: this test used to assert a
/// CIDFontType2 with `/CIDToGIDMap /Identity`, which is the pairing Table 126
/// rules out.
#[test]
fn a_composite_font_over_a_cff_face_is_subsetted() {
    let cff = cff_program(None);
    let program = otto(&cff);

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Fixture", &program));
    builder.add_page(200.0, 100.0, |page| {
        page.glyphs(
            b"C0",
            24.0,
            20.0,
            40.0,
            &[
                Glyph { id: 4, text: "D" },
                Glyph { id: 9, text: "I" },
                Glyph { id: 20, text: "T" },
            ],
        );
    });
    let (bytes, warnings) = builder.finish_reporting();
    written_support::authored("a composite font over a cff face is subsetted", &bytes);
    assert!(warnings.is_empty(), "nothing declined: {warnings:?}");

    let doc = CosDocument::open(bytes).expect("the document opens");
    let font = page_font(&doc, b"C0");
    let base = name_of(&doc, &font, b"BaseFont").expect("a /BaseFont");
    assert_eq!(tagged(&base), b"Fixture");

    let cid = descendant(&doc, &font);
    assert_eq!(
        name_of(&doc, &cid, b"Subtype").as_deref(),
        Some(&b"CIDFontType0"[..]),
        "Table 126: a `CFF ` table under an OpenType wrapper is a CIDFontType0"
    );
    assert!(
        !cid.contains_key(doc.intern(b"CIDToGIDMap")),
        "Table 117 puts /CIDToGIDMap on a CIDFontType2 and nowhere else"
    );

    let (embedded_program, key, subtype) = embedded(&doc, b"C0");
    assert_eq!(key, b"FontFile3");
    assert_eq!(subtype.as_deref(), Some(&b"OpenType"[..]));
    assert!(embedded_program.len() < program.len());
    outlines_agree(&cff, &cff_of(&embedded_program), &[0, 4, 9, 20]);

    // `/W` is the *original* program's `hmtx` for those ids, and the ids it
    // names are the ones the page drew.
    let widths = doc.resolve_key(&cid, doc.intern(b"W"));
    let widths = widths.as_array().expect("a /W array");
    let first = doc.resolve(&widths[0]).as_int();
    assert_eq!(
        first,
        Some(4),
        "the first run starts at the first glyph drawn"
    );
}

/// The fixture with `ROS` spliced into its Top DICT, which makes it
/// CID-keyed: its charset — SIDs 34 to 59 as written — becomes CIDs 34 to 59,
/// so glyph `g` answers to CID `33 + g`.
fn cid_keyed_program() -> Vec<u8> {
    // `entry(16, &[0])` — the `Encoding` this fixture does not use — is six
    // bytes, and `ROS` with three one-byte operands and a two-byte operator is
    // six as well.
    let mut program = cff_program(None);
    let target = entry(16, &[0]);
    let at = program
        .windows(target.len())
        .position(|w| w == target)
        .expect("the Encoding entry is in the file");
    // SID 391 and SID 392 in the two-byte operand form, then `12 30`. Four
    // operand bytes and two operator bytes is exactly the six the `Encoding`
    // entry occupied; the supplement is left off, and the reader defaults it,
    // because ROS's presence — not its operands — is what makes a font
    // CID-keyed.
    let ros = vec![247u8, 27, 247, 28, 12, 30];
    assert_eq!(ros.len(), target.len());
    program[at..at + target.len()].copy_from_slice(&ros);

    let parsed = tinker_pdf_font::Cff::parse(&program).expect("it parses");
    assert!(parsed.is_cid(), "the fixture really is CID-keyed now");
    program
}

/// The CID-keyed fixture with its charset rewritten: glyph `g` carries
/// `cid(g)`. Format 0, so every entry is two bytes in place and nothing moves.
fn recharted(cid: impl Fn(u16) -> u16) -> Vec<u8> {
    let mut program = cid_keyed_program();
    // Format 0, then SIDs 34, 35, 36 as the fixture wrote them.
    let start = [0u8, 0, 34, 0, 35, 0, 36];
    let at = program
        .windows(start.len())
        .position(|w| w == start)
        .expect("the charset is in the file")
        + 1;
    for glyph in 1..GLYPHS as u16 {
        let slot = at + usize::from(glyph - 1) * 2;
        program[slot..slot + 2].copy_from_slice(&cid(glyph).to_be_bytes());
    }
    program
}

/// The page's content stream, as text.
fn content(doc: &CosDocument) -> String {
    let pages = tinker_pdf_cos::pages::collect(doc);
    let page = pages.first().expect("a page");
    String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(doc, page)).into_owned()
}

/// `/W`, flattened to its numbers.
fn widths(doc: &CosDocument, cid: &Dict) -> Vec<f64> {
    fn flatten(doc: &CosDocument, value: &Object, out: &mut Vec<f64>) {
        let value = doc.resolve(value);
        match value.as_array() {
            Some(items) => {
                for item in items {
                    flatten(doc, item, out);
                }
            }
            None => out.push(value.as_number().expect("a number")),
        }
    }
    let mut out = Vec::new();
    flatten(doc, &doc.resolve_key(cid, doc.intern(b"W")), &mut out);
    out
}

/// The `/ToUnicode` stream of a font, as text.
fn to_unicode(doc: &CosDocument, font: &Dict) -> String {
    let reference = font
        .get_ref(doc.intern(b"ToUnicode"))
        .expect("a /ToUnicode stream");
    String::from_utf8_lossy(&doc.stream_decoded(reference).expect("it decodes")).into_owned()
}

/// A one-page document drawing `drawn` with the program under `C0`, through
/// [`tinker_pdf_cos::PageBuilder::glyphs`].
fn composite(program: &[u8], drawn: &[Glyph<'_>]) -> CosDocument {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Fixture", program));
    builder.add_page(200.0, 100.0, |page| {
        assert!(page.glyphs(b"C0", 24.0, 20.0, 40.0, drawn));
    });
    let (bytes, _) = builder.finish_reporting();
    written_support::authored("composite", &bytes);
    CosDocument::open(bytes).expect("the document opens")
}

/// A **CID-keyed** CFF under the composite path writes each glyph as the CID
/// its charset gives it, because 9.7.4.2 reads a CIDFontType0's CID through
/// that charset and `/Identity-H` makes the code the CID.
///
/// The fixture's glyph `g` carries CID `33 + g`, so glyphs 4, 9 and 20 are
/// CIDs 37, 42 and 53 — in the string, in `/W` and in `/ToUnicode` alike, and
/// the embedded program still answers each CID with the glyph that was asked
/// for.
///
/// *Since October 2026*: this program used to be refused, because the glyph
/// index was all a page could write.
#[test]
fn a_cid_keyed_bare_cff_writes_each_glyph_s_cid() {
    let program = cid_keyed_program();
    let doc = composite(
        &program,
        &[
            Glyph { id: 4, text: "D" },
            Glyph { id: 9, text: "I" },
            Glyph { id: 20, text: "T" },
        ],
    );

    assert!(
        content(&doc).contains("<0025002A0035> Tj"),
        "the CIDs, not the indices: {}",
        content(&doc)
    );

    let font = page_font(&doc, b"C0");
    let cid = descendant(&doc, &font);
    assert_eq!(
        name_of(&doc, &cid, b"Subtype").as_deref(),
        Some(&b"CIDFontType0"[..])
    );
    assert!(!cid.contains_key(doc.intern(b"CIDToGIDMap")));
    let (embedded_program, key, subtype) = embedded(&doc, b"C0");
    assert_eq!(key, b"FontFile3");
    assert_eq!(subtype.as_deref(), Some(&b"CIDFontType0C"[..]));

    // Each CID reaches the glyph it was written for, in what was embedded.
    let written = tinker_pdf_font::Cff::parse(&embedded_program).expect("it parses");
    for (cid, glyph) in [(37, 4), (42, 9), (53, 20)] {
        assert_eq!(written.gid_for_cid(cid), Some(glyph), "CID {cid}");
    }
    outlines_agree_by_cid(&program, &embedded_program, &[37, 42, 53]);

    // `/W` keyed by CID: three runs, because 37, 42 and 53 are not adjacent.
    assert_eq!(widths(&doc, &cid), [37.0, 600.0, 42.0, 600.0, 53.0, 600.0]);
    let cmap = to_unicode(&doc, &font);
    for entry in ["<0025> <0044>", "<002A> <0049>", "<0035> <0054>"] {
        assert!(cmap.contains(entry), "{entry} in {cmap}");
    }
    assert!(
        !cmap.contains("<0004>"),
        "no entry keyed by an index: {cmap}"
    );
}

/// Every CID in `cids` draws in `subset` what it draws in `original`.
#[track_caller]
fn outlines_agree_by_cid(original: &[u8], subset: &[u8], cids: &[u32]) {
    let before = tinker_pdf_font::Cff::parse(original).expect("the original parses");
    let after = tinker_pdf_font::Cff::parse(subset).expect("the subset parses");
    for &cid in cids {
        let glyph = |cff: &tinker_pdf_font::Cff<'_>| {
            let glyph = cff.gid_for_cid(cid).expect("the CID is carried");
            cff.outline(glyph).expect("an outline").segments
        };
        assert_eq!(
            glyph(&before),
            glyph(&after),
            "CID {cid} draws something else"
        );
    }
}

/// The same program inside an `OTTO` wrapper, with a charset that runs
/// **backwards** — glyph `g` is CID `100 − g` — so the order of the CIDs is
/// not the order of the glyphs and `/W` has to be sorted by the code to be a
/// width array at all.
///
/// The widths are `hmtx`'s, `500 + g`, so each CID's width says which glyph
/// it was measured at. *Since October 2026*: this used to go out as a
/// CIDFontType2 over the glyph indices, and this engine's reader drew CID 4 —
/// a CID the font does not carry — where glyph 4 was asked for.
#[test]
fn a_cid_keyed_cff_in_an_opentype_wrapper_writes_each_glyph_s_cid() {
    let program = otto(&recharted(|glyph| 100 - glyph));
    let doc = composite(
        &program,
        &[
            Glyph { id: 4, text: "D" },
            Glyph { id: 9, text: "I" },
            Glyph { id: 20, text: "T" },
        ],
    );

    assert!(
        content(&doc).contains("<0060005B0050> Tj"),
        "CIDs 96, 91 and 80: {}",
        content(&doc)
    );
    let font = page_font(&doc, b"C0");
    let cid = descendant(&doc, &font);
    assert_eq!(
        name_of(&doc, &cid, b"Subtype").as_deref(),
        Some(&b"CIDFontType0"[..])
    );
    let (embedded_program, key, subtype) = embedded(&doc, b"C0");
    assert_eq!(key, b"FontFile3");
    assert_eq!(subtype.as_deref(), Some(&b"OpenType"[..]));
    let written = cff_of(&embedded_program);
    let written = tinker_pdf_font::Cff::parse(&written).expect("it parses");
    for (cid, glyph) in [(96, 4), (91, 9), (80, 20)] {
        assert_eq!(written.gid_for_cid(cid), Some(glyph), "CID {cid}");
    }

    assert_eq!(
        widths(&doc, &cid),
        [80.0, 520.0, 91.0, 509.0, 96.0, 504.0],
        "sorted by CID, each measured at its own glyph"
    );
    let cmap = to_unicode(&doc, &font);
    for entry in ["<0060> <0044>", "<005B> <0049>", "<0050> <0054>"] {
        assert!(cmap.contains(entry), "{entry} in {cmap}");
    }
}

/// [`DocumentBuilder::glyph_run`] writes the same CIDs, and places each glyph
/// with the width `/W` gives **that CID** — so a run drawn at the font's own
/// advances needs no adjustment between glyphs, and a pen measured at any
/// other glyph would put a number in the `TJ` array.
#[test]
fn a_glyph_run_over_a_cid_keyed_cff_writes_cids_at_their_own_widths() {
    let program = otto(&recharted(|glyph| 100 - glyph));
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"C0", b"Fixture", &program));
    let size = 10.0;
    let placed = [(4u16, "D", 0.0), (9, "I", 5.04), (20, "T", 5.04 + 5.09)];
    let glyphs: Vec<tinker_pdf_cos::PlacedGlyph<'_>> = placed
        .iter()
        .map(|(id, text, x)| tinker_pdf_cos::PlacedGlyph {
            glyph: Glyph { id: *id, text },
            x: *x,
            rise: 0.0,
        })
        .collect();
    let mut run = Vec::new();
    assert!(builder.glyph_run(
        &mut run,
        b"C0",
        size,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        &glyphs
    ));
    let run = String::from_utf8(run).expect("operators are text");
    assert!(run.contains("[<0060><005B><0050>] TJ"), "{run}");
}

/// A glyph past the end of a CID-keyed font is one it does not have, and its
/// code is CID 0 — `.notdef`, what an index past a TrueType font's last glyph
/// draws — rather than its own number: CID 40 is glyph 7 in this charset, so
/// writing the index would draw a letter nobody asked for.
#[test]
fn a_glyph_the_cid_keyed_font_does_not_carry_is_written_as_notdef() {
    let program = cid_keyed_program();
    let doc = composite(
        &program,
        &[Glyph { id: 40, text: "?" }, Glyph { id: 1, text: "A" }],
    );
    assert!(content(&doc).contains("<00000022> Tj"), "{}", content(&doc));
}

/// A CID-keyed charset that is not **one-to-one** is refused whole: a glyph
/// whose CID another glyph also claims is one no code can reach, because
/// 9.7.4.2 reads the CID through the charset and the charset answers with the
/// first. The same holds for a glyph after `.notdef` claiming CID 0.
#[test]
fn a_cid_keyed_charset_two_glyphs_share_is_refused_by_the_composite_path() {
    let shared = recharted(|glyph| if glyph == 5 { 37 } else { 33 + glyph });
    let parsed = tinker_pdf_font::Cff::parse(&shared).expect("it parses");
    assert_eq!(parsed.gid_for_cid(37), Some(4), "glyph 5 is unreachable");

    let mut builder = DocumentBuilder::new();
    assert!(!builder.add_cid_font(b"C0", b"Fixture", &shared));
    let zero = recharted(|glyph| if glyph == 7 { 0 } else { 33 + glyph });
    assert!(!builder.add_cid_font(b"C1", b"Fixture", &zero));
    // The simple path still takes both: the refusal is about what a composite
    // font's codes can reach, not about the bytes.
    assert!(builder.add_embedded_font(b"F0", b"Fixture", &shared));
    // And the one-to-one charset beside them is accepted.
    assert!(builder.add_cid_font(b"C2", b"Fixture", &cid_keyed_program()));
}

/// Turning subsetting off is the caller's stated intent, not a capability this
/// engine lacked, so nothing is reported.
#[test]
fn subsetting_turned_off_reports_nothing() {
    let cff = cff_program(None);
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"Fixture", &cff));
    builder.add_page(200.0, 100.0, |page| {
        page.text(b"F0", 24.0, 20.0, 40.0, "AC");
    });
    let (bytes, warnings) = builder.finish_reporting();
    written_support::authored("subsetting turned off reports nothing", &bytes);
    assert!(warnings.is_empty(), "the caller asked for the whole face");

    let doc = CosDocument::open(bytes).expect("the document opens");
    let (embedded_program, _, _) = embedded(&doc, b"F0");
    assert_eq!(embedded_program, cff);
}

/// A face a producer already cut down has almost nothing left to remove, and
/// the rebuild costs more than it saves: a `.notdef`-shaped charstring in
/// every dropped slot, an offset for it, and DICT operands written at a fixed
/// width. Two hundred and twelve of the fetched corpora's four hundred and
/// forty-one CFF faces are that shape.
///
/// The whole face is then both smaller *and* the one the producer tested, so
/// the writer keeps it — and says which of the two refusals this was.
#[test]
fn a_subset_no_smaller_than_the_face_is_declined_and_named() {
    let cff = compact_cff_program();
    let parsed = tinker_pdf_font::Cff::parse(&cff).expect("the compact fixture parses");
    assert_eq!(parsed.glyph_count(), GLYPHS);
    assert_eq!(parsed.gid_for_name("A"), Some(1));
    assert!(!parsed.outline(3).expect("an outline").segments.is_empty());
    // Every letter drawn, so nothing is dropped and the rebuild is pure cost.
    let text = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let reduced = tinker_pdf_font::subset(&cff, &tinker_pdf_font::glyphs_for(&cff, text))
        .expect("it rebuilds");
    assert!(
        reduced.len() >= cff.len(),
        "the fixture really is one the rebuild does not shrink: {} vs {}",
        reduced.len(),
        cff.len()
    );

    let (bytes, warnings) = simple_document(&cff, text);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].reason, SubsetRefusal::SubsetNotSmaller);
    assert_eq!(warnings[0].resource, b"F0");

    let doc = CosDocument::open(bytes).expect("the document opens");
    let (embedded_program, _, _) = embedded(&doc, b"F0");
    assert_eq!(embedded_program, cff, "the face went in as it was");
    assert_eq!(
        name_of(&doc, &page_font(&doc, b"F0"), b"BaseFont").as_deref(),
        Some(&b"Fixture"[..]),
        "and carries no subset tag, because there is no subset"
    );
}

/// A one-page document whose only drawing is `operators`, through
/// [`tinker_pdf_cos::PageBuilder::raw`], over the fonts `register` adds;
/// nothing is declined.
fn raw_document(
    label: &str,
    register: impl FnOnce(&mut DocumentBuilder),
    operators: &[u8],
) -> CosDocument {
    let mut builder = DocumentBuilder::new();
    register(&mut builder);
    builder.add_page(200.0, 100.0, |page| page.raw(operators));
    let (bytes, warnings) = builder.finish_reporting();
    written_support::authored(label, &bytes);
    assert!(
        warnings.is_empty(),
        "{label}: nothing declined: {warnings:?}"
    );
    CosDocument::open(bytes).expect("the document opens")
}

/// **Every CFF kind keeps what `raw` shows in it**, as a `glyf` face does
/// (`page_operations.rs`): a bare program and an `OpenType` one as simple
/// fonts, their codes the characters `WinAnsiEncoding` gives them; the
/// `OpenType` one as a composite font, its codes the glyphs; and a CID-keyed
/// program, its codes the CIDs its charset gives the glyphs — each kept in a
/// subset that is still cut, and each composite glyph measured in `/W`.
#[test]
fn every_cff_kind_keeps_what_raw_shows_in_it() {
    let cff = cff_program(None);
    for (label, program) in [
        ("a bare cff drawn through raw", cff.clone()),
        ("an opentype cff drawn through raw", otto(&cff)),
    ] {
        let doc = raw_document(
            label,
            |builder| assert!(builder.add_embedded_font(b"F0", b"Fixture", &program)),
            b"BT /F0 24 Tf 20 40 Td (AC) Tj ET",
        );
        let (embedded_program, _, _) = embedded(&doc, b"F0");
        assert!(embedded_program.len() < program.len(), "{label}: a subset");
        let inner = cff_of(&embedded_program);
        outlines_agree(&cff, &inner, &[0, 1, 3]);
        let after = tinker_pdf_font::Cff::parse(&inner).expect("it parses");
        assert!(
            after
                .outline(2)
                .expect("glyph 2 answers")
                .segments
                .is_empty(),
            "{label}: `B` was not shown"
        );
    }

    let program = otto(&cff);
    let doc = raw_document(
        "an opentype cff drawn through raw as a composite font",
        |builder| assert!(builder.add_cid_font(b"C0", b"Fixture", &program)),
        b"BT /C0 24 Tf 20 40 Td <00040009> Tj ET",
    );
    let (embedded_program, _, _) = embedded(&doc, b"C0");
    assert!(embedded_program.len() < program.len(), "a subset");
    let inner = cff_of(&embedded_program);
    outlines_agree(&cff, &inner, &[0, 4, 9]);
    let after = tinker_pdf_font::Cff::parse(&inner).expect("it parses");
    assert!(after
        .outline(5)
        .expect("glyph 5 answers")
        .segments
        .is_empty());
    // The wrapper's `hmtx` gives glyph `g` 500 + g units of a 1000-unit em.
    let cid = descendant(&doc, &page_font(&doc, b"C0"));
    assert_eq!(widths(&doc, &cid), [4.0, 504.0, 9.0, 509.0]);

    let program = cid_keyed_program();
    let doc = raw_document(
        "a cid-keyed cff drawn through raw",
        |builder| assert!(builder.add_cid_font(b"C0", b"Fixture", &program)),
        b"BT /C0 24 Tf 20 40 Td <0025002A> Tj ET",
    );
    let (embedded_program, _, _) = embedded(&doc, b"C0");
    assert!(embedded_program.len() < program.len(), "a subset");
    outlines_agree_by_cid(&program, &embedded_program, &[37, 42]);
    let cid = descendant(&doc, &page_font(&doc, b"C0"));
    assert_eq!(widths(&doc, &cid), [37.0, 600.0, 42.0, 600.0]);
}
