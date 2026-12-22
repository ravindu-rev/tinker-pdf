//! Text read from the outlines of glyphs, for fonts that say nothing of it
//! (FT-35, `docs/design/glyph-matching.md`), as a caller reads it: through
//! `TextOptions::match_outlines`, and through `Document::outline_matches` and
//! `write_matched_to_unicode`, which have the fonts of the saved file say it.
//!
//! The faces the glyphs are looked up among differ by build: the committed
//! Liberation Sans is a caller's face in the default build and one of those
//! the build carries with `bundled-fonts` ([`knowing_sans`]), and every test
//! holds in both.

mod outline_support;
mod postscript_support;
mod type42_support;
mod written_support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

use outline_support::{
    cmap, document, document_with, glyph, page, rebuilt, redrawn, sans, saw, stem, stripped,
    unsaid, Codes, Font, Reaching, Under, SANS, TEXT,
};
use tinker_pdf::{
    write_matched_to_unicode, CorrectionOutcome, Document, Encryption, FontMetrics, MatchedFont,
    ModelOptions, ObjRef, OutlineMatches, Parallelism, RenderOptions, TextOptions, TextPage,
    TextWarning, Unmapped, WriteMode, WriteOptions,
};
use tinker_pdf_font::Sfnt;

/// Reading glyphs by their outlines, and nothing else changed.
fn matching() -> TextOptions {
    TextOptions {
        match_outlines: true,
        ..TextOptions::default()
    }
}

fn open(bytes: Vec<u8>) -> Document {
    Document::open(bytes).expect("it opens")
}

fn measured(program: &[u8]) -> FontMetrics {
    FontMetrics::from_bytes(program.to_vec()).expect("it is measured")
}

/// `document` with the committed face among those its glyphs are looked up
/// in: the build's own, where it carries it, and a caller's where it does not.
fn knowing_sans(document: Document) -> Document {
    // Measured once, so that it is read for its glyphs once.
    static FACE: OnceLock<FontMetrics> = OnceLock::new();
    if cfg!(feature = "bundled-fonts") {
        document
    } else {
        document.with_known_faces(vec![FACE.get_or_init(|| measured(SANS)).clone()])
    }
}

/// The first page of `document`, read as `options` ask.
fn read(document: &Document, options: &TextOptions) -> TextPage {
    document.page(0).expect("a page").text_with(options)
}

fn unmapped(code: u16) -> TextWarning {
    TextWarning::UnmappedCode {
        code: u32::from(code),
    }
}

fn matched(code: u16, text: &str) -> TextWarning {
    TextWarning::MatchedByOutline {
        code: u32::from(code),
        text: text.to_owned(),
    }
}

/// Each of `codes` once, in the order they come, with the character of `text`
/// it shows.
fn each(codes: &[u16], text: &str) -> Vec<(u16, String)> {
    let mut out: Vec<(u16, String)> = Vec::new();
    for (code, c) in codes.iter().zip(text.chars()) {
        if out.iter().all(|(each, _)| each != code) {
            out.push((*code, c.to_string()));
        }
    }
    out
}

/// What a page of glyphs that are each matched says of `codes`, which show
/// `text`.
fn each_matched(codes: &[u16], text: &str) -> Vec<TextWarning> {
    each(codes, text)
        .iter()
        .map(|(code, text)| matched(*code, text))
        .collect()
}

/// What the font of a page is matched as where `codes` show `text` and each
/// glyph is matched.
fn font_matched(codes: &[u16], text: &str) -> MatchedFont {
    let pairs = each(codes, text).into_iter();
    MatchedFont {
        texts: pairs.map(|(code, text)| (u32::from(code), text)).collect(),
        unread: BTreeSet::new(),
    }
}

/// The outcome of a font each of whose matched texts was written.
fn stated(font: &MatchedFont) -> CorrectionOutcome {
    CorrectionOutcome::Stated {
        added: font.texts.keys().copied().collect(),
        left_out: BTreeSet::new(),
    }
}

/// `document`, whose bytes are `input`, with `matches` written into it and
/// saved in `mode`: what became of each font, and the file as another reader
/// finds it, held to the strict validator and handed no face.
#[track_caller]
fn corrected(
    document: &Document,
    input: &[u8],
    matches: &OutlineMatches,
    mode: WriteMode,
) -> (BTreeMap<ObjRef, CorrectionOutcome>, Document) {
    let mut editor = document.editor();
    let outcomes = write_matched_to_unicode(&mut editor, matches);
    let saved = editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    });
    let label = format!("fonts corrected by their outlines, {mode:?}");
    let saved = written_support::rewritten(&label, input, saved.as_slice());
    (outcomes, saved)
}

/// The pixels of `document`'s first page, some of which are inked.
#[track_caller]
fn drawn(document: &Document) -> Vec<u8> {
    let page = document.page(0).expect("a page");
    let pixels = page.render(&RenderOptions::default()).data;
    assert!(pixels.iter().any(|value| *value < 0x80), "it draws");
    pixels
}

