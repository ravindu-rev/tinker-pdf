//! Colour glyphs written into a PDF (`docs/design/colour-fonts.md`).
//!
//! `DocumentBuilder` writes a colour face as Type 3 fonts whose glyph
//! procedures the caller draws, and a run writer that places them where the
//! caller says and records each glyph's text; `tinker_pdf::colour_glyphs`
//! turns a face's colour tables into those procedures, and
//! `shaping::write_run` writes a run in a colour face through it. Every
//! assertion reads the written file back through this engine — its
//! structure, its text, where its glyphs stand and the pixels they paint —
//! against numbers the test computes from what it wrote: a layer's colour
//! from the palette and simple alpha compositing, a transformed shape's
//! place from the matrix (ruling 13). The faces are synthesised
//! (`epub_support::typeface`), their colour tables written here field by
//! field from the OpenType chapters' layouts.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod colour_support;
mod epub_support;
mod pdfa_support;
mod written_support;

use colour_support::{
    cbdt_tables, colr_v0, colr_v1, cpal, f2dot14, gzip, line, rgb_png, rgb_tiff, rgba_png,
    sbix_table, svg_table, CbdtEntry, Line, SbixRecord, PAD, REFLECT, REPEAT, V1,
};

use epub_support::typeface::{Colour, Face};
use tinker_pdf::colour_glyphs::{
    write_texts, ColourFace, ColourProgram, ColourText, ColourWarning, StrikeChoice,
};
use tinker_pdf::shaping::{write_run, Run};
use tinker_pdf::{Bitmap, Document, FontKind, RenderOptions};
use tinker_pdf_cos::build::{ColourGlyph, DocumentBuilder, Glyph, PlacedGlyph};
use tinker_pdf_cos::{CosDocument, Dict, ObjRef, Object};
use tinker_pdf_font::{PaletteChoice, Sfnt};
use tinker_pdf_shape::bidi::BaseDirection;
use tinker_pdf_shape::Shaper;

/// The face's em: a TrueType face's usual 2048, so each glyph's form maps its
/// units into the font's glyph space by a `/Matrix` that is not the identity.
const EM: u16 = 2048;

/// The render's pixels per point.
const SCALE: f64 = 2.0;

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write
/// (`docs/design/validate-on-save.md`), every profile it claims with it.
#[track_caller]
fn built(label: &str, builder: DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `r g b rg x y w h re f`: a rectangle `[x0 y0 x1 y1]` in font units, filled
/// in a colour given in eight-bit components.
fn rectangle(colour: [u8; 3], rect: [f64; 4]) -> Vec<u8> {
    let [r, g, b] = colour.map(|c| f64::from(c) / 255.0);
    format!(
        "{r} {g} {b} rg {} {} {} {} re f\n",
        rect[0],
        rect[1],
        rect[2] - rect[0],
        rect[3] - rect[1]
    )
    .into_bytes()
}

/// One glyph to register: its id, its colour and its rectangle in font units,
/// a full em wide.
struct Rect {
    id: u16,
    colour: [u8; 3],
    rect: [f64; 4],
}

impl Rect {
    fn register(&self, builder: &mut DocumentBuilder, font: &[u8]) {
        let content = rectangle(self.colour, self.rect);
        assert!(
            builder.add_colour_glyph(
                font,
                &ColourGlyph {
                    id: self.id,
                    advance: f64::from(EM),
                    bbox: self.rect,
                    content: &content,
                },
            ),
            "glyph {} registers",
            self.id
        );
    }
}

/// Glyph 1, a red rectangle from a tenth of the em to eight tenths and up
/// seven; glyph 2, a green one inset a fifth and a tenth; glyph 3, a blue
/// square filling the em.
const RECTS: [Rect; 3] = [
    Rect {
        id: 1,
        colour: [255, 0, 0],
        rect: [205.0, 0.0, 1638.0, 1434.0],
    },
    Rect {
        id: 2,
        colour: [0, 255, 0],
        rect: [410.0, 205.0, 1434.0, 1229.0],
    },
    Rect {
        id: 3,
        colour: [0, 0, 255],
        rect: [0.0, 0.0, 2048.0, 2048.0],
    },
];

/// Where a font unit lands on the page: a glyph placed at `x` along a run at
/// `size` points whose matrix puts its origin at `origin`.
fn on_page(origin: (f64, f64), x: f64, size: f64, unit: [f64; 2]) -> (f64, f64) {
    let em = f64::from(EM);
    (
        origin.0 + x + unit[0] / em * size,
        origin.1 + unit[1] / em * size,
    )
}

/// The pixel a page point falls in, on a page `height` points tall.
fn pixel(bitmap: &Bitmap, point: (f64, f64), height: f64) -> [u8; 3] {
    let x = (point.0 * SCALE) as usize;
    let y = ((height - point.1) * SCALE) as usize;
    let at = y * bitmap.stride + x * bitmap.components();
    let p = &bitmap.data[at..at + 3];
    [p[0], p[1], p[2]]
}

/// Whether two colours are within `tolerance` of 255 in every component —
/// FT-06.1's two levels for a fill.
fn close(got: [u8; 3], want: [u8; 3], tolerance: u8) -> bool {
    got.iter()
        .zip(want)
        .all(|(&got, want)| got.abs_diff(want) <= tolerance)
}

/// The run [`three_glyph_document`] writes: glyph 1 standing for `A`, glyph 2
/// for `B` and glyph 3 for the two letters of a ligature, at positions that
/// are not their advances, so a run that let the advances place them would
/// put them elsewhere.
const PLACED: [(u16, &str, f64); 3] = [(1, "A", 0.0), (2, "B", 30.0), (3, "fi", 70.0)];

/// The run's size and its origin on a 200 by 100 page.
const SIZE: f64 = 20.0;
const ORIGIN: (f64, f64) = (30.0, 40.0);

/// One page, one colour face with [`RECTS`]' glyphs, and [`PLACED`] as one run.
fn three_glyph_document(builder: &mut DocumentBuilder) -> Vec<u8> {
    let mut builder = std::mem::take(builder);
    assert!(builder.add_colour_font(b"C0", b"FixtureColour", EM));
    for rect in &RECTS {
        rect.register(&mut builder, b"C0");
    }
    let glyphs: Vec<PlacedGlyph<'_>> = PLACED
        .iter()
        .map(|&(id, text, x)| PlacedGlyph {
            glyph: Glyph { id, text },
            x,
            rise: 0.0,
        })
        .collect();
    let mut content = Vec::new();
    assert!(builder.colour_glyph_run(
        &mut content,
        b"C0",
        SIZE,
        [1.0, 0.0, 0.0, 1.0, ORIGIN.0, ORIGIN.1],
        &glyphs
    ));
    builder.add_page(200.0, 100.0, |page| page.raw(&content));
    built("a run of three colour glyphs", builder)
}

/// The characters of a page's text that are not white space, with where each
/// starts.
fn inked_chars(document: &Document) -> Vec<(String, (f64, f64))> {
    let page = document.page(0).expect("a page");
    let text = page.text();
    text.lines()
        .iter()
        .flat_map(|line| line.chars.iter())
        .filter(|c| !c.text.trim().is_empty())
        .map(|c| (c.text.clone(), c.origin))
        .collect()
}

/// **FT-06.10's exit.** Rectangles drawn by three glyph procedures, written as
/// one run, read back: each glyph's text extracts at the position the run put
/// it, and its pixels are its colour there, with white between the glyphs.
#[test]
fn a_colour_glyph_run_round_trips_its_text_and_positions() {
    let bytes = three_glyph_document(&mut DocumentBuilder::new());
    let document = Document::open(bytes).expect("the written document opens");

    let chars = inked_chars(&document);
    assert_eq!(chars.len(), 3, "{chars:?}");
    for ((text, origin), &(_, want, x)) in chars.iter().zip(&PLACED) {
        assert_eq!(text, want);
        assert!(
            (origin.0 - (ORIGIN.0 + x)).abs() < 1e-3 && (origin.1 - ORIGIN.1).abs() < 1e-3,
            "{want} starts at {origin:?}, placed at {}",
            ORIGIN.0 + x
        );
    }
    let page = document.page(0).expect("a page");
    let plain: String = page
        .text()
        .plain_text()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert_eq!(plain, "ABfi");
    let found = page.text().search("fi");
    assert_eq!(found.len(), 1, "the ligature's text is found: {found:?}");

    let bitmap = page.render(&RenderOptions {
        scale: SCALE,
        ..RenderOptions::default()
    });
    for (rect, &(_, _, x)) in RECTS.iter().zip(&PLACED) {
        let middle = [
            (rect.rect[0] + rect.rect[2]) / 2.0,
            (rect.rect[1] + rect.rect[3]) / 2.0,
        ];
        let got = pixel(&bitmap, on_page(ORIGIN, x, SIZE, middle), 100.0);
        assert!(
            close(got, rect.colour, 2),
            "glyph {} paints {got:?} at its middle, not {:?}",
            rect.id,
            rect.colour
        );
    }
    // Between the first glyph's right edge and the second's left one, and
    // above the third: the page.
    for point in [(52.0, 47.0), (110.0, 75.0), (10.0, 10.0)] {
        let got = pixel(&bitmap, point, 100.0);
        assert!(close(got, [255, 255, 255], 2), "{point:?} is {got:?}");
    }
}

/// An entry of a dictionary, resolved.
fn entry(cos: &CosDocument, dict: &Dict, key: &[u8]) -> Object {
    (*cos.resolve_key(dict, cos.intern(key))).clone()
}

/// The numbers of an array entry.
fn numbers(cos: &CosDocument, dict: &Dict, key: &[u8]) -> Vec<f64> {
    entry(cos, dict, key)
        .as_array()
        .unwrap_or_default()
        .iter()
        .filter_map(Object::as_number)
        .collect()
}

/// A name's bytes.
fn name(cos: &CosDocument, object: &Object) -> Vec<u8> {
    object
        .as_name()
        .and_then(|name| cos.name_bytes(name))
        .map(|bytes| bytes.to_vec())
        .unwrap_or_default()
}

/// The Type 3 fonts a written document carries, by reference, sorted by the
/// resource name they answer to.
fn type3_fonts(bytes: &[u8]) -> Vec<(String, ObjRef)> {
    let document = Document::open(bytes.to_vec()).expect("opens");
    let mut fonts: Vec<(String, ObjRef)> = document
        .fonts()
        .into_iter()
        .filter(|font| font.kind == FontKind::Type3)
        .map(|font| {
            (
                font.resource_names.first().cloned().unwrap_or_default(),
                font.reference.expect("written indirectly"),
            )
        })
        .collect();
    fonts.sort();
    fonts
}

/// What one written Type 3 font says, read field by field.
struct WrittenFont {
    matrix: Vec<f64>,
    first: i64,
    last: i64,
    widths: Vec<f64>,
    /// `/Differences` as codes and glyph names.
    names: Vec<(i64, Vec<u8>)>,
    /// Each `/CharProcs` entry's name and decoded procedure.
    procedures: Vec<(Vec<u8>, Vec<u8>)>,
    /// Each form of `/Resources /XObject`: its name and dictionary.
    forms: Vec<(Vec<u8>, Dict)>,
    font_box: Vec<f64>,
    to_unicode: Option<Vec<u8>>,
    descriptor_flags: Option<i64>,
}

fn written_font(cos: &CosDocument, reference: ObjRef) -> WrittenFont {
    let object = cos.get(reference).expect("the font resolves");
    let dict = object.as_dict().expect("a font dictionary").clone();
    assert_eq!(name(cos, &entry(cos, &dict, b"Subtype")), b"Type3");
    let encoding = entry(cos, &dict, b"Encoding");
    let differences = encoding
        .as_dict()
        .map(|encoding| entry(cos, encoding, b"Differences"))
        .unwrap_or(Object::Null);
    let mut names = Vec::new();
    let mut code = 0i64;
    for item in differences.as_array().unwrap_or_default() {
        match item {
            Object::Int(value) => code = *value,
            other => {
                names.push((code, name(cos, other)));
                code += 1;
            }
        }
    }
    let procedures = entry(cos, &dict, b"CharProcs")
        .as_dict()
        .map(|procs| {
            procs
                .entries()
                .iter()
                .map(|(key, value)| {
                    let bytes = cos.name_bytes(*key).map(|b| b.to_vec()).unwrap_or_default();
                    let stream = value.as_objref().expect("an indirect procedure");
                    (bytes, cos.stream_decoded(stream).expect("decodes"))
                })
                .collect()
        })
        .unwrap_or_default();
    let resources = entry(cos, &dict, b"Resources");
    let forms = resources
        .as_dict()
        .map(|resources| entry(cos, resources, b"XObject"))
        .and_then(|xobjects| xobjects.as_dict().cloned())
        .map(|xobjects| {
            xobjects
                .entries()
                .iter()
                .map(|(key, value)| {
                    let bytes = cos.name_bytes(*key).map(|b| b.to_vec()).unwrap_or_default();
                    let form = cos.resolve(value);
                    let stream = form.as_stream().expect("a form is a stream");
                    (bytes, stream.dict.clone())
                })
                .collect()
        })
        .unwrap_or_default();
    let to_unicode = dict
        .get_ref(cos.intern(b"ToUnicode"))
        .map(|stream| cos.stream_decoded(stream).expect("decodes"));
    let descriptor = entry(cos, &dict, b"FontDescriptor");
    WrittenFont {
        matrix: numbers(cos, &dict, b"FontMatrix"),
        first: dict.get_int(cos.intern(b"FirstChar")).unwrap_or(-1),
        last: dict.get_int(cos.intern(b"LastChar")).unwrap_or(-1),
        widths: numbers(cos, &dict, b"Widths"),
        names,
        procedures,
        forms,
        font_box: numbers(cos, &dict, b"FontBBox"),
        to_unicode,
        descriptor_flags: descriptor
            .as_dict()
            .and_then(|d| d.get_int(cos.intern(b"Flags"))),
    }
}

/// **FT-06.10's exit.** The written colour font is clean to the strict
/// validator, and is the object the design settles: a Type 3 font at a
/// thousandth, one procedure per code its `/Differences` names, each
/// beginning with the width `/Widths` states and drawing its glyph's form, an
/// isolated transparency group under the matrix that takes the face's 2048
/// units into the font's thousand, its text in a one-byte `/ToUnicode`.
#[test]
fn the_written_colour_font_is_structurally_clean() {
    let bytes = three_glyph_document(&mut DocumentBuilder::new());
    let document = Document::open(bytes.clone()).expect("opens");
    assert!(document.validate().is_empty(), "{:?}", document.validate());

    let fonts = type3_fonts(&bytes);
    assert_eq!(fonts.len(), 1, "{fonts:?}");
    assert_eq!(fonts[0].0, "C0");
    let cos = CosDocument::open(bytes).expect("opens");
    let font = written_font(&cos, fonts[0].1);
    assert_eq!(font.matrix, [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]);
    assert_eq!((font.first, font.last), (0, 2));
    assert_eq!(font.widths, [1000.0, 1000.0, 1000.0], "a full em each");
    assert_eq!(
        font.names,
        vec![
            (0, b"g1".to_vec()),
            (1, b"g2".to_vec()),
            (2, b"g3".to_vec())
        ]
    );
    assert_eq!(font.procedures.len(), 3);
    for (glyph, procedure) in &font.procedures {
        let text = String::from_utf8_lossy(procedure);
        assert!(
            text.starts_with("1000 0 d0\n"),
            "{glyph:?} begins with its width: {text}"
        );
        assert!(
            text.contains(&format!("/C0.{} Do", String::from_utf8_lossy(glyph))),
            "{glyph:?} draws its form: {text}"
        );
    }
    assert_eq!(font.forms.len(), 3);
    // Each form is named document-wide, the face's name and the glyph's, in
    // its font's `/Resources`, where Table 121 (9.6.5) has a reader, this
    // engine among them, look for a procedure's names; the page that shows
    // the text names none of them.
    let page = &tinker_pdf_cos::pages::collect(&cos)[0];
    let page = cos.get(page.reference).expect("the page resolves");
    let page_resources = entry(&cos, page.as_dict().expect("a page"), b"Resources");
    let page_xobjects = page_resources
        .as_dict()
        .map(|resources| entry(&cos, resources, b"XObject"))
        .and_then(|xobjects| xobjects.as_dict().cloned());
    let font_dict = cos.get(fonts[0].1).expect("the font resolves");
    let font_resources = entry(&cos, font_dict.as_dict().expect("a font"), b"Resources");
    let font_xobjects = font_resources
        .as_dict()
        .map(|resources| entry(&cos, resources, b"XObject"))
        .and_then(|xobjects| xobjects.as_dict().cloned())
        .expect("the font names its forms");
    for id in 1..=3 {
        let key = cos.intern(format!("C0.g{id}").as_bytes());
        assert!(
            font_xobjects.get_ref(key).is_some(),
            "the font names glyph {id}'s form"
        );
        assert!(
            page_xobjects
                .as_ref()
                .and_then(|xobjects| xobjects.get_ref(key))
                .is_none(),
            "the page leaves glyph {id}'s form to its font"
        );
    }
    for (glyph, form) in &font.forms {
        let group = entry(&cos, form, b"Group");
        let group = group.as_dict().expect("a transparency group");
        assert_eq!(name(&cos, &entry(&cos, group, b"S")), b"Transparency");
        assert_eq!(entry(&cos, group, b"I").as_bool(), Some(true), "{glyph:?}");
        assert!(group.get(cos.intern(b"K")).is_none(), "not knockout");
        let matrix = numbers(&cos, form, b"Matrix");
        assert_eq!(matrix.len(), 6);
        assert!((matrix[0] - 1000.0 / 2048.0).abs() < 1e-6, "{matrix:?}");
        assert!((matrix[3] - 1000.0 / 2048.0).abs() < 1e-6, "{matrix:?}");
    }
    // The union of the three boxes, in the font's glyph space.
    let scale = 1000.0 / 2048.0;
    let expected = [0.0, 0.0, 2048.0 * scale, 2048.0 * scale];
    for (got, want) in font.font_box.iter().zip(expected) {
        assert!((got - want).abs() < 1e-3, "{:?}", font.font_box);
    }
    let cmap = String::from_utf8(font.to_unicode.expect("a /ToUnicode")).expect("text");
    assert!(cmap.contains("<00> <FF>"), "{cmap}");
    for line in ["<00> <0041>", "<01> <0042>", "<02> <00660069>"] {
        assert!(cmap.contains(line), "{line} in {cmap}");
    }
    assert_eq!(font.descriptor_flags, Some(4), "symbolic");
}

/// Under a profile that admits no transparency (ISO 19005-1 6.4), the
/// glyph's form carries no `/Group`, which draws the same picture wherever
/// the text's alpha is one; nothing is refused.
#[test]
fn under_a_profile_without_transparency_a_glyphs_form_is_plain() {
    let mut builder = DocumentBuilder::archival(tinker_pdf_cos::ArchivalProfile {
        part: tinker_pdf_cos::ArchivalPart::One,
        level: Some(tinker_pdf_cos::ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: tinker_pdf_cos::DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    let bytes = three_glyph_document(&mut builder);
    let fonts = type3_fonts(&bytes);
    let cos = CosDocument::open(bytes).expect("opens");
    let font = written_font(&cos, fonts[0].1);
    assert_eq!(font.forms.len(), 3);
    for (glyph, form) in &font.forms {
        assert!(
            form.get(cos.intern(b"Group")).is_none(),
            "{glyph:?} has no group"
        );
    }
}

/// The first glyph of [`many_glyph_document`]'s run: glyph `n` stands for
/// one ideograph each, so the extracted text says which glyph drew it.
fn ideograph(n: u16) -> String {
    char::from_u32(0x4E00 + u32::from(n))
        .expect("an ideograph")
        .to_string()
}

/// Three hundred glyphs, each a small square, drawn as one run: more than the
/// 255 codes one Type 3 font gives, so the run spills into a second font.
fn many_glyph_document() -> (Vec<u8>, Vec<u8>) {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_colour_font(b"C0", b"FixtureColour", EM));
    for id in 1..=300u16 {
        let shade = u8::try_from(id % 200).expect("under 200");
        let content = rectangle([shade, 0, 255 - shade], [256.0, 256.0, 768.0, 768.0]);
        assert!(builder.add_colour_glyph(
            b"C0",
            &ColourGlyph {
                id,
                advance: 1024.0,
                bbox: [256.0, 256.0, 768.0, 768.0],
                content: &content,
            },
        ));
    }
    let texts: Vec<String> = (1..=300u16).map(ideograph).collect();
    let glyphs: Vec<PlacedGlyph<'_>> = (1..=300u16)
        .zip(&texts)
        .map(|(id, text)| PlacedGlyph {
            glyph: Glyph { id, text },
            // Half an em at four points apart: each glyph at its advance.
            x: f64::from(id - 1) * 2.0,
            rise: 0.0,
        })
        .collect();
    let mut content = Vec::new();
    assert!(builder.colour_glyph_run(
        &mut content,
        b"C0",
        4.0,
        [1.0, 0.0, 0.0, 1.0, 10.0, 50.0],
        &glyphs
    ));
    builder.add_page(620.0, 100.0, |page| page.raw(&content));
    (built("a run of many colour glyphs", builder), content)
}

/// **FT-06.10's exit.** A run of three hundred glyphs spills from the face's
/// first Type 3 font into a second as its 256th glyph needs a code, selects
/// it with `Tf` there, and still extracts every glyph's text, in order, at
/// its position.
#[test]
fn a_run_longer_than_one_fonts_codes_spills_and_round_trips() {
    let (bytes, content) = many_glyph_document();
    let content = String::from_utf8(content).expect("the run is text");
    assert_eq!(content.matches("/C0 4 Tf").count(), 1, "{content}");
    assert_eq!(content.matches("/C0.1 4 Tf").count(), 1, "{content}");
    // Code 32 is given to no glyph.
    assert!(!content.contains("<20>"), "{content}");

    let fonts = type3_fonts(&bytes);
    assert_eq!(
        fonts
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["C0", "C0.1"]
    );
    let cos = CosDocument::open(bytes.clone()).expect("opens");
    let first = written_font(&cos, fonts[0].1);
    let second = written_font(&cos, fonts[1].1);
    assert_eq!(first.procedures.len(), 255);
    assert_eq!(second.procedures.len(), 45);
    // 0 to 31, then 33 to 255: a width of 0 stands at 32.
    assert_eq!((first.first, first.last), (0, 255));
    assert_eq!(first.widths.len(), 256);
    assert_eq!(first.widths[32], 0.0);
    assert!(first.names.iter().all(|(code, _)| *code != 32));
    // Forty-five codes more: 0 to 31 and 33 to 45.
    assert_eq!((second.first, second.last), (0, 45));
    assert_eq!(second.widths.len(), 46);

    let document = Document::open(bytes).expect("opens");
    assert!(document.validate().is_empty(), "{:?}", document.validate());
    let chars = inked_chars(&document);
    assert_eq!(chars.len(), 300);
    for (n, (text, origin)) in (1..=300u16).zip(&chars) {
        assert_eq!(*text, ideograph(n), "glyph {n}'s text");
        let x = 10.0 + f64::from(n - 1) * 2.0;
        assert!(
            (origin.0 - x).abs() < 1e-3 && (origin.1 - 50.0).abs() < 1e-3,
            "glyph {n} starts at {origin:?}, placed at {x}"
        );
    }
}

/// A glyph that draws nothing — a space — is its width alone: no form, and
/// no mark in the font's box; the glyph after it still lands where placed.
#[test]
fn a_glyph_that_draws_nothing_is_its_width_alone() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_colour_font(b"C0", b"FixtureColour", EM));
    RECTS[0].register(&mut builder, b"C0");
    assert!(builder.add_colour_glyph(
        b"C0",
        &ColourGlyph {
            id: 9,
            advance: 512.0,
            bbox: [0.0; 4],
            content: b"",
        },
    ));
    let glyphs = [
        PlacedGlyph {
            glyph: Glyph { id: 9, text: " " },
            x: 0.0,
            rise: 0.0,
        },
        PlacedGlyph {
            glyph: Glyph { id: 1, text: "A" },
            x: 5.0,
            rise: 0.0,
        },
    ];
    let mut content = Vec::new();
    assert!(builder.colour_glyph_run(
        &mut content,
        b"C0",
        SIZE,
        [1.0, 0.0, 0.0, 1.0, ORIGIN.0, ORIGIN.1],
        &glyphs
    ));
    builder.add_page(200.0, 100.0, |page| page.raw(&content));
    let bytes = built("a glyph that draws nothing", builder);

    let fonts = type3_fonts(&bytes);
    let cos = CosDocument::open(bytes.clone()).expect("opens");
    let font = written_font(&cos, fonts[0].1);
    assert_eq!(font.forms.len(), 1, "only the marking glyph has a form");
    let space = font
        .procedures
        .iter()
        .find(|(name, _)| name == b"g9")
        .expect("the space's procedure");
    assert_eq!(String::from_utf8_lossy(&space.1), "250 0 d0\n");
    // The box is the rectangle's alone, in thousandths.
    let scale = 1000.0 / 2048.0;
    for (got, want) in font.font_box.iter().zip(RECTS[0].rect.map(|v| v * scale)) {
        assert!((got - want).abs() < 1e-3, "{:?}", font.font_box);
    }
    let document = Document::open(bytes).expect("opens");
    let chars = inked_chars(&document);
    assert_eq!(chars.len(), 1, "{chars:?}");
    assert!((chars[0].1 .0 - (ORIGIN.0 + 5.0)).abs() < 1e-3, "{chars:?}");
}

/// `/ToUnicode` is one function of the code: a glyph drawn first with no
/// text and then with two different texts stands for the first text it was
/// given, wherever it is drawn.
#[test]
fn the_first_text_a_glyph_is_drawn_with_stands() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_colour_font(b"C0", b"FixtureColour", EM));
    RECTS[2].register(&mut builder, b"C0");
    let mut content = Vec::new();
    for (line, text) in ["", "Q", "R"].into_iter().enumerate() {
        let glyphs = [PlacedGlyph {
            glyph: Glyph { id: 3, text },
            x: 0.0,
            rise: 0.0,
        }];
        let y = 80.0 - 25.0 * line as f64;
        assert!(builder.colour_glyph_run(
            &mut content,
            b"C0",
            SIZE,
            [1.0, 0.0, 0.0, 1.0, 20.0, y],
            &glyphs
        ));
    }
    builder.add_page(200.0, 100.0, |page| page.raw(&content));
    let document = Document::open(built("a glyph drawn with two texts", builder)).expect("opens");
    let chars = inked_chars(&document);
    assert_eq!(chars.len(), 3, "{chars:?}");
    assert!(chars.iter().all(|(text, _)| text == "Q"), "{chars:?}");
}

