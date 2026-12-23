//! What the fonts of a document gain for the text set in them
//! (`docs/design/text-editing.md`, "The font a word is set in"): glyphs of the face
//! their programs were cut from and codes for them, in every kind of font, exactly those
//! that are asked for; and what becomes of the text where a font gains nothing.

use std::collections::BTreeSet;

use tinker_pdf::page_objects::{
    replace_placeholders, FaceWarning, ObjectId, PageObjects, Placeholder, Reader, Replaced,
};
use tinker_pdf::subset::extend;
use tinker_pdf::{
    Dict, Document, DocumentBuilder, DocumentEditor, FontMetrics, Glyph, ObjRef, Object,
    WriteOptions,
};
use tinker_pdf_cos::StreamData;
use tinker_pdf_font::{glyphs_kept, Sfnt};

mod content_grammar_support;
mod embed_support;
mod epub_support;
mod render_support;
mod text_edit_support;
mod type1_support;
mod written_support;
use embed_support::{font_page, sfnt, stream, Face};
use epub_support::typeface::{self, Ligature};
use text_edit_support::{
    builder, down, draws_as, font, fonts, in_glyphs, named, open, program, read, saved, shown,
    text, tight, width, SANS, WHOLE,
};
use written_support::{authored, rewritten};

/// What stands on the line of a page here: the three letters in the middle of it are the
/// placeholder.
const LINE: &str = "a xyz b";

/// The characters of [`face`], in the order of its glyphs.
const LETTERS: &str = " abcdxyz\u{3B1}\u{3B2}\u{3B3}";

/// A face of letters and a space, each glyph as wide as no other. Its last three
/// characters are in none of the encodings the PDF format has for Latin letters.
fn face() -> Face {
    let named = Face::covering("Gains", LETTERS, 500)
        .named('\u{3B1}', "alpha")
        .named('\u{3B2}', "beta")
        .named('\u{3B3}', "gamma");
    let widths = LETTERS.chars().zip((400..).step_by(23));
    widths.fold(named, |face, (c, width)| face.with_advance(c, width))
}

/// How wide the glyph for `character` is, in thousandths of an em.
fn advance(character: char) -> f64 {
    let glyph = face().glyph_of(character).expect("a glyph");
    f64::from(face().glyphs[usize::from(glyph) - 1].advance)
}

fn metrics(face: &[u8]) -> FontMetrics {
    FontMetrics::from_bytes(face.to_vec()).expect("the face reads")
}

/// The numbers of the glyphs [`face`] has for the characters of `text`.
fn numbers(text: &str) -> BTreeSet<u16> {
    let face = face();
    let numbers = text.chars().map(|c| face.glyph_of(c).expect("a glyph"));
    numbers.collect()
}

/// `full`, a program of [`face`], cut to what [`LINE`] shows.
fn cut(full: &[u8]) -> Vec<u8> {
    tinker_pdf_font::subset(full, &numbers(LINE)).expect("the face is cut")
}

/// How far `text` goes on along a line, set in [`face`] as the pages here are.
fn along(text: &str) -> f64 {
    text.chars().map(advance).sum::<f64>() * 0.02
}

/// The line of a page [`font_page`] writes, drawn by the builder in composite fonts over
/// whole faces, by their names: each of `parts` in the one it names, from as far along
/// the line as it says.
fn drawn(fonts: &[(&str, &[u8])], parts: &[(&str, f64, &str)]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for (name, face) in fonts {
        assert!(builder.add_cid_font(name.as_bytes(), b"Drawn", face));
    }
    builder.add_page(320.0, 80.0, |page| {
        for (font, x, text) in parts {
            let (_, face) = fonts.iter().find(|(name, _)| name == font).expect("a font");
            let face = Sfnt::parse(face).expect("the face reads");
            let glyphs = text.char_indices().map(|(at, c)| Glyph {
                id: face.glyph_for_char(c).expect("a glyph"),
                text: &text[at..at + c.len_utf8()],
            });
            let glyphs: Vec<Glyph<'_>> = glyphs.collect();
            assert!(page.glyphs(font.as_bytes(), 20.0, *x, 30.0, &glyphs));
        }
    });
    let bytes = builder.finish();
    authored("a page to compare with", bytes.clone());
    bytes
}

/// The same of [`LINE`] with `value` in the place of the placeholder, all of it in
/// [`face`]: what follows stands where it stood.
fn drawn_whole(value: &str) -> Vec<u8> {
    let parts = [
        ("C0", 20.0, &*format!("a {value}")),
        ("C0", 20.0 + along("a xyz"), " b"),
    ];
    drawn(&[("C0", &face().truetype())], &parts)
}

/// Page 0 of `bytes`, a file no part of this engine wrote, with `value` in the place of
/// the placeholder of [`LINE`], `faces` at hand; and what was replaced.
#[track_caller]
fn edited(label: &str, bytes: &[u8], value: &str, faces: &[FontMetrics]) -> (Document, Replaced) {
    let mut editor = open(bytes).editor();
    let page = read(&editor, 0);
    let made = replace(&mut editor, &page, value, faces);
    let is = editor.save(&WriteOptions::default());
    let is = rewritten(label, bytes, is);
    content_grammar_support::holds(label, &is, 0);
    (is, made)
}

#[track_caller]
fn replace(
    editor: &mut DocumentEditor,
    page: &PageObjects,
    value: &str,
    faces: &[FontMetrics],
) -> Replaced {
    let values = [Placeholder::new("xyz", value)];
    let made = replace_placeholders(editor, page, &values, faces);
    let made = made.expect("it is replaced");
    assert_eq!(made.count(0), 1);
    made
}

/// `text` of the run `object`, shown in `face`.
fn fallen(object: usize, text: &str, face: &str) -> FaceWarning {
    FaceWarning::Fallback {
        object: ObjectId::from(object),
        text: text.into(),
        face: face.into(),
    }
}

