//! What a page has for a press and nothing else has: the least width of a line
//! in a print render (FO-22.2, `docs/features/rendering.md`, "Hairlines in
//! print"), and a printer's marks round it (FO-22.1, `docs/features/editing.md`,
//! "Printer's marks").
//!
//! The marks are held to **geometry**: where each stands is worked out here from
//! the page's boxes by what the documentation says of it, and looked for in what
//! `PrintMarks::add` answers, in the annotations that are written, and in the
//! pixels and the plates that a page which is saved and opened again draws,
//! where nothing may stand that was not worked out.
//!
//! The hairlines are held to **twins**. A page is written twice by one
//! function that is told how wide each pen and each rule is: once as a producer
//! writes it, with lines too thin for a press, and once with every line at the
//! minimum. The first drawn with the fix-up has to be the second drawn without
//! it, byte for byte, so nothing here says what a line looks like, and what the
//! engine draws of a line stated at the minimum is what other files hold.

use tinker_pdf::pagination::{Parity, TokenProblem, Tokens};
use tinker_pdf::print_marks::{
    self, MarkCarrier, MarkInformation, Marked, MarkedPage, PrintMark, PrintMarks, PrintMarksError,
};
use tinker_pdf::{
    AnnotationKind, ArchivalLevel, ArchivalPart, ArchivalProfile, ArchivalRefusal, Bitmap,
    CommandStream, DeviceSpace, Document, DocumentBuilder, DocumentEditor, Hairlines, Object, Page,
    PixelFormat, PixelRegion, Rect, RenderOptions, Screening, SeparationOptions, Usage, WriteMode,
    WriteOptions,
};

mod epub_support;
mod pagination_support;
mod pdfa_support;
mod render_support;
mod written_support;

use pagination_support::{pages, style, DATE};
use render_support::{curvy_font_objects, pixel, raw_pdf, raw_stream};
use written_support::rewritten;

/// The least width of a line here, in points.
const LEAST: f64 = 0.5;

/// The resolutions a page is drawn at, in pixels a point: the page's own, one
/// that is no whole number, and those of 300 and 600 dots an inch.
const SCALES: [f64; 4] = [1.0, 2.5, 300.0 / 72.0, 600.0 / 72.0];

/// A 120-point page of `content`, its resources a font as `/F0`, a Type 3 font
/// as `/T3` whose glyph `a` is `glyph`, a tiling pattern as `/P` whose cell of
/// 10 points is `cell`, a form as `/X` of `form`, and `/Adjusts`, a state with
/// stroke adjustment on; with an annotation that is printed and whose appearance
/// is `mark`. `entries` go into the page.
#[derive(Default)]
struct Sheet<'a> {
    entries: &'a str,
    content: &'a str,
    glyph: &'a str,
    cell: &'a str,
    form: &'a str,
    mark: &'a str,
}

impl Sheet<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 120] /Contents 4 0 R \
                 /Annots [12 0 R] {} /Resources << /Font << /F0 5 0 R /T3 8 0 R >> \
                 /Pattern << /P 10 0 R >> /XObject << /X 11 0 R >> \
                 /ColorSpace << /Inks [/Pattern] /Spot [/Separation /Gold /DeviceCMYK \
                 << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.2 0.8 0.1] /N 1 >>] >> \
                 /ExtGState << /Adjusts << /SA true >> /Half << /CA 0.5 /ca 0.5 >> >> >> >>",
                self.entries
            )
            .into_bytes(),
            raw_stream("", self.content.as_bytes()),
        ];
        objects.extend(curvy_font_objects());
        objects.push(
            b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] /Resources << >> \
              /FontMatrix [0.0625 0 0 0.0625 0 0] /CharProcs << /a 9 0 R >> \
              /Encoding << /Type /Encoding /Differences [97 /a] >> \
              /FirstChar 97 /LastChar 97 /Widths [16] >>"
                .to_vec(),
        );
        objects.push(raw_stream("", format!("16 0 d0 {}", self.glyph).as_bytes()));
        objects.push(raw_stream(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 10 10] \
             /XStep 10 /YStep 10 /Resources << >>",
            self.cell.as_bytes(),
        ));
        objects.push(raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 120] /Resources << >>",
            self.form.as_bytes(),
        ));
        objects.push(
            b"<< /Type /Annot /Subtype /Square /Rect [0 0 120 120] /F 4 \
              /AP << /N 13 0 R >> >>"
                .to_vec(),
        );
        objects.push(raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 120] /Resources << >>",
            self.mark.as_bytes(),
        ));
        raw_pdf(&objects)
    }

    fn open(&self) -> Document {
        Document::open(self.bytes()).expect("the page opens")
    }
}

/// The one page of a document.
fn first(document: &Document) -> Page {
    document.page(0).expect("a page")
}

/// A print render at `scale`, with a fix-up or none.
fn printed(scale: f64, hairlines: Option<Hairlines>) -> RenderOptions {
    RenderOptions {
        scale,
        usage: Some(Usage::Print),
        hairlines,
        ..RenderOptions::default()
    }
}

/// How many pixels of a bitmap are not its paper.
fn inked(bitmap: &Bitmap) -> usize {
    let sample = bitmap.format.pixel_bytes();
    bitmap
        .data
        .chunks_exact(sample)
        .filter(|pixel| pixel.iter().any(|byte| *byte != 255))
        .count()
}

/// Every way this page strokes a line, each pen as wide as `width` says for one
/// under a transformation that scales by the number it is told.
fn lines(width: &dyn Fn(f64) -> f64) -> Vec<u8> {
    let one = width(1.0);
    let content = format!(
        "{one} w 10 10 m 110 11.3 l S\n\
         10 14 m 40 34 l 20 34 l s\n\
         q 1 J 1 j [6 2.5] 1 d 0 0 0.6 RG 50 14 m 60 40 100 0 110 34 c S Q\n\
         q 2 0 0 2 0 0 cm {two} w 2 J 5 20 m 25 20 l S Q\n\
         q 0 1.5 -1.5 0 117 30 cm {turned} w 0 0 m 30 1 l S Q\n\
         q /Adjusts gs 10 45.3 m 50 45.3 l 50 60 l S Q\n\
         BT /F0 20 Tf 1 Tr 10 64 Td (AB) Tj ET\n\
         BT /T3 16 Tf 0 Tr 50 64 Td (aa) Tj ET\n\
         /Pattern cs /P scn 70 60 30 20 re f\n\
         0.2 0.8 0.1 RG /Half gs 60 45 m 100 52 l S\n\
         /X Do",
        two = width(2.0),
        turned = width(1.5),
    );
    Sheet {
        content: &content,
        // The glyph is drawn at 16 points over an em of 16, so its space is the
        // page's.
        glyph: &format!("{one} w 1 1 m 14 14 l 14 1 l S"),
        cell: &format!("0 0.5 0 RG {one} w 2 2 m 8 7 l S"),
        form: &format!("{one} w 10 90 m 60 95 l S"),
        mark: &format!("1 0 0 RG {one} w 70 85 40 25 re S"),
        ..Sheet::default()
    }
    .bytes()
}

/// **Hairlines render at the stated minimum** (8.4.3.2): a page of lines of no
/// width, of a twentieth and of two fifths of a point — straight, joined, curved,
/// dashed, under a transformation, adjusted (10.7.5), translucent, the outline
/// of a glyph, and drawn by a Type 3 glyph, a tiling cell, a form and an
/// annotation — drawn for print with a minimum of half a point is the page whose
/// every pen is half a point wide, byte for byte, at each resolution; and
/// without the fix-up it is not.
#[test]
fn hairlines_render_at_the_stated_minimum() {
    let twin = Document::open(lines(&|scale| LEAST / scale)).expect("the twin opens");
    let fixed = Some(Hairlines::new(LEAST));
    for thin in [0.0, 0.05, 0.4] {
        let page = Document::open(lines(&|scale| thin / scale)).expect("the page opens");
        for scale in SCALES {
            let want = first(&twin).render(&printed(scale, None));
            assert!(inked(&want) > 300, "the twin draws its lines at {scale}");
            let got = first(&page).render(&printed(scale, fixed));
            assert_eq!(got.data, want.data, "{thin} points wide at {scale}");
            // Half a point is under the thinnest line there is at one pixel a
            // point, and over it at every other scale.
            let as_it_is = first(&page).render(&printed(scale, None));
            assert_eq!(
                as_it_is.data == want.data,
                scale == 1.0,
                "{thin} at {scale}"
            );
        }
    }
}

