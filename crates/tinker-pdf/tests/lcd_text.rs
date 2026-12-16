//! LCD sub-pixel text (RC-10, `docs/design/lcd-text.md`): text drawn a stripe
//! at a time for a liquid-crystal panel.
//!
//! Every expectation here is computed in the test from the glyph outlines it
//! places itself. A glyph's outline is read from `render_support`'s synthetic
//! face and taken to em units as the facade takes it; a glyph drawn from its
//! mask is placed as P-06 places one — its em-to-device 2x2 quantised to
//! 1/256 of a pixel an em and its origin's phase to a sixteenth of a pixel,
//! drawn in its own frame and moved by a whole pixel — and a glyph too large
//! for a mask is drawn where it stands. The stripes are `fill` of the placed
//! outline mapped three times across, filtered by the design's taps,
//! `[1, 2, 3, 2, 1]` over nine, and read in the panel's order; grey text is
//! `fill` of the same outline. Each glyph stands alone on the page, so a
//! pixel is white less the coverage of the one glyph over it.

mod render_support;
mod written_support;

use render_support::curvy_font;
use tinker_pdf::{
    CacheLimits, Document, DocumentBuilder, OpenOptions, PixelFormat, RenderOptions, SubpixelOrder,
};
use tinker_pdf_font::{glyf, Outline, Segment, Sfnt};
use tinker_pdf_raster::{fill, FillRule, Path, Transform};

/// The page's size, in points.
const PAGE: (f64, f64) = (400.0, 300.0);

/// The flattening tolerance a page that sets no flatness draws at, in device
/// pixels (10.7.2).
const TOLERANCE: f64 = 0.2;

/// The most pixels a glyph's mask holds; a larger glyph is drawn as a path.
const MAX_MASK_PIXELS: u64 = 1 << 16;

/// Each glyph the page shows — a character of the face's six shapes, its
/// size, and the point its origin stands at — each in a text object of its
/// own. The positions are multiples of 1/32 of a point, so the page's
/// transform at 1x, 1.5x and 3x takes each to a number it holds exactly, and
/// they fall at many phases of a pixel. The last glyph is large enough to be
/// drawn as a path at 3x and from its mask below it.
const GLYPHS: &[(char, f64, f64, f64)] = &[
    ('!', 14.0, 20.0, 250.0),
    ('"', 14.0, 60.15625, 250.0),
    ('#', 14.0, 100.3125, 250.25),
    ('$', 14.0, 140.46875, 250.5),
    ('%', 14.0, 180.625, 250.75),
    ('&', 14.0, 220.78125, 249.96875),
    ('!', 9.5, 20.09375, 205.40625),
    ('"', 9.5, 50.5, 205.0),
    ('#', 9.5, 80.21875, 204.875),
    ('$', 9.5, 110.6875, 205.125),
    ('%', 9.5, 140.34375, 205.59375),
    ('&', 9.5, 170.90625, 205.03125),
    ('$', 230.0, 150.03125, 20.4375),
];

/// The page [`GLYPHS`] draws, in black, in the synthetic face embedded whole.
fn lcd_page() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(
        builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()),
        "the synthetic face parses as a TrueType program"
    );
    builder.add_page(PAGE.0, PAGE.1, |page| {
        for &(ch, size, x, y) in GLYPHS {
            page.text(b"F0", size, x, y, &ch.to_string());
        }
    });
    let bytes = builder.finish();
    written_support::authored("the LCD text page", &bytes);
    bytes
}

/// `ch`'s outline in em units, as the facade hands it to the renderer: the
/// face's outline in font units, each coordinate times `1 / 1000`. The face
/// gives `!` the first of its six shapes and each character after it the
/// next.
fn em_outline(ch: char) -> Outline {
    let face = curvy_font();
    let sfnt = Sfnt::parse(&face).expect("the face parses");
    let glyph = u16::try_from(u32::from(ch) - 0x20).expect("one of the six shapes");
    let outline = glyf::outline(&sfnt, glyph).expect("an outline");
    let factor = 1.0 / f64::from(sfnt.units_per_em.max(1));
    let s = |v: f64| v * factor;
    Outline {
        segments: outline
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo { x, y } => Segment::MoveTo { x: s(x), y: s(y) },
                Segment::LineTo { x, y } => Segment::LineTo { x: s(x), y: s(y) },
                Segment::QuadTo { cx, cy, x, y } => Segment::QuadTo {
                    cx: s(cx),
                    cy: s(cy),
                    x: s(x),
                    y: s(y),
                },
                Segment::CurveTo {
                    c1x,
                    c1y,
                    c2x,
                    c2y,
                    x,
                    y,
                } => Segment::CurveTo {
                    c1x: s(c1x),
                    c1y: s(c1y),
                    c2x: s(c2x),
                    c2y: s(c2y),
                    x: s(x),
                    y: s(y),
                },
                Segment::Close => Segment::Close,
            })
            .collect(),
    }
}

