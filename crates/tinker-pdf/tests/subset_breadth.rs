//! FT-11's subsets on save, through the facade (`docs/design/subsetting.md`):
//! a Type 1 program cut down to the glyphs its pages draw, the same program
//! converted to CFF and cut when the save asks, and a CFF whose subroutine
//! calls renumbering cannot rewrite, flattened. Each saved document is re-read
//! and drawn page by page against the original, held to the strict validator,
//! and its report read.
//!
//! Every program is built byte by byte in the test — a Type 1 program
//! through `tinker_pdf_font::type1`'s own cipher (`type1_support`) — so which
//! glyphs a page draws, which subroutines they reach and what must leave the
//! program are all known in advance.

mod render_support;
mod type1_support;
mod written_support;

use tinker_pdf::subset::{SubsetReport, UnconvertedReason, UntouchedReason};
use tinker_pdf::write::{save, FontPolicy, SaveOptions, SubsetOutcome, Type1Programs};
use tinker_pdf::{Document, FindingKind, RenderOptions};
use tinker_pdf_cos::{CosDocument, Dict, ObjRef, Object, WriteMode, WriteOptions, XrefEntry};
use tinker_pdf_font::{Cff, Type1, Type1CffRefusal};

use type1_support::{
    n, rect, CALLOTHERSUBR, CALLSUBR, CLOSEPATH, ENDCHAR, HLINETO, HSBW, POP, RETURN, RMOVETO, SBW,
    SEAC, VLINETO,
};

// ---------------------------------------------------------------------------
// The fixture.
// ---------------------------------------------------------------------------

/// The flex and hint-replacement subroutines chapter 8.4 fixes, and three
/// that draw parts of glyphs: 5 the left of `A`, 6 the bottom of `B`, and 7,
/// which only `D` calls.
fn subrs() -> Vec<(i64, Vec<u8>)> {
    vec![
        (
            0,
            [
                n(&[3, 0]),
                CALLOTHERSUBR.to_vec(),
                POP.to_vec(),
                POP.to_vec(),
                vec![12, 33, RETURN],
            ]
            .concat(),
        ),
        (
            1,
            [n(&[0, 1]), CALLOTHERSUBR.to_vec(), vec![RETURN]].concat(),
        ),
        (
            2,
            [n(&[0, 2]), CALLOTHERSUBR.to_vec(), vec![RETURN]].concat(),
        ),
        (3, vec![RETURN]),
        (4, [n(&[0, -10]), vec![5, RETURN]].concat()),
        (
            5,
            [
                n(&[300]),
                vec![HLINETO],
                n(&[700]),
                vec![VLINETO],
                n(&[-300]),
                vec![HLINETO],
                n(&[4]),
                vec![CALLSUBR, RETURN],
            ]
            .concat(),
        ),
        (
            6,
            [
                n(&[700]),
                vec![HLINETO],
                n(&[300]),
                vec![VLINETO],
                n(&[-700]),
                vec![HLINETO, RETURN],
            ]
            .concat(),
        ),
        (7, [n(&[400, 400]), vec![5, RETURN]].concat()),
    ]
}

/// A glyph `0 800 hsbw x y rmoveto <subr> callsubr closepath endchar`.
fn calling(x: i32, y: i32, subr: i32) -> Vec<u8> {
    [
        n(&[0, 800]),
        vec![HSBW],
        n(&[x, y]),
        vec![RMOVETO],
        n(&[subr]),
        vec![CALLSUBR, CLOSEPATH, ENDCHAR],
    ]
    .concat()
}

/// The fixture's glyphs, in program order: `.notdef`, `A`, `B`, `C`, `D`,
/// `E`, `F` (in no encoding), `acute` and `Aacute`.
fn glyphs() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (".notdef", [n(&[0, 800]), vec![HSBW, ENDCHAR]].concat()),
        ("A", calling(100, 0, 5)),
        ("B", calling(50, 50, 6)),
        ("C", rect(800, 200, 200, 400, 400)),
        ("D", calling(100, 100, 7)),
        ("E", rect(800, 0, 600, 800, 100)),
        ("F", rect(800, 300, 0, 100, 800)),
        ("acute", rect(300, 100, 750, 150, 150)),
        (
            "Aacute",
            // asb adx ady bchar achar seac: `A` is StandardEncoding 65 and
            // `acute` 194.
            [
                n(&[0, 800]),
                vec![HSBW],
                n(&[0, 200, 50, 65, 194]),
                SEAC.to_vec(),
            ]
            .concat(),
        ),
    ]
}

/// The built-in encoding: A to E at 65 to 69, `acute` at 194 and `Aacute`
/// at 201. `F` is in none.
const ENCODING: &[(u8, &str)] = &[
    (65, "A"),
    (66, "B"),
    (67, "C"),
    (68, "D"),
    (69, "E"),
    (194, "acute"),
    (201, "Aacute"),
];

fn fixture_program() -> type1_support::Program {
    type1_support::program(&glyphs(), &subrs(), ENCODING)
}

/// One font dictionary: its `/Encoding` entry and `/ToUnicode` reference, if
/// any, and the descriptor and program objects it names.
struct Font {
    encoding: &'static str,
    to_unicode: Option<u32>,
    descriptor: u32,
}

