//! A Type 42 program a PDF embeds, drawn as the TrueType face it wraps
//! (FT-10.3, `docs/design/type42-and-multiple-master.md`).
//!
//! 9.9's Table 124 gives a Type 42 program no key, so a page embeds one under a
//! key meant for another format, and the facade recognises it by its content
//! under any of the three. Each page here embeds a program wrapping
//! `render_support`'s synthesised face (`type42_support`) and is held to its
//! twin embedding the face itself under `/FontFile2`: the same pixels, the
//! same SVG and the same text, each font choosing its glyphs by the route its
//! dictionary takes — a `/TrueType` font through the face's `cmap`, a `/Type1`
//! font by name through `/CharStrings`, a composite font through its
//! `/CIDToGIDMap`.

mod render_support;
mod type42_support;
mod written_support;

use tinker_pdf::{
    Document, Hinting, ProgramKey, RenderOptions, RenderWarning, SvgOptions, SvgWarning,
    WarningKind,
};

use render_support::{curvy_font, ink};
use type42_support::{
    cids, page, program, program_named, twin_page, type42_page, BuiltIn, Dictionary, Embedded,
    Strings,
};

/// The first page of `bytes` rendered with `options`.
fn render(bytes: &[u8], options: &RenderOptions) -> tinker_pdf::Bitmap {
    Document::open(bytes.to_vec())
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(options)
}