/// A glyph off the baseline is drawn there through `Ts`, which the run resets
/// before it ends, and extracts where it was placed.
#[test]
fn a_glyph_off_the_baseline_is_drawn_and_read_there() {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_colour_font(b"C0", b"FixtureColour", EM));
    RECTS[2].register(&mut builder, b"C0");
    let glyphs = [
        PlacedGlyph {
            glyph: Glyph { id: 3, text: "x" },
            x: 0.0,
            rise: 0.0,
        },
        PlacedGlyph {
            glyph: Glyph { id: 3, text: "x" },
            x: 30.0,
            rise: 15.0,
        },
    ];
    let mut content = Vec::new();
    assert!(builder.colour_glyph_run(
        &mut content,
        b"C0",
        SIZE,
        [1.0, 0.0, 0.0, 1.0, ORIGIN.0, ORIGIN.1],
        &glyphs
    ));
    let text = String::from_utf8(content.clone()).expect("text");
    assert!(text.contains("15 Ts"), "{text}");
    assert!(text.trim_end().ends_with("0 Ts\nET"), "{text}");
    builder.add_page(200.0, 100.0, |page| page.raw(&content));
    let document = Document::open(built("a glyph off the baseline", builder)).expect("opens");
    let page = document.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions {
        scale: SCALE,
        ..RenderOptions::default()
    });
    // The raised square's middle, and where it would have been unraised.
    let raised = on_page(ORIGIN, 30.0, SIZE, [1024.0, 1024.0]);
    let raised = (raised.0, raised.1 + 15.0);
    assert!(close(pixel(&bitmap, raised, 100.0), [0, 0, 255], 2));
    let unraised = on_page(ORIGIN, 30.0, SIZE, [1024.0, 256.0]);
    assert!(close(pixel(&bitmap, unraised, 100.0), [255, 255, 255], 2));
}

/// What a run cannot write it refuses, having written nothing; what a face
/// cannot register it refuses, registering nothing.
#[test]
fn a_colour_run_refuses_what_it_cannot_write() {
    let mut builder = DocumentBuilder::new();
    assert!(
        !builder.add_colour_font(b"C0", b"FixtureColour", 0),
        "an em of nothing"
    );
    assert!(
        !builder.add_colour_font(b"", b"FixtureColour", EM),
        "no resource"
    );
    assert!(!builder.add_colour_font(b"C0", b"", EM), "no name");
    assert!(builder.add_colour_font(b"C0", b"FixtureColour", EM));
    assert!(
        !builder.add_colour_font(b"C0", b"Other", EM),
        "a name already a font"
    );
    assert!(builder.add_base_font(b"F1", b"Helvetica"));
    assert!(
        !builder.add_colour_font(b"F1", b"FixtureColour", EM),
        "a name already a font"
    );

    RECTS[0].register(&mut builder, b"C0");
    assert!(builder.has_colour_glyph(b"C0", 1));
    assert!(!builder.has_colour_glyph(b"C0", 2));
    assert!(!builder.has_colour_glyph(b"F1", 1));
    let glyph = |id, content: &'static [u8], bbox, advance| ColourGlyph {
        id,
        advance,
        bbox,
        content,
    };
    let fill: &[u8] = b"0 0 1 1 re f\n";
    let unit = [0.0, 0.0, 1.0, 1.0];
    assert!(
        !builder.add_colour_glyph(b"C0", &glyph(1, fill, unit, 1.0)),
        "twice"
    );
    assert!(
        !builder.add_colour_glyph(b"F1", &glyph(2, fill, unit, 1.0)),
        "no face"
    );
    assert!(
        !builder.add_colour_glyph(b"C0", &glyph(2, fill, [0.0; 4], 1.0)),
        "no area"
    );
    assert!(!builder.add_colour_glyph(b"C0", &glyph(2, fill, [0.0, 0.0, f64::NAN, 1.0], 1.0)));
    assert!(
        !builder.add_colour_glyph(b"C0", &glyph(2, fill, unit, f64::INFINITY)),
        "no advance"
    );
    assert!(
        !builder.has_colour_glyph(b"C0", 2),
        "nothing was registered"
    );

    let placed = |id| PlacedGlyph {
        glyph: Glyph { id, text: "A" },
        x: 0.0,
        rise: 0.0,
    };
    let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut out = Vec::new();
    assert!(
        !builder.colour_glyph_run(&mut out, b"C0", 10.0, identity, &[placed(1), placed(2)]),
        "glyph 2 has no procedure"
    );
    assert!(
        !builder.colour_glyph_run(&mut out, b"F1", 10.0, identity, &[placed(1)]),
        "no colour face"
    );
    assert!(
        !builder.colour_glyph_run(&mut out, b"C9", 10.0, identity, &[placed(1)]),
        "no font at all"
    );
    assert!(
        !builder.colour_glyph_run(&mut out, b"C0", 10.0, identity, &[]),
        "no glyphs"
    );
    for size in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            !builder.colour_glyph_run(&mut out, b"C0", size, identity, &[placed(1)]),
            "size {size}"
        );
    }
    assert!(!builder.colour_glyph_run(
        &mut out,
        b"C0",
        10.0,
        [1.0, 0.0, 0.0, f64::NAN, 0.0, 0.0],
        &[placed(1)]
    ));
    let mut off = placed(1);
    off.x = f64::NAN;
    assert!(!builder.colour_glyph_run(&mut out, b"C0", 10.0, identity, &[off]));
    off.x = 0.0;
    off.rise = f64::INFINITY;
    assert!(!builder.colour_glyph_run(&mut out, b"C0", 10.0, identity, &[off]));
    assert!(out.is_empty(), "a refused run writes nothing: {out:?}");

    // A refused run gave no code: the next run's first glyph takes code 0.
    assert!(builder.colour_glyph_run(&mut out, b"C0", 10.0, identity, &[placed(1)]));
    let text = String::from_utf8(out).expect("text");
    assert!(text.contains("[<00>] TJ"), "{text}");
}

// ---- COLR version 0, through `shaping::write_run` --------------------------

/// The palette index that is no index: the text's own colour.
const FOREGROUND: u16 = 0xFFFF;

/// Half an alpha: 128 of 255.
const HALF: u8 = 128;

/// A face covering `A` and `B` at a thousand units, each a full em wide:
/// `A` the colour glyph of three layers — a red em, a half-transparent blue
/// square over its middle, and a bar in the text's colour down the centre —
/// and `B` a plain box, which no table describes. Palette 1 gives the same
/// layers yellow and cyan.
fn layered_face() -> Face {
    let base = Face::new("Fixture Colour", "AB").with_advance(1000);
    let em = base.colour_glyph(0);
    let square = base.colour_glyph(1);
    let bar = base.colour_glyph(2);
    let a = base.glyph_of('A').expect("A is covered");
    base.with_colour(Colour {
        rectangles: vec![
            [0, 0, 1000, 1000],
            [250, 250, 750, 750],
            [400, 100, 600, 900],
        ],
        colr: colr_v0(&[(a, vec![(em, 0), (square, 1), (bar, FOREGROUND)])]),
        cpal: cpal(&[
            vec![[255, 0, 0, 255], [0, 0, 255, HALF]],
            vec![[255, 255, 0, 255], [0, 255, 255, HALF]],
        ]),
        ..Colour::default()
    })
}

/// The run [`colour_document`] writes: 50 points to the em, its origin at
/// (20, 20) on a 200 by 100 page, in a text colour of `0 0.5 0`.
const RUN_SIZE: f64 = 50.0;
const RUN_ORIGIN: (f64, f64) = (20.0, 20.0);
const TEXT_GREEN: [u8; 3] = [0, 128, 0];

/// `text` in `face`, written through `shaping::write_run` as a colour run in
/// `palette`, under `builder`, on a page 900 by 100; what the face warned,
/// and the document.
fn colour_document(
    face: &Face,
    text: &str,
    palette: PaletteChoice,
    mut builder: DocumentBuilder,
) -> (Vec<u8>, Vec<ColourWarning>) {
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("the fixture face is a valid sfnt");
    let colour = ColourFace::new(&sfnt, palette);
    assert!(colour.has_colour());
    assert!(colour.register(&mut builder, b"C0", b"FixtureColour"));
    let mut content = b"0 0.5 0 rg\n".to_vec();
    assert!(write_run(
        &mut builder,
        &mut content,
        &Run {
            font: b"C0",
            shaper: Shaper::new(&sfnt),
            size: RUN_SIZE,
            matrix: [1.0, 0.0, 0.0, 1.0, RUN_ORIGIN.0, RUN_ORIGIN.1],
            text,
            direction: BaseDirection::LeftToRight,
            colour: Some(&colour),
        },
    ));
    builder.add_page(900.0, 100.0, |page| page.raw(&content));
    (built("a colour run", builder), colour.warnings())
}

/// **Lines written by a face's bytes are those its runs write**: the document that
/// [`write_texts`] makes is, byte for byte, the one of the same line through
/// [`ColourFace`] and `shaping::write_run`, with the same warnings; and a face that cannot be
/// registered writes nothing.
#[test]
fn texts_by_a_faces_bytes_are_what_its_runs_write() {
    let face = layered_face();
    let program = face.build();
    for index in [0, 1] {
        let palette = PaletteChoice::Index(index);
        let (runs, warnings) = colour_document(&face, "AB A", palette, DocumentBuilder::new());
        let mut builder = DocumentBuilder::new();
        let own = ColourProgram {
            resource: b"C0",
            name: b"FixtureColour",
            program: &program,
            instance: None,
            palette,
            strike: StrikeChoice::Largest,
        };
        let line = |text| ColourText {
            text,
            direction: BaseDirection::LeftToRight,
            size: RUN_SIZE,
            matrix: [1.0, 0.0, 0.0, 1.0, RUN_ORIGIN.0, RUN_ORIGIN.1],
        };
        let written = write_texts(&mut builder, &own, &[line("AB A"), line("")]);
        let written = written.expect("the face is registered");
        assert_eq!(written.warnings, warnings);
        let [first, empty] = &written.contents[..] else {
            panic!("a content for each line: {}", written.contents.len());
        };
        assert!(empty.is_empty(), "no text is no glyphs");
        let content = [b"0 0.5 0 rg\n", &first[..]].concat();
        // The name is taken, and what is no font has none.
        assert_eq!(write_texts(&mut builder, &own, &[]), None);
        let other = ColourProgram {
            resource: b"C1",
            program: b"no font",
            ..own
        };
        assert_eq!(write_texts(&mut builder, &other, &[]), None);
        builder.add_page(900.0, 100.0, |page| page.raw(&content));
        let texts = built("colour texts", builder);
        assert!(texts == runs, "palette {index}: another document");
    }
}

/// A point of the glyph at `pen` ems along the run, in font units.
fn at_units(pen: f64, unit: [f64; 2]) -> (f64, f64) {
    (
        RUN_ORIGIN.0 + (pen + unit[0] / 1000.0) * RUN_SIZE,
        RUN_ORIGIN.1 + unit[1] / 1000.0 * RUN_SIZE,
    )
}

/// `source` at `alpha` over `backdrop` — W3C Compositing Level 1 5.1's simple
/// alpha compositing, which COLR's *Compositing and blending* names — with
/// both opaque underneath, rounded to eight bits.
fn over(source: [u8; 3], alpha: u8, backdrop: [u8; 3]) -> [u8; 3] {
    let a = f64::from(alpha) / 255.0;
    let mut out = [0u8; 3];
    for i in 0..3 {
        let value = f64::from(source[i]) * a + f64::from(backdrop[i]) * (1.0 - a);
        out[i] = value.round() as u8;
    }
    out
}

/// The rendered page and its text.
fn rendered(bytes: Vec<u8>) -> (Bitmap, String) {
    let document = Document::open(bytes).expect("the written document opens");
    let page = document.page(0).expect("a page");
    let bitmap = page.render(&RenderOptions {
        scale: SCALE,
        ..RenderOptions::default()
    });
    let text = page
        .text()
        .plain_text()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (bitmap, text)
}

/// **FT-06.11's exit.** A synthetic face's colour glyph, written through
/// `shaping::write_run` and rendered: in each layer the colour the palette
/// gives, composited over the layers below — the red em, the blue square at
/// half over it, the bar in the text's own green over both — in either
/// palette; the plain glyph beside it in the text's colour; and the text
/// `AB` extracting.
#[test]
fn colr_v0_layers_draw_their_palette_colours() {
    let face = layered_face();
    for (palette, em_colour, square_colour) in [
        (PaletteChoice::Default, [255, 0, 0], [0, 0, 255]),
        (PaletteChoice::Index(1), [255, 255, 0], [0, 255, 255]),
    ] {
        let (bytes, warnings) = colour_document(&face, "AB", palette, DocumentBuilder::new());
        assert!(warnings.is_empty(), "{warnings:?}");
        let (bitmap, text) = rendered(bytes);
        assert_eq!(text, "AB");
        let samples = [
            // The em alone, in a corner.
            (at_units(0.0, [100.0, 100.0]), em_colour),
            (at_units(0.0, [900.0, 900.0]), em_colour),
            // The square over the em, beside the bar.
            (
                at_units(0.0, [300.0, 500.0]),
                over(square_colour, HALF, em_colour),
            ),
            (
                at_units(0.0, [700.0, 300.0]),
                over(square_colour, HALF, em_colour),
            ),
            // The bar over the em, below the square, and over both.
            (at_units(0.0, [500.0, 175.0]), TEXT_GREEN),
            (at_units(0.0, [500.0, 500.0]), TEXT_GREEN),
            // `B`, the plain box from 0 to 700, in the text's colour.
            (at_units(1.0, [350.0, 350.0]), TEXT_GREEN),
            // Above the box and past the run: the page.
            (at_units(1.0, [350.0, 850.0]), [255, 255, 255]),
            (at_units(2.5, [500.0, 500.0]), [255, 255, 255]),
        ];
        for (point, want) in samples {
            let got = pixel(&bitmap, point, 100.0);
            assert!(
                close(got, want, 2),
                "{palette:?}: {point:?} is {got:?}, not {want:?}"
            );
        }
    }
}

/// The foreground layer is the text's colour wherever the text is shown in a
/// colour: the same glyph shown in red has a red bar and the same red em and
/// square.
#[test]
fn a_foreground_layer_takes_whatever_colour_the_text_is_in() {
    let face = layered_face();
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    let colour = ColourFace::new(&sfnt, PaletteChoice::Default);
    let mut builder = DocumentBuilder::new();
    assert!(colour.register(&mut builder, b"C0", b"FixtureColour"));
    let mut content = Vec::new();
    for (line, fill) in [(0.0, "0 0 1 rg"), (1.0, "1 0.5 0 rg")] {
        content.extend_from_slice(fill.as_bytes());
        content.push(b'\n');
        assert!(write_run(
            &mut builder,
            &mut content,
            &Run {
                font: b"C0",
                shaper: Shaper::new(&sfnt),
                size: 20.0,
                matrix: [1.0, 0.0, 0.0, 1.0, 20.0 + 40.0 * line, 20.0],
                text: "A",
                direction: BaseDirection::LeftToRight,
                colour: Some(&colour),
            },
        ));
    }
    builder.add_page(200.0, 100.0, |page| page.raw(&content));
    let (bitmap, text) = rendered(built("a glyph in two text colours", builder));
    assert_eq!(text, "AA");
    // The bar's middle in each, and the em's corner, which no text colour
    // reaches.
    for (x, bar) in [(20.0, [0, 0, 255]), (60.0, [255, 128, 0])] {
        let middle = (x + 10.0, 20.0 + 3.5);
        assert!(close(pixel(&bitmap, middle, 100.0), bar, 2), "{x}");
        let corner = (x + 2.0, 20.0 + 2.0);
        assert!(close(pixel(&bitmap, corner, 100.0), [255, 0, 0], 2), "{x}");
    }
}

/// One glyph drawn twice is one procedure and one form, and each layer alpha
/// one `/ExtGState`, however many runs draw it.
#[test]
fn a_colour_glyph_drawn_twice_is_one_form() {
    let face = layered_face();
    let (bytes, _) = colour_document(
        &face,
        "AABA",
        PaletteChoice::Default,
        DocumentBuilder::new(),
    );
    let fonts = type3_fonts(&bytes);
    assert_eq!(fonts.len(), 1);
    let cos = CosDocument::open(bytes).expect("opens");
    let font = written_font(&cos, fonts[0].1);
    assert_eq!(font.procedures.len(), 2, "A and B");
    assert_eq!(font.forms.len(), 2);
    // `A`'s form names its alpha's state once; `B`'s names none.
    let a = font
        .forms
        .iter()
        .find(|(name, _)| name == b"C0.g1")
        .expect("A's form");
    let states = entry(&cos, &a.1, b"Resources");
    let states = states
        .as_dict()
        .map(|resources| entry(&cos, resources, b"ExtGState"))
        .and_then(|states| states.as_dict().cloned())
        .expect("A's form names its states");
    assert!(states
        .entries()
        .iter()
        .any(|(key, _)| cos.name_bytes(*key).as_deref() == Some(&b"C0.ca128"[..])));
}

