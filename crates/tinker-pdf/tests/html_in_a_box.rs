//! HTML in a box on a page that is there already
//! (`docs/features/creation.md`, *HTML in a box*).
//!
//! What a box shows is held to the picture of the same markup laid out by
//! itself, on a page of the box's size with no margin, drawn where the box is
//! through a matrix worked out from where the corners of that page land.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]
#![cfg(feature = "html")]

mod epub_support;
mod pagination_support;
mod pdfa_support;
mod render_support;
mod written_support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use epub_support::typeface::Face;
use pagination_support::{content, drawn, report, saved, SIZE};
use render_support::{ink, pixel, raw_pdf, raw_stream, same_picture};
use tinker_pdf::epub::read::{Resources, Unavailable};
use tinker_pdf::epub::Limits;
use tinker_pdf::{
    Action, ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, ArchiveWarning, Artwork,
    Bitmap, Destination, DeviceSpace, Document, DocumentBuilder, FromHtml, HtmlBox, HtmlBoxError,
    HtmlError, HtmlNode, HtmlReport, HtmlTree, HtmlTreeError, LaidHtml, LayerOptions, LayerUsage,
    ObjRef, PageBox, RenderOptions, StampPlacement, WriteMode,
};
use tinker_pdf_cos::{Dict, DocumentEditor, Object, PdfString};
use written_support::authored;

/// A box's rectangle on a page of [`SIZE`].
const PLACE: [f64; 4] = [40.0, 90.0, 260.0, 310.0];

/// Something of everything that a page of HTML is made of, each in its place and
/// none of it past the edge of a box of [`PLACE`]'s size.
const MARKUP: &str = r##"<html><head><link rel="stylesheet" href="box.css"></head><body>
<h1>Paid in full</h1>
<p>The sum of <b>120</b> was received on 9 March, and with it the
<a href="https://example.org/terms">terms</a> of the letter are met.</p>
<p class="set">Nothing more is owed by either of the two that signed it, whatever was
said before of the matter by one of them.</p>
<ul><li>one</li><li>two</li></ul>
<table><tr><td>March</td><td>60</td></tr><tr><td rowspan="1">April</td><td>60</td></tr></table>
<img src="seal.png" style="width: 40px; height: 20px">
<div class="ground"></div>
</body></html>"##;

const SHEET: &str = "@font-face { font-family: Own; src: url(serif.ttf) }
body { margin: 6px; font-family: Own; font-size: 12px; line-height: 15px; color: #203040;
background: #f4f0e0 }
h1 { font-size: 20px; line-height: 24px; margin: 0 0 6px; border-bottom: 2px solid #a02020 }
p { margin: 0 0 6px } .set { text-align: justify } ul { margin: 0; padding-left: 20px }
table { border-collapse: collapse } td { border: 1px solid #208040; padding: 2px 4px }
.ground { height: 20px; border-radius: 6px; background: linear-gradient(90deg, #2060c0, #e0e040) }";

/// What markup may name, and how often it was asked for each.
#[derive(Default)]
struct Shelf {
    asked: BTreeMap<String, usize>,
}

/// A face for the text of a page, which not every build has one for.
fn serif() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../tinker-pdf-font/data/liberation/LiberationSerif-Regular.ttf");
    std::fs::read(path).expect("a committed face")
}

/// A face whose letters are all half an em wide, and reach eight tenths of one above
/// the baseline and two below it.
fn plain() -> Vec<u8> {
    let covers: String = (' '..='~').collect();
    Face::new("Plain", &covers).build()
}

/// A picture of four colours.
fn seal() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(8.0, 4.0, |page| {
        page.raw(b"1 0 0 rg 0 0 2 4 re f 0 0.6 0 rg 2 0 3 4 re f 0 0 1 rg 5 0 2 4 re f\n");
    });
    drawn(&authored("a seal", builder.finish()), 0)
        .to_png()
        .expect("a picture")
}

impl Resources for Shelf {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        *self.asked.entry(reference.to_owned()).or_default() += 1;
        let bytes = match reference {
            "box.css" => SHEET.as_bytes().to_vec(),
            "serif.ttf" => serif(),
            "plain.ttf" => plain(),
            "seal.png" => seal(),
            _ => return Err(Unavailable::Missing),
        };
        Ok((reference.to_owned(), bytes))
    }
}

/// `markup` as the pages it makes by itself, `width` by `height`.
fn by_itself(markup: &str, sheet: &str, (width, height): (f64, f64)) -> Document {
    let page = PageBox::new(width, height).with_margin(0.0);
    let made = DocumentBuilder::from_html_with(markup, sheet, page, &mut Shelf::default());
    let (builder, _) = made.expect("it is laid out");
    authored("the markup by itself", builder.finish())
}

fn laid(how: &HtmlBox, markup: &str, sheet: &str) -> LaidHtml {
    let laid = how.lay_out_with(markup, sheet, &mut Shelf::default());
    laid.expect("it is laid out")
}

/// A page of [`SIZE`] with something on it, and `thing` through `matrix` over it or
/// under it where one is given.
fn sheet(thing: Option<(&Document, StampPlacement, [f64; 6])>) -> Document {
    let mut builder = DocumentBuilder::new();
    let mut size = (0.0, 0.0);
    if let Some((thing, _, _)) = thing {
        let thing = Artwork::page(thing, 0).expect("a page");
        size = thing.size();
        assert!(thing.add_to(&mut builder, b"Thing"));
    }
    let mut page = builder.begin_page(SIZE.0, SIZE.1);
    for placement in [StampPlacement::Under, StampPlacement::Over] {
        if let Some((_, _, matrix)) = thing.filter(|(_, how, _)| *how == placement) {
            let [a, b, c, d, e, f] = matrix;
            page.raw(format!("q {a} {b} {c} {d} {e} {f} cm\n").as_bytes());
            page.image(b"Thing", 0.0, 0.0, size.0, size.1);
            page.raw(b"Q\n");
        }
        if placement == StampPlacement::Under {
            page.fill_rect(0.0, 180.0, 300.0, 24.0, 0.8);
            page.raw(b"0 0 1 RG 6 w 20 20 m 280 380 l S\n");
        }
    }
    builder.push_page(page);
    authored("a page with a thing on it", builder.finish())
}

/// What takes a page of `size` that is made `times` as large to the middle of
/// `rect`, turned by `degrees` against the clock.
fn matrix(rect: [f64; 4], degrees: f64, times: f64, size: (f64, f64)) -> [f64; 6] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let whole = |value: f64| if value.abs() < 1e-12 { 0.0 } else { value };
    let (sin, cos) = (times * whole(sin), times * whole(cos));
    let [left, bottom, right, top] = rect;
    let (x, y) = ((left + right) / 2.0, (bottom + top) / 2.0);
    let (across, up) = (size.0 / 2.0, size.1 / 2.0);
    let e = x - (cos * across - sin * up);
    let f = y - (sin * across + cos * up);
    [cos, sin, -sin, cos, e, f]
}

/// How far two pictures of one size are apart at the most, in a channel.
fn apart(a: &Bitmap, b: &Bitmap) -> u8 {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let pairs = a.data.iter().zip(&b.data);
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

/// `document` with `laid` on the page at `index`.
#[track_caller]
fn placed(what: &str, document: &Document, laid: &LaidHtml, index: u32) -> Document {
    let mut editor = document.editor();
    laid.place(&mut editor, &[index]).expect("it is put there");
    saved(what, document, &editor, WriteMode::Rewrite)
}

/// **What a box shows is what the markup shows by itself, laid out as large as the
/// box**: upright, turned, over the page or under it, made smaller, seen through and
/// in a layer.
#[test]
fn placed_html_renders_as_its_own_layout() {
    let plain = sheet(None);
    let page = drawn(&plain, 0);
    let upright = HtmlBox::new(PLACE);

    // Upright, it is that page pixel for pixel, and nothing outside it: here with
    // nothing under it, which shows where the markup has no ground.
    let mut builder = DocumentBuilder::new();
    builder.add_page(SIZE.0, SIZE.1, |page| {
        page.fill_rect(10.0, 330.0, 200.0, 20.0, 0.5)
    });
    let marked = authored("a page with a mark over the box", builder.finish());
    let around = drawn(&marked, 0);
    let (left, top) = (40u32, 90u32);
    let alone = by_itself(MARKUP, "", (220.0, 220.0));
    assert_eq!(alone.page_count(), 1, "the markup has room in the box");
    let alone = drawn(&alone, 0);
    assert!(ink(&alone) > 20_000, "it is seen");
    let made = placed("a page with a box", &marked, &laid(&upright, MARKUP, ""), 0);
    let found = drawn(&made, 0);
    for y in 0..found.height {
        for x in 0..found.width {
            let inside = (left..left + 220).contains(&x) && (top..top + 220).contains(&y);
            let expected = match inside {
                true => pixel(&alone, x - left, y - top),
                false => pixel(&around, x, y),
            };
            assert_eq!(pixel(&found, x, y), expected, "at {x}, {y}");
        }
    }

    type Setting = fn(&mut HtmlBox);
    let settings: [(&str, Setting); 9] = [
        ("as it is", |_| {}),
        ("under", |how| how.placement = StampPlacement::Under),
        ("turned", |how| how.rotation = 30.0),
        ("turned the other way", |how| how.rotation = -135.0),
        ("a quarter", |how| *how = how.clone().turned(1)),
        ("three quarters", |how| *how = how.clone().turned(-1)),
        ("upside down", |how| *how = how.clone().turned(2)),
        ("a wide one, a quarter", |how| {
            how.rect = [60.0, 40.0, 240.0, 360.0];
            *how = how.clone().turned(1);
        }),
        ("smaller", |how| {
            how.rect = [60.0, 100.0, 190.0, 215.0];
            how.least_scale = 0.25;
            how.rotation = 10.0;
        }),
    ];
    for (what, set) in settings {
        let mut how = upright.clone();
        set(&mut how);
        let laid_out = laid(&how, MARKUP, "");
        let [left, bottom, right, top] = how.rect;
        let times = laid_out.scale();
        assert_eq!(times < 1.0, what == "smaller", "{what}: {times}");
        let size = ((right - left) / times, (top - bottom) / times);
        let alone = by_itself(MARKUP, "", size);
        assert_eq!(alone.page_count(), 1, "{what}");
        let matrix = matrix(how.rect, how.rotation, times, size);
        let twin = drawn(&sheet(Some((&alone, how.placement, matrix))), 0);
        assert!(apart(&twin, &page) > 40, "{what} is not seen");

        let made = placed(what, &plain, &laid_out, 0);
        let opaque = drawn(&made, 0);
        assert!(apart(&opaque, &twin) <= 1, "{what}");

        // Seen through, it is as far on the way from the page without it to the
        // page with it, whatever it draws twice.
        how.opacity = 0.3;
        let faded = drawn(&placed(what, &plain, &laid(&how, MARKUP, ""), 0), 0);
        let both = page.data.iter().zip(&opaque.data);
        for (at, ((without, with), found)) in both.zip(&faded.data).enumerate() {
            let (without, with) = (f64::from(*without), f64::from(*with));
            let expected = without + 0.3 * (with - without);
            let off = (f64::from(*found) - expected).abs();
            assert!(off <= 2.0, "{what}: {found} for {expected} at {at}");
        }

        // In a layer it comes and goes with that.
        how.opacity = 1.0;
        let mut editor = plain.editor();
        let layer = editor.add_layer("A note", true, &LayerUsage::default());
        how.layer = Some(layer);
        let laid_out = laid(&how, MARKUP, "");
        laid_out.place(&mut editor, &[0]).expect("it is put there");
        let made = saved(what, &plain, &editor, WriteMode::Rewrite);
        let group = made.layers().first().expect("the layer").reference;
        let shown = |on: bool| {
            let options = RenderOptions {
                layers: LayerOptions {
                    overrides: vec![(group, on)],
                    ..LayerOptions::default()
                },
                ..RenderOptions::default()
            };
            made.page(0).expect("the page").render(&options)
        };
        same_picture(shown(true), opaque, what);
        same_picture(shown(false), drawn(&plain, 0), what);
    }
}

/// It stands as the page is shown, whatever turn, crop box and unit the page has.
#[test]
fn a_box_stands_as_the_page_is_shown() {
    let how = HtmlBox {
        rotation: 20.0,
        ..HtmlBox::new(PLACE)
    };
    let laid = laid(&how, MARKUP, "");
    let blank = |crop: [f64; 4], turn: u32, unit: f64| {
        let [left, bottom, right, top] = crop.map(|side| side / unit);
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [-50 -50 900 900] /Rotate {turn} \
             /CropBox [{left} {bottom} {right} {top}] /UserUnit {unit} /Contents 4 0 R >>"
        );
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            page.into_bytes(),
            raw_stream("", b""),
        ];
        Document::open(raw_pdf(&objects)).expect("it opens")
    };
    let (width, height) = SIZE;
    let twin = blank([0.0, 0.0, width, height], 0, 1.0);
    let twin = drawn(&placed("a page upright", &twin, &laid, 0), 0);
    assert!(ink(&twin) > 20_000, "it is seen");
    for turn in [0, 90, 180, 270] {
        let (across, up) = match turn {
            0 | 180 => (width, height),
            _ => (height, width),
        };
        for unit in [1.0, 2.0] {
            let what = format!("a page turned by {turn}, a unit of {unit}");
            let page = blank([10.0, 25.0, 10.0 + across, 25.0 + up], turn, unit);
            let found = drawn(&placed(&what, &page, &laid, 0), 0);
            assert!(apart(&found, &twin) <= 1, "{what}");
        }
    }
}