/// `outline` under the map `(a, b, c, d, e, f)`, each point `(a·x + c·y + e,
/// b·x + d·y + f)`.
fn placed(outline: &Outline, [a, b, c, d, e, f]: [f64; 6]) -> Path {
    let map = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
    let mut path = Path::new();
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => {
                let (x, y) = map(x, y);
                path.move_to(x, y);
            }
            Segment::LineTo { x, y } => {
                let (x, y) = map(x, y);
                path.line_to(x, y);
            }
            Segment::QuadTo { cx, cy, x, y } => {
                let (cx, cy) = map(cx, cy);
                let (x, y) = map(x, y);
                path.quad_to(cx, cy, x, y);
            }
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => {
                let (c1x, c1y) = map(c1x, c1y);
                let (c2x, c2y) = map(c2x, c2y);
                let (x, y) = map(x, y);
                path.curve_to(c1x, c1y, c2x, c2y, x, y);
            }
            Segment::Close => path.close(),
        }
    }
    path
}

/// A glyph's outline where the renderer fills it, and the pixel the frame it
/// is filled in is moved by onto the page: from a mask, its own frame under
/// the quantised 2x2 and phase, moved by its origin's whole pixel; as a path,
/// the page's frame, moved by nothing.
struct Drawn {
    path: Path,
    moved: (i64, i64),
    /// The pixels the fill covers in the frame it is filled in, `(left, top,
    /// width, height)`: the outline's bounds rounded out with a pixel on every
    /// side, which hold the pixel either side the stripes' filter reaches.
    region: (i64, i64, i64, i64),
}

/// How the renderer draws glyph `(ch, size, x, y)` on the page at `scale`.
fn drawn(ch: char, size: f64, x: f64, y: f64, scale: f64) -> Drawn {
    let outline = em_outline(ch);
    // The glyph's em square to device pixels: its size, its origin, and the
    // page's frame, which flips `y` about the page's height. Every number
    // here is held exactly.
    let (a, d, e, f) = (size * scale, -size * scale, x * scale, (PAGE.1 - y) * scale);
    // P-06's placement: the 2x2 to 1/256 of a pixel an em, the origin to its
    // whole pixel and the nearest sixteenth.
    let step = |v: f64| f64::from((v * 256.0).round() as i32) / 256.0;
    let phase = |v: f64| {
        let whole = v.floor();
        let steps = ((v - whole) * 16.0).round();
        if steps >= 16.0 {
            (whole as i64 + 1, 0.0)
        } else {
            (whole as i64, steps / 16.0)
        }
    };
    let (left, fx) = phase(e);
    let (top, fy) = phase(f);
    let local = placed(&outline, [step(a), 0.0, 0.0, step(d), fx, fy]);
    let region = |path: &Path| {
        let (x0, y0, x1, y1) = path.bounds().expect("the shape has points");
        let left = x0.floor() as i64 - 1;
        let top = y0.floor() as i64 - 1;
        (
            left,
            top,
            x1.ceil() as i64 + 1 - left,
            y1.ceil() as i64 + 1 - top,
        )
    };
    let mask = region(&local);
    if (mask.2 * mask.3) as u64 <= MAX_MASK_PIXELS {
        return Drawn {
            path: local,
            moved: (left, top),
            region: mask,
        };
    }
    let page = placed(&outline, [a, 0.0, 0.0, d, e, f]);
    let region = region(&page);
    Drawn {
        path: page,
        moved: (0, 0),
        region,
    }
}