/// Under a profile that admits no transparency, a glyph whose layers need an
/// alpha below one is drawn as its outline, in the text's colour, and named;
/// the builder refuses nothing, so the document is still the profile's.
#[test]
fn a_translucent_layer_under_a_profile_without_transparency_is_drawn_as_the_outline() {
    let builder = DocumentBuilder::archival(tinker_pdf_cos::ArchivalProfile {
        part: tinker_pdf_cos::ArchivalPart::One,
        level: Some(tinker_pdf_cos::ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: tinker_pdf_cos::DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    let face = layered_face();
    let (bytes, warnings) = colour_document(&face, "A", PaletteChoice::Default, builder);
    let glyph = face.glyph_of('A').expect("A is covered");
    assert_eq!(warnings, [ColourWarning::TransparencyForbidden { glyph }]);
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, "A");
    // `A`'s own outline, the box from 0 to 700, in green; the em's corner past
    // it, white.
    assert!(close(
        pixel(&bitmap, at_units(0.0, [350.0, 350.0]), 100.0),
        TEXT_GREEN,
        2
    ));
    assert!(close(
        pixel(&bitmap, at_units(0.0, [900.0, 900.0]), 100.0),
        [255, 255, 255],
        2
    ));
}

/// A face with no colour tables draws every glyph as its outline in the
/// text's colour, and a `COLR` with no `CPAL` is no colour table, as the
/// chapter's *Overview* says.
#[test]
fn a_face_without_a_palette_has_no_colour_glyph() {
    let plain = Face::new("Fixture Plain", "AB").with_advance(1000);
    let program = plain.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    assert!(!ColourFace::new(&sfnt, PaletteChoice::Default).has_colour());

    let mut no_palette = layered_face();
    if let Some(colour) = no_palette.colour.as_mut() {
        colour.cpal = Vec::new();
    }
    let program = no_palette.build();
    let sfnt = Sfnt::parse(&program).expect("a valid sfnt");
    assert!(!ColourFace::new(&sfnt, PaletteChoice::Default).has_colour());
}

// ---- COLR version 1, through `shaping::write_run` --------------------------

/// The rectangles a version 1 face's graphs clip to, at
/// `Face::colour_glyph(n)`.
const V1_RECTS: [[i16; 4]; 7] = [
    // 0: the square every glyph below uses.
    [100, 100, 500, 500],
    // 1: a larger square around the em's middle.
    [200, 200, 800, 800],
    // 2: the em.
    [0, 0, 1000, 1000],
    // 3: a bar along the x axis, centred at (500, 0).
    [300, -50, 700, 50],
    // 4: a bar below the em's middle.
    [400, 100, 600, 400],
    // 5 and 6: a composite's backdrop, lower left, and its source, upper
    // right, overlapping in the em's middle.
    [100, 100, 600, 600],
    [400, 400, 900, 900],
];

/// Palette 0's entries: red, blue, green, and four colours no two of which
/// differ by more than three quarters of a channel, which the gradients ramp
/// between so that a ramp moves a few levels a pixel and a seam many.
const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 255, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const ORANGE: [u8; 3] = [230, 120, 40];
const AZURE: [u8; 3] = [40, 110, 210];
const LEAF: [u8; 3] = [60, 200, 90];
const PLUM: [u8; 3] = [200, 60, 170];

/// Palette 0, entry by entry.
const V1_ENTRIES: [[u8; 3]; 7] = [RED, BLUE, GREEN, ORANGE, AZURE, LEAF, PLUM];

fn v1_palette() -> Vec<u8> {
    cpal(&[V1_ENTRIES
        .iter()
        .map(|[r, g, b]| [*r, *g, *b, 255])
        .collect()])
}

/// `source` at `alpha` over `backdrop`, unrounded alpha: simple alpha
/// compositing, rounded to eight bits.
fn over_at(source: [u8; 3], alpha: f64, backdrop: [u8; 3]) -> [u8; 3] {
    let mut out = [0u8; 3];
    for i in 0..3 {
        let value = f64::from(source[i]) * alpha + f64::from(backdrop[i]) * (1.0 - alpha);
        out[i] = value.round() as u8;
    }
    out
}

/// A face covering `letters`, a full em each, whose `COLR` version 1 graphs
/// `graphs` makes from its rectangle glyphs' ids and its letters' glyph ids,
/// with `clips` (by letter) as its `ClipList`.
fn v1_face(
    letters: &str,
    graphs: impl Fn(&dyn Fn(usize) -> u16, &dyn Fn(char) -> u16) -> Vec<(char, V1)>,
    clips: &[(char, [i16; 4])],
) -> Face {
    let base = Face::new("Fixture COLR", letters).with_advance(1000);
    let rect = |n: usize| base.colour_glyph(n);
    let letter = |c: char| base.glyph_of(c).expect("a covered letter");
    let mut bases: Vec<(u16, V1)> = graphs(&rect, &letter)
        .into_iter()
        .map(|(c, paint)| (letter(c), paint))
        .collect();
    bases.sort_by_key(|(glyph, _)| *glyph);
    let clips: Vec<(u16, u16, [i16; 4])> = clips
        .iter()
        .map(|&(c, rect)| (letter(c), letter(c), rect))
        .collect();
    let colr = colr_v1(&bases, &clips);
    base.clone().with_colour(Colour {
        rectangles: V1_RECTS.to_vec(),
        colr,
        cpal: v1_palette(),
        ..Colour::default()
    })
}

/// `Glyph(rect, Solid(entry))`, the commonest graph below.
fn filled(rect: u16, entry: u16) -> V1 {
    V1::Glyph(rect, Box::new(V1::Solid(entry, 1.0)))
}

/// **FT-06.12's exit.** One letter a paint format, each glyph's graph
/// written, drawn through `shaping::write_run` and rendered: at a sample
/// point inside the transformed clip, the colour the graph paints there,
/// and at one outside it, the page — every place computed here from the
/// graph's own affine arithmetic, the matrices of *Formats 12 to 31*, and
/// every colour from the palette and simple alpha compositing.
#[test]
fn colr_v1_solids_glyphs_and_transforms_draw_by_the_formulas() {
    let letters = "ABCDEFGHIJKLMNOP";
    let face = v1_face(
        letters,
        |rect, letter| {
            let r0 = rect(0);
            vec![
                // Formats 10 and 2.
                ('A', filled(r0, 0)),
                // Format 1: blue under green at half.
                (
                    'B',
                    V1::Layers(vec![
                        filled(rect(1), 1),
                        V1::Glyph(r0, Box::new(V1::Solid(2, 0.5))),
                    ]),
                ),
                // Format 14.
                ('C', V1::Translate(300, 200, Box::new(filled(r0, 0)))),
                // Formats 16, 18, 20 and 22.
                ('D', V1::Scale(1.5, 0.5, None, Box::new(filled(r0, 0)))),
                (
                    'E',
                    V1::Scale(0.5, 0.5, Some([300, 300]), Box::new(filled(r0, 0))),
                ),
                ('F', V1::ScaleUniform(1.5, None, Box::new(filled(r0, 0)))),
                (
                    'G',
                    V1::ScaleUniform(0.5, Some([100, 100]), Box::new(filled(r0, 0))),
                ),
                // Formats 24 and 26: a quarter of 180° about the origin, and a
                // half about the em's middle.
                ('H', V1::Rotate(0.25, None, Box::new(filled(rect(3), 0)))),
                (
                    'I',
                    V1::Rotate(0.5, Some([500, 500]), Box::new(filled(rect(4), 0))),
                ),
                // Formats 28 and 30: 45° along y about the origin, and 45°
                // along x about (300, 300).
                ('J', V1::Skew(0.0, 0.25, None, Box::new(filled(r0, 0)))),
                (
                    'K',
                    V1::Skew(0.25, 0.0, Some([300, 300]), Box::new(filled(r0, 0))),
                ),
                // Format 12: a quarter turn and a move of an em along x.
                (
                    'L',
                    V1::Transform([0.0, 1.0, -1.0, 0.0, 1000.0, 0.0], Box::new(filled(r0, 0))),
                ),
                // Format 11: `A`'s graph.
                ('M', V1::ColrGlyph(letter('A'))),
                // A clip box over the em's lower left quarter.
                ('N', filled(rect(2), 1)),
                // The text's own colour.
                ('O', V1::Glyph(r0, Box::new(V1::Solid(FOREGROUND, 1.0)))),
                // Format 3, at the default instance.
                ('P', V1::Glyph(r0, Box::new(V1::VarSolid(1, 1.0)))),
            ]
        },
        &[('N', [0, 0, 500, 500])],
    );
    let (bytes, warnings) = colour_document(
        &face,
        letters,
        PaletteChoice::Default,
        DocumentBuilder::new(),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, letters);

    // A point of glyph space through a matrix, for the rotations and skews.
    let through = |matrix: [f64; 6], [x, y]: [f64; 2]| {
        [
            matrix[0] * x + matrix[2] * y + matrix[4],
            matrix[1] * x + matrix[3] * y + matrix[5],
        ]
    };
    let quarter = std::f64::consts::FRAC_PI_4;
    let rotate_45 = [
        quarter.cos(),
        quarter.sin(),
        -quarter.sin(),
        quarter.cos(),
        0.0,
        0.0,
    ];
    let samples: Vec<(char, [f64; 2], [u8; 3])> = vec![
        ('A', [300.0, 300.0], RED),
        ('A', [700.0, 700.0], WHITE),
        // Green at half over blue where both are, blue alone, green alone
        // over the page.
        ('B', [300.0, 300.0], over_at(GREEN, 0.5, BLUE)),
        ('B', [700.0, 700.0], BLUE),
        ('B', [150.0, 150.0], over_at(GREEN, 0.5, WHITE)),
        ('B', [900.0, 900.0], WHITE),
        // The square moved to (400, 300)-(800, 700).
        ('C', [600.0, 500.0], RED),
        ('C', [300.0, 300.0], WHITE),
        // Scaled to (150, 50)-(750, 250).
        ('D', [450.0, 150.0], RED),
        ('D', [300.0, 350.0], WHITE),
        // Halved about its middle: (200, 200)-(400, 400).
        ('E', [300.0, 300.0], RED),
        ('E', [150.0, 150.0], WHITE),
        ('E', [450.0, 450.0], WHITE),
        // Scaled to (150, 150)-(750, 750).
        ('F', [700.0, 700.0], RED),
        ('F', [850.0, 850.0], WHITE),
        // Halved about (100, 100): (100, 100)-(300, 300).
        ('G', [200.0, 200.0], RED),
        ('G', [400.0, 400.0], WHITE),
        // The bar's middle, turned 45° about the origin; and where it was.
        ('H', through(rotate_45, [500.0, 0.0]), RED),
        ('H', [500.0, 30.0], WHITE),
        // Turned a half of 180° about (500, 500): (x, y) to (1000 - y, x).
        ('I', [1000.0 - 250.0, 500.0], RED),
        ('I', [500.0, 250.0], WHITE),
        // y' = x + y: (300, 300) to (300, 600); (300, 200) comes from
        // (300, -100), outside the square.
        ('J', [300.0, 600.0], RED),
        ('J', [300.0, 200.0], WHITE),
        // x' = x - y + 300 about (300, 300): (300, 400) to (200, 400); (600,
        // 300) comes from (600, 300), outside.
        ('K', [200.0, 400.0], RED),
        ('K', [600.0, 300.0], WHITE),
        // x' = 1000 - y, y' = x: (300, 300) to (700, 300).
        ('L', [700.0, 300.0], RED),
        ('L', [300.0, 300.0], WHITE),
        ('M', [300.0, 300.0], RED),
        ('M', [700.0, 700.0], WHITE),
        // The em filled blue, but for the clip box's quarter.
        ('N', [250.0, 250.0], BLUE),
        ('N', [750.0, 750.0], WHITE),
        ('N', [250.0, 750.0], WHITE),
        ('O', [300.0, 300.0], TEXT_GREEN),
        ('P', [300.0, 300.0], BLUE),
        ('P', [700.0, 700.0], WHITE),
    ];
    for (letter, unit, want) in samples {
        let pen = letters.find(letter).expect("a letter") as f64;
        let point = at_units(pen, unit);
        let got = pixel(&bitmap, point, 100.0);
        assert!(
            close(got, want, 2),
            "{letter} at {unit:?} ({point:?}) is {got:?}, not {want:?}"
        );
    }
}

/// **FT-06.12's exit**, as FT-06.14 leaves it: a composite whose mode no
/// construct of ISO 32000-2's transparency expresses is drawn source-over —
/// the backdrop, then the source over it — and named with its mode (ruling
/// 10) until its own step draws it; a source-over composite is that, and
/// named not at all.
#[test]
fn a_composite_is_named_until_it_is_drawn() {
    let face = v1_face(
        "AB",
        |rect, _| {
            let composite = |mode| {
                V1::Composite(
                    Box::new(filled(rect(0), 1)),
                    mode,
                    Box::new(filled(rect(1), 0)),
                )
            };
            // 9, COMPOSITE_SRC_ATOP; 3, COMPOSITE_SRC_OVER.
            vec![('A', composite(9)), ('B', composite(3))]
        },
        &[],
    );
    let (bytes, warnings) =
        colour_document(&face, "AB", PaletteChoice::Default, DocumentBuilder::new());
    let a = face.glyph_of('A').expect("covered");
    assert_eq!(
        warnings,
        [ColourWarning::CompositeDrawnSourceOver {
            glyph: a,
            mode: tinker_pdf_font::colr::CompositeMode::SrcAtop,
        }]
    );
    let (bitmap, _) = rendered(bytes);
    for pen in [0.0, 1.0] {
        for (unit, want) in [
            ([300.0, 300.0], BLUE),
            ([700.0, 700.0], RED),
            ([150.0, 150.0], BLUE),
            ([900.0, 900.0], WHITE),
        ] {
            let got = pixel(&bitmap, at_units(pen, unit), 100.0);
            assert!(close(got, want, 2), "{pen} {unit:?}: {got:?}");
        }
    }
}

// ---- COLR version 1 gradients ---------------------------------------------

/// What an `F2DOT14` the test wrote reads back as: the font holds the value
/// to a 16 384th, and the formulas are evaluated on what it holds.
fn stored(value: f64) -> f64 {
    f64::from(i16::from_be_bytes(f2dot14(value))) / 16384.0
}

/// IEC 61966-2-1's inverse transfer function, as the CPAL chapter's
/// *Interpolation of colors* has a `COLR` gradient apply it.
fn to_linear(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// IEC 61966-2-1's transfer function.
fn to_encoded(linear: f64) -> f64 {
    let linear = linear.clamp(0.0, 1.0);
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}

/// The colour line `line` at position `s` over palette 0, as *Color lines*
/// and the CPAL chapter's *Interpolation of colors* state it: its encoded
/// colour and its alpha, and whether `s` lies beyond the line's stops.
///
/// The stops in offset order, those of one offset in the font's; the extend
/// applied past the first offset and the last; and between two stops the
/// alpha linear and each linear-light component with the alpha
/// premultiplied linear, divided by the alpha and re-encoded.
fn line_at(line: &Line, s: f64) -> ([f64; 3], f64, bool) {
    let mut stops: Vec<(f64, [f64; 3], f64)> = line
        .stops
        .iter()
        .map(|&(at, entry, alpha)| {
            let rgb = V1_ENTRIES[usize::from(entry)].map(|c| f64::from(c) / 255.0);
            (stored(at), rgb, stored(alpha).clamp(0.0, 1.0))
        })
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (first, last) = (stops[0], stops[stops.len() - 1]);
    let beyond = s < first.0 || s > last.0;
    let period = last.0 - first.0;
    let u = match line.extend {
        PAD if s < first.0 => return (first.1, first.2, beyond),
        PAD if s >= last.0 => return (last.1, last.2, beyond),
        PAD => s,
        REPEAT => first.0 + (s - first.0).rem_euclid(period),
        _ => {
            let x = ((s - first.0) / period).rem_euclid(2.0);
            first.0 + if x > 1.0 { 2.0 - x } else { x } * period
        }
    };
    for pair in stops.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a.0 < b.0 && a.0 <= u && u < b.0 {
            let t = (u - a.0) / (b.0 - a.0);
            let alpha = a.2 + t * (b.2 - a.2);
            let colour = [0, 1, 2].map(|c| {
                let from = to_linear(a.1[c]) * a.2;
                let to = to_linear(b.1[c]) * b.2;
                let premultiplied = from + t * (to - from);
                if alpha > 0.0 {
                    to_encoded(premultiplied / alpha)
                } else {
                    0.0
                }
            });
            return (colour, alpha, beyond);
        }
    }
    (last.1, last.2, beyond)
}

/// A colour and its alpha over the white page, in eight bits.
fn over_white(colour: [f64; 3], alpha: f64) -> [u8; 3] {
    colour.map(|c| ((alpha * c + (1.0 - alpha)) * 255.0).round() as u8)
}

/// One gradient's geometry, as the test writes it and evaluates it.
#[derive(Clone, Debug)]
enum Gradient {
    /// `p0`, `p1`, `p2`.
    Linear([[i16; 2]; 3]),
    /// Two circles.
    Radial([([i16; 2], u16); 2]),
    /// A centre, and the start and end angles in degrees.
    Sweep([i16; 2], [f64; 2]),
}

impl Gradient {
    /// The position on the colour line at `p`, by the chapter's own
    /// definition of each gradient, or `None` where it paints nothing.
    ///
    /// *Linear gradients*: the colour is constant along lines parallel to
    /// `p0p2`, offset 0 at `p0` and 1 at `p1`. *Radial gradients*: the
    /// circles `c(ω) = c0 + ω·(c1 − c0)`, `r(ω) = r0 + ω·(r1 − r0)`, drawn
    /// from the ω nearest +∞ down for every ω whose radius is positive, so a
    /// point takes the largest ω whose circle passes through it. *Sweep
    /// gradients*: the angle in `[0°, 360°)` counter-clockwise from the
    /// positive x axis, offset 0 at the start angle and 1 at the end.
    fn position(&self, p: [f64; 2]) -> Option<f64> {
        let point = |q: [i16; 2]| [f64::from(q[0]), f64::from(q[1])];
        match self {
            Gradient::Linear(points) => {
                let [p0, p1, p2] = points.map(point);
                let normal = [p0[1] - p2[1], p2[0] - p0[0]];
                let along = (p[0] - p0[0]) * normal[0] + (p[1] - p0[1]) * normal[1];
                let unit = (p1[0] - p0[0]) * normal[0] + (p1[1] - p0[1]) * normal[1];
                Some(along / unit)
            }
            Gradient::Radial([(c0, r0), (c1, r1)]) => {
                let (c0, c1) = (point(*c0), point(*c1));
                let (r0, r1) = (f64::from(*r0), f64::from(*r1));
                let (dx, dy, dr) = (c1[0] - c0[0], c1[1] - c0[1], r1 - r0);
                let (px, py) = (p[0] - c0[0], p[1] - c0[1]);
                // |p − c(ω)|² = r(ω)²: a ω² − 2 b ω + c = 0.
                let a = dx * dx + dy * dy - dr * dr;
                let b = px * dx + py * dy + r0 * dr;
                let c = px * px + py * py - r0 * r0;
                let roots: Vec<f64> = if a.abs() < 1e-9 {
                    if b == 0.0 {
                        Vec::new()
                    } else {
                        vec![c / (2.0 * b)]
                    }
                } else {
                    let discriminant = b * b - a * c;
                    if discriminant < 0.0 {
                        Vec::new()
                    } else {
                        let root = discriminant.sqrt();
                        vec![(b + root) / a, (b - root) / a]
                    }
                };
                roots
                    .into_iter()
                    .filter(|omega| r0 + omega * dr > 0.0)
                    .fold(None, |best: Option<f64>, omega| {
                        Some(best.map_or(omega, |b| b.max(omega)))
                    })
            }
            Gradient::Sweep(centre, [start, end]) => {
                let centre = point(*centre);
                let mut angle = (p[1] - centre[1]).atan2(p[0] - centre[0]).to_degrees();
                if angle < 0.0 {
                    angle += 360.0;
                }
                // The angles as the format holds them: biased by one, 180° a
                // unit, to a 16 384th.
                let held = |degrees: f64| (stored(degrees / 180.0 - 1.0) + 1.0) * 180.0;
                Some((angle - held(*start)) / (held(*end) - held(*start)))
            }
        }
    }
}

/// One glyph of a gradient fixture: its letter, its gradient over the em, its
/// colour line, and whether it is written in the variable format.
#[derive(Clone, Debug)]
struct Case {
    letter: char,
    gradient: Gradient,
    line: Line,
    variable: bool,
}

impl Case {
    fn paint(&self) -> V1 {
        let (line, variable) = (self.line.clone(), self.variable);
        match self.gradient.clone() {
            Gradient::Linear(points) => V1::Linear {
                line,
                points,
                variable,
            },
            Gradient::Radial(circles) => V1::Radial {
                line,
                circles,
                variable,
            },
            Gradient::Sweep(centre, angles) => V1::Sweep {
                line,
                centre,
                angles,
                variable,
            },
        }
    }

    /// The colour the formulas give the glyph at `unit` over the white page,
    /// and whether the position there lies beyond the colour line's stops.
    fn expected(&self, unit: [f64; 2]) -> ([u8; 3], bool) {
        match self.gradient.position(unit) {
            None => (WHITE, false),
            Some(s) => {
                let (colour, alpha, beyond) = line_at(&self.line, s);
                (over_white(colour, alpha), beyond)
            }
        }
    }
}

/// The font-unit point at the centre of device pixel `(x, y)`, in the glyph
/// `pen` ems along [`colour_document`]'s run: where the renderer evaluates a
/// shading for that pixel.
fn unit_at(pen: f64, x: usize, y: usize) -> [f64; 2] {
    let page = ((x as f64 + 0.5) / SCALE, 100.0 - (y as f64 + 0.5) / SCALE);
    [
        ((page.0 - RUN_ORIGIN.0) / RUN_SIZE - pen) * 1000.0,
        (page.1 - RUN_ORIGIN.1) / RUN_SIZE * 1000.0,
    ]
}

/// The pixel at `(x, y)`.
fn pixel_at(bitmap: &Bitmap, x: usize, y: usize) -> [u8; 3] {
    let at = y * bitmap.stride + x * bitmap.components();
    let p = &bitmap.data[at..at + 3];
    [p[0], p[1], p[2]]
}

/// Holds each glyph of `cases`, rendered in `bitmap` as [`colour_document`]
/// draws `letters`, to its formulas over a grid of the em's inside, each
/// sample at the centre of a device pixel and compared with the colour the
/// formulas give that centre, within `tolerance`.
///
/// A sample is kept only where the formulas give every pixel within two of
/// it a colour within 40 levels of its own: a seam, a cone's edge or a hard
/// stop there would make the pixel's colour a matter of which side of an edge
/// its centre fell, so it is passed over (`docs/design/colour-fonts.md`, *How
/// tests compare pixels*). Each glyph keeps at least half its samples, and at
/// least `beyond` of them lie past its colour line's stops, where the extend
/// decides.
fn hold_gradients(bitmap: &Bitmap, letters: &str, cases: &[Case], tolerance: u8, beyond: usize) {
    for case in cases {
        let pen = letters.find(case.letter).expect("a letter") as f64;
        let (mut kept, mut past) = (0usize, 0usize);
        let grid = 18usize;
        for gx in 0..grid {
            for gy in 0..grid {
                let unit = [75.0 + 50.0 * gx as f64, 75.0 + 50.0 * gy as f64];
                let point = at_units(pen, unit);
                let (x, y) = (
                    (point.0 * SCALE) as usize,
                    ((100.0 - point.1) * SCALE) as usize,
                );
                let (want, is_beyond) = case.expected(unit_at(pen, x, y));
                let smooth = (-2i64..=2).all(|dx| {
                    (-2i64..=2).all(|dy| {
                        let near = unit_at(pen, (x as i64 + dx) as usize, (y as i64 + dy) as usize);
                        let (there, _) = case.expected(near);
                        close(there, want, 40)
                    })
                });
                if !smooth {
                    continue;
                }
                kept += 1;
                past += usize::from(is_beyond);
                let got = pixel_at(bitmap, x, y);
                assert!(
                    close(got, want, tolerance),
                    "{case:?} at {unit:?}, pixel ({x}, {y}): {got:?}, not {want:?}"
                );
            }
        }
        assert!(
            kept * 2 >= grid * grid,
            "{}: only {kept} samples are away from an edge",
            case.letter
        );
        assert!(
            past >= beyond,
            "{}: only {past} samples lie past the colour line",
            case.letter
        );
    }
}

/// The em, as the outline every gradient below fills.
const EM_RECT: usize = 2;

/// **FT-06.13's exit.** One letter a gradient and an extend mode — linear,
/// radial and sweep, each padded, repeated and reflected — and four more:
/// each variable format at its default instance, a cone whose outside paints
/// nothing, a sweep running clockwise, a line written out of order with a
/// hard stop, and two lines with a translucent stop. Each glyph fills the em
/// with its gradient, written through `shaping::write_run` and rendered, and
/// a grid of samples inside the em, along the colour line and beyond it,
/// carries the colour the test computes from the chapter's formula for that
/// gradient, the CPAL chapter's linear-light interpolation and simple alpha
/// compositing over the page, within FT-06.1's three levels.
#[test]
fn colr_v1_gradients_match_the_specification_formulas() {
    let cases = vec![
        Case {
            letter: 'A',
            gradient: Gradient::Linear([[300, 300], [700, 300], [400, 900]]),
            line: line(PAD, &[(0.0, 3), (1.0, 4)]),
            variable: false,
        },
        Case {
            letter: 'B',
            gradient: Gradient::Linear([[200, 500], [650, 500], [200, 900]]),
            line: line(REPEAT, &[(0.0, 3), (1.0, 5)]),
            variable: false,
        },
        Case {
            letter: 'C',
            gradient: Gradient::Linear([[500, 200], [500, 600], [900, 200]]),
            line: line(REFLECT, &[(0.0, 6), (1.0, 4)]),
            variable: false,
        },
        Case {
            letter: 'D',
            gradient: Gradient::Radial([([500, 500], 100), ([500, 500], 450)]),
            line: line(PAD, &[(0.0, 5), (1.0, 3)]),
            variable: false,
        },
        Case {
            letter: 'E',
            gradient: Gradient::Radial([([420, 500], 0), ([520, 500], 400)]),
            line: line(REPEAT, &[(0.0, 4), (1.0, 6)]),
            variable: false,
        },
        Case {
            letter: 'F',
            gradient: Gradient::Radial([([500, 500], 150), ([500, 500], 450)]),
            line: line(REFLECT, &[(0.0, 3), (1.0, 5)]),
            variable: false,
        },
        Case {
            letter: 'G',
            gradient: Gradient::Sweep([500, 500], [45.0, 225.0]),
            line: line(PAD, &[(0.0, 3), (1.0, 4)]),
            variable: false,
        },
        Case {
            letter: 'H',
            gradient: Gradient::Sweep([500, 500], [0.0, 135.0]),
            line: line(REPEAT, &[(0.0, 4), (1.0, 5)]),
            variable: false,
        },
        Case {
            letter: 'I',
            gradient: Gradient::Sweep([450, 550], [90.0, 270.0]),
            line: line(REFLECT, &[(0.0, 6), (1.0, 3)]),
            variable: false,
        },
        // Format 5, its second stop at half an alpha: a soft mask.
        Case {
            letter: 'J',
            gradient: Gradient::Linear([[150, 500], [850, 500], [150, 900]]),
            line: Line {
                extend: PAD,
                stops: vec![(0.0, 3, 1.0), (1.0, 4, 0.5)],
            },
            variable: true,
        },
        // Format 7: a cone, neither circle holding the other, open to the
        // right; behind its tip and outside its sides nothing is painted.
        Case {
            letter: 'K',
            gradient: Gradient::Radial([([300, 500], 60), ([650, 500], 200)]),
            line: line(PAD, &[(0.0, 5), (1.0, 6)]),
            variable: true,
        },
        // Format 9: the start past the end, so the line runs clockwise.
        Case {
            letter: 'L',
            gradient: Gradient::Sweep([500, 500], [270.0, 90.0]),
            line: line(PAD, &[(0.0, 3), (1.0, 6)]),
            variable: true,
        },
        // Stops written out of offset order, two at one offset: below it the
        // first of the two, at and past it the second.
        Case {
            letter: 'M',
            gradient: Gradient::Linear([[100, 500], [900, 500], [100, 900]]),
            line: line(REPEAT, &[(1.0, 3), (0.0, 4), (0.5, 5), (0.5, 6)]),
            variable: false,
        },
        // A radial line whose first stop is a quarter opaque, reflected.
        Case {
            letter: 'N',
            gradient: Gradient::Radial([([500, 500], 100), ([500, 500], 400)]),
            line: Line {
                extend: REFLECT,
                stops: vec![(0.0, 3, 0.25), (1.0, 6, 1.0)],
            },
            variable: false,
        },
    ];
    let letters: String = cases.iter().map(|case| case.letter).collect();
    let face = v1_face(
        &letters,
        |rect, _| {
            cases
                .iter()
                .map(|case| {
                    (
                        case.letter,
                        V1::Glyph(rect(EM_RECT), Box::new(case.paint())),
                    )
                })
                .collect()
        },
        &[],
    );
    let (bytes, warnings) = colour_document(
        &face,
        &letters,
        PaletteChoice::Default,
        DocumentBuilder::new(),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let document = Document::open(bytes.clone()).expect("opens");
    assert!(document.validate().is_empty(), "{:?}", document.validate());
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, letters);
    hold_gradients(&bitmap, &letters, &cases, 3, 10);
}

/// What the chapter makes of a colour line or a geometry that does not
/// describe a gradation: an ill-formed linear gradient — `p2` on `p0`, `p0p2`
/// along `p0p1` — and an ill-formed radial one — two equal circles, two of
/// no radius — paint nothing and are named; so do a repeating line whose
/// stops share one offset and a repeating sweep over no angle. A padded line
/// whose stops share an offset is the first stop below it and the last at
/// and past it; a padded sweep over no angle is the first stop short of it
/// and the last from it on; a line of one stop is that stop's colour, alpha
/// and all, everywhere; and a line of none is transparent black.
#[test]
fn colour_lines_and_geometries_that_describe_no_gradation_paint_as_the_chapter_says() {
    let ill: Vec<(char, V1)> = vec![
        (
            'A',
            V1::Linear {
                line: line(PAD, &[(0.0, 3), (1.0, 4)]),
                points: [[200, 200], [800, 200], [200, 200]],
                variable: false,
            },
        ),
        (
            'B',
            V1::Linear {
                line: line(PAD, &[(0.0, 3), (1.0, 4)]),
                points: [[200, 200], [800, 200], [500, 200]],
                variable: false,
            },
        ),
        (
            'C',
            V1::Radial {
                line: line(PAD, &[(0.0, 3), (1.0, 4)]),
                circles: [([500, 500], 200), ([500, 500], 200)],
                variable: false,
            },
        ),
        (
            'D',
            V1::Radial {
                line: line(PAD, &[(0.0, 3), (1.0, 4)]),
                circles: [([300, 500], 0), ([700, 500], 0)],
                variable: false,
            },
        ),
        (
            'E',
            V1::Sweep {
                line: line(REPEAT, &[(0.0, 3), (1.0, 4)]),
                centre: [500, 500],
                angles: [90.0, 90.0],
                variable: false,
            },
        ),
        (
            'F',
            V1::Linear {
                line: line(REPEAT, &[(0.5, 3), (0.5, 4)]),
                points: [[200, 500], [800, 500], [200, 900]],
                variable: false,
            },
        ),
    ];
    let padded_hard = Case {
        letter: 'G',
        gradient: Gradient::Linear([[200, 500], [800, 500], [200, 900]]),
        line: line(PAD, &[(0.5, 3), (0.5, 4)]),
        variable: false,
    };
    let padded_sweep = Case {
        letter: 'H',
        gradient: Gradient::Sweep([500, 500], [90.0, 90.0]),
        line: line(PAD, &[(0.0, 5), (1.0, 6)]),
        variable: false,
    };
    let one_stop = V1::Linear {
        line: Line {
            extend: REPEAT,
            stops: vec![(0.3, 5, 0.5)],
        },
        points: [[200, 500], [800, 500], [200, 900]],
        variable: false,
    };
    let no_stop = V1::Radial {
        line: Line {
            extend: PAD,
            stops: Vec::new(),
        },
        circles: [([500, 500], 0), ([500, 500], 400)],
        variable: false,
    };
    let letters = "ABCDEFGHIJ";
    let face = v1_face(
        letters,
        |rect, _| {
            let mut graphs: Vec<(char, V1)> = ill
                .iter()
                .cloned()
                .map(|(letter, paint)| (letter, V1::Glyph(rect(EM_RECT), Box::new(paint))))
                .collect();
            for case in [&padded_hard, &padded_sweep] {
                graphs.push((
                    case.letter,
                    V1::Glyph(rect(EM_RECT), Box::new(case.paint())),
                ));
            }
            graphs.push(('I', V1::Glyph(rect(EM_RECT), Box::new(one_stop.clone()))));
            graphs.push(('J', V1::Glyph(rect(EM_RECT), Box::new(no_stop.clone()))));
            graphs
        },
        &[],
    );
    let (bytes, warnings) = colour_document(
        &face,
        letters,
        PaletteChoice::Default,
        DocumentBuilder::new(),
    );
    let glyph = |c| face.glyph_of(c).expect("covered");
    for (letter, format) in [('A', 4), ('B', 4), ('C', 6), ('D', 6), ('E', 8), ('F', 4)] {
        assert!(
            warnings.contains(&ColourWarning::GradientIllFormed {
                glyph: glyph(letter),
                format,
            }),
            "{letter}: {warnings:?}"
        );
    }
    assert_eq!(warnings.len(), 6, "{warnings:?}");
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, letters);
    // The ill-formed six and the line of no stop paint nothing at all: not
    // their outline, which the box from 0 to 700 would show, either.
    for letter in ['A', 'B', 'C', 'D', 'E', 'F', 'J'] {
        let pen = letters.find(letter).expect("a letter") as f64;
        for unit in [
            [350.0, 350.0],
            [150.0, 850.0],
            [850.0, 150.0],
            [600.0, 600.0],
        ] {
            let got = pixel(&bitmap, at_units(pen, unit), 100.0);
            assert!(close(got, WHITE, 2), "{letter} at {unit:?}: {got:?}");
        }
    }
    hold_gradients(&bitmap, letters, &[padded_hard, padded_sweep], 3, 10);
    // One stop: its colour at half an alpha over the page, wherever it is.
    let pen = letters.find('I').expect("a letter") as f64;
    let want = over_white(LEAF.map(|c| f64::from(c) / 255.0), stored(0.5));
    for unit in [[150.0, 150.0], [500.0, 500.0], [850.0, 850.0]] {
        let got = pixel(&bitmap, at_units(pen, unit), 100.0);
        assert!(close(got, want, 2), "I at {unit:?}: {got:?}, not {want:?}");
    }
}

/// Under a profile that admits no transparency (ISO 19005-1 6.4), an opaque
/// gradient is drawn — a shading needs no group — through a form with no
/// `/Group`, and one with a translucent stop, which needs a soft mask, is
/// drawn as its outline in the text's colour and named; the builder refuses
/// nothing.
#[test]
fn a_translucent_gradient_under_a_profile_without_transparency_is_drawn_as_the_outline() {
    let opaque = Case {
        letter: 'A',
        gradient: Gradient::Linear([[200, 500], [800, 500], [200, 900]]),
        line: line(PAD, &[(0.0, 3), (1.0, 4)]),
        variable: false,
    };
    let translucent = Line {
        extend: PAD,
        stops: vec![(0.0, 3, 1.0), (1.0, 4, 0.5)],
    };
    let face = v1_face(
        "AB",
        |rect, _| {
            vec![
                ('A', V1::Glyph(rect(EM_RECT), Box::new(opaque.paint()))),
                (
                    'B',
                    V1::Glyph(
                        rect(EM_RECT),
                        Box::new(V1::Linear {
                            line: translucent.clone(),
                            points: [[200, 500], [800, 500], [200, 900]],
                            variable: false,
                        }),
                    ),
                ),
            ]
        },
        &[],
    );
    let builder = DocumentBuilder::archival(tinker_pdf_cos::ArchivalProfile {
        part: tinker_pdf_cos::ArchivalPart::One,
        level: Some(tinker_pdf_cos::ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: tinker_pdf_cos::DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    let (bytes, warnings) = colour_document(&face, "AB", PaletteChoice::Default, builder);
    let b = face.glyph_of('B').expect("covered");
    assert_eq!(
        warnings,
        [ColourWarning::TransparencyForbidden { glyph: b }]
    );
    let fonts = type3_fonts(&bytes);
    let cos = CosDocument::open(bytes.clone()).expect("opens");
    let font = written_font(&cos, fonts[0].1);
    for (glyph, form) in &font.forms {
        assert!(
            form.get(cos.intern(b"Group")).is_none(),
            "{glyph:?} has no group"
        );
    }
    let (bitmap, _) = rendered(bytes);
    hold_gradients(&bitmap, "AB", &[opaque], 3, 10);
    assert!(close(
        pixel(&bitmap, at_units(1.0, [350.0, 350.0]), 100.0),
        TEXT_GREEN,
        2
    ));
    assert!(close(
        pixel(&bitmap, at_units(1.0, [850.0, 850.0]), 100.0),
        WHITE,
        2
    ));
}

// ---- COLR version 1 composites --------------------------------------------

/// W3C Compositing and Blending Level 1, section 9.1: the two fractions of
/// the Porter-Duff operator composite mode `mode` names — of the source and
/// of the backdrop — given their alphas; `None` for a blend mode.
fn porter_duff(mode: u8, source: f64, backdrop: f64) -> Option<(f64, f64)> {
    Some(match mode {
        // clear, copy, destination
        0 => (0.0, 0.0),
        1 => (1.0, 0.0),
        2 => (0.0, 1.0),
        // source-over, destination-over
        3 => (1.0, 1.0 - source),
        4 => (1.0 - backdrop, 1.0),
        // source-in, destination-in, source-out, destination-out
        5 => (backdrop, 0.0),
        6 => (0.0, source),
        7 => (1.0 - backdrop, 0.0),
        8 => (0.0, 1.0 - source),
        // source-atop, destination-atop, xor
        9 => (backdrop, 1.0 - source),
        10 => (1.0 - backdrop, source),
        11 => (1.0 - backdrop, 1.0 - source),
        // lighter: both whole, the sum clamped.
        12 => (1.0, 1.0),
        _ => return None,
    })
}

/// Section 10.2's luminosity of a colour.
fn lum(c: [f64; 3]) -> f64 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

/// Section 10.2's `ClipColor`.
fn clip_colour(c: [f64; 3]) -> [f64; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    let mut out = c;
    if n < 0.0 {
        out = out.map(|v| l + (v - l) * l / (l - n));
    }
    if x > 1.0 {
        out = out.map(|v| l + (v - l) * (1.0 - l) / (x - l));
    }
    out
}

/// Section 10.2's `SetLum`.
fn set_lum(c: [f64; 3], l: f64) -> [f64; 3] {
    let d = l - lum(c);
    clip_colour(c.map(|v| v + d))
}

/// Section 10.2's `Sat`.
fn sat(c: [f64; 3]) -> f64 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// Section 10.2's `SetSat`.
fn set_sat(c: [f64; 3], s: f64) -> [f64; 3] {
    let mut order = [0usize, 1, 2];
    order.sort_by(|a, b| c[*a].total_cmp(&c[*b]));
    let [min, mid, max] = order;
    let mut out = [0.0; 3];
    if c[max] > c[min] {
        out[mid] = (c[mid] - c[min]) * s / (c[max] - c[min]);
        out[max] = s;
    }
    out
}

/// The blend function `B(Cb, Cs)` of composite mode `mode`, sections 10.1
/// and 10.2, each channel in `[0, 1]`; `None` for a Porter-Duff mode.
fn blend(mode: u8, cb: [f64; 3], cs: [f64; 3]) -> Option<[f64; 3]> {
    let multiply = |b: f64, s: f64| b * s;
    let screen = |b: f64, s: f64| b + s - b * s;
    let hard_light = |b: f64, s: f64| {
        if s <= 0.5 {
            multiply(b, 2.0 * s)
        } else {
            screen(b, 2.0 * s - 1.0)
        }
    };
    let separable = |f: &dyn Fn(f64, f64) -> f64| [0, 1, 2].map(|i| f(cb[i], cs[i]));
    Some(match mode {
        13 => separable(&screen),
        14 => separable(&|b, s| hard_light(s, b)),
        15 => separable(&|b: f64, s: f64| b.min(s)),
        16 => separable(&|b: f64, s: f64| b.max(s)),
        17 => separable(&|b, s| {
            if b == 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }),
        18 => separable(&|b, s| {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }),
        19 => separable(&hard_light),
        20 => separable(&|b, s| {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 {
                    ((16.0 * b - 12.0) * b + 4.0) * b
                } else {
                    b.sqrt()
                };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }),
        21 => separable(&|b: f64, s: f64| (b - s).abs()),
        22 => separable(&|b, s| b + s - 2.0 * b * s),
        23 => separable(&multiply),
        24 => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        25 => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        26 => set_lum(cs, lum(cb)),
        27 => set_lum(cb, lum(cs)),
        _ => return None,
    })
}

/// The source `(cs, αs)` composited onto the backdrop `(cb, αb)` by `mode`,
/// W3C Compositing Level 1 transcribed: premultiplied, `co` and `αo`.
fn composited(mode: u8, cs: [f64; 3], alpha_s: f64, cb: [f64; 3], alpha_b: f64) -> ([f64; 3], f64) {
    if let Some((fa, fb)) = porter_duff(mode, alpha_s, alpha_b) {
        let colour = [0, 1, 2].map(|i| (alpha_s * fa * cs[i] + alpha_b * fb * cb[i]).min(1.0));
        return (colour, (alpha_s * fa + alpha_b * fb).min(1.0));
    }
    let blended = blend(mode, cb, cs).expect("a blend mode");
    // Section 5.8: the source, blended with the backdrop where it lies on
    // it, composited source-over.
    let colour = [0, 1, 2].map(|i| {
        alpha_s * (1.0 - alpha_b) * cs[i]
            + alpha_b * (1.0 - alpha_s) * cb[i]
            + alpha_s * alpha_b * blended[i]
    });
    (colour, alpha_s + alpha_b * (1.0 - alpha_s))
}

/// Composite modes 9 to 12, which no construct of ISO 32000-2's transparency
/// expresses (`docs/design/colour-fonts.md`, (c)).
const INEXPRESSIBLE: [u8; 4] = [9, 10, 11, 12];

/// **FT-06.14's exit.** Every composite mode COLR version 1 defines, each
/// one glyph: a blue square at half an alpha, the source, over an orange one
/// at three quarters, the backdrop, overlapping in the em's middle. At a
/// point of each, of both and of neither, each mode the transparency model
/// expresses draws what W3C Compositing Level 1's Porter-Duff or blend
/// formula gives, evaluated here over the page's encoded components, which
/// is where the design writes a composite until H-141 (d) rules; each of the
/// four it does not express is drawn source-over and named with its mode.
#[test]
fn colr_v1_composites_match_their_formulas() {
    // The source's and the backdrop's alphas, eight bits each as the writer
    // states them.
    let alpha = |paint: f64| (stored(paint) * 255.0).round() / 255.0;
    let (alpha_s, alpha_b) = (alpha(0.5), alpha(0.75));
    let encoded = |c: [u8; 3]| c.map(|v| f64::from(v) / 255.0);
    let (cs, cb) = (encoded(BLUE), encoded(ORANGE));
    let letters = "ABCDEFGHIJKLMN";
    for half in [0u8, 14] {
        let modes: Vec<u8> = (half..half + 14).collect();
        let face = v1_face(
            letters,
            |rect, _| {
                letters
                    .chars()
                    .zip(&modes)
                    .map(|(letter, &mode)| {
                        let source = V1::Glyph(rect(6), Box::new(V1::Solid(1, 0.5)));
                        let backdrop = V1::Glyph(rect(5), Box::new(V1::Solid(3, 0.75)));
                        (
                            letter,
                            V1::Composite(Box::new(source), mode, Box::new(backdrop)),
                        )
                    })
                    .collect()
            },
            &[],
        );
        let (bytes, warnings) = colour_document(
            &face,
            letters,
            PaletteChoice::Default,
            DocumentBuilder::new(),
        );
        let named: Vec<ColourWarning> = letters
            .chars()
            .zip(&modes)
            .filter(|(_, mode)| INEXPRESSIBLE.contains(mode))
            .map(|(letter, &mode)| ColourWarning::CompositeDrawnSourceOver {
                glyph: face.glyph_of(letter).expect("covered"),
                mode: tinker_pdf_font::colr::CompositeMode::from_raw(mode).expect("a mode"),
            })
            .collect();
        assert_eq!(warnings, named, "modes {half} to {}", half + 13);
        let (bitmap, text) = rendered(bytes);
        assert_eq!(text, letters);
        for (pen, &mode) in modes.iter().enumerate() {
            // Drawn source-over where no construct expresses the mode.
            let drawn = if INEXPRESSIBLE.contains(&mode) {
                3
            } else {
                mode
            };
            for (unit, (s, b)) in [
                ([250.0, 250.0], (0.0, alpha_b)),
                ([750.0, 750.0], (alpha_s, 0.0)),
                ([500.0, 500.0], (alpha_s, alpha_b)),
                ([250.0, 750.0], (0.0, 0.0)),
                ([750.0, 250.0], (0.0, 0.0)),
            ] {
                let (colour, coverage) = composited(drawn, cs, s, cb, b);
                // The result over the white page, premultiplied.
                let want = colour.map(|c| ((c + (1.0 - coverage)) * 255.0).round() as u8);
                let got = pixel(&bitmap, at_units(pen as f64, unit), 100.0);
                assert!(
                    close(got, want, 2),
                    "mode {mode} at {unit:?}: {got:?}, not {want:?}"
                );
            }
        }
    }
}

/// A composite whose construct needs a group, a soft mask or a blend mode —
/// the `IN` and `OUT` modes and the blends — is, under a profile that admits
/// no transparency, drawn as the glyph's outline and named; one whose
/// construct needs none — clear, one paint, one over the other — is drawn as
/// it is, its paints opaque.
#[test]
fn a_composite_needing_transparency_under_a_profile_without_it_is_drawn_as_the_outline() {
    let face = v1_face(
        "ABCD",
        |rect, _| {
            let composite = |mode| {
                V1::Composite(
                    Box::new(V1::Glyph(rect(6), Box::new(V1::Solid(1, 1.0)))),
                    mode,
                    Box::new(V1::Glyph(rect(5), Box::new(V1::Solid(3, 1.0)))),
                )
            };
            // DEST_OVER, SRC, SRC_IN, MULTIPLY.
            vec![
                ('A', composite(4)),
                ('B', composite(1)),
                ('C', composite(5)),
                ('D', composite(23)),
            ]
        },
        &[],
    );
    let builder = DocumentBuilder::archival(tinker_pdf_cos::ArchivalProfile {
        part: tinker_pdf_cos::ArchivalPart::One,
        level: Some(tinker_pdf_cos::ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: tinker_pdf_cos::DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    let (bytes, warnings) = colour_document(&face, "ABCD", PaletteChoice::Default, builder);
    let glyph = |c| face.glyph_of(c).expect("covered");
    assert_eq!(
        warnings,
        [
            ColourWarning::TransparencyForbidden { glyph: glyph('C') },
            ColourWarning::TransparencyForbidden { glyph: glyph('D') },
        ]
    );
    let (bitmap, _) = rendered(bytes);
    let samples = [
        // DEST_OVER: the backdrop over the source where both are.
        (0.0, [500.0, 500.0], ORANGE),
        (0.0, [750.0, 750.0], BLUE),
        // SRC: the source alone, the backdrop nowhere.
        (1.0, [500.0, 500.0], BLUE),
        (1.0, [250.0, 250.0], WHITE),
        // SRC_IN and MULTIPLY: the outline, the box from 0 to 700.
        (2.0, [350.0, 350.0], TEXT_GREEN),
        (2.0, [850.0, 850.0], WHITE),
        (3.0, [350.0, 350.0], TEXT_GREEN),
    ];
    for (pen, unit, want) in samples {
        let got = pixel(&bitmap, at_units(pen, unit), 100.0);
        assert!(close(got, want, 2), "{pen} {unit:?}: {got:?}, not {want:?}");
    }
}

// ---- Bitmap glyphs: sbix, CBLC and CBDT -----------------------------------

/// A baseline JPEG of `width` × `height` RGB pixels, by this engine's own
/// encoder: the claim here is where a glyph's graphic is drawn, and the
/// colour each of its pixels is held to is the one this engine's decoder
/// gives it.
fn rgb_jpeg(width: u32, height: u32, pixels: &[[u8; 3]]) -> Vec<u8> {
    let data: Vec<u8> = pixels.iter().flatten().copied().collect();
    tinker_pdf_filters::jpeg_encode(
        &tinker_pdf_filters::JpegSource {
            width,
            height,
            colour: tinker_pdf_filters::JpegSourceColour::Rgb,
            stride: width as usize * 3,
            data: &data,
        },
        &tinker_pdf_filters::JpegOptions::default(),
    )
    .expect("an encodable raster")
}

/// The pixel `(x, y)` of a JPEG as this engine's decoder gives it.
fn jpeg_pixel(bytes: &[u8], x: usize, y: usize) -> [u8; 3] {
    let image = tinker_pdf_filters::jpeg_decode(bytes, 1 << 20).expect("decodes");
    let at = (y * image.width as usize + x) * 3;
    [image.data[at], image.data[at + 1], image.data[at + 2]]
}

/// An 8 × 8 picture of four 4 × 4 quadrants: `corner` at the top left, green
/// at the top right, blue at the bottom left, and `last` at half an alpha at
/// the bottom right.
fn quadrants(corner: [u8; 3], last: [u8; 3]) -> Vec<[u8; 4]> {
    let mut out = Vec::with_capacity(64);
    for y in 0..8 {
        for x in 0..8 {
            out.push(match (x < 4, y < 4) {
                (true, true) => [corner[0], corner[1], corner[2], 255],
                (false, true) => [GREEN[0], GREEN[1], GREEN[2], 255],
                (true, false) => [BLUE[0], BLUE[1], BLUE[2], 255],
                (false, false) => [last[0], last[1], last[2], HALF],
            });
        }
    }
    out
}

/// Each quadrant's middle pixel, `(i, j)` from the top left: a pixel whose
/// eight neighbours share its colour, where the design samples a bitmap.
const QUADRANT_MIDDLES: [(usize, usize); 4] = [(1, 1), (6, 1), (1, 6), (6, 6)];

/// The face the bitmap tests draw: `ABCD` at a thousand units, a full em
/// each, and one rectangle glyph whose box starts at (100, 200), its tables
/// made by `tables` from the face's glyph ids — `.notdef`, which has no
/// contour, `A` to `D`, and the rectangle — and its glyph count.
fn bitmap_face(tables: impl Fn([u16; 6], u16) -> Colour) -> (Face, [u16; 6]) {
    let base = Face::new("Fixture Bitmap", "ABCD").with_advance(1000);
    let letter = |c: char| base.glyph_of(c).expect("a covered letter");
    let ids = [
        0,
        letter('A'),
        letter('B'),
        letter('C'),
        letter('D'),
        base.colour_glyph(0),
    ];
    let count = base.glyph_count(1);
    let mut colour = tables(ids, count);
    colour.rectangles = vec![[100, 200, 600, 700]];
    (base.with_colour(colour), ids)
}

/// `glyphs`, each `(id, pen)`, drawn as one run of `face`'s colour glyphs at
/// [`RUN_SIZE`] from [`RUN_ORIGIN`], in a text colour of `0 0.5 0`, the face's
/// bitmaps at the strike `strike` picks: the document and what the face
/// warned.
fn bitmap_document(
    face: &Face,
    strike: tinker_pdf_font::StrikeChoice,
    glyphs: &[(u16, f64)],
    builder: DocumentBuilder,
) -> (Vec<u8>, Vec<ColourWarning>) {
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("the fixture face is a valid sfnt");
    let colour = ColourFace::new(&sfnt, PaletteChoice::Default).with_strike(strike);
    assert!(colour.has_colour());
    let mut builder = builder;
    assert!(colour.register(&mut builder, b"C0", b"FixtureBitmap"));
    assert!(colour.add_glyphs(&mut builder, b"C0", glyphs.iter().map(|(id, _)| *id)));
    let placed: Vec<PlacedGlyph<'_>> = glyphs
        .iter()
        .map(|&(id, pen)| PlacedGlyph {
            glyph: Glyph { id, text: "x" },
            x: pen * RUN_SIZE,
            rise: 0.0,
        })
        .collect();
    let mut content = b"0 0.5 0 rg\n".to_vec();
    assert!(builder.colour_glyph_run(
        &mut content,
        b"C0",
        RUN_SIZE,
        [1.0, 0.0, 0.0, 1.0, RUN_ORIGIN.0, RUN_ORIGIN.1],
        &placed
    ));
    builder.add_page(900.0, 100.0, |page| page.raw(&content));
    (built("a run of bitmap glyphs", builder), colour.warnings())
}

/// How many colour images a written document holds: image XObjects in
/// `DeviceRGB`, which every bitmap here is and no `/SMask` is.
fn colour_images(bytes: &[u8]) -> usize {
    let cos = CosDocument::open(bytes.to_vec()).expect("opens");
    (1..=cos.max_object_number())
        .filter_map(|num| cos.get(ObjRef { num, gen: 0 }).ok())
        .filter(|object| {
            object.as_stream().is_some_and(|stream| {
                name(&cos, &entry(&cos, &stream.dict, b"Subtype")) == b"Image"
                    && name(&cos, &entry(&cos, &stream.dict, b"ColorSpace")) == b"DeviceRGB"
            })
        })
        .count()
}

/// **FT-06.15's exit.** Bitmap glyphs drawn from each table at each strike
/// option: for every option the strike *The strike a glyph is drawn at* says
/// it picks, each glyph's picture placed where that strike's metrics put it —
/// an `sbix` graphic by its origin offsets in the strike's pixels from the
/// drawing position for a glyph with no contour and from its box's lower left
/// for one with contours, a `CBDT` one by its bearings from the pen — every
/// strike pixel `unitsPerEm / ppem` of the em, and at each quadrant's middle
/// the bitmap's own pixel over the page. A `dupe` draws the glyph it names,
/// a `jpg ` and a `tiff` graphic draw as a PNG does, against the pixels
/// this engine's decoders give, and a bitmap drawn by two glyphs and twice
/// is one image.
#[test]
fn bitmap_glyphs_draw_their_strike_where_its_metrics_put_it() {
    use tinker_pdf_font::StrikeChoice;
    // Each strike's own colour, at the top left of every picture it holds.
    let signature = |ppem: u16| match ppem {
        20 => RED,
        25 => PLUM,
        _ => AZURE,
    };
    let jpeg_pixels: Vec<[u8; 3]> = (0..256)
        .map(|at| match ((at % 16) < 8, (at / 16) < 8) {
            (true, true) => ORANGE,
            (false, true) => LEAF,
            (true, false) => AZURE,
            (false, false) => PLUM,
        })
        .collect();
    let jpeg = rgb_jpeg(16, 16, &jpeg_pixels);
    let tiff_pixels: Vec<[u8; 3]> = quadrants(LEAF, ORANGE)
        .iter()
        .map(|[r, g, b, _]| [*r, *g, *b])
        .collect();
    let tiff = rgb_tiff(8, 8, &tiff_pixels);

    // sbix: strikes of 20, 25 and 50 pixels an em, each holding `.notdef`
    // (no contour), `A`, `B` as a `dupe` of `A`, and the rectangle; the
    // largest also `C` as a JPEG and `D` as a TIFF.
    let sbix_offsets = |glyph: usize| -> [i16; 2] {
        match glyph {
            0 => [1, 3],
            5 => [-1, 2],
            _ => [2, 1],
        }
    };
    let pictures = |ppem: u16, glyph: usize| -> Vec<[u8; 4]> {
        let last = match glyph {
            0 => LEAF,
            5 => PLUM,
            _ => ORANGE,
        };
        quadrants(signature(ppem), last)
    };
    let (sbix_face, ids) = bitmap_face(|ids, count| {
        let strikes: Vec<(u16, Vec<(u16, SbixRecord)>)> = [20u16, 25, 50]
            .iter()
            .map(|&ppem| {
                let mut records = Vec::new();
                for at in [0usize, 1, 5] {
                    let png = rgba_png(8, 8, &pictures(ppem, at));
                    records.push((
                        ids[at],
                        SbixRecord::Graphic(sbix_offsets(at), *b"png ", png),
                    ));
                }
                records.push((ids[2], SbixRecord::Dupe(ids[1])));
                if ppem == 50 {
                    records.push((ids[3], SbixRecord::Graphic([0, 0], *b"jpg ", jpeg.clone())));
                    records.push((ids[4], SbixRecord::Graphic([1, -1], *b"tiff", tiff.clone())));
                }
                (ppem, records)
            })
            .collect();
        Colour {
            sbix: sbix_table(0x0001, &strikes, count),
            ..Colour::default()
        }
    });
    let run: Vec<(u16, f64)> = [0usize, 1, 2, 5, 3, 4, 1]
        .iter()
        .enumerate()
        .map(|(pen, &at)| (ids[at], pen as f64 * 1.2))
        .collect();
    for (choice, ppem) in [
        (StrikeChoice::Largest, 50u16),
        (StrikeChoice::AtLeast(22), 25),
        (StrikeChoice::AtLeast(60), 50),
        (StrikeChoice::Multiple(10), 20),
        (StrikeChoice::Nearest(30), 25),
        (StrikeChoice::Nearest(40), 50),
    ] {
        let (bytes, warnings) = bitmap_document(&sbix_face, choice, &run, DocumentBuilder::new());
        assert!(warnings.is_empty(), "{choice:?}: {warnings:?}");
        // `.notdef`, `A` and `B`'s one picture, the rectangle's, the JPEG and
        // the TIFF: `A` drawn twice and named by `B`'s `dupe` is one image.
        assert_eq!(colour_images(&bytes), 5, "{choice:?}");
        let (bitmap, _) = rendered(bytes);
        let scale = 1000.0 / f64::from(ppem);
        // A run's pens are in ems, as `bitmap_document` takes them.
        for (pen, &(id, pen_ems)) in run.iter().enumerate() {
            let at = ids.iter().position(|g| *g == id).expect("a fixture glyph");
            match at {
                3 => {
                    // The JPEG, from the largest strike whatever is asked:
                    // no other holds it.
                    let s = 1000.0 / 50.0;
                    for (i, j) in [(3usize, 3usize), (11, 3), (3, 11), (11, 11)] {
                        let unit = [(i as f64 + 0.5) * s, (16.0 - j as f64 - 0.5) * s];
                        let got = pixel(&bitmap, at_units(pen_ems, unit), 100.0);
                        let want = jpeg_pixel(&jpeg, i, j);
                        assert!(
                            close(got, want, 2),
                            "{choice:?}: jpeg ({i}, {j}): {got:?}, not {want:?}"
                        );
                    }
                }
                4 => {
                    let s = 1000.0 / 50.0;
                    for (i, j) in QUADRANT_MIDDLES {
                        let unit = [
                            (1.0 + i as f64 + 0.5) * s,
                            (-1.0 + 8.0 - j as f64 - 0.5) * s,
                        ];
                        let got = pixel(&bitmap, at_units(pen_ems, unit), 100.0);
                        let want = tiff_pixels[j * 8 + i];
                        assert!(
                            close(got, want, 2),
                            "{choice:?}: tiff ({i}, {j}): {got:?}, not {want:?}"
                        );
                    }
                }
                _ => {
                    // `B` is `A`'s picture at `A`'s offsets; the rectangle's
                    // starts from its box's corner, (100, 200).
                    let picture_of = if at == 2 { 1 } else { at };
                    let [ox, oy] = sbix_offsets(picture_of);
                    let base = if at == 5 { [100.0, 200.0] } else { [0.0, 0.0] };
                    let picture = pictures(ppem, picture_of);
                    for (i, j) in QUADRANT_MIDDLES {
                        let unit = [
                            base[0] + (f64::from(ox) + i as f64 + 0.5) * scale,
                            base[1] + (f64::from(oy) + 8.0 - j as f64 - 0.5) * scale,
                        ];
                        let [r, g, b, a] = picture[j * 8 + i];
                        let want = over([r, g, b], a, WHITE);
                        let got = pixel(&bitmap, at_units(pen_ems, unit), 100.0);
                        assert!(
                            close(got, want, 2),
                            "{choice:?}: glyph {id} pen {pen} ({i}, {j}) at {unit:?}: {got:?}, not {want:?}"
                        );
                    }
                }
            }
        }
    }

    // CBDT: strikes of 20 and 50 pixels an em, each holding `A` in format 17,
    // `C` in 18 and `D` in 19, its metrics in its index subtable.
    let bearings = |glyph: usize| -> [i8; 2] {
        match glyph {
            1 => [1, 7],
            3 => [-1, 6],
            _ => [2, 9],
        }
    };
    let cbdt_pictures = |ppem: u16, glyph: usize| -> Vec<[u8; 4]> {
        let last = match glyph {
            1 => ORANGE,
            3 => LEAF,
            _ => PLUM,
        };
        quadrants(signature(ppem), last)
    };
    let (cbdt_face, ids) = bitmap_face(|ids, _| {
        let strikes: Vec<([u8; 2], Vec<CbdtEntry>)> = [20u8, 50]
            .iter()
            .map(|&ppem| {
                let entries = [(1usize, 17u16), (3, 18), (4, 19)]
                    .iter()
                    .map(|&(at, format)| {
                        let [x, y] = bearings(at);
                        CbdtEntry {
                            glyph: ids[at],
                            format,
                            metrics: [8, 8, x as u8, y as u8, 10, 0, 0, 10],
                            png: rgba_png(8, 8, &cbdt_pictures(u16::from(ppem), at)),
                        }
                    })
                    .collect();
                ([ppem, ppem], entries)
            })
            .collect();
        let (cblc, cbdt) = cbdt_tables(&strikes);
        Colour {
            cblc,
            cbdt,
            ..Colour::default()
        }
    });
    let run: Vec<(u16, f64)> = [1usize, 3, 4]
        .iter()
        .enumerate()
        .map(|(pen, &at)| (ids[at], pen as f64 * 1.2))
        .collect();
    for (choice, ppem) in [
        (StrikeChoice::Largest, 50u16),
        (StrikeChoice::AtLeast(30), 50),
        (StrikeChoice::AtLeast(10), 20),
        (StrikeChoice::Nearest(25), 20),
        (StrikeChoice::Multiple(25), 50),
        (StrikeChoice::Multiple(20), 20),
    ] {
        let (bytes, warnings) = bitmap_document(&cbdt_face, choice, &run, DocumentBuilder::new());
        assert!(warnings.is_empty(), "{choice:?}: {warnings:?}");
        assert_eq!(colour_images(&bytes), 3, "{choice:?}");
        let (bitmap, _) = rendered(bytes);
        let scale = 1000.0 / f64::from(ppem);
        for &(id, pen_ems) in &run {
            let at = ids.iter().position(|g| *g == id).expect("a fixture glyph");
            let [bx, by] = bearings(at);
            let picture = cbdt_pictures(ppem, at);
            for (i, j) in QUADRANT_MIDDLES {
                // The top edge `horiBearingY` above the baseline, rows down.
                let unit = [
                    (f64::from(bx) + i as f64 + 0.5) * scale,
                    (f64::from(by) - j as f64 - 0.5) * scale,
                ];
                let [r, g, b, a] = picture[j * 8 + i];
                let want = over([r, g, b], a, WHITE);
                let got = pixel(&bitmap, at_units(pen_ems, unit), 100.0);
                assert!(
                    close(got, want, 2),
                    "{choice:?}: glyph {id} ({i}, {j}) at {unit:?}: {got:?}, not {want:?}"
                );
            }
        }
    }
}

/// Straight RGBA pixels as a `CBDT` uncompressed bitmap holds them
/// (*Uncompressed color bitmaps*): blue, green, red and alpha, each colour
/// channel premultiplied by the alpha and rounded.
fn premultiplied_bgra(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let times =
                |c: u8| u8::try_from((u32::from(c) * u32::from(a) + 127) / 255).expect("a level");
            [times(b), times(g), times(r), a]
        })
        .collect()
}

/// A `CBLC` and its `CBDT` of one strike at `ppem` pixels an em, bit depth 32
/// and horizontal metrics (*CblcHeader*, *BitmapSize record*,
/// *IndexSubtableList*), each glyph `(id, format, data)` an index subtable of
/// format 1 of its own whose glyph data, in `format`, is `data` as written.
fn uncompressed_cbdt(ppem: u8, glyphs: &[(u16, u16, Vec<u8>)]) -> (Vec<u8>, Vec<u8>) {
    let mut cbdt = vec![0, 3, 0, 0];
    let records = 8 * glyphs.len();
    let mut array = Vec::new();
    let mut subtables = Vec::new();
    for (glyph, format, data) in glyphs {
        let at = u32::try_from(cbdt.len()).expect("small");
        cbdt.extend_from_slice(data);
        array.extend_from_slice(&glyph.to_be_bytes());
        array.extend_from_slice(&glyph.to_be_bytes());
        array.extend_from_slice(
            &u32::try_from(records + subtables.len())
                .expect("small")
                .to_be_bytes(),
        );
        subtables.extend_from_slice(&1u16.to_be_bytes());
        subtables.extend_from_slice(&format.to_be_bytes());
        subtables.extend_from_slice(&at.to_be_bytes());
        subtables.extend_from_slice(&0u32.to_be_bytes());
        subtables.extend_from_slice(&u32::try_from(data.len()).expect("small").to_be_bytes());
    }
    array.extend_from_slice(&subtables);
    let first = glyphs.iter().map(|glyph| glyph.0).min().unwrap_or(0);
    let last = glyphs.iter().map(|glyph| glyph.0).max().unwrap_or(0);
    let mut cblc = vec![0, 3, 0, 0];
    cblc.extend_from_slice(&1u32.to_be_bytes());
    cblc.extend_from_slice(&56u32.to_be_bytes());
    cblc.extend_from_slice(&u32::try_from(array.len()).expect("small").to_be_bytes());
    cblc.extend_from_slice(&u32::try_from(glyphs.len()).expect("few").to_be_bytes());
    cblc.extend_from_slice(&0u32.to_be_bytes()); // colorRef
    cblc.extend_from_slice(&[0; 24]); // hori and vert SbitLineMetrics
    cblc.extend_from_slice(&first.to_be_bytes());
    cblc.extend_from_slice(&last.to_be_bytes());
    cblc.extend_from_slice(&[ppem, ppem, 32, 0x01]);
    cblc.extend_from_slice(&array);
    (cblc, cbdt)
}

/// **FT-06.21's exit.** `CBDT`'s inherited glyph data formats drawn as a
/// PNG glyph is: at a strike of 20 pixels an em, `A` in format 1 and `C` in
/// format 7, each eight by eight premultiplied BGRA pixels after its
/// metrics, `B` in format 6, opaque, and `D` in format 9, a composite of `A`
/// and `C` side by side; each placed by its bearings from the pen, every
/// strike pixel 50 units of the em, and at each quadrant's middle the pixel's
/// own colour, divided by its alpha, over the page. `D`'s two components are
/// the images `A` and `C` drew, so three images are written in all, and only
/// the translucent ones need a soft mask.
#[test]
fn an_uncompressed_cbdt_glyph_draws_its_pixels() {
    use tinker_pdf_font::StrikeChoice;
    let pictures = |glyph: usize| -> Vec<[u8; 4]> {
        match glyph {
            1 => quadrants(RED, ORANGE),
            2 => quadrants(LEAF, PLUM)
                .iter()
                .map(|&[r, g, b, _]| [r, g, b, 255])
                .collect(),
            _ => quadrants(PLUM, LEAF),
        }
    };
    let (face, ids) = bitmap_face(|ids, _| {
        let with = |metrics: &[u8], glyph: usize| -> Vec<u8> {
            let mut out = metrics.to_vec();
            out.extend(premultiplied_bgra(&pictures(glyph)));
            out
        };
        let mut composite = vec![8, 16, 2, 9, 18, 0, 0, 18];
        composite.extend_from_slice(&2u16.to_be_bytes());
        for (glyph, x) in [(ids[1], 0u8), (ids[3], 8)] {
            composite.extend_from_slice(&glyph.to_be_bytes());
            composite.extend_from_slice(&[x, 0]);
        }
        let (cblc, cbdt) = uncompressed_cbdt(
            20,
            &[
                (ids[1], 1, with(&[8, 8, 1, 7, 10], 1)),
                (ids[2], 6, with(&[8, 8, 0, 8, 10, 0, 0, 10], 2)),
                (ids[3], 7, with(&[8, 8, (-1i8) as u8, 6, 10, 0, 0, 10], 3)),
                (ids[4], 9, composite),
            ],
        );
        Colour {
            cblc,
            cbdt,
            ..Colour::default()
        }
    });
    let run: Vec<(u16, f64)> = [1usize, 2, 3, 4]
        .iter()
        .enumerate()
        .map(|(pen, &at)| (ids[at], pen as f64 * 1.2))
        .collect();
    let (bytes, warnings) =
        bitmap_document(&face, StrikeChoice::Largest, &run, DocumentBuilder::new());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(colour_images(&bytes), 3, "A's, B's and C's, D's reused");
    let cos = CosDocument::open(bytes.clone()).expect("opens");
    let masked = (1..=cos.max_object_number())
        .filter_map(|num| cos.get(ObjRef { num, gen: 0 }).ok())
        .filter(|object| {
            object.as_stream().is_some_and(|stream| {
                name(&cos, &entry(&cos, &stream.dict, b"ColorSpace")) == b"DeviceRGB"
                    && stream.dict.get(cos.intern(b"SMask")).is_some()
            })
        })
        .count();
    assert_eq!(masked, 2, "the opaque B needs no mask");
    let (bitmap, _) = rendered(bytes);
    let scale = 1000.0 / 20.0;
    // Each glyph's pixels: its own picture where it is a plain bitmap, `A`'s
    // and then `C`'s eight columns where it is the composite.
    let samples = |at: usize| -> Vec<([i32; 2], [u8; 4])> {
        let picture = |glyph: usize, dx: i32| {
            QUADRANT_MIDDLES
                .iter()
                .map(move |&(i, j)| ([dx + i as i32, j as i32], pictures(glyph)[j * 8 + i]))
        };
        match at {
            4 => picture(1, 0).chain(picture(3, 8)).collect(),
            _ => picture(at, 0).collect(),
        }
    };
    for (&(id, pen_ems), at) in run.iter().zip([1usize, 2, 3, 4]) {
        let [bx, by] = match at {
            1 => [1, 7],
            2 => [0, 8],
            3 => [-1, 6],
            _ => [2, 9],
        };
        for ([i, j], [r, g, b, a]) in samples(at) {
            // The top edge `horiBearingY` above the baseline, rows down.
            let unit = [
                (f64::from(bx + i) + 0.5) * scale,
                (f64::from(by - j) - 0.5) * scale,
            ];
            let want = over([r, g, b], a, WHITE);
            let got = pixel(&bitmap, at_units(pen_ems, unit), 100.0);
            assert!(
                close(got, want, 2),
                "glyph {id} ({i}, {j}) at {unit:?}: {got:?}, not {want:?}"
            );
        }
    }
}

/// `sbix`'s flags bit 1 draws the outline over the bitmap, in the text's
/// colour (*Header*); a graphic its decoder refuses, a type the chapter does
/// not define and a `dupe` of a `dupe` are named and drawn as the outline;
/// and under a profile that forbids transparency a PNG with an alpha, which
/// needs a soft mask, is drawn as the outline and named, and one without is
/// drawn.
#[test]
fn bitmap_glyphs_the_writer_cannot_draw_as_given_are_named() {
    use tinker_pdf::colour_glyphs::BitmapRefusal;
    use tinker_pdf_font::{SbixRefusal, StrikeChoice};
    let opaque: Vec<[u8; 4]> = quadrants(RED, ORANGE)
        .iter()
        .map(|[r, g, b, _]| [*r, *g, *b, 255])
        .collect();
    let (face, ids) = bitmap_face(|ids, count| {
        let records = vec![
            // `A`: an opaque picture; `B`: one with an alpha.
            (
                ids[1],
                SbixRecord::Graphic([2, 1], *b"png ", rgb_png(8, 8, &opaque)),
            ),
            (
                ids[2],
                SbixRecord::Graphic([2, 1], *b"png ", rgba_png(8, 8, &quadrants(RED, ORANGE))),
            ),
            // `C`: bytes no PNG reader reads; `D`: a `pdf ` graphic.
            (
                ids[3],
                SbixRecord::Graphic([0, 0], *b"png ", b"no picture".to_vec()),
            ),
            (
                ids[4],
                SbixRecord::Graphic([0, 0], *b"pdf ", b"%PDF".to_vec()),
            ),
            // The rectangle: a `dupe` of `.notdef`, itself a `dupe`.
            (ids[0], SbixRecord::Dupe(ids[5])),
            (ids[5], SbixRecord::Dupe(ids[0])),
        ];
        Colour {
            sbix: sbix_table(0x0001 | 0x0002, &[(20, records)], count),
            ..Colour::default()
        }
    });
    let run: Vec<(u16, f64)> = [1usize, 2, 3, 4, 5]
        .iter()
        .enumerate()
        .map(|(pen, &at)| (ids[at], pen as f64 * 1.2))
        .collect();
    let (bytes, warnings) =
        bitmap_document(&face, StrikeChoice::Largest, &run, DocumentBuilder::new());
    let named = |at: usize, refusal| ColourWarning::BitmapRefused {
        glyph: ids[at],
        refusal,
    };
    assert_eq!(
        warnings,
        [
            named(3, BitmapRefusal::Undecodable),
            named(4, BitmapRefusal::Sbix(SbixRefusal::GraphicType(*b"pdf "))),
            named(5, BitmapRefusal::Sbix(SbixRefusal::DupeChain)),
        ]
    );
    let (bitmap, _) = rendered(bytes);
    // Bit 1 set: `A` and `B` are each their bitmap with their box outline over
    // it, so the text's green covers the bitmap wherever the box does.
    for pen in [0.0, 1.2] {
        let got = pixel(&bitmap, at_units(pen, [150.0, 100.0]), 100.0);
        assert!(close(got, TEXT_GREEN, 2), "{pen}: {got:?}");
    }
    // `C`, `D` and the rectangle drawn as their outlines.
    for (pen, unit) in [
        (2.4, [350.0, 350.0]),
        (3.6, [350.0, 350.0]),
        (4.8, [350.0, 450.0]),
    ] {
        let got = pixel(&bitmap, at_units(pen, unit), 100.0);
        assert!(close(got, TEXT_GREEN, 2), "{pen}: {got:?}");
    }

    // A part 1 profile, the outline not asked for: `A` draws its opaque
    // bitmap, `B` needs a soft mask and is its outline.
    let (face, ids) = bitmap_face(|ids, count| {
        let records = vec![
            (
                ids[1],
                SbixRecord::Graphic([2, 1], *b"png ", rgb_png(8, 8, &opaque)),
            ),
            (
                ids[2],
                SbixRecord::Graphic([2, 1], *b"png ", rgba_png(8, 8, &quadrants(RED, ORANGE))),
            ),
        ];
        Colour {
            sbix: sbix_table(0x0001, &[(20, records)], count),
            ..Colour::default()
        }
    });
    let builder = DocumentBuilder::archival(tinker_pdf_cos::ArchivalProfile {
        part: tinker_pdf_cos::ArchivalPart::One,
        level: Some(tinker_pdf_cos::ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: tinker_pdf_cos::DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    let run = [(ids[1], 0.0), (ids[2], 1.2)];
    let (bytes, warnings) = bitmap_document(&face, StrikeChoice::Largest, &run, builder);
    assert_eq!(
        warnings,
        [ColourWarning::TransparencyForbidden { glyph: ids[2] }]
    );
    let (bitmap, _) = rendered(bytes);
    // `A`'s top left quadrant, red, at (2, 1) pixels of 50 units; `B` its
    // outline, the box from 0 to 700, in the text's green.
    let red_middle = [(2.0 + 1.5) * 50.0, (1.0 + 8.0 - 1.5) * 50.0];
    assert!(close(
        pixel(&bitmap, at_units(0.0, red_middle), 100.0),
        RED,
        2
    ));
    assert!(close(
        pixel(&bitmap, at_units(1.2, [350.0, 350.0]), 100.0),
        TEXT_GREEN,
        2
    ));
}

// ---- SVG glyphs ------------------------------------------------------------

/// A face covering `ABCD`, a full em each, whose `SVG ` table holds
/// `document` for glyphs 1 to 4 — `A` to `D` — and whose `CPAL` is `cpal`.
fn svg_face(document: Vec<u8>, cpal: Vec<u8>) -> Face {
    let base = Face::new("Fixture SVG", "ABCD").with_advance(1000);
    let (first, last) = (
        base.glyph_of('A').expect("covered"),
        base.glyph_of('D').expect("covered"),
    );
    base.with_colour(Colour {
        svg: svg_table(&[(first, last, document)]),
        cpal,
        ..Colour::default()
    })
}

/// Two glyphs of one document, each with what it references: `glyph1` a
/// blue path and a `<use>` of a green square, `glyph2` a rectangle filled
/// with a red-to-blue gradient across its own box and the square again,
/// moved, over it. Font units, the y axis down, the baseline at 0.
const TWO_GLYPHS: &str = r##"<svg version="1.1" xmlns="http://www.w3.org/2000/svg"
    xmlns:xlink="http://www.w3.org/1999/xlink">
  <defs>
    <linearGradient id="grad"><stop offset="0" stop-color="#ff0000"/>
      <stop offset="1" stop-color="#0000ff"/></linearGradient>
    <rect id="square" width="300" height="300" fill="#00ff00"/>
  </defs>
  <g id="glyph1">
    <path d="M100 -100 H500 V-500 H100 Z" fill="#0000ff"/>
    <use xlink:href="#square" x="100" y="-900"/>
  </g>
  <g id="glyph2">
    <rect x="100" y="-800" width="800" height="600" fill="url(#grad)"/>
    <use xlink:href="#square" x="600" y="-900"/>
  </g>
</svg>"##;

/// The colour [`TWO_GLYPHS`] gives glyph `n` at `unit`, glyph space with
/// the y axis up, over the white page: its markup read by hand — the
/// shapes' boxes flipped about the baseline, the gradient SVG's sRGB ramp
/// across its rectangle's box (§13.2.2, `objectBoundingBox`), and what is
/// drawn later over what is drawn earlier.
fn two_glyphs_at(n: u16, [x, y]: [f64; 2]) -> [u8; 3] {
    let inside = |rect: [f64; 4]| x > rect[0] && x < rect[2] && y > rect[1] && y < rect[3];
    match n {
        1 if inside([100.0, 600.0, 400.0, 900.0]) => GREEN,
        1 if inside([100.0, 100.0, 500.0, 500.0]) => BLUE,
        2 if inside([600.0, 600.0, 900.0, 900.0]) => GREEN,
        2 if inside([100.0, 200.0, 900.0, 800.0]) => {
            let t = (x - 100.0) / 800.0;
            [
                (255.0 * (1.0 - t)).round() as u8,
                0,
                (255.0 * t).round() as u8,
            ]
        }
        _ => WHITE,
    }
}

/// **FT-06.16's exit.** Two glyphs of one `SVG ` document — a filled path,
/// a gradient and a `<use>` — each drawn through the book's scene writer
/// under the flip into font units, plain and gzip-encoded alike: at sample
/// points in each shape and outside them, each at a device pixel's centre,
/// the colour the test reads off the markup, within FT-06.1's two levels for
/// a fill and three for the gradient; and the text `AB` extracts.
#[cfg(feature = "svg")]
#[test]
fn svg_glyphs_draw_their_document() {
    for document in [TWO_GLYPHS.as_bytes().to_vec(), gzip(TWO_GLYPHS.as_bytes())] {
        let face = svg_face(document, Vec::new());
        let (bytes, warnings) =
            colour_document(&face, "AB", PaletteChoice::Default, DocumentBuilder::new());
        assert!(warnings.is_empty(), "{warnings:?}");
        let (bitmap, text) = rendered(bytes);
        assert_eq!(text, "AB");
        let samples: [(u16, [f64; 2], u8); 9] = [
            (1, [300.0, 300.0], 2),
            (1, [250.0, 750.0], 2),
            (1, [700.0, 300.0], 2),
            (1, [700.0, 750.0], 2),
            (2, [300.0, 400.0], 3),
            (2, [500.0, 300.0], 3),
            (2, [820.0, 450.0], 3),
            (2, [750.0, 750.0], 2),
            (2, [300.0, 850.0], 2),
        ];
        for (n, unit, tolerance) in samples {
            let pen = f64::from(n - 1);
            let point = at_units(pen, unit);
            let (x, y) = (
                (point.0 * SCALE) as usize,
                ((100.0 - point.1) * SCALE) as usize,
            );
            let want = two_glyphs_at(n, unit_at(pen, x, y));
            let got = pixel_at(&bitmap, x, y);
            assert!(
                close(got, want, tolerance),
                "glyph {n} at {unit:?}: {got:?}, not {want:?}"
            );
        }
    }
}

/// **A build that has no reader of SVG draws the outline of a glyph that its font has a
/// document for**, and says so of each.
#[cfg(not(feature = "svg"))]
#[test]
fn an_svg_glyph_is_its_outline_where_nothing_reads_svg() {
    use tinker_pdf::colour_glyphs::SvgGlyphRefusal;
    let face = svg_face(TWO_GLYPHS.as_bytes().to_vec(), Vec::new());
    let (bytes, warnings) =
        colour_document(&face, "AB", PaletteChoice::Default, DocumentBuilder::new());
    let left_out = ['A', 'B'].map(|letter| ColourWarning::SvgRefused {
        glyph: face.glyph_of(letter).expect("covered"),
        refusal: SvgGlyphRefusal::NotInThisBuild,
    });
    assert_eq!(warnings, left_out);
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, "AB");
    for pen in [0.0, 1.0] {
        let outline = pixel(&bitmap, at_units(pen, [350.0, 350.0]), 100.0);
        assert!(close(outline, TEXT_GREEN, 2), "{outline:?}");
    }
}

/// An `SVG ` glyph takes its palette and the text's colour as the SVG
/// chapter's *Color palettes* and *Colors* say: `var(--color1)` the chosen
/// palette's entry 1, its alpha multiplied into the shape's opacity, a
/// variable past the palette its fallback, and `currentColor` the colour the
/// text is shown in — unless the document sets a `color`, which it then is.
#[cfg(feature = "svg")]
#[test]
fn svg_glyphs_take_the_palette_and_the_text_colour() {
    let document = r##"<svg version="1.1" xmlns="http://www.w3.org/2000/svg">
  <rect id="glyph1" x="100" y="-900" width="800" height="800" fill="var(--color1, #000000)"/>
  <rect id="glyph2" x="100" y="-900" width="800" height="800" fill="currentColor"/>
  <rect id="glyph3" x="100" y="-900" width="800" height="800" fill="var(--color9, #ff0000)"/>
  <g id="glyph4" color="#0000ff">
    <rect x="100" y="-900" width="800" height="800" fill="currentColor"/>
  </g>
</svg>"##;
    let palette = cpal(&[vec![[255, 0, 0, 255], [AZURE[0], AZURE[1], AZURE[2], HALF]]]);
    let face = svg_face(document.as_bytes().to_vec(), palette);
    let (bytes, warnings) = colour_document(
        &face,
        "ABCD",
        PaletteChoice::Default,
        DocumentBuilder::new(),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, "ABCD");
    for (pen, want) in [
        (0.0, over(AZURE, HALF, WHITE)),
        (1.0, TEXT_GREEN),
        (2.0, RED),
        (3.0, BLUE),
    ] {
        let got = pixel(&bitmap, at_units(pen, [500.0, 500.0]), 100.0);
        assert!(close(got, want, 2), "{pen}: {got:?}, not {want:?}");
    }
}

/// What an `SVG ` glyph's document cannot give is named as the table or the
/// scene names it: the elements the SVG chapter forbids drawn as nothing —
/// `<text>`, and `<a>` with what it holds — the rest drawn; a glyph whose
/// element is missing, a document past its table and a gzip member that does
/// not check drawn as the outline.
#[cfg(feature = "svg")]
#[test]
fn what_an_svg_glyphs_document_cannot_give_is_named() {
    use tinker_pdf::colour_glyphs::SvgGlyphRefusal;
    use tinker_pdf_font::SvgRefusal;
    let document = r##"<svg version="1.1" xmlns="http://www.w3.org/2000/svg">
  <g id="glyph1">
    <text x="0" y="-100">x</text>
    <a><rect x="100" y="-900" width="800" height="800"/></a>
    <rect x="100" y="-500" width="300" height="300" fill="#00ff00"/>
  </g>
</svg>"##;
    let face = svg_face(document.as_bytes().to_vec(), Vec::new());
    let (bytes, warnings) =
        colour_document(&face, "AB", PaletteChoice::Default, DocumentBuilder::new());
    let a = face.glyph_of('A').expect("covered");
    let b = face.glyph_of('B').expect("covered");
    for name in ["text", "a"] {
        assert!(
            warnings.contains(&ColourWarning::SvgWarning {
                glyph: a,
                warning: tinker_pdf_svg::Warning::ElementRestricted(name.to_owned()),
            }),
            "{name}: {warnings:?}"
        );
    }
    assert!(warnings.contains(&ColourWarning::SvgRefused {
        glyph: b,
        refusal: SvgGlyphRefusal::Scene(tinker_pdf_svg::Refusal::IdUnresolved),
    }));
    let (bitmap, _) = rendered(bytes);
    // `A`: the green square alone, the `<a>`'s black rectangle nowhere.
    assert!(close(
        pixel(&bitmap, at_units(0.0, [250.0, 350.0]), 100.0),
        GREEN,
        2
    ));
    assert!(close(
        pixel(&bitmap, at_units(0.0, [700.0, 700.0]), 100.0),
        WHITE,
        2
    ));
    // `B`: its outline, the box from 0 to 700, in the text's colour.
    assert!(close(
        pixel(&bitmap, at_units(1.0, [350.0, 350.0]), 100.0),
        TEXT_GREEN,
        2
    ));

    // A document the table cannot hand back: one whose length runs past the
    // table, and a gzip member whose CRC does not check.
    let mut past = svg_table(&[(1, 4, document.as_bytes().to_vec())]);
    let length_at = 10 + 2 + 8;
    let longer = u32::try_from(document.len() + 100).expect("small");
    past[length_at..length_at + 4].copy_from_slice(&longer.to_be_bytes());
    let mut broken = gzip(document.as_bytes());
    let crc_at = broken.len() - 8;
    broken[crc_at] ^= 0xFF;
    for (table, malformed) in [(past, true), (svg_table(&[(1, 4, broken)]), false)] {
        let base = Face::new("Fixture SVG", "ABCD").with_advance(1000);
        let face = base.with_colour(Colour {
            svg: table,
            ..Colour::default()
        });
        let (bytes, warnings) =
            colour_document(&face, "A", PaletteChoice::Default, DocumentBuilder::new());
        let refused = warnings.iter().any(|w| match w {
            ColourWarning::SvgRefused {
                glyph,
                refusal: SvgGlyphRefusal::Document(why),
            } if *glyph == a => {
                if malformed {
                    *why == SvgRefusal::Malformed
                } else {
                    matches!(why, SvgRefusal::Gzip(_))
                }
            }
            _ => false,
        });
        assert!(refused, "{warnings:?}");
        let (bitmap, _) = rendered(bytes);
        assert!(close(
            pixel(&bitmap, at_units(0.0, [350.0, 350.0]), 100.0),
            TEXT_GREEN,
            2
        ));
    }
}

/// Under a profile that forbids transparency an opaque `SVG ` glyph is drawn,
/// and one whose shape is translucent is drawn as its outline and named.
#[cfg(feature = "svg")]
#[test]
fn a_translucent_svg_glyph_under_a_profile_without_transparency_is_drawn_as_the_outline() {
    let document = r##"<svg version="1.1" xmlns="http://www.w3.org/2000/svg">
  <rect id="glyph1" x="100" y="-900" width="800" height="800" fill="#ff0000"/>
  <rect id="glyph2" x="100" y="-900" width="800" height="800" fill="#ff0000" fill-opacity="0.5"/>
</svg>"##;
    let face = svg_face(document.as_bytes().to_vec(), Vec::new());
    let builder = DocumentBuilder::archival(tinker_pdf_cos::ArchivalProfile {
        part: tinker_pdf_cos::ArchivalPart::One,
        level: Some(tinker_pdf_cos::ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: tinker_pdf_cos::DeviceSpace::Rgb,
        output_condition: "Custom".to_string(),
        language: None,
    });
    let (bytes, warnings) = colour_document(&face, "AB", PaletteChoice::Default, builder);
    let b = face.glyph_of('B').expect("covered");
    assert_eq!(
        warnings,
        [ColourWarning::TransparencyForbidden { glyph: b }]
    );
    let (bitmap, _) = rendered(bytes);
    assert!(close(
        pixel(&bitmap, at_units(0.0, [500.0, 500.0]), 100.0),
        RED,
        2
    ));
    assert!(close(
        pixel(&bitmap, at_units(1.0, [350.0, 350.0]), 100.0),
        TEXT_GREEN,
        2
    ));
}

/// What version 1 cannot draw falls to the glyph's next table, named: a
/// gradient whose colour line names the text's own colour, which a procedure
/// every run shares cannot state, a graph that is not bounded and has no clip
/// box, and a palette entry the palette lacks; a graph bounded only by its
/// clip box draws inside it; and a table refused for a cycle is named, the
/// rest of the graph drawn.
#[test]
fn version_1_graphs_it_cannot_draw_fall_to_the_next_table_and_are_named() {
    let face = v1_face(
        "ABCDE",
        |rect, letter| {
            let foreground = V1::Linear {
                line: line(PAD, &[(0.0, 0), (1.0, FOREGROUND)]),
                points: [[0, 0], [1000, 0], [0, 1000]],
                variable: false,
            };
            vec![
                ('A', V1::Glyph(rect(0), Box::new(foreground))),
                ('B', V1::Solid(0, 1.0)),
                ('C', V1::Solid(0, 1.0)),
                ('D', filled(rect(0), 9)),
                (
                    'E',
                    V1::Layers(vec![filled(rect(0), 1), V1::ColrGlyph(letter('E'))]),
                ),
            ]
        },
        &[('C', [100, 100, 400, 400])],
    );
    let (bytes, warnings) = colour_document(
        &face,
        "ABCDE",
        PaletteChoice::Default,
        DocumentBuilder::new(),
    );
    let glyph = |c| face.glyph_of(c).expect("covered");
    assert!(warnings.contains(&ColourWarning::ForegroundStop { glyph: glyph('A') }));
    assert!(warnings.contains(&ColourWarning::Unbounded { glyph: glyph('B') }));
    assert!(warnings.contains(&ColourWarning::PaletteEntryMissing {
        glyph: glyph('D'),
        entry: 9,
    }));
    assert!(
        warnings.iter().any(|w| matches!(
            w,
            ColourWarning::Read {
                glyph,
                warning: tinker_pdf_font::colr::ColrWarning::PaintRefused(
                    tinker_pdf_font::colr::ColrRefusal::Cycle { .. }
                ),
            } if *glyph == face.glyph_of('E').expect("covered")
        )),
        "{warnings:?}"
    );
    let (bitmap, text) = rendered(bytes);
    assert_eq!(text, "ABCDE");
    let samples = [
        // A, B and D: each its own outline, the box from 0 to 700, in the
        // text's colour.
        (0.0, [350.0, 350.0], TEXT_GREEN),
        (0.0, [850.0, 850.0], WHITE),
        (1.0, [350.0, 350.0], TEXT_GREEN),
        (3.0, [350.0, 350.0], TEXT_GREEN),
        // C: red inside its clip box only.
        (2.0, [250.0, 250.0], RED),
        (2.0, [600.0, 600.0], WHITE),
        // E: its first layer, the cycle drawn as nothing.
        (4.0, [300.0, 300.0], BLUE),
        (4.0, [700.0, 700.0], WHITE),
    ];
    for (pen, unit, want) in samples {
        let got = pixel(&bitmap, at_units(pen, unit), 100.0);
        assert!(close(got, want, 2), "{pen} {unit:?}: {got:?}, not {want:?}");
    }
}

/// `LayersOfOne` nested `depth` times over `leaf`: one table at each level,
/// its two slots naming the level below, so the paths double at each.
fn fan_out(depth: usize, leaf: V1) -> V1 {
    (0..depth).fold(leaf, |below, _| V1::LayersOfOne(2, Box::new(below)))
}

/// A table that many parents name and that draws only inside its own
/// outlines is written once, as a form each parent draws: twenty levels of a
/// layer list naming the level below twice is a million paths and a page of
/// a few kilobytes, painting its square red.
#[test]
fn a_table_shared_by_many_parents_is_written_once() {
    let face = v1_face(
        "A",
        |rect, _| vec![('A', fan_out(20, filled(rect(0), 0)))],
        &[],
    );
    let (bytes, warnings) =
        colour_document(&face, "A", PaletteChoice::Default, DocumentBuilder::new());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(bytes.len() < 1 << 16, "{} bytes", bytes.len());
    let (bitmap, _) = rendered(bytes);
    assert!(close(
        pixel(&bitmap, at_units(0.0, [300.0, 300.0]), 100.0),
        RED,
        2
    ));
    assert!(close(
        pixel(&bitmap, at_units(0.0, [700.0, 700.0]), 100.0),
        WHITE,
        2
    ));
}

/// The same fan-out with a fill below it that no outline of its own bounds —
/// the clip is the glyph's, above the fan — cannot be one form, and its
/// million paths pass `MAX_DRAWN_PAINTS`: the glyph is drawn as its outline
/// and named (ruling 1).
#[test]
fn a_fan_out_past_the_walk_budget_is_named() {
    let face = v1_face(
        "A",
        |rect, _| {
            vec![(
                'A',
                V1::Glyph(rect(0), Box::new(fan_out(20, V1::Solid(0, 1.0)))),
            )]
        },
        &[],
    );
    let (bytes, warnings) =
        colour_document(&face, "A", PaletteChoice::Default, DocumentBuilder::new());
    let a = face.glyph_of('A').expect("covered");
    assert_eq!(warnings, [ColourWarning::GraphTooLarge { glyph: a }]);
    let (bitmap, _) = rendered(bytes);
    assert!(close(
        pixel(&bitmap, at_units(0.0, [350.0, 350.0]), 100.0),
        TEXT_GREEN,
        2
    ));
}

/// `MULTIPLY` composites nested `depth` deep, each the one below as its
/// source over the blue square as its backdrop, the red square innermost.
fn multiplied(depth: usize, rect: u16) -> V1 {
    (0..depth).fold(filled(rect, 0), |below, _| {
        V1::Composite(Box::new(below), 23, Box::new(filled(rect, 1)))
    })
}

/// A blend composite is two levels of groups — its own, and its source's
/// inside it. This engine draws content sixteen streams below a page
/// (`MAX_FORM_DEPTH`), the glyph's procedure and its own form two of them:
/// composites nested within the other fourteen are drawn, red multiplied by
/// blue to black, and one composite past them the glyph is drawn as its
/// outline and named, where the levels past the depth would otherwise draw
/// nothing and say nothing.
#[test]
fn composites_nested_past_the_forms_drawn_are_named() {
    let levels = tinker_pdf_content::MAX_FORM_DEPTH as usize - 2;
    let within = levels / 2;
    for (depth, named) in [(within, false), (within + 1, true)] {
        let face = v1_face("A", |rect, _| vec![('A', multiplied(depth, rect(0)))], &[]);
        let (bytes, warnings) =
            colour_document(&face, "A", PaletteChoice::Default, DocumentBuilder::new());
        let a = face.glyph_of('A').expect("covered");
        let (bitmap, _) = rendered(bytes);
        let got = pixel(&bitmap, at_units(0.0, [300.0, 300.0]), 100.0);
        if named {
            assert_eq!(warnings, [ColourWarning::GraphTooLarge { glyph: a }]);
            assert!(close(got, TEXT_GREEN, 2), "{depth}: {got:?}");
        } else {
            assert!(warnings.is_empty(), "{depth}: {warnings:?}");
            assert!(close(got, [0, 0, 0], 2), "{depth}: {got:?}");
        }
    }
}

// ---- The price (FT-06.17a) ------------------------------------------------

/// The table [`colour_glyph_costs`] writes, committed beside this file:
/// ruling 16 puts a measured figure in data, and the design doc names this
/// file and the rule each row is measured by.
const COSTS: &str = include_str!("colour_glyph_costs.tsv");

/// The cost table's header: the census's part, the case a row measures, the
/// figure and its value.
const COSTS_HEADER: &str = "part\tcase\tfigure\tvalue";

/// The vector tables the census prices, in [`vector_fixtures`]' order.
const VECTOR_CASES: [&str; 3] = ["COLR version 0", "COLR version 1", "SVG"];

/// The bitmap tables the census prices, in [`strike_fixtures`]' order.
const BITMAP_CASES: [&str; 2] = ["sbix", "CBDT"];

/// The bitmap fixtures' strikes, in pixels per em, up to the largest whose
/// top bearing a `CBDT` glyph's `SmallGlyphMetrics` can state.
const COST_STRIKES: [u16; 4] = [16, 32, 64, 128];

/// FT-06.1's candidate resolutions for an inexpressible composite drawn as
/// an image of its glyph, in pixels to the em (`docs/design/colour-fonts.md`,
/// (c)).
const IMAGE_RESOLUTIONS: [u32; 4] = [64, 128, 256, 512];

/// The composite modes that mix the source's colour with the backdrop's —
/// one over the other, the four that sum two terms, and the fifteen blends —
/// each of which (d) holds over encoded components against linear light.
const MIXING: [u8; 21] = [
    3, 4, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27,
];

/// The name *Format 32: PaintComposite*'s `CompositeMode` enumeration gives
/// mode `mode`.
fn mode_name(mode: u8) -> &'static str {
    const NAMES: [&str; 28] = [
        "COMPOSITE_CLEAR",
        "COMPOSITE_SRC",
        "COMPOSITE_DEST",
        "COMPOSITE_SRC_OVER",
        "COMPOSITE_DEST_OVER",
        "COMPOSITE_SRC_IN",
        "COMPOSITE_DEST_IN",
        "COMPOSITE_SRC_OUT",
        "COMPOSITE_DEST_OUT",
        "COMPOSITE_SRC_ATOP",
        "COMPOSITE_DEST_ATOP",
        "COMPOSITE_XOR",
        "COMPOSITE_PLUS",
        "COMPOSITE_SCREEN",
        "COMPOSITE_OVERLAY",
        "COMPOSITE_DARKEN",
        "COMPOSITE_LIGHTEN",
        "COMPOSITE_COLOR_DODGE",
        "COMPOSITE_COLOR_BURN",
        "COMPOSITE_HARD_LIGHT",
        "COMPOSITE_SOFT_LIGHT",
        "COMPOSITE_DIFFERENCE",
        "COMPOSITE_EXCLUSION",
        "COMPOSITE_MULTIPLY",
        "COMPOSITE_HSL_HUE",
        "COMPOSITE_HSL_SATURATION",
        "COMPOSITE_HSL_COLOR",
        "COMPOSITE_HSL_LUMINOSITY",
    ];
    NAMES[usize::from(mode)]
}

/// The books committed under `tests/epub`, by file name in byte order.
fn committed_books() -> Vec<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("epub");
    let mut books: Vec<String> = std::fs::read_dir(&dir)
        .expect("tests/epub reads")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".epub"))
        .collect();
    books.sort();
    books
}

/// Every row the census writes, in its order: its part, its case and its
/// figure. The committed table holds these and no others.
fn cost_cases() -> Vec<[String; 3]> {
    let row = |part: &str, case: &str, figure: &str| {
        [part.to_owned(), case.to_owned(), figure.to_owned()]
    };
    let mut rows = vec![row("baseline", "an empty page", "document bytes")];
    for case in VECTOR_CASES {
        rows.push(row("vector", case, "bytes added as its outline"));
        rows.push(row("vector", case, "bytes added in colour"));
    }
    for case in BITMAP_CASES {
        rows.push(row("strike", case, "bytes added as its outline"));
        for ppem in COST_STRIKES {
            rows.push(row("strike", case, &format!("bytes added at {ppem} ppem")));
        }
    }
    for mode in INEXPRESSIBLE {
        let case = mode_name(mode);
        rows.push(row("inexpressible", case, "bytes added source-over"));
        for per_em in IMAGE_RESOLUTIONS {
            rows.push(row(
                "inexpressible",
                case,
                &format!("bytes added as an image at {per_em} px/em"),
            ));
        }
        rows.push(row(
            "inexpressible",
            case,
            "largest error of source-over, levels",
        ));
    }
    for mode in MIXING {
        rows.push(row(
            "encoded",
            mode_name(mode),
            "largest difference from linear light, levels",
        ));
    }
    for book in committed_books() {
        rows.push(row("books", &book, "faces"));
        rows.push(row("books", &book, "colour tables"));
    }
    rows
}

/// A page of the size every census document is, with the text colour every
/// run here is shown in and nothing else: what each figure counts the bytes
/// a glyph adds from.
fn empty_document() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(900.0, 100.0, |page| page.raw(b"0 0.5 0 rg\n"));
    built("an empty page", builder)
}

/// `text` in `face` as a writer without colour glyphs writes it: the face
/// embedded as a composite font, cut to the glyphs drawn, and its outlines
/// filled in the text's colour, through `shaping::write_run` with no colour
/// face, on [`colour_document`]'s page.
fn outline_document(face: &Face, text: &str) -> Vec<u8> {
    let program = face.build();
    let sfnt = Sfnt::parse(&program).expect("the fixture face is a valid sfnt");
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"FixtureOutlines", &program));
    let mut content = b"0 0.5 0 rg\n".to_vec();
    assert!(write_run(
        &mut builder,
        &mut content,
        &Run {
            font: b"F0",
            shaper: Shaper::new(&sfnt),
            size: RUN_SIZE,
            matrix: [1.0, 0.0, 0.0, 1.0, RUN_ORIGIN.0, RUN_ORIGIN.1],
            text,
            direction: BaseDirection::LeftToRight,
            colour: None,
        },
    ));
    builder.add_page(900.0, 100.0, |page| page.raw(&content));
    built("a run of outlines", builder)
}

/// The vector fixtures the census prices, each a face and the text whose one
/// glyph it draws, in [`VECTOR_CASES`]' order: [`layered_face`]'s three
/// version 0 layers; a version 1 glyph of three layers as a colour emoji is
/// commonly built — the em under a radial gradient, a square in a solid and
/// a bar under a linear gradient; and [`TWO_GLYPHS`]' second `SVG ` glyph, a
/// rectangle under a gradient and a `<use>`.
fn vector_fixtures() -> [(Face, &'static str); 3] {
    let version_1 = v1_face(
        "A",
        |rect, _| {
            vec![(
                'A',
                V1::Layers(vec![
                    V1::Glyph(
                        rect(2),
                        Box::new(V1::Radial {
                            line: line(PAD, &[(0.0, 3), (1.0, 0)]),
                            circles: [([400, 600], 0), ([500, 500], 500)],
                            variable: false,
                        }),
                    ),
                    filled(rect(0), 1),
                    V1::Glyph(
                        rect(4),
                        Box::new(V1::Linear {
                            line: line(PAD, &[(0.0, 4), (1.0, 5)]),
                            points: [[400, 100], [600, 100], [400, 400]],
                            variable: false,
                        }),
                    ),
                ]),
            )]
        },
        &[],
    );
    [
        (layered_face(), "A"),
        (version_1, "A"),
        (svg_face(TWO_GLYPHS.as_bytes().to_vec(), Vec::new()), "B"),
    ]
}

/// A strike's picture, `size` pixels each way, row-major from the top, drawn
/// by integer formula as a colour emoji commonly is: a disc shaded from a
/// yellow centre to an orange rim, two brown eyes and a brown mouth on it,
/// and transparent outside it.
fn emoji_picture(size: u16) -> Vec<[u8; 4]> {
    let s = i64::from(size);
    // In half pixels from the centre: the rim, the eyes' centres and radius.
    let rim = (s - 2) * (s - 2);
    let (eye_x, eye_y, eye) = (7 * s / 10, -3 * s / 10, 16 * s / 100);
    let mut out = Vec::new();
    for y in 0..s {
        for x in 0..s {
            let (dx, dy) = (2 * x + 1 - s, 2 * y + 1 - s);
            let reach = dx * dx + dy * dy;
            let on_eye = |cx: i64| (dx - cx).pow(2) + (dy - eye_y).pow(2) <= eye * eye;
            let on_mouth = (4 * s / 10..=6 * s / 10).contains(&dy) && dx.abs() <= 6 * s / 10;
            out.push(if reach > rim {
                [0, 0, 0, 0]
            } else if on_eye(eye_x) || on_eye(-eye_x) || on_mouth {
                [90, 50, 20, 255]
            } else {
                let t = reach * 255 / rim;
                let fall = |from: i64, by: i64| u8::try_from(from - t * by / 255).expect("a level");
                [255, fall(220, 90), fall(60, 40), 255]
            });
        }
    }
    out
}

/// The bitmap fixtures the census prices, in [`BITMAP_CASES`]' order, each
/// with the glyph it draws: [`bitmap_face`]'s `A` carrying
/// [`emoji_picture`] as a PNG at every strike of [`COST_STRIKES`], in an
/// `sbix` with its origin at the glyph's box and in a `CBLC` and `CBDT` of
/// format 17, the picture's top 13 sixteenths of the strike over the
/// baseline.
fn strike_fixtures() -> [(Face, u16); 2] {
    let pictures: Vec<(u16, Vec<u8>)> = COST_STRIKES
        .iter()
        .map(|&ppem| {
            let side = u32::from(ppem);
            (ppem, rgba_png(side, side, &emoji_picture(ppem)))
        })
        .collect();
    let (sbix, ids) = bitmap_face(|ids, count| {
        let strikes: Vec<(u16, Vec<(u16, SbixRecord)>)> = pictures
            .iter()
            .map(|(ppem, png)| {
                (
                    *ppem,
                    vec![(ids[1], SbixRecord::Graphic([0, 0], *b"png ", png.clone()))],
                )
            })
            .collect();
        Colour {
            sbix: sbix_table(0x0001, &strikes, count),
            ..Colour::default()
        }
    });
    let (cbdt, _) = bitmap_face(|ids, _| {
        let strikes: Vec<([u8; 2], Vec<CbdtEntry>)> = pictures
            .iter()
            .map(|(ppem, png)| {
                let side = u8::try_from(*ppem).expect("a small strike");
                (
                    [side, side],
                    vec![CbdtEntry {
                        glyph: ids[1],
                        format: 17,
                        metrics: [side, side, 0, side / 16 * 13, side, 0, 0, 0],
                        png: png.clone(),
                    }],
                )
            })
            .collect();
        let (cblc, cbdt) = cbdt_tables(&strikes);
        Colour {
            cblc,
            cbdt,
            ..Colour::default()
        }
    });
    [(sbix, ids[1]), (cbdt, ids[1])]
}

/// `colr_v1_composites_match_their_formulas`' paints, their colours over
/// encoded components and their alphas the eight bits the writer states
/// them in: the blue source at a half and the orange backdrop at three
/// quarters.
fn composite_paints() -> ([f64; 3], f64, [f64; 3], f64) {
    let alpha = |paint: f64| (stored(paint) * 255.0).round() / 255.0;
    let encoded = |c: [u8; 3]| c.map(|v| f64::from(v) / 255.0);
    (encoded(BLUE), alpha(0.5), encoded(ORANGE), alpha(0.75))
}

/// A face whose `A` to `D` are each one inexpressible composite, in
/// [`INEXPRESSIBLE`]'s order, of [`composite_paints`]' source over their
/// backdrop, as `colr_v1_composites_match_their_formulas` draws them.
fn inexpressible_face() -> Face {
    v1_face(
        "ABCD",
        |rect, _| {
            "ABCD"
                .chars()
                .zip(INEXPRESSIBLE)
                .map(|(letter, mode)| {
                    let source = V1::Glyph(rect(6), Box::new(V1::Solid(1, 0.5)));
                    let backdrop = V1::Glyph(rect(5), Box::new(V1::Solid(3, 0.75)));
                    (
                        letter,
                        V1::Composite(Box::new(source), mode, Box::new(backdrop)),
                    )
                })
                .collect()
        },
        &[],
    )
}

/// The composite test's sample points, in font units, with the source's and
/// the backdrop's alpha at each: the backdrop alone, the source alone, both,
/// and neither, twice.
fn composite_samples(alpha_s: f64, alpha_b: f64) -> [([f64; 2], (f64, f64)); 5] {
    [
        ([250.0, 250.0], (0.0, alpha_b)),
        ([750.0, 750.0], (alpha_s, 0.0)),
        ([500.0, 500.0], (alpha_s, alpha_b)),
        ([250.0, 750.0], (0.0, 0.0)),
        ([750.0, 250.0], (0.0, 0.0)),
    ]
}

/// What composite `mode` of the source `(cs, s)` over the backdrop `(cb, b)`
/// shows over the white page, in levels of 255, unrounded.
fn over_the_page(mode: u8, cs: [f64; 3], s: f64, cb: [f64; 3], b: f64) -> [f64; 3] {
    let (colour, coverage) = composited(mode, cs, s, cb, b);
    colour.map(|c| (c + (1.0 - coverage)) * 255.0)
}

/// The largest difference, in levels of 255, between what `bytes` draws at
/// the composite test's sample points of its glyph at pen 0 and what W3C
/// Compositing Level 1's formula for `mode` shows there over the white page.
fn largest_error(bytes: Vec<u8>, mode: u8) -> f64 {
    let (cs, alpha_s, cb, alpha_b) = composite_paints();
    let (bitmap, _) = rendered(bytes);
    composite_samples(alpha_s, alpha_b)
        .iter()
        .map(|&(unit, (s, b))| {
            let want = over_the_page(mode, cs, s, cb, b);
            let got = pixel(&bitmap, at_units(0.0, unit), 100.0);
            (0..3)
                .map(|i| (f64::from(got[i]) - want[i]).abs())
                .fold(0.0, f64::max)
        })
        .fold(0.0, f64::max)
}

/// The inexpressible composite `mode` of [`composite_paints`] drawn as H-141
/// (c)'s first option draws it, an image of its glyph: the paints' box, 100
/// to 900 units each way, sampled at `per_em` pixels to the em at each
/// pixel's centre by W3C Compositing Level 1's formula over encoded
/// components, written as an RGBA PNG and embedded through
/// `tinker_pdf_cos::png_image`, as a bitmap glyph's is, and painted over that
/// box by a Type 3 glyph's procedure, on [`colour_document`]'s page.
fn image_glyph_document(mode: u8, per_em: u32) -> Vec<u8> {
    let (cs, alpha_s, cb, alpha_b) = composite_paints();
    let side = (800 * per_em).div_ceil(1000);
    let unit = 1000.0 / f64::from(per_em);
    let inside = |rect: [i16; 4], x: f64, y: f64| {
        x > f64::from(rect[0])
            && x < f64::from(rect[2])
            && y > f64::from(rect[1])
            && y < f64::from(rect[3])
    };
    let pixels: Vec<[u8; 4]> = (0..side * side)
        .map(|at| {
            let x = 100.0 + (f64::from(at % side) + 0.5) * unit;
            let y = 900.0 - (f64::from(at / side) + 0.5) * unit;
            let s = if inside(V1_RECTS[6], x, y) {
                alpha_s
            } else {
                0.0
            };
            let b = if inside(V1_RECTS[5], x, y) {
                alpha_b
            } else {
                0.0
            };
            let (colour, coverage) = composited(mode, cs, s, cb, b);
            if coverage <= 0.0 {
                return [0, 0, 0, 0];
            }
            let level = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let [r, g, b] = colour.map(|c| level(c / coverage));
            [r, g, b, level(coverage)]
        })
        .collect();
    let png = rgba_png(side, side, &pixels);
    let image = tinker_pdf_cos::png_image(&png, &tinker_pdf_filters::Limits::new(1 << 26))
        .expect("the picture embeds");
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_colour_font(b"C0", b"FixtureImage", 1000));
    assert!(builder.add_image(b"C0.i", &image.image()));
    let extent = f64::from(side) * unit;
    let content = format!(
        "q {extent} 0 0 {extent} 100 {} cm /C0.i Do Q\n",
        900.0 - extent
    );
    assert!(builder.add_colour_glyph(
        b"C0",
        &ColourGlyph {
            id: 1,
            advance: 1000.0,
            bbox: [100.0, 900.0 - extent, 100.0 + extent, 900.0],
            content: content.as_bytes(),
        }
    ));
    let mut run = b"0 0.5 0 rg\n".to_vec();
    assert!(builder.colour_glyph_run(
        &mut run,
        b"C0",
        RUN_SIZE,
        [1.0, 0.0, 0.0, 1.0, RUN_ORIGIN.0, RUN_ORIGIN.1],
        &[PlacedGlyph {
            glyph: Glyph { id: 1, text: "A" },
            x: 0.0,
            rise: 0.0,
        }]
    ));
    builder.add_page(900.0, 100.0, |page| page.raw(&run));
    built("an image glyph", builder)
}

/// The largest difference, in levels of 255 over the white page, between
/// composite mode `mode` evaluated over encoded components, as the design
/// writes every composite until H-141 (d) rules, and over linear-light ones,
/// as *Format 32: PaintComposite* states it, the result divided by its alpha
/// and re-encoded: over every source and backdrop whose channels are
/// multiples of 51 and whose alphas are a quarter, a half, three quarters or
/// one.
fn linear_light_difference(mode: u8) -> f64 {
    let level = |n: u8| f64::from(n) * 51.0 / 255.0;
    let colours: Vec<[f64; 3]> = (0..6u8)
        .flat_map(|r| (0..6u8).flat_map(move |g| (0..6u8).map(move |b| [r, g, b])))
        .map(|channels| channels.map(level))
        .collect();
    let alphas = [0.25, 0.5, 0.75, 1.0];
    let mut largest = 0.0f64;
    for cs in &colours {
        for cb in &colours {
            for &alpha_s in &alphas {
                for &alpha_b in &alphas {
                    let (encoded, coverage) = composited(mode, *cs, alpha_s, *cb, alpha_b);
                    if coverage <= 0.0 {
                        continue;
                    }
                    let (linear, _) =
                        composited(mode, cs.map(to_linear), alpha_s, cb.map(to_linear), alpha_b);
                    for i in 0..3 {
                        let read_encoded = encoded[i] + (1.0 - coverage);
                        let read_linear =
                            to_encoded(linear[i] / coverage) * coverage + (1.0 - coverage);
                        largest = largest.max((read_encoded - read_linear).abs() * 255.0);
                    }
                }
            }
        }
    }
    largest
}

/// The faces a committed book carries: every entry of its container that is
/// a font — an sfnt, or a WOFF or WOFF2 unpacked to one — whatever its name
/// or its manifest says, a collection read as its first face, as an
/// embedding reads one.
fn book_faces(book: &str) -> Vec<Vec<u8>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("epub")
        .join(book);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("reading {book}: {e}"));
    let mut archive = tinker_pdf_zip::Archive::open(&bytes, &tinker_pdf_zip::Limits::default())
        .unwrap_or_else(|e| panic!("{book} opens as a ZIP: {e}"));
    let mut faces = Vec::new();
    for index in 0..archive.entries().len() {
        if archive.entries()[index].is_directory() {
            continue;
        }
        let Ok(entry) = archive.read(index) else {
            continue;
        };
        let face = if tinker_pdf_font::woff::packaging(&entry).is_some() {
            match tinker_pdf_font::woff::decode(&entry, 1 << 26) {
                Ok(face) => face,
                Err(_) => continue,
            }
        } else {
            entry.into_owned()
        };
        if Sfnt::parse(&face).is_some() {
            faces.push(face);
        }
    }
    faces
}