/// A document whose pages each show one string in `F0` — and in `F1`, where
/// a second font is given, a second string — over the Type 1 program `program`
/// with the descriptor's `charset` entry, if any.
fn document(
    program: &type1_support::Program,
    fonts: &[Font],
    pages: &[&[(&str, &str)]],
    charset: Option<&str>,
    to_unicode: Option<&str>,
) -> Vec<u8> {
    document_claiming(program, fonts, pages, charset, to_unicode, None)
}

/// [`document`], its catalog carrying `metadata`, an XMP packet, where one is
/// given.
fn document_claiming(
    program: &type1_support::Program,
    fonts: &[Font],
    pages: &[&[(&str, &str)]],
    charset: Option<&str>,
    to_unicode: Option<&str>,
    metadata: Option<&str>,
) -> Vec<u8> {
    // 1 catalog, 2 pages, 3 descriptor, 4 program, 5 ToUnicode, then the
    // fonts, then each page and its content, then the metadata.
    let font_at = 6u32;
    let page_at = font_at + fonts.len() as u32;
    let metadata_at = page_at + 2 * pages.len() as u32;
    let widths = vec!["800"; 201 - 65 + 1].join(" ");
    let catalog = match metadata {
        Some(_) => format!("<< /Type /Catalog /Pages 2 0 R /Metadata {metadata_at} 0 R >>"),
        None => "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
    };
    let mut objects: Vec<Vec<u8>> = vec![
        catalog.into_bytes(),
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            (0..pages.len())
                .map(|i| format!("{} 0 R", page_at + 2 * i as u32))
                .collect::<Vec<_>>()
                .join(" ")
        )
        .into_bytes(),
        format!(
            "<< /Type /FontDescriptor /FontName /Fixture /Flags 32 \
             /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
             /CapHeight 700 /StemV 80 /FontFile 4 0 R{} >>",
            charset
                .map(|names| format!(" /CharSet ({names})"))
                .unwrap_or_default()
        )
        .into_bytes(),
        type1_support::font_file(program),
        render_support::raw_stream(
            "",
            format!(
                "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
                 /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
                 1 begincodespacerange\n<00> <FF>\nendcodespacerange\n\
                 1 beginbfchar\n{}\nendbfchar\nendcmap\n\
                 CMapName currentdict /CMap defineresource pop\nend\nend\n",
                to_unicode.unwrap_or("<20> <0020>")
            )
            .as_bytes(),
        ),
    ];
    for font in fonts {
        objects.push(
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /Fixture /FirstChar 65 \
                 /LastChar 201 /Widths [{widths}] /FontDescriptor {} 0 R{}{} >>",
                font.descriptor,
                font.encoding,
                font.to_unicode
                    .map(|at| format!(" /ToUnicode {at} 0 R"))
                    .unwrap_or_default()
            )
            .into_bytes(),
        );
    }
    let names: Vec<String> = (0..fonts.len())
        .map(|i| format!("/F{i} {} 0 R", font_at + i as u32))
        .collect();
    for (i, shown) in pages.iter().enumerate() {
        let content: String = shown
            .iter()
            .enumerate()
            .map(|(line, (font, text))| {
                format!(
                    "BT /{font} 40 Tf 10 {} Td ({text}) Tj ET\n",
                    80 - 45 * line as i32
                )
            })
            .collect();
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 130] \
                 /Resources << /Font << {} >> >> /Contents {} 0 R >>",
                names.join(" "),
                page_at + 2 * i as u32 + 1
            )
            .into_bytes(),
        );
        objects.push(render_support::raw_stream("", content.as_bytes()));
    }
    if let Some(packet) = metadata {
        objects.push(render_support::raw_stream(
            "/Type /Metadata /Subtype /XML",
            packet.as_bytes(),
        ));
    }
    render_support::raw_pdf(&objects)
}

/// One font over the fixture with no `/Encoding` and no `/ToUnicode`.
fn plain_font() -> Vec<Font> {
    vec![Font {
        encoding: "",
        to_unicode: None,
        descriptor: 3,
    }]
}

/// Two pages: `AB` on the first, and `C` and `Aacute` (code 201) on the
/// second, so `D`, `E`, `F` and subroutine 7 are nobody's.
fn two_pages() -> Vec<u8> {
    document(
        &fixture_program(),
        &plain_font(),
        &[&[("F0", "AB")], &[("F0", "C\\311")]],
        Some("/A/B/C/D/E/F/acute/Aacute"),
        None,
    )
}

// ---------------------------------------------------------------------------
// Reading what came out.
// ---------------------------------------------------------------------------

/// The document saved by the facade's default save: subset, rewritten.
fn saved(bytes: &[u8]) -> (Vec<u8>, SubsetReport) {
    saved_with(bytes, &SaveOptions::default())
}

/// The document saved with its Type 1 programs converted to CFF.
fn converted(bytes: &[u8]) -> (Vec<u8>, SubsetReport) {
    saved_with(
        bytes,
        &SaveOptions {
            type1: Type1Programs::Convert,
            ..SaveOptions::default()
        },
    )
}