/// The glyphs of `full` that the program of `/F0` holds, but for `.notdef`.
#[track_caller]
fn kept(editor: &DocumentEditor, full: &[u8]) -> BTreeSet<u16> {
    let program = program(editor, 0, b"F0");
    let kept = glyphs_kept(&program, full).expect("it is of the face");
    kept.into_iter().filter(|glyph| *glyph != 0).collect()
}

const DESCRIPTOR: &str = "/Type /FontDescriptor /FontName /AAAAAA+Gains /FontBBox \
     [0 -200 1000 800] /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80";

/// The dictionary of a font of one byte a code, `encoding` what it says of that. It has
/// the letters whose glyphs were taken out as no width at all.
fn simple(subtype: &str, encoding: &str) -> String {
    let widths = (32..=122).map(|code| {
        let shown = LINE.chars().find(|c| u32::from(*c) == code);
        format!("{} ", shown.map_or(0.0, advance))
    });
    format!(
        "/Type /Font /Subtype /{subtype} /BaseFont /AAAAAA+Gains {encoding} /FirstChar 32 \
         /LastChar 122 /Widths [{}] /FontDescriptor 5 0 R",
        widths.collect::<String>()
    )
}

/// A font whose program is a cut of a whole one of [`face`], and the page that shows
/// [`LINE`] in it.
struct Kind {
    label: &'static str,
    page: Vec<u8>,
    full: Vec<u8>,
}

impl Kind {
    /// That of `font`, its program under `key`, `flags` those of its descriptor.
    fn of(
        label: &'static str,
        (font, flags): (&str, u32),
        (key, entries): (&str, &str),
        full: Vec<u8>,
    ) -> Kind {
        Kind {
            label,
            page: page((font, flags), (key, entries), &cut(&full)),
            full,
        }
    }
}

/// A CMap that has each letter of [`LINE`] stand for the code `codes` has for it, in as
/// many digits as `digits`.
fn reads(digits: usize, codes: impl Fn(char) -> u32) -> Vec<u8> {
    let shown: BTreeSet<char> = LINE.chars().collect();
    let each = shown.iter().map(|c| {
        let code = codes(*c);
        format!("<{code:0digits$X}> <{:04X}> ", u32::from(*c))
    });
    let (count, each) = (shown.len(), each.collect::<String>());
    let (first, last) = ("0".repeat(digits), "F".repeat(digits));
    let map = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         1 begincodespacerange <{first}> <{last}> endcodespacerange\n\
         {count} beginbfchar {each}endbfchar\nendcmap end end"
    );
    stream("", map.as_bytes())
}

/// The page that shows [`LINE`] in the font of one byte a code `font`, `flags` those of
/// its descriptor and `program` what that has under `key`. Object 7 has the characters
/// its codes stand for.
fn page((font, flags): (&str, u32), (key, entries): (&str, &str), program: &[u8]) -> Vec<u8> {
    let descriptor = format!("{DESCRIPTOR} /Flags {flags} /{key} 6 0 R");
    let shows = format!("BT /F0 20 Tf 20 30 Td ({LINE}) Tj ET");
    let objects = [stream(entries, program), reads(2, u32::from)];
    font_page(font, &descriptor, &objects, &shows)
}

/// The same boxes under the same names in a Type 1 program, whose own encoding has the
/// Latin ones.
fn type1() -> Vec<u8> {
    let names = [
        "space", "a", "b", "c", "d", "x", "y", "z", "alpha", "beta", "gamma",
    ];
    let glyphs = face().glyphs;
    let boxes = names.into_iter().zip(&glyphs).map(|(name, glyph)| {
        let [wide, across, up] = [
            i32::from(glyph.advance),
            i32::from(glyph.width),
            i32::from(glyph.height),
        ];
        (name, type1_support::rect(wide, 0, 0, across, up))
    });
    let nothing = [
        type1_support::n(&[0, 500]),
        vec![type1_support::HSBW, type1_support::ENDCHAR],
    ];
    let boxes: Vec<_> = [(".notdef", nothing.concat())]
        .into_iter()
        .chain(boxes)
        .collect();
    let codes = [32, 97, 98, 99, 100, 120, 121, 122];
    let own: Vec<(u8, &str)> = codes.into_iter().zip(names).collect();
    type1_support::program(&boxes, &[], &own).bytes
}

const WIN: &str = "/Encoding /WinAnsiEncoding";

/// Fonts of one byte a code, over each kind of program.
fn simple_fonts() -> Vec<Kind> {
    let face = face();
    let whole = type1();
    let kept = tinker_pdf_font::subset_type1(&whole, &numbers(LINE)).expect("it is cut");
    let [clear, hidden, zeros] = kept.lengths;
    let lengths = format!("/Length1 {clear} /Length2 {hidden} /Length3 {zeros}");
    let named = "/Encoding << /BaseEncoding /MacRomanEncoding /Differences [1 /a 97 /a] >>";
    let bare = ("FontFile3", "/Subtype /Type1C");
    let wrapped = ("FontFile3", "/Subtype /OpenType");
    let type1 = ("FontFile", &*lengths);
    vec![
        Kind::of(
            "TrueType",
            (&simple("TrueType", WIN), 32),
            ("FontFile2", ""),
            face.truetype(),
        ),
        Kind::of(
            "TrueType that says what it reads as",
            (&simple("TrueType", &format!("{WIN} /ToUnicode 7 0 R")), 32),
            ("FontFile2", ""),
            face.truetype(),
        ),
        Kind::of("CFF", (&simple("Type1", WIN), 32), bare, face.cff()),
        Kind::of(
            "CFF by its own encoding",
            (&simple("Type1", ""), 4),
            bare,
            face.cff(),
        ),
        Kind::of(
            "OpenType with names of its own",
            (&simple("Type1", named), 32),
            wrapped,
            face.opentype_cff(),
        ),
        Kind {
            label: "Type 1",
            page: page((&simple("Type1", WIN), 32), type1, &kept.program),
            full: whole.clone(),
        },
        Kind {
            label: "Type 1 by its own encoding",
            page: page((&simple("Type1", ""), 4), type1, &kept.program),
            full: whole,
        },
    ]
}