/// The colour tables `faces` carry between them, by tag in the order the
/// design reads them — `COLR` and `CPAL`, `SVG `, `sbix`, `CBLC` and `CBDT` —
/// or `none`.
fn colour_tables(faces: &[Vec<u8>]) -> String {
    const TAGS: [&[u8; 4]; 6] = [b"COLR", b"CPAL", b"SVG ", b"sbix", b"CBLC", b"CBDT"];
    let carried: Vec<&str> = TAGS
        .into_iter()
        .filter(|tag| {
            faces.iter().any(|face| {
                Sfnt::parse(face)
                    .is_some_and(|sfnt| sfnt.table(u32::from_be_bytes(**tag)).is_some())
            })
        })
        .map(|tag| std::str::from_utf8(tag).expect("an ASCII tag").trim_end())
        .collect();
    if carried.is_empty() {
        "none".to_owned()
    } else {
        carried.join(" ")
    }
}

/// **FT-06.17a's census**: what colour glyphs cost, for H-141, each figure
/// printed and the table written to `colour_glyph_costs.tsv`, where it is
/// committed (ruling 16). Nothing is timed: the time to write and to draw a
/// page of them is the benchmark set's (`write/write a page of colour
/// glyphs`, `render/render a page of colour glyphs at 150 dpi`).
///
/// - **Bytes a glyph adds**, each a written document's length less
///   [`empty_document`]'s: each vector fixture's glyph as its outline, today's
///   writing, and in colour; each bitmap fixture's as its outline and at each
///   strike; and each inexpressible composite drawn source-over and as an
///   image of its glyph at each of FT-06.1's resolutions, every image held to
///   its formula within three levels before it counts.
/// - **Errors**: source-over's largest difference from each inexpressible
///   mode's formula where its glyph is drawn, and each colour-mixing mode's
///   largest difference between its encoded reading and its linear-light one.
/// - **Books**: each committed book's faces and the colour tables they carry.
///
/// ```text
/// cargo test -p tinker-pdf --test colour_fonts -- --ignored colour_glyph_costs --exact
/// ```
#[test]
#[ignore = "the census: writes colour_glyph_costs.tsv, which is committed"]
fn colour_glyph_costs() {
    use tinker_pdf_font::colr::CompositeMode;
    use tinker_pdf_font::StrikeChoice;

    let empty = empty_document().len();
    let added = |bytes: &[u8]| (bytes.len() as i64 - empty as i64).to_string();
    let mut values = vec![empty.to_string()];

    for (face, text) in vector_fixtures() {
        values.push(added(&outline_document(&face, text)));
        let (bytes, warnings) =
            colour_document(&face, text, PaletteChoice::Default, DocumentBuilder::new());
        assert!(warnings.is_empty(), "{text}: {warnings:?}");
        values.push(added(&bytes));
    }

    for (face, glyph) in strike_fixtures() {
        values.push(added(&outline_document(&face, "A")));
        for ppem in COST_STRIKES {
            let (bytes, warnings) = bitmap_document(
                &face,
                StrikeChoice::Nearest(ppem),
                &[(glyph, 0.0)],
                DocumentBuilder::new(),
            );
            assert!(warnings.is_empty(), "{ppem} ppem: {warnings:?}");
            assert_eq!(colour_images(&bytes), 1, "{ppem} ppem: one picture");
            values.push(added(&bytes));
        }
    }

    let face = inexpressible_face();
    let (cs, alpha_s, cb, alpha_b) = composite_paints();
    for (letter, mode) in "ABCD".chars().zip(INEXPRESSIBLE) {
        let (bytes, warnings) = colour_document(
            &face,
            &letter.to_string(),
            PaletteChoice::Default,
            DocumentBuilder::new(),
        );
        assert_eq!(
            warnings,
            [ColourWarning::CompositeDrawnSourceOver {
                glyph: face.glyph_of(letter).expect("covered"),
                mode: CompositeMode::from_raw(mode).expect("a mode"),
            }]
        );
        values.push(added(&bytes));
        for per_em in IMAGE_RESOLUTIONS {
            let image = image_glyph_document(mode, per_em);
            let (bitmap, _) = rendered(image.clone());
            for (unit, (s, b)) in composite_samples(alpha_s, alpha_b) {
                let want = over_the_page(mode, cs, s, cb, b).map(|v| v.round() as u8);
                let got = pixel(&bitmap, at_units(0.0, unit), 100.0);
                assert!(
                    close(got, want, 3),
                    "{} at {per_em} px/em, {unit:?}: {got:?}, not {want:?}",
                    mode_name(mode)
                );
            }
            values.push(added(&image));
        }
        values.push(format!("{:.1}", largest_error(bytes, mode)));
    }

    for mode in MIXING {
        values.push(format!("{:.1}", linear_light_difference(mode)));
    }

    for book in committed_books() {
        let faces = book_faces(&book);
        values.push(faces.len().to_string());
        values.push(colour_tables(&faces));
    }

    let cases = cost_cases();
    assert_eq!(values.len(), cases.len(), "a value for every row");
    let mut table = format!("{COSTS_HEADER}\n");
    for ([part, case, figure], value) in cases.iter().zip(&values) {
        println!("colour-glyph-costs {part}, {case}, {figure}: {value}");
        table.push_str(&format!("{part}\t{case}\t{figure}\t{value}\n"));
    }
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/colour_glyph_costs.tsv");
    std::fs::write(&path, table).expect("the table is written beside this file");
    println!("colour-glyph-costs: RAN, {} figures", values.len());
}