/// **A face with its `cmap` stripped reads its text** (FT-35.4): the committed
/// face cut to a line's glyphs, with neither its `cmap` nor its glyph names,
/// and embedded with no `/ToUnicode` — by a composite font whose codes no
/// encoding reaches, and by a simple one whose `/Differences` name each glyph
/// a name that says nothing — gives no text by default and reports each code
/// as unmapped, and gives the line back, spaces and all, with
/// `match_outlines` on, saying of each code once what it was read as. A text
/// model reads the same.
#[test]
fn a_face_with_its_cmap_stripped_reads_its_text() {
    let mapped = format!("{TEXT} \u{2013} \u{201C}\u{416}\u{3A9}\u{201D}");
    for (reaching, text) in [(Reaching::Mapped, mapped.as_str()), (Reaching::Named, TEXT)] {
        let (font, codes) = sans(text, reaching);
        let program = Sfnt::parse(&font.program).expect("the subset parses");
        assert!(program.char_map().is_empty(), "it maps no character");
        let fonts = [font];
        let bytes = document(&fonts, &[page(&fonts, &[(0, &codes)])]);
        written_support::authored("a face with its cmap stripped", bytes.as_slice());
        let document = knowing_sans(open(bytes));

        let unread = read(&document, &TextOptions::default());
        assert_eq!(unread.plain_text(), "", "{reaching:?}");
        let each: Vec<TextWarning> = each(&codes, text)
            .iter()
            .map(|(code, _)| unmapped(*code))
            .collect();
        assert_eq!(unread.warnings, each, "{reaching:?}");

        let matched = read(&document, &matching());
        assert_eq!(matched.plain_text(), format!("{text}\n"), "{reaching:?}");
        assert_eq!(matched.warnings, each_matched(&codes, text), "{reaching:?}");

        let page = document.page(0).expect("a page");
        let model = page.text_model(&ModelOptions {
            text: matching(),
            ..ModelOptions::default()
        });
        assert_eq!(model.text.plain_text(), matched.plain_text());
        assert_eq!(model.text.warnings, matched.warnings);
        let after = page.text();
        assert_eq!(
            format!("{after:?}"),
            format!("{unread:?}"),
            "the default is as it was"
        );
    }
}

/// **A reading of last resort gives way to the outline** (FT-35.4): the same
/// subset under a composite font whose codes are the glyphs' own numbers, and
/// under a symbolic font with no `/Encoding`, is read by default as the
/// characters the standard encoding gives those numbers, which nothing in the
/// document says; read by their outlines the glyphs are what they draw. A
/// glyph no known face draws keeps the reading it had, and is not reported.
#[test]
fn a_reading_of_last_resort_gives_way_to_the_outline() {
    for reaching in [Reaching::Glyphs, Reaching::Symbolic] {
        let (font, codes) = sans("Sphinx", reaching);
        let fonts = [font];
        let bytes = document(&fonts, &[page(&fonts, &[(0, &codes)])]);
        let document = knowing_sans(open(bytes));
        let guessed = read(&document, &TextOptions::default());
        assert_eq!(guessed.plain_text(), "6SKLQ[\n", "{reaching:?}");
        assert_eq!(guessed.warnings, []);
        let matched = read(&document, &matching());
        assert_eq!(matched.plain_text(), "Sphinx\n", "{reaching:?}");
        assert_eq!(matched.warnings, each_matched(&codes, "Sphinx"));
    }

    // Two glyphs a known face draws, and one none does, numbered as `S`.
    let program = redrawn(&[(glyph('S'), saw()), (glyph('a'), stem(1466.0))]);
    let codes = [glyph('S'), glyph('a')];
    let fonts = [Font::new(Codes::Glyphs, Under::FontFile2, program)];
    let known = [
        Font::new(
            Codes::Glyphs,
            Under::FontFile2,
            redrawn(&[(9, stem(1466.0))]),
        )
        .reading([(9, "l".to_owned())]),
        fonts[0].clone(),
    ];
    let bytes = document(&known, &[page(&known, &[(1, &codes)])]);
    let page = read(&knowing_sans(open(bytes)), &matching());
    assert_eq!(page.plain_text(), "6l\n");
    assert_eq!(page.warnings, [matched(codes[1], "l")]);
}

