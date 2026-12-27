//! The synthesised pages `surface_goldens.rs` holds to its reviewed goldens
//! and `metric_substitution.rs` prices the metric-matching switch over
//! (`docs/design/metric-substitution.md`, *The price*): a visible signature's
//! seal and four pages made from other formats, each a document whose text
//! names a face it does not embed, opened with the test's own face as its
//! provider, which every build asks before any face it bundles.
//!
//! # Why the allow
//!
//! Each binary compiles its own copy of this module and uses a different
//! subset.

#![allow(
    dead_code,
    reason = "shared by two test binaries; each uses a different subset"
)]

use std::sync::Arc;

use tinker_pdf::{
    Date, DigestAlgorithm, Document, OpenOptions, Rect, SimpleFontProvider, WriteMode, WriteOptions,
};
#[cfg(feature = "signing")]
use tinker_pdf::{
    SignRefused, SignatureAppearance, SignatureImage, Signer, SigningRequest, SigningTarget,
};

use crate::render_support::curvy_font;
use crate::written_support;

/// The signature page's size in points.
const SIGNATURE_PAGE: (f64, f64) = (160.0, 70.0);

/// Where the seal goes on it.
const SEAL: Rect = Rect {
    x0: 8.0,
    y0: 8.0,
    x1: 152.0,
    y1: 62.0,
};

/// A signer whose signature is no signature: the seal is what this golden
/// draws, and it is the same whatever `/Contents` holds.
struct Unsigned;

#[cfg(feature = "signing")]
impl Signer for Unsigned {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, _digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(Vec::new())
    }
}

/// A 24 by 16 greyscale picture: a dark disc on a mid-grey ground.
#[cfg(feature = "signing")]
fn seal_picture() -> SignatureImage {
    let (width, height) = (24u32, 16u32);
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (f64::from(x) - 11.5, f64::from(y) - 7.5);
            data.push(if dx * dx + dy * dy < 36.0 { 20 } else { 140 });
        }
    }
    SignatureImage::Gray8 {
        width,
        height,
        data,
    }
}

/// 12.7.4.5 with 12.5.5: a new visible signature field's seal — a picture,
/// and the request's who, when, why and where — on a blank page, the signed
/// file opened again to draw its widget.
///
/// The seal names its text's font Helvetica, a standard 14 name a build with
/// no faces cannot draw and a `bundled-fonts` build draws in a face of its
/// own; the document is opened with the test's own face as its provider,
/// which every build asks before any face it bundles, so both builds draw the
/// seal's text from one program.
#[cfg(feature = "signing")]
pub fn visible_signature() -> Document {
    let mut builder = tinker_pdf::DocumentBuilder::new();
    builder.add_page(SIGNATURE_PAGE.0, SIGNATURE_PAGE.1, |_| {});
    let blank = converted(
        "visible signature",
        Document::open(built("visible signature", builder)).expect("the blank page opens"),
    );

    let signer = Unsigned;
    let mut request = SigningRequest::new(
        SigningTarget::NewVisibleField {
            name: "Seal".to_owned(),
            page: 0,
            rect: SEAL,
            appearance: SignatureAppearance::with_image(seal_picture()),
        },
        &signer,
    );
    request.reserve = 16;
    request.name = Some("Ada Lovelace".to_owned());
    request.reason = Some("I approve this page".to_owned());
    request.location = Some("London".to_owned());
    request.signed_at = Some(Date {
        year: 2026,
        month: 9,
        day: 26,
        hour: 10,
        minute: 30,
        second: 0,
        utc_offset_minutes: Some(60),
    });
    let signed = blank
        .editor()
        .save_signed(
            &WriteOptions {
                mode: WriteMode::Incremental,
                ..WriteOptions::default()
            },
            &request,
        )
        .expect("the seal is drawn and the file signed");
    written_support::rewritten("visible signature", blank.cos().bytes(), &signed);

    let face = Arc::new(SimpleFontProvider::new(curvy_font()));
    converted(
        "visible signature",
        Document::open(signed).expect("the signed file opens"),
    )
    .with_fonts(face)
}

/// The page box the four reflowable samples are laid out into, in points. The
/// reading system's margin of 36 points leaves the text a square of 72.
pub const BOOK_PAGE: (f64, f64) = (144.0, 144.0);

/// The base size, in points, the reflowable samples are set at, so that what
/// each one shows fits its square.
pub const BOOK_FONT_SIZE: f64 = 7.0;