/// Text of `count` lines, each 15 points high.
fn lines(count: usize) -> String {
    let lines: Vec<String> = (1..=count).map(|line| format!("line {line}")).collect();
    format!("<body><p>{}</p></body>", lines.join("<br>"))
}

const LINES: &str = "@font-face { font-family: Own; src: url(serif.ttf) }
body, p { margin: 0 } p { font-family: Own; font-size: 12px; line-height: 20px }";

/// **What does not fit is made smaller, and no smaller than it has to be**: for the
/// box it is laid out in then, whose lines are longer. The markup is read again for
/// each scale that is tried, and what it names is asked for once.
#[test]
fn what_does_not_fit_is_made_smaller() {
    // A box 200 wide and 90 high has six such lines at a scale of 1.
    let mut how = HtmlBox::new([20.0, 20.0, 220.0, 110.0]);
    let least = 0.25;
    for (count, expected) in [
        (1usize, 1.0),
        (6, 1.0),
        (7, 6.0 / 7.0),
        (20, 0.3),
        (24, 0.25),
    ] {
        how.least_scale = 1.0;
        assert_eq!(
            laid(&how, &lines(count), LINES).scale(),
            1.0,
            "{count} lines"
        );
        how.least_scale = least;
        let found = laid(&how, &lines(count), LINES).scale();
        // The largest of the scales there are, a thousandth apart, that is no more.
        let step = (1.0 - least) / 1024.0;
        assert!(found <= expected + 1e-9, "{count} lines: {found}");
        assert!(found > expected - step, "{count} lines: {found}");
    }
    // With no room for all of it at the least one it is as small as it may be.
    assert_eq!(laid(&how, &lines(60), LINES).scale(), least);
    // A word that nothing brings into the box makes it no smaller, and does not
    // keep the rest from being made to fit.
    let above = r#"<p style="position: absolute; top: -40px">above</p>"#;
    for (count, smaller) in [(6, false), (12, true)] {
        let markup = lines(count).replace("<body>", &format!("<body>{above}"));
        let scale = laid(&how, &markup, LINES).scale();
        assert_eq!(scale < 1.0, smaller, "{count} lines: {scale}");
        assert!(!smaller || scale > 0.49, "{count} lines: {scale}");
    }

    // What is as wide as the box is as wide as the larger one.
    let words = "word ".repeat(120);
    let markup = format!("<p>{words}</p>");
    let laid_out = laid(&how, &markup, LINES);
    let scale = laid_out.scale();
    assert!((least..1.0).contains(&scale), "{scale}");
    let (width, height) = laid_out.report().layout().page;
    assert!((width * scale - 200.0).abs() < 1e-9 && (height * scale - 90.0).abs() < 1e-9);
    let set = by_itself(&markup, LINES, (width, height));
    assert_eq!(set.page_count(), 1, "it has room for all of it");

    let mut shelf = Shelf::default();
    how.rect = [60.0, 100.0, 190.0, 215.0];
    let laid = how.lay_out_with(MARKUP, "", &mut shelf);
    assert!(laid.expect("it is laid out").scale() < 1.0);
    let once = ["box.css", "seal.png", "serif.ttf"].map(|name| (name.to_owned(), 1));
    assert_eq!(shelf.asked, BTreeMap::from(once));
}