/// **A font of one byte a code gains the glyphs it is asked for, and a code for each it
/// has none for**, whatever kind of program it embeds: one its encoding has a name for
/// keeps its code. The page reads as the new text and is drawn as in a whole font, and
/// each code says what it shows and how wide that is; the ones there were say what they
/// did.
#[test]
fn a_font_of_one_byte_a_code_gains_glyphs_and_codes() {
    const VALUE: &str = "c\u{3B1}d";
    let reads = LINE.replace("xyz", VALUE);
    for Kind { label, page, full } in simple_fonts() {
        let was = open(&page).editor();
        let (old, new) = (numbers(LINE), numbers(VALUE));
        assert_eq!(kept(&was, &full), old, "{label}");

        let (is, made) = edited(label, &page, VALUE, &[metrics(&full)]);
        assert_eq!(made.warnings, [], "{label}");
        assert_eq!(text(&is, 0).trim(), reads, "{label}");
        draws_as(label, &is, &drawn_whole(VALUE));
        let editor = is.editor();
        assert_eq!(kept(&editor, &full), &old | &new, "{label}");
        assert_eq!(fonts(&editor, 0), fonts(&was, 0), "{label}");

        let (was, now) = (font(&was, 0, b"F0"), font(&editor, 0, b"F0"));
        let codes: Vec<(u32, String)> = (0..=0xFF)
            .filter(|code| was.text_of(*code) != now.text_of(*code))
            .map(|code| (code, now.text_of(code)))
            .collect();
        // The first that shows nothing.
        let first = if label.contains("names") { 2 } else { 1 };
        assert_eq!(codes, [(first, "\u{3B1}".to_owned())], "{label}");
        assert_eq!(now.width_of(first), (advance('\u{3B1}'), true), "{label}");
        for c in reads.chars().filter(char::is_ascii) {
            let wide = (advance(c), true);
            assert_eq!(now.width_of(u32::from(c)), wide, "{label}: {c}");
        }
    }
}

/// **A font whose codes are its program's own is given no others** (9.6.6.4): a symbolic
/// TrueType one, and one that says nothing of its encoding. It gains the glyphs it has a
/// code for, and another font shows the rest.
#[test]
fn a_font_whose_codes_are_its_programs_gains_glyphs_alone() {
    const VALUE: &str = "c\u{3B1}d";
    let whole = face().truetype();
    for (label, encoding, flags) in [
        ("symbolic", "", 4),
        ("symbolic, and names an encoding", WIN, 4),
        ("without an encoding", "", 32),
    ] {
        let font = simple("TrueType", encoding);
        let page = page((&font, flags), ("FontFile2", ""), &cut(&whole));
        let (is, made) = edited(label, &page, VALUE, &[metrics(&whole)]);
        assert_eq!(made.warnings, [fallen(0, "\u{3B1}", "Gains")], "{label}");
        assert_eq!(text(&is, 0).trim(), LINE.replace("xyz", VALUE), "{label}");
        draws_as(label, &is, &drawn_whole(VALUE));
        let expected = &numbers(LINE) | &numbers("cd");
        assert_eq!(kept(&is.editor(), &whole), expected, "{label}");
        let own = shown(&is, 0)
            .into_iter()
            .filter(|glyph| glyph.font == b"F0");
        let own: String = own.map(|glyph| glyph.text).collect();
        assert_eq!(own, "a cd b", "{label}");
    }
}

/// **A glyph a font gains is set as the run sets its others**: apart by `Tc` and, with a
/// space of one byte, by `Tw`, narrowed by `Tz` and off the baseline by `Ts` (9.3).
#[test]
fn a_gained_glyph_is_spaced_as_the_run_is() {
    const VALUE: &str = "c \u{3B1} d";
    let whole = face().truetype();
    let simple = page(
        (&simple("TrueType", WIN), 32),
        ("FontFile2", ""),
        &cut(&whole),
    );
    let number = |c: char| face().glyph_of(c).expect("a glyph");
    let by_two = composite(
        ("CIDFontType2", "/CIDToGIDMap /Identity"),
        ("FontFile2", ""),
        &cut(&whole),
        number,
        &[],
    );
    // 9.3.3: word spacing goes with a code of one byte alone.
    for (label, page, word) in [("one byte a code", simple, 5.0), ("two", by_two, 0.0)] {
        let mut editor = open(&page).editor();
        let content = editor.page_contents(editor.page_ref(0).expect("the page"))[0];
        let shows = editor.stream_bytes(content).expect("the content");
        let shows = String::from_utf8(shows).expect("operators");
        let data = shows.replace("Td", "Td 2 Tc 5 Tw 80 Tz 3 Ts").into_bytes();
        let dict = Dict::new();
        editor.put_stream(content, StreamData { dict, data });
        let page = editor.save(&WriteOptions::default());
        let was = shown(&open(&page), 0);
        let (is, made) = edited(label, &page, VALUE, &[metrics(&whole)]);
        assert_eq!(made.warnings, [], "{label}");
        assert_eq!(text(&is, 0).trim(), LINE.replace("xyz", VALUE), "{label}");
        let is = shown(&is, 0);
        let mut at = was[2].at.0;
        for (glyph, c) in is[2..].iter().zip(VALUE.chars()) {
            assert_eq!(glyph.text, c.to_string(), "{label}");
            let off = (glyph.at.0 - at, glyph.at.1 - was[2].at.1);
            assert!(
                off.0.hypot(off.1) < 1e-4,
                "{label}: {glyph:?} is off by {off:?}"
            );
            let spacing = 2.0 + if c == ' ' { word } else { 0.0 };
            at += (advance(c) * 0.02 + spacing) * 0.8;
        }
        let rest = |of: &[text_edit_support::Shown], from: usize| -> Vec<(f64, f64)> {
            of[from..].iter().map(|glyph| glyph.at).collect()
        };
        assert_eq!(rest(&is, 7), rest(&was, 5), "{label}: what follows moved");
    }
}

