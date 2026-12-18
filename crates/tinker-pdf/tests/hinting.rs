//! Hinting (FT-04b.11, `docs/design/hinting.md`): with
//! [`RenderOptions::hinting`] on, a TrueType glyph filled in render mode 0
//! whose em-to-device 2x2 is axis-aligned and unstretched is drawn from the
//! outline its face's instructions fit at its size, standing on the whole
//! pixel its origin rounds to.
//!
//! Every expectation is computed here. The face is Liberation Sans, a
//! committed face whose `fpgm`, `prep`, `cvt ` and glyph programs hint it,
//! included by bytes so the test reads no file system on any target; the
//! outline a glyph should be drawn from is the one `tinker_pdf_font::hint`
//! gives for it, asked in the test at the size the design names and filled
//! in the test as the renderer fills a glyph's mask, at the rounded origin.

mod embed_support;

use embed_support::{fingerprint, ink, object, pdf, stream, Face as BoxFace};
use tinker_pdf::{
    Bitmap, Document, Hinting, PixelFormat, PixelRegion, RenderOptions, RenderWarning,
    SubpixelOrder,
};
use tinker_pdf_font::hint::Face as HintFace;
use tinker_pdf_font::{Outline, Segment, Sfnt};
use tinker_pdf_raster::fill::{fill, Mask};
use tinker_pdf_raster::geom::{FillRule, Path};

/// Liberation Sans Regular, a committed face whose `fpgm`, `prep`, `cvt `
/// and glyph programs hint it.
const SANS: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf");

/// Liberation Mono Regular, whose `uni266B` program the interpreter refuses
/// at every size the face is hinted at (`docs/design/hinting.md`, "Failure").
const MONO: &[u8] =
    include_bytes!("../../tinker-pdf-font/data/liberation/LiberationMono-Regular.ttf");

/// `uni266B` in Liberation Mono: its program reads points its zone does not
/// have.
const REFUSED_GLYPH: u16 = 2215;

/// The flattening tolerance a glyph's outline is filled at where the content
/// sets no flatness: the device's own, 0.2 of a pixel.
const TOLERANCE: f64 = 0.2;

/// The font a glyph is shown in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Font {
    /// Liberation Sans, embedded as a TrueType font, `/F0`.
    Sans,
    /// A Type 3 font whose one glyph `a` is a box, `/F1`.
    Type3,
    /// A face of boxes with no TrueType profile to hint by (a version 0.5
    /// `maxp`), embedded as a TrueType font, `/F2`.
    Boxes,
}

/// What a glyph is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    /// Black.
    Solid,
    /// A shading pattern of one black.
    Pattern,
}

/// A glyph the page shows, in a text object of its own.
#[derive(Clone, Copy, Debug)]
struct Shown {
    /// The font.
    font: Font,
    /// The character, a WinAnsi code.
    ch: char,
    /// The font size, in points.
    size: f64,
    /// The text matrix's origin.
    at: (f64, f64),
    /// The text matrix's 2x2.
    turn: [f64; 4],
    /// The horizontal scaling, `Tz`, in percent.
    scaling: f64,
    /// The paint it is filled with.
    paint: Paint,
    /// Its render mode, 0 to 7.
    mode: u8,
}

/// The text matrix of an upright glyph.
const UPRIGHT: [f64; 4] = [1.0, 0.0, 0.0, 1.0];

/// A quarter turn anticlockwise.
const QUARTER: [f64; 4] = [0.0, 1.0, -1.0, 0.0];

/// A turn by the angle whose cosine is 0.8 and sine 0.6.
const TILTED: [f64; 4] = [0.8, 0.6, -0.6, 0.8];

/// Mirrored left to right.
const MIRRORED: [f64; 4] = [-1.0, 0.0, 0.0, 1.0];

/// Upside down: mirrored top to bottom.
const FLIPPED: [f64; 4] = [1.0, 0.0, 0.0, -1.0];

/// Slanted, as an oblique is.
const SKEWED: [f64; 4] = [1.0, 0.0, 0.3, 1.0];

/// Half a turn.
const HALF: [f64; 4] = [-1.0, 0.0, 0.0, -1.0];

impl Shown {
    /// `ch` of Liberation Sans at `size` points, its origin `at`, upright,
    /// solid black, filled.
    fn sans(ch: char, size: f64, at: (f64, f64)) -> Shown {
        Shown {
            font: Font::Sans,
            ch,
            size,
            at,
            turn: UPRIGHT,
            scaling: 100.0,
            paint: Paint::Solid,
            mode: 0,
        }
    }

    /// The same glyph in `font`.
    fn in_font(self, font: Font) -> Shown {
        Shown { font, ..self }
    }

    /// The same glyph turned by `turn`.
    fn turned(self, turn: [f64; 4]) -> Shown {
        Shown { turn, ..self }
    }

    /// The same glyph at a horizontal scaling of `scaling` percent.
    fn scaled(self, scaling: f64) -> Shown {
        Shown { scaling, ..self }
    }

    /// The same glyph in `paint`.
    fn in_paint(self, paint: Paint) -> Shown {
        Shown { paint, ..self }
    }

    /// The same glyph in render mode `mode`.
    fn in_mode(self, mode: u8) -> Shown {
        Shown { mode, ..self }
    }
}

/// The face of boxes `/F2` embeds: capital letters, 600 units each.
fn boxes() -> BoxFace {
    BoxFace::covering("TinkerBoxes-Regular", "ABCDEFGHIJKLMNOPQRSTUVWXYZ", 600)
}

/// Liberation Sans's `/Widths` for codes 32 to 126, in thousandths of an em.
fn sans_widths() -> String {
    let sfnt = Sfnt::parse(SANS).expect("Liberation Sans parses");
    let units = f64::from(sfnt.units_per_em);
    let widths: Vec<String> = (32u8..=126)
        .map(|code| {
            let advance = sfnt
                .glyph_for_char(char::from(code))
                .and_then(|glyph| sfnt.advance(glyph))
                .map_or(0.0, |advance| f64::from(advance) * 1000.0 / units);
            format!("{advance}")
        })
        .collect();
    format!("/FirstChar 32 /LastChar 126 /Widths [{}]", widths.join(" "))
}

