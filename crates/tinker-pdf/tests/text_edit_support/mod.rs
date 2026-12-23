//! What the suites of a page's text edited share: documents set in faces whose
//! glyphs have widths of their own, an edit saved both ways and held to the
//! strict validator and to 8.2's grammar, and where every glyph of a page
//! stands.
//!
//! Beside it a suite declares `content_grammar_support`, `render_support` and
//! `written_support`, which it holds what it writes by.

#![allow(dead_code)]

use std::sync::LazyLock;

use tinker_pdf::page_objects::{
    self, EditError, ObjectId, ObjectKind, PageObject, PageObjects, Paragraph, ParagraphEdit,
};
use tinker_pdf::{
    Bitmap, Dict, Document, DocumentBuilder, DocumentEditor, Glyph, ObjRef, Object, Quad,
    RenderOptions, WriteMode, WriteOptions, WritingMode,
};

use tinker_pdf_cos::font::{self, Font};
use tinker_pdf_cos::Resolve;

use crate::written_support::{authored, Handed};
use crate::{content_grammar_support, render_support};

/// Liberation Sans, the whole face.
pub const WHOLE: &[u8] =
    include_bytes!("../../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

/// Liberation Sans and its bold, cut to the Latin and the Hebrew the pages here
/// are set in, which is what makes a page of them quick to save.
pub static SANS: LazyLock<Vec<u8>> = LazyLock::new(|| cut(WHOLE));
pub static BOLD: LazyLock<Vec<u8>> = LazyLock::new(|| {
    cut(include_bytes!(
        "../../../tinker-pdf-font/data/liberation/LiberationSans-Bold.ttf"
    ))
});

fn cut(face: &[u8]) -> Vec<u8> {
    let set = (' '..='~')
        .chain('\u{A0}'..='\u{FF}')
        .chain('\u{5D0}'..='\u{5EA}');
    let glyphs = tinker_pdf_font::glyphs_for(face, &set.collect::<String>());
    tinker_pdf_font::subset(face, &glyphs).expect("the face is cut")
}

/// The width of `character` in `face`, in ems, as `/Widths` and `/W` state it: to
/// a whole thousandth.
pub fn width(face: &[u8], character: char) -> f64 {
    let face = tinker_pdf_font::Sfnt::parse(face).expect("the face reads");
    let glyph = face.glyph_for_char(character).expect("a glyph for it");
    let advance = f64::from(face.advance(glyph).expect("its advance"));
    (advance * 1000.0 / f64::from(face.units_per_em)).round() / 1000.0
}

/// The string that shows `text` in `/C0` by its glyphs, in the order given, and
/// those glyphs with what they stand for.
pub fn in_glyphs(text: &str) -> Vec<Glyph<'_>> {
    let face = tinker_pdf_font::Sfnt::parse(&SANS).expect("the face reads");
    let characters = text
        .char_indices()
        .map(|(at, c)| (c, &text[at..at + c.len_utf8()]));
    let glyphs = characters.map(|(c, text)| Glyph {
        id: face.glyph_for_char(c).expect("a glyph for it"),
        text,
    });
    glyphs.collect()
}

/// A builder with nothing cut to a subset: `/F0`, Liberation Sans, and `/F1`, its
/// bold, both of one byte a code; and `/C0`, Liberation Sans by its glyphs.
pub fn builder() -> DocumentBuilder {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"LiberationSans", &SANS));
    assert!(builder.add_embedded_font(b"F1", b"LiberationSans-Bold", &BOLD));
    assert!(builder.add_cid_font(b"C0", b"LiberationSans", &SANS));
    builder
}

/// A document of one 400-point page with everything [`builder`] registers,
/// drawing `parts` one after another.
pub fn page_of(parts: &[&str]) -> Vec<u8> {
    let mut builder = builder();
    builder.add_page(400.0, 400.0, |page| {
        for part in parts {
            page.raw(part.as_bytes());
        }
    });
    builder.finish()
}