/// **What is past an edge of the box is told of, and how far, and nothing else is.**
/// What is as high as the box has nothing past it, and with a line more a line. What
/// is made to fit has none, and what is as small as it may be has what is left, as
/// large as it is on the page.
#[test]
fn overflow_is_reported_exactly() {
    let how = HtmlBox::new([20.0, 20.0, 220.0, 110.0]);
    let small = HtmlBox {
        least_scale: 0.5,
        ..how.clone()
    };
    let past = |how: &HtmlBox, markup: &str, css: &str| laid(how, markup, css).overflow();
    let none = [0.0; 4];
    assert_eq!(past(&how, &lines(6), LINES), none);
    assert_eq!(past(&how, &lines(7), LINES), [0.0, 15.0, 0.0, 0.0]);
    assert_eq!(past(&small, &lines(12), LINES), none);
    assert_eq!(past(&small, &lines(14), LINES), [0.0, 15.0, 0.0, 0.0]);

    // The box is 120 CSS pixels high, and 200 points wide.
    let cases = [
        ("height: 120px", "", none),
        ("height: 60px; margin-bottom: 80px", "", none),
        (
            "height: 60px; padding-bottom: 80px",
            "",
            [0.0, 15.0, 0.0, 0.0],
        ),
        (
            "height: 60px; border-bottom: 80px solid",
            "",
            [0.0, 15.0, 0.0, 0.0],
        ),
        ("height: 9px; width: 300px", "", [0.0, 0.0, 25.0, 0.0]),
        (
            "height: 10px; width: 10px; position: absolute; left: -20px; top: -8px",
            "",
            [15.0, 0.0, 0.0, 6.0],
        ),
        (
            "height: 9px; position: relative; top: -4px",
            "",
            [0.0, 0.0, 0.0, 3.0],
        ),
        (
            "height: 9px; transform: translateX(-8px)",
            "",
            [6.0, 0.0, 0.0, 0.0],
        ),
        (
            "height: 120px; outline: 9px solid; box-shadow: 0 0 9px 9px",
            "",
            none,
        ),
        // What is past the edge of what it is in, and is cut there or is not.
        (
            "height: 60px; overflow: hidden",
            "height: 400px; width: 900px",
            none,
        ),
        ("height: 60px", "height: 124px", [0.0, 3.0, 0.0, 0.0]),
        // A picture and a word, which are on lines.
        (
            "height: 60px",
            "margin-left: 280px; white-space: nowrap",
            [0.0, 0.0, 40.0, 0.0],
        ),
    ];
    let sheet = "@font-face { font-family: Plain; src: url(plain.ttf) }
        * { margin: 0 } body { font-family: Plain; font-size: 20px; line-height: 20px }";
    for (outer, inner, expected) in cases {
        let word = if inner.contains("nowrap") { "aaaa" } else { "" };
        let markup = format!(
            r#"<html><body><div style="{outer}"><div style="{inner}">{word}</div></div></body></html>"#
        );
        let found = past(&how, &markup, sheet);
        let off = found.iter().zip(expected).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0, f64::max) < 1e-9, "{markup}: {found:?}");
    }
    // The margin after the last box is in the root element, and shows there where that
    // has a border.
    let markup =
        r#"<html><body><div style="height: 60px; margin-bottom: 80px"></div></body></html>"#;
    let bordered = format!("{sheet} html {{ border-bottom: 4px solid }}");
    assert_eq!(past(&how, markup, &bordered), [0.0, 18.0, 0.0, 0.0]);
}

/// The rectangles of the elements of `laid` that have an `id`, in points from the lower
/// left corner of the box.
fn places(laid: &LaidHtml) -> Vec<(String, Vec<[f64; 4]>)> {
    let mut places = Vec::new();
    laid.elements(|element| {
        if let Some(id) = element.id() {
            places.push((id.to_owned(), element.rects().to_vec()));
        }
    });
    places
}

/// **Each element is told of with where it is**: worked out here in CSS pixels, from
/// the top left corner of the box, by what the style says, and a letter of ten pixels
/// on a line of twenty-four.
#[test]
fn each_element_is_told_of_where_it_is() {
    let sheet = "@font-face { font-family: Plain; src: url(plain.ttf) }
        * { margin: 0; padding: 0 }
        body { font-family: Plain; font-size: 20px; line-height: 24px }
        table { border-spacing: 0 } #before::before { content: 'q'; display: block }
        #before::after { content: ''; position: absolute; left: 1px; top: 1px; width: 9px }";
    let markup = r##"
<div id="top" style="height: 40px; width: 100px; margin-left: 20px; border: 4px solid"></div>
<p id="words" style="width: 152px">aaaa bbbb <b id="bold">cccc <i id="lean">dddd</i></b> eeee</p>
<p id="line">a <a id="link" href="#top"><img id="seal" src="seal.png"
style="width: 40px; height: 20px"> b</a></p>
<table id="table"><tr id="row"><td id="cell" style="width: 60px; height: 30px">x</td>
<td id="next">y</td></tr></table>
<div id="none" style="display: none">n</div><div id="empty"></div><span id="nothing"></span>
<div id="cut" style="height: 12px; overflow: hidden"><div id="long" style="height: 90px"></div>
<div id="gone" style="height: 5px"></div></div>
<div id="before">r</div>
<div id="moved" style="position: absolute; left: 200px; top: 200px; width: 60px; height: 20px;
transform: translate(-20px, -40px) scale(2)"></div>
<div style="position: absolute; left: 100px; top: 0; width: 220px; column-count: 2;
column-gap: 20px; column-rule: 2px solid"><p id="flowing">aaaa aaaa aaaa aaaa</p></div>"##;
    let how = HtmlBox::new([30.0, 40.0, 270.0, 220.0]);
    // From the left to the right, and from the top down.
    let expected: [(&str, &[[f64; 4]]); 14] = [
        ("top", &[[20.0, 128.0, 0.0, 48.0]]),
        ("words", &[[0.0, 152.0, 48.0, 96.0]]),
        (
            "bold",
            &[[100.0, 140.0, 49.0, 71.0], [0.0, 40.0, 73.0, 95.0]],
        ),
        ("lean", &[[0.0, 40.0, 73.0, 95.0]]),
        // The picture stands on the line, and makes it two pixels higher.
        ("line", &[[0.0, 320.0, 96.0, 122.0]]),
        ("link", &[[20.0, 80.0, 96.0, 121.0]]),
        ("seal", &[[20.0, 60.0, 96.0, 116.0]]),
        ("table", &[[0.0, 70.0, 122.0, 152.0]]),
        ("row", &[[0.0, 70.0, 122.0, 152.0]]),
        ("cell", &[[0.0, 60.0, 122.0, 152.0]]),
        ("next", &[[60.0, 70.0, 122.0, 152.0]]),
        ("cut", &[[0.0, 320.0, 152.0, 164.0]]),
        ("long", &[[0.0, 320.0, 152.0, 164.0]]),
        ("before", &[[0.0, 320.0, 164.0, 212.0]]),
    ];
    let more: [(&str, &[[f64; 4]]); 2] = [
        ("moved", &[[150.0, 270.0, 150.0, 190.0]]),
        (
            "flowing",
            &[[100.0, 200.0, 0.0, 24.0], [220.0, 320.0, 0.0, 24.0]],
        ),
    ];
    let expected: Vec<_> = expected.into_iter().chain(more).collect();
    let laid_out = laid(&how, markup, sheet);
    assert_eq!(laid_out.overflow(), [0.0; 4]);
    let found = places(&laid_out);
    let names = |of: &[(String, Vec<[f64; 4]>)]| -> Vec<String> {
        of.iter().map(|(name, _)| name.clone()).collect()
    };
    let wanted: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
    assert_eq!(names(&found), wanted);
    for ((name, found), (_, expected)) in found.iter().zip(&expected) {
        assert_eq!(found.len(), expected.len(), "{name}: {found:?}");
        for (found, [left, right, top, bottom]) in found.iter().zip(*expected) {
            let expected = [
                left * 0.75,
                180.0 - bottom * 0.75,
                right * 0.75,
                180.0 - top * 0.75,
            ];
            let off = found.iter().zip(expected).map(|(a, b)| (a - b).abs());
            assert!(
                off.fold(0.0, f64::max) < 1e-6,
                "{name}: {found:?} for {expected:?}"
            );
        }
    }
    // Each by itself is what is told of it.
    let mut own = laid_out.placed().into_iter();
    laid_out.elements(|element| {
        let own = own.next().expect("as many of them");
        assert_eq!(
            (own.name.as_str(), own.id.as_deref()),
            (element.name(), element.id())
        );
        assert_eq!(own.rects, element.rects());
        let mut attributes = own.attributes.iter();
        let stated =
            |(name, value): &(String, String)| element.attribute(name) == Some(value.as_str());
        assert!(attributes.all(stated), "{:?}", own.attributes);
        for name in ["href", "src", "style", "id"] {
            let is_stated = own.attributes.iter().any(|(own, _)| own == name);
            assert_eq!(is_stated, element.attribute(name).is_some(), "{name}");
        }
    });
    assert_eq!(own.next(), None);

    // The elements round them have names and attributes, and no id.
    let mut others = Vec::new();
    laid_out.elements(|element| {
        if let Some(href) = element.attribute("href") {
            assert_eq!((element.name(), href), ("a", "#top"));
        }
        if element.id().is_none() {
            others.push(element.name().to_owned());
        }
    });
    assert_eq!(others, ["html", "body", "tbody", "div"]);
}