/// A page of `size` points showing `shown`, each glyph in a text object of
/// its own: Liberation Sans as `/F0` under `WinAnsiEncoding`, a Type 3 font
/// as `/F1` whose one glyph `a` is a box, and the face of boxes as `/F2`. A
/// glyph in a clipping mode clips a 20-point square filled black after its
/// text object.
fn page(shown: &[Shown], (width, height): (f64, f64)) -> Vec<u8> {
    let boxes = boxes();
    let boxes_program = boxes.truetype();
    let mut content = String::new();
    for glyph in shown {
        let colour = match glyph.paint {
            Paint::Solid => "0 g",
            Paint::Pattern => "/Pattern cs /P0 scn",
        };
        let font = match glyph.font {
            Font::Sans => "F0",
            Font::Type3 => "F1",
            Font::Boxes => "F2",
        };
        let [a, b, c, d] = glyph.turn;
        let (x, y) = glyph.at;
        let clipped = if glyph.mode >= 4 {
            format!(" 0 g {} {} 20 20 re f", x - 10.0, y - 5.0)
        } else {
            String::new()
        };
        content.push_str(&format!(
            "q {colour} 0 G 0.4 w BT {} Tr {} Tz /{font} {} Tf {a} {b} {c} {d} {x} {y} Tm ({}) \
             Tj ET{clipped} Q\n",
            glyph.mode, glyph.scaling, glyph.size, glyph.ch
        ));
    }
    pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(&format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /Font << /F0 4 0 R /F1 7 0 R /F2 11 0 R >> \
             /Pattern << /P0 6 0 R >> >> /Contents 10 0 R >>"
        )),
        object(&format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /LiberationSans \
             /Encoding /WinAnsiEncoding {} /FontDescriptor 5 0 R >>",
            sans_widths()
        )),
        object(
            "<< /Type /FontDescriptor /FontName /LiberationSans /Flags 32 \
             /FontBBox [-203 -303 1050 910] /ItalicAngle 0 /Ascent 905 /Descent -212 \
             /CapHeight 729 /StemV 80 /FontFile2 8 0 R >>",
        ),
        object(
            "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceGray \
             /Coords [0 0 1 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0] \
             /N 1 >> /Extend [true true] >> >>",
        ),
        object(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] \
             /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /a 9 0 R >> \
             /Encoding << /Type /Encoding /Differences [97 /a] >> /FirstChar 97 \
             /LastChar 97 /Widths [1000] >>",
        ),
        stream(&format!("/Length1 {}", SANS.len()), SANS),
        stream("", b"1000 0 0 0 1000 1000 d1 0 0 150 700 re f"),
        stream("", content.as_bytes()),
        object(&format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /TinkerBoxes-Regular \
             /Encoding /WinAnsiEncoding {} /FontDescriptor 12 0 R >>",
            embed_support::widths_of(&boxes, 65, 90)
        )),
        object(
            "<< /Type /FontDescriptor /FontName /TinkerBoxes-Regular /Flags 32 \
             /FontBBox [0 0 1000 800] /ItalicAngle 0 /Ascent 800 /Descent 0 \
             /CapHeight 700 /StemV 80 /FontFile2 13 0 R >>",
        ),
        stream(&format!("/Length1 {}", boxes_program.len()), &boxes_program),
    ])
}

/// The specimen page's size, in points.
const SPECIMEN_PAGE: (f64, f64) = (240.0, 200.0);

/// Every route hinting takes and every one it leaves alone, on one page:
/// Liberation Sans upright at each whole size from 8 to 16 points, its
/// origins across a pixel's phases; in the pattern; upside down; and at 30
/// and 40 points — and turned a quarter turn, tilted, mirrored, stretched by
/// `Tz` and slanted; stroked, filled and stroked, and clipping; a Type 3
/// glyph; and the face of boxes, which has no TrueType profile.
fn specimen() -> Vec<Shown> {
    let mut shown = Vec::new();
    for (i, size) in (8..=16).enumerate() {
        let (i, size) = (i as f64, f64::from(size));
        let y = 190.3 - 13.0 * i - 0.07 * i;
        for (j, ch) in "Hamburg".chars().enumerate() {
            let x = 4.0 + 0.13 * i + (0.83 * size) * j as f64 + 0.31 * (j % 3) as f64;
            shown.push(Shown::sans(ch, size, (x, y)));
        }
    }
    shown.push(Shown::sans('g', 12.0, (110.2, 186.4)).in_paint(Paint::Pattern));
    shown.push(Shown::sans('e', 9.0, (124.5, 186.5)).in_paint(Paint::Pattern));
    shown.push(Shown::sans('b', 12.0, (140.7, 178.2)).turned(FLIPPED));
    shown.push(Shown::sans('k', 10.0, (156.45, 186.6)).turned(HALF));
    shown.push(Shown::sans('B', 40.0, (110.3, 120.6)));
    shown.push(Shown::sans('S', 30.0, (150.6, 125.2)));
    shown.push(Shown::sans('b', 12.0, (190.6, 170.2)).turned(QUARTER));
    shown.push(Shown::sans('e', 11.0, (205.3, 172.7)).turned(TILTED));
    shown.push(Shown::sans('R', 12.0, (226.4, 172.1)).turned(MIRRORED));
    shown.push(Shown::sans('m', 12.0, (180.2, 150.4)).scaled(80.0));
    shown.push(Shown::sans('k', 12.0, (204.6, 150.3)).turned(SKEWED));
    shown.push(Shown::sans('O', 14.0, (110.4, 80.3)).in_mode(1));
    shown.push(Shown::sans('Q', 12.0, (135.2, 80.6)).in_mode(2));
    shown.push(Shown::sans('W', 14.0, (165.3, 80.4)).in_mode(7));
    shown.push(Shown::sans('a', 12.0, (195.7, 80.2)).in_font(Font::Type3));
    shown.push(Shown::sans('B', 12.0, (215.2, 80.5)).in_font(Font::Boxes));
    shown.push(
        Shown::sans('g', 12.0, (110.6, 40.3))
            .in_mode(1)
            .in_paint(Paint::Pattern),
    );
    shown
}