/// **A ligature no code can be had for is shown by its letters**: a font of one byte a
/// code has its glyphs by their characters, and none is of two. A font with a code for
/// every glyph gains the one.
#[test]
fn a_ligature_without_a_code_is_gained_as_its_letters() {
    let face = typeface::Face::new("Ligated", "abfixyz").with_ligature(Ligature {
        first: 'f',
        second: 'i',
        script: *b"latn",
        feature: *b"liga",
    });
    let whole = face.build();
    let of = |text: &str| -> BTreeSet<u16> {
        text.chars()
            .map(|c| face.glyph_of(c).expect("a glyph"))
            .collect()
    };
    let one = face.ligature_glyph().expect("the two as one");
    for (name, gains) in [("F0", of("fi")), ("C0", BTreeSet::from([one]))] {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_embedded_font(b"F0", b"Ligated", &whole));
        assert!(builder.add_cid_font(b"C0", b"Ligated", &whole));
        builder.add_page(320.0, 80.0, |page| match name {
            "F0" => page.text(b"F0", 20.0, 20.0, 30.0, "axyzb"),
            _ => {
                let glyphs = "axyzb".char_indices().map(|(at, c)| Glyph {
                    id: face.glyph_of(c).expect("a glyph"),
                    text: &"axyzb"[at..at + 1],
                });
                let glyphs: Vec<Glyph<'_>> = glyphs.collect();
                assert!(page.glyphs(b"C0", 20.0, 20.0, 30.0, &glyphs));
            }
        });
        let mut editor = authored(name, builder.finish()).editor();
        let page = read(&editor, 0);
        let held = |editor: &DocumentEditor| {
            glyphs_kept(&program(editor, 0, name.as_bytes()), &whole).expect("a cut of it")
        };
        let old = held(&editor);
        let made = replace(&mut editor, &page, "fi", &[metrics(&whole)]);
        assert_eq!(made.warnings, [], "{name}");
        assert_eq!(held(&editor), &old | &gains, "{name}");
        assert_eq!(tight(&text(&saved(name, &editor), 0)), "afib", "{name}");
    }
}

/// The CIDs a `/CIDSet` lists, a bit for each and the first the highest of its byte
/// (ISO 32000-2 Table 122); and one that lists `cids`.
fn listed(set: &[u8]) -> BTreeSet<u16> {
    let bits = (0..).zip(set).flat_map(|(at, byte)| {
        let bits = (0..8u16).filter(move |bit| byte & (0x80 >> bit) != 0);
        bits.map(move |bit| at * 8 + bit)
    });
    bits.collect()
}

fn listing(cids: &BTreeSet<u16>) -> Vec<u8> {
    let most = cids.last().map_or(0, |cid| usize::from(cid / 8));
    let mut set = vec![0; most + 1];
    for cid in cids {
        set[usize::from(cid / 8)] |= 0x80 >> (cid % 8);
    }
    set
}

/// The CIDs that `text` and nothing at all are shown by, each letter having the one
/// `codes` says.
fn cids(text: &str, codes: impl Fn(char) -> u16) -> BTreeSet<u16> {
    [0].into_iter().chain(text.chars().map(codes)).collect()
}

/// A composite font over `program`, `subtype` its descendant's and `more` what else
/// that says, that shows [`LINE`] by the code each of its letters has in `codes`. Its
/// `/CIDSet` is object 9.
fn composite(
    (subtype, more): (&str, &str),
    (key, entries): (&str, &str),
    program: &[u8],
    codes: impl Fn(char) -> u16,
    extra: &[Vec<u8>],
) -> Vec<u8> {
    let shown: BTreeSet<char> = LINE.chars().collect();
    let widths = shown
        .iter()
        .map(|c| format!("{} [{}] ", codes(*c), advance(*c)));
    let descendant = format!(
        "<< /Type /Font /Subtype /{subtype} /BaseFont /AAAAAA+Gains /FontDescriptor 5 0 R \
         /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
         /DW 1000 /W [{}] {more} >>",
        widths.collect::<String>()
    );
    let objects = [
        stream(entries, program),
        reads(4, |c| u32::from(codes(c))),
        descendant.into_bytes(),
        stream("", &listing(&cids(LINE, &codes))),
    ];
    let codes = LINE.chars().map(|c| format!("{:04X}", codes(c)));
    font_page(
        "/Type /Font /Subtype /Type0 /BaseFont /AAAAAA+Gains /Encoding /Identity-H \
         /ToUnicode 7 0 R /DescendantFonts [8 0 R]",
        &format!("{DESCRIPTOR} /Flags 32 /{key} 6 0 R /CIDSet 9 0 R"),
        &[&objects[..], extra].concat(),
        &format!(
            "BT /F0 20 Tf 20 30 Td <{}> Tj ET",
            codes.collect::<String>()
        ),
    )
}