/// The three coverages of each pixel of `drawn`'s region, red, green and
/// blue, in `order`: the outline mapped three times across, filled by `fill`
/// over the region's stripes and two either side, and each stripe filtered
/// by `[1, 2, 3, 2, 1]` over nine, rounded.
fn stripes(drawn: &Drawn, order: SubpixelOrder) -> Vec<[u8; 3]> {
    let (left, top, width, height) = drawn.region;
    let across = drawn.path.mapped(&Transform {
        a: 3.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    });
    let first = 3 * (left - 1);
    let count = 3 * (width + 2);
    let filled = fill(
        &across,
        FillRule::NonZero,
        i32::try_from(first).expect("on the page"),
        i32::try_from(top).expect("on the page"),
        u32::try_from(count).expect("a few stripes"),
        u32::try_from(height).expect("a few rows"),
        TOLERANCE,
        None,
    );
    let mut out = Vec::new();
    for row in 0..height {
        let line = &filled.data[(row * count) as usize..((row + 1) * count) as usize];
        let at = |k: i64| u32::from(line[(k - first) as usize]);
        let filter = |k: i64| {
            let sum = at(k - 2) + 2 * at(k - 1) + 3 * at(k) + 2 * at(k + 1) + at(k + 2);
            u8::try_from((sum + 4) / 9).expect("a byte")
        };
        for p in left..left + width {
            let (r, g, b) = (filter(3 * p), filter(3 * p + 1), filter(3 * p + 2));
            out.push(match order {
                SubpixelOrder::Rgb => [r, g, b],
                SubpixelOrder::Bgr => [b, g, r],
            });
        }
    }
    out
}

/// The coverage of each pixel of `drawn`'s region in grey: `fill` of the
/// outline there.
fn grey(drawn: &Drawn) -> Vec<[u8; 3]> {
    let (left, top, width, height) = drawn.region;
    let filled = fill(
        &drawn.path,
        FillRule::NonZero,
        i32::try_from(left).expect("on the page"),
        i32::try_from(top).expect("on the page"),
        u32::try_from(width).expect("a few columns"),
        u32::try_from(height).expect("a few rows"),
        TOLERANCE,
        None,
    );
    filled.data.iter().map(|&c| [c; 3]).collect()
}

/// The page at `scale` as the test works it out: white, less each glyph's
/// coverage in each channel, `coverage` giving a glyph's region's coverages.
/// Black at full alpha over white leaves `255 − c` in each channel. No two
/// glyphs cover one pixel.
fn expected(scale: f64, coverage: &dyn Fn(&Drawn) -> Vec<[u8; 3]>) -> (u32, u32, Vec<u8>) {
    let width = (PAGE.0 * scale) as u32;
    let height = (PAGE.1 * scale) as u32;
    let mut page = vec![255u8; (width * height * 3) as usize];
    let mut covered = vec![false; (width * height) as usize];
    for &(ch, size, x, y) in GLYPHS {
        let drawn = drawn(ch, size, x, y, scale);
        let (left, top, region_width, _) = drawn.region;
        for (i, three) in coverage(&drawn).into_iter().enumerate() {
            if three == [0; 3] {
                continue;
            }
            let i = i as i64;
            let px = drawn.moved.0 + left + i % region_width;
            let py = drawn.moved.1 + top + i / region_width;
            assert!(
                (0..i64::from(width)).contains(&px) && (0..i64::from(height)).contains(&py),
                "{ch} at {size} stands inside the page at {scale}x"
            );
            let at = (py as usize) * (width as usize) + px as usize;
            assert!(!covered[at], "two glyphs cover ({px}, {py}) at {scale}x");
            covered[at] = true;
            for (slot, c) in page[at * 3..at * 3 + 3].iter_mut().zip(three) {
                *slot = 255 - c;
            }
        }
    }
    (width, height, page)
}

/// The page rendered at `scale` with `subpixel`.
fn rendered(
    document: &Document,
    scale: f64,
    subpixel: Option<SubpixelOrder>,
) -> tinker_pdf::Bitmap {
    let bitmap = document.page(0).expect("a page").render(&RenderOptions {
        scale,
        subpixel,
        ..RenderOptions::default()
    });
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    assert_eq!(bitmap.format, PixelFormat::Rgb8);
    bitmap
}

/// The first pixel two pages disagree at, named.
#[track_caller]
fn same_pixels(
    bitmap: &tinker_pdf::Bitmap,
    (width, height, page): &(u32, u32, Vec<u8>),
    what: &str,
) {
    assert_eq!((bitmap.width, bitmap.height), (*width, *height), "{what}");
    assert_eq!(bitmap.stride, *width as usize * 3, "{what}");
    if let Some(at) = bitmap.data.iter().zip(page).position(|(a, b)| a != b) {
        let pixel = at / 3;
        panic!(
            "{what}: pixel ({}, {}) channel {} is {} where the outlines give {}",
            pixel % *width as usize,
            pixel / *width as usize,
            at % 3,
            bitmap.data[at],
            page[at]
        );
    }
}