/// The committed cost table is the census's: its header, and a row for each
/// of [`cost_cases`] in the census's order, each value a byte count, a
/// number of levels of 255 for an error, or a book's colour tables by tag or
/// `none`.
#[test]
fn the_committed_cost_table_is_the_censuss_shape() {
    let mut lines = COSTS.lines();
    assert_eq!(
        lines.next(),
        Some(COSTS_HEADER),
        "the table's header is the census's"
    );
    let rows: Vec<Vec<&str>> = lines.map(|line| line.split('\t').collect()).collect();
    let cases = cost_cases();
    assert_eq!(
        rows.len(),
        cases.len(),
        "a row for every figure the census measures"
    );
    for (row, case) in rows.iter().zip(&cases) {
        assert_eq!(row.len(), 4, "{row:?}: four fields");
        assert_eq!(
            row[..3],
            [case[0].as_str(), case[1].as_str(), case[2].as_str()],
            "the census's order"
        );
        let value = row[3];
        if case[2] == "colour tables" {
            assert!(
                value == "none"
                    || value
                        .split(' ')
                        .all(|tag| ["COLR", "CPAL", "SVG", "sbix", "CBLC", "CBDT"].contains(&tag)),
                "{row:?}: tags or none"
            );
        } else if case[2].ends_with("levels") {
            assert!(
                value
                    .parse::<f64>()
                    .is_ok_and(|levels| (0.0..=255.0).contains(&levels)),
                "{row:?}: levels of 255"
            );
        } else {
            assert!(value.parse::<i64>().is_ok(), "{row:?}: a count");
        }
    }
}