/// A 400-point page that shows `shown` in the font `font` spells, `streams` the
/// objects it names from 11 on.
pub fn page_in(font: &str, streams: &[&str], shown: &str) -> Vec<u8> {
    let content = format!("BT /T0 20 Tf 1 Tc 60 300 Td {shown} ET");
    let mut out = String::from(
        "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
         2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 400 400] >>\nendobj\n\
         3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 10 0 R \
         /Resources << /Font << /T0 4 0 R >> >> >>\nendobj\n",
    );
    out += &format!("4 0 obj\n<< /Type /Font {font} >>\nendobj\n");
    for (number, stream) in (10..).zip([&[content.as_str()], streams].concat()) {
        out += &format!(
            "{number} 0 obj\n<< /Length {} >>\nstream\n{stream}\nendstream\nendobj\n",
            stream.len()
        );
    }
    out += "trailer\n<< /Size 20 /Root 1 0 R >>\n%%EOF\n";
    out.into_bytes()
}

/// The font page `index` names `/name`.
#[track_caller]
pub fn named(editor: &DocumentEditor, index: u32, name: &[u8]) -> ObjRef {
    fonts(editor, index)
        .into_iter()
        .find_map(|(is, font)| (is == name).then_some(font))
        .expect("the page names it")
}

/// The fonts page `index` names, by their names.
#[track_caller]
pub fn fonts(editor: &DocumentEditor, index: u32) -> Vec<(Vec<u8>, ObjRef)> {
    let page = editor.page_ref(index).expect("the page");
    fonts_of(editor, &editor.page_resources(page).expect("its resources"))
}

/// The fonts `resources` name, by their names.
#[track_caller]
pub fn fonts_of(editor: &DocumentEditor, resources: &Dict) -> Vec<(Vec<u8>, ObjRef)> {
    let fonts = editor.resolve_key(resources, editor.intern(b"Font"));
    let fonts = fonts.as_dict().expect("its fonts").iter();
    let fonts = fonts.map(|(name, font)| {
        let name = editor.document().name_bytes(*name).expect("a name");
        (name.to_vec(), font.as_objref().expect("a font of its own"))
    });
    fonts.collect()
}

/// The font `/name` of page `index` as `editor` has it.
#[track_caller]
pub fn font(editor: &DocumentEditor, index: u32, name: &[u8]) -> Font {
    let dict = editor.get(named(editor, index, name));
    let dict = dict.as_ref().and_then(Object::as_dict);
    font::read_in(editor, dict.expect("a font is a dictionary"))
}

/// The program that font embeds.
#[track_caller]
pub fn program(editor: &DocumentEditor, index: u32, name: &[u8]) -> Vec<u8> {
    let embedded = font(editor, index, name).program();
    let stream = embedded.expect("it embeds one").stream;
    Resolve::stream_decoded(editor, stream).expect("the program decodes")
}

/// `bytes` with every composite font its first page names writing down a column
/// (9.7.4.3), and not along a line.
pub fn down(bytes: &[u8]) -> Vec<u8> {
    let mut editor = open(bytes).editor();
    let encoding = editor.intern(b"Encoding");
    for (_, font) in fonts(&editor, 0) {
        let Some(Object::Dict(mut dict)) = editor.get(font) else {
            panic!("a font is a dictionary");
        };
        if dict.contains_key(editor.intern(b"DescendantFonts")) {
            dict.insert(encoding, Object::Name(editor.intern(b"Identity-V")));
            editor.put(font, Object::Dict(dict));
        }
    }
    editor.save(&WriteOptions::default())
}

pub fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

/// Page `index` as `editor` has it.
#[track_caller]
pub fn read(editor: &DocumentEditor, index: u32) -> PageObjects {
    page_objects::read(editor, index).expect("the page reads")
}