/// Under a map that stretches one way three times as far as the other the pen is
/// no narrower than the minimum in any direction, so a thin line is one of that
/// width stated where the map puts it; and one whose pen is wider than that
/// every way keeps its pixels.
#[test]
fn a_stretched_pen_is_no_thinner_than_the_minimum_in_any_direction() {
    let page = |content: &str| {
        Sheet {
            content,
            ..Sheet::default()
        }
        .open()
    };
    let thin = page("1 0 0 3 0 0 cm 0.05 w 10 10 m 60 10 l S 90 5 m 90 25 l S");
    let twin = page("0.5 w 10 30 m 60 30 l S 90 15 m 90 75 l S");
    let wide = page("1 0 0 3 0 0 cm 0.5 w 1 J 10 10 m 60 10 l 90 25 l S");
    for scale in SCALES {
        let fixed = printed(scale, Some(Hairlines::new(LEAST)));
        let none = printed(scale, None);
        assert_eq!(
            first(&thin).render(&fixed).data,
            first(&twin).render(&none).data,
            "a thin pen at {scale}"
        );
        assert_eq!(
            first(&wide).render(&fixed).data,
            first(&wide).render(&none).data,
            "a wide pen at {scale}"
        );
    }
}

/// **A line as wide as the minimum or wider keeps its pixels, and so does all
/// that is no line**: pens and rectangles of half a point and more, curves and
/// slivers that are filled, images, clips and glyphs draw with the fix-up as they
/// do without it.
#[test]
fn a_line_above_the_minimum_keeps_its_pixels() {
    let sheet = Sheet {
        content: "0.5 w 10 10 m 110 11.3 l S 0.75 w 10 14 m 40 34 l 20 34 l s \
                  10 40 60 0.5 re f 10 42 60 0.75 re f 80 40 0.5 20 re f \
                  0.2 0.4 0.6 rg 10 46 m 40 46.1 l 70 46 l h f \
                  10 50 m 30 50.3 50 50.3 70 50 c f \
                  q 10 60 50 0.2 re W n 0 0 0 rg 0 0 120 120 re f Q \
                  q 50 0 0 0.2 10 64 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \0 EI Q \
                  BT /F0 14 Tf 10 70 Td (ABC) Tj ET \
                  BT /T3 16 Tf 60 70 Td (a) Tj ET \
                  /Pattern cs /P scn 10 90 30 20 re f /X Do",
        // A rectangle of a fifth of a point in a letter's shape.
        glyph: "1 1 14 0.2 re f 1 1 0.2 14 re f",
        cell: "2 2 6 0.5 re f",
        form: "0.5 w 50 90 m 100 110 l S",
        mark: "1 w 60 85 50 30 re S",
        ..Sheet::default()
    };
    let document = sheet.open();
    for scale in SCALES {
        for format in [PixelFormat::Rgb8, PixelFormat::GrayA8] {
            let options = |hairlines| RenderOptions {
                format,
                ..printed(scale, hairlines)
            };
            let want = first(&document).render(&options(None));
            assert!(inked(&want) > 200, "the page is drawn");
            let got = first(&document).render(&options(Some(Hairlines::new(LEAST))));
            assert_eq!(got.data, want.data, "{format:?} at {scale}");
        }
    }
}

/// Where the four rules of a box stand that meet at its corners.
const LEFT: f64 = 14.2;
const RIGHT: f64 = 54.1;
const LOW: f64 = 16.307;
const HIGH: f64 = 40.207;

/// Every way this page draws a rule as a filled rectangle, each `height` thick
/// about the line it stands on.
fn rules(height: f64) -> Vec<u8> {
    let half = height / 2.0;
    let level = |x: f64, y: f64, w: f64| format!("{x} {} {w} {height} re", y - half);
    let upright = |x: f64, y: f64, h: f64| format!("{} {y} {height} {h} re", x - half);
    // The other way round, from the far corner, so that it is wound against the
    // rest.
    let turned = |x: f64, y: f64, w: f64| format!("{} {} {} {height} re", x + w, y - half, -w);
    let content = format!(
        "{} f\n{} f\n0 0 0.6 rg {} {} {} {} f*\n\
         q 0.8 0.6 -0.6 0.8 70 10 cm {} {} f Q\n\
         0 g q /Half gs {} f Q\n/Pattern cs /P scn {} f\n\
         /Pattern cs /P scn 10 80 40 20 re f\n/X Do",
        level(10.1, 10.307, 50.0),
        upright(8.2, 12.107, 40.0),
        // A box of four that meet.
        level(LEFT, LOW, RIGHT - LEFT),
        turned(LEFT, HIGH, RIGHT - LEFT),
        upright(LEFT, LOW + half, HIGH - LOW - height),
        upright(RIGHT, LOW + half, HIGH - LOW - height),
        level(0.1, 0.2, 40.0),
        upright(20.3, -15.1, 30.0),
        level(10.1, 56.207, 90.0),
        level(10.1, 62.107, 90.0),
    );
    Sheet {
        content: &content,
        cell: &format!("0 0.5 0 rg {} f", level(1.1, 5.207, 8.0)),
        form: &format!("{} f", level(60.1, 90.207, 40.0)),
        mark: &format!("{} f", upright(110.1, 70.307, 40.0)),
        ..Sheet::default()
    }
    .bytes()
}

/// **A rule drawn as a filled rectangle is brought to the minimum** about its
/// own middle, lying, standing and turned, alone and in the path of a box, wound
/// either way and under either rule, translucent, in a pattern, in a tiling cell,
/// a form and an annotation; and without [`Hairlines::filled_rules`] it keeps its
/// pixels.
#[test]
fn a_rule_drawn_as_a_filled_rectangle_is_brought_to_the_minimum() {
    let page = Document::open(rules(0.05)).expect("the page opens");
    let twin = Document::open(rules(LEAST)).expect("the twin opens");
    let strokes_alone = Hairlines {
        filled_rules: false,
        ..Hairlines::new(LEAST)
    };
    // The rules of the box that stand between the two that lie are longer by
    // what those are thinner, so that at its corners alone it is not the twin's.
    let near_a_corner = |x: f64, y: f64| {
        [LEFT, RIGHT].iter().any(|side| (x - side).abs() < 1.0)
            && [LOW, HIGH].iter().any(|side| (y - side).abs() < 1.0)
    };
    for scale in SCALES {
        let fixed = first(&page).render(&printed(scale, Some(Hairlines::new(LEAST))));
        let want = first(&twin).render(&printed(scale, None));
        assert!(inked(&want) > 300, "the twin draws its rules at {scale}");
        let differs = (0..fixed.height).flat_map(|y| (0..fixed.width).map(move |x| (x, y)));
        let differs = differs.filter(|&(x, y)| pixel(&fixed, x, y) != pixel(&want, x, y));
        for (x, y) in differs {
            // The middle of the pixel, in points from the lower left corner.
            let at = [x, y].map(|at| (f64::from(at) + 0.5) / scale);
            assert!(near_a_corner(at[0], 120.0 - at[1]), "{at:?} at {scale}");
        }
        let as_it_is = first(&page).render(&printed(scale, None));
        assert_ne!(fixed.data, as_it_is.data, "at {scale}");
        let kept = first(&page).render(&printed(scale, Some(strokes_alone)));
        assert_eq!(kept.data, as_it_is.data, "strokes alone at {scale}");
    }
}

/// A rectangle of no height and a line that is filled paint a line a pixel wide
/// where a device paints whatever a shape touches (10.7.4), and are rules like
/// any other: at the minimum they are drawn as the rectangle that is as high.
#[test]
fn a_rectangle_of_no_height_is_a_rule() {
    let page = |content: &str| {
        Sheet {
            content,
            ..Sheet::default()
        }
        .open()
    };
    let flat = page(
        "10 20.357 100 0 re f 20.35 30.1 0 60 re f 30.1 40.357 m 100 40.357 l f \
         30.1 50.357 m 100 50.357 l h f",
    );
    let twin = page(
        "10 20.107 100 0.5 re f 20.1 30.1 0.5 60 re f 30.1 40.107 69.9 0.5 re f \
         30.1 50.107 69.9 0.5 re f",
    );
    for scale in SCALES {
        assert_eq!(
            first(&flat)
                .render(&printed(scale, Some(Hairlines::new(LEAST))))
                .data,
            first(&twin).render(&printed(scale, None)).data,
            "at {scale}"
        );
    }
}

