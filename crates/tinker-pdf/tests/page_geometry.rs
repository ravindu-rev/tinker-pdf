//! `/Rotate`, `/CropBox` and `/UserUnit` reach the pixels (7.7.3.3, Table 30).
//!
//! Both were absent from the render transform while being present in the
//! canvas *size*, so a rotated page got a correctly sideways canvas filled
//! with upright, clipped content, and a page whose crop box did not start at
//! the origin had everything shifted. Neither had a test, and neither showed
//! up in the fixtures, all four of which are unrotated with a crop box at
//! (0, 0).
//!
//! The shape of every test here is the same: put a mark in one known corner,
//! render, and assert which corner the ink lands in. A transform that is
//! wrong in any of the three ways above moves it somewhere else.
//!
//! `/UserUnit` makes a unit of the page's space so many points. What is
//! measured on paper — a size, a render's pixels — has it in; what is placed
//! on the page is in the page's units and says the same numbers with it and
//! without.

mod written_support;

use tinker_pdf::{
    Band, BandSink, BandedPage, Bitmap, CommandStream, Document, Page, PageBoundary, Parallelism,
    PixelRegion, RenderOptions, SvgOptions, WordBoxOptions,
};
use tinker_pdf_cos::DocumentBuilder;

/// A 100×200 page — deliberately not square, so a quarter turn is visible in
/// the canvas dimensions — with a filled square in one corner.
///
/// `corner` picks which: it is the lower-left of the 20×20 mark in PDF user
/// space, where y counts up from the bottom.
fn page_with_mark(rotation: Option<i64>, crop: Option<(f64, f64, f64, f64)>) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(100.0, 200.0, |page| {
        // Bottom-left of the media box, in black.
        page.fill_rect(0.0, 0.0, 20.0, 20.0, 0.0);
    });
    let bytes = built("page with mark", builder);

    let Some(extra) = rotation
        .map(|r| format!("/Rotate {r}"))
        .or_else(|| crop.map(|(x0, y0, x1, y1)| format!("/CropBox [{x0} {y0} {x1} {y1}]")))
    else {
        return bytes;
    };

    // The builder writes no /Rotate or /CropBox, so they are spliced into the
    // page dictionary. Crude, and it keeps the fixture honest: the bytes are
    // what a producer would have written.
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let marker = "/Type /Page";
    let at = text.find(marker).expect("a page dictionary");
    let mut patched = text.clone();
    patched.insert_str(at + marker.len(), &format!(" {extra}"));
    patched.into_bytes()
}