/// A page's content, its streams joined.
pub fn content(document: &Document, index: u32) -> String {
    let page = tinker_pdf_cos::pages::at(document.cos(), index).expect("the page");
    let bytes = tinker_pdf_cos::pages::content_bytes(document.cos(), &page);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What `editor` has, saved whole and as an update of the document it began as,
/// which this engine built: each held by the strict validator and, on every
/// page, to 8.2's grammar, and both saying the same. Hands back the one saved
/// whole.
#[track_caller]
pub fn saved(label: &str, editor: &DocumentEditor) -> Document {
    let written = |mode| {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        let saved = editor.save(&options);
        let document = authored(label, Handed::from(saved).with_copies(editor.copies()));
        for index in 0..document.page_count() {
            content_grammar_support::holds(label, &document, index);
        }
        document
    };
    let update = written(WriteMode::Incremental);
    let whole = written(WriteMode::Rewrite);
    for index in 0..whole.page_count() {
        assert_eq!(content(&update, index), content(&whole, index), "{label}");
    }
    whole
}

/// Page `index` of `document` drawn at one pixel a point and at a scale that
/// puts no edge on a pixel's.
pub fn pictures(document: &Document, index: u32) -> [Bitmap; 2] {
    [1.0, 1.37].map(|scale| {
        let page = document.page(index).expect("the page");
        page.render(&RenderOptions {
            scale,
            ..RenderOptions::default()
        })
    })
}

/// Asserts page 0 of `document` draws what page 0 of `built` does, to the byte,
/// and that there is something to see.
#[track_caller]
pub fn draws_as(label: &str, document: &Document, built: &[u8]) {
    let built = open(built);
    for (was, is) in pictures(&built, 0).into_iter().zip(pictures(document, 0)) {
        assert!(render_support::ink(&was) > 0, "{label}: a blank page");
        render_support::same_picture(was, is, label);
    }
}

/// A glyph of a page, by the text it says and where it is placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub object: ObjectId,
    pub text: String,
    pub font: Vec<u8>,
    /// Where its box begins along the line, and where it ends: the lower corners
    /// of one on a line, and the middle of the top and of the bottom of one in a
    /// column.
    pub at: (f64, f64),
    pub to: (f64, f64),
}

/// Every glyph the runs of page `index` of `document` show, forms opened, in the
/// order drawn.
#[track_caller]
pub fn shown(document: &Document, index: u32) -> Vec<Shown> {
    let page = read(&document.editor(), index);
    let mut out = Vec::new();
    for (object, drawn) in page.walk() {
        let ObjectKind::Text(run) = &drawn.kind else {
            continue;
        };
        let font = run.font.name.clone().unwrap_or_default();
        for glyph in &run.glyphs {
            let Quad { ul, ur, ll, lr } = glyph.quad;
            let middle = |(a, b): ((f64, f64), (f64, f64))| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let (at, to) = match run.vertical {
                true => (middle((ul, ur)), middle((ll, lr))),
                false => (ll, lr),
            };
            out.push(Shown {
                object: object.clone(),
                text: glyph.text.clone(),
                font: font.clone(),
                at,
                to,
            });
        }
    }
    out
}

/// The same without its white space, a line after another from the top of the page down and
/// each from left to right.
#[track_caller]
pub fn seen(document: &Document, index: u32) -> Vec<Shown> {
    let mut glyphs = shown(document, index);
    glyphs.retain(|glyph| !glyph.text.trim().is_empty());
    let line = |glyph: &Shown| (glyph.at.1 * 1e3).round();
    glyphs.sort_by(|a, b| line(b).total_cmp(&line(a)).then(a.at.0.total_cmp(&b.at.0)));
    glyphs
}