/// **A second subset of one face reads the first's text** (FT-35.4), in the
/// default build, which carries no face and is handed none: a document that
/// embeds the face twice, once with a `/ToUnicode` and once without, knows
/// the second's glyphs by the first's, and by the text the first says, a
/// ligature's two letters among them; a glyph the first does not have is
/// known only where the build carries the face.
#[test]
fn a_second_subset_reads_the_firsts_text() {
    let (first, says) = sans("Office files: a fjord \u{FB01}n", Reaching::Glyphs);
    let pairs: Vec<(u16, String)> = each(&says, "Office files: a fjord \u{FB01}n")
        .into_iter()
        .map(|(code, text)| (code, text.replace('\u{FB01}', "fi")))
        .collect();
    let first = first.reading(pairs);
    let line = "Od\u{FB01}le reads: \u{FB01}on";
    let (second, codes) = sans(line, Reaching::Mapped);
    let (third, zed) = sans("Zoo", Reaching::Mapped);
    let fonts = [first, second, third];
    let lines: [(usize, &[u16]); 2] = [(1, &codes), (2, &zed)];
    let bytes = document(&fonts, &[page(&fonts, &lines)]);
    written_support::authored("two subsets of one face", bytes.as_slice());
    let page = read(&open(bytes), &matching());

    let carried = cfg!(feature = "bundled-fonts");
    assert_eq!(
        page.plain_text(),
        format!(
            "{}\n{}\n",
            line.replace('\u{FB01}', "fi"),
            if carried { "Zoo" } else { "oo" }
        )
    );
    let mut said: Vec<TextWarning> = each(&codes, line)
        .into_iter()
        .map(|(code, text)| matched(code, &text.replace('\u{FB01}', "fi")))
        .collect();
    let z = if carried {
        matched(zed[0], "Z")
    } else {
        unmapped(zed[0])
    };
    said.push(z);
    said.push(matched(zed[1], "o"));
    assert_eq!(page.warnings, said);
}

/// **A face matching nothing still warns** (FT-35.4): a glyph no known face
/// draws is unmapped as it is by default, and stands for what the options
/// have an unmapped code stand for; and so is a glyph that draws nothing and
/// does not move the pen, where one that does is a space.
#[test]
fn a_face_matching_nothing_still_warns_unmapped() {
    let program = redrawn(&[
        (glyph('S'), saw()),
        (glyph(' '), tinker_pdf_font::Outline::default()),
    ]);
    let codes = Codes::Mapped(vec![glyph('S'), glyph(' '), glyph(' ')]);
    let mut font = Font::new(codes, Under::FontFile2, program);
    font.unmoving = vec![0x102];
    let fonts = [font];
    let shown: &[u16] = &[0x100, 0x101, 0x102, 0x100];
    let bytes = document(&fonts, &[page(&fonts, &[(0, shown)])]);
    let document = knowing_sans(open(bytes));

    let unread = read(&document, &TextOptions::default());
    assert_eq!(unread.plain_text(), "");
    let each = [0x100, 0x101, 0x102].map(unmapped);
    assert_eq!(unread.warnings, each);

    let read = |unmapped| {
        read(
            &document,
            &TextOptions {
                unmapped,
                ..matching()
            },
        )
    };
    let warnings = [unmapped(0x100), matched(0x101, " "), unmapped(0x102)];
    let dropped = read(Unmapped::Drop);
    assert_eq!(dropped.plain_text().trim(), "");
    assert_eq!(dropped.warnings, warnings);
    let kept = read(Unmapped::Code);
    assert_eq!(kept.plain_text(), "\u{F0100} \u{F0102}\u{F0100}\n");
    assert_eq!(kept.warnings, warnings);
}

/// **A glyph that is nearly two is neither** (FT-35.4, ruling 10): by a font
/// that says one stem is an `l` and one a hundredth of an em less tall an
/// `I`, a third stem within the tolerance of the first alone is an `l`, and
/// one within it of both is read as neither, unmapped and said to be
/// ambiguous.
#[test]
fn a_glyph_two_known_ones_draw_is_read_as_neither() {
    let known = Font::new(
        Codes::Glyphs,
        Under::FontFile2,
        redrawn(&[(9, stem(1484.0)), (10, stem(1472.0))]),
    )
    .reading([(9, "l".to_owned()), (10, "I".to_owned())]);
    let asked = Font::new(
        Codes::Mapped(vec![9, 10]),
        Under::FontFile2,
        redrawn(&[(9, stem(1488.0)), (10, stem(1478.0))]),
    );
    let fonts = [known, asked];
    let bytes = document(&fonts, &[page(&fonts, &[(1, &[0x100, 0x101])])]);
    let page = read(&knowing_sans(open(bytes)), &matching());
    assert_eq!(page.plain_text(), "l\n");
    assert_eq!(
        page.warnings,
        [
            matched(0x100, "l"),
            TextWarning::OutlineAmbiguous { code: 0x101 },
            unmapped(0x101),
        ]
    );
}

/// **A search that met a bound says so** (FT-35.4, ruling 2): of a document
/// of more fonts than are listed, whose own glyphs are then not all known, a
/// glyph that is found is read all the same, and one that is not may be a
/// glyph of a font left out, so the search is said to have been cut short.
#[test]
fn a_search_that_met_a_bound_says_so() {
    let known = Font::new(
        Codes::Glyphs,
        Under::FontFile2,
        redrawn(&[(9, stem(1484.0))]),
    )
    .reading([(9, "l".to_owned())]);
    let asked = Font::new(
        Codes::Mapped(vec![9, 10]),
        Under::FontFile2,
        redrawn(&[(9, stem(1484.0)), (10, saw())]),
    );
    let fonts = [known, asked];
    let pages = [page(&fonts, &[(1, &[0x100, 0x101])])];
    for (more, capped) in [(4000, false), (4096, true)] {
        let document = knowing_sans(open(document_with(&fonts, &pages, more)));
        let page = read(&document, &matching());
        assert_eq!(page.plain_text(), "l\n");
        let mut said = vec![matched(0x100, "l")];
        said.extend(capped.then_some(TextWarning::OutlineSearchCapped { code: 0x101 }));
        said.push(unmapped(0x101));
        assert_eq!(page.warnings, said, "{more} fonts more");
        let matches = document.outline_matches();
        assert_eq!(matches.whole, !capped, "{more} fonts more");
        let found: Vec<&MatchedFont> = matches.fonts.values().collect();
        let expected = MatchedFont {
            texts: BTreeMap::from([(0x100, "l".to_owned())]),
            unread: BTreeSet::from([0x101]),
        };
        assert_eq!(found, [&expected], "{more} fonts more");
    }
}