/// **The edge of a shape is no line**: a stroke round a shape that was filled in
/// the same paint — `B`, `f` and then `S`, translucent or on plates, and text
/// made bolder by mode 2 — keeps its width; one in another colour is a line, and
/// so is one round a rule, which is no wider than its stroke makes it.
#[test]
fn the_edge_of_a_shape_filled_in_the_same_paint_keeps_its_width() {
    let page = |width: f64, paint: &str| {
        Sheet {
            content: &format!(
                "{paint} {width} w 10 10 40 30 re B 60 10 m 100 10 l 80 40 l b \
                 10 50 40 20 re f 10 50 40 20 re S q /Half gs 60 50 40 20 re B Q \
                 BT /F0 20 Tf 2 Tr 10 80 Td (AB) Tj ET"
            ),
            ..Sheet::default()
        }
        .open()
    };
    let one = "0.1 0.3 0.8 rg 0.1 0.3 0.8 RG";
    let two = "0.1 0.3 0.8 rg 0.9 0.3 0.1 RG";
    for scale in SCALES {
        for simulate_overprint in [false, true] {
            let options = |hairlines| RenderOptions {
                simulate_overprint,
                ..printed(scale, hairlines)
            };
            let fixed = options(Some(Hairlines::new(LEAST)));
            let none = options(None);
            let what = format!("at {scale}, overprint {simulate_overprint}");
            assert_eq!(
                first(&page(0.1, one)).render(&fixed).data,
                first(&page(0.1, one)).render(&none).data,
                "one paint {what}"
            );
            assert_eq!(
                first(&page(0.1, two)).render(&fixed).data,
                first(&page(LEAST, two)).render(&none).data,
                "two paints {what}"
            );
        }
    }
    // Round a rule, the stroke is as much of a line as what it goes round, which
    // it covers at the minimum: nothing is inked beside it.
    let round_a_rule = |width: f64| {
        Sheet {
            content: &format!("{width} w 10.1 20.307 90 0.05 re B 10.1 40.307 m 90 40.307 l B"),
            ..Sheet::default()
        }
        .open()
    };
    let twin = first(&round_a_rule(LEAST)).render(&printed(2.5, None));
    let strokes_alone = Hairlines {
        filled_rules: false,
        ..Hairlines::new(LEAST)
    };
    let stroked = first(&round_a_rule(0.05)).render(&printed(2.5, Some(strokes_alone)));
    assert_eq!(stroked.data, twin.data);
    let both = first(&round_a_rule(0.05)).render(&printed(2.5, Some(Hairlines::new(LEAST))));
    for (both, twin) in both.data.iter().zip(&twin.data) {
        assert!(both <= twin && (*twin < 255 || *both == 255));
    }
    // Something else between the two, and the stroke is a line of its own.
    let apart = |width: f64| {
        Sheet {
            content: &format!("{width} w 10 10 40 30 re f 1 g 0 0 60 60 re f 0 g 10 10 40 30 re S"),
            ..Sheet::default()
        }
        .open()
    };
    assert_eq!(
        first(&apart(0.1))
            .render(&printed(2.5, Some(Hairlines::new(LEAST))))
            .data,
        first(&apart(LEAST)).render(&printed(2.5, None)).data,
    );
}

/// The fix-up is a print render's: one that names a view, an export or nothing
/// draws every line as the page has it, and so does one of a minimum that is no
/// width; and the wider of it and [`RenderOptions::thinnest_line`] is the floor.
#[test]
fn a_render_that_is_not_for_print_reads_no_minimum() {
    let page = Document::open(lines(&|scale| 0.05 / scale)).expect("the page opens");
    let fixed = Some(Hairlines::new(LEAST));
    for usage in [None, Some(Usage::View), Some(Usage::Export)] {
        let options = |hairlines| RenderOptions {
            usage,
            ..printed(2.5, hairlines)
        };
        assert_eq!(
            first(&page).render(&options(fixed)).data,
            first(&page).render(&options(None)).data,
            "{usage:?}"
        );
    }
    for minimum in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            first(&page)
                .render(&printed(2.5, Some(Hairlines::new(minimum))))
                .data,
            first(&page).render(&printed(2.5, None)).data,
            "{minimum}"
        );
    }
    let floored = |thinnest: f64, hairlines| RenderOptions {
        thinnest_line: Some(thinnest),
        ..printed(2.5, hairlines)
    };
    // Half a point is a pixel and a quarter here.
    assert_eq!(
        first(&page).render(&floored(3.0, fixed)).data,
        first(&page).render(&floored(3.0, None)).data,
    );
    assert_eq!(
        first(&page).render(&floored(0.25, fixed)).data,
        first(&page).render(&printed(2.5, fixed)).data,
    );
}

/// The minimum is a width on the paper: on a page whose `/UserUnit` is two
/// points, half a point is a quarter of a unit.
#[test]
fn the_minimum_is_a_width_on_the_paper() {
    let page = |width: f64| {
        Sheet {
            entries: "/UserUnit 2 /Rotate 90",
            content: &format!(
                "{width} w 10 10 m 110 30 l S 10 {} 100 {width} re f",
                40.0 - width / 2.0
            ),
            ..Sheet::default()
        }
        .open()
    };
    for scale in SCALES {
        assert_eq!(
            first(&page(0.0625))
                .render(&printed(scale, Some(Hairlines::new(LEAST))))
                .data,
            first(&page(LEAST / 2.0)).render(&printed(scale, None)).data,
            "at {scale}"
        );
    }
}

/// Every other way to the pixels of a page draws the same lines: a tile is the
/// page under it, a display list and a command stream that were recorded for
/// print are the page — the stream whatever the options name — a page in bands is
/// the page in one, the plates and the one-bit page are those of the twin.
#[test]
fn every_way_of_drawing_a_page_draws_the_same_lines() {
    let page = Document::open(lines(&|scale| 0.05 / scale)).expect("the page opens");
    let page = first(&page);
    let twin = Document::open(lines(&|scale| LEAST / scale)).expect("the twin opens");
    let twin = first(&twin);
    let options = printed(2.5, Some(Hairlines::new(LEAST)));
    let whole = page.render(&options);

    let list = page.display_list_for(Some(Usage::Print));
    assert_eq!(list.render(&options).data, whole.data, "a display list");
    let stream = CommandStream::parse(&list.command_stream()).expect("the stream reads");
    for usage in [Some(Usage::Print), None] {
        let asked = RenderOptions {
            usage,
            ..options.clone()
        };
        assert_eq!(stream.render(&asked).data, whole.data, "{usage:?}");
    }
    let on_screen = CommandStream::parse(&page.command_stream()).expect("the stream reads");
    assert_eq!(
        on_screen.render(&options).data,
        on_screen
            .render(&RenderOptions {
                hairlines: None,
                ..options.clone()
            })
            .data,
        "a stream that was not written for print"
    );
    let banded = page.render(&RenderOptions {
        parallelism: tinker_pdf::Parallelism::Threads(3),
        ..options.clone()
    });
    assert_eq!(banded.data, whole.data, "in bands");

    let row = whole.stride;
    for (x, y) in (0..300).step_by(77).zip((0..300).step_by(61)) {
        let tile = page.render(&RenderOptions {
            region: Some(PixelRegion::new(x, y, 70, 50)),
            ..options.clone()
        });
        for (at, line) in tile.data.chunks_exact(tile.stride).enumerate() {
            let from = (y as usize + at) * row + x as usize * 3;
            assert_eq!(line, &whole.data[from..from + tile.stride], "({x}, {y})");
        }
    }

    let plates = |page: &Page, hairlines| {
        let options = SeparationOptions {
            render: printed(2.5, hairlines),
            ..SeparationOptions::default()
        };
        page.separations(&options).plates
    };
    assert_eq!(
        plates(&page, Some(Hairlines::new(LEAST))),
        plates(&twin, None)
    );
    let bits = |page: &Page, hairlines| {
        page.render_bilevel(&printed(2.5, hairlines), Screening::OrderedDither)
            .data
    };
    assert_eq!(bits(&page, Some(Hairlines::new(LEAST))), bits(&twin, None));
}

/// The bytes of a page of thin lines and of one of thin rules, drawn for print
/// with a minimum of half a point: one hash on every target.
#[test]
fn a_print_render_s_hairlines_are_stable_across_targets() {
    let options = printed(2.5, Some(Hairlines::new(LEAST)));
    for (name, bytes, want) in [
        ("lines", lines(&|scale| 0.05 / scale), LINES),
        ("rules", rules(0.05), RULES),
    ] {
        let document = Document::open(bytes).expect("the page opens");
        let drawn = first(&document).render(&options);
        assert!(inked(&drawn) > 1_000, "{name}: the page is drawn");
        let hash: String = tinker_pdf_crypto::sha2::sha256(&drawn.data)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hash, want,
            "{name}: two targets that differ are a determinism bug, and no hash \
             is to be changed for it"
        );
    }
}