/// **It is where it is drawn**, whatever makes the box smaller and turns it: each
/// element's colour is on the page in the rectangle that is told of it, and nowhere
/// else.
#[test]
fn each_element_is_drawn_where_it_is_told_of() {
    let markup = r#"
<div style="background: #102030; width: 80px; height: 40px; margin: 8px 16px"></div>
<table><tr><td style="background: #203040; width: 64px; height: 24px"></td>
<td style="background: #304050; width: 32px"></td></tr></table>
<div style="background: #405060; position: absolute; left: 160px; top: 64px; width: 48px;
height: 16px; transform: rotate(90deg)"></div>
<div style="background: #506070; margin-top: 16px; width: 144px; height: 200px;
overflow: hidden"><div style="background: #607080; margin: 8px; width: 200px;
height: 24px"></div></div>
<div style="position: absolute; top: 0; left: 0; width: 1px; height: 480px"></div>"#;
    let sheet = "* { margin: 0; padding: 0 } table { border-spacing: 0 }";
    let document = report("a page to put a box on", 1, false);
    // A box 240 points wide and 180 high, as it is on the page upright and on its side:
    // what is 480 pixels high fits it at half its size.
    let (wide, high) = ([30.0, 40.0, 270.0, 220.0], [60.0, 10.0, 240.0, 250.0]);
    for (least, quarters) in [(1.0, 0), (0.5, 0), (0.5, 1), (0.5, 2), (1.0, 3)] {
        let on_page = if quarters % 2 == 0 { wide } else { high };
        let mut how = HtmlBox::new(on_page).turned(quarters);
        assert_eq!(how.rect, wide);
        how.least_scale = least;
        let laid = laid(&how, markup, sheet);
        assert_eq!(laid.scale(), least);
        let page = drawn(&placed("a page of colours", &document, &laid, 0), 0);
        let up = f64::from(page.height);
        let mut told = 0;
        laid.elements(|element| {
            let style = element.attribute("style").unwrap_or_default();
            let Some(colour) = style.strip_prefix("background: #") else {
                return;
            };
            let part = |at: usize| u8::from_str_radix(&colour[at..at + 2], 16).expect("a colour");
            let colour = (part(0), part(2), part(4));
            let [[left, bottom, right, top]] = *element.rects() else {
                panic!("one rectangle for {style}: {:?}", element.rects());
            };
            let corners = [(left, bottom), (right, top)].map(|corner| laid.on_page(corner));
            let [(a, b), (c, d)] = corners.map(|(x, y)| (x.round(), y.round()));
            // What is past the edge of the box is cut there.
            let [left, bottom, right, top] = on_page;
            let expected = [
                a.min(c).max(left),
                up - b.max(d).min(top),
                a.max(c).min(right),
                up - b.min(d).max(bottom),
            ];
            let mut found = [u32::MAX, u32::MAX, 0, 0];
            for (x, y) in (0..page.height).flat_map(|y| (0..page.width).map(move |x| (x, y))) {
                if pixel(&page, x, y) == colour {
                    let [left, top, right, bottom] = found;
                    found = [left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1)];
                }
            }
            assert_eq!(
                found.map(f64::from),
                expected,
                "{style}, turned by {quarters}"
            );
            told += 1;
        });
        assert_eq!(told, 6);
    }
}

/// What is longer than the box is cut at its edge, and what it says of itself is
/// what a page of its size says.
#[test]
fn what_is_past_the_edge_is_cut_there() {
    let how = HtmlBox::new([20.0, 20.0, 220.0, 110.0]);
    let markup = r#"<p style="background: #c00">over</p><img src="none.png">"#;
    let sheet = "body, p { margin: 0 } p { height: 400px; width: 900px }";
    let laid = laid(&how, markup, sheet);
    let plain = report("a page to put it on", 1, false);
    let found = drawn(&placed("a box that is too small", &plain, &laid, 0), 0);
    for (x, y, inside) in [
        (20, 290, true),
        (219, 379, true),
        (19, 340, false),
        (220, 340, false),
        (120, 289, false),
        (120, 380, false),
    ] {
        let red = pixel(&found, x, y) == (0xcc, 0, 0);
        assert_eq!(red, inside, "at {x}, {y}");
    }
    let report = laid.report();
    assert_eq!((report.pages(), report.margin()), (1, 0.0));
    let missing =
        |warning: &ArchiveWarning| matches!(warning, ArchiveWarning::ImageNotDrawn { .. });
    assert!(
        report.warnings().iter().any(missing),
        "{:?}",
        report.warnings()
    );
}

/// A link in a box is live where it is seen, on each page the box is put on: over
/// the corners it has there, and to where it went.
#[test]
fn a_link_in_a_box_is_live() {
    let markup = r##"<p>See <a href="https://example.org/terms">the terms</a> and
<a href="#end">the end</a>, or <a href="https://example.org/away">away</a>.</p>
<p id="end">The end.</p>"##;
    let css = format!("{LINES} a:last-child {{ position: absolute; left: 900px }}");
    let document = report("a page to link from", 3, false);
    for (turn, least) in [(0.0, 1.0), (90.0, 1.0), (30.0, 1.0)] {
        let how = HtmlBox {
            rotation: turn,
            least_scale: least,
            ..HtmlBox::new(PLACE)
        };
        let laid = laid(&how, markup, &css);
        let mut editor = document.editor();
        laid.place(&mut editor, &[2, 1]).expect("it is put there");
        let made = saved("pages with links", &document, &editor, WriteMode::Rewrite);
        let alone = by_itself(markup, &css, (220.0, 220.0));
        let own = alone.page(0).expect("the page").links();
        let matrix = matrix(PLACE, turn, 1.0, (220.0, 220.0));
        assert_eq!(made.page(0).expect("a page").links().len(), 0);
        for index in [1, 2] {
            let links = made.page(index).expect("a page").links();
            // The last of its own is past the edge of the box.
            assert_eq!((links.len(), own.len()), (2, 3), "{turn}");
            for (link, own) in links.iter().zip(&own) {
                match (link.target.as_ref(), own.target.as_ref()) {
                    (Some(Action::Uri(there)), Some(Action::Uri(address))) => {
                        assert_eq!(there, address);
                    }
                    (Some(Action::GoTo(there)), Some(Action::GoTo(_))) => {
                        let page = match there {
                            Destination::Explicit { page_index, .. } => *page_index,
                            other => panic!("{other:?}"),
                        };
                        assert_eq!(page, Some(index));
                    }
                    other => panic!("{other:?}"),
                }
                let [a, b, c, d, e, f] = matrix;
                let (r, s) = (own.rect, link.rect);
                let corners = [(r.x0, r.y0), (r.x1, r.y0), (r.x1, r.y1), (r.x0, r.y1)];
                let corners = corners.map(|(x, y)| (a * x + c * y + e, b * x + d * y + f));
                let sides = corners.iter().fold([1e9, 1e9, -1e9, -1e9f64], |s, (x, y)| {
                    [s[0].min(*x), s[1].min(*y), s[2].max(*x), s[3].max(*y)]
                });
                for (found, expected) in [s.x0, s.y0, s.x1, s.y1].iter().zip(sides) {
                    assert!(
                        (found - expected).abs() < 2e-6,
                        "{turn}: {s:?} for {sides:?}"
                    );
                }
            }
        }
        // One that is not square with the page says which part of its rectangle it
        // is over.
        let text = String::from_utf8_lossy(made.cos().bytes()).into_owned();
        assert_eq!(text.contains("/QuadPoints"), turn == 30.0, "{turn}");
    }
}