/// The page of text hinting leaves alone, in points.
const LEFT_ALONE_PAGE: (f64, f64) = (220.0, 90.0);

/// Text hinting leaves alone: Liberation Sans turned a quarter turn, tilted,
/// mirrored, half turned, slanted and stretched or squeezed by `Tz`; stroked,
/// filled and stroked, and in each clipping mode, in black and in the
/// pattern; Type 3 glyphs; and the face of boxes.
fn left_alone() -> Vec<Shown> {
    let mut shown = Vec::new();
    for (i, turn) in [QUARTER, TILTED, MIRRORED, HALF, SKEWED]
        .into_iter()
        .enumerate()
    {
        let x = 14.3 + 22.0 * i as f64;
        shown.push(Shown::sans('b', 10.0 + i as f64, (x, 70.6)).turned(turn));
    }
    shown.push(Shown::sans('m', 12.0, (124.2, 70.4)).scaled(80.0));
    shown.push(Shown::sans('m', 11.0, (150.7, 70.3)).scaled(120.0));
    for (i, mode) in [1u8, 2, 4, 5, 6, 7].into_iter().enumerate() {
        let x = 10.3 + 30.0 * i as f64;
        shown.push(Shown::sans('H', 10.0, (x, 40.6)).in_mode(mode));
        shown.push(
            Shown::sans('e', 11.0, (x + 12.0, 40.6))
                .in_mode(mode)
                .in_paint(Paint::Pattern),
        );
    }
    shown.push(Shown::sans('a', 9.0, (8.2, 12.3)).in_font(Font::Type3));
    shown.push(Shown::sans('a', 14.0, (30.7, 12.3)).in_font(Font::Type3));
    shown.push(Shown::sans('B', 12.0, (50.2, 12.5)).in_font(Font::Boxes));
    shown.push(Shown::sans('Q', 13.0, (70.6, 12.25)).in_font(Font::Boxes));
    shown
}

/// `options` with `hinting`.
fn hinted(options: &RenderOptions, hinting: Hinting) -> RenderOptions {
    RenderOptions {
        hinting,
        ..options.clone()
    }
}

/// Grey at 1x and 1.5x, RGB stripes at 1x, and grey with anti-aliasing off.
fn renders() -> [(&'static str, RenderOptions); 4] {
    let grey = |scale| RenderOptions {
        scale,
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    };
    [
        ("grey at 1x", grey(1.0)),
        ("grey at 1.5x", grey(1.5)),
        (
            "RGB stripes at 1x",
            RenderOptions {
                subpixel: Some(SubpixelOrder::Rgb),
                ..RenderOptions::default()
            },
        ),
        (
            "monochrome at 1x",
            RenderOptions {
                antialias: false,
                ..grey(1.0)
            },
        ),
    ]
}

/// The size of the page of glyphs each on a cell of its own, in points.
const CELLS_PAGE: (f64, f64) = (250.0, 400.0);

/// The sizes, in points, a row of cells each shows its glyphs at.
const CELL_SIZES: [f64; 9] = [9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 20.0, 24.0];

/// The glyphs each row shows, one a cell: curves, a descender, stems and a
/// round.
const CELL_GLYPHS: [char; 6] = ['a', 'e', 'g', 'H', 'o', 's'];

/// The fractions of a point the cells' origins stand at: at 1x and at 1.5x
/// none is within a twentieth of a pixel of half a pixel, so where an origin
/// rounds to is not a question of the last bit.
const CELL_FRACTIONS: [f64; 8] = [0.1, 0.2, 0.25, 0.4, 0.6, 0.75, 0.8, 0.9];

/// Each glyph of Liberation Sans in a 40-point cell of its own, upright and
/// filled: row `r` at [`CELL_SIZES`]`[r]`, column `c` [`CELL_GLYPHS`]`[c]`,
/// each origin at a fraction of a point on each axis. No cell's glyph, its
/// mask's slack included, reaches another's.
fn cells() -> Vec<Shown> {
    let mut shown = Vec::new();
    for (r, size) in CELL_SIZES.into_iter().enumerate() {
        for (c, ch) in CELL_GLYPHS.into_iter().enumerate() {
            let fx = CELL_FRACTIONS[(r + c) % CELL_FRACTIONS.len()];
            let fy = CELL_FRACTIONS[(r * 3 + c * 5) % CELL_FRACTIONS.len()];
            let x = 6.0 + 40.0 * c as f64 + fx;
            let y = CELLS_PAGE.1 - 34.0 - 40.0 * r as f64 + fy;
            shown.push(Shown::sans(ch, size, (x, y)));
        }
    }
    shown
}

/// The pixels per em, in 26.6, a glyph of `size` points is asked for at a
/// render's `scale`: its 2x2's `a` at 1/256 of a pixel an em, times 64,
/// rounded a half up.
fn ppem_of(size: f64, scale: f64) -> i32 {
    let steps = (size * scale * 256.0).round() as i32;
    (steps + 2) >> 2
}

/// The page pixel an upright glyph's origin at `(x, y)` points on a page
/// `height` points tall rounds to at `scale`.
fn rounded_origin((x, y): (f64, f64), height: f64, scale: f64) -> (i32, i32) {
    let e = x * scale;
    let f = (height - y) * scale;
    ((e + 0.5).floor() as i32, (f + 0.5).floor() as i32)
}

/// The outline `ch` of Liberation Sans fits to at `size` points and `scale`,
/// in pixels about its origin and `y` up, drawn whole or empty or not, as
/// the font crate's hinter gives it.
fn hinted_outline(ch: char, size: f64, scale: f64, monochrome: bool) -> Outline {
    let sfnt = Sfnt::parse(SANS).expect("Liberation Sans parses");
    let glyph = sfnt.glyph_for_char(ch).expect("the face draws it");
    let face = HintFace::new(&sfnt, None).expect("its fpgm runs");
    let points = (size * 64.0).round() as i32;
    let at = face
        .at_size(ppem_of(size, scale), points, monochrome, None)
        .expect("its prep runs at the size");
    at.glyph(&sfnt, glyph, None)
        .expect("its program runs")
        .outline
}

/// The coverage of `outline`, in pixels about the glyph's origin and `y` up,
/// standing on page pixel `origin` with its `y` down the page: filled as the
/// renderer fills a glyph's mask — non-zero, at the device's tolerance, over
/// its bounds and a pixel beside them, in its own frame — and moved to the
/// origin by a whole pixel.
fn placed_coverage(outline: &Outline, (ox, oy): (i32, i32)) -> Mask {
    let mut path = Path::new();
    for segment in &outline.segments {
        match *segment {
            Segment::MoveTo { x, y } => path.move_to(x, -y),
            Segment::LineTo { x, y } => path.line_to(x, -y),
            Segment::QuadTo { cx, cy, x, y } => path.quad_to(cx, -cy, x, -y),
            Segment::CurveTo {
                c1x,
                c1y,
                c2x,
                c2y,
                x,
                y,
            } => path.curve_to(c1x, -c1y, c2x, -c2y, x, -y),
            Segment::Close => path.close(),
        }
    }
    let (x0, y0, x1, y1) = path.bounds().expect("the glyph has an outline");
    let left = x0.floor() as i32 - 1;
    let top = y0.floor() as i32 - 1;
    let width = (x1.ceil() as i32 + 1 - left) as u32;
    let height = (y1.ceil() as i32 + 1 - top) as u32;
    let mut mask = fill(
        &path,
        FillRule::NonZero,
        left,
        top,
        width,
        height,
        TOLERANCE,
        None,
    );
    mask.x0 += ox;
    mask.y0 += oy;
    mask
}

/// A grey page `width` by `height` pixels, white, with each of `masks`
/// painted black by its coverage: what black glyphs no two of which meet
/// draw, each pixel 255 less its coverage.
fn painted(width: u32, height: u32, masks: &[Mask]) -> Vec<u8> {
    let mut page = vec![255u8; width as usize * height as usize];
    for mask in masks {
        for row in 0..mask.height as i32 {
            for column in 0..mask.width as i32 {
                let (x, y) = (mask.x0 + column, mask.y0 + row);
                if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                    continue;
                }
                let coverage = mask.at(x, y);
                let pixel = &mut page[y as usize * width as usize + x as usize];
                *pixel = pixel.saturating_sub(coverage);
            }
        }
    }
    page
}

