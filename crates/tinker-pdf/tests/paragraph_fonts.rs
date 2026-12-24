//! By which glyphs a paragraph's own fonts show other text
//! (`docs/design/text-editing.md`, "The font a word is set in"): out of any kind of
//! program and out of none, each character as the run it stands in the place of, and by
//! the glyph the paragraph shows it by already.

use std::collections::BTreeSet;

use tinker_pdf::page_objects::{ObjectId, PageObjects, ParagraphGlyph, Shaped};
use tinker_pdf::{DocumentBuilder, FontMetrics, FormXObject, Glyph, WritingMode};
use tinker_pdf_font::Sfnt;

mod content_grammar_support;
mod embed_support;
mod epub_support;
mod render_support;
mod text_edit_support;
mod type1_support;
mod written_support;
use embed_support::{font_page, stream, widths_of, Face};
use epub_support::typeface::{self, Ligature};
use text_edit_support::{builder, down, open, read, SANS, WHOLE};
use written_support::authored;

/// A glyph by its number, the code that shows it, and what it stands for.
type By = (Option<u16>, Option<u32>, String);

/// The glyphs of `shaped`, in the order they read.
fn by(shaped: &Shaped) -> Vec<By> {
    let glyphs = shaped.glyphs.iter();
    let glyphs = glyphs.map(|glyph| (glyph.glyph, glyph.code, glyph.text.clone()));
    glyphs.collect()
}

fn missing(shaped: &Shaped) -> String {
    shaped.missing.iter().collect()
}

fn metrics(face: &[u8]) -> FontMetrics {
    FontMetrics::from_bytes(face.to_vec()).expect("the face reads")
}

/// What shows `text` in the place of the one paragraph of `page`, with `faces` at hand.
#[track_caller]
fn shaped(page: &PageObjects, text: &str, faces: &[FontMetrics]) -> Shaped {
    assert_eq!(page.paragraphs().len(), 1);
    page.shaped(0, text, faces).expect("the paragraph")
}

/// The page that draws `content` in the fonts of [`builder`].
#[track_caller]
fn page(content: &str) -> PageObjects {
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| page.raw(content.as_bytes()));
    read(&authored("a paragraph", builder.finish()).editor(), 0)
}

/// The number of `character`'s glyph in Liberation Sans, whole or cut.
fn sans(character: char) -> u16 {
    let face = Sfnt::parse(WHOLE).expect("the face reads");
    face.glyph_for_char(character).expect("a glyph for it")
}

/// How far the glyph `id` of Liberation Sans moves the pen, in ems.
fn advance(id: u16) -> f64 {
    let face = Sfnt::parse(WHOLE).expect("the face reads");
    f64::from(face.advance(id).expect("its advance")) / 2048.0
}