/// It is written once on however many pages it is put, and pages that are shown alike
/// share the form that puts it in its place.
#[test]
fn a_box_is_written_once() {
    let document = report("pages to put a box on", 4, false);
    let mut editor = document.editor();
    assert!(editor.rotate_page(3, 90));
    let document = saved(
        "one of them on its side",
        &document,
        &editor,
        WriteMode::Rewrite,
    );
    let laid = laid(&HtmlBox::new(PLACE), MARKUP, "");
    // A form, a face and a picture are each one object.
    let kinds = |document: &Document| {
        let cos = document.cos();
        let of = |number| {
            let object = cos.get(ObjRef::new(number, 0)).ok()?;
            let dict = object.as_dict()?;
            let kind = cos.resolve_key(dict, tinker_pdf_cos::Name::SUBTYPE);
            let kind = cos.name_bytes(kind.as_name()?)?;
            [&b"Form"[..], b"Type0", b"Image"]
                .into_iter()
                .position(|name| *name == *kind)
        };
        let mut counts = [0; 3];
        for kind in (1..=cos.max_object_number()).filter_map(of) {
            counts[kind] += 1;
        }
        counts
    };
    for (on, places) in [
        (&[][..], 0),
        (&[0], 1),
        (&[0, 1, 2], 1),
        (&[3, 3], 1),
        (&[0, 3, 1], 2),
    ] {
        let mut editor = document.editor();
        laid.place(&mut editor, on).expect("it is put there");
        let made = saved("pages with a box", &document, &editor, WriteMode::Rewrite);
        for index in 0..4 {
            let times = on.iter().filter(|on| **on == index).count();
            let content = content(&made, index);
            assert_eq!(
                content.matches(" Do").count(),
                times,
                "page {index} of {on:?}"
            );
            assert_eq!(made.page(index).expect("a page").links().len(), times);
        }
        let once = usize::from(places > 0);
        assert_eq!(kinds(&made), [places + once, once, once], "{on:?}");
    }
}