/// The row-major bytes of a bitmap, its stride dropped.
fn packed(bitmap: &Bitmap) -> Vec<u8> {
    let row = bitmap.width as usize * bitmap.components();
    (0..bitmap.height as usize)
        .flat_map(|y| bitmap.data[y * bitmap.stride..][..row].iter().copied())
        .collect()
}

/// **A hinted glyph draws its hinted outline** (FT-04b.11): each glyph of the
/// cells page, rendered in grey with hinting on at 1x and 1.5x, is the
/// outline the font crate's hinter gives for it at the size its 2x2 asks —
/// filled here as a glyph's mask is filled and placed at the pixel its origin
/// rounds to — byte for byte, and the page is nothing else. Each render
/// differs from the page drawn unhinted, counts the hinter's steps, and
/// reports nothing.
#[test]
fn a_hinted_glyph_draws_its_hinted_outline() {
    let shown = cells();
    let document = Document::open(page(&shown, CELLS_PAGE)).expect("it opens");
    let page = document.page(0).expect("a page");
    for scale in [1.0, 1.5] {
        let options = RenderOptions {
            scale,
            format: PixelFormat::Gray8,
            stats: true,
            hinting: Hinting::Font,
            ..RenderOptions::default()
        };
        let bitmap = page.render(&options);
        assert!(
            bitmap.warnings.is_empty(),
            "{scale}x: {:?}",
            bitmap.warnings
        );
        let masks: Vec<Mask> = shown
            .iter()
            .map(|glyph| {
                let outline = hinted_outline(glyph.ch, glyph.size, scale, false);
                placed_coverage(&outline, rounded_origin(glyph.at, CELLS_PAGE.1, scale))
            })
            .collect();
        let expected = painted(bitmap.width, bitmap.height, &masks);
        let got = packed(&bitmap);
        if let Some(at) = got.iter().zip(&expected).position(|(g, e)| g != e) {
            let width = bitmap.width as usize;
            panic!(
                "{scale}x: pixel ({}, {}) is {} where the hinted outline draws {}",
                at % width,
                at / width,
                got[at],
                expected[at]
            );
        }
        let steps = bitmap.stats.as_ref().map_or(0, |stats| stats.hinting_steps);
        assert!(steps > 0, "{scale}x: the hinter's programs ran and counted");

        let unhinted = page.render(&hinted(&options, Hinting::Off));
        assert_ne!(
            unhinted.data, bitmap.data,
            "{scale}x: hinting changes the page"
        );
        assert_eq!(
            unhinted.stats.as_ref().map(|stats| stats.hinting_steps),
            Some(0),
            "{scale}x: off runs no program"
        );
        let auto = page.render(&hinted(&options, Hinting::FontOrAuto));
        assert_eq!(
            auto.data, bitmap.data,
            "{scale}x: a face with hints is fitted by them under FontOrAuto too"
        );
    }
}

/// **A rotated glyph is drawn unhinted** (FT-04b.11): Liberation Sans turned
/// a quarter turn, tilted, mirrored, half turned, slanted, stretched and
/// squeezed by `Tz` draws the same bytes with hinting on as off, in grey at
/// 1x and 1.5x, in stripes and with anti-aliasing off, while the same glyphs
/// upright, on the same page, are fitted.
#[test]
fn a_rotated_glyph_is_drawn_unhinted() {
    let turned: Vec<Shown> = left_alone()
        .into_iter()
        .filter(|glyph| glyph.font == Font::Sans && glyph.mode == 0)
        .collect();
    assert_eq!(turned.len(), 7, "every turn and both scalings");
    let document = Document::open(page(&turned, LEFT_ALONE_PAGE)).expect("it opens");
    let turned_page = document.page(0).expect("a page");
    let upright: Vec<Shown> = turned
        .iter()
        .map(|glyph| Shown {
            turn: UPRIGHT,
            scaling: 100.0,
            ..*glyph
        })
        .collect();
    let document = Document::open(page(&upright, LEFT_ALONE_PAGE)).expect("it opens");
    let upright_page = document.page(0).expect("a page");
    for (what, options) in renders() {
        let off = turned_page.render(&hinted(&options, Hinting::Off));
        let on = turned_page.render(&hinted(&options, Hinting::Font));
        assert!(on.warnings.is_empty(), "{what}: {:?}", on.warnings);
        assert!(ink(&off) > 0, "{what}: the page draws");
        assert_eq!(
            fingerprint(&on),
            fingerprint(&off),
            "{what}: a turned, slanted, mirrored or stretched glyph was fitted"
        );
        assert_ne!(
            upright_page.render(&hinted(&options, Hinting::Font)).data,
            upright_page.render(&hinted(&options, Hinting::Off)).data,
            "{what}: the same glyphs upright are fitted"
        );
    }
}