/// **Stripe coverage is three-times-horizontal coverage filtered** (RC-10.4):
/// the page of the synthetic face at 1x, 1.5x and 3x, in RGB and BGR stripes,
/// has each channel's coverage equal to the glyph outlines the test places,
/// filled by `fill` at three times the horizontal resolution and filtered
/// here — glyphs drawn from their masks at every phase the page puts them at,
/// and the large glyph as a path at 3x — and with the order off every byte is
/// the grey fill of the same outlines, as text has always been drawn. The two
/// orders part, and each parts from grey.
#[test]
fn stripe_coverage_equals_three_times_horizontal_coverage_filtered() {
    let document = Document::open(lcd_page()).expect("it opens");
    let mut path_route = false;
    for scale in [1.0f64, 1.5, 3.0] {
        path_route |= GLYPHS
            .iter()
            .any(|&(ch, size, x, y)| drawn(ch, size, x, y, scale).moved == (0, 0));
        let off = rendered(&document, scale, None);
        same_pixels(&off, &expected(scale, &grey), &format!("grey at {scale}x"));
        let mut orders = Vec::new();
        for order in [SubpixelOrder::Rgb, SubpixelOrder::Bgr] {
            let striped = rendered(&document, scale, Some(order));
            same_pixels(
                &striped,
                &expected(scale, &|drawn| stripes(drawn, order)),
                &format!("{order:?} stripes at {scale}x"),
            );
            assert_ne!(striped.data, off.data, "{order:?} at {scale}x draws grey");
            orders.push(striped.data);
        }
        assert_ne!(orders[0], orders[1], "the two orders agree at {scale}x");
    }
    assert!(
        path_route,
        "the large glyph is drawn as a path at some scale"
    );
}

/// **A document that keeps its glyph masks keeps each order's apart**
/// (P-16.7): under a budget roomy enough for every mask, grey, RGB and BGR
/// renders in turn, and each again, draw the pixels the same render of the
/// document without a budget draws; the second round rasterises no mask, its
/// own order's being kept; and the first round rasterises a mask for every
/// glyph in each order, none found in another's.
#[test]
fn a_document_keeps_its_stripe_masks_apart_from_its_grey_ones() {
    let bytes = lcd_page();
    let plain = Document::open(bytes.clone()).expect("it opens");
    let kept = Document::open_with(
        bytes,
        &OpenOptions::default().with_cache_limits(CacheLimits::new(64 << 20)),
    )
    .expect("it opens");
    let orders = [None, Some(SubpixelOrder::Rgb), Some(SubpixelOrder::Bgr)];
    let render = |document: &Document, subpixel| {
        document.page(0).expect("a page").render(&RenderOptions {
            scale: 1.5,
            subpixel,
            stats: true,
            ..RenderOptions::default()
        })
    };
    for round in 0..2 {
        for subpixel in orders {
            let alone = render(&plain, subpixel);
            let bitmap = render(&kept, subpixel);
            assert!(
                bitmap.data == alone.data,
                "{subpixel:?}, round {round}: the kept masks draw another page"
            );
            let stats = bitmap.stats.expect("counted");
            let masks = GLYPHS.len() as u64;
            assert_eq!(
                (stats.glyph_masks_rasterised, stats.glyph_mask_hits),
                if round == 0 { (masks, 0) } else { (0, masks) },
                "{subpixel:?}, round {round}: {stats:?}"
            );
        }
    }
}

/// The text contrast curve at `level`, as the design writes it:
/// `T_L(c) = c + (L·c·(255 − c) + 1020) / 2040`, in integers.
fn curve(level: u8, c: u8) -> u8 {
    let (level, c) = (u32::from(level), u32::from(c));
    u8::try_from(c + (level * c * (255 - c) + 1020) / 2040).expect("a byte")
}

/// The page rendered at `scale` with `subpixel` and the text contrast
/// `level`.
fn contrasted(
    document: &Document,
    scale: f64,
    subpixel: Option<SubpixelOrder>,
    level: u8,
) -> tinker_pdf::Bitmap {
    let bitmap = document.page(0).expect("a page").render(&RenderOptions {
        scale,
        subpixel,
        text_contrast: level,
        ..RenderOptions::default()
    });
    assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
    bitmap
}