/// Where the ink is, as (min_x, min_y, max_x, max_y) in pixels.
fn ink_bounds(bitmap: &tinker_pdf::Bitmap) -> Option<(u32, u32, u32, u32)> {
    let components = bitmap.components();
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    let mut any = false;

    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            let at = (y as usize) * bitmap.stride + (x as usize) * components;
            if bitmap.data.get(at).is_some_and(|v| *v < 128) {
                any = true;
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    any.then_some((x0, y0, x1, y1))
}

fn render(bytes: Vec<u8>) -> tinker_pdf::Bitmap {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
        .render(&RenderOptions::default())
}

/// The baseline: no rotation, crop box at the origin. The mark is at the
/// bottom-left in user space, so it is at the bottom-left of the raster too —
/// which counts down from the top, so near y = height.
#[test]
fn an_unrotated_page_puts_the_mark_at_the_bottom_left() {
    let bitmap = render(page_with_mark(None, None));
    assert_eq!((bitmap.width, bitmap.height), (100, 200));

    let (x0, y0, x1, y1) = ink_bounds(&bitmap).expect("there is ink");
    assert!(x0 <= 1 && x1 >= 18, "hugs the left edge: {x0}..{x1}");
    assert!(y1 >= bitmap.height - 2, "and the bottom: {y0}..{y1}");
}

/// A quarter turn clockwise swaps the canvas and carries the mark with it.
///
/// The bottom-left of an upright page becomes the **top-left** once the page
/// is turned 90° clockwise for display.
#[test]
fn a_quarter_turn_rotates_the_content_with_the_canvas() {
    let bitmap = render(page_with_mark(Some(90), None));
    assert_eq!(
        (bitmap.width, bitmap.height),
        (200, 100),
        "the canvas swaps for a quarter turn"
    );

    let (x0, y0, _x1, y1) = ink_bounds(&bitmap).expect("there is ink, not a blank page");
    assert!(x0 <= 2, "at the left: {x0}");
    assert!(y0 <= 2 && y1 <= 22, "and the top: {y0}..{y1}");
}

#[test]
fn a_half_turn_moves_the_mark_to_the_opposite_corner() {
    let bitmap = render(page_with_mark(Some(180), None));
    assert_eq!((bitmap.width, bitmap.height), (100, 200));

    let (x0, y0, x1, y1) = ink_bounds(&bitmap).expect("there is ink");
    assert!(x1 >= bitmap.width - 2, "at the right: {x0}..{x1}");
    assert!(y0 <= 2 && y1 <= 22, "and the top: {y0}..{y1}");
}

#[test]
fn three_quarter_turns_reach_the_remaining_corner() {
    let bitmap = render(page_with_mark(Some(270), None));
    assert_eq!((bitmap.width, bitmap.height), (200, 100));

    let (x0, y0, x1, y1) = ink_bounds(&bitmap).expect("there is ink");
    assert!(x1 >= bitmap.width - 2, "at the right: {x0}..{x1}");
    assert!(y1 >= bitmap.height - 2, "and the bottom: {y0}..{y1}");
}

/// Every rotation must draw the *same amount* of ink. A transform that clips
/// the content away still leaves some of it on the page, so counting is what
/// separates "rotated" from "rotated and half lost".
#[test]
fn rotation_never_loses_content() {
    let upright = render(page_with_mark(None, None));
    let expected = upright
        .data
        .chunks_exact(upright.components())
        .filter(|p| p[0] < 128)
        .count();
    assert!(expected > 300, "the baseline has a real mark: {expected}");

    for rotation in [90, 180, 270] {
        let bitmap = render(page_with_mark(Some(rotation), None));
        let found = bitmap
            .data
            .chunks_exact(bitmap.components())
            .filter(|p| p[0] < 128)
            .count();
        let drift = (found as i64 - expected as i64).abs();
        assert!(
            drift <= expected as i64 / 20,
            "/Rotate {rotation} drew {found} of {expected} inked pixels"
        );
    }
}

/// A crop box that does not start at the origin moves the visible area, and
/// its lower-left corner has to land on the canvas origin.
#[test]
fn a_crop_box_origin_shifts_the_visible_area() {
    // Crop to the middle: the mark at (0,0)–(20,20) falls outside it.
    let bitmap = render(page_with_mark(None, Some((30.0, 40.0, 90.0, 140.0))));
    assert_eq!(
        (bitmap.width, bitmap.height),
        (60, 100),
        "the canvas is the crop box, not the media box"
    );
    assert!(
        ink_bounds(&bitmap).is_none(),
        "and content outside the crop box is not drawn"
    );
}

/// The same crop box, moved to include the mark: it must now appear at the
/// crop box's own lower-left corner rather than at the media box's.
#[test]
fn content_inside_a_shifted_crop_box_lands_at_its_corner() {
    let bitmap = render(page_with_mark(None, Some((10.0, 10.0, 70.0, 110.0))));
    assert_eq!((bitmap.width, bitmap.height), (60, 100));

    let (x0, _y0, _x1, y1) = ink_bounds(&bitmap).expect("the mark is inside the crop box");
    // The mark spans user-space x 0..20; the crop box starts at 10, so 10
    // units of it are visible, hard against the left edge.
    assert!(x0 <= 1, "against the left edge: {x0}");
    assert!(y1 >= bitmap.height - 2, "and the bottom: {y1}");
}

/// A page too large to render at the requested resolution must be *scaled*,
/// not cropped.
///
/// The canvas was clamped to a pixel ceiling and the transform was not, so the
/// content was drawn at full size onto a smaller surface — the top-left corner
/// of the page, with no warning. This fires on real paper: ANSI E at 300 dpi
/// loses three quarters of the sheet.
#[test]
fn an_enormous_page_is_scaled_rather_than_cropped() {
    // A page with a mark in each corner, far too large for the ceiling.
    let content = "0 0 0 rg\n\
                   0 0 400 400 re f\n\
                   19600 0 400 400 re f\n\
                   0 19600 400 400 re f\n\
                   19600 19600 400 400 re f";
    let bytes = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20000 20000]\n\
   /Contents 4 0 R >>\nendobj\n\
4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n\
trailer\n<< /Size 5 /Root 1 0 R >>\n%%EOF\n",
        content.len()
    )
    .into_bytes();

    let doc = Document::open(bytes).expect("it opens");
    let bitmap = doc.page(0).expect("a page").render(&RenderOptions {
        scale: 4.0,
        ..RenderOptions::default()
    });

    let dark = |x: u32, y: u32| -> bool {
        let at = (y as usize) * bitmap.stride + (x as usize) * bitmap.components();
        bitmap.data.get(at).copied().unwrap_or(255) < 128
    };

    // All four corners are on the canvas. Cropping keeps only one.
    let (w, h) = (bitmap.width, bitmap.height);
    assert!(dark(2, h - 3), "the lower-left mark");
    assert!(dark(w - 3, h - 3), "the lower-right mark");
    assert!(dark(2, 2), "the upper-left mark");
    assert!(
        dark(w - 3, 2),
        "and the upper-right mark, which cropping would have lost"
    );

    assert!(
        bitmap
            .warnings
            .iter()
            .any(|w| matches!(w, tinker_pdf::RenderWarning::PageScaledDown { .. })),
        "and the caller is told the scale is not the one asked for: {:?}",
        bitmap.warnings
    );
}