/// What nothing can be laid out or drawn with is refused by its name, and nothing is
/// changed.
#[test]
fn a_box_that_cannot_be_used_is_refused() {
    type Setting = (&'static str, fn(&mut HtmlBox));
    let settings: [Setting; 13] = [
        ("rect", |how| how.rect = [10.0, 10.0, 10.5, 90.0]),
        ("rect", |how| how.rect = [90.0, 10.0, 10.0, 90.0]),
        ("rect", |how| how.rect = [0.0, 0.0, 90.0, 14_401.0]),
        ("rect", |how| how.rect[2] = f64::INFINITY),
        ("rect", |how| how.rect[1] = f64::NAN),
        ("font size", |how| how.font_size = 0.0),
        ("font size", |how| how.font_size = f64::NAN),
        ("least scale", |how| how.least_scale = 0.0),
        ("least scale", |how| how.least_scale = 1.5),
        ("least scale", |how| how.least_scale = f64::NAN),
        ("rotation", |how| how.rotation = f64::INFINITY),
        ("opacity", |how| how.opacity = 1.1),
        ("opacity", |how| how.opacity = f64::NAN),
    ];
    for (which, set) in settings {
        let mut how = HtmlBox::new(PLACE);
        set(&mut how);
        match how.lay_out("<p>text</p>", "") {
            Err(HtmlBoxError::Setting(found)) => assert_eq!(found, which, "{how:?}"),
            other => panic!("{other:?} for {how:?}"),
        }
    }
    let deep = "a { } ".repeat(200_000);
    let refused = HtmlBox::new(PLACE).lay_out("<p>text</p>", &deep);
    let caps = [HtmlError::StyleRefused, HtmlError::LayoutRefused];
    assert!(
        matches!(&refused, Err(HtmlBoxError::Html(why)) if caps.contains(why)),
        "{refused:?}"
    );

    let document = report("a page left as it is", 1, false);
    let mut editor = document.editor();
    let laid_out = laid(&HtmlBox::new(PLACE), "<p>text</p>", "");
    let refused = laid_out.place(&mut editor, &[0, 1]);
    assert!(matches!(refused, Err(HtmlBoxError::Page)), "{refused:?}");
    let in_layer = |editor: &mut DocumentEditor, layer: ObjRef| {
        let how = HtmlBox {
            layer: Some(layer),
            ..HtmlBox::new(PLACE)
        };
        match laid(&how, "<p>text</p>", "").place(editor, &[0]) {
            Err(HtmlBoxError::Setting(which)) => assert_eq!(which, "layer"),
            other => panic!("{other:?}"),
        }
    };
    for layer in [ObjRef::new(1, 0), ObjRef::new(9_999, 0)] {
        in_layer(&mut editor, layer);
    }
    laid_out.place(&mut editor, &[]).expect("nothing to do");
    assert!(!editor.is_dirty());

    // A group that the document does not list is no layer of it (8.11.4.2), whether it
    // has others or none.
    let [kind, group, name] = [&b"Type"[..], b"OCG", b"Name"].map(|name| editor.intern(name));
    let called = PdfString::literal(b"Unlisted".to_vec());
    let group: Dict = [(kind, Object::Name(group)), (name, Object::String(called))]
        .into_iter()
        .collect();
    let unlisted = editor.allocate();
    editor.put(unlisted, Object::Dict(group));
    in_layer(&mut editor, unlisted);
    editor.add_layer("A note", true, &LayerUsage::default());
    in_layer(&mut editor, unlisted);
}

/// **A box is read as its markup on pages is**: the marker of a list item and the shadow
/// of a text are drawn, and are no part of what is read. No mark in the box's form names
/// an element of a structure, which the document has none of.
#[test]
fn a_box_is_read_as_its_markup_on_pages_is() {
    let markup = "<ol><li>one</li><li>two</li></ol><p>shaded</p>";
    let shaded = "p { text-shadow: 2px 2px #888888 }";
    let alone = by_itself(markup, shaded, (220.0, 220.0));
    let made = laid(&HtmlBox::new(PLACE), markup, shaded);
    let made = placed("a list in a box", &sheet(None), &made, 0);
    for (how, document) in [("on a page", &alone), ("in a box", &made)] {
        let read = document.page(0).expect("a page").text().plain_text();
        assert_eq!(read, "one\ntwo\nshaded\n", "{how}");
    }
    let cos = made.cos();
    let streams = (1..=cos.max_object_number())
        .filter_map(|number| cos.stream_decoded(ObjRef::new(number, 0)).ok());
    let mut marks = 0;
    for stream in streams {
        let stream = String::from_utf8_lossy(&stream);
        assert!(!stream.contains("/MCID"), "{stream}");
        marks += stream.matches("/Artifact BMC").count();
    }
    assert_eq!(marks, 3, "two markers and a shadow");
}

/// A page of a document that claims to keep to a part of ISO 19005, and does.
fn archival(part: ArchivalPart) -> Document {
    let mut builder = DocumentBuilder::archival(ArchivalProfile {
        part,
        level: (part != ArchivalPart::Four).then_some(ArchivalLevel::B),
        destination_profile: pdfa_support::srgb_like(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "Custom".to_owned(),
        language: None,
    });
    builder.add_page(SIZE.0, SIZE.1, |page| {
        page.fill_rect(9.0, 9.0, 9.0, 9.0, 0.5)
    });
    let made = builder.finish_archival().expect("nothing is refused");
    authored("an archival page", made)
}

/// **What the document claims of itself stays true**: what its part of ISO 19005, or
/// ISO 14289-1, does not allow on its pages is refused, and with anything else in a
/// box it breaks no rule that it kept.
#[test]
fn a_box_keeps_what_the_document_claims() {
    let put = |document: &Document, how: &HtmlBox, markup: &str, layered: bool| {
        let mut editor = document.editor();
        let mut how = how.clone();
        if layered {
            how.layer = Some(editor.add_layer("A note", true, &LayerUsage::default()));
        }
        let dirty = editor.is_dirty();
        let done = laid(&how, markup, "").place(&mut editor, &[0]);
        if let Err(refusal) = done {
            assert_eq!(editor.is_dirty(), dirty);
            return Err(match refusal {
                HtmlBoxError::Refused(refusals) => refusals,
                other => panic!("{other}"),
            });
        }
        let made = saved("an archival page", document, &editor, WriteMode::Rewrite);
        let verdict = made.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
        Ok(())
    };
    let upright = HtmlBox::new(PLACE);
    let through = HtmlBox {
        opacity: 0.5,
        ..upright.clone()
    };
    let transparent = |feature| vec![ArchivalRefusal::Transparency { feature }];
    use ArchivalPart::{Four, One, Three, Two};
    for (part, how, layered, expected) in [
        (One, &upright, false, Ok(())),
        (One, &through, false, Err(transparent("ca"))),
        (
            One,
            &upright,
            true,
            Err(vec![ArchivalRefusal::OptionalContent]),
        ),
        (Two, &upright, false, Ok(())),
        (Two, &through, true, Ok(())),
        (Three, &through, false, Ok(())),
        (Four, &through, true, Ok(())),
    ] {
        let found = put(&archival(part), how, MARKUP, layered);
        assert_eq!(found, expected, "{part:?}, {:?}, {layered}", how.opacity);
    }
    // A shadow that fades is seen through, and is in the box itself.
    let faded = r#"<div style="height: 9px; box-shadow: 2px 2px 0 rgba(0, 0, 0, 0.5)"></div>"#;
    let found = put(&archival(One), &upright, faded, false);
    let both = ["ca", "CA"].map(|feature| ArchivalRefusal::Transparency { feature });
    assert_eq!(found, Err(both.to_vec()));
    // Text whose face nothing says is in one of the standard 14, which a document
    // names and does not hold.
    let found = put(&archival(Two), &upright, "<p>text</p>", false);
    let unembedded = |why: &[_]| matches!(why, [ArchivalRefusal::UnembeddedFont { .. }]);
    assert!(matches!(&found, Err(why) if unembedded(why)), "{found:?}");

    // Every link of a document that claims to be PDF/UA-1 is in its structure, and
    // what is no part of what it says is in none.
    let document = accessible();
    let kinds = |document: &Document| {
        let findings = document.validate_pdfua().findings.into_iter();
        findings.map(|finding| finding.kind).collect::<Vec<_>>()
    };
    assert!(kinds(&document).is_empty(), "{:?}", kinds(&document));
    let mut editor = document.editor();
    let refused = laid(&upright, MARKUP, "").place(&mut editor, &[0]);
    let clause = match refused {
        Err(HtmlBoxError::Claim { standard, clause }) => format!("{standard} {clause}"),
        other => panic!("{other:?}"),
    };
    assert_eq!(clause, "ISO 14289-1 7.18.5");
    assert!(!editor.is_dirty());
    let unlinked = MARKUP.replace("<a ", "<i ").replace("</a>", "</i>");
    let made = placed(
        "an accessible page",
        &document,
        &laid(&upright, &unlinked, ""),
        0,
    );
    assert!(kinds(&made).is_empty(), "{:?}", kinds(&made));
    assert!(content(&made, 0).contains("/Artifact"));
}

/// **A colour that is seen through is put on every page**: on one that nothing may be
/// seen through on, it is the opaque colour that white paper shows there (ISO 19005-1
/// 6.4), and the document is still what it claims to be.
#[test]
fn a_translucent_colour_is_as_paper_has_it_where_nothing_is_seen_through() {
    let markup = r#"<div style="height: 80px; background-color: rgba(255, 0, 0, 0.5);
border: 8px solid rgba(0, 0, 255, 0.25); color: transparent"></div>"#;
    let made = laid(&HtmlBox::new(PLACE), markup, "body { margin: 0 }");
    let mut seen = Vec::new();
    for part in [ArchivalPart::One, ArchivalPart::Two] {
        let document = placed("a tint on an archival page", &archival(part), &made, 0);
        let verdict = document.validate_pdfa();
        assert!(verdict.findings.is_empty(), "{:?}", verdict.findings);
        let cos = document.cos();
        let objects = (1..=cos.max_object_number()).filter_map(|number| {
            let object = cos.get(ObjRef::new(number, 0)).ok()?;
            Some(object.as_dict()?.contains_key(cos.intern(b"ca")))
        });
        let is_blended = objects.into_iter().any(|states_an_alpha| states_an_alpha);
        assert_eq!(is_blended, part != ArchivalPart::One, "{part:?}");
        let picture = drawn(&document, 0);
        // The box's corner is 40 across and 310 up a page that is 400 high.
        seen.push([(80, 120), (120, 92)].map(|(x, y)| pixel(&picture, x, y)));
    }
    let [[ground, side], [blended_ground, blended_side]] = seen[..] else {
        unreachable!()
    };
    let near = |a: (u8, u8, u8), b: (u8, u8, u8)| {
        let parts = [(a.0, b.0), (a.1, b.1), (a.2, b.2)];
        parts.iter().all(|(a, b)| a.abs_diff(*b) <= 1)
    };
    assert!(
        near(ground, (255, 127, 127)) && near(ground, blended_ground),
        "{seen:?}"
    );
    // A border is over the ground of its own box, which it is seen through to: over
    // paper alone where it is mixed with that.
    assert!(
        near(side, (191, 191, 255)) && !near(side, blended_side),
        "{seen:?}"
    );
}

/// A page that keeps to PDF/UA-1, and claims to.
fn accessible() -> Document {
    let packet = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF
 xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about=""
 xmlns:pdfuaid="http://www.aiim.org/pdfua/ns/id/" xmlns:dc="http://purl.org/dc/elements/1.1/"
 pdfuaid:part="1"><dc:title><rdf:Alt><rdf:li xml:lang="x-default">A page</rdf:li>
</rdf:Alt></dc:title></rdf:Description></rdf:RDF></x:xmpmeta>"#;
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 5 0 R /StructTreeRoot 6 0 R \
          /MarkInfo << /Marked true >> /Lang (en) \
          /ViewerPreferences << /DisplayDocTitle true >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] /Contents 4 0 R >>".to_vec(),
        raw_stream("", b"/Artifact BMC 20 20 40 40 re f EMC"),
        raw_stream("/Type /Metadata /Subtype /XML", packet.as_bytes()),
        b"<< /Type /StructTreeRoot /K 7 0 R >>".to_vec(),
        b"<< /Type /StructElem /S /Document /P 6 0 R >>".to_vec(),
    ];
    Document::open(raw_pdf(&objects)).expect("it opens")
}

/// What changes a tree.
type Edit = fn(&mut HtmlTree) -> Result<(), HtmlTreeError>;

/// The one element of a tree that a selector selects.
#[track_caller]
fn one(tree: &HtmlTree, selector: &str) -> HtmlNode {
    let found = tree.find(selector).expect("a selector");
    let [one] = found[..] else {
        panic!("{selector}: {found:?}");
    };
    one
}

