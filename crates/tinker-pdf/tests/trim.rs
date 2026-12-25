//! ED-07: what stands outside a rectangle, or inside one, taken out of a page.
//!
//! A page is held to what it drew in every pixel wholly in what is kept, at a few resolutions
//! at each of which it is a whole number of pixels wide, and to white in every pixel wholly
//! in what is not.

use proptest::prelude::*;
use tinker_pdf::content_filter::FilterError;
use tinker_pdf::page_objects::{self, ObjectId, ObjectKind, PageObject};
use tinker_pdf::trim::{
    self, CropOptions, CropReport, TrimArea, TrimLeft, TrimMargins, TrimOptions, TrimReport,
    WhyLeft,
};
use tinker_pdf::{
    Bitmap, Document, DocumentEditor, ObjRef, PageBoundary, Rect, RenderOptions,
    SimpleFontProvider, WriteOptions,
};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::Token;
use tinker_pdf_cos::Object;

mod render_support;
mod written_support;
use render_support::{curvy_font_objects, ink, pixel, raw_pdf, raw_stream};
use written_support::rewritten;

/// The resolutions a page is drawn at.
const DPI: [f64; 4] = [72.0, 108.0, 144.0, 288.0];

fn at(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

const fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
    Rect { x0, y0, x1, y1 }
}

/// What is kept of most fixtures.
const KEPT: Rect = rect(40.0, 40.0, 140.0, 150.0);

/// What is kept of a page: a rectangle, or all around one.
#[derive(Clone, Copy, Debug)]
enum Kept {
    In(Rect),
    Around(Rect),
}

impl From<Rect> for Kept {
    fn from(rect: Rect) -> Kept {
        Kept::In(rect)
    }
}

impl Kept {
    fn options(self) -> TrimOptions {
        match self {
            Kept::In(rect) => TrimOptions::to(rect),
            Kept::Around(rect) => TrimOptions::without(rect),
        }
    }
}

/// A document of one page, 200 points a side, whose resources are `resources` and whose
/// content, object 4, is `content`. The font `/F0` is objects 5 to 7, and `more` are its
/// objects from 8 on.
fn document(resources: &str, content: &str, more: &[Vec<u8>]) -> Vec<u8> {
    let entries = format!("/Resources << /Font << /F0 5 0 R /T3 8 0 R >> {resources} >>");
    pages(&[&entries], &[content.as_bytes()], more)
}

/// One of a page for each of `entries`, objects 3 and on; the first stands in `contents` and
/// names as many streams as that has, object 4 and those after the last of `more`.
fn pages(entries: &[&str], contents: &[&[u8]], more: &[Vec<u8>]) -> Vec<u8> {
    let font = curvy_font_objects();
    let next = 5 + font.len() + more.len();
    let streams = (1..contents.len()).map(|at| next + at - 1);
    let first: String = std::iter::once(4)
        .chain(streams)
        .map(|num| format!("{num} 0 R "))
        .collect();
    let others = next + contents.len() - 1;
    let kids: String = (0..entries.len() - 1)
        .map(|at| format!(" {} 0 R", others + at))
        .collect();
    let page = |entries: &str| format!("<< /Type /Page /Parent 2 0 R {entries} >>").into_bytes();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {} /Kids [3 0 R{kids}] /MediaBox [0 0 200 200] >>",
            entries.len()
        )
        .into_bytes(),
        page(&format!("/Contents [{first}] {}", entries[0])),
        raw_stream("", contents[0]),
    ];
    objects.extend(font);
    objects.extend_from_slice(more);
    objects.extend(contents[1..].iter().map(|content| raw_stream("", content)));
    objects.extend(entries[1..].iter().map(|entries| page(entries)));
    raw_pdf(&objects)
}

/// A form of the size of the page.
fn form(entries: &str, content: &str) -> Vec<u8> {
    let entries = format!("/Subtype /Form /BBox [0 0 200 200] {entries}");
    raw_stream(&entries, content.as_bytes())
}

/// An image of one colour, two samples a side.
fn image(entries: &str, colour: [u8; 3]) -> Vec<u8> {
    let entries = format!(
        "/Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceRGB {entries}"
    );
    raw_stream(&entries, &colour.repeat(4))
}

fn render(document: &Document, page: u32, dpi: f64) -> Bitmap {
    let page = document.page(page).expect("a page");
    page.render(&RenderOptions::at_dpi(dpi))
}

/// The first pixel wholly in what is `kept` where `after` is not what `before` is, or the
/// first wholly in what is not that is not white.
///
/// Where the side of a pixel is on the edge between the two that is so to the bit at a
/// resolution that is a multiple of 36 dots to the inch. At any other it is to the rounding
/// of a coordinate, and the pixel is in neither.
fn first_other(before: &Bitmap, after: &Bitmap, kept: Kept, dpi: f64) -> Option<String> {
    assert_eq!((before.width, before.height), (after.width, after.height));
    let points = |pixels: u32| f64::from(pixels) * 72.0 / dpi;
    let near = if dpi % 36.0 == 0.0 { 0.0 } else { 1e-9 };
    let (Kept::In(area) | Kept::Around(area)) = kept;
    let Rect { x0, y0, x1, y1 } = area;
    let within = rect(x0 + near, y0 + near, x1 - near, y1 - near);
    let around = rect(x0 - near, y0 - near, x1 + near, y1 + near);
    let pixels = before.data.chunks_exact(3).zip(after.data.chunks_exact(3));
    for ((before_pixel, after_pixel), at) in pixels.zip(0..) {
        let (x, y) = (at % before.width, at / before.width);
        let (left, right) = (points(x), points(x + 1));
        let (top, bottom) = (200.0 - points(y), 200.0 - points(y + 1));
        let is_inside =
            left >= within.x0 && right <= within.x1 && bottom >= within.y0 && top <= within.y1;
        let is_outside =
            right <= around.x0 || left >= around.x1 || top <= around.y0 || bottom >= around.y1;
        let (is_kept, is_gone) = match kept {
            Kept::In(_) => (is_inside, is_outside),
            Kept::Around(_) => (is_outside, is_inside),
        };
        if is_kept && before_pixel != after_pixel {
            return Some(format!(
                "kept at {x}, {y} of {dpi} dpi {before_pixel:?} is {after_pixel:?}"
            ));
        }
        if is_gone && after_pixel != [255; 3] {
            return Some(format!("gone at {x}, {y} of {dpi} dpi is {after_pixel:?}"));
        }
    }
    None
}

fn saved(what: &str, input: &[u8], editor: &DocumentEditor) -> Document {
    let saved = editor.save(&WriteOptions {
        garbage_collect: true,
        ..WriteOptions::default()
    });
    let handed = written_support::Handed::from(saved).with_copies(editor.copies());
    rewritten(what, input, handed)
}

/// `input` trimmed to what is `kept`: what a save of it opens as, and the report.
fn trimmed(what: &str, input: &[u8], kept: impl Into<Kept>) -> (Document, TrimReport) {
    let document = Document::open(input.to_vec()).expect("it opens");
    let mut editor = document.editor();
    let report = trim::apply(&mut editor, &kept.into().options()).expect("it trims");
    (saved(what, input, &editor), report)
}

/// The trimming of `input` to what is `kept`, whose pages draw in that what they drew, and
/// nothing elsewhere, and is not changed by another.
#[track_caller]
fn keeps(what: &str, input: &[u8], kept: impl Into<Kept>) -> (Document, TrimReport) {
    let keep = kept.into();
    let before = Document::open(input.to_vec()).expect("it opens");
    let (after, report) = trimmed(what, input, keep);
    for page in 0..before.page_count() {
        for dpi in DPI {
            let [before, after] = [&before, &after].map(|document| render(document, page, dpi));
            assert_eq!(
                first_other(&before, &after, keep, dpi),
                None,
                "{what}: page {page}: {}",
                contents(&trimmed(what, input, keep).0)
            );
        }
        assert!(
            ink(&render(&after, page, 72.0)) > 100,
            "{what}: it draws something"
        );
    }
    let (again, more) = trimmed(what, after.cos().bytes(), keep);
    let left = report.left.clone();
    let nothing = TrimReport {
        left,
        ..TrimReport::default()
    };
    assert_eq!(
        more,
        nothing,
        "{what}: {} again {}",
        contents(&after),
        contents(&again)
    );
    (after, report)
}

/// Every content stream of `document` that is one of its first page's.
fn contents(document: &Document) -> String {
    let page = document.editor().page_ref(0).expect("the page");
    let editor = document.editor();
    let streams = editor.page_contents(page).into_iter();
    let each = streams.map(|stream| content(document, stream.num));
    each.collect::<Vec<_>>().join(" | ")
}

/// The content of the stream `num` of `document`, a space between any two of its words.
fn content(document: &Document, num: u32) -> String {
    let bytes = document.cos().stream_decoded(at(num));
    let bytes = bytes.expect("it decodes");
    let content = String::from_utf8_lossy(&bytes);
    let words: Vec<&str> = content.split_ascii_whitespace().collect();
    words.join(" ")
}

/// What a clip to [`KEPT`] is written as, before the content and after it.
const CLIP: &str = "q 40 40 100 110 re W n";

/// How many objects are gone, and how many cross the edge.
fn counts(report: &TrimReport) -> (usize, usize) {
    assert_eq!(report.left, [], "{report:?}");
    (report.removed, report.clipped)
}

/// **A path goes with every operator that makes it**, and where one crosses the edge it
/// stays whole under a clip.
#[test]
fn a_path_goes_with_all_that_makes_it() {
    let content = "1 0 0 rg 50.3 50.2 20 20 re f % one\n 0 1 0 rg 10 10 20.5 20 re f \
        2 w 5 160 m 35 190 l 20 170 30 170 h S 0 0 1 RG 45 100 m 135 100 l S \
        150 20 m 160 20 170 30 170 40 c 165 45 160 45 v 155 45 150 40 y 150 50 l b* \
        60 80 10 10 re B";
    let (after, report) = keeps("paths", &document("", content, &[]), KEPT);
    assert_eq!(counts(&report), (3, 0));
    assert_eq!(
        self::content(&after, 4),
        "1 0 0 rg 50.3 50.2 20 20 re f % one 0 1 0 rg 2 w 0 0 1 RG 45 100 m 135 100 l S \
         60 80 10 10 re B"
    );
    assert_eq!(report.written, [at(4)]);

    let content = "1 0 0 rg 50 50 20 20 re f 0 0 1 rg 130 60 30 10 re f 150 90 10 10 re f";
    let (after, report) = keeps("across", &document("", content, &[]), KEPT);
    assert_eq!(counts(&report), (1, 1));
    assert_eq!(
        self::content(&after, 4),
        format!("{CLIP} 1 0 0 rg 50 50 20 20 re f 0 0 1 rg 130 60 30 10 re f Q")
    );
}