const LINES: &str = "376efe38954abc11eddb52cc74e9604f170b69c08a3edd6141f3253728f042fb";
const RULES: &str = "86b5f337af4f3eb10a21efa14858c652b34fb56efe0079a74e687eb58518cbc8";

// ---- A printer's marks ----------------------------------------------------------

/// A box: its left, bottom, right and top.
type Bounds = [f64; 4];

/// A page of a document that is to be marked: its boxes and what else its dictionary
/// has, and what it draws.
struct Press<'a> {
    media: Bounds,
    crop: Option<Bounds>,
    bleed: Option<Bounds>,
    trim: Option<Bounds>,
    art: Option<Bounds>,
    entries: &'a str,
    content: &'a str,
}

/// 300 by 400 points, with half an inch round what is left of it once it is cut, and
/// an eighth of one of bleed.
impl Default for Press<'_> {
    fn default() -> Self {
        Press {
            media: [0.0, 0.0, 300.0, 400.0],
            crop: None,
            bleed: Some([27.0, 27.0, 273.0, 373.0]),
            trim: Some([36.0, 36.0, 264.0, 364.0]),
            art: None,
            entries: "",
            // Within the bleed, in black and in a spot.
            content: "27 27 60 40 re f /Spot cs 0.6 scn 200 300 73 73 re f",
        }
    }
}

impl Press<'_> {
    /// The document, whose pages are `pages`, and whose trailer has `/Info` of `info`.
    fn all(pages: &[Press<'_>], info: &str) -> Document {
        let kids: Vec<String> = (0..pages.len())
            .map(|at| format!("{} 0 R", 6 + 2 * at))
            .collect();
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!(
                "<< /Type /Pages /Count {} /Kids [{}] >>",
                pages.len(),
                kids.join(" ")
            )
            .into_bytes(),
            format!("<< {info} >>").into_bytes(),
            b"[/Separation /Gold /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
              /C0 [0 0 0 0] /C1 [0 0.2 0.8 0.1] /N 1 >>]"
                .to_vec(),
            format!(
                "[/DeviceN [/Cyan /Silver] /DeviceCMYK {} 0 R]",
                6 + 2 * pages.len()
            )
            .into_bytes(),
        ];
        for (at, page) in pages.iter().enumerate() {
            let mut boxes = String::new();
            for (name, stated) in [
                ("MediaBox", Some(page.media)),
                ("CropBox", page.crop),
                ("BleedBox", page.bleed),
                ("TrimBox", page.trim),
                ("ArtBox", page.art),
            ] {
                if let Some([x0, y0, x1, y1]) = stated {
                    boxes.push_str(&format!("/{name} [{x0} {y0} {x1} {y1}] "));
                }
            }
            objects.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R {boxes} {} /Contents {} 0 R /Resources \
                     << /ColorSpace << /Spot 4 0 R /Two 5 0 R >> >> >>",
                    page.entries,
                    7 + 2 * at
                )
                .into_bytes(),
            );
            objects.push(raw_stream("", page.content.as_bytes()));
        }
        objects.push(raw_stream(
            "/FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1]",
            b"{ 0 0 3 2 roll }",
        ));
        let mut bytes = raw_pdf(&objects);
        if !info.is_empty() {
            let at = bytes
                .windows(7)
                .rposition(|at| at == b"trailer")
                .expect("it");
            let to = at
                + bytes[at..]
                    .windows(2)
                    .position(|at| at == b">>")
                    .expect("it");
            bytes.splice(to..to, *b"/Info 3 0 R ");
        }
        Document::open(bytes).expect("the document opens")
    }

    fn open(self) -> Document {
        Press::all(&[self], "")
    }
}

/// `document` as `editor` has it, saved and opened again, held to have no fault the
/// document had not.
#[track_caller]
fn saved(label: &str, document: &Document, editor: &DocumentEditor) -> Document {
    let options = WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    };
    let bytes = editor.save(&options);
    rewritten(label, document.cos().bytes(), &bytes)
}

/// `document` marked by `marks`, saved and opened again.
#[track_caller]
fn marked(document: &Document, marks: &PrintMarks) -> (Marked, Document) {
    let mut editor = document.editor();
    let done = marks.add(&mut editor).expect("the pages are marked");
    let made = saved("a page marked", document, &editor);
    (done, made)
}

fn bounds(rect: Rect) -> Bounds {
    [rect.x0, rect.y0, rect.x1, rect.y1]
}

/// `rect` of a page's space as the page is shown, in points from the lower left corner
/// of `crop`, on a page that is turned so far clockwise and has units of `unit` points.
fn shown(rect: Bounds, crop: Bounds, turned: u16, unit: f64) -> Bounds {
    let [x0, y0, x1, y1] = rect;
    let [left, bottom, right, top] = crop;
    let shown = match turned {
        90 => [y0 - bottom, right - x1, y1 - bottom, right - x0],
        180 => [right - x1, top - y1, right - x0, top - y0],
        270 => [top - y1, x0 - left, top - y0, x1 - left],
        _ => [x0 - left, y0 - bottom, x1 - left, y1 - bottom],
    };
    shown.map(|side| side * unit)
}

/// Where the marks of [`PrintMarks::new`] are round a page whose trim box and bleed box
/// are these as it is shown, in points: 9 points outside the bleed, 18 long and a
/// quarter of a point wide; but for the colour bars.
fn worked_out(trim: Bounds, bleed: Bounds) -> Vec<(PrintMark, Bounds)> {
    let [left, bottom, right, top] = trim;
    let near = [
        bleed[0] - 9.0,
        bleed[1] - 9.0,
        bleed[2] + 9.0,
        bleed[3] + 9.0,
    ];
    let mut marks = Vec::new();
    // Upright lines under and over the page, and level ones beside it, `long` points
    // from where the marks begin.
    let mut lines = |kind, x: Option<f64>, y: Option<f64>, long: f64| {
        if let Some(x) = x {
            marks.push((kind, [x - 0.125, near[1] - long, x + 0.125, near[1]]));
            marks.push((kind, [x - 0.125, near[3], x + 0.125, near[3] + long]));
        }
        if let Some(y) = y {
            marks.push((kind, [near[0] - long, y - 0.125, near[0], y + 0.125]));
            marks.push((kind, [near[2], y - 0.125, near[2] + long, y + 0.125]));
        }
    };
    for (x, y) in [(left, bottom), (right, top)] {
        lines(PrintMark::Crop, Some(x), Some(y), 18.0);
    }
    for side in 0..4 {
        if bleed[side] != trim[side] {
            let [x, y] = [side % 2 == 0, side % 2 == 1].map(|is| is.then_some(bleed[side]));
            lines(PrintMark::Bleed, x, y, 9.0);
        }
    }
    let across = f64::min(18.0, (right - left) / 3.0) / 2.0;
    let up = f64::min(18.0, (top - bottom) / 3.0) / 2.0;
    let (x, y) = ((left + right) / 2.0, (bottom + top) / 2.0);
    for ([x, y], half) in [
        ([x, near[1] - across], across),
        ([x, near[3] + across], across),
        ([near[0] - up, y], up),
        ([near[2] + up, y], up),
    ] {
        let target = [x - half, y - half, x + half, y + half];
        marks.push((PrintMark::RegistrationTarget, target));
    }
    marks
}

/// Where the squares of the colour bars are of a page like that, `count` of them, in
/// their order: beside the target over the page, from its left side, and then in rows
/// over that.
fn squares(trim: Bounds, bleed: Bounds, count: usize) -> Vec<Bounds> {
    let (left, right) = (trim[0], trim[2]);
    let side = f64::min(18.0, (right - left) / 4.0);
    let (gap, middle) = (side / 4.0, (left + right) / 2.0);
    let clear = f64::min(18.0, (right - left) / 3.0) / 2.0 + gap;
    let mut squares = Vec::new();
    let mut row = |from: f64, to: f64, up: f64| {
        let mut x = from;
        while x + side <= to + 1e-9 && squares.len() < count {
            squares.push([x, up, x + side, up + side]);
            x += side;
        }
        squares.len() < count
    };
    let first = bleed[3] + 9.0;
    row(left + gap, middle - clear, first);
    let mut more = row(middle + clear, right - gap, first);
    let mut up = first + 18.0 + gap;
    while more {
        more = row(left, right, up);
        up += side + gap;
    }
    squares
}