/// **Hinting off changes no pixel** (FT-04b.11): the option is off by
/// default, and with it off the specimen page — every route hinting takes
/// and every one it leaves alone — renders, in grey, in stripes and in
/// monochrome, the very bytes it rendered before the option existed, whose
/// fingerprints are pinned here. Turned on, it changes no pixel of what it
/// leaves alone: text turned or stretched, stroked or clipping, a Type 3
/// glyph's procedure, and, under `Font`, a face with no TrueType profile.
/// That face carries no hints, so under `FontOrAuto` its upright glyphs are
/// the autohinter's (FT-04d) and move, while every other glyph the page
/// shows is left alone there too.
#[test]
fn hinting_off_changes_no_pixel() {
    assert_eq!(
        RenderOptions::default().hinting,
        Hinting::Off,
        "off by default"
    );

    // Recorded from the renderer before the option existed.
    let pins = [
        "434c44c45583cbbc554f317f1a74fe316119a3281ade304684775755752eff3b",
        "98e44a3b0e9fc6646bd9ce70ab79350be982a537edfb9b7ea352787b01af5143",
        "05ab46173ce31112e2fecddaebb97f961151c8ff74c6309a1e1e92779e2f41c4",
        "2dc875ca5a912178f58deff49aa80d3eec0a99314da6e5d7ef0e4040c583cdb2",
    ];
    let document = Document::open(page(&specimen(), SPECIMEN_PAGE)).expect("it opens");
    let specimen = document.page(0).expect("a page");
    for ((what, options), pin) in renders().into_iter().zip(pins) {
        let default = specimen.render(&options);
        assert!(
            default.warnings.is_empty(),
            "{what}: {:?}",
            default.warnings
        );
        assert!(ink(&default) > 0, "{what}: the page draws");
        assert_eq!(
            fingerprint(&default),
            pin,
            "{what}: the specimen page as it rendered before hinting existed"
        );
        let off = specimen.render(&hinted(&options, Hinting::Off));
        assert_eq!(off.data, default.data, "{what}: off is the default");
    }

    let document = Document::open(page(&left_alone(), LEFT_ALONE_PAGE)).expect("it opens");
    let left_alone_page = document.page(0).expect("a page");
    let hinted_faces: Vec<Shown> = left_alone()
        .into_iter()
        .filter(|glyph| glyph.font != Font::Boxes)
        .collect();
    let document = Document::open(page(&hinted_faces, LEFT_ALONE_PAGE)).expect("it opens");
    let hinted_faces_page = document.page(0).expect("a page");
    for (what, options) in renders() {
        let off = left_alone_page.render(&hinted(&options, Hinting::Off));
        assert!(off.warnings.is_empty(), "{what}: {:?}", off.warnings);
        assert!(ink(&off) > 0, "{what}: the page draws");
        let on = left_alone_page.render(&hinted(&options, Hinting::Font));
        assert_eq!(
            fingerprint(&on),
            fingerprint(&off),
            "{what}: Font changed text it leaves alone"
        );
        let auto = left_alone_page.render(&hinted(&options, Hinting::FontOrAuto));
        assert_ne!(
            auto.data, off.data,
            "{what}: FontOrAuto autohints the face that carries no hints"
        );
        let off = hinted_faces_page.render(&hinted(&options, Hinting::Off));
        assert!(ink(&off) > 0, "{what}: the page draws");
        let on = hinted_faces_page.render(&hinted(&options, Hinting::FontOrAuto));
        assert_eq!(
            fingerprint(&on),
            fingerprint(&off),
            "{what}: FontOrAuto changed text it leaves alone"
        );
    }
}

/// **Hinted tiles are byte-equal to the page** (FT-04b.11, ruling 5): the
/// specimen page hinted, in grey at 1x and 1.5x, in stripes, in monochrome,
/// and darkened as well, rendered whole and again a tile at a time — tiles
/// of 13 pixels, which cut through its glyphs, and of 48 — is the same bytes
/// in every tile as the page under it, and its display list renders the
/// page. Each hinted page differs from the page drawn unhinted, so the
/// fitting is there to be tiled.
#[test]
fn hinted_tiles_are_byte_equal_to_the_page() {
    let document = Document::open(page(&specimen(), SPECIMEN_PAGE)).expect("it opens");
    let specimen = document.page(0).expect("a page");
    let mut cases: Vec<(&str, RenderOptions)> = renders().into_iter().collect();
    cases.push((
        "grey at 1x, darkened",
        RenderOptions {
            format: PixelFormat::Gray8,
            stem_darkening: true,
            ..RenderOptions::default()
        },
    ));
    let list = specimen.display_list();
    for (what, options) in cases {
        let options = hinted(&options, Hinting::Font);
        let whole = specimen.render(&options);
        assert!(whole.warnings.is_empty(), "{what}: {:?}", whole.warnings);
        let plain = specimen.render(&hinted(&options, Hinting::Off));
        assert_ne!(whole.data, plain.data, "{what}: hinting changes the page");
        assert_eq!(
            fingerprint(&list.render(&options)),
            fingerprint(&whole),
            "{what}: the display list draws the page"
        );
        let components = whole.components();
        for tile in [13u32, 48] {
            for top in (0..whole.height).step_by(tile as usize) {
                for left in (0..whole.width).step_by(tile as usize) {
                    let asked = PixelRegion::new(left, top, tile, tile);
                    let piece = specimen.render(&RenderOptions {
                        region: Some(asked),
                        ..options.clone()
                    });
                    let at = asked.clamped_to(whole.width, whole.height);
                    assert_eq!(
                        (piece.width, piece.height),
                        (at.width, at.height),
                        "{what}: the {tile}-pixel tile at ({left}, {top})"
                    );
                    let row_bytes = piece.width as usize * components;
                    for y in 0..piece.height as usize {
                        let mine = &piece.data[y * piece.stride..][..row_bytes];
                        let start = (at.y as usize + y) * whole.stride + at.x as usize * components;
                        let theirs = &whole.data[start..start + row_bytes];
                        if let Some(x) = mine.iter().zip(theirs).position(|(m, t)| m != t) {
                            panic!(
                                "{what}: the {tile}-pixel tile at ({left}, {top}) differs from \
                                 the page under it at ({}, {}): {} against {}",
                                at.x as usize + x / components,
                                at.y as usize + y,
                                mine[x],
                                theirs[x]
                            );
                        }
                    }
                }
            }
        }
    }
}