/// **A path that clips stays without its paint** (8.5.4), and so does the clip.
#[test]
fn a_path_that_clips_ends_unpainted() {
    let content =
        "1 0 0 rg q 0 0 60 200 re 10 10 180 5 re W* f 50 10 100 5 re f 50 50 20 20 re f Q \
        q 150 0 50 200 re W f 150 60 9 9 re f Q";
    let (after, report) = keeps("clips", &document("", content, &[]), KEPT);
    // What crosses is the first, which the two paint that are under its clip.
    assert_eq!(counts(&report), (3, 1));
    assert_eq!(
        self::content(&after, 4),
        format!(
            "{CLIP} 1 0 0 rg q 0 0 60 200 re 10 10 180 5 re W* f 50 50 20 20 re f Q \
             q 150 0 50 200 re W n Q Q"
        )
    );
}

/// **Something that goes on from a point a path left which is gone** leaves the page as it
/// was (8.5.2.1): a `v` takes the current point.
#[test]
fn a_page_stays_that_goes_on_from_what_is_gone() {
    let content = "1 0 0 rg 50 50 20 20 re f 10 10 m 20 20 l 30 10 l f";
    for (what, goes_on, stays) in [
        ("from where it was", "60 60 90 60 v 50 80 l f", true),
        ("from another", "60 60 m 60 60 90 60 v 50 80 l f", false),
        ("anew", "50 80 9 9 re f", false),
    ] {
        let input = document("", &format!("{content} {goes_on}"), &[]);
        let (after, report) = trimmed(what, &input, KEPT);
        let left = [TrimLeft {
            within: at(3),
            why: WhyLeft::Follows,
        }];
        assert_eq!(report.left, left[..usize::from(stays)], "{what}");
        assert_eq!(
            self::content(&after, 4).contains("20 20 l"),
            stays,
            "{what}"
        );
        assert_eq!(report.removed, usize::from(!stays), "{what}");
    }
    // Where a clip is to be written first, so does what goes on from where nothing is drawn.
    let input = document("", "1 0 0 rg 60 60 90 60 v 50 80 l 60 160 l f", &[]);
    let (_, report) = trimmed("from nothing", &input, KEPT);
    assert_eq!(report.left.len(), 1);
    // And one that begins at no point stays, wherever a render has it begin.
    let input = document("", "1 0 0 rg 50 50 20 20 re f 10 10 l 160 10 l S", &[]);
    let (_, report) = keeps("without a beginning", &input, KEPT);
    assert_eq!(counts(&report), (0, 1));
}

/// The characters of a page, spaces aside, each with where it stands in hundredths of a
/// point.
fn placed(document: &Document) -> Vec<(String, i64, i64)> {
    let text = document.page(0).expect("a page").text();
    let lines = text.blocks().iter().flat_map(|block| &block.lines);
    let chars = lines.flat_map(|line| &line.chars);
    let in_hundredths = |v: f64| (v * 100.0).round() as i64;
    let each = chars.filter(|char| char.text != " ").map(|char| {
        let (x, y) = char.origin;
        (char.text.clone(), in_hundredths(x), in_hundredths(y))
    });
    let mut each: Vec<_> = each.collect();
    each.sort();
    each
}

/// **Text goes an operator at a time, and what is left stands where it stood**: where
/// something goes on from a place that nothing moves to any more a `Tm` does.
#[test]
fn text_goes_by_the_operators_that_show_it() {
    let shown = "/F0 10 Tf 12 TL BT 5 60 Td (AB) Tj (CD) Tj (EFGHIJ) Tj ( ab) Tj \
        [-20] TJ (cd) Tj 45 80 Td (lm) Tj T* (no) ' -40 0 Td (pq) Tj 0 -14 TD (rs) Tj T* \
        3 1 (tu) \" ET BT 1 0 0 1 60 100 Tm (vw) Tj 100 0 Td (xy) Tj (z) ' (Z) Tj -90 0 Td \
        (Y) Tj ET";
    let input = document("", shown, &[]);
    let before = placed(&Document::open(input.clone()).expect("it opens"));
    let (after, report) = keeps("text", &input, KEPT);
    let stands = placed(&after);
    assert!(
        stands.iter().all(|glyph| before.contains(glyph)),
        "{stands:?}\n{before:?}"
    );
    let left: String = stands.iter().map(|(char, ..)| char.as_str()).collect();
    assert_eq!(left, "EFGHIJYabcdlmnovw");
    assert_eq!(counts(&report), (8, 1));
    assert_eq!(
        self::content(&after, 4),
        format!(
            "{CLIP} /F0 10 Tf 12 TL BT 5 60 Td 1 0 0 1 30.6 60 Tm (EFGHIJ) Tj ( ab) Tj \
             [-20] TJ (cd) Tj 1 0 0 1 5 60 Tm 45 80 Td (lm) Tj T* (no) ' -40 0 Td 0 -14 TD \
             T* 3 Tw 1 Tc T* ET BT 1 0 0 1 60 100 Tm (vw) Tj 100 0 Td T* -90 0 Td (Y) Tj ET Q"
        )
    );
}

/// **Glyphs that clip go with the rest**, and where none is left that a text object was to
/// clip by nothing shows after it (9.3.6).
#[test]
fn text_that_clips_still_does() {
    let trims = |what: &str, shown: &str, painted: &str| {
        let content = format!("1 0 0 rg q /F0 40 Tf BT {shown} ET {painted} Q 50 45 20 9 re f");
        let (after, report) = keeps(what, &document("", &content, &[]), KEPT);
        (counts(&report), self::content(&after, 4))
    };
    // What is painted through the glyphs is no larger than their box.
    let shown = "7 Tr 50 60 Td (AB) Tj 0 105 Td (CD) Tj";
    assert_eq!(
        trims("some", shown, "0 0 200 200 re f"),
        (
            (1, 1),
            format!(
                "{CLIP} 1 0 0 rg q /F0 40 Tf BT 7 Tr 50 60 Td (AB) Tj 0 105 Td ET \
                 0 0 200 200 re f Q 50 45 20 9 re f Q"
            )
        )
    );
    // And goes with the last of those, but for what shows nowhere: that is where it is.
    let painted = "0 0 200 200 re f 60 60 9 9 re f";
    assert_eq!(
        trims("none", "5 Tr 50 165 Td (AB) Tj", painted),
        (
            (2, 0),
            "1 0 0 rg q /F0 40 Tf BT 5 Tr 50 165 Td ET 0 0 m W n 60 60 9 9 re f Q \
             50 45 20 9 re f"
                .to_owned()
        )
    );
    // So it is over the point the clip to nothing is written with, which lets nothing through.
    assert_eq!(
        trims("over it", "5 Tr 50 165 Td (AB) Tj", "0 0 70 70 re f"),
        (
            (1, 0),
            "1 0 0 rg q /F0 40 Tf BT 5 Tr 50 165 Td ET 0 0 m W n 0 0 70 70 re f Q \
             50 45 20 9 re f"
                .to_owned()
        )
    );
}

/// **An image goes by its square**, one written into the content too, and where nothing
/// uses its name any more the document no longer has it.
#[test]
fn images_go_and_so_do_their_names() {
    let resources = "/XObject << /In 9 0 R /Out 10 0 R /Both 11 0 R /Never 12 0 R >>";
    let inline = "BI /W 1 /H 1 /BPC 8 /CS /G ID \x40 EI";
    let content = format!(
        "q 20 0 0 20 50.3 50 cm /In Do Q q 20 0 0 20 10 10 cm /Out Do Q \
         q 20 0 0 20 130 90 cm /Both Do Q q 30 0 0 30 150 10 cm /Both Do Q \
         q 9 0 0 9 60 80 cm {inline} Q q 9 0 0 9 160 80 cm {inline} Q"
    );
    let more = [
        b"null".to_vec(),
        image("", [200, 0, 0]),
        image("", [0, 200, 0]),
        image("", [0, 0, 200]),
        image("", [9, 9, 9]),
    ];
    let input = document(resources, &content, &more);
    let (after, report) = keeps("images", &input, KEPT);
    assert_eq!(counts(&report), (3, 1));
    assert_eq!(
        self::content(&after, 4),
        format!(
            "{CLIP} q 20 0 0 20 50.3 50 cm /In Do Q q 20 0 0 20 10 10 cm Q \
             q 20 0 0 20 130 90 cm /Both Do Q q 30 0 0 30 150 10 cm Q \
             q 9 0 0 9 60 80 cm {inline} Q q 9 0 0 9 160 80 cm Q Q"
        )
    );
    // What the page never drew is not the trimming's to drop.
    assert_eq!(report.written, [at(4), at(3)]);
    let names = |document: &Document| named(document, at(3), "XObject");
    assert_eq!(names(&after), ["Both", "In", "Never"]);
    let is_there = |num| {
        after
            .cos()
            .get(at(num))
            .is_ok_and(|object| *object != Object::Null)
    };
    assert_eq!([9, 10, 11, 12].map(is_there), [true, false, true, true]);
}

/// What the resources of `holder` name in `category`, in order.
fn named(document: &Document, holder: ObjRef, category: &str) -> Vec<String> {
    let cos = document.cos();
    let holder = cos.get(holder).expect("it is there");
    let resources = cos.resolve_key(
        holder.as_dict().expect("a dictionary"),
        cos.intern(b"Resources"),
    );
    let names = resources.as_dict().expect("resources").clone();
    let names = cos.resolve_key(&names, cos.intern(category.as_bytes()));
    let names = names
        .as_dict()
        .map(|names| names.iter().map(|(name, _)| *name).collect::<Vec<_>>());
    let spelled =
        |name| String::from_utf8_lossy(&cos.name_bytes(name).expect("a name")).into_owned();
    let mut names: Vec<String> = names.unwrap_or_default().into_iter().map(spelled).collect();
    names.sort();
    names
}

