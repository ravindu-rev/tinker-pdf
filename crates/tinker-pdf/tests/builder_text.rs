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

mod embed_support;
mod epub_support;
mod pdfa_support;
mod written_support;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use epub_support::typeface::{Face, Form, Joining, Kern, Ligature};
use tinker_pdf::shaping::{write_run, Run};
use tinker_pdf::typeset::{BaseDirection, SetText, TextFont, TextFontError, TextStyle};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, CharacterCollection, CjkFont, Document,
    DocumentBuilder, FontCoordinate, FontInstance, FontKind, RenderOptions, TextOptions,
};
use tinker_pdf_content::{interpret, FontSource, Matrix, TextDevice};
use tinker_pdf_cos::DeviceSpace;
use tinker_pdf_font::Sfnt;
use tinker_pdf_shape::Shaper;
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
    // The first's `.notdef` has no name, so what is drawn beside it is in a
    // composite font and the rest in a simple one, over one program.
    let fonts = doc.fonts();
    let mut names: Vec<&str> = fonts.iter().map(|font| font.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["First", "First", "Second"]);
    assert_eq!(programs_of(&doc), 2);
    assert!(first.covers("a\u{200D}b e") && !first.covers("e\u{301}"));
    assert!(second.covers("e\u{301}"));
}

/// **A word set in two fonts is joined across them**: each font draws the
/// form its letter has in the word, and not the one it has alone.
#[test]
fn a_word_set_in_two_fonts_is_joined_across_them() {
    let joining = Joining { script: *b"arab" };
    // Beh and meem, and the seen between them that the first has not.
    let first = Face::new("First", "\u{628}\u{645}").with_joining(joining);
    let second = Face::new("Second", "\u{633}").with_joining(joining);
    let fonts = [&first, &second].map(|face| TextFont::new(face.build()).expect("a face"));
    let style = TextStyle::new(&fonts[0], 10.0).or(&fonts[1]);
    let text = "\u{628}\u{633}\u{645}";
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(200.0, 60.0);
    let line = builder
        .set_text(&mut page, &style, 20.0, 20.0, text)
        .expect("the line is drawn");
    assert!(line.missing().is_empty(), "{:?}", line.missing());
    builder.push_page(page);
    let doc = authored("a word in two fonts", builder.finish());
    assert_eq!(line_of(&doc, 0), text);
    // Right to left, and in composite fonts, no form having a name, whose
    // codes are the glyphs.
    let expected = [
        first.form_glyph('\u{645}', Form::Final),
        second.form_glyph('\u{633}', Form::Medial),
        first.form_glyph('\u{628}', Form::Initial),
    ];
    let expected = expected.map(|glyph| glyph.expect("a glyph of the face"));
    assert_eq!(codes_of(&doc), expected);
}

/// The two-byte codes the first page's content shows, in the order it does.
fn codes_of(doc: &Document) -> Vec<u16> {
    struct Shown(RefCell<Vec<u16>>);
    impl FontSource for Shown {
        fn decode(&self, _: &[u8], codes: &[u8]) -> Vec<(u32, String, f64)> {
            let codes = codes.chunks_exact(2);
            let codes = codes.map(|code| u16::from_be_bytes([code[0], code[1]]));
            self.0.borrow_mut().extend(codes);
            Vec::new()
        }

        fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
            (500.0, 880.0, -1000.0)
        }
    }
    let cos = doc.cos();
    let pages = tinker_pdf_cos::pages::collect(cos);
    let content = tinker_pdf_cos::pages::content_bytes(cos, &pages[0]);
    let shown = Shown(RefCell::new(Vec::new()));
    interpret(&content, Matrix::IDENTITY, &mut TextDevice::new(), &shown);
    shown.0.into_inner()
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

/// How many font programs `doc` embeds.
fn programs_of(doc: &Document) -> usize {
    let mut programs: Vec<_> = doc
        .fonts()
        .iter()
        .map(|font| font.program.as_ref().expect("an embedded font").stream)
        .collect();
    programs.sort_unstable();
    programs.dedup();
    programs.len()
}

/// The kinds of the fonts `doc` has, in the order it lists them.
fn kinds_of(doc: &Document) -> Vec<FontKind> {
    doc.fonts().iter().map(|font| font.kind).collect()
}

/// The first page's pixels, two to the point.
fn pixels_of(doc: &Document) -> Vec<u8> {
    let options = RenderOptions {
        scale: 2.0,
        ..RenderOptions::default()
    };
    doc.page(0).expect("a page").render(&options).data
}