/// **What `.notdef` draws says nothing of a code** (FT-35.4): a code whose
/// font has no glyph for it draws the program's `.notdef`, and is not read as
/// the character another font of the document draws alike.
#[test]
fn a_notdef_glyph_is_read_as_nothing() {
    let known = Font::new(
        Codes::Glyphs,
        Under::FontFile2,
        redrawn(&[(9, stem(1484.0))]),
    )
    .reading([(9, "l".to_owned())]);
    let asked = Font::new(
        Codes::Mapped(vec![9]),
        Under::FontFile2,
        redrawn(&[(0, stem(1484.0)), (9, stem(1484.0))]),
    );
    let fonts = [known, asked];
    let bytes = document(&fonts, &[page(&fonts, &[(1, &[0x100, 0x101])])]);
    let page = read(&knowing_sans(open(bytes)), &matching());
    assert_eq!(page.plain_text(), "l\n");
    assert_eq!(page.warnings, [matched(0x100, "l"), unmapped(0x101)]);
}

/// **The first known face that draws a glyph says what it is** (FT-35.4): the
/// document's own fonts before a caller's, a caller's in the order handed in
/// and before the build's, and the faces handed in last in place of any
/// before, for the document they are handed to and no other.
#[test]
fn the_first_known_face_that_draws_a_glyph_says_what_it_is() {
    // The committed face with its letters' characters exchanged.
    let renamed = |pairs: &[(char, char)]| {
        let map: Vec<(char, u16)> = pairs.iter().map(|&(c, drawn)| (c, glyph(drawn))).collect();
        measured(&rebuilt(
            SANS,
            &[b"cmap", b"post"],
            &[(b"cmap", cmap(&map))],
        ))
    };
    let (own, says) = sans("a", Reaching::Glyphs);
    let own = own.reading([(says[0], "1".to_owned())]);
    let (asked, codes) = sans("abcd", Reaching::Mapped);
    let fonts = [own, asked];
    let bytes = document(&fonts, &[page(&fonts, &[(1, &codes)])]);

    let document = open(bytes);
    let first = renamed(&[('2', 'a'), ('3', 'b')]);
    let second = renamed(&[('4', 'a'), ('5', 'b'), ('6', 'c')]);
    let text = |document: &Document| read(document, &matching()).plain_text();
    let carried = |by: &str, all: &str| {
        let text = if cfg!(feature = "bundled-fonts") {
            all
        } else {
            by
        };
        format!("{text}\n")
    };
    let known = document
        .clone()
        .with_known_faces(vec![first, second.clone()]);
    assert_eq!(text(&known), carried("136", "136d"));
    let replaced = known.clone().with_known_faces(vec![second]);
    assert_eq!(text(&replaced), carried("156", "156d"));
    assert_eq!(
        text(&known),
        carried("136", "136d"),
        "the first is as it was"
    );
    assert_eq!(text(&document), carried("1", "1bcd"));
    let none = known.with_known_faces(Vec::new());
    assert_eq!(text(&none), carried("1", "1bcd"));
}