#[track_caller]
fn near(got: Bounds, want: Bounds, what: &str) {
    let is_near = got
        .iter()
        .zip(want)
        .all(|(got, want)| (got - want).abs() < 1e-5);
    assert!(is_near, "{what}: {got:?} for {want:?}");
}

/// Holds the one page of `made`, which `done` is what was said of, to have its marks
/// where they are worked out from `trim` and `bleed`, boxes of the page's own space,
/// with `count` squares of colour, and to draw nothing outside the bleed but them.
#[track_caller]
fn holds_its_marks(done: &MarkedPage, made: &Document, trim: Bounds, bleed: Bounds, count: usize) {
    let page = first(made);
    let (turned, unit) = (page.rotation(), page.user_unit());
    let crop = bounds(done.crop);
    let as_shown = |rect: Bounds| shown(rect, crop, turned, unit);
    let (trim, bleed) = (as_shown(trim), as_shown(bleed));

    // What it says of them.
    let mut want = worked_out(trim, bleed);
    let said = done
        .marks
        .iter()
        .map(|mark| (mark.kind, as_shown(bounds(mark.rect))));
    let mut said: Vec<(PrintMark, Bounds)> = said.collect();
    let (bars, others): (Vec<_>, Vec<_>) = said
        .drain(..)
        .partition(|(kind, _)| *kind == PrintMark::ColorBar);
    assert_eq!(others.len(), want.len(), "{others:?}");
    for (kind, rect) in &others {
        let is_it = |(other, at): &(PrintMark, Bounds)| {
            other == kind && at.iter().zip(rect).all(|(a, b)| (a - b).abs() < 1e-5)
        };
        assert!(want.iter().any(is_it), "{kind:?} at {rect:?} in {want:?}");
    }
    let squares = squares(trim, bleed, count);
    assert_eq!(squares.len(), count);
    want.extend(squares.iter().map(|square| (PrintMark::ColorBar, *square)));
    // Each bar is a run of the squares.
    let mut left = squares.iter();
    for (_, bar) in bars {
        let mut x = bar[0];
        while x < bar[2] - 1e-6 {
            let square = left.next().expect("no more squares than there are");
            near([x, bar[1], square[2], bar[3]], *square, "a square of a bar");
            x = square[2];
        }
    }
    assert!(left.next().is_none(), "every square is in a bar");

    // The paper holds them, and what it draws outside the bleed is them.
    let scale = 4.0;
    let drawn = page.render(&RenderOptions {
        scale,
        ..RenderOptions::default()
    });
    let (width, height) = page.size();
    for (kind, [x0, y0, x1, y1]) in &want {
        assert!(
            *x0 >= 0.0 && *y0 >= 0.0 && *x1 <= width && *y1 <= height,
            "{kind:?} is on the paper"
        );
        let (x, y) = ((x0 + x1) / 2.0, height - (y0 + y1) / 2.0);
        let at = pixel(&drawn, (x * scale) as u32, (y * scale) as u32);
        assert_ne!(at, (255, 255, 255), "{kind:?} at {x}, {y} is drawn");
    }
    for y in 0..drawn.height {
        for x in 0..drawn.width {
            if pixel(&drawn, x, y) == (255, 255, 255) {
                continue;
            }
            let at = [
                (f64::from(x) + 0.5) / scale,
                height - (f64::from(y) + 0.5) / scale,
            ];
            let within = |[x0, y0, x1, y1]: Bounds, by: f64| {
                at[0] > x0 - by && at[0] < x1 + by && at[1] > y0 - by && at[1] < y1 + by
            };
            // The pixel at a mark's edge has some of it.
            assert!(
                within(bleed, 0.0) || want.iter().any(|(_, mark)| within(*mark, 0.25)),
                "something is drawn at {at:?}"
            );
        }
    }
}

/// **Marks sit at the geometry computed from the boxes** (14.11.2, 14.11.3): on a page
/// with a trim box and a bleed, one with a bleed on two of its sides, one with neither
/// box, one whose crop box shows no more than what is left of it, and one that is small;
/// turned each way and in units of two points. What the marks need of paper the page
/// gets, its trim box and its bleed box are where they were and stated, and outside the
/// bleed nothing else is drawn.
#[test]
fn marks_sit_at_the_geometry_computed_from_the_boxes() {
    // Black and one spot: two squares at full tint and three lighter ones of each.
    let count = 8;
    let whole = [0.0, 0.0, 300.0, 400.0];
    let trimmed = [36.0, 36.0, 264.0, 364.0];
    for (what, trim, bleed, page) in [
        (
            "a trim box and a bleed box",
            trimmed,
            [27.0, 27.0, 273.0, 373.0],
            Press::default(),
        ),
        (
            "a bleed at the left and the top",
            trimmed,
            [27.0, 36.0, 264.0, 380.0],
            Press {
                bleed: Some([27.0, 36.0, 264.0, 380.0]),
                content: "36 36 60 40 re f /Spot cs 0.6 scn 200 300 64 73 re f",
                ..Press::default()
            },
        ),
        (
            "neither",
            whole,
            whole,
            Press {
                bleed: None,
                trim: None,
                ..Press::default()
            },
        ),
        (
            "a trim box and no bleed box",
            trimmed,
            whole,
            Press {
                bleed: None,
                ..Press::default()
            },
        ),
        (
            "a crop box that shows what is left",
            trimmed,
            [27.0, 27.0, 273.0, 373.0],
            Press {
                crop: Some(trimmed),
                ..Press::default()
            },
        ),
        (
            "a small page away from the origin",
            [-20.0, 10.0, 20.0, 40.0],
            [-20.0, 10.0, 20.0, 40.0],
            Press {
                media: [-20.0, 10.0, 20.0, 40.0],
                bleed: None,
                trim: None,
                content: "-10 15 10 10 re f /Spot cs 1 scn 5 15 10 10 re f",
                ..Press::default()
            },
        ),
    ] {
        for (turned, unit) in [(0, 1), (90, 1), (180, 2), (270, 1)] {
            let entries = format!("/Rotate {turned} /UserUnit {unit}");
            let page = Press {
                entries: &entries,
                ..page_of(&page)
            };
            let media = page.media;
            let document = page.open();
            let what = format!("{what}, turned by {turned}, in units of {unit}");
            for carrier in [MarkCarrier::Annotations, MarkCarrier::Content] {
                let marks = PrintMarks {
                    carrier,
                    ..PrintMarks::new(Tokens::new(DATE))
                };
                let (done, made) = marked(&document, &marks);
                let [page] = &done.pages[..] else {
                    panic!("{what}: one page is marked");
                };
                holds_its_marks(page, &made, trim, bleed, count);
                // What it says of the boxes is what the file has.
                let now = first(&made);
                for (said, is) in [
                    (page.media, now.media_box()),
                    (page.crop, now.crop_box()),
                    (page.bleed, now.bleed_box()),
                    (page.trim, now.trim_box()),
                ] {
                    near(bounds(said), [is.0, is.1, is.2, is.3], &what);
                }
                near(bounds(page.trim), trim, &what);
                near(bounds(page.bleed), bleed, &what);
                let holds = [0, 1].map(|low| bounds(page.media)[low] <= media[low]) == [true; 2]
                    && [2, 3].map(|high| bounds(page.media)[high] >= media[high]) == [true; 2];
                assert!(holds, "{what}: the paper is no smaller");
            }
        }
    }
}

/// The same page again.
fn page_of<'a>(page: &Press<'a>) -> Press<'a> {
    Press { ..*page }
}