/// `lines`, each set in `font` on a page of one document.
fn set_lines(font: &TextFont, lines: &[&str]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(420.0, 100.0);
    for (line, text) in (0u32..).zip(lines) {
        let y = 84.0 - 20.0 * f64::from(line);
        let set = builder
            .set_text(&mut page, &TextStyle::new(font, 12.0), 20.0, y, text)
            .expect("the line is drawn");
        assert!(set.missing().is_empty(), "{text:?}: {:?}", set.missing());
    }
    builder.push_page(page);
    builder.finish()
}

/// What [`set_lines`] draws, in a composite font over the same program.
fn set_composite(program: &[u8], base_font: &[u8], lines: &[&str]) -> Vec<u8> {
    let program: Arc<[u8]> = program.into();
    let sfnt = Sfnt::parse(&program).expect("a face");
    let mut builder = DocumentBuilder::new();
    let font = builder.text_font(base_font, &program).expect("a font");
    let mut page = builder.begin_page(420.0, 100.0);
    for (line, text) in (0u32..).zip(lines) {
        let mut run = Vec::new();
        let y = 84.0 - 20.0 * f64::from(line);
        assert!(write_run(
            &mut builder,
            &mut run,
            &Run {
                font: &font,
                shaper: Shaper::new(&sfnt),
                size: 12.0,
                matrix: [1.0, 0.0, 0.0, 1.0, 20.0, y],
                text,
                direction: BaseDirection::Auto,
                colour: None,
            },
        ));
        assert!(builder.draw_on(&mut page, &run));
    }
    builder.push_page(page);
    builder.finish()
}

/// A paragraph in each of the small alphabets — the first article of the
/// Universal Declaration of Human Rights in Polish, Greek and Russian — and a
/// line of the letters other languages add to the alphabet.
const SMALL_ALPHABETS: [(&str, &[&str]); 3] = [
    (
        "Latin",
        &[
            "Wszyscy ludzie rodzą się wolni i równi pod względem swej godności",
            "i swych praw. Są oni obdarzeni rozumem i sumieniem i powinni",
            "postępować wobec innych w duchu braterstwa.",
            "„Příliš žluťoučký kůň”, Işık, œuvre, Ærø, Þjóð: 5 € & 3½ %",
        ],
    ),
    (
        "Greek",
        &[
            "Όλοι οι άνθρωποι γεννιούνται ελεύθεροι και ίσοι στην αξιοπρέπεια",
            "και τα δικαιώματα. Είναι προικισμένοι με λογική και συνείδηση, και",
            "οφείλουν να συμπεριφέρονται μεταξύ τους με πνεύμα αδελφοσύνης.",
            "ΆΈΉΊΌΎΏ ΪΫ ΐΰ, 12 «στίχοι»",
        ],
    ),
    (
        "Cyrillic",
        &[
            "Все люди рождаются свободными и равными в своем достоинстве и",
            "правах. Они наделены разумом и совестью и должны поступать в",
            "отношении друг друга в духе братства.",
            "Їжак, ґанок, Ђорђе, џеп, Ў і ў, ещё съешь № 7",
        ],
    ),
];

/// **Text in a small alphabet is set in a simple font**, one byte a glyph
/// (9.6), its codes past the standard Latin set's under the names the Adobe
/// Glyph List gives its letters: it reads as typed, draws pixel for pixel
/// what the composite font over the same program draws, and is a smaller
/// document. All of the alphabets together still fit one simple font.
#[test]
fn simple_fonts_for_small_alphabets() {
    for face in ["LiberationSans-Regular.ttf", "LiberationSerif-Italic.ttf"] {
        let program = liberation(face);
        let font = TextFont::new(program.clone()).expect("a face");
        let every: Vec<&str> = SMALL_ALPHABETS
            .iter()
            .filter_map(|(_, lines)| lines.first().copied())
            .collect();
        for (alphabet, lines) in SMALL_ALPHABETS.into_iter().chain([("each", &every[..])]) {
            let label = format!("{alphabet}, {face}");
            let bytes = set_lines(&font, lines);
            let composite = set_composite(&program, font.name().as_bytes(), lines);
            assert!(
                bytes.len() < composite.len(),
                "{label}: {} bytes and {} in a composite font",
                bytes.len(),
                composite.len()
            );
            let doc = authored(&label, bytes);
            assert_eq!(kinds_of(&doc), [FontKind::TrueType], "{label}");
            assert_eq!(line_of(&doc, 0), lines.join("\n"), "{label}");
            let twin = authored(&label, composite);
            assert_eq!(kinds_of(&twin), [FontKind::Type0], "{label}");
            assert_eq!(line_of(&twin, 0), lines.join("\n"), "{label}");
            assert!(pixels_of(&doc) == pixels_of(&twin), "{label}: other pixels");
        }
    }
}