/// The document saved by `options`, which rewrite and cut, held as a save of
/// its input.
fn saved_with(bytes: &[u8], options: &SaveOptions) -> (Vec<u8>, SubsetReport) {
    let doc = Document::open(bytes.to_vec()).expect("the fixture opens");
    let mut editor = doc.editor();
    let saved = save(&mut editor, options);
    let report = match saved.fonts {
        SubsetOutcome::Cut(report) => report,
        other => panic!("a rewriting save cuts: {other:?}"),
    };
    written_support::rewritten("a subset on save", bytes, &saved.bytes);
    (saved.bytes, report)
}

/// Each page's pixels at 72 dpi.
fn pages_drawn(bytes: &[u8]) -> Vec<Vec<u8>> {
    let doc = Document::open(bytes.to_vec()).expect("it opens");
    (0..doc.page_count())
        .map(|i| {
            let bitmap = doc
                .page(i)
                .expect("a page")
                .render(&RenderOptions::default());
            assert!(
                bitmap.data.iter().any(|v| *v < 250),
                "page {i} draws: {:?}",
                bitmap.warnings
            );
            bitmap.data
        })
        .collect()
}

/// Every embedded program in the document: the stream's dictionary and its
/// decoded bytes, with the descriptor that names it.
fn programs(bytes: &[u8]) -> Vec<(Dict, Vec<u8>, Dict)> {
    programs_in(&CosDocument::open(bytes.to_vec()).expect("it opens"))
}

/// [`programs`], of a document already open, whose names the dictionaries'
/// keys are.
fn programs_in(doc: &CosDocument) -> Vec<(Dict, Vec<u8>, Dict)> {
    let mut out = Vec::new();
    for (number, entry) in doc.xref().iter() {
        if number == 0 || matches!(entry, XrefEntry::Free { .. }) {
            continue;
        }
        let Ok(object) = doc.get(ObjRef::new(number, 0)) else {
            continue;
        };
        let Object::Dict(descriptor) = object.as_ref() else {
            continue;
        };
        let Some(program) = descriptor.get_ref(doc.intern(b"FontFile")) else {
            continue;
        };
        let stream = doc.get(program).expect("the program");
        let dict = stream.as_dict().expect("a stream").clone();
        let decoded = doc.stream_decoded(program).expect("it decodes");
        out.push((dict, decoded, descriptor.clone()));
    }
    out
}

/// The one Type 1 program in a document, parsed, and the document its
/// dictionaries were read from: a name means something only against the
/// table of the document that issued it, so their keys are looked up through
/// this one.
fn only_program(bytes: &[u8]) -> (Dict, Vec<u8>, Dict, CosDocument) {
    let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
    let mut found = programs_in(&doc);
    assert_eq!(found.len(), 1, "one program");
    let (dict, decoded, descriptor) = found.remove(0);
    (dict, decoded, descriptor, doc)
}

/// The glyph names a program carries, in its order.
fn names_in(program: &[u8]) -> Vec<String> {
    let font = Type1::parse(program).expect("a Type 1 program");
    (0..font.glyph_count())
        .map(|i| String::from_utf8_lossy(font.glyph_name(i).expect("in range")).into_owned())
        .collect()
}

// ---------------------------------------------------------------------------
// FT-11.4's exit.
// ---------------------------------------------------------------------------

/// **Each page draws as it did**, pixel for pixel, from a program that no
/// longer carries the glyphs nobody draws.
#[test]
fn a_type1_subset_draws_the_used_glyphs_identically() {
    let original = two_pages();
    let (bytes, _) = saved(&original);
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));

    let (_, program, _, _) = only_program(&bytes);
    assert_eq!(
        names_in(&program),
        [".notdef", "A", "B", "C", "acute", "Aacute"],
        "the drawn glyphs, `.notdef` and Aacute's components, in program order"
    );
}

/// **The saved document passes the strict validator**, and every profile it
/// claims, as a save of its input.
#[test]
fn the_type1_subset_passes_the_strict_validator() {
    let original = two_pages();
    let (bytes, _) = saved(&original);
    let doc = Document::open(bytes).expect("it opens");
    assert_eq!(doc.validate(), Vec::new());
}

/// **The bytes saved are reported**: the program's size before and after,
/// under its new subset tag.
#[test]
fn the_bytes_saved_are_reported() {
    let original = two_pages();
    let (_, before, _, _) = only_program(&original);
    let (bytes, report) = saved(&original);
    let (_, after, _, _) = only_program(&bytes);

    assert_eq!(report.untouched, Vec::new(), "nothing is left whole");
    assert_eq!(report.subsetted.len(), 1);
    let cut = &report.subsetted[0];
    assert_eq!(cut.before, before.len());
    assert_eq!(cut.after, after.len());
    assert!(cut.after < cut.before, "{} -> {}", cut.before, cut.after);
    assert_eq!(cut.glyphs, 4, "A, B, C and Aacute were shown");
    let (tag, face) = cut.base_font.split_at(7);
    assert_eq!(face, "Fixture");
    assert!(tag.ends_with('+') && tag[..6].bytes().all(|b| b.is_ascii_uppercase()));
    assert_eq!(
        report.bytes_before() - report.bytes_after(),
        before.len() - after.len()
    );
}

// ---------------------------------------------------------------------------
// What else a Type 1 subset writes.
// ---------------------------------------------------------------------------