/// **A composite font gains the glyphs it is asked for, whose codes are their CIDs**: by
/// the numbers of the glyphs, by a map of them, and by the ones a CFF program has. Each
/// says then what it shows and how wide that is, and the font which it has.
#[test]
fn a_composite_font_gains_glyphs_by_their_cids() {
    const VALUE: &str = "c\u{3B1}d";
    let reads = LINE.replace("xyz", VALUE);
    let face = face();
    let number = |c: char| face.glyph_of(c).expect("a glyph");
    // CIDs of a program's own, in the order of its glyphs.
    let tens: Vec<u16> = (1..=11).map(|glyph| glyph * 10).collect();
    let by_ten = |c: char| number(c) * 10;
    // CID 101 is glyph 1, and so on.
    let map: Vec<u8> = (0..=111u16)
        .flat_map(|cid| cid.saturating_sub(100).to_be_bytes())
        .collect();
    let on = |c: char| number(c) + 100;
    let truetype = ("FontFile2", "");
    let kinds = [
        (
            "TrueType",
            composite(
                ("CIDFontType2", "/CIDToGIDMap /Identity"),
                truetype,
                &cut(&face.truetype()),
                number,
                &[],
            ),
            face.truetype(),
            &number as &dyn Fn(char) -> u16,
        ),
        (
            "TrueType by a map",
            composite(
                ("CIDFontType2", "/CIDToGIDMap 10 0 R"),
                truetype,
                &cut(&face.truetype()),
                on,
                &[stream("", &map)],
            ),
            face.truetype(),
            &on,
        ),
        (
            "CFF by its CIDs",
            composite(
                ("CIDFontType0", ""),
                ("FontFile3", "/Subtype /CIDFontType0C"),
                &cut(&face.cid_cff("Adobe", "Identity", 0, &tens)),
                by_ten,
                &[],
            ),
            face.opentype_cid_cff("Adobe", "Identity", 0, &tens),
            &by_ten,
        ),
        (
            "OpenType by its CIDs",
            composite(
                ("CIDFontType0", ""),
                ("FontFile3", "/Subtype /OpenType"),
                &cut(&face.opentype_cid_cff("Adobe", "Identity", 0, &tens)),
                by_ten,
                &[],
            ),
            face.opentype_cid_cff("Adobe", "Identity", 0, &tens),
            &by_ten,
        ),
        (
            "CFF of names",
            composite(
                ("CIDFontType0", ""),
                ("FontFile3", "/Subtype /CIDFontType0C"),
                &cut(&face.cff()),
                number,
                &[],
            ),
            face.opentype_cff(),
            &number,
        ),
    ];
    for (label, page, full, code) in kinds {
        let was = open(&page).editor();
        let (old, new) = (numbers(LINE), numbers(VALUE));
        assert_eq!(kept(&was, &full), old, "{label}");
        let (is, made) = edited(label, &page, VALUE, &[metrics(&full)]);
        assert_eq!(made.warnings, [], "{label}");
        assert_eq!(text(&is, 0).trim(), reads, "{label}");
        draws_as(label, &is, &drawn_whole(VALUE));
        let editor = is.editor();
        assert_eq!(kept(&editor, &full), &old | &new, "{label}");

        let (was, now) = (font(&was, 0, b"F0"), font(&editor, 0, b"F0"));
        let says = |c: char| {
            let code = u32::from(code(c));
            (now.to_unicode_text(code), now.width_of(code))
        };
        for c in LINE.chars().chain(VALUE.chars()) {
            assert_eq!(
                says(c),
                (Some(c.to_string()), (advance(c), true)),
                "{label}"
            );
        }
        // And nothing is said of another.
        assert_eq!(says('\u{3B2}'), (None, (1000.0, false)), "{label}");
        let codes = now.to_unicode_codes(100).len() - was.to_unicode_codes(100).len();
        assert_eq!(codes, 3, "{label}");
        let set = editor.stream_bytes(ObjRef::new(9, 0)).expect("the set");
        let expected = cids(&format!("{LINE}{VALUE}"), code);
        assert_eq!(listed(&set), expected, "{label}");
    }
}

/// `page`, its font written into the page's resources and none of the document's
/// objects.
fn with_a_direct_font(page: &[u8]) -> Vec<u8> {
    let mut editor = open(page).editor();
    let font = editor.get(named(&editor, 0, b"F0")).expect("the font");
    let page = editor.page_ref(0).expect("the page");
    let mut resources = editor.page_resources(page).expect("its resources");
    let mut fonts = Dict::new();
    fonts.insert(editor.intern(b"F0"), font);
    resources.insert(editor.intern(b"Font"), Object::Dict(fonts));
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page is a dictionary");
    };
    dict.insert(editor.intern(b"Resources"), Object::Dict(resources));
    editor.put(page, Object::Dict(dict));
    editor.save(&WriteOptions::default())
}

/// **A font that cannot be given what a text needs is left as it is, and the next face
/// shows the text**: one no face at hand is the source of, or whose source is not to be
/// embedded or not to be cut; one with no code left; and one that is none of the
/// document's objects.
#[test]
fn a_font_that_gains_nothing_leaves_the_text_to_another() {
    const VALUE: &str = "c\u{3B1}d";
    let reads = LINE.replace("xyz", VALUE);
    let other = Face::covering("Other", LETTERS, 550).truetype();
    // Every code names a glyph the line shows.
    let taken = (0..=0xFFu8).map(|code| match char::from(code) {
        ' ' => "/space ".to_owned(),
        c if LINE.contains(c) => format!("/{c} "),
        _ => "/a ".to_owned(),
    });
    let taken = taken.collect::<String>();
    let taken = format!("/Encoding << /Type /Encoding /Differences [0 {taken}] >>");
    let of = |encoding: &str, full: &[u8]| {
        let font = simple("TrueType", encoding);
        page((&font, 32), ("FontFile2", ""), &cut(full))
    };
    let with = |bits: u16| face().with_fs_type(bits).truetype();
    let whole = with(0);
    let cases: [(&str, Vec<u8>, Vec<u8>, &str); 6] = [
        ("another face", of(WIN, &whole), other.clone(), "Other"),
        (
            "a face much like it",
            of(WIN, &whole),
            Face::covering("Like", LETTERS, 500).truetype(),
            "Like",
        ),
        // 9.9.1: not to be embedded, and to be embedded whole or not at all.
        ("a closed face", of(WIN, &with(2)), with(2), "Other"),
        ("an uncut face", of(WIN, &with(0x100)), with(0x100), "Gains"),
        ("no code left", of(&taken, &whole), whole.clone(), "Gains"),
        (
            "a font of the page's own",
            with_a_direct_font(&of(WIN, &whole)),
            whole.clone(),
            "Gains",
        ),
    ];
    for (label, page, at_hand, shows) in cases {
        let faces = [metrics(&at_hand), metrics(&other)];
        let (is, made) = edited(label, &page, VALUE, &faces);
        assert_eq!(made.warnings, [fallen(0, VALUE, shows)], "{label}");
        assert_eq!(text(&is, 0).trim(), reads, "{label}");
        let shows = match shows {
            "Other" => &other,
            _ => &at_hand,
        };
        let parts = [
            ("C0", 20.0, "a "),
            ("C1", 20.0 + along("a "), VALUE),
            ("C0", 20.0 + along("a xyz"), " b"),
        ];
        draws_as(label, &is, &drawn(&[("C0", &whole), ("C1", shows)], &parts));
        // The font as [`font_page`] numbers it, what embeds its program, and that.
        let written = &made.applied.written;
        let font = [4, 5, 6].map(|number| ObjRef::new(number, 0));
        assert!(
            !font.iter().any(|object| written.contains(object)),
            "{label}"
        );
    }
}