/// **Whatever a font embeds, the glyph for a character is told by its number in that,
/// with the code that selects it**: a TrueType and a CFF program, by itself and in an
/// OpenType one, of one byte a code and by CIDs, and a Type 1 one. A font that embeds
/// none and one drawn by procedures have the code alone; and what no table and no name
/// of a program says is told by the face it was cut from.
#[test]
fn every_kind_of_program_says_which_glyph_it_is() {
    const DESCRIPTOR: &str = "/Type /FontDescriptor /FontName /AAAAAA+Kinds /Flags 32 \
         /FontBBox [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 \
         /CapHeight 700 /StemV 80";
    let face = Face::covering("Kinds", "abcde", 500);
    let cids = [10, 20, 30, 40, 50];
    let (cid_cff, wrapped) = (
        face.cid_cff("Adobe", "Identity", 0, &cids),
        face.opentype_cid_cff("Adobe", "Identity", 0, &cids),
    );
    let boxes = ["b", "d", "a"].map(|name| (name, type1_support::rect(500, 50, 0, 300, 600)));
    let nothing = [
        type1_support::n(&[0, 250]),
        vec![type1_support::HSBW, type1_support::ENDCHAR],
    ];
    let glyphs = [vec![(".notdef", nothing.concat())], boxes.to_vec()].concat();
    let type1 = type1_support::program(&glyphs, &[], &[]);
    let [clear, hidden, zeros] = type1.lengths;

    let embeds = |key: &str| format!("{DESCRIPTOR} /{key} 6 0 R");
    let simple = |subtype: &str| {
        let widths = widths_of(&face, 97, 101);
        format!(
            "/Type /Font /Subtype /{subtype} /BaseFont /AAAAAA+Kinds \
             /Encoding /WinAnsiEncoding {widths} /FontDescriptor 5 0 R"
        )
    };
    let composite = |subtype: &str| {
        format!(
            "/Type /Font /Subtype /Type0 /BaseFont /AAAAAA+Kinds /Encoding /Identity-H \
             /ToUnicode 7 0 R /DescendantFonts [<< /Type /Font /Subtype /{subtype} \
             /BaseFont /AAAAAA+Kinds /FontDescriptor 5 0 R /DW 500 \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> >>]"
        )
    };
    let mapped = composite("CIDFontType2").replace("/DW", "/CIDToGIDMap 8 0 R /DW");
    // What the codes shown stand for.
    let reads = |a: u16, b: u16| {
        let map = format!(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
             1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
             2 beginbfchar <{a:04X}> <0061> <{b:04X}> <0062> endbfchar\n\
             endcmap end end"
        );
        stream("", map.as_bytes())
    };
    let program = |entries: &str, program: &[u8]| stream(entries, program);
    let truetype = || program("", &face.truetype());
    // CID 1 is the last glyph, and so on back to the first.
    let backwards: Vec<u8> = [0u16, 5, 4, 3, 2, 1]
        .iter()
        .flat_map(|g| g.to_be_bytes())
        .collect();
    let procedure = stream("", b"500 0 0 0 400 700 d1 0 0 400 700 re f");
    let procedures = "/Type /Font /Subtype /Type3 /FontBBox [0 0 500 700] \
         /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 100 \
         /Widths [500 500 500 500] /Encoding << /Differences [97 /a /b /c /d] >> \
         /CharProcs << /a 6 0 R /b 6 0 R /c 6 0 R /d 6 0 R >> /Resources << >>";
    let helvetica = "/Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding";

    /// What the font's dictionary says, its descriptor and what they name; the string it
    /// shows `abba` by; the numbers of the glyphs for `a`, `b` and `d`; and the codes.
    type Kind = (
        String,
        String,
        Vec<Vec<u8>>,
        &'static str,
        Option<[u16; 3]>,
        [u32; 3],
    );
    let letters = [97, 98, 100];
    let kinds: [(&str, Kind, Vec<FontMetrics>); 10] = [
        (
            "none embedded",
            (
                helvetica.into(),
                String::new(),
                vec![],
                "(abba)",
                None,
                letters,
            ),
            vec![],
        ),
        (
            "procedures",
            (
                procedures.into(),
                String::new(),
                vec![procedure],
                "(abba)",
                None,
                letters,
            ),
            vec![],
        ),
        (
            "TrueType",
            (
                simple("TrueType"),
                embeds("FontFile2"),
                vec![truetype()],
                "(abba)",
                Some([1, 2, 4]),
                letters,
            ),
            vec![],
        ),
        (
            "CFF",
            (
                simple("Type1"),
                embeds("FontFile3"),
                vec![program("/Subtype /Type1C", &face.cff())],
                "(abba)",
                Some([1, 2, 4]),
                letters,
            ),
            vec![],
        ),
        (
            "OpenType",
            (
                simple("Type1"),
                embeds("FontFile3"),
                vec![program("/Subtype /OpenType", &face.opentype_cff())],
                "(abba)",
                Some([1, 2, 4]),
                letters,
            ),
            vec![],
        ),
        (
            "Type 1",
            (
                simple("Type1"),
                embeds("FontFile"),
                vec![program(
                    &format!("/Length1 {clear} /Length2 {hidden} /Length3 {zeros}"),
                    &type1.bytes,
                )],
                "(abba)",
                Some([3, 1, 2]),
                letters,
            ),
            vec![],
        ),
        (
            "TrueType by its glyphs",
            (
                composite("CIDFontType2"),
                embeds("FontFile2"),
                vec![truetype(), reads(1, 2)],
                "<0001000200020001>",
                Some([1, 2, 4]),
                [1, 2, 4],
            ),
            vec![],
        ),
        (
            "TrueType by a map of its glyphs",
            (
                mapped,
                embeds("FontFile2"),
                vec![truetype(), reads(5, 4), stream("", &backwards)],
                "<0005000400040005>",
                Some([1, 2, 4]),
                [5, 4, 2],
            ),
            vec![],
        ),
        (
            "CFF by its CIDs, and the face it is of",
            (
                composite("CIDFontType0"),
                embeds("FontFile3"),
                vec![program("/Subtype /CIDFontType0C", &cid_cff), reads(10, 20)],
                "<000A00140014000A>",
                Some([1, 2, 4]),
                [10, 20, 40],
            ),
            vec![metrics(&wrapped)],
        ),
        (
            "OpenType by its CIDs",
            (
                composite("CIDFontType0"),
                embeds("FontFile3"),
                vec![program("/Subtype /OpenType", &wrapped), reads(10, 20)],
                "<000A00140014000A>",
                Some([1, 2, 4]),
                [10, 20, 40],
            ),
            vec![],
        ),
    ];
    for (label, (font, descriptor, objects, string, numbers, codes), faces) in kinds {
        let shows = format!("BT /F0 20 Tf 20 30 Td {string} Tj ET");
        let page = read(
            &open(&font_page(&font, &descriptor, &objects, &shows)).editor(),
            0,
        );
        assert_eq!(page.paragraphs()[0].text, "abba", "{label}");
        let as_shown = |letters: &str| -> Vec<By> {
            let letters = letters.chars().map(|c| {
                let at = "abd".find(c).expect("one of the three");
                (
                    numbers.map(|numbers| numbers[at]),
                    Some(codes[at]),
                    c.to_string(),
                )
            });
            letters.collect()
        };
        for (text, shows, lacks) in [
            ("abba", "abba", ""),
            ("dab", "dab", ""),
            ("ba\u{3B1}", "ba", "\u{3B1}"),
        ] {
            let shaped = shaped(&page, text, &faces);
            assert_eq!(by(&shaped), as_shown(shows), "{label}, {text}");
            assert_eq!(missing(&shaped), lacks, "{label}, {text}");
        }
        // A code stands for the letter, and the program has no glyph for it to show.
        if numbers.is_some() {
            let shaped = shaped(&page, "bax", &faces);
            assert_eq!(by(&shaped), as_shown("ba"), "{label}");
            assert_eq!(missing(&shaped), "x", "{label}");
        }
        // The one program that says nothing of characters itself.
        if !faces.is_empty() {
            let shaped = shaped(&page, "dab", &[]);
            assert_eq!(by(&shaped), as_shown("ab"), "{label}");
            assert_eq!(missing(&shaped), "d", "{label}");
        }
    }
}