/// Styles that ask where an element is, what is beside it and what it has.
const PLACES: &str = "@font-face { font-family: Own; src: url(serif.ttf) }
body { margin: 6px; font-family: Own; font-size: 16px; line-height: 20px }
p { margin: 0 0 6px }
p:first-child { color: #a02020 } p + p { margin-left: 8px } p:empty { height: 10px;
background: #2060c0 } .set { text-align: right } #one { font-size: 20px }
[title] { border: 1px solid #208040 } td { border: 1px solid; padding: 2px }";

/// A document of `body`, as XML and as only HTML's own parser reads it.
fn spelled(body: &str) -> [String; 2] {
    [
        format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Letter</title>
<style>{PLACES}</style></head><body>{body}</body></html>"#
        ),
        format!("<!DOCTYPE html><title>Letter</title><style>{PLACES}</style><body>{body}"),
    ]
}

/// The bytes of a page with a box of `laid` on it, and what is said of that.
fn in_a_box(laid: Result<LaidHtml, HtmlBoxError>) -> (Vec<u8>, String) {
    let laid = laid.expect("it is laid out");
    let page = report("a page to put a box on", 1, false);
    let page = placed("an edited box", &page, &laid, 0);
    (page.cos().bytes().to_vec(), format!("{laid:?}"))
}

/// The bytes of the pages that `made` is, and what is said of them.
fn on_pages(made: Result<(DocumentBuilder, HtmlReport), HtmlError>) -> (Vec<u8>, String) {
    let (builder, report) = made.expect("it is laid out");
    let pages = authored("edited pages", builder.finish());
    (pages.cos().bytes().to_vec(), format!("{report:?}"))
}

/// A tree in a box and on pages, and the markup that it should be the same as.
#[track_caller]
fn the_same(tree: &HtmlTree, markup: &str) {
    let how = HtmlBox::new(PLACE);
    let page = PageBox::new(300.0, 200.0);
    let shelf = &mut Shelf::default();
    assert_eq!(
        in_a_box(how.lay_out_tree_with(tree, "p { color: #203040 }", shelf)),
        in_a_box(how.lay_out_with(markup, "p { color: #203040 }", shelf)),
        "{markup}"
    );
    assert_eq!(
        on_pages(DocumentBuilder::from_html_tree_with(tree, "", page, shelf)),
        on_pages(DocumentBuilder::from_html_with(markup, "", page, shelf)),
        "{markup}"
    );
}

/// **What is laid out of an edited tree is what the markup with the edit written in it
/// is**, to the byte, in a box and on pages, and whichever reader read it: text and
/// attributes changed, taken away and put in, and elements made, put in every place,
/// moved, copied and taken out.
#[test]
fn dom_edits_lay_out_as_the_edited_html() {
    let edits: [(&str, Edit, &str); 19] = [
        (
            "<p>before</p>",
            |tree| {
                let text = tree.children(one(tree, "p")).next();
                tree.set_text(text.expect("its text"), "after & <b>")
            },
            "<p>after &amp; &lt;b&gt;</p>",
        ),
        (
            "<p>a <b>b</b> c</p><p>d</p>",
            |tree| tree.set_text(one(tree, "p:first-child"), "one"),
            "<p>one</p><p>d</p>",
        ),
        (
            "<p>one</p><p>two</p>",
            |tree| tree.set_text(one(tree, "p:last-child"), ""),
            "<p>one</p><p></p>",
        ),
        // What is on both sides of what is taken out is one text, and is kerned so.
        (
            "<p>A<i>-</i>VAT To<i>-</i>Ye</p>",
            |tree| {
                for dash in tree.find("i")? {
                    tree.remove(dash)?;
                }
                Ok(())
            },
            "<p>AVAT ToYe</p>",
        ),
        (
            "<p>AV</p>",
            |tree| {
                let text = tree.create_text("AVe");
                tree.append(one(tree, "p"), text)
            },
            "<p>AVAVe</p>",
        ),
        // A style that asks which of its kind an element is, and what is before it.
        (
            "<p>two</p><p>three</p>",
            |tree| {
                let made = tree.create_element("p")?;
                tree.set_text(made, "one")?;
                tree.insert_before(made, one(tree, "p:first-child"))
            },
            "<p>one</p><p>two</p><p>three</p>",
        ),
        (
            "<p>one</p><p>three</p>",
            |tree| {
                let made = tree.create_element("p")?;
                tree.insert_after(made, one(tree, "p:first-child"))?;
                let text = tree.create_text("two");
                tree.append(made, text)
            },
            "<p>one</p><p>two</p><p>three</p>",
        ),
        (
            "<p>one</p><p>two</p><p>three</p>",
            |tree| tree.remove(one(tree, "p:nth-child(2)")),
            "<p>one</p><p>three</p>",
        ),
        (
            "<p>one</p><h2>two</h2><p>three</p>",
            |tree| {
                let gone = one(tree, "h2");
                tree.remove(gone)?;
                tree.insert_before(gone, one(tree, "p:first-child"))
            },
            "<h2>two</h2><p>one</p><p>three</p>",
        ),
        // The numbers of a list are where its items are.
        (
            "<ol><li>a</li><li>b</li><li>c</li></ol>",
            |tree| tree.insert_after(one(tree, "li:first-child"), one(tree, "li:last-child")),
            "<ol><li>b</li><li>c</li><li>a</li></ol>",
        ),
        (
            "<ol><li>a</li><li>b</li></ol>",
            |tree| {
                tree.set_attribute(one(tree, "ol"), "start", "7")?;
                tree.set_attribute(one(tree, "li:last-child"), "value", "20")
            },
            r#"<ol start="7"><li>a</li><li value="20">b</li></ol>"#,
        ),
        // A row for each line of an invoice.
        (
            r#"<table><tr class="line"><td>what</td><td><b>0</b>.00</td></tr></table>"#,
            |tree| {
                let line = one(tree, ".line");
                for (what, whole) in [("Paper", "4"), ("Ink", "18")] {
                    let row = tree.clone_node(line)?;
                    tree.remove_attribute(row, "class")?;
                    tree.set_text(tree.find_in(row, "tr > td")?[0], what)?;
                    tree.set_text(tree.find_in(row, "tr b")?[0], whole)?;
                    tree.insert_before(row, line)?;
                }
                tree.remove(line)
            },
            "<table><tr><td>Paper</td><td><b>4</b>.00</td></tr><tr><td>Ink</td>\
             <td><b>18</b>.00</td></tr></table>",
        ),
        (
            "<table><tr><td>a</td></tr><tr><td>b</td><td>c</td></tr></table>",
            |tree| tree.set_attribute(one(tree, "tr:first-child td"), "colspan", "2"),
            r#"<table><tr><td colspan="2">a</td></tr><tr><td>b</td><td>c</td></tr></table>"#,
        ),
        (
            "<p>one</p><p>two</p>",
            |tree| {
                let [first, second] = tree.find("p")?[..] else {
                    panic!("two of them");
                };
                tree.set_attribute(first, "class", "set")?;
                tree.set_attribute(first, "title", "a \"note\" & more")?;
                tree.set_attribute(second, "id", "two")?;
                tree.set_attribute(second, "id", "one")?;
                tree.set_attribute(second, "style", "margin-left: 40px")
            },
            r#"<p class="set" title="a &quot;note&quot; &amp; more">one</p>
<p id="one" style="margin-left: 40px">two</p>"#,
        ),
        (
            r#"<p class="set" id="one" style="color: blue" title="t">one</p>"#,
            |tree| {
                let of_it = one(tree, "p");
                for name in ["class", "id", "style", "title", "lang"] {
                    tree.remove_attribute(of_it, name)?;
                }
                Ok(())
            },
            "<p>one</p>",
        ),
        (
            r#"<p><img src="none.png" width="10" height="10"/> <a>go</a></p><p id="there">x</p>"#,
            |tree| {
                let picture = one(tree, "img");
                tree.set_attribute(picture, "src", "seal.png")?;
                tree.set_attribute(picture, "width", "40")?;
                tree.set_attribute(one(tree, "a"), "href", "#there")
            },
            r##"<p><img src="seal.png" width="40" height="10"/> <a href="#there">go</a></p>
<p id="there">x</p>"##,
        ),
        // Text that says which way its paragraph goes.
        (
            r#"<p dir="auto">abc</p>"#,
            |tree| tree.set_text(one(tree, "p"), "\u{5d0}\u{5d1} 12"),
            "<p dir=\"auto\">\u{5d0}\u{5d1} 12</p>",
        ),
        // A formula, whose signs are spaced by what is beside them.
        (
            "<p><math><mi>x</mi></math></p>",
            |tree| {
                let x = one(tree, "mi");
                let [fraction, one_, under, minus] = ["mfrac", "mn", "mrow", "mo"]
                    .map(|name| tree.create_element(name).expect("a name"));
                tree.set_text(one_, "1")?;
                tree.set_text(minus, "-")?;
                tree.insert_after(fraction, x)?;
                tree.append(fraction, one_)?;
                tree.append(fraction, under)?;
                tree.append(under, minus)?;
                tree.append(under, x)
            },
            "<p><math><mfrac><mn>1</mn><mrow><mo>-</mo><mi>x</mi></mrow></mfrac></math></p>",
        ),
        // What is made with more in it before it is anywhere.
        (
            "<p>one</p>",
            |tree| {
                let list = tree.create_element("ul")?;
                for word in ["a", "b"] {
                    let item = tree.create_element("li")?;
                    tree.set_text(item, word)?;
                    tree.append(list, item)?;
                }
                tree.append(one(tree, "body"), list)
            },
            "<p>one</p><ul><li>a</li><li>b</li></ul>",
        ),
    ];
    for (before, edit, after) in edits {
        for (before, after) in spelled(before).iter().zip(spelled(after)) {
            // The two texts between two elements of the markup are none of the edit's.
            let after = after.replace("</p>\n<p", "</p><p");
            let mut tree = HtmlTree::read(before);
            the_same(&tree, before);
            edit(&mut tree).expect("it can be done");
            the_same(&tree, &after);
            let laid = |markup: &str| {
                let how = HtmlBox::new(PLACE);
                in_a_box(how.lay_out_with(markup, "", &mut Shelf::default())).0
            };
            assert_ne!(laid(before), laid(&after), "it is seen: {after}");
        }
    }

    // One that is made with no markup.
    let mut tree = HtmlTree::new();
    the_same(&tree, "<html><head></head><body></body></html>");
    let title = tree.create_element("title").expect("a name");
    tree.set_text(title, "Letter").expect("an element");
    let body = tree.body().expect("a body");
    tree.insert_before(title, body).expect("beside it");
    tree.append(one(&tree, "head"), title).expect("an element");
    let made = tree.create_element("p").expect("a name");
    tree.set_text(made, "one").expect("an element");
    tree.append(body, made).expect("an element");
    the_same(
        &tree,
        "<html><head><title>Letter</title></head><body><p>one</p></body></html>",
    );
}

/// The elements of a tree are found by what CSS's selectors say of them, in the order
/// of the document, wherever that is in it.
#[test]
fn elements_are_found_by_their_selectors() {
    let tree = HtmlTree::read(
        r#"<h1 id="a">One</h1><div id="b" class="set wide"><p id="c">x</p><p id="d" lang="en-GB">
<b id="e">y</b></p></div><p id="f"></p><ul id="g"><li id="h">1</li><li id="i" class="wide">2</li>
<li id="j">3</li></ul>"#,
    );
    let ids = |found: Vec<HtmlNode>| -> String {
        let ids = found.iter().map(|node| tree.attribute(*node, "id"));
        ids.map(|id| id.unwrap_or("-")).collect()
    };
    for (selector, found) in [
        ("*", "---abcdefghij"),
        ("p", "cdf"),
        ("P", ""),
        ("#d", "d"),
        (".wide", "bi"),
        (".set.wide", "b"),
        ("div p", "cd"),
        ("body > p, b", "ef"),
        ("h1 + div", "b"),
        ("h1 ~ p", "f"),
        ("li:nth-child(odd)", "hj"),
        ("li:not(.wide)", "hj"),
        ("p:empty", "f"),
        ("p:has(b)", "d"),
        ("[lang|=en]", "d"),
        ("p::before", ""),
        ("table", ""),
    ] {
        assert_eq!(
            ids(tree.find(selector).expect(selector)),
            found,
            "{selector}"
        );
    }
    let inside = |id: &str, selector: &str| {
        let node = tree.by_id(id).expect("it is there");
        ids(tree.find_in(node, selector).expect(selector))
    };
    assert_eq!(inside("b", "*"), "cde");
    assert_eq!(inside("b", "body p"), "cd");
    assert_eq!(inside("d", "p"), "");
    assert_eq!(inside("d", "div b"), "e");
    assert_eq!(inside("g", "li:first-child"), "h");
    assert_eq!(inside("e", "*"), "");
    for wrong in ["", "p >", "p,", "3", "p:nonesuch", "p { color: red }"] {
        assert_eq!(tree.find(wrong), Err(HtmlTreeError::Selector), "{wrong}");
    }

    let heading = tree.by_id("a").expect("a heading");
    assert_eq!(tree.name(heading), Some("h1"));
    assert_eq!(
        (tree.text(heading), tree.attribute(heading, "class")),
        (None, None)
    );
    let text = tree.children(heading).next().expect("its text");
    assert_eq!((tree.name(text), tree.text(text)), (None, Some("One")));
    assert_eq!(tree.parent(text), Some(heading));
    assert_eq!(tree.parent(heading), tree.body());
    assert_eq!(tree.root().and_then(|root| tree.parent(root)), None);
    assert_eq!(tree.children(text).count(), 0);
    assert_eq!(tree.by_id("k"), None);
}

/// What no markup can spell is refused by its name, and leaves the tree as it was; and
/// what is in no place is not laid out, and is found where it is.
#[test]
fn a_tree_is_never_what_no_markup_is() {
    use HtmlTreeError::{InsideItself, Name, NoParent, NoSuchNode, NotAnElement};
    let document = |body: &str| format!("<html><body>{body}</body></html>");
    let markup = &document("<p>one <b>two</b></p>");
    let mut tree = HtmlTree::read(markup);
    let mut more = tree.clone();
    let strangers = (0..9).map(|_| more.create_text("another tree's"));
    let stranger = strangers.last().expect("nine of them");
    let (body, p, b) = (one(&tree, "body"), one(&tree, "p"), one(&tree, "b"));
    let root = tree.root().expect("a root");
    let text = tree.children(p).next().expect("its text");
    let loose = tree.create_element("i").expect("a name");
    for (refused, why) in [
        (tree.append(b, p), InsideItself),
        (tree.append(p, p), InsideItself),
        (tree.insert_before(root, p), InsideItself),
        (tree.append(text, b), NotAnElement),
        (tree.set_attribute(text, "id", "a"), NotAnElement),
        (tree.remove_attribute(text, "id"), NotAnElement),
        (tree.find_in(text, "b").map(|_| ()), NotAnElement),
        (tree.insert_after(b, root), NoParent),
        (tree.insert_before(b, loose), NoParent),
        (tree.append(body, stranger), NoSuchNode),
        (tree.append(stranger, b), NoSuchNode),
        (tree.insert_before(stranger, b), NoSuchNode),
        (tree.insert_before(b, stranger), NoSuchNode),
        (tree.remove(stranger), NoSuchNode),
        (tree.set_text(stranger, "a"), NoSuchNode),
        (tree.clone_node(stranger).map(|_| ()), NoSuchNode),
        (tree.set_attribute(p, "", "a"), Name),
        (tree.set_attribute(p, "a b", "a"), Name),
        (tree.set_attribute(p, "a=", "a"), Name),
        (tree.create_element("").map(|_| ()), Name),
        (tree.create_element("1").map(|_| ()), Name),
        (tree.create_element("p onclick").map(|_| ()), Name),
        (tree.create_element("p>").map(|_| ()), Name),
    ] {
        assert_eq!(refused, Err(why));
    }
    the_same(&tree, markup);

    // One beside itself stays where it is.
    tree.insert_before(b, b).expect("it is there");
    tree.insert_after(b, b).expect("it is there");
    the_same(&tree, markup);

    // What is in no place is not of the document, and a copy of it is another.
    tree.set_text(loose, "three").expect("an element");
    let copy = tree.clone_node(loose).expect("it is there");
    assert_eq!(tree.find("i").expect("a selector"), []);
    assert_eq!(tree.find_in(loose, "i").expect("a selector"), []);
    the_same(&tree, markup);
    tree.append(loose, b).expect("an element");
    assert_eq!(tree.find_in(loose, "i b").expect("a selector"), [b]);
    tree.append(p, copy).expect("an element");
    the_same(&tree, &document("<p>one <i>three</i></p>"));
    tree.remove(p).expect("it is there");
    tree.append(body, loose).expect("an element");
    the_same(&tree, &document("<i>three<b>two</b></i>"));

    // The whole of it taken out leaves an empty document.
    tree.remove(root).expect("it is there");
    assert_eq!(
        (tree.root(), tree.body(), tree.by_id("a")),
        (None, None, None)
    );
    assert_eq!(tree.find("*").expect("a selector"), []);
    let laid = HtmlBox::new(PLACE)
        .lay_out_tree(&tree, "")
        .expect("nothing");
    assert_eq!(laid.overflow(), [0.0; 4]);
}