/// Liberation Sans in `/F0`, cut to what `lines` show: one page for each of them.
fn pages(lines: &[&str]) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", WHOLE));
    for line in lines {
        builder.add_page(700.0, 80.0, |page| page.text(b"F0", 20.0, 20.0, 30.0, line));
    }
    authored("pages of lines", builder.finish())
}

/// The numbers of the glyphs Liberation Sans has for `text`.
fn sans(text: &str) -> BTreeSet<u16> {
    tinker_pdf_font::glyphs_for(WHOLE, text)
}

/// **A font is given codes as long as it has any** that no text was typed with. What is
/// left of the text is shown in the next face that has it.
#[test]
fn a_font_is_given_codes_as_long_as_it_has_any() {
    // The codes of 28 control characters, tab, line feed and carriage return being none
    // of them, and the six more `WinAnsiEncoding` names nothing by.
    const LEFT: usize = 34;
    let letters: Vec<char> = ('\u{391}'..='\u{3A1}')
        .chain('\u{410}'..='\u{427}')
        .collect();
    let shows = |count: usize, warnings: &[FaceWarning]| {
        let value: String = letters.iter().take(count).collect();
        let label = format!("{count} new letters");
        let was = pages(&["It is {x}"]);
        let mut editor = was.editor();
        let page = read(&editor, 0);
        let values = [Placeholder::new("{x}", value.as_str())];
        let made = replace_placeholders(&mut editor, &page, &values, &[metrics(WHOLE)]);
        assert_eq!(made.expect("it is replaced").warnings, warnings, "{label}");
        let is = saved(&label, &editor);
        assert_eq!(text(&is, 0).trim(), format!("It is {value}"), "{label}");
        // As if it had been cut to all of them at once, what they are made of too.
        let given: String = letters.iter().take(count.min(LEFT)).collect();
        let all = &sans("It is {x}") | &sans(&given);
        let all = tinker_pdf_font::subset(WHOLE, &all).expect("the face is cut");
        let [kept, all] = [program(&is.editor(), 0, b"F0"), all]
            .map(|program| glyphs_kept(&program, WHOLE).expect("a cut of it"));
        assert_eq!(kept, all, "{label}");
        let own = shown(&is, 0)
            .iter()
            .filter(|glyph| glyph.font == b"F0")
            .count();
        assert_eq!(own, "It is ".len() + count.min(LEFT), "{label}");
    };
    shows(LEFT, &[]);
    let rest: String = letters[LEFT..].iter().collect();
    shows(letters.len(), &[fallen(0, &rest, "LiberationSans")]);
}

/// **What a font has gained is there for what comes after**: for another value of the
/// same list, and for one on another page of the same reading, which asks for nothing
/// that is there already.
#[test]
fn a_font_gains_a_glyph_once() {
    let was = pages(&["One {x} and {y}", "Then {x}"]);
    let mut editor = was.editor();
    let reader = Reader::new(&editor).expect("the document reads");
    let [first, second] = [0, 1].map(|index| reader.page(index).expect("the page reads"));
    let faces = [metrics(WHOLE)];
    let given = |editor: &DocumentEditor| -> Vec<(u32, String)> {
        let font = font(editor, 0, b"F0");
        let says = (1..32).map(|code| (code, font.text_of(code)));
        says.filter(|(_, says)| !says.contains(char::is_control))
            .collect()
    };
    let held = |editor: &DocumentEditor| {
        glyphs_kept(&program(editor, 0, b"F0"), WHOLE).expect("it is of the face")
    };
    let old = held(&editor);

    let values = [
        Placeholder::new("{x}", "\u{3B1}\u{3B2}k"),
        Placeholder::new("{y}", "k\u{3B2}\u{3B2}"),
    ];
    let made = replace_placeholders(&mut editor, &first, &values, &faces);
    assert_eq!(made.expect("they are replaced").warnings, []);
    let letters = |of: &[&str]| -> Vec<(u32, String)> {
        let each = (1..).zip(of);
        each.map(|(code, of)| (code, (*of).to_owned())).collect()
    };
    assert_eq!(given(&editor), letters(&["\u{3B1}", "\u{3B2}"]));
    assert_eq!(held(&editor), &old | &sans("k\u{3B1}\u{3B2}"));

    let values = [Placeholder::new("{x}", "k\u{3B1}\u{3B2}\u{3B3}")];
    let made = replace_placeholders(&mut editor, &second, &values, &faces);
    let made = made.expect("it is replaced");
    assert_eq!((made.count(0), &made.warnings[..]), (1, &[][..]));
    assert_eq!(given(&editor), letters(&["\u{3B1}", "\u{3B2}", "\u{3B3}"]));
    assert_eq!(held(&editor), &old | &sans("k\u{3B1}\u{3B2}\u{3B3}"));

    let is = saved("two edits", &editor);
    assert_eq!(
        text(&is, 0).trim(),
        "One \u{3B1}\u{3B2}k and k\u{3B2}\u{3B2}"
    );
    assert_eq!(text(&is, 1).trim(), "Then k\u{3B1}\u{3B2}\u{3B3}");

    // And where there is nothing left to gain, nothing of the font is written.
    let font = named(&editor, 1, b"F0");
    let page = read(&editor, 1);
    let values = [Placeholder::new("Then", "\u{3B2}")];
    let made = replace_placeholders(&mut editor, &page, &values, &faces);
    let made = made.expect("it is replaced");
    assert_eq!((made.count(0), &made.warnings[..]), (1, &[][..]));
    let page = editor.page_ref(1).expect("the page");
    let content = editor.page_contents(page);
    assert_eq!(made.applied.written, content);
    assert!(!content.contains(&font));
}