/// How a sample is opened: in the book box at the base size, which only a
/// reflowable one is laid out into, and — for a sample whose text names a face
/// it does not embed — with the test's own face as the provider, which every
/// build asks before any face it bundles. The sample text is ASCII, which the
/// standard faces' built-in metrics set alike in every build, so only the
/// glyphs are the provider's.
pub fn book_options(provider: bool) -> OpenOptions {
    let mut options = OpenOptions::at_page(BOOK_PAGE.0, BOOK_PAGE.1);
    options.font_size = BOOK_FONT_SIZE;
    if provider {
        options = options.with_fonts(Arc::new(SimpleFontProvider::new(curvy_font())));
    }
    options
}

/// HTML 15.3: a loose HTML file of a heading, a paragraph with bold and
/// italic words and a row of bordered table cells, laid out with the
/// user-agent sheet HTML's rendering section states and a sheet of its own.
pub fn html_page() -> Document {
    let html = concat!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><title>A Sample Page</title><style>",
        "h1 { font-size: 1.5em; color: #8a1c1c } ",
        "td { border: 1px solid #4a4a4a; background: #e8eef8 }",
        "</style></head><body><h1>A heading</h1>",
        "<p>Some <b>bold</b> and <i>italic</i> words.</p>",
        "<table><tr><td>one</td><td>two</td><td>three</td></tr></table>",
        "</body></html>\n"
    );
    converted(
        "html page",
        Document::open_with(html.as_bytes().to_vec(), &book_options(true)).expect("the page opens"),
    )
}

/// CommonMark 0.31.2: an ATX heading (4.2), a paragraph (4.8) with emphasis
/// and strong emphasis (6.2), and an ordered list (5.3) of two items (5.2),
/// laid out as the XHTML the reader translates them to.
#[cfg(feature = "markdown")]
pub fn markdown_page() -> Document {
    let text = "## A heading\n\nSome *emphasis* and **strong** words.\n\n1. One\n2. Two\n";
    converted(
        "markdown page",
        Document::open_markdown(text.as_bytes().to_vec(), &book_options(true))
            .expect("the text opens"),
    )
}

/// FictionBook 2.1: a section with its title, an epigraph and a paragraph
/// with an emphasis, set by the reading system's sheet for the format.
pub fn fb2_page() -> Document {
    let fb2 = concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n",
        "<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\">",
        "<description><title-info><genre>prose</genre>",
        "<author><first-name>Anna</first-name><last-name>Writer</last-name></author>",
        "<book-title>A Sample</book-title><lang>en</lang></title-info></description>",
        "<body><section><title><p>One</p></title>",
        "<epigraph><p>All roads are long.</p></epigraph>",
        "<p>It began with <emphasis>one</emphasis> step.</p>",
        "</section></body></FictionBook>\n"
    );
    converted(
        "fb2 page",
        Document::open_with(fb2.as_bytes().to_vec(), &book_options(true)).expect("the book opens"),
    )
}

/// SVG 1.1: a rounded `rect` (9.2) filled with a linear gradient (13.2.2), a
/// `circle` (9.3) filled and stroked (11.3, 11.4), a dashed cubic `path`
/// (8.3) and a line of `text` (10.4), on a page the document's own size.
pub fn svg_page() -> Document {
    let svg = concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="128" viewBox="0 0 120 96">"#,
        r#"<defs><linearGradient id="ramp" x1="0" y1="0" x2="1" y2="0">"#,
        r##"<stop offset="0" stop-color="#1f77b4"/><stop offset="1" stop-color="#ff7f0e"/>"##,
        r#"</linearGradient></defs>"#,
        r#"<rect x="6" y="6" width="54" height="34" rx="6" fill="url(#ramp)"/>"#,
        r##"<circle cx="88" cy="24" r="16" fill="#ffd54f" stroke="#6d4c41" stroke-width="3"/>"##,
        r##"<path d="M 8 88 C 30 54 62 104 112 64" fill="none" stroke="#2e7d32" "##,
        r#"stroke-width="2.5" stroke-dasharray="6 3"/>"#,
        r##"<text x="8" y="60" font-family="serif" font-size="12" fill="#222222">SVG text</text>"##,
        r#"</svg>"#
    );
    converted(
        "svg page",
        Document::open_with(svg.as_bytes().to_vec(), &book_options(true))
            .expect("the picture opens"),
    )
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
pub fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `document`, and what `Document::open` synthesised for it held to the
/// validate-on-save helper. A PDF is opened, not written, and is handed back
/// as it is.
#[track_caller]
pub fn converted(label: &str, document: tinker_pdf::Document) -> tinker_pdf::Document {
    if document.archive().is_some() {
        written_support::synthesised(label, document)
    } else {
        document
    }
}