/// **A shading goes by what the clip lets through of it**, and a mesh by what that is made
/// of (8.7.4.2).
#[test]
fn shadings_go_by_the_clip_they_paint() {
    let axial = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 200 0] /Extend [true true] \
        /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>";
    // One triangle, 40 points a side, from the origin.
    let mesh = [
        [0, 0, 0, 200, 0, 0],
        [0, 255, 0, 0, 200, 0],
        [0, 0, 255, 0, 0, 200],
    ];
    let mesh = raw_stream(
        "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
         /BitsPerFlag 8 /Decode [0 40 0 40 0 1 0 1 0 1]",
        &mesh.concat(),
    );
    let resources = "/Shading << /Axial 9 0 R /Mesh 10 0 R /Other 9 0 R >>";
    let content = "q 50 50 20 20 re W n /Axial sh Q q 5 50 20 20 re W n /Other sh Q \
        q 1 0 0 1 90 60 cm /Mesh sh Q q 1 0 0 1 150 150 cm /Mesh sh Q";
    let more = [b"null".to_vec(), axial.as_bytes().to_vec(), mesh];
    let (after, report) = keeps("shadings", &document(resources, content, &more), KEPT);
    assert_eq!(counts(&report), (2, 0));
    assert_eq!(
        self::content(&after, 4),
        "q 50 50 20 20 re W n /Axial sh Q q 5 50 20 20 re W n Q \
         q 1 0 0 1 90 60 cm /Mesh sh Q q 1 0 0 1 150 150 cm Q"
    );
    assert_eq!(named(&after, at(3), "Shading"), ["Axial", "Mesh"]);

    // With no clip around it, all of the page is painted.
    let page = document(resources, "/Axial sh", &more);
    let (_, report) = keeps("a page of one", &page, KEPT);
    assert_eq!(counts(&report), (0, 1));

    // Of one that so little is left of that a render evaluates its function for each pixel,
    // and not a table of it, a pixel is a level off at most.
    let little = rect(90.0, 90.0, 110.0, 110.0);
    let (after, report) = trimmed("a little of one", &page, little);
    assert_eq!(counts(&report), (0, 1));
    let before = Document::open(page).expect("it opens");
    let [before, after] = [&before, &after].map(|document| render(document, 0, 72.0));
    for (x, y) in (90..110).flat_map(|y| (90..110).map(move |x| (x, y))) {
        let [was, is] = [&before, &after].map(|bitmap| <[u8; 3]>::from(pixel(bitmap, x, y)));
        let is_near = was.iter().zip(is).all(|(was, is)| was.abs_diff(is) <= 1);
        assert!(is_near, "{x}, {y}: {was:?} is {is:?}");
    }
}

/// **A form is trimmed where it is drawn** (8.10.1): where two drawings of it come to
/// something else each has its own, and one that nothing is left in goes with what draws it.
#[test]
fn forms_are_trimmed_where_they_are_drawn() {
    let resources = "/XObject << /Twice 9 0 R /Around 10 0 R /Out 11 0 R >>";
    let content = "1 0 0 rg /Twice Do q 1 0 0 1 100 0 cm /Twice Do Q /Around Do \
        q 1 0 0 1 -30 0 cm /Out Do Q";
    let more = [
        b"null".to_vec(),
        form("", "50 50 20 20 re f 10 90 20 20 re f"),
        form(
            &format!("/Resources << {resources} >>"),
            "0 0 1 rg q 1 0 0 1 0 30 cm /Twice Do Q /Out Do 60 45 9 9 re f",
        ),
        form("", "/P BMC 5 5 20 20 re f 20 20 12 3 re f EMC"),
    ];
    let (after, report) = keeps("forms", &document(resources, content, &more), KEPT);
    // Of the first a square goes in each of three drawings, and the last with both of its own
    // in each of two.
    assert_eq!(counts(&report), (3 + 2 * 3, 0));
    assert_eq!(
        self::content(&after, 4),
        "1 0 0 rg /Twice Do q 1 0 0 1 100 0 cm /Twice0 Do Q /Around Do q 1 0 0 1 -30 0 cm Q"
    );
    assert_eq!(self::content(&after, 9), "50 50 20 20 re f");
    assert_eq!(self::content(&after, 12), "10 90 20 20 re f");
    assert_eq!(
        self::content(&after, 10),
        "0 0 1 rg q 1 0 0 1 0 30 cm /Twice Do Q 60 45 9 9 re f"
    );
    // Neither the page nor the form around names the last any more.
    assert_eq!(
        named(&after, at(3), "XObject"),
        ["Around", "Twice", "Twice0"]
    );
    assert_eq!(named(&after, at(10), "XObject"), ["Around", "Twice"]);
    assert_eq!(report.written, [9, 12, 10, 4, 3].map(at));

    // With what crosses the edge in one the page is clipped, and that stays whole.
    let more = [
        b"null".to_vec(),
        form(
            "/Matrix [1 0 0 1 20 0]",
            "110 50 20 20 re f 50 50 9 9 re f 130 90 20 9 re f",
        ),
    ];
    let input = document("/XObject << /X 9 0 R >>", "0 0 1 rg /X Do", &more);
    let (after, report) = keeps("a form across", &input, KEPT);
    assert_eq!(counts(&report), (1, 1));
    assert_eq!(self::content(&after, 9), "110 50 20 20 re f 50 50 9 9 re f");
    assert_eq!(self::content(&after, 4), format!("{CLIP} 0 0 1 rg /X Do Q"));
}

/// **What a page draws that others do too is trimmed for that page**, and what an
/// annotation draws stays for that.
#[test]
fn what_others_draw_stays_as_it_was() {
    let resources = "/Resources << /XObject << /X 8 0 R >> >>";
    let shared = "50 50 20 20 re f 10 90 20 20 re f 160 90 20 20 re f";
    let annotation =
        "<< /Type /Annot /Subtype /Stamp /Rect [0 0 200 200] /F 4 /AP << /N 9 0 R >> >>";
    let entries = [
        format!("{resources} /Annots [{annotation}]"),
        format!("{resources} /Contents 4 0 R /CropBox [0 0 100 200]"),
    ];
    let content = b"0 .5 0 rg /X Do 150 150 9 9 re f";
    let more = [
        form("", shared),
        form(resources, "0 0 1 rg 0 0 9 9 re f q /X Do Q"),
    ];
    let input = pages(&[&entries[0], &entries[1]], &[content], &more);
    let document = Document::open(input.clone()).expect("it opens");

    // One page: what the other draws is as it was.
    let mut editor = document.editor();
    let options = TrimOptions::to(rect(40.0, 0.0, 200.0, 200.0));
    let report = trim::page(&mut editor, 1, &options).expect("it trims");
    assert_eq!(counts(&report), (1, 0));
    let one = saved("one page", &input, &editor);
    let is_alike = |page: u32, after: &Document| {
        render(&document, page, 144.0).data == render(after, page, 144.0).data
    };
    assert!(is_alike(0, &one));
    assert!(!is_alike(1, &one));
    assert_eq!(self::content(&one, 8), shared);

    // Both: the annotation of the first draws the form as it was, and shows still.
    let mut editor = document.editor();
    let report = trim::apply(&mut editor, &options).expect("it trims");
    assert_eq!(counts(&report), (2, 0));
    let both = saved("both pages", &input, &editor);
    let forms = (1..40).filter_map(|num| {
        let bytes = both.cos().stream_decoded(at(num)).ok()?;
        String::from_utf8(bytes).ok()
    });
    let mut forms: Vec<String> = forms
        .filter(|content| content.contains("50 50 20 20"))
        .collect();
    forms.sort();
    let trimmed = "50 50 20 20 re f 160 90 20 20 re f";
    assert_eq!(
        forms
            .iter()
            .map(|content| content.trim())
            .collect::<Vec<_>>(),
        [shared, trimmed]
    );
    assert!(matches!(
        trim::page(&mut editor, 2, &options),
        Err(FilterError::NoSuchPage { page: 2, pages: 2 })
    ));
}

/// **A form without a box of its own is one object** (8.10.2 asks for one): it goes where all
/// it draws is outside, and stays whole otherwise.
#[test]
fn a_form_without_a_box_goes_as_one() {
    let bare = |content: &str| raw_stream("/Subtype /Form", content.as_bytes());
    let resources = "/XObject << /X 9 0 R /Y 10 0 R /In 11 0 R >>";
    let more = [
        b"null".to_vec(),
        bare("50 50 20 20 re f 10 90 20 20 re f /In Do"),
        bare("150 50 20 20 re f 150 90 20 20 re f /In Do"),
        form("", "150 10 9 9 re f 150 50 9 9 re f"),
    ];
    let content = "0 0 1 rg /X Do /Y Do 60 150 m 50 160 l /X Do 70 160 l f";
    let (after, report) = keeps("forms", &document(resources, content, &more), KEPT);
    // Three of the one, and the path begun around another drawing of the first.
    assert_eq!(counts(&report), (1 + 1, 2));
    assert_eq!(
        self::content(&after, 4),
        format!("{CLIP} 0 0 1 rg /X Do /X Do Q")
    );
    assert_eq!(self::content(&after, 11), "150 10 9 9 re f 150 50 9 9 re f");
}

/// **The group of a mask is trimmed where that is set** (11.6.5.2), and stays with nothing in
/// it: what it paints shows only in what is painted through it.
#[test]
fn masks_are_trimmed_where_they_are_set() {
    let masked = |kind: &str, content: &str| {
        let resources = "/ExtGState << /Mask << /SMask << /S /Luminosity /G 9 0 R >> >> \
            /None << /SMask /None >> >>";
        let more = [
            b"null".to_vec(),
            form("/Group << /S /Transparency /CS /DeviceGray >>", content),
        ];
        let page = "1 0 0 rg /Mask gs 20 50 80 80 re f /None gs 50 45 20 4 re f 60 40 40 4 re f";
        let (after, report) = keeps(kind, &document(resources, page, &more), KEPT);
        (counts(&report), self::content(&after, 9))
    };
    assert_eq!(
        masked(
            "some",
            "1 g 0 0 30 30 re f 50 50 20 20 re f 30 90 40 9 re f"
        ),
        ((1, 1), "1 g 50 50 20 20 re f 30 90 40 9 re f".to_owned())
    );
    assert_eq!(
        masked("none", "1 g 0 0 30 30 re f"),
        ((1, 1), "1 g".to_owned())
    );
}

