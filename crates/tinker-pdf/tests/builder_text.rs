//! Text set through `tinker_pdf::typeset` on the pages a document builder
//! makes (`docs/features/creation.md`, *Shaped text*).
//!
//! What a page says is what was typed: a line's glyphs are chosen, joined and
//! moved by its face's tables, and the document has to say which characters
//! they stand for. So the first test sets every text the shaping crate's
//! fixtures are shaped with, in the face each is shaped in, and reads the
//! pages back. The others hold what a caller laying out a page takes from the
//! call besides: a line's width, the font each character is set in, one font
//! embedded however many lines draw in it, and the bytes a font is read from.

mod epub_support;
mod written_support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use epub_support::typeface::{Face, Kern, Ligature};
use tinker_pdf::typeset::{BaseDirection, SetText, TextFont, TextFontError, TextStyle};
use tinker_pdf::{Document, DocumentBuilder, FontCoordinate, FontInstance, TextOptions};
use written_support::authored;

/// The shaping crate's committed fixtures.
fn shaping_data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tinker-pdf-shape/data")
}

/// The font crate's committed Latin, Greek and Cyrillic faces.
fn liberation(name: &str) -> Vec<u8> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tinker-pdf-font/data/liberation");
    std::fs::read(dir.join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Attribute `name` of an HTML tag, its character references read.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let at = tag.find(&needle)? + needle.len();
    let value = tag.get(at..)?;
    let value = value.get(..value.find('"')?)?;
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let end = at + rest[at..].find(';').expect("a reference ends");
        out.push(match &rest[at + 1..end] {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            number => {
                let number = number.strip_prefix('#').expect("a numeric reference");
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => number.parse(),
                };
                char::from_u32(code.expect("a number")).expect("a character")
            }
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// One text a committed fixture is shaped with.
struct Case {
    id: String,
    text: String,
    /// The user coordinates the face is shaped at.
    instance: FontInstance,
}

/// The cases of the text-rendering tests, by the face each is shaped in.
fn text_rendering_cases() -> BTreeMap<String, Vec<Case>> {
    let dir = shaping_data().join("text-rendering-tests/testcases");
    let mut pages: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("the fixtures are committed")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    pages.sort();
    let mut cases: BTreeMap<String, Vec<Case>> = BTreeMap::new();
    for page in pages {
        let html = std::fs::read_to_string(&page).expect("a test page is text");
        for tag in html
            .split('<')
            .filter(|tag| tag.starts_with("td class=\"expected"))
        {
            let tag = &tag[..tag.find('>').expect("a tag ends")];
            let instance = attribute(tag, "ft:var").map_or_else(Vec::new, |settings| {
                settings
                    .split(';')
                    .map(|setting| {
                        let (axis, value) = setting.split_once(':').expect("an axis and a value");
                        FontCoordinate::new(
                            axis.as_bytes().try_into().expect("four letters"),
                            value.parse().expect("a coordinate"),
                        )
                    })
                    .collect()
            });
            cases
                .entry(attribute(tag, "ft:font").expect("a face"))
                .or_default()
                .push(Case {
                    id: attribute(tag, "ft:id").expect("an identifier"),
                    text: attribute(tag, "ft:render").expect("a text"),
                    instance: FontInstance::User(instance),
                });
        }
    }
    cases
}

/// The texts the shaping crate's own suites shape in the other faces it
/// commits, and running text in each face's script.
const OTHER_FACES: [(&str, &[&str]); 4] = [
    (
        "devanagari/NotoSansDevanagari-Regular.ttf",
        &[
            "\u{915}\u{94D}\u{937}\u{924}\u{94D}\u{930}\u{93F}\u{92F}",
            "\u{939}\u{93F}\u{928}\u{94D}\u{926}\u{940} \u{92E}\u{947}\u{902} \u{932}\u{93F}\u{916}\u{93E}",
            "\u{930}\u{94D}\u{915} \u{915}\u{94D}\u{915}\u{93F} \u{966}\u{967}\u{968}\u{969}",
        ],
    ),
    (
        "graphite/DaiBannaSIL-Regular.ttf",
        &[
            "e\u{301} C\u{327}a\u{30A} n\u{303}o\u{308}s\u{30C} b\u{301}",
            "\u{19B6}\u{1982} \u{1980}\u{19B1}",
        ],
    ),
    (
        "graphite/Tagmukay-Regular.ttf",
        &["\u{2D30}\u{2D4E}\u{2D30}\u{2D63}\u{2D49}\u{2D56}"],
    ),
    (
        "graphite/AwamiNastaliq-Regular.ttf",
        &[
            "\u{628}\u{6CC}\u{646} \u{627}\u{631}\u{62F}\u{648}",
            "\u{6A9}\u{62A}\u{627}\u{628}",
            "\u{628}\u{6CC}\u{646} \u{6C1}\u{6CC}",
        ],
    ),
];

/// The one case whose face draws none of its text: `MORX-41/3`'s two glyphs
/// are both deleted by the face's `morx`, so no glyph stands on the page for
/// its characters to be read from.
const DRAWS_NOTHING: &str = "MORX-41/3";

/// A page's text as one line, without the end of line that closes it.
fn line_of(doc: &Document, page: u32) -> String {
    let text = doc.page(page).expect("a page").text().plain_text();
    text.strip_suffix('\n').unwrap_or(&text).to_owned()
}

/// Sets each case in the face at `program` on a page of its own, all of them
/// in one document, and holds each page's text to what was typed. Returns how
/// many were read.
fn round_trip(label: &str, program: &[u8], cases: &[Case]) -> usize {
    let mut builder = DocumentBuilder::new();
    let mut fonts: Vec<(FontInstance, TextFont)> = Vec::new();
    for case in cases {
        let font = match fonts.iter().find(|(at, _)| *at == case.instance) {
            Some((_, font)) => font.clone(),
            None => {
                let font = TextFont::at(program.to_vec(), 0, &case.instance)
                    .unwrap_or_else(|error| panic!("{label}: {error}"));
                fonts.push((case.instance.clone(), font.clone()));
                font
            }
        };
        let mut page = builder.begin_page(4_000.0, 200.0);
        let line = builder
            .set_text(
                &mut page,
                &TextStyle::new(&font, 12.0),
                100.0,
                100.0,
                &case.text,
            )
            .unwrap_or_else(|| panic!("{label}, {}: the line is drawn", case.id));
        assert_eq!(
            line.width() == 0.0 && line.missing().is_empty(),
            case.id == DRAWS_NOTHING,
            "{label}, {}: the line draws something",
            case.id
        );
        builder.push_page(page);
    }
    let doc = authored(label, builder.finish());
    for (page, case) in (0u32..).zip(cases) {
        let read = line_of(&doc, page);
        let typed = if case.id == DRAWS_NOTHING {
            ""
        } else {
            &case.text
        };
        assert_eq!(
            read,
            typed,
            "{label}, {}: read {:04X?}, typed {:04X?}",
            case.id,
            read.chars().map(u32::from).collect::<Vec<_>>(),
            typed.chars().map(u32::from).collect::<Vec<_>>()
        );
    }
    cases.len()
}

/// **Every text the shaping crate's fixtures hold is read off a page as it
/// was typed**, in logical order (ruling 14), in the face it is shaped in:
/// the text-rendering tests' every case, each at the instance it names, and
/// the Devanagari, New Tai Lue, Tifinagh and Urdu of the other faces the
/// crate commits. The cases of one face are pages of one document, so a glyph
/// one page draws for one text and another for another says each of them
/// where it stands.
#[test]
fn shaped_text_extracts_in_logical_order() {
    let fonts = shaping_data().join("text-rendering-tests/fonts");
    let mut read = 0;
    for (face, cases) in text_rendering_cases() {
        let program = std::fs::read(fonts.join(&face)).expect("the face is committed");
        read += round_trip(&face, &program, &cases);
    }
    assert!(read > 500, "the fixtures were found: {read}");
    for (face, texts) in OTHER_FACES {
        let program = std::fs::read(shaping_data().join(face)).expect("the face is committed");
        let cases: Vec<Case> = texts
            .iter()
            .map(|text| Case {
                id: (*text).to_owned(),
                text: (*text).to_owned(),
                instance: FontInstance::default(),
            })
            .collect();
        round_trip(face, &program, &cases);
    }
}

/// **A line reads as typed whichever way its paragraph runs**, though a page
/// does not say which: a right-to-left paragraph that opens and ends with
/// Latin words is drawn with its last word first, and one of Latin words with
/// their full stop first, so what its glyphs alone read is not what was typed.
/// A line its glyphs read right says nothing beside them.
#[test]
fn a_line_reads_as_typed_in_a_paragraph_of_either_direction() {
    let font = TextFont::new(liberation("LiberationSans-Regular.ttf")).expect("a face");
    let mixed =
        "Price \u{5DE}\u{5D7}\u{5D9}\u{5E8} 120.50 (\u{5E9}\u{5B8}\u{5DC}\u{5D5}\u{5DD}) end";
    let hebrew = "\u{5E9}\u{5DC}\u{5D5}\u{5DD}, \u{5DE}\u{5D7}\u{5D9}\u{5E8} 120 ";
    let (auto, left, right) = (
        BaseDirection::Auto,
        BaseDirection::LeftToRight,
        BaseDirection::RightToLeft,
    );
    // Each text, its paragraph's direction, and whether the glyphs alone read
    // as typed.
    for (text, direction, alone) in [
        (mixed, auto, true),
        (mixed, left, true),
        (mixed, right, false),
        ("Page 5.", auto, true),
        ("Page 5.", right, false),
        (hebrew, auto, true),
        (hebrew, right, true),
    ] {
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(500.0, 100.0);
        let style = TextStyle::new(&font, 14.0).with_direction(direction);
        let line = builder
            .set_text(&mut page, &style, 20.0, 40.0, text)
            .expect("the line is drawn");
        assert_eq!(line.text(), text);
        assert!(line.missing().is_empty(), "{:?}", line.missing());
        builder.push_page(page);
        let doc = authored("two directions", builder.finish());
        assert_eq!(line_of(&doc, 0), text, "{direction:?}");
        let drawn = TextOptions {
            ignore_actual_text: true,
            ..TextOptions::default()
        };
        let glyphs = doc.page(0).expect("a page").text_with(&drawn).plain_text();
        assert_eq!(
            glyphs.trim_end_matches('\n') == text,
            alone,
            "{direction:?}: the glyphs of {text:?} alone read {glyphs:?}"
        );
    }
}

/// **A line is as wide as it is drawn**: its width is its glyphs' advances,
/// the kerning between them in it, and the next line set where it ends
/// continues it.
#[test]
fn a_line_is_measured_as_it_is_drawn() {
    // 600 units a glyph, and `AV` 200 closer.
    let program = Face::new("Fixture Kerned", "AVX")
        .with_advance(600)
        .with_kern(Kern {
            first: 'A',
            second: 'V',
            script: *b"latn",
            feature: *b"kern",
            x_advance: -200,
        })
        .build();
    let font = TextFont::new(program).expect("a face");
    let style = TextStyle::new(&font, 10.0);
    let kerned = style.line("AVX");
    assert!((kerned.width() - 16.0).abs() < 1e-9, "{}", kerned.width());
    assert!((style.line("XX").width() - 12.0).abs() < 1e-9);

    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(200.0, 60.0);
    assert!(kerned.draw(&mut builder, &mut page, [1.0, 0.0, 0.0, 1.0, 20.0, 20.0]));
    assert!(style.line("X").draw(
        &mut builder,
        &mut page,
        [1.0, 0.0, 0.0, 1.0, 20.0 + kerned.width(), 20.0]
    ));
    builder.push_page(page);
    let doc = authored("measured", builder.finish());
    let text = doc.page(0).expect("a page").text();
    let origins: Vec<(String, f64)> = text
        .lines()
        .into_iter()
        .flat_map(|line| line.chars.clone())
        .map(|c| (c.text, c.origin.0))
        .collect();
    let expected = [("A", 20.0), ("V", 24.0), ("X", 30.0), ("X", 36.0)];
    assert_eq!(origins.len(), expected.len(), "{origins:?}");
    for ((text, x), (letter, at)) in origins.iter().zip(expected) {
        assert_eq!(text, letter);
        assert!((x - at).abs() < 1e-6, "{letter} at {x}, not {at}");
    }
}

/// **Each grapheme cluster is set in the first font that has it**, a letter
/// and its mark never in two, and a character no font has is named and drawn
/// as the first font's `.notdef`.
#[test]
fn a_cluster_is_set_in_the_first_font_that_has_it() {
    // The first face has `e` and no accent, so the accented letter is the
    // second's whole; a joiner is drawn as nothing and changes no font.
    let first = TextFont::new(Face::new("First", "abe ").with_advance(500).build()).expect("one");
    let second = TextFont::new(
        Face::new("Second", "e\u{301}\u{3B1}")
            .with_advance(700)
            .build(),
    )
    .expect("two");
    let style = TextStyle::new(&first, 10.0).or(&second);
    let text = "a\u{200D}be\u{301}\u{3B1} a\u{416}b\u{416}";
    let line = style.line(text);
    assert_eq!(line.missing(), ['\u{416}']);
    // Seven of the first's, its `.notdef` twice among them, and three of the
    // second's.
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(200.0, 60.0);
    assert!(line.draw(&mut builder, &mut page, [1.0, 0.0, 0.0, 1.0, 20.0, 20.0]));
    builder.push_page(page);
    let doc = authored("two fonts", builder.finish());
    assert_eq!(line_of(&doc, 0), text);
    let mut names: Vec<String> = doc.fonts().into_iter().map(|font| font.name).collect();
    names.sort();
    assert_eq!(names, ["First", "Second"]);
    assert!(first.covers("a\u{200D}b e") && !first.covers("e\u{301}"));
    assert!(second.covers("e\u{301}"));
}

/// **Lines in one font share one**, on however many pages and from however
/// many [`TextFont`]s of the same bytes, and a font no line draws in is not
/// in the document at all.
#[test]
fn lines_in_one_font_embed_it_once() {
    let program = liberation("LiberationSerif-Regular.ttf");
    let mut builder = DocumentBuilder::new();
    for text in ["The first page", "and the second", "and a third."] {
        let font = TextFont::new(program.clone()).expect("a face");
        let mut page = builder.begin_page(300.0, 100.0);
        assert!(builder
            .set_text(&mut page, &TextStyle::new(&font, 12.0), 20.0, 40.0, text)
            .is_some());
        builder.push_page(page);
    }
    let unused = TextFont::new(liberation("LiberationMono-Regular.ttf")).expect("a face");
    let measured = TextStyle::new(&unused, 12.0).line("measured and not drawn");
    assert!(measured.width() > 0.0);
    let bytes = builder.finish();
    assert!(
        bytes.len() < program.len() / 4,
        "one font, cut down to what is drawn: {} of {}",
        bytes.len(),
        program.len()
    );
    let doc = authored("one font", bytes);
    assert_eq!(doc.fonts().len(), 1);
    assert_eq!(line_of(&doc, 2), "and a third.");
}

/// Text set while an element is open is that element's, however many fonts
/// it takes, and the page's text is read through the structure tree.
#[test]
fn text_belongs_to_the_element_open_on_its_page() {
    let sans = TextFont::new(liberation("LiberationSans-Regular.ttf")).expect("a face");
    let face =
        Face::new("Fixture Arabic", "\u{633}\u{644}\u{627}\u{645}").with_ligature(Ligature {
            first: '\u{644}',
            second: '\u{627}',
            script: *b"arab",
            feature: *b"rlig",
        });
    let arabic = TextFont::new(face.build()).expect("a face");
    let style = TextStyle::new(&sans, 12.0).or(&arabic);
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    let text = "He said \u{633}\u{644}\u{627}\u{645}";
    let mut page = builder.begin_page(300.0, 100.0);
    page.tagged(b"P", |page| {
        let line = builder
            .set_text(page, &style, 20.0, 40.0, text)
            .expect("the line is drawn");
        assert!(line.missing().is_empty());
    });
    builder.push_page(page);
    let doc = authored("tagged", builder.finish());
    let structured = doc
        .page(0)
        .expect("a page")
        .structured_text()
        .expect("a structure tree");
    assert_eq!(structured.plain_text().trim_end(), text);
    assert_eq!(
        (structured.orphans, structured.unmarked),
        (0, 0),
        "nothing outside the element"
    );
}

/// A page of another builder, and a place no content stream can carry, are
/// refused, and nothing is drawn.
#[test]
fn a_line_that_cannot_be_drawn_is_refused() {
    let font = TextFont::new(liberation("LiberationSans-Regular.ttf")).expect("a face");
    let style = TextStyle::new(&font, 12.0);
    let mut builder = DocumentBuilder::new();
    let mut other = DocumentBuilder::new();
    let mut page = builder.begin_page(100.0, 100.0);
    assert!(other
        .set_text(&mut page, &style, 10.0, 10.0, "text")
        .is_none());
    assert!(builder
        .set_text(&mut page, &style, f64::NAN, 10.0, "text")
        .is_none());
    assert!(builder
        .set_text(&mut page, &TextStyle::new(&font, 0.0), 10.0, 10.0, "text")
        .is_none());
    let empty = builder
        .set_text(&mut page, &style, 10.0, 10.0, "")
        .expect("a line of nothing is drawn as nothing");
    assert_eq!(empty.width(), 0.0);
    assert!((empty.ascent() - 12.0 * font.ascent()).abs() < 1e-9);
    builder.push_page(page);
    let doc = authored("refused", builder.finish());
    assert_eq!(line_of(&doc, 0), "");
    assert!(doc.fonts().is_empty(), "nothing was registered for it");
}

/// **A font is read from what a font file is**: a face by itself, one in a
/// WOFF or a WOFF 2.0 container, one of a collection's, and an instance of a
/// variable one, `CFF2` outlines included. What sets no text is refused by
/// name.
#[test]
fn a_text_font_is_read_from_its_containers() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| {
        std::fs::read(root.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let width = |font: &TextFont, text: &str| TextStyle::new(font, 1_000.0).line(text).width();

    let woff = "crates/tinker-pdf-font/tests/woff";
    let plain = TextFont::new(read(&format!("{woff}/synthetic-2.ttf"))).expect("the face");
    for container in ["synthetic-2.woff", "synthetic-2.woff2"] {
        let font = TextFont::new(read(&format!("{woff}/{container}"))).expect(container);
        assert_eq!(font.name(), plain.name(), "{container}");
        assert_eq!(width(&font, "A"), width(&plain, "A"), "{container}");
    }
    assert_eq!(
        TextFont::new(read(&format!("{woff}/synthetic-2.woff"))[..40].to_vec()).err(),
        Some(TextFontError::Container)
    );

    let faces = [
        liberation("LiberationSans-Regular.ttf"),
        liberation("LiberationMono-Bold.ttf"),
    ];
    let collection = collection_of(&faces);
    let member = |face: u32| TextFont::at(collection.clone(), face, &FontInstance::default());
    assert_eq!(member(0).expect("the first").name(), "LiberationSans");
    let mono = member(1).expect("the second");
    assert_eq!(mono.name(), "LiberationMono-Bold");
    assert_eq!(width(&mono, "i"), width(&mono, "W"));
    assert_eq!(
        member(2).err(),
        Some(TextFontError::NoSuchFace { faces: 2 })
    );
    assert_eq!(
        TextFont::at(faces[0].clone(), 1, &FontInstance::default()).err(),
        Some(TextFontError::NoSuchFace { faces: 1 })
    );
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(300.0, 100.0);
    assert!(builder
        .set_text(
            &mut page,
            &TextStyle::new(&mono, 12.0),
            20.0,
            40.0,
            "a face of two"
        )
        .is_some());
    builder.push_page(page);
    let doc = authored("a collection's face", builder.finish());
    assert_eq!(line_of(&doc, 0), "a face of two");

    // A variable face at its default and at an instance: other widths. One
    // whose outlines are `CFF2`'s is embedded as an instance whichever it is
    // asked at. A named instance the face does not have is refused.
    for variable in ["variable-glyf.ttf", "variable-cff2.otf"] {
        let bytes = read(&format!("crates/tinker-pdf-font/tests/variable/{variable}"));
        let at = |instance: &FontInstance| TextFont::at(bytes.clone(), 0, instance);
        let plain = at(&FontInstance::default()).expect("the default instance");
        let heavy = at(&FontInstance::User(vec![FontCoordinate::new(
            *b"wght", 900.0,
        )]))
        .expect("an instance");
        let text = "HI";
        assert!(plain.covers(text), "{variable}");
        assert_ne!(width(&plain, text), width(&heavy, text), "{variable}");
        assert_eq!(
            at(&FontInstance::Named(999)).err(),
            Some(TextFontError::Instance)
        );
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(200.0, 100.0);
        for (font, y) in [(&plain, 60.0), (&heavy, 30.0)] {
            assert!(builder
                .set_text(&mut page, &TextStyle::new(font, 12.0), 20.0, y, text)
                .is_some());
        }
        builder.push_page(page);
        let doc = authored(variable, builder.finish());
        assert_eq!(
            doc.page(0).expect("a page").text().plain_text(),
            format!("{text}\n{text}\n")
        );
        assert_eq!(doc.fonts().len(), 2, "two instances are two fonts");
    }

    // Programs with no characters to look up are told from bytes that are no
    // font at all.
    assert_eq!(
        TextFont::new(b"%PDF-1.7".to_vec()).err(),
        Some(TextFontError::NotAFont)
    );
}

/// `faces` put in one collection: a `ttcf` header of an offset each, then
/// each face, its directory's table offsets moved by where it now begins
/// (OpenType 1.9.1, 'Font Collections').
fn collection_of(faces: &[Vec<u8>]) -> Vec<u8> {
    let header = 12 + 4 * faces.len();
    let mut out = b"ttcf".to_vec();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(faces.len() as u32).to_be_bytes());
    let mut body = Vec::new();
    for face in faces {
        let start = (header + body.len()) as u32;
        out.extend_from_slice(&start.to_be_bytes());
        let mut moved = face.clone();
        let tables = usize::from(u16::from_be_bytes([face[4], face[5]]));
        for table in 0..tables {
            let at = 12 + 16 * table + 8;
            let offset = u32::from_be_bytes(face[at..at + 4].try_into().expect("four bytes"));
            moved[at..at + 4].copy_from_slice(&(offset + start).to_be_bytes());
        }
        body.extend_from_slice(&moved);
        body.resize(body.len().next_multiple_of(4), 0);
    }
    out.extend_from_slice(&body);
    out
}