/// ISO 32000-2 Table 125: `/Length1`, `/Length2` and `/Length3` are the
/// subset's clear text, encrypted portion and trailer, and add up to it.
#[test]
fn the_three_lengths_are_the_subsets_segments() {
    let (bytes, _) = saved(&two_pages());
    let (dict, program, _, doc) = only_program(&bytes);
    let length = |key: &[u8]| {
        usize::try_from(dict.get_int(doc.intern(key)).expect("stated")).expect("positive")
    };
    let (one, two, three) = (length(b"Length1"), length(b"Length2"), length(b"Length3"));
    assert_eq!(one + two + three, program.len());
    assert!(program[..one].ends_with(b"currentfile eexec\n"));
    assert!(program[one + two..].ends_with(b"cleartomark\n"));
}

/// Table 120: a descriptor's `/CharSet` lists the subset's glyphs, `.notdef`
/// left out, in program order; one with none gains none.
#[test]
fn a_charset_lists_the_subsets_glyphs() {
    let (bytes, _) = saved(&two_pages());
    let (_, _, descriptor, doc) = only_program(&bytes);
    assert_eq!(
        descriptor
            .get_string(doc.intern(b"CharSet"))
            .map(|s| s.bytes.clone()),
        Some(b"/A/B/C/acute/Aacute".to_vec())
    );

    let bare = document(
        &fixture_program(),
        &plain_font(),
        &[&[("F0", "AB")]],
        None,
        None,
    );
    let (bytes, _) = saved(&bare);
    let (_, _, descriptor, doc) = only_program(&bytes);
    assert!(!descriptor.contains_key(doc.intern(b"CharSet")));
}

/// A code the document names nothing for, drawn here by its text and by a
/// reader following 9.6.5.2 by the built-in encoding, keeps both glyphs: the
/// `/ToUnicode` says code 66 is the letter A, and the built-in encoding's 66
/// is B.
#[test]
fn the_built_in_encodings_glyph_is_kept_beside_the_texts() {
    let fonts = vec![Font {
        encoding: "",
        to_unicode: Some(5),
        descriptor: 3,
    }];
    let original = document(
        &fixture_program(),
        &fonts,
        &[&[("F0", "B")]],
        None,
        Some("<42> <0041>"),
    );
    let (bytes, report) = saved(&original);
    assert_eq!(report.subsetted.len(), 1, "{report:?}");
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));
    let (_, program, _, _) = only_program(&bytes);
    let names = names_in(&program);
    for name in ["A", "B"] {
        assert!(names.iter().any(|n| n == name), "{name} kept: {names:?}");
    }
}

/// A code only this renderer's guess reaches — `F` is in no encoding, and
/// the code's text names it — leaves the program whole, as a code mapped by
/// guess does for every format.
#[test]
fn a_type1_font_a_guess_reaches_is_left_whole() {
    let original = document(
        &fixture_program(),
        &plain_font(),
        &[&[("F0", "AF")]],
        None,
        None,
    );
    let (bytes, report) = saved(&original);
    assert_eq!(report.subsetted, Vec::new());
    assert_eq!(report.untouched.len(), 1);
    assert_eq!(report.untouched[0].reason, UntouchedReason::CodeNotMapped);
    let (_, before, _, _) = only_program(&original);
    let (_, after, _, _) = only_program(&bytes);
    assert_eq!(after, before, "written through as it arrived");
}

/// Two font dictionaries over one program are one job: the program keeps the
/// glyphs either draws.
#[test]
fn a_program_two_fonts_share_keeps_both_fonts_glyphs() {
    let fonts = vec![
        Font {
            encoding: "",
            to_unicode: None,
            descriptor: 3,
        },
        Font {
            encoding: " /Encoding << /Differences [65 /E] >>",
            to_unicode: None,
            descriptor: 3,
        },
    ];
    let original = document(
        &fixture_program(),
        &fonts,
        &[&[("F0", "B"), ("F1", "A")]],
        None,
        None,
    );
    let (bytes, report) = saved(&original);
    assert_eq!(report.subsetted.len(), 1, "one job: {report:?}");
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));
    let (_, program, _, _) = only_program(&bytes);
    assert_eq!(names_in(&program), [".notdef", "B", "E"]);
}

/// A program the subsetter refuses by name is written through as it
/// arrived: here a drawn glyph calls a subroutine the program does not
/// define.
#[test]
fn a_type1_program_the_subsetter_refuses_is_left_whole() {
    let mut glyphs = glyphs();
    glyphs[1].1 = calling(100, 0, 50);
    let program = type1_support::program(&glyphs, &subrs(), ENCODING);
    let original = document(&program, &plain_font(), &[&[("F0", "AB")]], None, None);
    let (bytes, report) = saved(&original);
    assert_eq!(report.subsetted, Vec::new());
    assert_eq!(report.untouched.len(), 1);
    assert_eq!(
        report.untouched[0].reason,
        UntouchedReason::ProgramNotRebuildable
    );
    let (_, before, _, _) = only_program(&original);
    let (_, after, _, _) = only_program(&bytes);
    assert_eq!(after, before);
}

// ---------------------------------------------------------------------------
// FT-11.6: a CFF renumbering cannot rewrite, flattened.
// ---------------------------------------------------------------------------