/// **A font gains what it lacks as the editor has it**, and not as the page was read: a
/// glyph that was added since is not added again, and one that was given another program
/// is another font.
#[test]
fn a_font_changed_since_it_was_read_is_taken_as_it_is() {
    const VALUE: &str = "k\u{3B1}";
    let was = pages(&["Say {x} here"]);
    let faces = [metrics(WHOLE)];
    let values = [Placeholder::new("{x}", VALUE)];
    let reads = format!("Say {VALUE} here");

    let mut editor = was.editor();
    let page = read(&editor, 0);
    let font = named(&editor, 0, b"F0");
    extend(&mut editor, font, WHOLE, &sans(VALUE)).expect("it is extended");
    let there = program(&editor, 0, b"F0");
    let made = replace_placeholders(&mut editor, &page, &values, &faces);
    assert_eq!(made.expect("it is replaced").warnings, []);
    assert_eq!(program(&editor, 0, b"F0"), there);
    assert_eq!(text(&saved("extended before", &editor), 0).trim(), reads);

    let mut editor = was.editor();
    let page = read(&editor, 0);
    let another = program(&editor, 0, b"F0");
    let Some(Object::Dict(dict)) = editor.get(font) else {
        panic!("a font is a dictionary");
    };
    let descriptor = dict.get_ref(editor.intern(b"FontDescriptor"));
    let descriptor = descriptor.expect("its descriptor");
    let Some(Object::Dict(mut dict)) = editor.get(descriptor) else {
        panic!("a descriptor is a dictionary");
    };
    let stream = editor.allocate();
    let mut entries = Dict::new();
    let length = i64::try_from(another.len()).expect("a length");
    entries.insert(editor.intern(b"Length1"), Object::Int(length));
    let data = another.clone();
    editor.put_stream(
        stream,
        StreamData {
            dict: entries,
            data,
        },
    );
    dict.insert(editor.intern(b"FontFile2"), Object::Ref(stream));
    editor.put(descriptor, Object::Dict(dict));
    let made = replace_placeholders(&mut editor, &page, &values, &faces);
    let made = made.expect("it is replaced");
    // The `k` has a code there, and no glyph.
    assert_eq!(made.warnings, [fallen(0, VALUE, "LiberationSans")]);
    assert_eq!(program(&editor, 0, b"F0"), another);
    assert_eq!(text(&saved("another program", &editor), 0).trim(), reads);
}

/// **A font that embeds a whole face says more of it without another at hand**: its
/// program is as it was, and what it has gained is what it says of the codes.
#[test]
fn a_font_that_embeds_a_whole_face_says_more_of_it() {
    // In the order it reads, and in the order it is drawn.
    const VALUE: [&str; 2] = [
        "\u{5E9}\u{5DC}\u{5D5}\u{5DD}",
        "\u{5DD}\u{5D5}\u{5DC}\u{5E9}",
    ];
    for font_of in ["F0", "C0"] {
        let mut builder = builder();
        builder.add_page(320.0, 80.0, |page| match font_of {
            "F0" => page.text(b"F0", 20.0, 20.0, 30.0, "Say {a name} here"),
            _ => assert!(page.glyphs(b"C0", 20.0, 20.0, 30.0, &in_glyphs("Say {a name} here"))),
        });
        let was = authored(font_of, builder.finish());
        let mut editor = was.editor();
        let page = read(&editor, 0);
        let values = [Placeholder::new("{a name}", VALUE[0])];
        let made = replace_placeholders(&mut editor, &page, &values, &[]);
        assert_eq!(made.expect("it is replaced").warnings, [], "{font_of}");
        let is = saved(font_of, &editor);
        assert_eq!(text(&is, 0).trim(), format!("Say {} here", VALUE[0]));
        let name = font_of.as_bytes();
        assert_eq!(
            program(&is.editor(), 0, name),
            program(&was.editor(), 0, name)
        );

        let along = |text: &str| -> f64 { text.chars().map(|c| width(&SANS, c) * 20.0).sum() };
        let mut builder = text_edit_support::builder();
        builder.add_page(320.0, 80.0, |page| {
            let rest = 20.0 + along("Say {a name}");
            for (x, text) in [
                (20.0, "Say "),
                (20.0 + along("Say "), VALUE[1]),
                (rest, " here"),
            ] {
                assert!(page.glyphs(b"C0", 20.0, x, 30.0, &in_glyphs(text)));
            }
        });
        draws_as(font_of, &is, &builder.finish());

        // Each of the letters by a code that says it, and how wide it is.
        let font = font(&is.editor(), 0, name);
        let codes = (0..=0xFFFF).filter(|code| VALUE[0].contains(&*font.text_of(*code)));
        let codes: Vec<u32> = codes
            .filter(|code| !font.text_of(*code).is_empty())
            .collect();
        assert_eq!(codes.len(), 4, "{font_of}");
        for code in codes {
            let says = font.text_of(code).chars().next().expect("a letter");
            let wide = width(&SANS, says) * 1000.0;
            assert_eq!(font.width_of(code), (wide, true), "{font_of}: {says}");
        }
    }
}