/// **Monochrome hinted text draws** (FT-04b.11): the cells page with
/// anti-aliasing off and hinting on, at 1x and 1.5x, reports nothing, draws,
/// is whole or empty at every pixel, and differs from the page drawn
/// unhinted; each glyph is its monochrome hinted outline — the one the font
/// crate's hinter gives with the greyscale bit off — standing at the pixel
/// its origin rounds to: every pixel that outline covers whole is black, and
/// none past its bounds is.
#[test]
fn monochrome_hinted_text_draws() {
    let shown = cells();
    let document = Document::open(page(&shown, CELLS_PAGE)).expect("it opens");
    let page = document.page(0).expect("a page");
    for scale in [1.0, 1.5] {
        let options = RenderOptions {
            scale,
            format: PixelFormat::Gray8,
            antialias: false,
            hinting: Hinting::Font,
            ..RenderOptions::default()
        };
        let bitmap = page.render(&options);
        assert!(
            bitmap.warnings.is_empty(),
            "{scale}x: {:?}",
            bitmap.warnings
        );
        assert!(ink(&bitmap) > 0, "{scale}x: the page draws");
        let got = packed(&bitmap);
        assert!(
            got.iter().all(|&byte| byte == 0 || byte == 255),
            "{scale}x: every pixel whole or empty"
        );
        let unhinted = page.render(&hinted(&options, Hinting::Off));
        assert_ne!(unhinted.data, bitmap.data, "{scale}x: hinting changes it");

        let width = bitmap.width as i32;
        let mut reached = vec![false; got.len()];
        for glyph in &shown {
            let outline = hinted_outline(glyph.ch, glyph.size, scale, true);
            let mask = placed_coverage(&outline, rounded_origin(glyph.at, CELLS_PAGE.1, scale));
            for row in 0..mask.height as i32 {
                for column in 0..mask.width as i32 {
                    let (x, y) = (mask.x0 + column, mask.y0 + row);
                    let index = (y * width + x) as usize;
                    reached[index] = true;
                    if mask.at(x, y) == 255 {
                        assert_eq!(
                            got[index], 0,
                            "{scale}x: {:?} at {} points covers ({x}, {y}) whole",
                            glyph.ch, glyph.size
                        );
                    }
                }
            }
        }
        if let Some(at) = got
            .iter()
            .zip(&reached)
            .position(|(&byte, &reached)| byte == 0 && !reached)
        {
            panic!(
                "{scale}x: ({}, {}) is black and no glyph's hinted outline reaches it",
                at as i32 % width,
                at as i32 / width
            );
        }
    }
}

/// A page of `size` points showing `shown` in `/F0`, Liberation Sans's
/// widths under `WinAnsiEncoding`: Liberation Sans embedded, or — `embedded`
/// false — an unembedded `/Arial`, whose face a host's provider supplies.
fn sans_page(shown: &[Shown], (width, height): (f64, f64), embedded: bool) -> Vec<u8> {
    let content: String = shown
        .iter()
        .map(|glyph| {
            let (x, y) = glyph.at;
            format!(
                "BT /F0 {} Tf 1 0 0 1 {x} {y} Tm ({}) Tj ET\n",
                glyph.size, glyph.ch
            )
        })
        .collect();
    let (name, program) = if embedded {
        ("LiberationSans", " /FontFile2 6 0 R")
    } else {
        ("Arial", "")
    };
    pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(&format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>"
        )),
        object(&format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /{name} \
             /Encoding /WinAnsiEncoding {} /FontDescriptor 5 0 R >>",
            sans_widths()
        )),
        object(&format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags 32 \
             /FontBBox [-203 -303 1050 910] /ItalicAngle 0 /Ascent 905 /Descent -212 \
             /CapHeight 729 /StemV 80{program} >>"
        )),
        stream(&format!("/Length1 {}", SANS.len()), SANS),
        stream("", content.as_bytes()),
    ])
}

/// **A substitute's TrueType face is fitted as it is embedded**
/// (FT-04b.11): an unembedded font drawn with Liberation Sans from a host's
/// provider is fitted by the face's instructions, the glyph its outline is
/// drawn from asked for as a substitute's is read, and draws, hinted, the
/// bytes the same face embedded draws, in grey and in monochrome.
#[test]
fn a_substituted_face_is_fitted_as_the_same_face_embedded_is() {
    let shown: Vec<Shown> = cells().into_iter().take(18).collect();
    let embedded = Document::open(sans_page(&shown, CELLS_PAGE, true)).expect("it opens");
    let substituted = Document::open(sans_page(&shown, CELLS_PAGE, false))
        .expect("it opens")
        .with_fonts(std::sync::Arc::new(tinker_pdf::SimpleFontProvider::new(
            SANS.to_vec(),
        )));
    let (embedded, substituted) = (
        embedded.page(0).expect("a page"),
        substituted.page(0).expect("a page"),
    );
    for (what, options) in [renders()[0].clone(), renders()[3].clone()] {
        let on = substituted.render(&hinted(&options, Hinting::Font));
        assert!(on.warnings.is_empty(), "{what}: {:?}", on.warnings);
        assert!(ink(&on) > 0, "{what}: the substitute draws");
        assert_eq!(
            fingerprint(&on),
            fingerprint(&embedded.render(&hinted(&options, Hinting::Font))),
            "{what}: the substitute is fitted as the face embedded is"
        );
        assert_ne!(
            on.data,
            substituted.render(&hinted(&options, Hinting::Off)).data,
            "{what}: hinting changes the substitute"
        );
    }
}