/// Whether each glyph `document`'s first page shows inside one of the boxes painted there is
/// drawn after that: by the box and what the glyph reads as, as they are drawn.
#[track_caller]
pub fn over_boxes(document: &Document) -> Vec<(usize, String, bool)> {
    let page = read(&document.editor(), 0);
    let objects: Vec<&PageObject> = page.walk().into_iter().map(|(_, object)| object).collect();
    let is_box = |at: &usize| matches!(objects[*at].kind, ObjectKind::Path { .. });
    let boxes: Vec<usize> = (0..objects.len()).filter(is_box).collect();
    let mut out = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        let ObjectKind::Text(run) = &object.kind else {
            continue;
        };
        for glyph in run.glyphs.iter().filter(|glyph| glyph.text != " ") {
            let (x0, y0, x1, y1) = glyph.quad.bounds();
            let (x, y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            for (place, own) in boxes.iter().enumerate() {
                let (x0, y0, x1, y1) = objects[*own].bbox.expect("a box");
                if (x0..x1).contains(&x) && (y0..y1).contains(&y) {
                    out.push((place, glyph.text.clone(), at > *own));
                }
            }
        }
    }
    out
}

/// How many more lines than its own a paragraph is given room for where a test asks for
/// none.
pub const BELOW: f64 = 40.0;

/// The box of `paragraph` with room for `lines` more past its last: below, or to the left
/// of columns.
pub fn longer(paragraph: &Paragraph, lines: f64) -> Quad {
    let own = paragraph.area;
    let is_down = paragraph.wmode == WritingMode::Vertical;
    let (from, to) = match is_down {
        true => (own.ur, own.ul),
        false => (own.ul, own.ll),
    };
    let across = (to.0 - from.0, to.1 - from.1);
    let by = lines * paragraph.leading / across.0.hypot(across.1);
    let moved = |(x, y): (f64, f64)| (x + by * across.0, y + by * across.1);
    match is_down {
        true => Quad {
            ul: moved(own.ul),
            ll: moved(own.ll),
            ..own
        },
        false => Quad {
            ll: moved(own.ll),
            lr: moved(own.lr),
            ..own
        },
    }
}

/// `document` with each paragraph of its first page `edits` names saying the text it has
/// for it, where there is room for [`BELOW`] lines more than it has, saved both ways; or
/// why it is refused. Nothing is told of it.
#[track_caller]
fn tried(label: &str, document: &Document, edits: &[(usize, &str)]) -> Result<Document, EditError> {
    let mut editor = document.editor();
    let page = read(&editor, 0);
    let edits = edits.iter();
    let edits = edits.map(|(index, text)| {
        let area = longer(&page.paragraphs()[*index], BELOW);
        ParagraphEdit::new(*index, *text).in_area(area)
    });
    let edits: Vec<ParagraphEdit> = edits.collect();
    let edited = page_objects::edit_paragraphs(&mut editor, &page, &edits, &[])?;
    assert_eq!(edited.warnings, [], "{label}");
    Ok(saved(label, &editor))
}

/// That document.
#[track_caller]
pub fn reworded(label: &str, document: &Document, edits: &[(usize, &str)]) -> Document {
    let edited = tried(label, document, edits);
    edited.unwrap_or_else(|refused| panic!("{label}: {refused}"))
}

/// That document, unless a word is wider by itself than the paragraph it is for.
#[track_caller]
pub fn reworded_if_it_fits(
    label: &str,
    document: &Document,
    edits: &[(usize, &str)],
) -> Option<Document> {
    match tried(label, document, edits) {
        Ok(edited) => Some(edited),
        Err(EditError::Overflow { lines, .. }) => {
            let is_word = |line: &String| !line.trim().contains(' ');
            assert!(lines.iter().all(is_word), "{label}: {lines:?}");
            None
        }
        Err(refused) => panic!("{label}: {refused}"),
    }
}

/// What page `index` of `document` reads as, line for line.
pub fn text(document: &Document, index: u32) -> String {
    let page = document.page(index).expect("the page");
    page.text().plain_text()
}

/// `text` without its white space.
pub fn tight(text: &str) -> String {
    text.split_whitespace().collect()
}