/// A CFF INDEX of `items`, with four-byte offsets.
fn cff_index(items: &[Vec<u8>]) -> Vec<u8> {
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

/// One DICT entry, its operands in the fixed five-byte form, so the fixture
/// can compute its own offsets.
fn cff_entry(op: u8, operands: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in operands {
        out.push(29);
        out.extend_from_slice(&value.to_be_bytes());
    }
    out.push(op);
    out
}

/// A Type 2 number in the three-byte form.
fn t2(value: i16) -> Vec<u8> {
    let mut out = vec![28u8];
    out.extend_from_slice(&value.to_be_bytes());
    out
}

/// Three sides of a box `size` units on a side, from the pen: the lines
/// `endchar` closes.
fn box_sides(size: i16) -> Vec<u8> {
    let mut out = Vec::new();
    for (dx, dy) in [(size, 0), (0, size), (-size, 0)] {
        out.extend(t2(dx));
        out.extend(t2(dy));
        out.push(5); // rlineto
    }
    out
}

/// A bare CFF of `.notdef` and `A` to `D` over four local subroutines, three
/// of them boxes. `A` computes its subroutine's number — `-100 -7 add
/// callsubr`, subroutine 0 — so renumbering declines and the subset is
/// flattened; `B` and `D` call theirs by number, and `C` calls none.
fn flattened_cff() -> Vec<u8> {
    let start = [t2(0), t2(0), vec![21]].concat(); // 0 0 rmoveto
    let charstrings = vec![
        vec![14],
        [start.clone(), t2(-100), t2(-7), vec![12, 10, 10, 14]].concat(),
        [start.clone(), t2(-106), vec![10, 14]].concat(),
        [start.clone(), box_sides(450), vec![14]].concat(),
        [start, t2(-105), vec![10, 14]].concat(),
    ];
    let subrs = vec![
        [box_sides(600), vec![11]].concat(),
        [box_sides(300), vec![11]].concat(),
        [box_sides(200), vec![11]].concat(),
        vec![11],
    ];
    // defaultWidthX and nominalWidthX 600, then Subrs: the INDEX follows the
    // DICT, six bytes on.
    let mut private = cff_entry(20, &[600]);
    private.extend(cff_entry(21, &[600]));
    private.extend(cff_entry(19, &[private.len() as i32 + 6]));

    let header = [1u8, 0, 4, 4];
    let names = cff_index(&[b"Fixture".to_vec()]);
    let strings = cff_index(&[]);
    let gsubrs = cff_index(&[]);
    // Format 0: SIDs 34 to 37 are `A` to `D` among the standard strings.
    let charset = [0u8, 0, 34, 0, 35, 0, 36, 0, 37];
    let charstring_index = cff_index(&charstrings);
    let top = |charset_at: usize, charstrings_at: usize, private_at: usize| {
        [
            cff_entry(15, &[charset_at as i32]),
            cff_entry(17, &[charstrings_at as i32]),
            cff_entry(18, &[private.len() as i32, private_at as i32]),
        ]
        .concat()
    };
    // One Top DICT in an INDEX: a count, an offset size, two offsets.
    let top_index_len = 2 + 1 + 8 + top(0, 0, 0).len();
    let charset_at = header.len() + names.len() + top_index_len + strings.len() + gsubrs.len();
    let charstrings_at = charset_at + charset.len();
    let private_at = charstrings_at + charstring_index.len();

    let mut out = header.to_vec();
    out.extend(names);
    out.extend(cff_index(&[top(charset_at, charstrings_at, private_at)]));
    out.extend(strings);
    out.extend(gsubrs);
    assert_eq!(out.len(), charset_at, "the charset lands where it was put");
    out.extend(charset);
    out.extend(charstring_index);
    assert_eq!(out.len(), private_at);
    out.extend(private);
    out.extend(cff_index(&subrs));
    out
}

/// One page showing `ABC` in a simple font over `flattened_cff`, embedded
/// as a `/FontFile3` of `/Subtype /Type1C`.
fn cff_document() -> Vec<u8> {
    render_support::raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 130] \
          /Resources << /Font << /F0 5 0 R >> >> /Contents 4 0 R >>"
            .to_vec(),
        render_support::raw_stream("", b"BT /F0 40 Tf 10 40 Td (ABC) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Fixture /FirstChar 65 \
          /LastChar 68 /Widths [600 600 600 600] /FontDescriptor 6 0 R >>"
            .to_vec(),
        b"<< /Type /FontDescriptor /FontName /Fixture /Flags 32 \
          /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 1000 /Descent 0 \
          /CapHeight 700 /StemV 80 /FontFile3 7 0 R >>"
            .to_vec(),
        render_support::raw_stream("/Subtype /Type1C", &flattened_cff()),
    ])
}

/// The one `/FontFile3` program in a document, decoded.
fn cff_program(bytes: &[u8]) -> Vec<u8> {
    let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
    let mut found = Vec::new();
    for (number, entry) in doc.xref().iter() {
        if number == 0 || matches!(entry, XrefEntry::Free { .. }) {
            continue;
        }
        let Ok(object) = doc.get(ObjRef::new(number, 0)) else {
            continue;
        };
        let Object::Dict(descriptor) = object.as_ref() else {
            continue;
        };
        if let Some(program) = descriptor.get_ref(doc.intern(b"FontFile3")) {
            found.push(doc.stream_decoded(program).expect("it decodes"));
        }
    }
    assert_eq!(found.len(), 1, "one program");
    found.remove(0)
}