/// A Type 3 font of ten points a glyph, `a` a square of eight in the colour of the text and
/// `b` one of six in its own, which goes on from where `a` ended; its procedures 9 and 10.
fn letters() -> [Vec<u8>; 3] {
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [.1 0 0 .1 0 0] \
        /CharProcs << /a 9 0 R /b 10 0 R >> /Encoding << /Differences [97 /a /b] >> \
        /FirstChar 97 /LastChar 98 /Widths [10 10] >>";
    [
        font.as_bytes().to_vec(),
        raw_stream("", b"10 0 0 0 8 8 d1 0 0 8 8 re f 2 2 m"),
        raw_stream("", b"10 0 d0 0 1 0 rg 1 1 6 6 re f"),
    ]
}

/// **Text that procedures draw goes as other text does** (9.6.5), by what they paint; and
/// where a path it goes on into is another the page stays as it was.
#[test]
fn text_drawn_by_procedures_goes() {
    let more = letters();
    let content = "1 0 0 rg /T3 10 Tf BT 50 60 Td (ab) Tj 100 0 Td (ab) Tj -20 0 Td (ab) Tj ET";
    let (after, report) = keeps("letters", &document("", content, &more), KEPT);
    assert_eq!(counts(&report), (1, 1));
    assert_eq!(
        self::content(&after, 4),
        format!("{CLIP} 1 0 0 rg /T3 10 Tf BT 50 60 Td (ab) Tj 100 0 Td -20 0 Td (ab) Tj ET Q")
    );

    // A clip that waits as text is shown is in force after what that draws first.
    let content = "1 0 0 rg 45 45 60 60 re W /T3 10 Tf BT 150 60 Td (a) Tj ET 50 50 80 20 re f";
    let (after, report) = trimmed("a clip", &document("", content, &more), KEPT);
    let left = TrimLeft {
        within: at(3),
        why: WhyLeft::Follows,
    };
    assert_eq!((report.removed, &report.left[..]), (0, &[left][..]));
    assert_eq!(self::content(&after, 4), content);

    // And one that the procedure leaves waiting is in force after what is drawn next.
    let mut more = more;
    more[1] = raw_stream("", b"10 0 d0 0 0 8 8 re f W");
    let content = |x: u32| {
        format!(
            "1 0 0 rg 50 50 20 20 re f /T3 10 Tf BT {x} 90 Td (a) Tj ET 10 10 9 9 re f \
             50 120 20 20 re f"
        )
    };
    let (after, report) = keeps("a clip left", &document("", &content(60), &more), KEPT);
    assert_eq!(counts(&report), (1, 0));
    assert_eq!(
        self::content(&after, 4),
        "1 0 0 rg 50 50 20 20 re f /T3 10 Tf BT 60 90 Td (a) Tj ET 10 10 9 9 re n \
         50 120 20 20 re f"
    );
    let (after, report) = trimmed("a clip gone", &document("", &content(150), &more), KEPT);
    assert_eq!((report.removed, &report.left[..]), (0, &[left][..]));
    assert_eq!(self::content(&after, 4), content(150));
}

/// **What opens and is not closed ends before the clip does**, and what closes nothing goes
/// where it would close that.
#[test]
fn the_clip_is_closed_after_all_of_the_page() {
    let across = "1 0 0 rg 130 50 20 20 re f";
    let deep = "q ".repeat(28);
    let deepest = "q ".repeat(27);
    let unended = "BI /W 1 /H 1 /BPC 8 /CS /G ID @bcdef";
    let cases = [
        (
            "strays",
            format!("Q Q {across} q Q Q"),
            format!("{across} q Q Q"),
        ),
        (
            "saves",
            format!("q q {across}"),
            format!("q q {across} Q Q Q"),
        ),
        (
            "text",
            format!("{across} BT /F0 10 Tf 50 60 Td (A) Tj"),
            format!("{across} BT /F0 10 Tf 50 60 Td (A) Tj ET Q"),
        ),
        (
            "a path",
            format!("{across} 5 5 m 6 6 l"),
            format!("{across} 5 5 m 6 6 l n Q"),
        ),
        (
            "27 saves",
            format!("{deepest}{across}"),
            format!("{deepest}{across}{}", " Q".repeat(28)),
        ),
        (
            "28 saves",
            format!("{deep}{across} Q"),
            format!("{deep}{across} Q"),
        ),
        (
            "an image without its end",
            format!("Q {across} 20 0 0 20 50 80 cm {unended}"),
            format!("Q {across} 20 0 0 20 50 80 cm {unended}"),
        ),
    ];
    for (what, content, wanted) in cases {
        let (after, report) = keeps(what, &document("", &content, &[]), KEPT);
        assert_eq!(counts(&report), (0, 1), "{what}");
        let is_saved = !wanted.contains("BI") && what != "28 saves";
        let clip = if is_saved { CLIP } else { &CLIP[2..] };
        assert_eq!(
            self::content(&after, 4),
            format!("{clip} {wanted}"),
            "{what}"
        );
    }

    // The content of a page is one stream, whatever it is written in (7.8.2).
    let contents = [
        &b"q 1 0 0 rg"[..],
        b"130 50 20 20 re f",
        b"Q 0 0 1 rg 150 150 9 9 re f",
    ];
    let input = pages(&["/Resources << >>"], &contents, &[]);
    let (after, report) = keeps("three streams", &input, KEPT);
    assert_eq!(counts(&report), (1, 1));
    assert_eq!(
        self::contents(&after),
        format!("{CLIP} q 1 0 0 rg | 130 50 20 20 re f | Q 0 0 1 rg Q")
    );
}

/// **What stands nobody knows where stays**, under the clip, and is said to; and so does an
/// image outside that has no end, for whatever is put after the page would be its samples.
#[test]
fn what_is_not_read_stays() {
    let run = "1 0 0 rg 50 50 20 20 re f";
    for (what, shown) in [
        ("no font", "BT 160 10 Td (AB) Tj ET".to_owned()),
        (
            "more operands than are read",
            format!("BT /F0 10 Tf 160 10 Td {}(AB) Tj ET", "0 ".repeat(1 << 17)),
        ),
        (
            "an image without its end",
            "BI /W 1 /H 1 /BPC 8 /CS /G ID @bcdef".to_owned(),
        ),
    ] {
        let input = document("", &format!("{run} {shown}"), &[]);
        let (after, report) = keeps(what, &input, KEPT);
        let left = TrimLeft {
            within: at(3),
            why: WhyLeft::Unread,
        };
        assert_eq!((report.removed, report.clipped), (0, 0), "{what}");
        assert_eq!(report.left, [left], "{what}");
        let wanted = match shown.starts_with("BI") {
            true => format!("{} {run} {shown}", &CLIP[2..]),
            false => format!("{CLIP} {run} {shown} Q"),
        };
        assert_eq!(self::content(&after, 4), wanted, "{what}");
    }

    // A page is trimmed beside a part of its content that does not decode.
    let entries = "/Resources << >> /Contents [4 0 R 8 0 R]";
    let content = b"0 0 9 9 re f 50 50 20 20 re f";
    let input = pages(&[entries], &[content], &[b"<< /No /Stream >>".to_vec()]);
    let (after, report) = keeps("half a page", &input, KEPT);
    assert_eq!((report.removed, report.left.len()), (1, 1));
    assert_eq!(report.left[0].why, WhyLeft::Unread);
    assert_eq!(self::content(&after, 4), "50 50 20 20 re f");
    let said = report.left[0].to_string();
    assert_eq!(said, "3 0 R is not trimmed: not all of it is read");
}

/// **What has no area cannot be kept.**
#[test]
fn an_area_is_asked_for() {
    let input = document("", "0 0 9 9 re f", &[]);
    let document = Document::open(input).expect("it opens");
    for keep in [
        rect(10.0, 10.0, 10.0, 20.0),
        rect(10.0, 10.0, f64::NAN, 20.0),
        rect(10.0, 10.0, f64::INFINITY, 20.0),
    ] {
        let mut editor = document.editor();
        let refused = trim::apply(&mut editor, &TrimOptions::to(keep));
        assert_eq!(refused, Err(FilterError::NoArea));
        assert!(!editor.is_dirty());
        let said = FilterError::NoArea.to_string();
        assert_eq!(said, "the part of the pages that is meant has no area");
    }
    // Nor can what is no number of points away from a box.
    let away = |margin: f64| {
        let area = TrimArea::PageBox(PageBoundary::CropBox, TrimMargins::all(margin));
        let mut editor = document.editor();
        let report = trim::apply(&mut editor, &TrimOptions::to(area));
        (report, editor.is_dirty())
    };
    assert_eq!(away(f64::NAN), (Err(FilterError::NoArea), false));
    assert_eq!(away(f64::INFINITY), (Err(FilterError::NoArea), false));
    // And a page stays that is no larger than what is left out on both sides.
    let (report, is_dirty) = away(-100.0);
    let left = TrimLeft {
        within: at(3),
        why: WhyLeft::NoArea,
    };
    assert_eq!(report.expect("it trims").left, [left]);
    assert!(!is_dirty);
    assert_eq!(
        left.to_string(),
        "3 0 R is not trimmed: the part of it that is meant has no area"
    );
    // Whichever way its corners are given.
    let mut editor = document.editor();
    let options = TrimOptions::to(rect(50.0, 60.0, 20.0, 10.0));
    let report = trim::apply(&mut editor, &options).expect("it trims");
    assert_eq!(counts(&report), (1, 0));
}