/// A page 120 by 90 of its units with a rectangle, a stroke, a glyph of a
/// Type 3 font, a form named `/Fm`, an image and an annotation on it, its
/// dictionary's other entries `entries`.
///
/// `times` writes the same page at another size: every box and the
/// annotation's rectangle that many times as far, and the content under a
/// `cm` of it, so `times` 2 is what `/UserUnit 2` on the page of `times` 1
/// stands for.
fn measured(entries: &str, crop: [i32; 4], times: i32) -> Vec<u8> {
    let sized = |numbers: [i32; 4]| {
        let [a, b, c, d] = numbers.map(|n| n * times);
        format!("[{a} {b} {c} {d}]")
    };
    let stream = |dict: &str, data: &str| {
        format!(
            "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        )
    };
    let content = format!(
        "{times} 0 0 {times} 0 0 cm\n\
         0.2 0.4 0.8 rg 12 8 40 20 re f\n\
         0.8 0.1 0.1 RG 3 w 20 70 m 100 40 l S\n\
         0 g BT /T3 16 Tf 24 44 Td (A) Tj ET\n\
         /Fm Do\n\
         q 20 0 0 16 84 60 cm /Im Do Q"
    );
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {} /CropBox {} /TrimBox {} {entries}\n\
             /Resources << /Font << /T3 7 0 R >> /XObject << /Fm 5 0 R /Im 6 0 R >> >>\n\
             /Contents 4 0 R /Annots [9 0 R] >>",
            sized([0, 0, 120, 90]),
            sized(crop),
            sized([14, 10, 90, 70]),
        ),
        stream("", &content),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 30 20] /Matrix [1 0 0 1 60 12]",
            "0.1 0.6 0.2 rg 0 0 30 20 re f 1 g 5 5 10 10 re f",
        ),
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode",
            "FF000000FF000000FFFFFFFF>",
        ),
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
         /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /A 8 0 R >> \
         /Encoding << /Type /Encoding /Differences [65 /A] >> \
         /FirstChar 65 /LastChar 65 /Widths [1000] >>"
            .to_string(),
        stream("", "1000 0 0 0 750 750 d1 0 0 750 750 re f"),
        format!(
            "<< /Type /Annot /Subtype /Square /Rect {} /F 4 /AP << /N 10 0 R >> >>",
            sized([30, 26, 54, 38])
        ),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 24 12]",
            "0.9 0.7 0.1 rg 0 0 24 12 re f 0 G 1 w 2 2 20 8 re S",
        ),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    for (index, object) in objects.iter().enumerate() {
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", index + 1).as_bytes());
    }
    out.extend_from_slice(b"trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n");
    out
}

/// The first page of `bytes`.
fn page_of(bytes: Vec<u8>) -> Page {
    Document::open(bytes)
        .expect("it opens")
        .page(0)
        .expect("a page")
}

/// Whether two renders are one picture: size, stride, format and every byte,
/// and the same warnings.
#[track_caller]
fn same(got: &Bitmap, want: &Bitmap, what: &str) {
    assert_eq!(
        (got.width, got.height, got.stride, got.format),
        (want.width, want.height, want.stride, want.format),
        "{what}"
    );
    assert_eq!(got.warnings, want.warnings, "{what}");
    assert!(got.data == want.data, "{what}: the pixels differ");
    assert!(
        got.data.iter().any(|byte| *byte < 200),
        "{what}: something is drawn"
    );
}