// ---- variable COLR (FT-06.20) ------------------------------------------------

/// The committed variable `glyf` face (`crates/tinker-pdf-font/tests/variable/`):
/// `wght`, `wdth`, `slnt` and `opsz`, its outlines varied by `gvar`.
const VARIABLE_GLYF: &[u8] =
    include_bytes!("../../tinker-pdf-font/tests/variable/variable-glyf.ttf");

/// The palette colour the variable colour glyph is filled in.
const VARIED_RED: [u8; 3] = [200, 0, 0];

/// `face` with `extra` tables beside its own, the table directory written
/// again in tag order with each table on four bytes and its checksum.
fn with_tables(face: &[u8], extra: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let be16 = |at: usize| u16::from_be_bytes([face[at], face[at + 1]]);
    let be32 = |at: usize| u32::from_be_bytes([face[at], face[at + 1], face[at + 2], face[at + 3]]);
    let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..usize::from(be16(4)))
        .map(|i| {
            let record = 12 + 16 * i;
            let tag: [u8; 4] = face[record..record + 4].try_into().expect("a tag");
            let (at, len) = (be32(record + 8) as usize, be32(record + 12) as usize);
            (tag, face[at..at + len].to_vec())
        })
        .collect();
    tables.extend(extra.iter().map(|(tag, data)| (**tag, data.clone())));
    tables.sort_by_key(|(tag, _)| *tag);
    let count = u16::try_from(tables.len()).expect("few tables");
    let mut out = face[0..4].to_vec();
    out.extend_from_slice(&count.to_be_bytes());
    let power = 1u16 << (15 - count.leading_zeros());
    out.extend_from_slice(&(power * 16).to_be_bytes());
    out.extend_from_slice(&(power.trailing_zeros() as u16).to_be_bytes());
    out.extend_from_slice(&(count * 16 - power * 16).to_be_bytes());
    let mut at = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        let checksum = data
            .chunks(4)
            .map(|chunk| {
                let mut word = [0u8; 4];
                word[..chunk.len()].copy_from_slice(chunk);
                u32::from_be_bytes(word)
            })
            .fold(0u32, u32::wrapping_add);
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum.to_be_bytes());
        out.extend_from_slice(&u32::try_from(at).expect("small").to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).expect("small").to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        at = 12 + 16 * tables.len() + body.len();
    }
    out.extend_from_slice(&body);
    out
}