/// **Images that a render puts together it still does, and no others** (one adds up what two
/// cover of the pixels on the edge between them): where something was painted between two an
/// empty text object stands for that, and nothing does where it did not matter.
#[test]
fn images_beside_each_other_meet_as_they_did() {
    let resources = "/XObject << /A 9 0 R /B 10 0 R >>";
    let more = [
        b"null".to_vec(),
        image("", [200, 0, 0]),
        image("", [0, 0, 200]),
    ];
    let left = "q 20 0 0 20 50.3 60 cm /A Do Q";
    let right = "q 20 0 0 20 70.3 60 cm /B Do Q";
    let apart = "q 20 0 0 20 50.3 100 cm /B Do Q";
    let path = "10 10 9 9 re f";
    let out = "q 20 0 0 20 5 5 cm /A Do Q";
    let gone = "q 20 0 0 20 5 5 cm Q";
    for (what, content, wanted) in [
        ("two", format!("{left} {right}"), format!("{left} {right}")),
        (
            "a path between",
            format!("{left} {path} {right}"),
            format!("{left} BT ET {right}"),
        ),
        (
            "one before",
            format!("{path} {left} {right}"),
            format!("{left} {right}"),
        ),
        (
            "one after",
            format!("{left} {right} {path}"),
            format!("{left} {right}"),
        ),
        (
            "between others",
            format!("{left} {path} {apart}"),
            format!("{left} {apart}"),
        ),
        (
            "an image between",
            format!("{left} {out} {right}"),
            format!("{left} {gone} {right}"),
        ),
        (
            "both",
            format!("{left} {path} {out} {path} {right}"),
            format!("{left} {gone} BT ET {right}"),
        ),
    ] {
        let (after, report) = keeps(what, &document(resources, &content, &more), KEPT);
        assert_eq!(report.left, [], "{what}");
        assert_eq!(self::content(&after, 4), wanted, "{what}");
    }

    // One that may be laid over another of them, or be beside it, has a render begin anew at
    // some resolutions: it stays under the clip.
    let over = "q 30.05 0 0 20 20.3 60 cm /B Do Q";
    let content = format!("{left} {over} {right}");
    let input = document(resources, &content, &more);
    let (after, report) = keeps("over", &input, rect(50.5, 40.0, 140.0, 150.0));
    let left = TrimLeft {
        within: at(3),
        why: WhyLeft::Together,
    };
    assert_eq!((report.removed, report.clipped), (0, 1));
    assert_eq!(report.left, [left]);
    assert_eq!(
        left.to_string(),
        "3 0 R is not trimmed: something in it is painted together with what is not kept"
    );
    assert_eq!(
        self::content(&after, 4),
        format!("q 50.5 40 89.5 110 re W n {content} Q")
    );
}

/// **Text painted as one stays that way** (9.3.8): from the first glyph on that lets through
/// what is under it, no later one shows through another.
#[test]
fn text_painted_as_one_stays_so() {
    let resources = "/ExtGState << /Half << /ca .5 >> /Whole << /ca 1 >> /Each << /TK false >> >>";
    let shown = |first: &str, last: &str| {
        format!(
            "1 0 0 rg {first} /F0 40 Tf BT /Half gs 50 5 Td (A) Tj {last} 0 50 Td (A) Tj 10 0 Td \
             (B) Tj ET"
        )
    };
    for (what, first, last, why) in [
        // The first of those that stay begins it as the one that goes did.
        ("all", "0 G", "0 G", None),
        (
            "an opaque one after",
            "0 G",
            "/Whole gs",
            Some(WhyLeft::Together),
        ),
        ("each by itself", "/Each gs", "/Whole gs", None),
    ] {
        let input = document(resources, &shown(first, last), &[]);
        match why {
            None => {
                let (_, report) = keeps(what, &input, KEPT);
                assert_eq!(counts(&report), (1, 0), "{what}");
            }
            Some(why) => {
                let (after, report) = trimmed(what, &input, KEPT);
                assert_eq!(report.left, [TrimLeft { within: at(3), why }], "{what}");
                assert_eq!(self::content(&after, 4), shown(first, last), "{what}");
            }
        }
    }
}

/// **What a clip cuts off shows still in the pixel its side is in**, on both sides of that: so
/// it is under the clip too where it is outside there.
#[test]
fn what_is_cut_off_within_a_pixel_shows() {
    // A clip and a square with three tenths of a point between them, in the column of
    // pixels at 60, down over the lower edge of what is kept.
    let content = "1 0 0 rg q 0 0 60.3 200 re W n 60.6 10 20 60 re f Q 0 0 1 rg 90 90 20 20 re f";
    let (after, report) = keeps("near", &document("", content, &[]), KEPT);
    assert_eq!(counts(&report), (0, 1));
    assert_eq!(self::content(&after, 4), format!("{CLIP} {content} Q"));
    let content = content.replace("60.6 10", "61.4 10");
    let (after, report) = keeps("a pixel away", &document("", &content, &[]), KEPT);
    assert_eq!(counts(&report), (0, 0));
    assert_eq!(self::content(&after, 4), content);
}

/// **Each part of an object stands by itself**: one goes that has parts on two sides of what is
/// kept, or around a corner of it, and none in it.
#[test]
fn what_has_no_part_inside_goes() {
    let more = [
        b"null".to_vec(),
        raw_stream("/Subtype /Form", b"10 45 29.5 5 re f 45 10 5 5 re f"),
    ];
    let resources = "/XObject << /Around 9 0 R >>";
    let content =
        "1 0 0 rg 60 60 20 20 re f /F0 8 Tf BT 31 100 Td [(A) -14000 (A)] TJ ET /Around Do";
    let (after, report) = keeps("around", &document(resources, content, &more), KEPT);
    assert_eq!(counts(&report), (2, 0));
    assert_eq!(
        self::content(&after, 4),
        "1 0 0 rg 60 60 20 20 re f /F0 8 Tf BT 31 100 Td ET"
    );
    // With one that is, all of it stays; and does so once there is a clip, under which each
    // of the others shows nowhere, or in a trace of itself.
    let content = content.replace("-14000 (A)", "-6000 (A) -7000 (A)");
    let more = [
        b"null".to_vec(),
        raw_stream(
            "/Subtype /Form",
            b"10 45 29.5 5 re f 45 10 5 5 re f 135 120 20 5 re f",
        ),
    ];
    let (after, report) = keeps("inside too", &document(resources, &content, &more), KEPT);
    assert_eq!(counts(&report), (0, 2));
    assert_eq!(self::content(&after, 4), format!("{CLIP} {content} Q"));
}

/// What a clip to all around [`KEPT`] is written as: that is left out of a rectangle that
/// goes 14 400 points past the page (8.5.3.3.3).
const CLIP_AROUND: &str = "q -14400 -14400 29000 29000 re 40 40 100 110 re W* n";

/// **An area is taken out** as one is kept: what is wholly inside of it goes, and what
/// crosses its edge stays, under a clip that leaves it out.
#[test]
fn what_is_around_an_area_stays() {
    let resources = "/XObject << /In 9 0 R /Out 10 0 R /X 11 0 R /Y 12 0 R >>";
    let more = [
        b"null".to_vec(),
        image("", [200, 0, 0]),
        image("", [0, 200, 0]),
        form("", "50 50 20 20 re f 10 90 20 20 re f"),
        form("", "60 60 9 9 re f 80 60 9 9 re f"),
    ];
    let around = |what: &str, content: &str| {
        let input = document(resources, content, &more);
        let (after, report) = keeps(what, &input, Kept::Around(KEPT));
        (counts(&report), self::content(&after, 4), after)
    };
    let (counted, page, after) = around(
        "each kind",
        "1 0 0 rg 50 50 20 20 re f 10 10 20 20 re f /F0 10 Tf BT 60 80 Td (AB) Tj 0 85 Td \
         (CD) Tj ET q 20 0 0 20 100 60 cm /In Do Q q 20 0 0 20 160 60 cm /Out Do Q /X Do /Y Do",
    );
    assert_eq!(counted, (1 + 1 + 1 + 1 + 3, 0));
    assert_eq!(
        page,
        "1 0 0 rg 10 10 20 20 re f /F0 10 Tf BT 60 80 Td 0 85 Td (CD) Tj ET \
         q 20 0 0 20 100 60 cm Q q 20 0 0 20 160 60 cm /Out Do Q /X Do"
    );
    assert_eq!(content(&after, 11), "10 90 20 20 re f");
    assert_eq!(named(&after, at(3), "XObject"), ["Out", "X"]);

    let (counted, page, _) = around(
        "across",
        "1 0 0 rg 50 50 20 20 re f 30 60 30 10 re f 10 10 20 20 re f 0 0 200 200 re S",
    );
    assert_eq!(counted, (1, 2));
    assert_eq!(
        page,
        format!("{CLIP_AROUND} 1 0 0 rg 30 60 30 10 re f 10 10 20 20 re f 0 0 200 200 re S Q")
    );

    // Where a clip leaves the area out already none is written, and what is in it goes.
    let clip = "0 0 200 200 re 30 30 120 130 re W* n";
    let (counted, page, _) = around(
        "left out",
        &format!("1 0 0 rg q {clip} 60 60 20 20 re f 20 60 30 10 re f Q 5 5 20 20 re f"),
    );
    assert_eq!(counted, (1, 0));
    assert_eq!(
        page,
        format!("1 0 0 rg q {clip} 20 60 30 10 re f Q 5 5 20 20 re f")
    );
}

/// Squares seven points a side, at every twelfth point of the pages of a fixture and a
/// little around them: a page that draws them, and their boxes.
fn squares() -> (String, Vec<[f64; 4]>) {
    let along = || (-4..18i32).map(|at| f64::from(at) * 12.0);
    let each = along().flat_map(|y| along().map(move |x| [x, y, x + 7.0, y + 7.0]));
    let each: Vec<[f64; 4]> = each.collect();
    let drawn = each.iter().zip(0u32..).map(|([x, y, ..], at)| {
        let (across, up) = (f64::from(at % 22) / 25.0, f64::from(at / 22) / 25.0);
        format!("{across} {up} .4 rg {x} {y} 7 7 re f\n")
    });
    (drawn.collect(), each)
}

/// The boxes of the rectangles that `content` fills.
fn filled(content: &str) -> Vec<[f64; 4]> {
    let mut operations = Operations::new(content.as_bytes());
    let (mut made, mut each) = (Vec::new(), Vec::new());
    while let Some(operation) = operations.next_operation() {
        match operation.operator {
            b"re" => {
                let sides = operation.operands.iter().map(|side| match side {
                    Token::Number(side) => *side,
                    other => panic!("{other:?} is no number"),
                });
                let [x, y, width, height] = sides.collect::<Vec<_>>().try_into().expect("four");
                made.push([x, y, x + width, y + height]);
            }
            b"f" => each.append(&mut made),
            b"n" => made.clear(),
            _ => {}
        }
    }
    each
}

