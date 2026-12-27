//! What a page has for a press and nothing else has: the least width of a line
//! in a print render (FO-22.2, `docs/features/rendering.md`, "Hairlines").
//!
//! The hairlines are held to **twins**. A page is written twice by one
//! function that is told how wide each pen and each rule is: once as a producer
//! writes it, with lines too thin for a press, and once with every line at the
//! minimum. The first drawn with the fix-up has to be the second drawn without
//! it, byte for byte, so nothing here says what a line looks like, and what the
//! engine draws of a line stated at the minimum is what other files hold.

use tinker_pdf::{
    Bitmap, CommandStream, Document, Hairlines, Page, PixelFormat, PixelRegion, RenderOptions,
    Screening, SeparationOptions, Usage,
};

mod render_support;
mod written_support;

use render_support::{curvy_font_objects, pixel, raw_pdf, raw_stream};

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