/// The page that shows `glyphs` one run after another along a line, in `/C0`, a
/// composite font over `program`: each run from the place given on.
#[track_caller]
fn page_of(program: &[u8], runs: &[(f64, &[(u16, &str)])]) -> PageObjects {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_cid_font(b"C0", b"Face", program));
    builder.add_page(400.0, 100.0, |page| {
        for (x, glyphs) in runs {
            let glyphs = glyphs.iter().map(|(id, text)| Glyph { id: *id, text });
            let glyphs: Vec<Glyph<'_>> = glyphs.collect();
            assert!(page.glyphs(b"C0", 20.0, *x, 40.0, &glyphs));
        }
    });
    read(&authored("runs of glyphs", builder.finish()).editor(), 0)
}

/// `glyphs` as a font whose codes are the numbers of its glyphs shows them.
fn coded(glyphs: &[(u16, &str)]) -> Vec<By> {
    let coded = glyphs.iter();
    let coded = coded.map(|(id, text)| (Some(*id), Some(u32::from(*id)), (*text).to_owned()));
    coded.collect()
}

/// A ligature is drawn by its glyph where the program holds that, and by the letters
/// where it holds those alone, and in neither is a character missing. Where it holds
/// neither, the letters it lacks are.
#[test]
fn a_ligature_is_not_asked_of_a_program_without_it() {
    let face = typeface::Face::new("Ligated", "acefi").with_ligature(Ligature {
        first: 'f',
        second: 'i',
        script: *b"latn",
        feature: *b"liga",
    });
    let program = face.build();
    let [a, c, e, f, i] = ['a', 'c', 'e', 'f', 'i'].map(|c| face.glyph_of(c).expect("a glyph"));
    let one = face.ligature_glyph().expect("the two as one");
    let kept = [(a, "a"), (c, "c"), (e, "e")];
    for (held, shows, lacks) in [
        (vec![f, i, one], vec![(one, "fi")], ""),
        (vec![one], vec![(one, "fi")], ""),
        (vec![f, i], vec![(f, "f"), (i, "i")], ""),
        (vec![f], vec![(f, "f")], "i"),
        (vec![], vec![], "fi"),
    ] {
        let held: BTreeSet<u16> = held.into_iter().chain([a, c, e]).collect();
        let cut = tinker_pdf_font::subset(&program, &held).expect("the face is cut");
        let page = page_of(&cut, &[(20.0, &kept)]);
        let shaped = shaped(&page, "ace fi", &[metrics(&program)]);
        let shows = [&kept[..], &shows].concat();
        assert_eq!(by(&shaped), coded(&shows), "{held:?}");
        assert_eq!(missing(&shaped), lacks, "{held:?}");
    }
}