/// **What a simple font does not hold is set in a composite one**: a line
/// with a character the glyph list has no name for, and one that would need
/// more codes than a byte has beside what is already set. The lines that fit
/// keep the simple font, and one program serves the two.
#[test]
fn a_line_a_simple_font_does_not_hold_is_set_in_a_composite_one() {
    let font = TextFont::new(liberation("LiberationSans-Regular.ttf")).expect("a face");
    let both = [FontKind::TrueType, FontKind::Type0];
    let lines = ["Ціна товару:", "250 ₴ за кг", "усього й нічого"];
    let doc = authored("a hryvnia sign", set_lines(&font, &lines));
    assert_eq!(kinds_of(&doc), both);
    assert_eq!(programs_of(&doc), 1);
    assert_eq!(line_of(&doc, 0), lines.join("\n"));

    // Every letter with a name, sixty to a page: more than the codes there
    // are.
    let letters: Vec<char> = ('A'..='\u{45F}')
        .filter(|c| c.is_alphabetic() && !('\u{370}'..='\u{373}').contains(c))
        .filter(|c| tinker_pdf_font::agl::names_of(*c).next().is_some())
        .filter(|c| font.covers(&c.to_string()))
        .collect();
    assert!(letters.len() > 350, "{}", letters.len());
    let pages: Vec<String> = letters.chunks(60).map(|c| c.iter().collect()).collect();
    let mut builder = DocumentBuilder::new();
    for text in &pages {
        let mut page = builder.begin_page(900.0, 60.0);
        assert!(builder
            .set_text(&mut page, &TextStyle::new(&font, 12.0), 20.0, 20.0, text)
            .is_some());
        builder.push_page(page);
    }
    let doc = authored("more letters than codes", builder.finish());
    assert_eq!(kinds_of(&doc), both);
    assert_eq!(programs_of(&doc), 1);
    for (page, text) in (0u32..).zip(&pages) {
        assert_eq!(&line_of(&doc, page), text);
    }
}

/// **A face with `CFF ` outlines is a Type 1 font whose codes go by the names
/// its charset gives its glyphs** (9.6.5.2), a name of its own among them.
#[test]
fn a_cff_face_is_set_by_its_own_glyph_names() {
    let face = embed_support::Face::covering("FixtureNames", "ab c", 500).named('b', "beta.end");
    let program = face.opentype_cff();
    let font = TextFont::new(program.clone()).expect("a face");
    let lines = ["ab c", "cab"];
    let doc = authored("a CFF's names", set_lines(&font, &lines));
    assert_eq!(kinds_of(&doc), [FontKind::Type1]);
    assert_eq!(line_of(&doc, 0), lines.join("\n"));
    let twin = authored(
        "its twin",
        set_composite(&program, font.name().as_bytes(), &lines),
    );
    assert_eq!(kinds_of(&twin), [FontKind::Type0]);
    assert!(pixels_of(&doc) == pixels_of(&twin), "other pixels");
    // A glyph of a CID-keyed face has a number and no name.
    let cids: Vec<u16> = (1u16..).take(face.glyphs.len()).collect();
    let font = TextFont::new(face.opentype_cid_cff("Adobe", "Identity", 0, &cids)).expect("a face");
    let doc = authored("a CID-keyed face", set_lines(&font, &lines));
    assert_eq!(kinds_of(&doc), [FontKind::Type0]);
    assert_eq!(line_of(&doc, 0), lines.join("\n"));
}