/// ED-07.2's exit test. Of a page with boxes of its own, and a rotated one that states two of
/// them, each box is kept and taken out, as it is and with margins around it and into it: what
/// is wholly outside of what is kept goes and nothing else does, and the page draws what it
/// drew with the rest painted white.
#[test]
fn boxes_with_margins_keep_or_exclude() {
    let entries = [
        "/CropBox [10 20 190 180] /BleedBox [15 25 185 170] /TrimBox [30 40 160 150] \
         /ArtBox [50 60 120 130]",
        "/MediaBox [-30 10 170 190] /Rotate 90 /TrimBox [0 40 100 100] /Contents 4 0 R",
    ];
    let whole = rect(-30.0, 10.0, 170.0, 190.0);
    // In the order of `PageBoundary::ALL`. What a page states none of is its crop box, and
    // that its media box (14.11.2.1).
    let boxes = [
        [
            rect(0.0, 0.0, 200.0, 200.0),
            rect(10.0, 20.0, 190.0, 180.0),
            rect(15.0, 25.0, 185.0, 170.0),
            rect(30.0, 40.0, 160.0, 150.0),
            rect(50.0, 60.0, 120.0, 130.0),
        ],
        [whole, whole, whole, rect(0.0, 40.0, 100.0, 100.0), whole],
    ];
    let (drawn, squares) = squares();
    let input = pages(&entries, &[drawn.as_bytes()], &[]);
    let document = Document::open(input.clone()).expect("it opens");
    let margins = [
        TrimMargins::default(),
        TrimMargins::all(8.0),
        TrimMargins::all(-9.0),
        TrimMargins {
            left: 5.0,
            bottom: -7.0,
            right: -20.0,
            top: 12.0,
        },
    ];
    for (of, boundary) in PageBoundary::ALL.into_iter().enumerate() {
        for (margins, excludes) in margins.into_iter().flat_map(|by| [(by, false), (by, true)]) {
            let what = format!("{boundary:?} {margins:?} {excludes}");
            let mut editor = document.editor();
            let options = TrimOptions {
                excludes,
                ..TrimOptions::to(TrimArea::PageBox(boundary, margins))
            };
            let report = trim::apply(&mut editor, &options).expect("it trims");
            let after = saved(&what, &input, &editor);
            let (mut gone, mut across) = (0, 0);
            for (page, (boxes, entries)) in (0u32..).zip(boxes.iter().zip(entries)) {
                let own = boxes[of];
                let area = [
                    own.x0 - margins.left,
                    own.y0 - margins.bottom,
                    own.x1 + margins.right,
                    own.y1 + margins.top,
                ];
                let is_apart = |[x0, y0, x1, y1]: &[f64; 4]| {
                    *x0 >= area[2] || *x1 <= area[0] || *y0 >= area[3] || *y1 <= area[1]
                };
                let is_held = |[x0, y0, x1, y1]: &[f64; 4]| {
                    *x0 >= area[0] && *x1 <= area[2] && *y0 >= area[1] && *y1 <= area[3]
                };
                let goes = |square: &[f64; 4]| match excludes {
                    true => is_held(square),
                    false => is_apart(square),
                };
                let stay: Vec<_> = squares.iter().filter(|own| !goes(own)).copied().collect();
                let page_ref = after.editor().page_ref(page).expect("a page");
                let streams = after.editor().page_contents(page_ref);
                let content = self::content(&after, streams[0].num);
                assert_eq!(filled(&content), stay, "{what}: page {page}");
                gone += squares.len() - stay.len();
                let crosses = |own: &&[f64; 4]| !is_apart(own) && !is_held(own);
                across += squares.iter().filter(crosses).count();

                // The page with what is not kept painted white.
                let [x0, y0, x1, y1] = area;
                let white = match excludes {
                    true => format!("1 g {x0} {y0} {} {} re f", x1 - x0, y1 - y0),
                    false => format!(
                        "1 g -99 -99 399 399 re {x0} {y0} {} {} re f*",
                        x1 - x0,
                        y1 - y0
                    ),
                };
                let entries = entries.replace("/Contents 4 0 R", "");
                let painted = pages(&[&entries], &[drawn.as_bytes(), white.as_bytes()], &[]);
                let painted = Document::open(painted).expect("it opens");
                assert!(
                    render(&painted, 0, 72.0).data == render(&after, page, 72.0).data,
                    "{what}: page {page}"
                );
            }
            assert_eq!(counts(&report), (gone, across), "{what}");
            // Another changes nothing.
            let mut again = after.editor();
            trim::apply(&mut again, &options).expect("it trims");
            assert!(!again.is_dirty(), "{what}");
        }
    }
}

/// The leaves of the objects of a page (ED-01), in order: what each is, where it is placed
/// and its box, and the box of what shows of it.
fn leaves(document: &Document) -> Vec<(String, [f64; 4])> {
    let editor = document.editor();
    let objects = page_objects::read(&editor, 0).expect("a page");
    let leaf = |(_, object): (ObjectId, &PageObject)| {
        let what = match &object.kind {
            ObjectKind::Form { .. } => return None,
            ObjectKind::Path { segments, .. } => format!("a path of {}", segments.len()),
            ObjectKind::Text(run) => format!("the text {}", run.text),
            ObjectKind::Image { reference, .. } => format!("the image {reference:?}"),
            ObjectKind::InlineImage => "an inline image".to_owned(),
            ObjectKind::Shading { .. } => "a shading".to_owned(),
            other => format!("{other:?}"),
        };
        let (x0, y0, x1, y1) = object.visible.or(object.bbox).expect("it is somewhere");
        let what = format!("{what} at {:?} in {:?}", object.placement, object.bbox);
        Some((what, [x0, y0, x1, y1]))
    };
    objects.walk().into_iter().filter_map(leaf).collect()
}

/// ED-07.1's exit test. Of a page with an object of each kind (ED-01) inside of what is kept,
/// one across its edge and one outside, in the page and in a form, those outside are no
/// longer in the streams, all others are, and the page draws inside what it drew.
#[test]
fn outside_objects_go_and_the_render_stays() {
    let axial = "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 0 200] /Extend [true true] \
        /Function << /FunctionType 2 /Domain [0 1] /C0 [1 .8 0] /C1 [0 .4 1] /N 1 >> >>";
    // Each where it is moved to, in fifteen points a side.
    let each = [
        "2 w 1 0 0 rg 0 0 1 RG 1 1 12 12 re B",
        "0 .5 0 rg BT /F0 14 Tf 1 1 Td (B) Tj ET",
        "/T3 14 Tf .5 0 .5 rg BT (a) Tj ET",
        "q 15 0 0 15 0 0 cm /Image Do Q",
        "q 13 2 -2 13 2 0 cm BI /W 1 /H 1 /BPC 8 /CS /G ID @ EI Q",
        "q 1 1 13 9 re W n /Axial sh Q",
    ];
    let columns = [130.6, 180.0, 60.0, 0.0];
    let placed = |up: usize| {
        let row = each.iter().enumerate().flat_map(|(at, content)| {
            let up = up + 16 * at;
            columns.map(|left| format!("q 1 0 0 1 {left} {up} cm {content} Q\n"))
        });
        row.collect::<String>()
    };
    let resources = "/XObject << /Image 11 0 R /Form 12 0 R >> /Shading << /Axial 13 0 R >>";
    let mut more = letters().to_vec();
    more.push(image("", [40, 160, 200]));
    more.push(form("", &placed(0)));
    more.push(axial.as_bytes().to_vec());
    let content = format!("{} q 1 0 0 1 0 100 cm /Form Do Q", placed(2));
    let input = document(resources, &content, &more);

    let keep = rect(45.0, 25.3, 139.5, 180.0);
    let before = Document::open(input.clone()).expect("it opens");
    let (after, report) = keeps("a page", &input, keep);
    let is_outside = |[x0, y0, x1, y1]: [f64; 4]| {
        x0 >= keep.x1 || x1 <= keep.x0 || y0 >= keep.y1 || y1 <= keep.y0
    };
    let is_inside = |[x0, y0, x1, y1]: [f64; 4]| {
        x0 >= keep.x0 && x1 <= keep.x1 && y0 >= keep.y0 && y1 <= keep.y1
    };
    let objects = leaves(&before);
    assert_eq!(objects.len(), 2 * each.len() * columns.len());
    let (out, stay): (Vec<_>, Vec<_>) = objects.into_iter().partition(|(_, own)| is_outside(*own));
    let inside = stay.iter().filter(|(_, own)| is_inside(*own)).count();
    assert!(inside >= 8, "{inside}");
    assert!(out.len() >= 24, "{}", out.len());
    assert_eq!(counts(&report), (out.len(), stay.len() - inside));
    let named = |objects: Vec<(String, [f64; 4])>| {
        let names = objects.into_iter().map(|(what, _)| what);
        names.collect::<Vec<String>>()
    };
    assert_eq!(named(leaves(&after)), named(stay));
    // Nor is what drew the others in the streams, of which the page draws the form.
    let paints = [4, 12].map(|num| {
        let content = self::content(&after, num);
        let mut operations = Operations::new(content.as_bytes());
        let mut count = 0;
        while let Some(operation) = operations.next_operation() {
            let paints = [&b"B"[..], b"Tj", b"Do", b"BI", b"sh"];
            count += usize::from(paints.contains(&operation.operator));
        }
        count
    });
    assert_eq!(paints.iter().sum::<usize>(), leaves(&after).len() + 1);
}

/// The part of `before`, a picture of a page at a dot a point whose crop box is `was`, that is
/// in `crop`, both of whole points; the page is turned by `rotation`.
fn part(before: &Bitmap, rotation: u16, [was, crop]: [Rect; 2]) -> Vec<u8> {
    let whole = |points: f64| points as usize;
    // From the upper left corner: a page turned by 90 degrees has its left side above.
    let (left, top) = match rotation {
        90 => (crop.y0 - was.y0, crop.x0 - was.x0),
        _ => (crop.x0 - was.x0, was.y1 - crop.y1),
    };
    let (mut width, mut height) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
    if rotation == 90 {
        std::mem::swap(&mut width, &mut height);
    }
    let rows = before.data.chunks_exact(3 * before.width as usize);
    let rows = rows.skip(whole(top)).take(whole(height));
    rows.flat_map(|row| &row[3 * whole(left)..][..3 * whole(width)])
        .copied()
        .collect()
}

/// The crop box of page `index`.
fn crop_box(document: &Document, index: u32) -> Rect {
    let (x0, y0, x1, y1) = document.page(index).expect("a page").crop_box();
    rect(x0, y0, x1, y1)
}