/// **A new character is shown by the glyph that shows it already**: a small capital
/// where the letters around it are those, or a figure of the style the text has, by
/// what the run it is set as shows, and else by what most of the paragraph does.
#[test]
fn a_new_character_is_shown_as_the_text_around_it_shows_it() {
    let plain = |text: &'static str| -> Vec<(u16, &str)> {
        let each = text.char_indices();
        each.map(|(at, c)| (sans(c), &text[at..at + c.len_utf8()]))
            .collect()
    };
    let capitals = |text: &'static str| -> Vec<(u16, &str)> {
        let each = text.char_indices();
        each.map(|(at, c)| (sans(c.to_ascii_uppercase()), &text[at..at + c.len_utf8()]))
            .collect()
    };
    let begins = plain("the old men of ");
    let along: f64 = begins.iter().map(|(id, _)| advance(*id) * 20.0).sum();
    let page = page_of(
        &SANS,
        &[(20.0, &begins), (20.0 + along, &capitals("a bad cab"))],
    );
    let new = shaped(&page, "the old men of a bad dab", &[]);
    let expected = [begins.clone(), capitals("a bad dab")].concat();
    assert_eq!(by(&new), coded(&expected));
    // None of them is an `e` where they stand, and the program has one.
    let new = shaped(&page, "the old men of a bad deb", &[]);
    let word = [capitals("d"), plain("e"), capitals("b")].concat();
    let expected = [begins, capitals("a bad "), word].concat();
    assert_eq!(by(&new), coded(&expected));

    let raised = (sans('\u{B9}'), "1");
    let runs: [&[(u16, &str)]; 3] = [&plain("11 x"), &[raised, (sans(' '), " ")], &plain("on")];
    let mut x = 20.0;
    let runs = runs.map(|run| {
        let from = x;
        x += run.iter().map(|(id, _)| advance(*id) * 20.0).sum::<f64>();
        (from, run)
    });
    let page = page_of(&SANS, &runs);
    assert_eq!(page.paragraphs()[0].text, "11 x1 on");
    for (text, begins, one, ends) in [
        ("11 x1 on1", "11 x", vec![raised], " on1"),
        ("11 x11 on", "11 x", vec![raised, raised], " on"),
    ] {
        let expected = [plain(begins), one, plain(ends)].concat();
        assert_eq!(by(&shaped(&page, text, &[])), coded(&expected), "{text}");
    }
}

/// Each character of a new word is of the run of the one it stands in the place of,
/// and one that stands for none of the run of what is before it; and what is as it was
/// is of the run that shows it.
#[test]
fn a_word_is_of_the_runs_of_the_one_before_it() {
    let page = page("BT /F0 10 Tf 20 300 Td (One bo) Tj /F1 10 Tf (ld) Tj /F0 10 Tf ( end) Tj ET");
    assert_eq!(page.paragraphs()[0].text, "One bold end");
    for (text, runs) in [
        ("One bold end", "000000112222"),
        ("One bald end", "000000112222"),
        ("One boiled end", "00000011112222"),
        ("One bolder end", "00000011112222"),
        ("Not one bold end", "0000000000112222"),
        ("One end", "0000222"),
        ("One bold", "00000011"),
        ("bold one", "00112222"),
    ] {
        let glyphs = shaped(&page, text, &[]).glyphs;
        let says: String = glyphs.iter().map(|glyph| &*glyph.text).collect();
        assert_eq!(says, text);
        let of = glyphs.iter().map(|glyph| glyph.object.to_string());
        assert_eq!(of.collect::<String>(), runs, "{text}");
    }
    assert_eq!(page.shaped(1, "One", &[]), None);
}