/// Each mark is a printer's mark annotation of its own (12.5.6.20): printed, read-only
/// and nothing else (14.11.3), named by its kind and in words, and the colorants of a
/// colour bar listed with their spaces (Tables 362 and 363). None of them has any of the
/// page that is left once it is cut in its rectangle.
#[test]
fn each_mark_is_an_annotation_of_its_own() {
    let document = Press::default().open();
    let (done, made) = marked(&document, &PrintMarks::new(Tokens::new(DATE)));
    let page = first(&made);
    let list = page.annotations();
    assert_eq!(list.len(), done.pages[0].marks.len());
    let cos = made.cos();
    for (annotation, mark) in list.iter().zip(&done.pages[0].marks) {
        assert_eq!(annotation.kind, AnnotationKind::PrinterMark);
        let object = cos
            .get(annotation.reference.expect("an object"))
            .expect("it");
        let dict = object.as_dict().expect("a dictionary");
        let value = |key: &[u8]| cos.resolve_key(dict, cos.intern(key));
        assert_eq!(value(b"F").as_int(), Some(4 | 64));
        let named = value(b"MN").as_name().and_then(|name| cos.name_bytes(name));
        let named = String::from_utf8(named.expect("a name").to_vec()).expect("ASCII");
        let (name, words) = match mark.kind {
            PrintMark::Crop => ("CropMark", "Crop mark"),
            PrintMark::Bleed => ("BleedMark", "Bleed mark"),
            PrintMark::RegistrationTarget => ("RegistrationTarget", "Registration target"),
            PrintMark::ColorBar => ("ColorBar", "Colour bar"),
            _ => panic!("there is no information"),
        };
        assert_eq!(named, name);
        let (x0, y0, x1, y1) = annotation.rect;
        let ink = bounds(mark.rect);
        assert!(x0 <= ink[0] && y0 <= ink[1] && x1 >= ink[2] && y1 >= ink[3]);
        assert!(x1 < 27.0 || x0 > 273.0 || y1 < 27.0 || y0 > 373.0, "{name}");
        let states = value(b"AP");
        let states = states.as_dict().expect("appearances");
        let form = cos.resolve_key(states, cos.intern(b"N"));
        let form = form.as_dict().expect("a form");
        let entry = |key: &[u8]| cos.resolve_key(form, cos.intern(key));
        let style = entry(b"MarkStyle");
        assert_eq!(style.as_string().expect("a text").bytes, words.as_bytes());
    }
    assert_eq!(colorants(&made), ["Black", "Gold"]);
}

/// The plates of a page, by their names, to be read at points of it as it is shown.
struct Plates {
    drawn: tinker_pdf::Separations,
    height: f64,
}

impl Plates {
    const SCALE: f64 = 2.0;

    fn of(made: &Document) -> Plates {
        let page = first(made);
        let options = SeparationOptions {
            render: RenderOptions {
                scale: Plates::SCALE,
                ..RenderOptions::default()
            },
            ..SeparationOptions::default()
        };
        Plates {
            drawn: page.separations(&options),
            height: page.size().1,
        }
    }

    fn at(&self, [x, y]: [f64; 2]) -> Vec<(String, u8)> {
        let x = (x * Plates::SCALE) as usize;
        let y = ((self.height - y) * Plates::SCALE) as usize;
        let at = y * self.drawn.width as usize + x;
        let plates = self.drawn.plates.iter();
        let read = plates.map(|plate| {
            let name = String::from_utf8_lossy(&plate.name).into_owned();
            (name, plate.tints[at])
        });
        read.collect()
    }
}

/// **The colour bars are in the inks of the page, and the other marks in all of them**
/// (8.6.6.4): a page of black and a spot has squares of those two; one of an image in
/// ink, of a colour in cyan and magenta and of a spot that no `/Separation` has alone,
/// squares of each, and of what cyan and magenta make; a page that names a spot and draws
/// nothing in it none of it, and one that draws nothing no bar. A crop mark and a target
/// are on every plate the page has.
#[test]
fn the_bars_are_in_the_inks_of_the_page() {
    let tint = |share: f64| (share * 255.0).round() as u8;
    let trim = [36.0, 36.0, 264.0, 364.0];
    let bleed = [27.0, 27.0, 273.0, 373.0];
    for (what, content, solids) in [
        (
            "black and a spot",
            "50 50 60 40 re f /Spot cs 0.6 scn 200 300 50 50 re f",
            vec![vec!["Black"], vec!["Gold"]],
        ),
        (
            "cyan, magenta and a spot of two",
            "0.2 0.3 0 0 k 50 50 60 40 re f /Two cs 0 0.6 scn 200 300 50 50 re f",
            vec![
                vec!["Cyan"],
                vec!["Magenta"],
                vec!["Silver"],
                vec!["Cyan", "Magenta"],
            ],
        ),
        (
            "an image of three inks",
            "q 60 0 0 60 60 60 cm BI /W 1 /H 1 /CS /CMYK /BPC 8 ID \x40\x60\x20\x00 EI Q",
            vec![
                vec!["Cyan"],
                vec!["Magenta"],
                vec!["Yellow"],
                vec!["Cyan", "Magenta"],
                vec!["Magenta", "Yellow"],
                vec!["Cyan", "Yellow"],
                vec!["Cyan", "Magenta", "Yellow"],
            ],
        ),
        ("nothing", "0 g 500 500 9 9 re f", vec![]),
        // Beyond the cut: what is there is not the page's.
        ("a mark of somebody else's", "0 g 2 2 9 9 re f", vec![]),
    ] {
        let page = Press {
            content,
            ..Press::default()
        };
        let document = page.open();
        let (done, made) = marked(&document, &PrintMarks::new(Tokens::new(DATE)));
        let crop = bounds(done.pages[0].crop);
        let (trim, bleed) = (shown(trim, crop, 0, 1.0), shown(bleed, crop, 0, 1.0));
        let inks = solids.iter().filter(|solid| solid.len() == 1).count();
        let count = solids.len() + 3 * inks;
        let bars = done.pages[0].marks.iter();
        let bars = bars.filter(|mark| mark.kind == PrintMark::ColorBar).count();
        assert_eq!(bars > 0, count > 0, "{what}");
        let plates = Plates::of(&made);
        // Solid, and then three quarters, a half and a quarter of each ink.
        let lighter = solids.iter().filter(|solid| solid.len() == 1);
        let lighter = lighter.flat_map(|ink| [0.75, 0.5, 0.25].map(|share| (ink, share)));
        let want = solids.iter().map(|solid| (solid, 1.0)).chain(lighter);
        for (square, (names, share)) in squares(trim, bleed, count).iter().zip(want) {
            let at = [(square[0] + square[2]) / 2.0, (square[1] + square[3]) / 2.0];
            for (name, has) in plates.at(at) {
                let should = if names.contains(&name.as_str()) {
                    tint(share)
                } else {
                    0
                };
                assert!(has.abs_diff(should) <= 1, "{what}: {name} at {at:?}: {has}");
            }
        }
        // On every plate, the page's spots among them.
        let marks = worked_out(trim, bleed);
        for kind in [PrintMark::Crop, PrintMark::RegistrationTarget] {
            let (_, rect) = marks.iter().find(|(is, _)| *is == kind).expect("one");
            let at = [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0];
            let plates = plates.at(at);
            assert!(
                plates.iter().all(|(_, tint)| *tint > 60),
                "{what}: {plates:?}"
            );
            let names: Vec<&str> = plates.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(names[..4], ["Cyan", "Magenta", "Yellow", "Black"]);
            assert_eq!(names[4..], ["Gold", "Silver"], "every spot that it names");
        }
    }
}

/// The text of a page whose font no face at hand has the program of is in an ink all the
/// same, and what its colour is made of in light is; text that nobody sees has none.
#[test]
fn text_that_is_not_drawn_has_its_ink() {
    let text = |paint: &str| {
        let content = format!("BT /F 12 Tf {paint} 100 200 Td (Unseen) Tj ET");
        let bytes = raw_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 300 400] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font \
              << /F << /Type /Font /Subtype /TrueType /BaseFont /No-Such-Font >> >> >> >>"
                .to_vec(),
            raw_stream("", content.as_bytes()),
        ]);
        Document::open(bytes).expect("it opens")
    };
    for (paint, names) in [
        ("0 1 0 0 k", &["Magenta"][..]),
        ("0 0 0 rg", &["Black"]),
        ("1 0 0 rg 0 0 1 0 K 2 Tr", &["Magenta", "Yellow"]),
        ("0 0 1 0 K 1 Tr", &["Yellow"]),
        ("0 1 0 0 k 3 Tr", &[]),
    ] {
        let (_, made) = marked(&text(paint), &PrintMarks::new(Tokens::new(DATE)));
        assert_eq!(colorants(&made), names, "{paint}");
    }
}

/// The colorants that the colour bars of a page list, in the order of their names.
fn colorants(made: &Document) -> Vec<String> {
    let cos = made.cos();
    let mut listed = Vec::new();
    for annotation in first(made).annotations() {
        let object = cos
            .get(annotation.reference.expect("an object"))
            .expect("it");
        let states = cos.resolve_key(object.as_dict().expect("one"), cos.intern(b"AP"));
        let form = cos.resolve_key(states.as_dict().expect("one"), cos.intern(b"N"));
        let colorants = cos.resolve_key(form.as_dict().expect("a form"), cos.intern(b"Colorants"));
        let Some(colorants) = colorants.as_dict() else {
            continue;
        };
        for (name, space) in colorants.iter() {
            let space = cos.resolve(space);
            let space = space.as_array().expect("a space");
            assert_eq!(space[1].as_name(), Some(*name), "8.6.6.4: the same name");
            let name = cos.name_bytes(*name).expect("a name");
            listed.push(String::from_utf8_lossy(&name).into_owned());
        }
    }
    listed.sort();
    listed.dedup();
    listed
}