/// **Each program a font embeds is read by its outlines** (FT-35.4), as a
/// render draws them: an sfnt's `CFF ` and its `CFF2` table, a CFF program by
/// name and by CID, a Type 1 program and a Type 42 one, each embedded with
/// nothing that says what its glyphs are and known by a face handed in.
#[test]
fn each_program_a_font_embeds_is_read_by_its_outlines() {
    let otto: &[u8] =
        include_bytes!("../../tinker-pdf-shape/data/text-rendering-tests/fonts/TestCMAP14.otf");
    let cff2: &[u8] = include_bytes!("../../tinker-pdf-font/tests/variable/variable-cff2.otf");
    let unnamed = |face: &[u8]| rebuilt(face, &[b"cmap", b"post"], &[]);
    let glyphs = |face: &[u8], text: &str| -> Vec<u16> {
        let sfnt = Sfnt::parse(face).expect("the face parses");
        let glyph = |c| sfnt.glyph_for_char(c).expect("it draws the character");
        text.chars().map(glyph).collect()
    };
    let bare = postscript_support::cff(false);
    let (type1, _) = postscript_support::type1_program();
    let type42 = type42_support::program_named(
        &outline_support::stripped("Wrapped"),
        SANS,
        type42_support::Strings::Hex,
        type42_support::BuiltIn::Standard,
    );
    let open_type = Under::FontFile3("OpenType");
    let bare_cff = Under::FontFile3("CIDFontType0C");
    let composite = |under, program| Font::new(Codes::Glyphs, under, program);
    // The name-keyed CFF and the Type 1 program are read through their
    // built-in encodings, by a symbolic font with no `/Encoding`.
    let simple = |under, program| Font::new(Codes::Simple("Type1", None), under, program);
    let by_name: Vec<u16> = "HImi-".bytes().map(u16::from).collect();
    // What the program is, the font that embeds it, the codes shown and the
    // text they are, and the face that knows its glyphs.
    type Case<'a> = (&'a str, Font, Vec<u16>, &'a str, &'a [u8]);
    let cases: Vec<Case<'_>> = vec![
        (
            "OTTO",
            composite(open_type, unnamed(otto)),
            glyphs(otto, "\u{2269}\u{82A6}"),
            "\u{2269}\u{82A6}",
            otto,
        ),
        (
            "CFF2",
            composite(open_type, unnamed(cff2)),
            glyphs(cff2, "HIO:."),
            "HIO:.",
            cff2,
        ),
        (
            "a CFF by its glyphs' numbers",
            composite(bare_cff, bare.clone()),
            vec![1, 2, 4, 3, 5],
            "HImi-",
            &bare,
        ),
        (
            "a CFF by CID",
            composite(bare_cff, postscript_support::cff(true)),
            vec![1, 2, 4, 3, 5],
            "HImi-",
            &bare,
        ),
        (
            "a CFF by name",
            simple(Under::FontFile3("Type1C"), bare.clone()),
            by_name.clone(),
            "HImi-",
            &bare,
        ),
        (
            "Type 1",
            simple(Under::FontFile, type1.clone()),
            by_name,
            "HImi-",
            &type1,
        ),
        (
            "Type 42",
            composite(Under::FontFile2, type42),
            glyphs(SANS, "Wrapped"),
            "Wrapped",
            SANS,
        ),
    ];
    for (label, font, codes, text, known) in cases {
        let fonts = [font];
        let bytes = document(&fonts, &[page(&fonts, &[(0, &codes)])]);
        let document = open(bytes).with_known_faces(vec![measured(known)]);
        let page = read(&document, &matching());
        assert_eq!(page.plain_text(), format!("{text}\n"), "{label}");
        assert_eq!(page.warnings, each_matched(&codes, text), "{label}");
    }
}

/// **A font written into a page's resources is read as one that is an object**
/// (FT-35.4), though no other font is known by it: only the fonts the
/// document can name are.
#[test]
fn a_font_written_into_the_resources_is_read_by_its_outlines() {
    let (mut said, _) = sans("Zebra", Reaching::Glyphs);
    said = said.reading([(glyph('Z'), "Z".to_owned())]);
    said.direct = true;
    let (mut asked, codes) = sans("Zebras", Reaching::Mapped);
    asked.direct = true;
    let (known, says) = sans("bears", Reaching::Glyphs);
    let known = known.reading(each(&says, "bears"));
    let fonts = [said, asked, known];
    let bytes = document(&fonts, &[page(&fonts, &[(1, &codes)])]);
    let page = read(&open(bytes), &matching());
    let carried = cfg!(feature = "bundled-fonts");
    let (text, z) = if carried {
        ("Zebras\n", matched(codes[0], "Z"))
    } else {
        ("ebras\n", unmapped(codes[0]))
    };
    assert_eq!(page.plain_text(), text);
    let mut said = each_matched(&codes, "Zebras");
    said[0] = z;
    assert_eq!(page.warnings, said);
}

/// **A page reads alike whatever was read before it** (FT-35.4): the pages of
/// a document, each in other glyphs of the same fonts, read in order, by four
/// workers, backwards and one by one from documents opened for each.
#[test]
fn pages_read_alike_in_any_order() {
    const LINES: [&str; 6] = [
        "The first page says this",
        "and the next one this;",
        "a third, 1234567890,",
        "another \u{2013} WITH CAPITALS",
        "is before the last",
        "(which ends here).",
    ];
    let all = LINES.concat();
    let (first, _) = sans(&all, Reaching::Mapped);
    let (second, _) = sans(&all, Reaching::Glyphs);
    let fonts = [first, second];
    let place = |c: char| match &fonts[0].codes {
        Codes::Mapped(glyphs) => {
            let at = glyphs.iter().position(|each| *each == glyph(c));
            0x100 + at.expect("the font has it") as u16
        }
        _ => unreachable!("the font is mapped"),
    };
    let pages = LINES.map(|line| {
        let mapped: Vec<u16> = line.chars().map(place).collect();
        let glyphs: Vec<u16> = line.chars().map(glyph).collect();
        page(&fonts, &[(0, &mapped), (1, &glyphs)])
    });
    let bytes = document(&fonts, &pages);
    let opened = || knowing_sans(open(bytes.clone()));
    let shown = |page: &TextPage| format!("{page:?}");

    let walked = |document: &Document, parallelism| {
        let options = TextOptions {
            parallelism,
            ..matching()
        };
        let read = Mutex::new(vec![String::new(); LINES.len()]);
        document.text_pages(0..LINES.len() as u32, &options, |index, text| {
            read.lock().expect("no reader panics")[index as usize] = shown(&text.expect("a page"));
        });
        read.into_inner().expect("no reader panics")
    };
    let serial = walked(&opened(), Parallelism::Serial);
    assert_eq!(walked(&opened(), Parallelism::Threads(4)), serial);

    let document = opened();
    let backwards = document.clone();
    for (index, (line, expected)) in LINES.iter().zip(&serial).enumerate().rev() {
        let page = backwards.page(index as u32).expect("a page");
        let read = page.text_with(&matching());
        assert_eq!(read.plain_text(), format!("{line}\n{line}\n"));
        assert_eq!(&shown(&read), expected, "page {index} read backwards");
        let alone = opened().page(index as u32).expect("a page");
        let read = alone.text_with(&matching());
        assert_eq!(&shown(&read), expected, "page {index} read alone");
    }
    assert_eq!(
        walked(&document, Parallelism::Threads(3)),
        serial,
        "the clone read backwards told the document what each glyph is"
    );
}