/// `face`, a TrueType program, with how far each of its glyphs moves a pen down a column,
/// and how far above it the pen is: `columns`, by their numbers.
fn with_columns(face: &[u8], columns: &[(u16, i16)]) -> Vec<u8> {
    let read = Sfnt::parse(face).expect("the face reads");
    let tables = [
        *b"OS/2", *b"cmap", *b"glyf", *b"head", *b"hhea", *b"hmtx", *b"loca", *b"maxp", *b"name",
        *b"post",
    ];
    let tables = tables.map(|tag| {
        let table = read.table(u32::from_be_bytes(tag)).expect("a table");
        (tag, table.to_vec())
    });
    // 1.1, no metrics of the whole, and as many of the glyphs as there are.
    let mut header = vec![0, 1, 0x10, 0];
    header.resize(34, 0);
    let count = u16::try_from(columns.len()).expect("a count");
    header.extend_from_slice(&count.to_be_bytes());
    let each = columns.iter().flat_map(|(advance, top)| {
        let [a, b] = advance.to_be_bytes();
        let [c, d] = top.to_be_bytes();
        [a, b, c, d]
    });
    let mut tables = tables.to_vec();
    tables.push((*b"vhea", header));
    tables.push((*b"vmtx", each.collect()));
    sfnt(0x0001_0000, tables)
}

/// **Down a column a font says how a glyph it gains goes on** (9.7.4.3), where the face
/// has that and it is not what the font says of any: the glyph hangs below the pen and
/// the next stands below it as the face has them.
#[test]
fn a_column_gains_glyphs_that_go_down_it() {
    const VALUE: &str = "cd";
    let plain = face().truetype();
    // Each of another height, hung lower the higher it is; `.notdef` first.
    let heights = |glyph: u16| {
        (
            700 + glyph * 31,
            40 + 7 * i16::try_from(glyph).expect("few"),
        )
    };
    let columns: Vec<(u16, i16)> = (0..=11).map(heights).collect();
    let tall = with_columns(&plain, &columns);
    // What a font says of a glyph it says nothing else of: how far the pen is above it,
    // and how far it moves.
    const USUAL: [f64; 2] = [880.0, 1000.0];
    let own = |c: char| {
        let glyph = face().glyph_of(c).expect("a glyph");
        let (advance, top) = heights(glyph);
        let height = face().glyphs[usize::from(glyph) - 1].height;
        [f64::from(height + top), f64::from(advance)]
    };
    type Goes<'g> = &'g dyn Fn(char) -> [f64; 2];
    let cases: [(&str, &[u8], Goes<'_>); 2] = [
        ("with metrics down a column", &tall, &own),
        ("with none", &plain, &|_| USUAL),
    ];
    for (label, whole, goes) in cases {
        let place = |document: &mut DocumentBuilder, shows: &[(char, f64, f64)]| {
            assert!(document.add_cid_font(b"C0", b"Gains", whole));
            document.add_page(400.0, 400.0, |page| {
                for (c, x, y) in shows {
                    let id = face().glyph_of(*c).expect("a glyph");
                    let text = c.to_string();
                    let glyphs = [Glyph { id, text: &text }];
                    assert!(page.glyphs(b"C0", 20.0, *x, *y, &glyphs));
                }
            });
        };
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_cid_font(b"C0", b"Gains", whole));
        builder.add_page(400.0, 400.0, |page| {
            let glyphs = LINE.char_indices().map(|(at, c)| Glyph {
                id: face().glyph_of(c).expect("a glyph"),
                text: &LINE[at..at + 1],
            });
            let glyphs: Vec<Glyph<'_>> = glyphs.collect();
            assert!(page.glyphs(b"C0", 20.0, 200.0, 360.0, &glyphs));
        });
        let bytes = down(&builder.finish());
        let mut editor = open(&bytes).editor();
        let page = read(&editor, 0);
        let made = replace(&mut editor, &page, VALUE, &[metrics(whole)]);
        assert_eq!(made.warnings, [], "{label}");
        let is = saved(label, &editor);
        assert_eq!(tight(&text(&is, 0)), "acdb", "{label}");

        // Where each hangs from the middle of its own width, and how far down.
        let usual = |c: char| [advance(c) / 2.0, USUAL[0]];
        let mut hangs = Vec::new();
        // A space of the face is a box as its letters are.
        for (at, c) in (0..).zip(LINE.chars()) {
            if !"xyz".contains(c) {
                hangs.push((c, usual(c), f64::from(at) * 20.0));
            }
        }
        let mut at = 2.0 * 20.0;
        for c in VALUE.chars() {
            let [above, goes_on] = goes(c);
            hangs.push((c, [advance(c) / 2.0, above], at));
            at += goes_on * 0.02;
        }
        let shows = hangs
            .into_iter()
            .map(|(c, [across, above], at)| (c, 200.0 - across * 0.02, 360.0 - at - above * 0.02));
        let shows: Vec<(char, f64, f64)> = shows.collect();
        let mut builder = DocumentBuilder::new();
        place(&mut builder, &shows);
        draws_as(label, &is, &builder.finish());

        // What is said of the new ones, and of no other.
        let font = font(&is.editor(), 0, b"C0");
        for c in "abcdxyz".chars() {
            let cid = u32::from(face().glyph_of(c).expect("a glyph"));
            let new = VALUE.contains(c);
            let says = goes(c) != USUAL && new;
            assert_eq!(font.has_vertical_metrics(cid), says, "{label}: {c}");
            let [above, goes_on] = if new { goes(c) } else { USUAL };
            let expected = (advance(c) / 2.0, above, -goes_on);
            let (across, up, on) = font.vertical_metrics(cid);
            let off = [across - expected.0, up - expected.1, on - expected.2];
            assert!(
                off.iter().all(|off| off.abs() <= 1.0),
                "{label}: {c} by {off:?}"
            );
        }
    }
}