/// **The information** stands under the page from its left side, with its tokens filled,
/// on every plate, and goes on on another line where it is longer than the page is wide;
/// it is upright on a page that is turned, a character that its fonts have not is named,
/// and it is no part of what a tagged page says.
#[test]
fn the_information_stands_under_the_page() {
    let information = |text: &str| {
        Some(MarkInformation {
            text: text.to_owned(),
            style: style(),
        })
    };
    let mut tokens = Tokens::new(DATE);
    tokens.file = Some("cover.pdf".to_owned());
    let marks = PrintMarks {
        information: information("{file} {date} {page}/{pages}"),
        ..PrintMarks::new(tokens.clone())
    };
    for turned in [0, 90, 180, 270] {
        let entries = format!("/Rotate {turned}");
        let page = Press {
            entries: &entries,
            ..Press::default()
        };
        let document = page.open();
        for carrier in [MarkCarrier::Annotations, MarkCarrier::Content] {
            let marks = PrintMarks {
                carrier,
                ..marks.clone()
            };
            let (done, made) = marked(&document, &marks);
            let page = &done.pages[0];
            let text = page.marks.last().expect("a mark");
            assert_eq!(text.kind, PrintMark::PageInformation);
            let crop = bounds(page.crop);
            let [trim, bleed, text] = [page.trim, page.bleed, text.rect]
                .map(|rect| shown(bounds(rect), crop, turned, 1.0));
            // 24 characters, each half of ten points wide, and a line eight over its
            // baseline and two under it; a quarter of the marks' length under them.
            let says = "cover.pdf 2026-03-09 1/1";
            let top = bleed[1] - 9.0 - 18.0 - 4.5;
            let want = [trim[0], top - 10.0, trim[0] + 5.0 * says.len() as f64, top];
            near(text, want, "the information");
            let drawn = first(&made).render(&RenderOptions {
                scale: 2.0,
                ..RenderOptions::default()
            });
            let height = first(&made).size().1;
            let is_inked = |x: f64, y: f64| {
                pixel(&drawn, (x * 2.0) as u32, ((height - y) * 2.0) as u32) != (255, 255, 255)
            };
            // Every letter of the face is a box, a space among them.
            let is_drawn = |at: usize| {
                let x = want[0] + 5.0 * at as f64 + 2.5;
                (0..20).any(|y| is_inked(x, want[1] + f64::from(y) / 2.0))
            };
            assert!((0..says.len()).all(is_drawn), "turned by {turned}");
            let plates = Plates::of(&made).at([want[0] + 2.0, want[1] + 5.0]);
            let on = plates.iter().filter(|(_, tint)| *tint > 0).count();
            assert_eq!(on, plates.len(), "in every ink: {plates:?}");
        }
    }

    // Longer than the 228 points of the page.
    let long = PrintMarks {
        information: information("one two three four five six seven eight nine ten eleven"),
        ..marks.clone()
    };
    let document = Press::default().open();
    let (done, _) = marked(&document, &long);
    let text = done.pages[0].marks.last().expect("a mark");
    assert!((text.rect.height() - 20.0).abs() < 1e-6, "two lines");
    assert!(text.rect.width() <= 228.0);

    let missing = PrintMarks {
        information: information("\u{4e00}!"),
        ..marks.clone()
    };
    assert_eq!(marked(&document, &missing).0.missing, ['\u{4e00}']);

    // Nothing of it is the page's text.
    let tagged = pagination_support::report("a tagged page", 1, true);
    for carrier in [MarkCarrier::Annotations, MarkCarrier::Content] {
        let marks = PrintMarks {
            carrier,
            ..marks.clone()
        };
        let (_, made) = marked(&tagged, &marks);
        assert_eq!(
            first(&made).text().plain_text(),
            first(&tagged).text().plain_text()
        );
    }
}

/// A page is marked once, however often it is: what it was given before goes, and the
/// paper it was given stays. [`print_marks::remove`] takes the marks of the pages that are
/// asked for off, and nothing that is somebody else's.
#[test]
fn marks_are_put_in_the_place_of_the_ones_before_and_taken_off() {
    let own = "/Annots [<< /Type /Annot /Subtype /PrinterMark /Rect [1 1 9 9] /F 68 >>]";
    let three = [own, "", ""].map(|entries| Press {
        entries,
        ..Press::default()
    });
    let document = Press::all(&three, "");
    let mut tokens = Tokens::new(DATE);
    tokens.pages = pages(0, 1, Parity::All);
    for carrier in [MarkCarrier::Annotations, MarkCarrier::Content] {
        let marks = PrintMarks {
            carrier,
            ..PrintMarks::new(tokens.clone())
        };
        let mut editor = document.editor();
        let once = marks.add(&mut editor).expect("marked");
        assert_eq!(
            once.pages.iter().map(|page| page.page).collect::<Vec<_>>(),
            [0, 1]
        );
        let first_time = saved("marked once", &document, &editor);
        let twice = marks.add(&mut editor).expect("marked again");
        assert_eq!(once.pages[0].marks, twice.pages[0].marks);
        assert_eq!(once.pages[0].media, twice.pages[0].media);
        let again = saved("marked twice", &document, &editor);
        let looks = |made: &Document, page: u32| {
            let page = made.page(page).expect("a page");
            page.render(&RenderOptions::default()).data
        };
        assert_eq!(looks(&first_time, 0), looks(&again, 0));
        let counted = |made: &Document| made.page(1).expect("a page").annotations().len();
        assert_eq!(counted(&first_time), counted(&again));

        let gone = print_marks::remove(&mut editor, pages(1, None, Parity::All));
        assert_eq!(gone, [1]);
        let without = saved("one page unmarked", &document, &editor);
        assert_eq!(looks(&without, 0), looks(&again, 0));
        let page = without.page(1).expect("a page");
        assert!(page.annotations().is_empty());
        assert_eq!(page.trim_box(), (36.0, 36.0, 264.0, 364.0));
        let kept = without.page(0).expect("a page").annotations().len();
        assert!(kept >= 1, "somebody else's mark is there");
        assert_eq!(
            print_marks::remove(&mut editor, pages(0, None, Parity::All)),
            [0]
        );
        let none = saved("no page marked", &document, &editor);
        assert_eq!(none.page(0).expect("a page").annotations().len(), 1);
        assert!(print_marks::remove(&mut editor, pages(0, None, Parity::All)).is_empty());
    }
}

/// What a page draws outside the crop box it had, and is no bleed, was not shown and is
/// not now that the paper is larger; what is bled is; and a page that has room for its
/// marks keeps its boxes and its content.
#[test]
fn what_was_not_shown_is_not_shown_on_the_new_paper() {
    let trim = [36.0, 36.0, 264.0, 364.0];
    let page = Press {
        crop: Some(trim),
        // Within the bleed at the left, and past it at the right.
        content: "27 100 9 9 re f 280 100 9 9 re f",
        ..Press::default()
    };
    let document = page.open();
    let (done, made) = marked(&document, &PrintMarks::new(Tokens::new(DATE)));
    let page = first(&made);
    let drawn = page.render(&RenderOptions::default());
    let crop = bounds(done.pages[0].crop);
    let at = |x: f64, y: f64| {
        let [x, y, ..] = shown([x, y, x, y], crop, 0, 1.0);
        pixel(&drawn, x as u32, (page.size().1 - y) as u32)
    };
    assert_eq!(at(31.5, 104.5), (0, 0, 0), "the bleed is seen");
    assert_eq!(at(284.5, 104.5), (255, 255, 255), "what is past it is not");

    let roomy = Press {
        media: [0.0, 0.0, 400.0, 500.0],
        trim: Some([86.0, 86.0, 314.0, 414.0]),
        bleed: Some([80.0, 80.0, 320.0, 420.0]),
        content: "90 90 60 40 re f",
        ..Press::default()
    };
    let document = roomy.open();
    let mut editor = document.editor();
    PrintMarks::new(Tokens::new(DATE))
        .add(&mut editor)
        .expect("marked");
    let page = editor.page_ref(0).expect("a page");
    let now = editor.get(page).expect("it is read");
    let had = document.cos().get(page).expect("it is read");
    let (now, had) = (now.as_dict().expect("one"), had.as_dict().expect("one"));
    let annots = editor.intern(b"Annots");
    let others = now.iter().filter(|(key, _)| *key != annots);
    assert!(others.eq(had.iter()), "its annotations are all that is new");
}