/// **Auto-crop sets the crop box to the box of a page's marks** ([`tinker_pdf::Marks`]) and a
/// tolerance around it, and to no more than it was; the page draws what it drew there.
#[test]
fn auto_crop_takes_the_marks_box() {
    let entries = |own: &str| {
        format!("/Resources << /Font << /F0 5 0 R >> /XObject << /I 8 0 R /X 9 0 R >> >> {own}")
    };
    let cases: [(&str, &str, &str, Rect); 8] = [
        (
            "a fill",
            "",
            "50 60 100 80 re f",
            rect(50.0, 60.0, 150.0, 140.0),
        ),
        (
            "a stroke",
            "",
            "4 w 20 100 m 180 100 l S",
            rect(20.0, 98.0, 180.0, 102.0),
        ),
        (
            "what a clip leaves",
            "",
            "30 30 40 60 re W n 0 0 200 200 re f",
            rect(30.0, 30.0, 70.0, 90.0),
        ),
        (
            "an image and a form",
            "",
            "q 64 0 0 32 10 20 cm /I Do Q /X Do",
            rect(10.0, 20.0, 160.0, 130.0),
        ),
        (
            "text",
            "",
            // Its wedge is 56 hundredths of an em wide and 70 high.
            "BT /F0 100 Tf 30 40 Td (A) Tj ET",
            rect(30.0, 40.0, 86.0, 110.0),
        ),
        (
            "a page that is turned",
            "/Rotate 90",
            "10 20 30 5 re f 0 .5 0 rg 100 150 20 10 re f",
            rect(10.0, 20.0, 120.0, 160.0),
        ),
        (
            "a page with a crop box",
            "/CropBox [40 30 160 180]",
            "0 0 100 100 re f",
            rect(40.0, 30.0, 100.0, 100.0),
        ),
        (
            "to its edges",
            "",
            "0 0 200 200 re f",
            rect(0.0, 0.0, 200.0, 200.0),
        ),
    ];
    for (what, own, content, marks) in cases {
        let more = [
            image("", [200, 30, 40]),
            form("/Matrix [2 0 0 2 0 0]", "0 0 1 rg 60 40 20 25 re f"),
        ];
        let input = pages(
            &[&entries(own)],
            &[format!("1 0 0 rg {content}").as_bytes()],
            &more,
        );
        let before = Document::open(input.clone()).expect("it opens");
        let was = crop_box(&before, 0);
        let page = before.page(0).expect("a page");
        let read = page.analysis(&RenderOptions::default()).marks;
        let (x0, y0, x1, y1) = read.expect("marks").points;
        let near = |one: Rect, other: Rect| {
            let sides = [
                (one.x0, other.x0),
                (one.y0, other.y0),
                (one.x1, other.x1),
                (one.y1, other.y1),
            ];
            sides.iter().all(|(one, other)| (one - other).abs() < 1e-6)
        };
        assert!(near(rect(x0, y0, x1, y1), marks), "{what}: {read:?}");
        for margin in [0.0, 5.0] {
            let options = CropOptions::with_margin(margin);
            let mut editor = before.editor();
            let report = trim::auto_crop(&mut editor, &options).expect("it crops");
            let to = rect(
                (marks.x0 - margin).max(was.x0),
                (marks.y0 - margin).max(was.y0),
                (marks.x1 + margin).min(was.x1),
                (marks.y1 + margin).min(was.y1),
            );
            assert_eq!(report.left, [], "{what}");
            let cropped: Vec<u32> = report.cropped.iter().map(|(index, _)| *index).collect();
            assert_eq!(cropped, [0][..usize::from(to != was)], "{what}");
            assert_eq!(editor.is_dirty(), to != was, "{what}");
            let after = saved(what, &input, &editor);
            assert!(near(crop_box(&after, 0), to), "{what}: {report:?}");
            let picture = render(&after, 0, 72.0);
            let pictured = part(&render(&before, 0, 72.0), page.rotation(), [was, to]);
            assert!(picture.data == pictured, "{what} with {margin} around");
            let mut again = after.editor();
            let more = trim::auto_crop(&mut again, &options).expect("it crops");
            assert_eq!(more, CropReport::default(), "{what} again");
            assert!(!again.is_dirty(), "{what} again");
        }
    }

    // Of several pages each has its own, and one is cropped alone.
    let entries = entries("");
    let second = "/Contents 10 0 R";
    let more = [
        image("", [200, 30, 40]),
        form("", "60 40 20 25 re f"),
        raw_stream("", b"20 30 40 50 re f"),
    ];
    let input = pages(&[&entries, second, second], &[b"50 60 100 80 re f"], &more);
    let document = Document::open(input.clone()).expect("it opens");
    let [first, other] = [rect(48.0, 58.0, 152.0, 142.0), rect(18.0, 28.0, 62.0, 82.0)];
    let options = CropOptions::with_margin(2.0);
    let mut editor = document.editor();
    let report = trim::auto_crop(&mut editor, &options).expect("it crops");
    assert_eq!(report.cropped, [(0, first), (1, other), (2, other)]);
    let mut editor = document.editor();
    let report = trim::auto_crop_page(&mut editor, 2, &options).expect("it crops");
    assert_eq!(report.cropped, [(2, other)]);
    let after = saved("one page", &input, &editor);
    let boxes = [0, 1, 2].map(|index| crop_box(&after, index));
    let whole = rect(0.0, 0.0, 200.0, 200.0);
    assert_eq!(boxes, [whole, whole, other]);
    let past = trim::auto_crop_page(&mut editor, 3, &options);
    assert!(matches!(
        past,
        Err(FilterError::NoSuchPage { page: 3, pages: 3 })
    ));
}

/// **A page keeps its crop box where nothing says another**: one that draws nothing, one a
/// part of whose content does not decode, and one whose margins leave nothing.
#[test]
fn a_page_stays_uncropped_that_nothing_is_known_of() {
    let one = |content: &str| document("", content, &[]);
    let entries = "/Resources << >> /Contents [4 0 R 8 0 R]";
    let half = pages(
        &[entries],
        &[b"50 50 20 20 re f"],
        &[b"<< /No /Stream >>".to_vec()],
    );
    let spaces = one("BT /F0 9 Tf 50 50 Td (   ) Tj ET");
    for (what, input, margin, why) in [
        ("nothing", one("1 0 0 rg"), 5.0, WhyLeft::NoArea),
        ("spaces", spaces, 5.0, WhyLeft::NoArea),
        ("half a page", half, 5.0, WhyLeft::Unread),
        (
            "margins inward",
            one("50 50 20 30 re f"),
            -10.0,
            WhyLeft::NoArea,
        ),
    ] {
        let document = Document::open(input).expect("it opens");
        let mut editor = document.editor();
        let options = CropOptions::with_margin(margin);
        let report = trim::auto_crop(&mut editor, &options).expect("it reads");
        assert_eq!(report.cropped, [], "{what}");
        let left = TrimLeft { within: at(3), why };
        assert_eq!(report.left, [left], "{what}");
        assert!(!editor.is_dirty(), "{what}");
    }
    let document = Document::open(one("50 50 20 30 re f")).expect("it opens");
    let options = CropOptions::with_margin(f64::NAN);
    let refused = trim::auto_crop(&mut document.editor(), &options);
    assert_eq!(refused, Err(FilterError::NoArea));
}

/// **What a page draws is what is asked for**: annotations count where a render has them, and
/// text no face is found for counts by its em boxes, which no render here paints and others do.
#[test]
fn what_counts_as_drawn_is_asked_for() {
    let resources = "/Resources << /Font << /F0 5 0 R /H 8 0 R /S 11 0 R >> >>";
    let font = |name: &str, encoding: &str, more: &str| {
        let own = "<< /Type /Font /Subtype /Type1";
        format!("{own} /BaseFont /{name} /Encoding {encoding} {more} >>").into_bytes()
    };
    let more = [
        font("Helvetica", "/WinAnsiEncoding", ""),
        b"<< /Type /Annot /Subtype /Square /Rect [150 20 170 40] /AP << /N 10 0 R >> >>".to_vec(),
        raw_stream(
            "/Subtype /Form /BBox [0 0 20 20]",
            b"0 0 1 rg 0 0 20 20 re f",
        ),
        // Symbols of its own (9.8.2), its `M` by a name that says no character, so that no
        // build has a face for it.
        font(
            "Unheard",
            "<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [77 /unheard] >>",
            "/FontDescriptor << /Type /FontDescriptor /FontName /Unheard /Flags 4 \
             /FontBBox [0 0 0 0] /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 \
             /StemV 80 /MissingWidth 500 >>",
        ),
    ];
    let cropped = |entries: &str, content: &[u8], options: &CropOptions| {
        let input = pages(&[&format!("{resources} {entries}")], &[content], &more);
        let document = Document::open(input).expect("it opens");
        let report = trim::auto_crop(&mut document.editor(), options).expect("it crops");
        assert_eq!(report.left, []);
        report.cropped[0].1
    };
    let square = b"1 0 0 rg 50 60 40 40 re f";
    let mut options = CropOptions::with_margin(1.0);
    let annotated = "/Annots [9 0 R]";
    assert_eq!(
        cropped(annotated, square, &options),
        rect(49.0, 19.0, 171.0, 101.0)
    );
    options.render.annotations = false;
    assert_eq!(
        cropped(annotated, square, &options),
        rect(49.0, 59.0, 91.0, 101.0)
    );

    // An em box is from 40 to 50 along the line, and what is after it are spaces.
    let shown = |font: &str| {
        let text = format!("BT {font} 20 Tf 40 130 Td (M         ) Tj ET");
        format!("1 0 0 rg 50 60 40 40 re f {text}").into_bytes()
    };
    let mut options = CropOptions::with_margin(0.0);
    let to = cropped("", &shown("/S"), &options);
    assert!((to.x0 - 36.0).abs() < 1e-6 && to.x1 == 90.0, "{to:?}");
    assert!(to.y0 == 60.0 && to.y1 > 130.0 && to.y1 < 160.0, "{to:?}");
    // With a face it counts by its outline: of that, `M` is a wedge as `A` is.
    let face = SimpleFontProvider::new(render_support::curvy_font());
    options.fonts = Some(std::sync::Arc::new(face));
    let to = cropped("", &shown("/H"), &options);
    assert!((to.y1 - 144.0).abs() < 1e-6 && to.x0 == 40.0, "{to:?}");
}

fn one_of(all: &'static [&'static str]) -> impl Strategy<Value = String> {
    proptest::sample::select(all).prop_map(String::from)
}

/// A point of the page, or a little outside it.
fn point() -> impl Strategy<Value = String> {
    let along = || (-20..216i32).prop_map(|at| f64::from(at) * 1.03);
    (along(), along()).prop_map(|(x, y)| format!("{x} {y}"))
}