/// `value` written big-endian at `at` of `table`.
fn put(table: &mut [u8], at: usize, value: &[u8]) {
    table[at..at + value.len()].copy_from_slice(value);
}

/// A TrueType face of one glyph, `I`, a stem 20 font units wide at x = 470
/// and 700 tall on an em of 1000 units — at 12 pixels an em a quarter of a
/// pixel wide, between two pixel centres — whose `prep` sets `SCANCTRL` to
/// `control` and `SCANTYPE` to `mode`, and which carries no other program:
/// each glyph is its points scaled, and drawn whole or empty by the scan
/// converter's rules its `prep` chose.
fn stem_face(control: u16, mode: u8) -> Vec<u8> {
    let mut glyph = Vec::new();
    for value in [1i16, 470, 0, 490, 700] {
        glyph.extend_from_slice(&value.to_be_bytes());
    }
    glyph.extend_from_slice(&3u16.to_be_bytes());
    glyph.extend_from_slice(&0u16.to_be_bytes());
    glyph.extend_from_slice(&[0x01; 4]);
    for dx in [470i16, 20, 0, -20] {
        glyph.extend_from_slice(&dx.to_be_bytes());
    }
    for dy in [0i16, 0, 700, 0] {
        glyph.extend_from_slice(&dy.to_be_bytes());
    }
    let loca: Vec<u8> = [0u32, 0, glyph.len() as u32]
        .iter()
        .flat_map(|offset| offset.to_be_bytes())
        .collect();

    let mut head = vec![0u8; 54];
    put(&mut head, 0, &0x0001_0000u32.to_be_bytes());
    put(&mut head, 12, &0x5F0F_3CF5u32.to_be_bytes());
    put(&mut head, 18, &1000u16.to_be_bytes());
    put(&mut head, 40, &490u16.to_be_bytes());
    put(&mut head, 42, &700u16.to_be_bytes());
    put(&mut head, 50, &1u16.to_be_bytes());
    let mut hhea = vec![0u8; 36];
    put(&mut hhea, 0, &0x0001_0000u32.to_be_bytes());
    put(&mut hhea, 4, &800u16.to_be_bytes());
    put(&mut hhea, 34, &2u16.to_be_bytes());
    let hmtx: Vec<u8> = [500u16, 0, 1000, 0]
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    // A version 1.0 `maxp`: two glyphs, a stack of sixteen.
    let mut maxp = vec![0u8; 32];
    put(&mut maxp, 0, &0x0001_0000u32.to_be_bytes());
    put(&mut maxp, 4, &2u16.to_be_bytes());
    put(&mut maxp, 24, &16u16.to_be_bytes());
    let mut post = vec![0u8; 32];
    put(&mut post, 0, &0x0003_0000u32.to_be_bytes());
    // PUSHW[0] control, SCANCTRL, PUSHB[0] mode, SCANTYPE.
    let [high, low] = control.to_be_bytes();
    let prep = vec![0xB8, high, low, 0x85, 0xB0, mode, 0x8D];
    // A (3,1) format 4 `cmap`: `I` to glyph 1, and the closing segment.
    let mut cmap = Vec::new();
    for value in [0u16, 1, 3, 1] {
        cmap.extend_from_slice(&value.to_be_bytes());
    }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    let subtable: Vec<u16> = vec![
        4,
        32,
        0,
        4,
        4,
        1,
        0, // format, length, language, segCountX2 and the search fields
        0x49,
        0xFFFF, // end codes
        0,      // reserved
        0x49,
        0xFFFF, // start codes
        1u16.wrapping_sub(0x49),
        1, // deltas
        0,
        0, // range offsets
    ];
    cmap.extend(subtable.iter().flat_map(|value| value.to_be_bytes()));

    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"cmap", cmap),
        (b"glyf", glyph),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
        (b"post", post),
        (b"prep", prep),
    ];
    tables.sort_by_key(|table| *table.0);
    let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + tables.len() * 16;
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut padded = data.clone();
        padded.resize(data.len().div_ceil(4) * 4, 0);
        offset += padded.len();
        body.extend(padded);
    }
    out.extend(body);
    out
}

/// A page 40 points square showing `I` of `face` at 12 points from (20.3,
/// 15.6), filled in black, or, `pattern`, in a shading pattern of one black,
/// which draws it as a path rather than from a mask.
fn stem_page(face: &[u8], pattern: bool) -> Vec<u8> {
    let colour = if pattern {
        "/Pattern cs /P0 scn"
    } else {
        "0 g"
    };
    pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] \
             /Resources << /Font << /F0 4 0 R >> /Pattern << /P0 6 0 R >> >> \
             /Contents 7 0 R >>",
        ),
        object(
            "<< /Type /Font /Subtype /TrueType /BaseFont /TinkerStem \
             /Encoding /WinAnsiEncoding /FirstChar 73 /LastChar 73 /Widths [1000] \
             /FontDescriptor 5 0 R >>",
        ),
        object(
            "<< /Type /FontDescriptor /FontName /TinkerStem /Flags 32 \
             /FontBBox [0 0 1000 800] /ItalicAngle 0 /Ascent 800 /Descent 0 \
             /CapHeight 700 /StemV 20 /FontFile2 8 0 R >>",
        ),
        object(
            "<< /PatternType 2 /Shading << /ShadingType 2 /ColorSpace /DeviceGray \
             /Coords [0 0 1 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0] \
             /N 1 >> /Extend [true true] >> >>",
        ),
        stream(
            "",
            format!("q {colour} BT /F0 12 Tf 20.3 15.6 Td (I) Tj ET Q").as_bytes(),
        ),
        stream(&format!("/Length1 {}", face.len()), face),
    ])
}