/// One glyph cut by a clip whose edge runs through it at a fraction of a
/// pixel at every scale here.
fn clipped_page() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    builder.add_page(PAGE.0, PAGE.1, |page| {
        page.raw(b"q 0 0 28.3125 300 re W n\n");
        page.text(b"F0", 40.0, 20.0, 250.0, "!");
        page.raw(b"Q\n");
    });
    let bytes = builder.finish();
    written_support::authored("the clipped LCD text page", &bytes);
    bytes
}

/// **Contrast maps each glyph coverage through its curve** (RC-10.5): on the
/// page of the synthetic face at 1x and 3x — every glyph from its mask, and
/// at 3x the large one as a path — at levels 2, 5 and 8, every byte of the
/// render is white less the curve of the coverage the render without
/// contrast gives it, in grey and in both stripe orders, and the default
/// level is that render. The curve comes before the clip: a glyph a clip
/// cuts is white less the clip times the curve of its coverage, its coverage
/// and the clip's computed here from the outline and the rectangle. And
/// fills, strokes, images and a shading move no byte at any level.
#[test]
fn contrast_maps_each_glyph_coverage_through_its_curve() {
    let document = Document::open(lcd_page()).expect("it opens");
    for scale in [1.0f64, 3.0] {
        for subpixel in [None, Some(SubpixelOrder::Rgb), Some(SubpixelOrder::Bgr)] {
            let plain = rendered(&document, scale, subpixel);
            assert!(
                contrasted(&document, scale, subpixel, 0).data == plain.data,
                "the default level moves a byte"
            );
            for level in [2u8, 5, 8] {
                let dark = contrasted(&document, scale, subpixel, level);
                let what = format!("level {level}, {subpixel:?} at {scale}x");
                if let Some(at) = dark
                    .data
                    .iter()
                    .zip(&plain.data)
                    .position(|(&d, &p)| d != 255 - curve(level, 255 - p))
                {
                    panic!(
                        "{what}: byte {at} is {} where the curve of {} gives {}",
                        dark.data[at],
                        255 - plain.data[at],
                        255 - curve(level, 255 - plain.data[at])
                    );
                }
                assert!(dark.data != plain.data, "{what}: nothing darkened");
            }
        }
    }

    // The clip multiplies into the curve's coverage.
    let clipped = Document::open(clipped_page()).expect("it opens");
    let product = |a: u8, b: u8| ((u32::from(a) * u32::from(b) + 127) / 255) as u8;
    for scale in [1.0f64, 1.5] {
        let (width, height) = ((PAGE.0 * scale) as u32, (PAGE.1 * scale) as u32);
        let mut rect = Path::new();
        rect.rect(0.0, 0.0, 28.3125 * scale, PAGE.1 * scale);
        let clip = fill(
            &rect,
            FillRule::NonZero,
            0,
            0,
            width,
            height,
            TOLERANCE,
            None,
        );
        let glyph = drawn('!', 40.0, 20.0, 250.0, scale);
        assert_ne!(glyph.moved, (0, 0), "drawn from its mask");
        for subpixel in [None, Some(SubpixelOrder::Rgb), Some(SubpixelOrder::Bgr)] {
            let coverage = match subpixel {
                None => grey(&glyph),
                Some(order) => stripes(&glyph, order),
            };
            let level = 8;
            let mut want = vec![255u8; (width * height * 3) as usize];
            let mut other_order = false;
            let (left, top, region_width, _) = glyph.region;
            for (i, three) in coverage.into_iter().enumerate() {
                let i = i as i64;
                let x = glyph.moved.0 + left + i % region_width;
                let y = glyph.moved.1 + top + i / region_width;
                let k = clip.data[(y * i64::from(width) + x) as usize];
                let at = ((y * i64::from(width) + x) * 3) as usize;
                for (slot, c) in want[at..at + 3].iter_mut().zip(three) {
                    *slot = 255 - product(curve(level, c), k);
                    other_order |= *slot != 255 - curve(level, product(c, k));
                }
            }
            let what = format!("the clipped glyph, {subpixel:?} at {scale}x");
            let dark = contrasted(&clipped, scale, subpixel, level);
            same_pixels(&dark, &(width, height, want), &what);
            assert!(
                other_order,
                "{what}: the order of the curve and the clip shows"
            );
        }
    }

    for (name, bytes) in [
        ("pen", render_support::pen_page()),
        ("image", render_support::image_page()),
        ("blend grid", render_support::blend_grid_page()),
        ("axial", render_support::axial_page()),
    ] {
        let document = Document::open(bytes).expect("it opens");
        let page = document.page(0).expect("a page");
        let plain = page.render(&RenderOptions::default());
        assert!(render_support::ink(&plain) > 0, "{name} draws");
        for level in [2u8, 5, 8] {
            let dark = page.render(&RenderOptions {
                text_contrast: level,
                ..RenderOptions::default()
            });
            assert!(
                dark.data == plain.data,
                "{name} at level {level} moved a byte"
            );
        }
    }
}