/// A version 1 `COLR` written byte by byte: `glyph`'s graph a `PaintGlyph`
/// of its own outline over a `PaintVarSolid` of palette entry 0 at alpha
/// one half, whose `varIndexBase` of 0 names, with no `DeltaSetIndexMap`,
/// the first row of the one subtable of the `ItemVariationStore` after it:
/// a delta of a half, 8 192 in `F2DOT14`'s units, over one region of the
/// face's four axes peaking at the top of `wght` — so the alpha is one at
/// the heaviest weight and one half at the default.
fn variable_colr(glyph: u16) -> Vec<u8> {
    let base_list_at = 34u32;
    let glyph_paint_at = base_list_at + 4 + 6;
    let solid_at = glyph_paint_at + 6;
    let store_at = solid_at + 9;
    let mut out = Vec::new();
    out.extend_from_slice(&1u16.to_be_bytes()); // version
    out.extend_from_slice(&0u16.to_be_bytes()); // no version 0 records
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&base_list_at.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // no LayerList
    out.extend_from_slice(&0u32.to_be_bytes()); // no ClipList
    out.extend_from_slice(&0u32.to_be_bytes()); // no DeltaSetIndexMap
    out.extend_from_slice(&store_at.to_be_bytes());
    // BaseGlyphList: one record.
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(&glyph.to_be_bytes());
    out.extend_from_slice(&(glyph_paint_at - base_list_at).to_be_bytes());
    // PaintGlyph, its child right after it.
    out.push(10);
    out.extend_from_slice(&[0, 0, 6]);
    out.extend_from_slice(&glyph.to_be_bytes());
    // PaintVarSolid: entry 0, alpha 0.5, varIndexBase 0.
    out.push(3);
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&8_192i16.to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes());
    // ItemVariationStore: format 1, the region list at 12, one subtable at 40.
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&12u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&40u32.to_be_bytes());
    // The region list: four axes, one region, `wght` peaking at its top and
    // the others at no peak, which leaves them out of its scalar.
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    for (start, peak, end) in [
        (0i16, 16_384i16, 16_384i16),
        (0, 0, 0),
        (0, 0, 0),
        (0, 0, 0),
    ] {
        for value in [start, peak, end] {
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
    // The subtable: one item, one 16-bit column naming region 0.
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&8_192i16.to_be_bytes());
    out
}

