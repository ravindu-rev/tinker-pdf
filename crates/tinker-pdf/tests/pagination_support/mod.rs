//! What the tests of what is put on a document's pages share: headers and
//! footers (`pagination.rs`) and Bates numbers (`bates.rs`).
//!
//! The documents they are put on, a face whose every letter is half an em
//! wide, which is what places are worked out from, and how a page is read
//! back with its artifacts.

#![allow(dead_code)]

use std::path::PathBuf;

use tinker_pdf::pagination::{Band, PageSet, Parity};
use tinker_pdf::typeset::{TextFont, TextStyle};
use tinker_pdf::{
    Bitmap, Date, Document, DocumentBuilder, DocumentEditor, InferenceOptions, ObjRef,
    RenderOptions, TextChar, TextLine, WriteMode, WriteOptions,
};

use crate::epub_support::typeface::Face;
use crate::render_support::{raw_pdf, raw_stream};
use crate::written_support::{authored, rewritten};

/// A day whose parts all differ, and none of two digits.
pub const DATE: Date = Date {
    year: 2026,
    month: 3,
    day: 9,
    hour: 7,
    minute: 5,
    second: 4,
    utc_offset_minutes: Some(0),
};

/// The pages from `first` to `last`, on `parity`'s side.
pub fn pages(first: u32, last: impl Into<Option<u32>>, parity: Parity) -> PageSet {
    let last = last.into();
    PageSet {
        first,
        last,
        parity,
    }
}

/// How large the pages here are, and the margins, all different: left, bottom,
/// right and top.
pub const SIZE: (f64, f64) = (300.0, 400.0);
pub const MARGINS: [f64; 4] = [20.0, 30.0, 40.0, 50.0];

/// Text at 10 points in a face whose letters are all 5 points wide at that
/// size, and reach 8 above the baseline and 2 below it.
pub fn style() -> TextStyle {
    let covers: String = (' '..='~').collect();
    let face = TextFont::new(Face::new("Plain", &covers).build()).expect("a face");
    TextStyle::new(&face, 10.0)
}

pub fn band(left: &str, center: &str, right: &str) -> Band {
    let [left, center, right] = [left, center, right].map(str::to_owned);
    Band {
        left,
        center,
        right,
    }
}

/// `count` pages, each with its number and a bar.
pub fn report(label: &str, count: u32, tagged: bool) -> Document {
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    builder.add_base_font(b"F", b"Helvetica");
    for page in 0..count {
        builder.add_page(SIZE.0, SIZE.1, |drawn| {
            let draw = |drawn: &mut tinker_pdf::PageBuilder| {
                drawn.text(b"F", 12.0, 100.0, 200.0, &format!("Body {page}"));
                drawn.fill_rect(100.0, 150.0, 60.0, 20.0, 0.5);
            };
            match tagged {
                true => drawn.tagged(b"P", draw),
                false => draw(drawn),
            }
        });
    }
    authored(label, builder.finish())
}

/// `editor`'s document saved as `mode` says, and read again.
#[track_caller]
pub fn saved(
    label: &str,
    document: &Document,
    editor: &DocumentEditor,
    mode: WriteMode,
) -> Document {
    // A rewrite declares the version it is asked to.
    let version = match tinker_pdf_cos::outline::version_string(document.cos()).as_str() {
        "PDF 2.0" => (2, 0),
        _ => (1, 7),
    };
    let options = WriteOptions {
        mode,
        version,
        ..WriteOptions::default()
    };
    let input = document.cos().bytes().to_vec();
    rewritten(label, input, editor.save(&options))
}

/// The lines page `index` draws, its artifacts among them, which
/// [`tinker_pdf::Page::text`] leaves out.
pub fn read(document: &Document, index: u32) -> Vec<TextLine> {
    let page = document.page(index).expect("the page");
    let all = InferenceOptions {
        hide_structure: true,
    };
    let blocks = page.inferred_order(&all).blocks.into_iter();
    blocks.flat_map(|block| block.lines).collect()
}

/// What they say, from the top of the page down.
pub fn lines(document: &Document, index: u32) -> Vec<String> {
    let mut lines = read(document, index);
    let y = |line: &TextLine| line.chars.first().map_or(0.0, |c| c.origin.1);
    lines.sort_by(|a, b| y(b).total_cmp(&y(a)));
    let said = lines.iter().map(|line| line.text.trim_end().to_owned());
    said.collect()
}

/// Their characters, without those reading them adds.
pub fn chars(document: &Document, index: u32) -> Vec<TextChar> {
    let chars = read(document, index)
        .into_iter()
        .flat_map(|line| line.chars);
    chars.filter(|c| !c.inserted).collect()
}

pub fn drawn(document: &Document, index: u32) -> Bitmap {
    let page = document.page(index).expect("the page");
    page.render(&RenderOptions::default())
}

/// The operators page `index` runs.
pub fn content(document: &Document, index: u32) -> String {
    let cos = document.cos();
    let page = tinker_pdf_cos::pages::at(cos, index).expect("the page");
    String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(cos, &page)).into_owned()
}

/// How many objects `document` has.
pub fn objects(document: &Document) -> usize {
    let cos = document.cos();
    (1..=cos.max_object_number())
        .filter(
            |number| matches!(cos.get(ObjRef::new(*number, 0)), Ok(object) if !object.is_null()),
        )
        .count()
}

/// The fixtures the workspace commits, and pages whose content and resources
/// are what a stamp has to work around: a state changed and left so, a save
/// and a sequence left open, one resource dictionary for all of them and none
/// of their own.
pub fn originals() -> Vec<(String, Document)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let mut all: Vec<(String, Document)> = ["simple-text", "outline-3level", "form-fields"]
        .into_iter()
        .map(|name| {
            let bytes = std::fs::read(dir.join(format!("{name}.pdf"))).expect("a fixture");
            (name.to_owned(), Document::open(bytes).expect("it opens"))
        })
        .collect();
    let page = |contents: &str, more: &str| {
        format!("<< /Type /Page /Parent 2 0 R /Contents {contents} {more} >>").into_bytes()
    };
    let awkward = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /MediaBox [0 0 300 400] \
          /Resources << /ExtGState << /G << /ca 0.5 >> >> >> >>"
            .to_vec(),
        page("7 0 R", ""),
        page("[8 0 R 9 0 R]", "/Rotate 90 /CropBox [20 20 280 380]"),
        page("[8 0 R]", "/Resources << >> /LastModified (D:20200101)"),
        page(
            "[]",
            "/PieceInfo << /Other << /LastModified (D:20200101) /Private (kept) >> >>",
        ),
        raw_stream(
            "",
            b"0.5 0 0 0.5 10 10 cm /G gs 1 0 0 rg 100 100 90 90 re f",
        ),
        raw_stream("", b"q 0 0 1 rg 40 40 90 90 re f /Span BMC BT"),
        raw_stream("", b"ET 0 1 0 RG 9 w 50 60 m 150 300 l S"),
    ]);
    let awkward = Document::open(awkward).expect("it opens");
    all.push(("awkward pages".to_owned(), awkward));
    all
}