/// **What a program says of characters is believed where the font's codes say the
/// same.** One whose letters were put in each other's places, so that nothing copied
/// out of the page reads as it does, says it of its glyphs and not of the text; and what
/// no code stands for is missing.
#[test]
fn a_program_is_believed_where_its_codes_say_the_same() {
    let next = |c: char| char::from_u32(u32::from(c) + 1).expect("a letter");
    let drawn = |text: &'static str, by: &dyn Fn(char) -> char| -> Vec<(u16, &str)> {
        let each = text.char_indices();
        each.map(|(at, c)| (sans(by(c)), &text[at..at + c.len_utf8()]))
            .collect()
    };
    let put_apart = page_of(&SANS, &[(20.0, &drawn("abcabc", &next))]);
    let new = shaped(&put_apart, "cabd", &[]);
    assert_eq!(by(&new), coded(&drawn("cab", &next)));
    assert_eq!(missing(&new), "d");
    let honest = page_of(&SANS, &[(20.0, &drawn("abcabc", &|c| c))]);
    let new = shaped(&honest, "cabd", &[]);
    assert_eq!(by(&new), coded(&drawn("cabd", &|c| c)));
    assert_eq!(missing(&new), "");
}

/// A glyph the program holds that no code of the font selects is told without one, and
/// its character is not missing.
#[test]
fn a_glyph_of_no_code_is_told() {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", WHOLE));
    builder.add_page(400.0, 400.0, |page| {
        page.text(b"F0", 10.0, 20.0, 300.0, "a line")
    });
    let page = read(&authored("a whole face", builder.finish()).editor(), 0);
    let new = shaped(&page, "a \u{3B1}", &[]);
    let letter = |c: char| (Some(sans(c)), Some(u32::from(c)), c.to_string());
    let alpha = (Some(sans('\u{3B1}')), None, "\u{3B1}".to_owned());
    assert_eq!(by(&new), [letter('a'), letter(' '), alpha]);
    assert_eq!(missing(&new), "");
}

/// **What the font of a character's run lacks another font of the paragraph shows** that is as
/// heavy, by the run in it that is nearest; and what only one that is not has is missing, so
/// that a face can be had for it.
#[test]
fn a_character_is_of_the_font_that_has_it() {
    let face = Face::covering("Letters", "abcdefghijklmnopqrstuvwxyz ", 500);
    for (last, runs, lacks) in [
        ("/F1 10 Tf (Bo) Tj /F0 10 Tf (ld)", "0220001122", ""),
        ("/F1 10 Tf (Bold)", "00001111", "MA"),
    ] {
        let mut builder = builder();
        assert!(builder.add_embedded_font(b"F2", b"Letters", &face.truetype()));
        let content = format!("BT /F2 10 Tf 20 300 Td (small ) Tj {last} Tj ET");
        builder.add_page(400.0, 400.0, |page| page.raw(content.as_bytes()));
        let page = read(&authored("two fonts", builder.finish()).editor(), 0);
        let new = shaped(&page, "sMAll Bold", &[]);
        let of = new.glyphs.iter().map(|glyph| glyph.object.to_string());
        assert_eq!(of.collect::<String>(), runs, "{last}");
        assert_eq!(missing(&new), lacks, "{last}");
    }
}

/// A text that goes down a column is shown by glyphs that stand upright in it, whatever
/// script they are of, by the codes of the font that has it do so.
#[test]
fn a_column_is_shown_by_its_font() {
    let mut builder = builder();
    let letters = ["d", "o", "w", "n"];
    let glyphs = letters.map(|text| Glyph {
        id: sans(text.chars().next().unwrap_or(' ')),
        text,
    });
    builder.add_page(400.0, 400.0, |page| {
        assert!(page.glyphs(b"C0", 20.0, 200.0, 300.0, &glyphs));
    });
    let page = read(&open(&down(&builder.finish())).editor(), 0);
    assert_eq!(page.paragraphs()[0].wmode, WritingMode::Vertical);
    let new = shaped(&page, "won\u{5D0}", &[metrics(WHOLE)]);
    let expected = ['w', 'o', 'n', '\u{5D0}'].map(|c| {
        let id = sans(c);
        (Some(id), Some(u32::from(id)), c.to_string())
    });
    assert_eq!(by(&new), expected);
}