/// The committed variable face with [`variable_colr`] drawing its `I`, in a
/// one-entry palette of [`VARIED_RED`].
fn variable_colour_face() -> Vec<u8> {
    let sfnt = Sfnt::parse(VARIABLE_GLYF).expect("the committed face");
    let i = sfnt.glyph_for_char('I').expect("the face covers I");
    let [r, g, b] = VARIED_RED;
    with_tables(
        VARIABLE_GLYF,
        &[
            (b"COLR", variable_colr(i)),
            (b"CPAL", cpal(&[vec![[r, g, b, 255]]])),
        ],
    )
}

/// A page drawing `I` through `colour` at 100 points from (50, 50) on a page
/// of 200 by 200, rendered a point a pixel.
fn variable_page<'a>(sfnt: &'a Sfnt<'a>, colour: &'a ColourFace<'a>) -> Bitmap {
    let mut builder = DocumentBuilder::new();
    assert!(colour.register(&mut builder, b"C0", b"VariableColour"));
    let mut content = Vec::new();
    assert!(write_run(
        &mut builder,
        &mut content,
        &Run {
            font: b"C0",
            shaper: Shaper::new(sfnt),
            size: 100.0,
            matrix: [1.0, 0.0, 0.0, 1.0, 50.0, 50.0],
            text: "I",
            direction: BaseDirection::LeftToRight,
            colour: Some(colour),
        },
    ));
    assert!(colour.warnings().is_empty(), "{:?}", colour.warnings());
    builder.add_page(200.0, 200.0, |page| page.raw(&content));
    let bytes = built("a variable colour glyph", builder);
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// The pixels a page inked, `(x0, y0, x1, y1)` inclusive, y downward.
fn inked(bitmap: &Bitmap) -> Option<(u32, u32, u32, u32)> {
    let mut extent: Option<(u32, u32, u32, u32)> = None;
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            let at = y as usize * bitmap.stride + x as usize * bitmap.components();
            if bitmap.data[at..at + bitmap.components()]
                .iter()
                .any(|v| *v != 255)
            {
                extent = Some(match extent {
                    None => (x, y, x, y),
                    Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                });
            }
        }
    }
    extent
}

/// Whether the inked pixels are those an outline whose box is `bounds`, in
/// the face's thousand units an em, covers drawn at 100 points from (50,
/// 50) on a page 200 points tall: each edge within a pixel of where the box
/// puts it.
fn inks_box(bitmap: &Bitmap, bounds: (f64, f64, f64, f64)) -> bool {
    let (bx0, by0, bx1, by1) = bounds;
    let s = 0.1;
    let expected = (
        50.0 + bx0 * s,
        200.0 - (50.0 + by1 * s),
        50.0 + bx1 * s,
        200.0 - (50.0 + by0 * s),
    );
    let Some((x0, y0, x1, y1)) = inked(bitmap) else {
        return false;
    };
    let near = |pixel: u32, edge: f64, last: bool| {
        let at = if last {
            edge.ceil() - 1.0
        } else {
            edge.floor()
        };
        (f64::from(pixel) - at).abs() <= 1.0
    };
    near(x0, expected.0, false)
        && near(y0, expected.1, false)
        && near(x1, expected.2, true)
        && near(y1, expected.3, true)
}

/// Whether some pixel of `bitmap` is exactly `colour`.
fn has_pixel(bitmap: &Bitmap, colour: [u8; 3]) -> bool {
    bitmap
        .data
        .chunks_exact(bitmap.components())
        .any(|pixel| pixel[..3] == colour)
}

/// **A variable colour glyph draws at its instance** (FT-06.20,
/// `docs/design/colour-fonts.md`, *COLR version 1*): the committed variable
/// face, given a `COLR` whose `I` is its own outline filled by a
/// `PaintVarSolid` whose alpha is one half at the default and one at the
/// heaviest weight, drawn through a `ColourFace` at the face's Black named
/// instance, fills the `I` in the palette's colour at full alpha and inks
/// the box of the `I` the face's `gvar` moves to that instance — not the
/// default's, which is narrower — while at the default instance the page
/// draws, to the byte, as the face drawn at no instance does, its alpha
/// one half. A named instance the face does not have is refused.
#[test]
fn a_variable_colour_glyph_draws_at_its_instance() {
    use tinker_pdf::FontInstance;
    use tinker_pdf_font::glyf;
    use tinker_pdf_font::variation::gvar::Gvar;
    use tinker_pdf_font::variation::DesignSpace;

    let face = variable_colour_face();
    let sfnt = Sfnt::parse(&face).expect("an sfnt");
    let i = sfnt.glyph_for_char('I').expect("I");
    let at_none = ColourFace::new(&sfnt, PaletteChoice::Default);
    let plain = variable_page(&sfnt, &at_none);
    let default = ColourFace::new(&sfnt, PaletteChoice::Default)
        .at(&FontInstance::default())
        .expect("the default instance");
    assert_eq!(
        variable_page(&sfnt, &default).data,
        plain.data,
        "the default instance draws as no instance does"
    );
    assert!(
        !has_pixel(&plain, VARIED_RED),
        "alpha one half at the default"
    );

    let black = ColourFace::new(&sfnt, PaletteChoice::Default)
        .at(&FontInstance::Named(3))
        .expect("the Black instance");
    let drawn = variable_page(&sfnt, &black);
    assert!(
        has_pixel(&drawn, VARIED_RED),
        "alpha one at the heaviest weight"
    );

    let space = DesignSpace::read(&sfnt).expect("a design space");
    let location = space
        .location(&FontInstance::Named(3))
        .expect("the location");
    let gvar = Gvar::read(&sfnt, &space).expect("gvar reads");
    let varied = glyf::outline_at(&sfnt, i, gvar.as_ref(), &location)
        .expect("an outline")
        .bounds()
        .expect("a box");
    let written = glyf::outline(&sfnt, i)
        .expect("an outline")
        .bounds()
        .expect("a box");
    assert!(
        inks_box(&drawn, varied),
        "{:?} against the instance's {varied:?}",
        inked(&drawn)
    );
    assert!(
        !inks_box(&drawn, written),
        "the default's box {written:?} reads as the instance's"
    );
    assert!(inks_box(&plain, written), "{:?}", inked(&plain));

    assert!(
        ColourFace::new(&sfnt, PaletteChoice::Default)
            .at(&FontInstance::Named(99))
            .is_none(),
        "no such instance"
    );
}