/// **An archival document's text is set in the font its part allows**: ISO
/// 19005-1 gives a TrueType font no names of its own (6.3.7), so Greek under
/// it is in a composite font, and in a simple one under the parts after it.
#[test]
fn archival_text_is_set_in_the_font_its_part_allows() {
    let font = TextFont::new(liberation("LiberationSans-Regular.ttf")).expect("a face");
    for (part, greek) in [
        (ArchivalPart::One, FontKind::Type0),
        (ArchivalPart::Two, FontKind::TrueType),
    ] {
        for (text, kind) in [("Façade, 5 €", FontKind::TrueType), ("Πρόσοψη", greek)] {
            let mut builder = DocumentBuilder::archival(ArchivalProfile {
                part,
                level: Some(ArchivalLevel::B),
                destination_profile: pdfa_support::srgb_like(),
                destination_space: DeviceSpace::Rgb,
                output_condition: "Custom".to_owned(),
                language: None,
            });
            let mut page = builder.begin_page(200.0, 60.0);
            assert!(builder
                .set_text(&mut page, &TextStyle::new(&font, 12.0), 20.0, 20.0, text)
                .is_some());
            builder.push_page(page);
            let bytes = builder.finish_archival().expect("nothing is refused");
            let doc = authored("archival text", bytes);
            assert_eq!(kinds_of(&doc), [kind], "{part:?}, {text}");
            assert_eq!(line_of(&doc, 0), text);
        }
    }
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

/// The CJK font `name`, of the collection `ordering` at `supplement`.
fn named(name: &str, ordering: &str, supplement: u32) -> TextFont {
    let collection = CharacterCollection {
        registry: "Adobe".to_owned(),
        ordering: ordering.to_owned(),
        supplement: Some(supplement),
    };
    TextFont::cjk(CjkFont::new(name, &collection).expect("a collection"))
}

/// Text in each of the languages the predefined CMaps are for, with the font
/// it is set in: the first article of the Universal Declaration of Human
/// Rights, in Japanese, Chinese and Korean.
const CJK: [(&str, &str, u32, &[&str]); 4] = [
    (
        "Mincho",
        "Japan1",
        2,
        &[
            "すべての人間は、生まれながらにして自由であり、かつ、",
            "尊厳と権利とについて平等である。",
            "（第1条）「人権」＝ﾋｭｰﾏﾝ ﾗｲﾂ, Human Rights 1948",
        ],
    ),
    (
        "Song",
        "GB1",
        4,
        &[
            "人人生而自由，在尊严和权利上一律平等。",
            "他们赋有理性和良心，并应以兄弟关系的精神相对待。",
            "《世界人权宣言》第1条, 1948年12月10日",
        ],
    ),
    (
        "Ming",
        "CNS1",
        3,
        &[
            "人人生而自由，在尊嚴和權利上一律平等。",
            "他們賦有理性和良心，並應以兄弟關係的精神相對待。",
            "《世界人權宣言》第1條, 1948年12月10日",
        ],
    ),
    (
        "Batang",
        "Korea1",
        1,
        &[
            "모든 인간은 태어날 때부터 자유로우며",
            "그 존엄과 권리에 있어 동등하다.",
            "세계 인권 선언 제1조, 1948년 (人權)",
        ],
    ),
];

/// The one font `doc` has: its dictionary, for the keys a reader finds its
/// text by.
fn only_font(doc: &Document) -> tinker_pdf_cos::object::Dict {
    let fonts = doc.fonts();
    let [font] = &fonts[..] else {
        panic!("one font: {fonts:?}");
    };
    let font = doc
        .cos()
        .get(font.reference.expect("an object"))
        .expect("the font");
    font.as_dict().cloned().expect("a dictionary")
}

/// **CJK text in a font the document names and does not embed** (9.7.5.2):
/// Japanese, Chinese and Korean are set through the predefined CMap of UTF-16
/// codes over the font's character collection, and read as typed though the
/// document says nothing of what its codes read as: a reader finds each
/// code's CID in the CMap, and the CID's character in the collection.
#[test]
fn cjk_with_a_predefined_cmap() {
    for (name, ordering, supplement, lines) in CJK {
        let font = named(name, ordering, supplement);
        let doc = authored(name, set_lines(&font, lines));
        assert_eq!(line_of(&doc, 0), lines.join("\n"), "{name}");
        assert_eq!(kinds_of(&doc), [FontKind::Type0], "{name}");
        assert!(doc.fonts()[0].program.is_none(), "{name}: nothing embedded");
        let cos = doc.cos();
        let dict = only_font(&doc);
        let cmap = cos.resolve_key(&dict, cos.intern(b"Encoding"));
        let cmap = cmap.as_name().and_then(|cmap| cos.name_bytes(cmap));
        assert!(
            cmap.as_deref()
                .is_some_and(|cmap| cmap.ends_with(b"-UTF16-H")),
            "{name}: {cmap:?}"
        );
        let stated = cos.resolve_key(&dict, cos.intern(b"ToUnicode"));
        assert!(stated.is_null(), "{name}: no more is said than has to be");
        let text = doc.page(0).expect("a page").text();
        for line in lines {
            assert_eq!(text.search(line).len(), 1, "{line} is found");
        }
    }
}

/// **What the collection reads otherwise the font says itself**: a character
/// that shares its glyph with another, one the font has no glyph for, and an
/// ideograph past U+FFFF, whose code is a surrogate pair. A bracket in a
/// right-to-left paragraph is drawn as the other of its pair, and a letter
/// and its mark as the letter they make, and each reads as typed.
#[test]
fn cjk_text_reads_as_typed_whatever_glyph_draws_it() {
    let font = named("Mincho", "Japan1", 4);
    for (line, missing) in [
        ("一\u{A0}二", vec![]),
        ("⼀と一は別の字", vec![]),
        ("𠮟る", vec![]),
        ("5 ₽ です", vec!['₽']),
        ("か\u{3099}き\u{3099}", vec![]),
        ("葛\u{E0100}城", vec![]),
    ] {
        let style = TextStyle::new(&font, 12.0);
        let mut builder = DocumentBuilder::new();
        let mut page = builder.begin_page(300.0, 60.0);
        let set = builder
            .set_text(&mut page, &style, 20.0, 20.0, line)
            .expect("the line is drawn");
        assert_eq!(set.missing(), missing, "{line:?}");
        builder.push_page(page);
        let doc = authored(line, builder.finish());
        assert_eq!(line_of(&doc, 0), line);
    }

    let hebrew = Arc::new(liberation("LiberationSans-Regular.ttf"));
    let hebrew = TextFont::new(hebrew.to_vec()).expect("a face");
    let style = TextStyle::new(&font, 12.0)
        .or(&hebrew)
        .with_direction(BaseDirection::RightToLeft);
    let line = "שלום (日本) שלום";
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(300.0, 60.0);
    let set = builder
        .set_text(&mut page, &style, 20.0, 20.0, line)
        .expect("the line is drawn");
    assert!(set.missing().is_empty(), "{:?}", set.missing());
    builder.push_page(page);
    let doc = authored("brackets in Hebrew", builder.finish());
    assert_eq!(line_of(&doc, 0), line);
}

/// **A line in a named font is as wide as its collection says**: an em an
/// ideograph, half of one a half-width letter, and a Latin letter what the
/// standard faces are drawn with; and beside a face the document embeds, each
/// character is set in the first font that has it.
#[test]
fn a_named_font_measures_and_is_mixed_with_an_embedded_one() {
    let font = named("Gothic", "Japan1", 4);
    let style = TextStyle::new(&font, 10.0);
    let width = |style: &TextStyle, text: &str| (style.line(text).width() * 100.0).round() / 100.0;
    assert_eq!(width(&style, "日本語"), 30.0);
    assert_eq!(width(&style, "ｶﾅ"), 10.0);
    assert_eq!(width(&style, "AV"), 13.34);
    let line = style.line("日本語");
    assert!((line.ascent() - 8.8).abs() < 1e-9 && (line.descent() - 1.2).abs() < 1e-9);

    let latin = TextFont::new(liberation("LiberationSans-Regular.ttf")).expect("a face");
    let style = TextStyle::new(&latin, 10.0).or(&font);
    let text = "Page 5: 日本語 and more";
    let mut builder = DocumentBuilder::new();
    let mut page = builder.begin_page(300.0, 60.0);
    builder
        .set_text(&mut page, &style, 20.0, 20.0, text)
        .expect("the line is drawn");
    builder.push_page(page);
    let doc = authored("two fonts", builder.finish());
    assert_eq!(line_of(&doc, 0), text);
    let mut kinds = kinds_of(&doc);
    kinds.sort_unstable_by_key(|kind| format!("{kind:?}"));
    assert_eq!(kinds, [FontKind::TrueType, FontKind::Type0]);
}

/// An archival document embeds every font, so a line in a named one is not
/// drawn, and the refusal says why.
#[test]
fn an_archival_document_sets_nothing_in_a_named_font() {
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_owned(),
        language: None,
    });
    let mut page = builder.begin_page(200.0, 60.0);
    let style = TextStyle::new(&named("Mincho", "Japan1", 4), 12.0);
    assert!(builder
        .set_text(&mut page, &style, 20.0, 20.0, "日本")
        .is_none());
    assert_eq!(builder.refusals().len(), 1, "{:?}", builder.refusals());
}