/// Pages that are alike share the forms of their marks, a page that the document has at
/// two places is marked at the one that is asked for, and a page of PDF/X that has an art
/// box in place of a trim box is marked round that and given no trim box.
#[test]
fn pages_share_marks_and_keep_the_box_they_have() {
    let four = [(); 4].map(|()| Press::default());
    let document = Press::all(&four, "");
    let mut editor = document.editor();
    let marks = PrintMarks::new(Tokens::new(DATE));
    marks.add(&mut editor).expect("marked");
    let made = saved("four pages marked", &document, &editor);
    let forms = |page: u32| -> Vec<Object> {
        let page = made.page(page).expect("a page").annotations();
        let of = page.iter().map(|annotation| {
            let object = made
                .cos()
                .get(annotation.reference.expect("one"))
                .expect("it");
            let states = object.as_dict().expect("one").get(made.cos().intern(b"AP"));
            states.cloned().expect("appearances")
        });
        of.collect()
    };
    assert_eq!(forms(0), forms(3));

    // One page at two places.
    let document = Document::open(raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 3 0 R] /MediaBox [0 0 300 400] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        raw_stream("", b"10 10 20 20 re f"),
    ]))
    .expect("it opens");
    let mut second = marks.clone();
    second.tokens.pages = pages(1, None, Parity::All);
    let (_, made) = marked(&document, &second);
    let counts = [0, 1].map(|page| {
        let page = made.page(page).expect("a page");
        page.annotations().len()
    });
    assert!(counts[0] == 0 && counts[1] > 8, "{counts:?}");

    let art = Some([40.0, 40.0, 260.0, 360.0]);
    let page = || Press {
        trim: None,
        bleed: None,
        art,
        ..Press::default()
    };
    let claims = "/GTS_PDFXVersion (PDF/X-1a:2003) /GTS_PDFXConformance (PDF/X-1a:2003)";
    for (info, trim) in [
        (claims, [40.0, 40.0, 260.0, 360.0]),
        ("", [0.0, 0.0, 300.0, 400.0]),
    ] {
        let document = Press::all(&[page()], info);
        let mut editor = document.editor();
        let done = marks.add(&mut editor).expect("marked");
        near(bounds(done.pages[0].trim), trim, "what the marks are round");
        let page = editor.get(editor.page_ref(0).expect("a page")).expect("it");
        let stated = page.as_dict().expect("one").get(editor.intern(b"TrimBox"));
        assert_eq!(stated.is_some(), info.is_empty());
    }
}

/// What a document claims to be it is with its marks too: in an archival one lines and
/// targets are in every ink, whose look is grey where the document gives ink no meaning,
/// and colour bars are refused there and drawn where it does; and marks are in no element
/// of an accessible one.
#[test]
fn marks_keep_what_the_document_claims() {
    let archival = |part: ArchivalPart, space: DeviceSpace| {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part,
            level: (part != ArchivalPart::Four).then_some(ArchivalLevel::B),
            destination_profile: match space {
                DeviceSpace::Cmyk => pdfa_support::cmyk_like(),
                _ => pdfa_support::srgb_like(),
            },
            destination_space: space,
            output_condition: "Custom".to_owned(),
            language: None,
        });
        builder.add_page(300.0, 400.0, |page| {
            page.fill_rect(9.0, 9.0, 90.0, 90.0, 0.5);
        });
        let made = builder.finish_archival().expect("nothing is refused");
        Document::open(made).expect("it opens")
    };
    for part in [
        ArchivalPart::One,
        ArchivalPart::Two,
        ArchivalPart::Three,
        ArchivalPart::Four,
    ] {
        for space in [DeviceSpace::Cmyk, DeviceSpace::Rgb] {
            let document = archival(part, space);
            for carrier in [MarkCarrier::Annotations, MarkCarrier::Content] {
                let marks = PrintMarks {
                    carrier,
                    information: Some(MarkInformation {
                        text: "{date}".to_owned(),
                        style: style(),
                    }),
                    ..PrintMarks::new(Tokens::new(DATE))
                };
                let marks = match space {
                    DeviceSpace::Cmyk => marks,
                    _ => {
                        let mut editor = document.editor();
                        let refused = marks.add(&mut editor).expect_err("no ink is there");
                        assert!(!editor.is_dirty());
                        let space = DeviceSpace::Cmyk;
                        let refusal = ArchivalRefusal::DeviceColour { space };
                        assert!(
                            matches!(&refused, PrintMarksError::Refused(all) if *all == [refusal]),
                            "{refused}"
                        );
                        PrintMarks {
                            color_bars: false,
                            ..marks
                        }
                    }
                };
                let (_, made) = marked(&document, &marks);
                let findings = made.validate_pdfa().findings;
                assert!(findings.is_empty(), "{part:?} {space:?}: {findings:?}");
            }
        }
    }
}

/// A setting that is no number to draw by, a style no text can be set in and a token that
/// stands for nothing are refused, each by its name, and nothing is changed; and for pages
/// the document does not have there is nothing to do.
#[test]
fn what_cannot_be_drawn_is_refused() {
    let document = Press::default().open();
    let marks = || PrintMarks::new(Tokens::new(DATE));
    let text = |text: &str, size: f64| {
        let mut style = style();
        style.size = size;
        Some(MarkInformation {
            text: text.to_owned(),
            style,
        })
    };
    let refused = |marks: PrintMarks| {
        let mut editor = document.editor();
        let refused = marks.add(&mut editor).expect_err("it is refused");
        assert!(!editor.is_dirty(), "nothing is changed");
        refused
    };
    for value in [-1.0, f64::NAN, f64::INFINITY] {
        for (name, marks) in [
            (
                "offset",
                PrintMarks {
                    offset: value,
                    ..marks()
                },
            ),
            (
                "length",
                PrintMarks {
                    length: value,
                    ..marks()
                },
            ),
            (
                "weight",
                PrintMarks {
                    weight: value,
                    ..marks()
                },
            ),
        ] {
            let refused = refused(marks);
            assert!(matches!(refused, PrintMarksError::Setting(which) if which == name));
        }
    }
    for size in [0.0, f64::NAN] {
        let marks = PrintMarks {
            information: text("x", size),
            ..marks()
        };
        assert!(matches!(refused(marks), PrintMarksError::Style));
    }
    let unknown = refused(PrintMarks {
        information: text("{none}", 9.0),
        ..marks()
    });
    let problem = TokenProblem::Unknown("none".to_owned());
    assert!(matches!(unknown, PrintMarksError::Token(error) if error.problem == problem));

    let mut nowhere = marks();
    nowhere.tokens.pages = pages(7, None, Parity::All);
    let mut editor = document.editor();
    let done = nowhere.add(&mut editor).expect("nothing to do");
    assert!(done.pages.is_empty() && !editor.is_dirty());
}

/// A turned page of two inks and a spot is marked, by annotations and in its content, with
/// a line of information, and saved: the bytes of the two files and their pixels are held
/// to one hash on every target. The curves of the targets and what a page's plates have
/// are arithmetic that nothing else here is made of.
#[test]
fn a_page_with_a_printer_s_marks_is_the_same_on_every_target() {
    let page = Press {
        entries: "/Rotate 90",
        content: "0.6 0 0 0.1 k 27 27 246 100 re f /Two cs 0.2 1 scn 200 250 60 90 re f",
        ..Press::default()
    };
    let document = page.open();
    let mut hashed = Vec::new();
    for carrier in [MarkCarrier::Annotations, MarkCarrier::Content] {
        let marks = PrintMarks {
            carrier,
            information: Some(MarkInformation {
                text: "{date:D.M.YYYY} {label}".to_owned(),
                style: style(),
            }),
            ..PrintMarks::new(Tokens::new(DATE))
        };
        let (done, made) = marked(&document, &marks);
        assert!(done.pages[0].marks.len() > 20 && done.missing.is_empty());
        hashed.extend_from_slice(made.cos().bytes());
        let drawn = first(&made).render(&printed(2.0, None));
        assert!(inked(&drawn) > 50_000, "the page is drawn");
        hashed.extend_from_slice(&drawn.data);
    }
    let hash: String = tinker_pdf_crypto::sha2::sha256(&hashed)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hash, MARKED_PAGE,
        "two targets that differ are a determinism bug, and no hash is to be changed for it"
    );
}

const MARKED_PAGE: &str = "e2ab0cbbb32c6ae5241f48c5f129616463ce7bcb5836be48288e5cb304023faa";