/// A banded render's rows, put together.
#[derive(Default)]
struct Rows {
    size: (u32, u32),
    data: Vec<u8>,
}

impl BandSink for Rows {
    fn begin(&mut self, page: &BandedPage) -> std::io::Result<()> {
        self.size = (page.width, page.height);
        Ok(())
    }

    fn band(&mut self, band: &Band<'_>) -> std::io::Result<()> {
        self.data.extend_from_slice(band.data);
        Ok(())
    }

    fn end(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// **A page is measured in its unit** (Table 30): a page with `/UserUnit 2`
/// reports twice the size the same page without it does, and renders at twice
/// the pixels at one dpi, the picture the page without it is at twice the dpi
/// — whole, by its display list, in bands on threads and into a sink, a
/// region, a form and an annotation of it, and from its command stream — while
/// its boxes, its text and its annotations are in its unit and say what the
/// page without it says. A point of a picture is carried to the page and back
/// by the same transform, word boxes stand on the render's pixels and a
/// page's marks are boxed in both; as SVG it is the page drawn twice as large.
/// Upright, and turned and cropped.
#[test]
fn user_unit_pages_measure_in_their_unit() {
    let (whole, cropped) = ([0, 0, 120, 90], [10, 5, 110, 85]);
    for (turn, crop, points) in [(0, whole, (240.0, 180.0)), (90, cropped, (160.0, 200.0))] {
        let what = |of: &str| format!("{of}, turned {turn}");
        let entries = format!("/Rotate {turn}");
        let plain = page_of(measured(&entries, crop, 1));
        let unit = page_of(measured(&format!("{entries} /UserUnit 2"), crop, 1));
        let doubled = page_of(measured(&entries, crop, 2));

        assert_eq!((plain.user_unit(), unit.user_unit()), (1.0, 2.0));
        assert_eq!(unit.size(), points, "{}", what("the size in points"));
        assert_eq!(unit.size(), doubled.size());
        assert_eq!(plain.size(), (points.0 / 2.0, points.1 / 2.0));

        // Its boxes are in its unit, and so is everything on it.
        for boundary in PageBoundary::ALL {
            assert_eq!(
                unit.boundary(boundary),
                plain.boundary(boundary),
                "{boundary:?}"
            );
        }
        assert_eq!(unit.media_box(), (0.0, 0.0, 120.0, 90.0));
        assert_eq!(unit.trim_box(), (14.0, 10.0, 90.0, 70.0));
        assert_eq!(unit.annotations(), plain.annotations());
        assert_eq!(unit.text_frame(), plain.text_frame());
        let quads = |page: &Page| {
            let text = page.text();
            let chars = text.blocks().iter().flat_map(|block| &block.lines);
            let quads: Vec<_> = chars.flat_map(|line| &line.chars).map(|c| c.quad).collect();
            assert_eq!(quads.len(), 1, "one glyph");
            quads
        };
        assert_eq!(quads(&unit), quads(&plain));

        // At one dpi it is twice the pixels: the page without it at twice.
        for dpi in [72.0, 90.0, 36.0] {
            let at = RenderOptions::at_dpi(dpi);
            let twice = RenderOptions::at_dpi(dpi * 2.0);
            let picture = plain.render(&twice);
            assert_eq!(unit.pixel_size(&at), (picture.width, picture.height));
            same(&unit.render(&at), &picture, &what("the page"));
            same(
                &unit.display_list().render(&at),
                &picture,
                &what("its display list"),
            );
            same(
                &unit.render(&RenderOptions {
                    parallelism: Parallelism::Threads(3),
                    ..at.clone()
                }),
                &picture,
                &what("in bands on threads"),
            );
            let mut rows = Rows::default();
            unit.render_into(&at, 7, &mut rows)
                .expect("every band is taken");
            assert_eq!(rows.size, (picture.width, picture.height));
            assert!(rows.data == picture.data, "{}", what("into a sink"));

            // A region is a rectangle of those pixels, and a part is the
            // rectangle of them it covers.
            let region = PixelRegion::new(
                picture.width / 5,
                picture.height / 4,
                picture.width / 2,
                picture.height / 3,
            );
            let within = |options: &RenderOptions| RenderOptions {
                region: Some(region),
                ..options.clone()
            };
            same(
                &unit.render(&within(&at)),
                &plain.render(&within(&twice)),
                &what("a region"),
            );
            same(
                &unit.render_form(b"Fm", &at).expect("a form"),
                &plain.render_form(b"Fm", &twice).expect("a form"),
                &what("a form"),
            );
            same(
                &unit.render_annotation(0, &at).expect("an annotation"),
                &plain.render_annotation(0, &twice).expect("an annotation"),
                &what("an annotation"),
            );

            // The stream carries the unit, and draws with no document.
            let stream = CommandStream::parse(&unit.command_stream()).expect("it reads");
            assert_eq!(stream.size(), unit.size());
            assert_eq!(stream.pixel_size(&at), unit.pixel_size(&at));
            same(&stream.render(&at), &picture, &what("its command stream"));

            // What is laid over a picture lands where the picture has it.
            for (x, y) in [(12.0, 8.0), (52.5, 28.25), (100.0, 40.0)] {
                let on = unit.user_to_view(x, y, dpi);
                assert_eq!(on, plain.user_to_view(x, y, dpi * 2.0));
                let (back_x, back_y) = unit.view_to_user(on.0, on.1, dpi);
                assert!((back_x - x).abs() < 1e-9 && (back_y - y).abs() < 1e-9);
            }
            let (marks, twin) = (unit.analysis(&at).marks, plain.analysis(&twice).marks);
            assert_eq!(marks, twin, "{}", what("the box of its marks"));
            assert!(marks.is_some());
            let words = |page: &Page, resolution: f64| {
                let mut words = page.word_boxes(&WordBoxOptions::at_dpi(resolution));
                assert_eq!(words.resolution, resolution);
                assert_eq!(words.blocks.len(), 1);
                words.resolution = 0.0;
                words
            };
            assert_eq!(words(&unit, dpi), words(&plain, dpi * 2.0));
        }

        // As SVG it is as large as it is on paper, drawn as the page with
        // everything on it twice as large is.
        let svg = unit.to_svg(&SvgOptions::default());
        assert_eq!((svg.width, svg.height), unit.size());
        assert_eq!(
            svg.markup,
            doubled.to_svg(&SvgOptions::default()).markup,
            "{}",
            what("as SVG")
        );
        let picture = unit.render(&RenderOptions::default());
        same(
            &picture,
            &doubled.render(&RenderOptions::default()),
            &what("drawn twice as large"),
        );
        assert!(ink_bounds(&picture).is_some());
    }
}

/// A unit is a claim like any other number in a file: one no page fits in, or
/// that makes a page less than a pixel, is a render within the pixel ceiling
/// and every other answer an answer.
#[test]
fn a_unit_no_page_fits_in_is_an_answer() {
    for unit in ["1e-300", "0.000001", "75000", "1e30", "1e150", "1e300"] {
        // A PDF number has no exponent (7.3.3), so it is spelled out, and a
        // whole one has a place for a fraction, which is a real's.
        let spelled = match unit.split_once('e') {
            None => unit.to_string(),
            Some((digit, power)) => match power.parse::<i32>().expect("a power") {
                power if power < 0 => {
                    format!("0.{}{digit}", "0".repeat(power.unsigned_abs() as usize - 1))
                }
                power => format!("{digit}{}.0", "0".repeat(power as usize)),
            },
        };
        let bytes = measured(&format!("/UserUnit {spelled}"), [0, 0, 120, 90], 1);
        let page = page_of(bytes);
        let stated: f64 = unit.parse().expect("a number");
        assert!(
            (page.user_unit() / stated - 1.0).abs() < 1e-6,
            "{unit}: read as {}",
            page.user_unit()
        );
        let options = RenderOptions {
            region: Some(PixelRegion::new(0, 0, 8, 8)),
            ..RenderOptions::default()
        };
        let (width, height) = page.pixel_size(&options);
        assert!(width >= 1 && height >= 1, "{unit}");
        assert!(
            u64::from(width) * u64::from(height) <= 1 << 26,
            "{unit}: {width} by {height} is past the ceiling"
        );
        let picture = page.render(&options);
        assert!(picture.width <= 8 && picture.height <= 8, "{unit}");
        let stream = CommandStream::parse(&page.command_stream()).expect("it reads");
        assert_eq!(stream.pixel_size(&options), (width, height), "{unit}");
        let _ = page.view_to_user(1.0, 1.0, 72.0);
        let _ = page.to_svg(&SvgOptions::default());
        let _ = page.word_boxes(&WordBoxOptions::default());
        let _ = page.analysis(&options);
        assert_eq!(page.media_box(), (0.0, 0.0, 120.0, 90.0));
    }
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}