/// **A document read while it is locked reads its text once it is opened**
/// (FT-35.4): a reading before the password, which has no font to read, keeps
/// nothing a reading after it is told. An update that corrects it once it is
/// open (FT-35.5) leaves it locked by the same password, and says its text to
/// who has it.
#[test]
fn a_document_read_while_locked_reads_its_text_once_it_is_opened() {
    let (known, says) = sans("Kept as dusk", Reaching::Glyphs);
    let known = known.reading(each(&says, "Kept as dusk"));
    let (asked, codes) = sans("tusk", Reaching::Mapped);
    let fonts = [known, asked];
    let bytes = document(&fonts, &[page(&fonts, &[(1, &codes)])]);
    let sealed = open(bytes.clone()).editor().save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: "sesame".to_owned(),
            owner_password: "owner".to_owned(),
            permissions: -4,
            entropy: [0x5A; 48],
        }),
        ..WriteOptions::default()
    });
    written_support::rewritten(
        "a document whose glyphs are known by its own fonts, sealed",
        bytes.as_slice(),
        written_support::Locked {
            bytes: sealed.clone(),
            key: written_support::Key::Password("sesame"),
        },
    );

    let document = open(sealed.clone());
    let shut = document.page(0).map(|page| page.text_with(&matching()));
    let shut = shut.map(|page| page.plain_text()).unwrap_or_default();
    assert_eq!(shut.trim(), "");
    assert_eq!(document.outline_matches(), OutlineMatches::default());
    document.authenticate("sesame").expect("it opens");
    let page = read(&document, &matching());
    assert_eq!(page.plain_text(), "tusk\n");
    assert_eq!(page.warnings, each_matched(&codes, "tusk"));

    let matches = document.outline_matches();
    assert!(matches.whole);
    let mut editor = document.editor();
    let outcomes = write_matched_to_unicode(&mut editor, &matches);
    let expected = stated(&font_matched(&codes, "tusk"));
    assert_eq!(outcomes.values().collect::<Vec<_>>(), [&expected]);
    let opened_by = |bytes| written_support::Locked {
        bytes,
        key: written_support::Key::Password("sesame"),
    };
    let update = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    let saved = written_support::rewritten(
        "a sealed document whose fonts are corrected",
        opened_by(sealed),
        opened_by(update),
    );
    let page = read(&saved, &TextOptions::default());
    assert_eq!(page.plain_text(), "tusk\n");
    assert_eq!(page.warnings, []);
}

/// **The corrected `/ToUnicode` is saved** (FT-35.5): a document of fonts
/// that say nothing of their codes, one for each way a code reaches its
/// glyph, has what each glyph was matched as written into them. The file,
/// read by a reader that is handed no face, gives the original text with no
/// match made and no code unmapped, whether or not it is asked to match;
/// draws what the document drew; has nothing left to match; and is one the
/// strict validator finds nothing in, in either write mode.
#[test]
fn the_corrected_tounicode_is_saved() {
    let unsaid = unsaid();
    let (bytes, original) = (unsaid.bytes.as_slice(), unsaid.text());
    written_support::authored("fonts that say nothing", bytes);
    let document = knowing_sans(open(bytes.to_vec()));
    assert_eq!(read(&document, &matching()).plain_text(), original);
    assert_ne!(
        read(&document, &TextOptions::default()).plain_text(),
        original
    );

    let matches = document.outline_matches();
    let expected: Vec<MatchedFont> = unsaid
        .lines
        .iter()
        .map(|(text, codes)| font_matched(codes, text))
        .collect();
    assert_eq!(
        matches.fonts.values().cloned().collect::<Vec<_>>(),
        expected
    );
    assert!(matches.whole && matches.direct.is_empty());

    let before = drawn(&document);
    for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
        let (outcomes, saved) = corrected(&document, bytes, &matches, mode);
        let every: Vec<CorrectionOutcome> = expected.iter().map(stated).collect();
        assert_eq!(outcomes.into_values().collect::<Vec<_>>(), every);
        for options in [TextOptions::default(), matching()] {
            let page = read(&saved, &options);
            assert_eq!(page.plain_text(), original, "{mode:?}");
            assert_eq!(page.warnings, [], "{mode:?}");
        }
        let nothing = OutlineMatches {
            whole: true,
            ..OutlineMatches::default()
        };
        assert_eq!(saved.outline_matches(), nothing, "{mode:?}");
        assert!(drawn(&saved) == before, "{mode:?}: it draws what it drew");
    }
}