/// **A flattened CFF subset draws as the original did.** `A` computes its
/// subroutine's number, so renumbering declines and the save writes the
/// subset with every call inlined: the page draws pixel for pixel as it did,
/// `D` is gone, the program is reported cut and smaller, and the saved
/// document passes the strict validator.
#[test]
fn a_flattened_cff_subset_draws_the_used_glyphs_identically() {
    let original = cff_document();
    let (bytes, report) = saved(&original);
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));

    assert_eq!(report.untouched, Vec::new(), "nothing is left whole");
    assert_eq!(report.subsetted.len(), 1);
    let cut = &report.subsetted[0];
    assert!(cut.after < cut.before, "{} -> {}", cut.before, cut.after);
    assert_eq!(cut.glyphs, 3, "A, B and C were shown");

    let before = flattened_cff();
    let program = cff_program(&bytes);
    assert_eq!(program.len(), cut.after);
    let (original_font, subset) = (
        Cff::parse(&before).expect("the fixture is a CFF"),
        Cff::parse(&program).expect("the subset is a CFF"),
    );
    assert_eq!(subset.glyph_count(), 5, "glyph identifiers do not move");
    for glyph in 0..4 {
        assert_eq!(
            subset.outline(glyph).map(|outline| outline.segments),
            original_font.outline(glyph).map(|outline| outline.segments),
            "glyph {glyph}"
        );
        assert_eq!(subset.advance(glyph), original_font.advance(glyph));
    }
    assert!(
        subset.outline(4).expect("D answers").is_empty(),
        "D is nobody's"
    );

    let doc = Document::open(bytes).expect("it opens");
    assert_eq!(doc.validate(), Vec::new());
}

/// **A program that came with a page of another document is cut as the
/// document's own is**: every page draws as it did, and the stream still says
/// that it is a CFF.
#[test]
fn a_program_brought_in_with_a_page_is_cut_and_stays_what_it_is() {
    let (own, other) = (two_pages(), cff_document());
    let source = CosDocument::open(other.clone()).expect("it opens");
    let mut editor = Document::open(own.clone()).expect("it opens").editor();
    editor
        .import_page(&source, 0, 2)
        .expect("the page is brought in");
    let saved = save(&mut editor, &SaveOptions::default());
    written_support::authored("a page brought in", &saved.bytes);
    let drawn = [pages_drawn(&own), pages_drawn(&other)].concat();
    assert_eq!(pages_drawn(&saved.bytes), drawn);

    let report = saved.fonts.report().expect("a rewriting save cuts");
    assert_eq!((report.subsetted.len(), report.untouched.len()), (2, 0));
    let (stream, program, _, doc) = converted_program(&saved.bytes);
    assert_eq!(subtype(&stream, &doc).as_deref(), Some(&b"Type1C"[..]));
    let font = Cff::parse(&program).expect("a CFF");
    assert!(font.outline(4).expect("D answers").is_empty());
}

// ---------------------------------------------------------------------------
// FT-11.8: a Type 1 program converted to CFF on save, when asked.
// ---------------------------------------------------------------------------

/// The one `/FontFile3` program in a document: the stream's dictionary, its
/// decoded bytes and the descriptor naming it.
fn converted_program(bytes: &[u8]) -> (Dict, Vec<u8>, Dict, CosDocument) {
    let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
    let mut found = Vec::new();
    for (number, entry) in doc.xref().iter() {
        if number == 0 || matches!(entry, XrefEntry::Free { .. }) {
            continue;
        }
        let Ok(object) = doc.get(ObjRef::new(number, 0)) else {
            continue;
        };
        let Object::Dict(descriptor) = object.as_ref() else {
            continue;
        };
        let Some(program) = descriptor.get_ref(doc.intern(b"FontFile3")) else {
            continue;
        };
        let stream = doc.get(program).expect("the program");
        let dict = stream.as_dict().expect("a stream").clone();
        let decoded = doc.stream_decoded(program).expect("it decodes");
        found.push((dict, decoded, descriptor.clone()));
    }
    assert_eq!(found.len(), 1, "one /FontFile3 program");
    let (dict, decoded, descriptor) = found.remove(0);
    (dict, decoded, descriptor, doc)
}

/// The `/Subtype` a stream's dictionary names.
fn subtype(dict: &Dict, doc: &CosDocument) -> Option<Vec<u8>> {
    dict.get_name(doc.intern(b"Subtype"))
        .and_then(|name| doc.name_bytes(name))
        .map(|bytes| bytes.to_vec())
}

