//! What the suites of the redaction share: a page that draws known things, the redaction of
//! it, and what is left of it in the file and on the page.

#![allow(dead_code)]

use tinker_pdf::redact::{self, Redaction, RedactionOptions, RedactionReport};
use tinker_pdf::{Document, RenderOptions, WriteOptions};
use tinker_pdf_cos::Rect;

use crate::render_support::{raw_pdf, raw_stream};
use crate::written_support::{rewritten, Handed};

/// How wide and how high a [`sheet`] is, in points: as many pixels as it is drawn in.
pub const SIZE: usize = 200;

/// The first object of a [`sheet`] that is the caller's.
pub const FIRST: u32 = 5;

/// A document of one page that draws `content`. `entries` are the page's beside those every
/// page has, its `/Resources` among them, and `objects` the document's from [`FIRST`] on.
pub fn sheet(content: &str, entries: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIZE} {SIZE}] /Contents 4 0 R {entries} >>"
    );
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        page.into_bytes(),
        raw_stream("", content.as_bytes()),
    ];
    all.extend_from_slice(objects);
    raw_pdf(&all)
}

/// A form of the size of the page that draws `content`, and has the `entries` as well.
pub fn form(content: &str, entries: &str) -> Vec<u8> {
    let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 {SIZE} {SIZE}] {entries}");
    raw_stream(&entries, content.as_bytes())
}

pub fn rect([x0, y0, x1, y1]: [f64; 4]) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// The first page of `file` with `areas` redacted and not marked, saved, held as a save of
/// its input and opened again.
#[track_caller]
pub fn redacted(
    what: &str,
    file: &[u8],
    areas: &[[f64; 4]],
    options: &RedactionOptions,
) -> (Document, RedactionReport) {
    done(what, file, (areas, false), options)
}

/// The same with a mark over each of `areas`.
#[track_caller]
pub fn marked(
    what: &str,
    file: &[u8],
    areas: &[[f64; 4]],
    options: &RedactionOptions,
) -> (Document, RedactionReport) {
    done(what, file, (areas, true), options)
}

#[track_caller]
fn done(
    what: &str,
    file: &[u8],
    (areas, mark): (&[[f64; 4]], bool),
    options: &RedactionOptions,
) -> (Document, RedactionReport) {
    let areas = areas.iter().map(|area| Redaction {
        area: rect(*area),
        mark,
    });
    let areas: Vec<Redaction> = areas.collect();
    let mut editor = Document::open(file).expect("the fixture opens").editor();
    let report = redact::apply_with(&mut editor, 0, &areas, options);
    let saved = editor.save(&WriteOptions::default());
    let handed = Handed::from(saved).with_copies(editor.copies());
    let document = rewritten(what, file, handed);
    (document, report.expect("the page is there"))
}

/// Every stream of the document, decoded, one after the other.
pub fn streams(document: &Document) -> String {
    let cos = document.cos();
    let numbers = 1..=cos.max_object_number();
    let decoded = numbers.filter_map(|num| {
        let stream = tinker_pdf_cos::ObjRef::new(num, 0);
        cos.stream_decoded(stream).ok()
    });
    let text = decoded.map(|bytes| String::from_utf8_lossy(&bytes).into_owned() + "\n");
    text.collect()
}

/// How many pixels of the first page of two documents differ within `area`, and how many
/// beside it.
pub fn differing(one: &Document, other: &Document, area: [f64; 4]) -> (usize, usize) {
    let render = |document: &Document| {
        let page = document.page(0).expect("a page");
        page.render(&RenderOptions::default())
    };
    let (one, other) = (render(one), render(other));
    assert_eq!((one.width, one.height), (other.width, other.height));
    let mut counts = (0, 0);
    for y in 0..one.height as usize {
        for x in 0..one.width as usize {
            let pixel = |bitmap: &tinker_pdf::Bitmap| {
                let at = y * bitmap.stride + x * bitmap.components();
                bitmap.data[at..at + 3].to_vec()
            };
            if pixel(&one) == pixel(&other) {
                continue;
            }
            // The page's own space goes up.
            let (at_x, at_y) = (x as f64 + 0.5, SIZE as f64 - y as f64 - 0.5);
            let is_in = area[0] < at_x && at_x < area[2] && area[1] < at_y && at_y < area[3];
            *(if is_in { &mut counts.0 } else { &mut counts.1 }) += 1;
        }
    }
    counts
}