/// **Every code a document shows is matched for its correction** (FT-35.5),
/// not one page's: those of a second page, drawn invisible, among them.
#[test]
fn every_code_a_document_shows_is_corrected() {
    let (font, codes) = sans("seen and hidden", Reaching::Mapped);
    let fonts = [font];
    let (seen, hidden) = codes.split_at("seen ".len());
    let pages = [
        page(&fonts, &[(0, seen)]),
        format!("3 Tr\n{}", page(&fonts, &[(0, hidden)])),
    ];
    let bytes = document(&fonts, &pages);
    let document = knowing_sans(open(bytes.clone()));
    let matches = document.outline_matches();
    let found: Vec<&MatchedFont> = matches.fonts.values().collect();
    assert_eq!(found, [&font_matched(&codes, "seen and hidden")]);
    let (_, saved) = corrected(&document, &bytes, &matches, WriteMode::Incremental);
    let pages = saved.pages();
    let read: String = pages.iter().map(|page| page.text().plain_text()).collect();
    assert_eq!(
        read.split_whitespace().collect::<Vec<_>>(),
        ["seen", "and", "hidden"]
    );
}

/// **What a page draws outweighs its text** (FT-35.5): a simple font's glyph
/// may be chosen by its code's text, so a code whose text would choose another
/// drawing is left as it was, and said to be, and one whose text chooses the
/// glyph it has is corrected. Here the program's `cmap` has two letters the
/// wrong way round, and each code reaches a glyph by itself, its name saying
/// nothing.
#[test]
fn a_text_that_would_draw_another_glyph_is_left_out() {
    let crossed = cmap(&[('A', glyph('n')), ('n', glyph('A')), ('x', glyph('x'))]);
    let program = rebuilt(&stripped("Anx"), &[], &[(b"cmap", crossed)]);
    let names = "<< /Type /Encoding /Differences [65 /g1 110 /g2 120 /g3] >>";
    let codes = Codes::Simple("TrueType", Some(names.to_owned()));
    let fonts = [Font::new(codes, Under::FontFile2, program)];
    let bytes = document(&fonts, &[page(&fonts, &[(0, &[65, 110, 120])])]);
    let document = knowing_sans(open(bytes.clone()));
    assert_eq!(read(&document, &matching()).plain_text(), "nAx\n");

    let matches = document.outline_matches();
    let (outcomes, saved) = corrected(&document, &bytes, &matches, WriteMode::Incremental);
    let expected = CorrectionOutcome::Stated {
        added: BTreeSet::from([120]),
        left_out: BTreeSet::from([65, 110]),
    };
    assert_eq!(outcomes.values().collect::<Vec<_>>(), [&expected]);
    let page = read(&saved, &TextOptions::default());
    assert_eq!(page.plain_text(), "x\n");
    assert_eq!(page.warnings, [unmapped(65), unmapped(110)]);
    let before = drawn(&document);
    assert!(drawn(&saved) == before, "it draws what it drew");

    // Written all the same, the texts would have drawn the letters crossed.
    let (font, matched) = matches.fonts.iter().next().expect("the font");
    let mut editor = document.editor();
    let done = editor.add_to_unicode(*font, &matched.texts);
    assert_eq!(done.expect("it is a font").added.len(), 3);
    let crossed = editor.save(&WriteOptions::default());
    let crossed = written_support::rewritten("a page redrawn", bytes.as_slice(), &*crossed);
    assert!(drawn(&crossed) != before, "it draws other letters");
}

/// **A font of a published character collection is left as it is** (FT-35.5):
/// the collection gives its codes their text (9.10.2), which a reader that
/// finds a `/ToUnicode` need not ask for, so none is written into it for the
/// codes no character of the collection reaches, which are matched, and the
/// outcome says why. The other font of the page is corrected.
#[test]
fn a_font_of_a_published_collection_is_left_as_it_is() {
    let (mut published, first) = sans("Published", Reaching::Mapped);
    published.ordering = "Japan1";
    let (other, second) = sans("Another", Reaching::Glyphs);
    let fonts = [published, other];
    let bytes = document(&fonts, &[page(&fonts, &[(0, &first), (1, &second)])]);
    let document = knowing_sans(open(bytes.clone()));
    let matched = read(&document, &matching()).plain_text();
    assert_eq!(matched, "Published\nAnother\n");

    let matches = document.outline_matches();
    let (outcomes, saved) = corrected(&document, &bytes, &matches, WriteMode::Incremental);
    let another = stated(&font_matched(&second, "Another"));
    assert_eq!(
        outcomes.values().collect::<Vec<_>>(),
        [&CorrectionOutcome::OfCollection, &another]
    );
    let page = read(&saved, &TextOptions::default());
    assert_eq!(page.plain_text(), "Another\n");
    let unread: Vec<TextWarning> = first.iter().map(|code| unmapped(*code)).collect();
    assert_eq!(page.warnings, unread);
}