/// **A converted Type 1 font draws as the original did**, pixel for pixel:
/// the program is now a CFF under `/FontFile3 /Subtype /Type1C` with no
/// `/Length1` to `/Length3`, cut to the glyphs drawn — each drawing as the
/// Type 1 program drew it, the others empty — reported converted and smaller
/// under a new subset tag, and the descriptor keeps its `/CharSet`, the CFF
/// still naming every glyph the program named.
#[test]
fn a_converted_type1_font_draws_the_used_glyphs_identically() {
    let original = two_pages();
    let (bytes, report) = converted(&original);
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));

    assert_eq!(report.untouched, Vec::new(), "nothing is left whole");
    assert_eq!(report.unconverted, Vec::new(), "nothing stays Type 1");
    assert_eq!(report.subsetted.len(), 1);
    let cut = &report.subsetted[0];
    assert!(cut.converted);
    assert!(cut.after < cut.before, "{} -> {}", cut.before, cut.after);
    assert_eq!(cut.glyphs, 4, "A, B, C and Aacute were shown");
    let (_, before, _, _) = only_program(&original);
    assert_eq!(cut.before, before.len());
    let (tag, face) = cut.base_font.split_at(7);
    assert_eq!(face, "Fixture");
    assert!(tag.ends_with('+') && tag[..6].bytes().all(|b| b.is_ascii_uppercase()));

    assert!(programs(&bytes).is_empty(), "no /FontFile is left");
    let (dict, program, descriptor, doc) = converted_program(&bytes);
    assert_eq!(subtype(&dict, &doc), Some(b"Type1C".to_vec()));
    for key in [b"Length1".as_slice(), b"Length2", b"Length3"] {
        assert!(!dict.contains_key(doc.intern(key)));
    }
    assert_eq!(program.len(), cut.after);
    assert_eq!(
        descriptor
            .get_string(doc.intern(b"CharSet"))
            .map(|s| s.bytes.clone()),
        Some(b"/A/B/C/D/E/F/acute/Aacute".to_vec())
    );

    let cff = Cff::parse(&program).expect("the program is a CFF");
    let fixture = Type1::parse(&fixture_program().bytes).expect("the fixture parses");
    for name in ["A", "B", "C", "Aacute"] {
        let gid = cff.gid_for_name(name).expect("named in the charset");
        let index = fixture
            .glyph_for_name(name.as_bytes())
            .expect("in the fixture");
        assert_eq!(
            cff.outline(gid).map(|outline| outline.segments),
            fixture.outline(index).map(|outline| outline.segments),
            "{name}"
        );
        assert_eq!(cff.advance(gid), fixture.advance(index), "{name}");
    }
    for name in ["D", "E", "F", "acute"] {
        let gid = cff.gid_for_name(name).expect("still named");
        assert!(
            cff.outline(gid).expect("it answers").is_empty(),
            "{name} is nobody's"
        );
    }
}

/// **The converted document passes the strict validator**, and the PDF/A
/// pairing: claiming PDF/A-2b, the save is held to no more findings than its
/// input, and no finding says a `/FontFile3` is wrong for a `/Type1` font,
/// unreadable, or of other widths than the dictionary's.
#[test]
fn the_converted_font_passes_the_strict_validator_and_the_pdfa_pairing() {
    let (bytes, _) = converted(&two_pages());
    let doc = Document::open(bytes).expect("it opens");
    assert_eq!(doc.validate(), Vec::new());

    let packet = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/"
 pdfaid:part="2" pdfaid:conformance="B"/></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#;
    let claimed = document_claiming(
        &fixture_program(),
        &plain_font(),
        &[&[("F0", "AB")], &[("F0", "C\\311")]],
        Some("/A/B/C/D/E/F/acute/Aacute"),
        None,
        Some(packet),
    );
    let (bytes, report) = converted(&claimed);
    assert_eq!(report.subsetted.len(), 1, "{report:?}");
    assert!(report.subsetted[0].converted);
    let findings: Vec<FindingKind> = Document::open(bytes)
        .expect("it opens")
        .validate_pdfa()
        .findings
        .into_iter()
        .map(|finding| finding.kind)
        .collect();
    assert!(
        !findings.iter().any(|kind| matches!(
            kind,
            FindingKind::FontProgramSubtypeMismatch { .. }
                | FindingKind::FontProgramUnreadable { .. }
                | FindingKind::FontNotEmbedded { .. }
                | FindingKind::GlyphWidthInconsistent { .. }
        )),
        "{findings:?}"
    );
}

/// **A default save leaves every Type 1 program a Type 1 program**: cut,
/// under `/FontFile`, and reported converted by nothing.
#[test]
fn a_default_save_leaves_the_program_type1() {
    let (bytes, report) = saved(&two_pages());
    assert_eq!(report.subsetted.len(), 1);
    assert!(!report.subsetted[0].converted);
    assert_eq!(report.unconverted, Vec::new());
    let (_, program, descriptor, doc) = only_program(&bytes);
    assert!(Type1::parse(&program).is_some());
    assert!(!descriptor.contains_key(doc.intern(b"FontFile3")));
}

/// A program the converter refuses is cut as a Type 1 program and named:
/// here `B` sets its side bearing with `sbw` and a vertical one, which Type 2
/// has no place for.
#[test]
fn a_program_the_converter_refuses_is_cut_as_a_type1_program() {
    let mut glyphs = glyphs();
    glyphs[2].1 = [
        n(&[50, 10, 800, 0]),
        SBW.to_vec(),
        n(&[0, 40]),
        vec![RMOVETO],
        n(&[6]),
        vec![CALLSUBR, CLOSEPATH, ENDCHAR],
    ]
    .concat();
    let program = type1_support::program(&glyphs, &subrs(), ENCODING);
    let original = document(&program, &plain_font(), &[&[("F0", "AB")]], None, None);
    let (bytes, report) = converted(&original);
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));
    assert_eq!(report.subsetted.len(), 1, "{report:?}");
    assert!(!report.subsetted[0].converted);
    assert_eq!(report.unconverted.len(), 1);
    assert_eq!(
        report.unconverted[0].reason,
        UnconvertedReason::Refused(Type1CffRefusal::VerticalMetrics)
    );
    assert_eq!(report.unconverted[0].base_font, "Fixture");
    let (_, program, _, _) = only_program(&bytes);
    assert_eq!(names_in(&program), [".notdef", "A", "B"]);
}