/// The black pixels of a grey bitmap, as `(x, y)`.
fn black(bitmap: &Bitmap) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            if bitmap.data[y as usize * bitmap.stride + x as usize] == 0 {
                found.push((x, y));
            }
        }
    }
    found
}

/// **A thin monochrome stem survives with dropout control** (FT-04b.12): a
/// stem a quarter of a pixel wide, between two pixel centres, drawn with
/// anti-aliasing off is lost by the render's rule and by the scan
/// converter's rules 1 and 2 — hinting off, or on with `SCANCTRL` turning
/// dropout control off — and with the face's `prep` turning it on, each row
/// whose centre the stem spans keeps the pixel the rules name: under
/// `SCANTYPE` 0, rule 3, all eight, the left-most of the two centres the stem
/// lies between, in the column its origin, rounded to pixel 20, puts 5.64 to
/// 5.88 pixels from; under 1, rule 4, the six between the stem's two ends,
/// which are stubs. Drawn from its mask in black and as a path in a pattern,
/// it is the same pixels.
#[test]
fn a_thin_monochrome_stem_survives_with_dropout_control() {
    let options = RenderOptions {
        format: PixelFormat::Gray8,
        antialias: false,
        hinting: Hinting::Font,
        ..RenderOptions::default()
    };
    let column = |rows: std::ops::RangeInclusive<u32>| -> Vec<(u32, u32)> {
        rows.map(|y| (25, y)).collect()
    };
    for pattern in [false, true] {
        let draw = |face: Vec<u8>, options: &RenderOptions| {
            let document = Document::open(stem_page(&face, pattern)).expect("it opens");
            let bitmap = document.page(0).expect("a page").render(options);
            assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
            black(&bitmap)
        };
        let always = 0x01FF;
        assert_eq!(
            draw(stem_face(always, 0), &hinted(&options, Hinting::Off)),
            Vec::new(),
            "pattern {pattern}: unhinted, the render's rule loses the stem"
        );
        assert_eq!(
            draw(stem_face(0, 0), &options),
            Vec::new(),
            "pattern {pattern}: dropout control off, rules 1 and 2 lose it"
        );
        assert_eq!(
            draw(stem_face(always, 0), &options),
            column(16..=23),
            "pattern {pattern}: rule 3 keeps every row"
        );
        assert_eq!(
            draw(stem_face(always, 4), &options),
            column(16..=23),
            "pattern {pattern}: rule 5 the nearer, which is the left-most here"
        );
        assert_eq!(
            draw(stem_face(always, 1), &options),
            column(17..=22),
            "pattern {pattern}: rule 4 the rows between the stubs"
        );
        assert_eq!(
            draw(stem_face(always, 2), &options),
            Vec::new(),
            "pattern {pattern}: SCANTYPE 2 is rules 1 and 2 alone"
        );
        let grey = draw(
            stem_face(always, 0),
            &RenderOptions {
                antialias: true,
                ..options.clone()
            },
        );
        assert_eq!(
            grey,
            Vec::new(),
            "pattern {pattern}: grey levels read no rule"
        );
    }
}

/// **A glyph whose program breaks a rule is drawn unhinted, and named**
/// (`docs/design/hinting.md`, "Failure"): `uni266B` of Liberation Mono,
/// shown through a composite font, draws with hinting on exactly as with it
/// off, and the render reports its font once, however many times the page
/// shows it, while the face's other glyphs beside it are fitted.
#[test]
fn a_glyph_whose_program_breaks_a_rule_is_drawn_unhinted_and_named() {
    let sfnt = Sfnt::parse(MONO).expect("Liberation Mono parses");
    let letter = sfnt.glyph_for_char('H').expect("the face draws H");
    let composite = |codes: &[u16]| {
        let shown: String = codes.iter().map(|code| format!("{code:04X}")).collect();
        pdf(&[
            object("<< /Type /Catalog /Pages 2 0 R >>"),
            object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
            object(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 40] \
                 /Resources << /Font << /F0 4 0 R >> >> /Contents 7 0 R >>",
            ),
            object(
                "<< /Type /Font /Subtype /Type0 /BaseFont /LiberationMono \
                 /Encoding /Identity-H /DescendantFonts [5 0 R] >>",
            ),
            object(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /LiberationMono \
                 /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
                 /FontDescriptor 6 0 R /CIDToGIDMap /Identity /DW 600 >>",
            ),
            object(
                "<< /Type /FontDescriptor /FontName /LiberationMono /Flags 33 \
                 /FontBBox [-49 -300 650 833] /ItalicAngle 0 /Ascent 833 /Descent -300 \
                 /CapHeight 659 /StemV 80 /FontFile2 8 0 R >>",
            ),
            stream(
                "",
                format!("BT /F0 12 Tf 10.3 15.6 Td <{shown}> Tj ET").as_bytes(),
            ),
            stream(&format!("/Length1 {}", MONO.len()), MONO),
        ])
    };
    let options = RenderOptions {
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    };
    let named = RenderWarning::UnhintedFont {
        font: "F0".to_string(),
        reason: "GlyphProgram:PointIndex".to_string(),
    };

    let document = Document::open(composite(&[REFUSED_GLYPH; 3])).expect("it opens");
    let refused = document.page(0).expect("a page");
    let off = refused.render(&hinted(&options, Hinting::Off));
    let on = refused.render(&hinted(&options, Hinting::Font));
    assert!(off.warnings.is_empty(), "{:?}", off.warnings);
    assert!(ink(&off) > 0, "the glyph draws");
    assert_eq!(on.data, off.data, "the refused glyph is drawn unhinted");
    assert_eq!(on.warnings, vec![named.clone()], "and its font named once");

    let document = Document::open(composite(&[letter, REFUSED_GLYPH, letter])).expect("it opens");
    let mixed = document.page(0).expect("a page");
    let on = mixed.render(&hinted(&options, Hinting::Font));
    assert_eq!(on.warnings, vec![named], "named once beside glyphs it fits");
    assert_ne!(
        on.data,
        mixed.render(&hinted(&options, Hinting::Off)).data,
        "the face's other glyphs are fitted"
    );
}