/// **A font no correction can be written to is named** (FT-35.5): one written
/// into the resources itself, which no reference names, where it shows a code
/// it states no text for, and not where it states every one it shows.
#[test]
fn a_font_no_correction_reaches_is_named() {
    let (font, codes) = sans("Direct", Reaching::Mapped);
    let unsaid = Font {
        direct: true,
        ..font
    };
    let said = unsaid.clone().reading(each(&codes, "Direct"));
    for (font, named) in [(unsaid, &["AAAAAA+Unsaid"][..]), (said, &[])] {
        let fonts = [font];
        let bytes = document(&fonts, &[page(&fonts, &[(0, &codes)])]);
        let document = knowing_sans(open(bytes));
        assert_eq!(read(&document, &matching()).plain_text(), "Direct\n");
        let matches = document.outline_matches();
        assert!(matches.direct.iter().eq(named), "{:?}", matches.direct);
        assert!(matches.fonts.is_empty() && matches.whole);
        let mut editor = document.editor();
        let outcomes = write_matched_to_unicode(&mut editor, &matches);
        assert!(outcomes.is_empty() && !editor.is_dirty());
    }
}

/// **What is written is what the matches are left saying** (FT-35.5): a text
/// a caller put in a match's place, one it gave a code no match read, and
/// nothing in a font it took out. A code no string of a font can show is left
/// out; and an object that is no font, one that is not there, and a font the
/// editor has deleted are each said to be no font.
#[test]
fn what_is_written_is_what_the_matches_are_left_saying() {
    let (first, codes) = sans("Sphinx", Reaching::Mapped);
    let blank = tinker_pdf_font::Outline::default();
    let program = redrawn(&[(glyph('S'), saw()), (glyph(' '), blank)]);
    let drawn = Codes::Mapped(vec![glyph('S'), glyph(' ')]);
    let second = Font::new(drawn, Under::FontFile2, program);
    let (third, taken_out) = sans("Out", Reaching::Mapped);
    let fonts = [first, second, third];
    let lines: [(usize, &[u16]); 3] = [(0, &codes), (1, &[0x100, 0x101, 0x100]), (2, &taken_out)];
    let bytes = document(&fonts, &[page(&fonts, &lines)]);
    let document = knowing_sans(open(bytes.clone()));

    let mut matches = document.outline_matches();
    let [first, second, third]: [ObjRef; 3] = matches
        .fonts
        .keys()
        .copied()
        .collect::<Vec<_>>()
        .try_into()
        .expect("three fonts");
    let saw = &matches.fonts[&second];
    assert_eq!(saw.texts, BTreeMap::from([(0x101, " ".to_owned())]));
    assert_eq!(saw.unread, BTreeSet::from([0x100]));

    let x = u32::from(codes[5]);
    let mut change = |font: ObjRef, code: u32, text: &str| {
        let font = matches.fonts.get_mut(&font).expect("the font");
        font.texts.insert(code, text.to_owned());
    };
    change(first, x, "ks");
    change(first, 0x0001_0000, "?");
    change(second, 0x100, "\u{2603}");
    matches.fonts.remove(&third);
    let (catalog, nothing) = (ObjRef::new(1, 0), ObjRef::new(9_999, 0));
    for object in [catalog, nothing] {
        let any = matches.fonts[&first].clone();
        matches.fonts.insert(object, any);
    }

    let (outcomes, saved) = corrected(&document, &bytes, &matches, WriteMode::Incremental);
    let written = |font: ObjRef, left_out: &[u32]| {
        let left_out: BTreeSet<u32> = left_out.iter().copied().collect();
        let all = matches.fonts[&font].texts.keys().copied();
        let added = all.filter(|code| !left_out.contains(code)).collect();
        CorrectionOutcome::Stated { added, left_out }
    };
    assert_eq!(
        outcomes,
        BTreeMap::from([
            (catalog, CorrectionOutcome::NotRead),
            (nothing, CorrectionOutcome::NotRead),
            (first, written(first, &[0x0001_0000])),
            (second, written(second, &[])),
        ])
    );
    let page = read(&saved, &TextOptions::default());
    assert_eq!(page.plain_text(), "Sphinks\n\u{2603} \u{2603}\n");
    let left: Vec<TextWarning> = each(&taken_out, "Out")
        .iter()
        .map(|(code, _)| unmapped(*code))
        .collect();
    assert_eq!(page.warnings, left);

    let mut emptied = document.editor();
    emptied.delete(first);
    let outcomes = write_matched_to_unicode(&mut emptied, &matches);
    assert_eq!(outcomes[&first], CorrectionOutcome::NotRead);
}