/// White space is shown by its glyph where the font has one, and is missing nowhere:
/// nor is what is not seen, or a line ended in the text.
#[test]
fn white_space_is_never_missing() {
    let page = page("BT /F0 10 Tf 20 300 Td (Of words) Tj ET");
    let text = "Of\u{3000}all\tthe\nwo\u{AD}rds\u{2028}and\u{200B}more\u{2003}\u{2603}";
    let new = shaped(&page, text, &[]);
    assert_eq!(missing(&new), "\u{2603}");
    let says: String = new.glyphs.iter().map(|glyph| &*glyph.text).collect();
    let seen = |text: &str| -> String {
        let seen = |c: &char| !c.is_whitespace() && !matches!(c, '\u{AD}' | '\u{200B}');
        text.chars().filter(seen).collect()
    };
    assert_eq!(seen(&says), "Ofallthewordsandmore");
    // It has a space, and one that does not break that no code of it shows.
    let new = shaped(&page, "Of all\u{A0}words", &[]);
    assert_eq!(missing(&new), "");
    let shows = new.glyphs.iter().map(|glyph| (&*glyph.text, glyph.code));
    let code = |c: char| (c != '\u{A0}').then_some(u32::from(c));
    let expected = "Of all\u{A0}words"
        .chars()
        .map(|c| (c.to_string(), code(c)));
    let expected: Vec<(String, Option<u32>)> = expected.collect();
    assert!(shows.eq(expected.iter().map(|(text, code)| (&**text, *code))));
}

/// Text a sequence states otherwise than its glyphs say is shown by those as long as it
/// is the same, the first of them standing for all of it.
#[test]
fn what_states_a_text_keeps_its_glyphs() {
    let page =
        page("BT /F0 10 Tf 20 300 Td /Span <</ActualText (fine)>> BDC (xyz) Tj EMC ( art) Tj ET");
    assert_eq!(page.paragraphs()[0].text, "fine art");
    let new = shaped(&page, "fine arts", &[]);
    let shows = new.glyphs.iter().map(|glyph| (glyph.code, &*glyph.text));
    let code = |c: char| Some(u32::from(c));
    let stated = [(code('x'), "fine"), (code('y'), ""), (code('z'), "")];
    let set = [(' ', " "), ('a', "a"), ('r', "r"), ('t', "t"), ('s', "s")];
    let set = set.map(|(c, text)| (code(c), text));
    assert_eq!(shows.collect::<Vec<_>>(), [&stated[..], &set].concat());
    // Said otherwise it is another word, set in the font it stands in.
    let new = shaped(&page, "fin art", &[]);
    let codes: Vec<u32> = new.glyphs.iter().filter_map(|glyph| glyph.code).collect();
    assert_eq!(codes, b"fin art".map(u32::from));
}

/// A paragraph a form draws is shown by the fonts of the form, and its runs are named
/// inside it.
#[test]
fn a_form_is_shown_by_its_own_fonts() {
    let mut builder = builder();
    let form = FormXObject {
        bbox: [0.0, 0.0, 300.0, 40.0],
        matrix: None,
        group: None,
        content: b"BT /F0 12 Tf 5 10 Td (In a form) Tj ET",
    };
    assert!(builder.add_form(b"Fm0", &form));
    builder.add_page(400.0, 400.0, |page| {
        page.raw(b"0 0 10 10 re f\n");
        assert!(page.form(b"Fm0"));
    });
    let page = read(&open(&builder.finish()).editor(), 0);
    let new = shaped(&page, "In that form", &[]);
    let codes: Vec<u32> = new.glyphs.iter().filter_map(|glyph| glyph.code).collect();
    assert_eq!(codes, b"In that form".map(u32::from));
    let inside = |glyph: &ParagraphGlyph| glyph.object == ObjectId::from(1).child(0);
    assert!(new.glyphs.iter().all(inside));
}