/// What stands in a text object of a page of [`everything`].
fn text_operator() -> impl Strategy<Value = String> {
    let shows = "[abAB ]{1,3}";
    prop_oneof![
        4 => one_of(&["/F0 16 Tf", "/F0 30 Tf", "/F0 9 Tf", "/T3 16 Tf", "/T3 9 Tf", "/T3 30 Tf"]),
        3 => one_of(&["0 Tr", "1 Tr", "2 Tr", "3 Tr", "4 Tr", "7 Tr"]),
        2 => one_of(&["2 Tc", "4 Tw", "50 Tz", "20 TL", "4 Ts", "T*", "T*"]),
        8 => point().prop_map(|to| format!("{to} Td")),
        2 => point().prop_map(|to| format!("{to} TD")),
        3 => point().prop_map(|to| format!("1 0 0 1 {to} Tm")),
        2 => point().prop_map(|to| format!(".8 .6 -.6 .8 {to} Tm")),
        12 => shows.prop_map(|text| format!("({text}) Tj")),
        3 => (shows, -9..9i32, shows).prop_map(|(a, by, b)| format!("[({a}) {} ({b})] TJ", by * 125)),
        2 => shows.prop_map(|text| format!("({text}) '")),
        2 => shows.prop_map(|text| format!("2 4 ({text}) \"")),
        2 => one_of(&["/Half gs", "/Whole gs", "/Mul gs", "1 0 0 rg", "0 0 1 rg", ".3 w", "2 w"]),
        1 => one_of(&["() Tj", "Tj", "125 TJ", "() '", "/Nope 9 Tf", "/Span BMC", "EMC"]),
    ]
}

/// A step of a page of [`everything`]: most are what may stand by itself in one (8.2), and
/// some leave something open, or go on from what is.
fn step() -> impl Strategy<Value = String> {
    let text = (one_of(&["/F0 16 Tf", "/T3 16 Tf", "/F0 30 Tf"]), point());
    let text = (text, proptest::collection::vec(text_operator(), 1..7));
    prop_oneof![
        8 => text.prop_map(|((font, to), rest)| format!("BT {font} {to} Td {} ET", rest.join(" "))),
        6 => (point(), one_of(&["f", "f", "S", "B*", "W n", "W f"]))
            .prop_map(|(to, ends)| format!("{to} 30 40 re {ends}")),
        2 => (point(), point()).prop_map(|(from, to)| format!("{from} m {to} l S")),
        1 => (point(), point(), point())
            .prop_map(|(from, by, to)| format!("{from} m {by} {to} v h B")),
        9 => image_operator(),
        4 => one_of(&["/X Do", "/Y Do", "/Z Do", "/Axial sh", "/Mesh sh"]),
        3 => one_of(&["q", "q", "Q", "Q"]),
        2 => one_of(&["1 0 0 rg", "0 0 1 rg", "0 .5 0 RG", ".3 w", "9 w", "/Pattern cs /Cell scn"]),
        4 => one_of(&[
            "/Half gs", "/Whole gs", "/Whole gs", "/Mul gs", "/Each gs", "/Mask gs", "/Both gs",
            "/Adjust gs",
        ]),
        3 => (point(), one_of(&[
            "1 0 0 1", "0 1 -1 0", "-1 0 0 1", ".5 0 0 .5", ".8 .6 -.6 .8",
        ])).prop_map(|(to, way)| format!("{way} {to} cm")),
        2 => one_of(&["BT", "ET", "S", "n", "f", "h", "W", "W*", "/Nothing Do", "/Span BMC", "EMC"]),
        1 => (point(), one_of(&["m", "l", "Td"])).prop_map(|(to, does)| format!("{to} {does}")),
        1 => (point(), point()).prop_map(|(by, to)| format!("{by} {to} v")),
    ]
}

/// An image of a page of [`everything`]: most stand edge to edge with others, or a little
/// over them, or a little apart.
fn image_operator() -> impl Strategy<Value = String> {
    let square = one_of(&[
        "20.3 0 0 20.3",
        "20.3 0 0 20.3",
        "40.6 0 0 20.3",
        "20.3 0 0 -20.3",
        "0 20.3 -20.3 0",
        "15 4 -4 15",
    ]);
    let along = || {
        let by = proptest::sample::select(&[0.0, 0.0, 0.0, 0.005, -0.005, 0.1, -0.1, 0.4, 7.0][..]);
        (0..10i32, by).prop_map(|(at, by)| f64::from(at) * 20.3 + by)
    };
    let drawn = one_of(&[
        "/I Do",
        "/I Do",
        "/K Do",
        "/J Do",
        "/S Do",
        "BI /W 1 /H 1 /BPC 8 /CS /G ID @ EI",
    ]);
    (square, along(), along(), drawn)
        .prop_map(|(square, x, y, drawn)| format!("q {square} {x} {y} cm {drawn} Q"))
}

/// A document whose page is the first of `streams` and draws the rest: three forms, of which
/// the second brings resources and the third has no box, a mask's group and a tiling
/// pattern's cell; and a Type 3 font whose glyphs `a` and `b` are `procedures`.
fn everything(streams: &[String], procedures: &[String]) -> Vec<u8> {
    let names = "/XObject << /X 11 0 R /Y 12 0 R /Z 13 0 R /I 16 0 R /J 17 0 R /S 19 0 R \
        /K 22 0 R >> /Shading << /Axial 20 0 R /Mesh 21 0 R >> /Pattern << /Cell 15 0 R >> \
        /ExtGState << /Half << /ca .5 /CA .5 >> /Mul << /BM /Multiply >> /Each << /TK false >> \
        /Whole << /ca 1 /CA 1 /BM /Normal /SMask /None /TK true /SA false >> \
        /Adjust << /SA true >> /Mask << /SMask << /S /Luminosity /G 14 0 R >> >> \
        /Both << /TK false /SMask << /S /Alpha /G 14 0 R >> >> >>";
    let own = format!("/Resources << /Font << /F0 5 0 R /T3 8 0 R >> {names} >>");
    let stream = |entries: &str, content: &str| raw_stream(entries, content.as_bytes());
    let boxed = format!("/Subtype /Form /BBox [20 10 150 120] /Matrix [.9 .2 -.2 .9 20 5] {own}");
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let mask = "/Subtype /Image /Width 2 /Height 2 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    // Of colours each to itself: between two a render of a gradient may be a level off, by how
    // much of it shows.
    let colours = ["1 .8 0", "0 .4 1", ".2 .9 .3", ".9 .2 .7"].map(|colour| {
        format!("<< /FunctionType 2 /Domain [0 1] /C0 [{colour}] /C1 [{colour}] /N 1 >> ")
    });
    let axial = format!(
        "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 90 200] /Extend [true true] \
         /Function << /FunctionType 3 /Domain [0 1] /Bounds [.2 .5 .7] /Encode [0 1 0 1 0 1 0 1] \
         /Functions [{}] >> >>",
        colours.concat()
    );
    let mesh = [
        [0, 0, 0, 200, 0, 0],
        [0, 255, 0, 0, 200, 0],
        [0, 0, 255, 0, 0, 200],
    ];
    let stencil = "/Subtype /Image /ImageMask true /Width 8 /Height 2 /BitsPerComponent 1";
    let more = [
        letters()[0].clone(),
        stream("", &procedures[0]),
        stream("", &procedures[1]),
        form("", &streams[1]),
        stream(&boxed, &streams[2]),
        stream(&format!("/Subtype /Form {own}"), &streams[3]),
        form(group, &format!("1 g 0 0 200 200 re f {}", streams[4])),
        stream(
            "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 50 50] /XStep 50 /YStep 50 \
             /Resources << >>",
            "0 1 1 rg 0 0 50 25 re f",
        ),
        image("", [200, 30, 40]),
        image("/SMask 18 0 R", [30, 40, 200]),
        raw_stream(mask, &[255, 128, 0, 255]),
        raw_stream(stencil, &[0b0101_0011, 0b1100_1010]),
        axial.as_bytes().to_vec(),
        raw_stream(
            "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
             /BitsPerFlag 8 /Decode [0 90 0 90 0 1 0 1 0 1]",
            &mesh.concat(),
        ),
        image("", [40, 200, 30]),
    ];
    document(names, &streams[0], &more)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever a page and what it draws hold, trimmed they draw in what is kept what they
    /// drew, and nothing elsewhere, or the page is said to stay as it was.
    #[test]
    fn any_page_draws_inside_what_it_drew(streams in proptest::collection::vec((
        proptest::sample::select(&["", "", "BT /F0 16 Tf 40 40 Td", "/Half gs BT /F0 30 Tf"][..]),
        proptest::collection::vec(step(), 0..12),
    ), 5), procedures in proptest::collection::vec((
        proptest::sample::select(&["10 0 d0", "10 0 0 0 9 9 d1", "10 0 0 0 99 99 d1 BT", ""][..]),
        proptest::collection::vec(step(), 0..3),
    ), 2), corner in (0..1500i32, 0..1500i32), sides in (50..1500i32, 50..1500i32),
        excludes in proptest::bool::ANY,
        dpi in proptest::sample::select(&[72.0, 100.0, 150.0][..]),
    ) {
        let whole = |(first, rest): &(&str, Vec<String>)| format!("{first} {}", rest.join("\n"));
        let streams: Vec<String> = streams.iter().map(whole).collect();
        let procedures: Vec<String> = procedures.iter().map(whole).collect();
        let input = everything(&streams, &procedures);
        let [left, bottom, across, up] =
            [corner.0, corner.1, sides.0, sides.1].map(|tenths| f64::from(tenths) / 10.0);
        let area = rect(left, bottom, left + across, bottom + up);
        let keep = if excludes { Kept::Around(area) } else { Kept::In(area) };
        let before = Document::open(input).expect("it opens");
        let mut editor = before.editor();
        let report = trim::apply(&mut editor, &keep.options()).expect("it trims");
        let after = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
        let is_as_it_was = |left: &TrimLeft| left.why != WhyLeft::Unread;
        let stays = report.left.iter().any(is_as_it_was) && !editor.is_dirty();
        let pictures = [&before, &after].map(|document| render(document, 0, dpi));
        match stays {
            true => prop_assert!(pictures[0].data == pictures[1].data, "{report:?}"),
            false => {
                let other = first_other(&pictures[0], &pictures[1], keep, dpi);
                let content = self::content(&after, 4);
                prop_assert!(other.is_none(), "{other:?} of {keep:?} {report:?}\n{content}");
                let mut again = after.editor();
                let more = trim::apply(&mut again, &keep.options()).expect("it trims");
                prop_assert!(!again.is_dirty(), "{keep:?} {report:?} {more:?}\n{content}");
            }
        }
    }
}