// ---- LCD text's fingerprints (RC-10.6) ---------------------------------------

/// The fingerprint page: two lines of the synthetic face set by their own
/// advances, the second half a point over so its glyphs fall at other phases,
/// and one glyph large enough to be drawn as a path at 1.5x.
fn fingerprint_page() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.set_subset_fonts(false);
    assert!(builder.add_embedded_font(b"F0", b"Curvy", &curvy_font()));
    builder.add_page(PAGE.0, PAGE.1, |page| {
        page.text(b"F0", 14.0, 10.0, 270.0, "Determinism, and the");
        page.text(b"F0", 9.0, 10.5, 250.0, "quick brown fox jumps 0123456789");
        page.text(b"F0", 300.0, 40.25, 20.5, "&");
    });
    let bytes = builder.finish();
    written_support::authored("the LCD fingerprint page", &bytes);
    bytes
}

/// The fingerprint page at 1.5x in each stripe order at the default contrast
/// and at level 4. A pair of targets that disagree is a determinism bug, never
/// a table to update.
const LCD_TEXT: [(&str, &str); 4] = [
    (
        "Rgb, level 0",
        "f0e175fbd184804fb004528df951b2061b40c5081105432796ebb8d7ede2490c",
    ),
    (
        "Bgr, level 0",
        "c9a6effa14cd97898d6e2fc1443989a5f5a2302acbb1fb876405132171208a87",
    ),
    (
        "Rgb, level 4",
        "c9caf7c1711507cff094a50363d787db72cf2521eff67bdb40bf25c86d1d9219",
    ),
    (
        "Bgr, level 4",
        "7239f4e10cc803cc77882c17c557f7794975363b33c73cb7e924414276277adb",
    ),
];

/// The SHA-256 of a render's width and height, big-endian, and its bytes, as
/// `determinism.rs` hashes a render.
fn render_fingerprint(bitmap: &tinker_pdf::Bitmap) -> String {
    let mut input = Vec::with_capacity(bitmap.data.len() + 8);
    input.extend_from_slice(&bitmap.width.to_be_bytes());
    input.extend_from_slice(&bitmap.height.to_be_bytes());
    input.extend_from_slice(&bitmap.data);
    tinker_pdf_crypto::sha2::sha256(&input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// **LCD text is stable across targets** (RC-10.6; ruling 4): the
/// fingerprint page — two lines of the synthetic face and a glyph drawn as a
/// path — rendered at 1.5x in RGB and in BGR stripes, at the default contrast
/// and at level 4, hashes to its pinned fingerprint on every target. Each
/// render draws with no warning and holds pixels whose three channels part,
/// so its text is in stripes; the face and every byte of the page are
/// written here, so one table serves both builds and nothing is read at run
/// time.
#[test]
fn lcd_text_is_stable_across_targets() {
    let document = Document::open(fingerprint_page()).expect("it opens");
    let page = document.page(0).expect("a page");
    let mut wrong = Vec::new();
    for level in [0u8, 4] {
        for order in [SubpixelOrder::Rgb, SubpixelOrder::Bgr] {
            let name = format!("{order:?}, level {level}");
            let bitmap = page.render(&RenderOptions {
                scale: 1.5,
                subpixel: Some(order),
                text_contrast: level,
                ..RenderOptions::default()
            });
            assert!(bitmap.warnings.is_empty(), "{name}: {:?}", bitmap.warnings);
            let parted = bitmap
                .data
                .chunks_exact(3)
                .filter(|pixel| pixel[0] != pixel[2])
                .count();
            assert!(parted > 500, "{name}: {parted} pixels in stripes");
            let actual = render_fingerprint(&bitmap);
            let want = LCD_TEXT
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, hash)| *hash)
                .unwrap_or_default();
            if actual != want {
                wrong.push(format!("    (\"{name}\", \"{actual}\"),"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "LCD text does not hash to its fingerprint. If two targets disagree, this is a \
         determinism bug: find the arithmetic that is not target-stable, do not update the \
         table. If the drawing changed on purpose, paste these in:\n\n{}\n",
        wrong.join("\n")
    );
}