/// A code this renderer draws by its text and a CFF program's route by the
/// built-in encoding — the `/ToUnicode` says code 66 is the letter A, and the
/// built-in encoding's 66 is B — keeps the program Type 1, cut keeping both.
#[test]
fn a_code_the_cff_route_draws_otherwise_keeps_the_program_type1() {
    let fonts = vec![Font {
        encoding: "",
        to_unicode: Some(5),
        descriptor: 3,
    }];
    let original = document(
        &fixture_program(),
        &fonts,
        &[&[("F0", "B")]],
        None,
        Some("<42> <0041>"),
    );
    let (bytes, report) = converted(&original);
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));
    assert_eq!(report.subsetted.len(), 1, "{report:?}");
    assert!(!report.subsetted[0].converted);
    assert_eq!(report.unconverted.len(), 1);
    assert_eq!(
        report.unconverted[0].reason,
        UnconvertedReason::DrawsAnotherGlyph
    );
    let (_, program, _, _) = only_program(&bytes);
    let names = names_in(&program);
    for name in ["A", "B"] {
        assert!(names.iter().any(|n| n == name), "{name} kept: {names:?}");
    }
}

/// Two font dictionaries over one program are one job, converted once: both
/// fonts' codes reach their glyphs through the CFF, and the page draws as it
/// did.
#[test]
fn a_program_two_fonts_share_is_converted_once() {
    let fonts = vec![
        Font {
            encoding: "",
            to_unicode: None,
            descriptor: 3,
        },
        Font {
            encoding: " /Encoding << /Differences [65 /E] >>",
            to_unicode: None,
            descriptor: 3,
        },
    ];
    let original = document(
        &fixture_program(),
        &fonts,
        &[&[("F0", "B"), ("F1", "A")]],
        None,
        None,
    );
    let (bytes, report) = converted(&original);
    assert_eq!(pages_drawn(&bytes), pages_drawn(&original));
    assert_eq!(report.subsetted.len(), 1, "one job: {report:?}");
    assert!(report.subsetted[0].converted);
    let (_, program, _, _) = converted_program(&bytes);
    let cff = Cff::parse(&program).expect("a CFF");
    for (name, drawn) in [("B", true), ("E", true), ("A", false)] {
        let gid = cff.gid_for_name(name).expect("named");
        assert_eq!(
            !cff.outline(gid).expect("it answers").is_empty(),
            drawn,
            "{name}"
        );
    }
}

/// A font a guess reaches is left whole, and converted no more than cut.
#[test]
fn a_program_left_whole_is_not_converted() {
    let original = document(
        &fixture_program(),
        &plain_font(),
        &[&[("F0", "AF")]],
        None,
        None,
    );
    let (bytes, report) = converted(&original);
    assert_eq!(report.subsetted, Vec::new());
    assert_eq!(report.unconverted, Vec::new());
    assert_eq!(report.untouched.len(), 1);
    assert_eq!(report.untouched[0].reason, UntouchedReason::CodeNotMapped);
    let (_, before, _, _) = only_program(&original);
    let (_, after, _, _) = only_program(&bytes);
    assert_eq!(after, before, "written through as it arrived");
}

/// `FontPolicy::Keep` runs no font pass, so the conversion asked for converts
/// nothing.
#[test]
fn keeping_the_programs_converts_nothing() {
    let original = two_pages();
    let doc = Document::open(original.clone()).expect("it opens");
    let mut editor = doc.editor();
    let saved = save(
        &mut editor,
        &SaveOptions {
            fonts: FontPolicy::Keep,
            type1: Type1Programs::Convert,
            ..SaveOptions::default()
        },
    );
    assert_eq!(saved.fonts, SubsetOutcome::Kept);
    written_support::rewritten("a kept save", &original, &saved.bytes);
    let (_, before, _, _) = only_program(&original);
    let (_, after, _, _) = only_program(&saved.bytes);
    assert_eq!(after, before);
}

/// An incremental save converts as a rewrite does, and says the original
/// program is still in the file's prefix.
#[test]
fn an_incremental_save_converts_and_says_the_original_remains() {
    let original = two_pages();
    let doc = Document::open(original.clone()).expect("it opens");
    let mut editor = doc.editor();
    let saved = save(
        &mut editor,
        &SaveOptions {
            write: WriteOptions {
                mode: WriteMode::Incremental,
                ..WriteOptions::default()
            },
            type1: Type1Programs::Convert,
            ..SaveOptions::default()
        },
    );
    written_support::rewritten("an incremental conversion", &original, &saved.bytes);
    match &saved.fonts {
        SubsetOutcome::CutButTheOriginalsRemain(report) => {
            assert_eq!(report.subsetted.len(), 1, "{report:?}");
            assert!(report.subsetted[0].converted);
        }
        other => panic!("an appended save keeps the originals: {other:?}"),
    }
    assert!(saved.bytes.starts_with(&original));
    assert_eq!(pages_drawn(&saved.bytes), pages_drawn(&original));
}