/// `face` with the table `tag` taken out of its directory and its data,
/// every other table where its record says it is.
fn without_table(face: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    let count = usize::from(u16::from_be_bytes([face[4], face[5]]));
    let records: Vec<(&[u8], &[u8])> = (0..count)
        .map(|i| {
            let record = &face[12 + 16 * i..28 + 16 * i];
            let offset =
                u32::from_be_bytes([record[8], record[9], record[10], record[11]]) as usize;
            let length =
                u32::from_be_bytes([record[12], record[13], record[14], record[15]]) as usize;
            (&record[0..4], &face[offset..offset + length])
        })
        .filter(|(at, _)| at != tag)
        .collect();
    let mut out = face[..4].to_vec();
    out.extend_from_slice(&(records.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + 16 * records.len();
    let mut body = Vec::new();
    for (at, data) in &records {
        out.extend_from_slice(at);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += data.len();
        body.extend_from_slice(data);
    }
    out.extend_from_slice(&body);
    out
}

/// The `Type42Program` warnings a document holds, each with its object's
/// number.
fn type42_warnings(document: &Document) -> Vec<(Option<u32>, ProgramKey)> {
    document
        .warnings()
        .iter()
        .filter_map(|warning| match warning.kind {
            WarningKind::Type42Program(key) => Some((warning.object.map(|r| r.num), key)),
            _ => None,
        })
        .collect()
}

/// **A Type 42 face draws as its embedded TrueType**: a page whose three
/// fonts embed Type 42 programs — a `/TrueType` font's under `/FontFile2` in
/// hexadecimal strings, a `/Type1` font's under `/FontFile` in binary
/// strings, a composite font's under `/FontFile3` — renders byte for byte as
/// its twin embedding the face itself under `/FontFile2`, unhinted and
/// autohinted, and its `to_svg` and its extracted text are the twin's.
#[test]
fn a_type42_face_draws_as_its_embedded_truetype() {
    let face = curvy_font();
    let wrapped = type42_page(&face);
    let twin = twin_page(&face);
    for options in [
        RenderOptions::default(),
        RenderOptions {
            hinting: Hinting::FontOrAuto,
            ..RenderOptions::default()
        },
    ] {
        let drawn = render(&wrapped, &options);
        let expected = render(&twin, &options);
        assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
        assert!(
            ink(&expected) > 1000,
            "the twin draws its three lines: {} pixels",
            ink(&expected)
        );
        assert_eq!(
            drawn.data, expected.data,
            "the Type 42 page draws its twin's pixels under {:?}",
            options.hinting
        );
    }

    let document = Document::open(wrapped).expect("it opens");
    let twin_document = Document::open(twin).expect("it opens");
    let (page, twin_page) = (
        document.page(0).expect("a page"),
        twin_document.page(0).expect("a page"),
    );
    let svg = page.to_svg(&SvgOptions::default());
    assert!(svg.warnings.is_empty(), "{:?}", svg.warnings);
    assert_eq!(
        svg.markup,
        twin_page.to_svg(&SvgOptions::default()).markup,
        "the SVG is the twin's"
    );
    let text = page.text().plain_text();
    assert!(
        text.contains("Determinism, and the"),
        "the page reads: {text:?}"
    );
    assert_eq!(
        text,
        twin_page.text().plain_text(),
        "the text is the twin's"
    );
}

/// A `/Type1` font naming no `/Encoding` reads a Type 42 program through the
/// program's own `StandardEncoding` and its `/CharStrings` (9.6.5.2), and
/// draws the glyphs its twin — the same dictionary over the face, read
/// through the `cmap` — draws for the same letters.
#[test]
fn a_type1_dictionary_reads_a_type42_program_through_its_built_in_encoding() {
    let face = curvy_font();
    let content = "BT /F0 14 Tf 10 40 Td (Determinism, and the) Tj ET";
    let wrapped = page(
        &face,
        &[Embedded {
            name: "F0",
            dictionary: Dictionary::Type1BuiltIn,
            key: "FontFile",
            program: program(&face, Strings::Binary, BuiltIn::Standard),
        }],
        content,
        (200, 60),
    );
    let twin = page(
        &face,
        &[Embedded {
            name: "F0",
            dictionary: Dictionary::Type1BuiltIn,
            key: "FontFile2",
            program: face.clone(),
        }],
        content,
        (200, 60),
    );
    let drawn = render(&wrapped, &RenderOptions::default());
    assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
    assert!(ink(&drawn) > 300, "{} pixels", ink(&drawn));
    assert_eq!(
        drawn.data,
        render(&twin, &RenderOptions::default()).data,
        "the built-in encoding's names reach the twin's glyphs"
    );
}

/// A `/TrueType` font over a Type 42 face that carries no `cmap` reads each
/// code's name through `/CharStrings`, standing in for the `post` names a
/// TrueType face would give (9.6.5.4), and draws its twin's glyphs.
#[test]
fn a_truetype_dictionary_reads_names_where_the_face_has_no_cmap() {
    let face = curvy_font();
    let bare = without_table(&face, b"cmap");
    assert!(
        tinker_pdf_font::Sfnt::parse(&bare)
            .expect("the face parses")
            .text_subtable()
            .is_none(),
        "the face has no cmap to read"
    );
    let content = "BT /F0 14 Tf 10 40 Td (Determinism, and the) Tj ET";
    let wrapped = page(
        &face,
        &[Embedded {
            name: "F0",
            dictionary: Dictionary::TrueType,
            key: "FontFile2",
            program: program_named(&bare, &face, Strings::Hex, BuiltIn::Standard),
        }],
        content,
        (200, 60),
    );
    let twin = page(
        &face,
        &[Embedded {
            name: "F0",
            dictionary: Dictionary::TrueType,
            key: "FontFile2",
            program: face.clone(),
        }],
        content,
        (200, 60),
    );
    let drawn = render(&wrapped, &RenderOptions::default());
    assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
    assert!(ink(&drawn) > 300, "{} pixels", ink(&drawn));
    assert_eq!(
        drawn.data,
        render(&twin, &RenderOptions::default()).data,
        "the names reach the twin's glyphs"
    );
}

/// **A damaged Type 42 program reports `UnreadableFont`**: a program that
/// begins as one and is cut short, under each of the three keys, and one
/// whose strings reassemble no face, draws nothing and says so, in a render
/// and in `to_svg`; the text still reads, by the widths the dictionary
/// states, and no font is reported as read as Type 42.
#[test]
fn a_damaged_type42_program_reports_unreadable_font() {
    let face = curvy_font();
    let whole = program(&face, Strings::Hex, BuiltIn::Standard);
    let cut = whole[..whole.len() / 2].to_vec();
    let mut no_face = b"%!PS-TrueTypeFont-65536-65536-1\n11 dict begin\n\
                         /FontType 42 def\n/FontMatrix [1 0 0 1 0 0] def\n\
                         /Encoding StandardEncoding def\n/sfnts [<0001000000>] def\n"
        .to_vec();
    no_face.extend_from_slice(b"/CharStrings 1 dict dup begin /.notdef 0 def end def\n");
    for (damage, program) in [("cut short", cut), ("no face", no_face)] {
        for key in ["FontFile", "FontFile2", "FontFile3"] {
            let bytes = page(
                &face,
                &[Embedded {
                    name: "F0",
                    dictionary: Dictionary::TrueType,
                    key,
                    program: program.clone(),
                }],
                "BT /F0 14 Tf 10 40 Td (Determinism) Tj ET",
                (200, 60),
            );
            let document = Document::open(bytes).expect("it opens");
            let page = document.page(0).expect("a page");
            let drawn = page.render(&RenderOptions::default());
            assert_eq!(ink(&drawn), 0, "{damage} under /{key}: nothing is drawn");
            assert!(
                drawn.warnings.contains(&RenderWarning::UnreadableFont),
                "{damage} under /{key}: {:?}",
                drawn.warnings
            );
            let svg = page.to_svg(&SvgOptions::default());
            assert!(
                svg.warnings
                    .contains(&SvgWarning::Render(RenderWarning::UnreadableFont)),
                "{damage} under /{key}: {:?}",
                svg.warnings
            );
            assert_eq!(page.text().plain_text().trim(), "Determinism");
            assert!(
                type42_warnings(&document).is_empty(),
                "{damage} under /{key}: a program not read is not reported read"
            );
        }
    }
}

/// Each font whose program is read as Type 42 and drawn is reported once on
/// the document's warnings, against the font's dictionary, naming the key the
/// program was found under — however many glyphs and renders meet it.
#[test]
fn a_type42_program_is_reported_once_a_font_naming_its_key() {
    let document = Document::open(type42_page(&curvy_font())).expect("it opens");
    let page = document.page(0).expect("a page");
    for _ in 0..2 {
        let drawn = page.render(&RenderOptions::default());
        assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
    }
    let _ = page.to_svg(&SvgOptions::default());
    // The three fonts' dictionaries are objects 5, 9 and 13 (`type42_support::page`).
    assert_eq!(
        type42_warnings(&document),
        [
            (Some(5), ProgramKey::FontFile2),
            (Some(9), ProgramKey::FontFile),
            (Some(13), ProgramKey::FontFile3),
        ],
        "{:?}",
        document.warnings()
    );
}

/// A dictionary no route takes to a Type 42 program's glyph — a composite
/// font whose descendant is a `/CIDFontType0`, a CIDFont of CFF — draws what
/// it drew before: nothing, reported unreadable, and no font reported read.
#[test]
fn a_dictionary_no_route_takes_draws_nothing() {
    let face = curvy_font();
    let bytes = page(
        &face,
        &[Embedded {
            name: "F0",
            dictionary: Dictionary::CidType0,
            key: "FontFile3",
            program: program(&face, Strings::Hex, BuiltIn::Standard),
        }],
        &format!("BT /F0 14 Tf 10 40 Td <{}> Tj ET", cids(&face, "Type 42")),
        (200, 60),
    );
    let document = Document::open(bytes).expect("it opens");
    let drawn = document
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default());
    assert_eq!(ink(&drawn), 0);
    assert!(
        drawn.warnings.contains(&RenderWarning::UnreadableFont),
        "{:?}",
        drawn.warnings
    );
    assert!(type42_warnings(&document).is_empty());
}

/// **A Type 42 program is written whole on save**, under the key and the name
/// it came with: the subsetter's glyph-usage walk reaches the glyphs the page
/// draws, as the renderer does, and the subsetter, which rewrites no Type 42
/// wrapper, leaves each program as it is and names why, so the saved page
/// draws what it drew. The first font's program is the third's as well, and is
/// there once.
#[test]
fn a_type42_program_is_written_whole_on_save() {
    use tinker_pdf::subset::UntouchedReason;
    use tinker_pdf::write::{save, SaveOptions, SubsetOutcome};
    let bytes = type42_page(&curvy_font());
    let document = Document::open(bytes.clone()).expect("it opens");
    let mut editor = document.editor();
    let saved = save(&mut editor, &SaveOptions::default());
    let SubsetOutcome::Cut(report) = saved.fonts else {
        panic!("a rewriting save cuts: {:?}", saved.fonts);
    };
    written_support::rewritten(
        "Type 42 programs kept whole",
        bytes.clone(),
        saved.bytes.clone(),
    );
    assert!(report.subsetted.is_empty(), "{report:?}");
    let untouched: Vec<(String, UntouchedReason)> = report
        .untouched
        .iter()
        .map(|u| (u.base_font.clone(), u.reason))
        .collect();
    assert_eq!(
        untouched,
        [
            ("Curvy".to_string(), UntouchedReason::ProgramNotRebuildable),
            ("Curvy".to_string(), UntouchedReason::ProgramNotRebuildable),
        ],
        "{report:?}"
    );
    // The three fonts' programs are objects 7, 11 and 15 (`type42_support::page`).
    let joined: Vec<(u32, u32)> = report
        .joined
        .iter()
        .map(|one| (one.program.num, one.into.num))
        .collect();
    assert_eq!(joined, [(15, 7)], "{report:?}");
    let saved_document = Document::open(saved.bytes.clone()).expect("the save opens");
    let fonts = saved_document.fonts();
    assert!(
        fonts.iter().all(|font| font.base_font == "Curvy"),
        "every font keeps its name: {fonts:?}"
    );
    assert_eq!(
        render(&saved.bytes, &RenderOptions::default()).data,
        render(&bytes, &RenderOptions::default()).data,
        "the saved page draws what it drew"
    );
}
