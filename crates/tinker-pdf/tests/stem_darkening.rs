//! Stem darkening (FT-04a.3, `docs/design/hinting.md`, "Stem darkening"):
//! a glyph filled in render mode 0 is moved outward before it is filled, by
//! `clamp(24 − p, 0, 16) / 64` of a pixel across and half that down at `p`
//! pixels an em, with [`RenderOptions::stem_darkening`] on.
//!
//! Every expectation is computed here, from the design's table and the stems
//! the face draws. The face is built in the test (`embed_support`): `I` is
//! one vertical stem and `-` one horizontal stem, each a box of a known size
//! in font units, so a stem's width on the page is read from the bytes of the
//! row or the column through its middle — the coverage it crosses, summed and
//! divided by 255 — and held to the stem plus twice the amount, within the
//! tolerance the rasterizer's grid allows on that axis.

mod embed_support;

use embed_support::{fingerprint, ink, object, pdf, stream, widths_of, Face, Glyph};
use tinker_pdf::{Bitmap, Document, PixelFormat, PixelRegion, RenderOptions, SubpixelOrder};

/// `I`'s box, one vertical stem: its width and its height, in font units of a
/// 1000-unit em.
const VERTICAL: (i16, i16) = (150, 700);

/// `-`'s box, one horizontal stem: its length and its height.
const HORIZONTAL: (i16, i16) = (800, 100);

/// How far a vertical stem's width across a row it fully covers may be from
/// the geometry: its two edges are each taken to the nearest 1/256 of a
/// pixel, and each of the two partly covered pixels' bytes is read against
/// 255 rather than 256 (`docs/design/hinting.md`, "The tolerance of a
/// stem-width measurement").
const ACROSS_TOLERANCE: f64 = 1.0 / 64.0;

/// How far a horizontal stem's height down a column it fully covers may be:
/// the sixteen sub-scanlines of a pixel row count each edge to a sixteenth,
/// and the two partly covered pixels' bytes are read against 255.
const DOWN_TOLERANCE: f64 = 9.0 / 128.0;

/// The stem-width page's size, in points.
const STEM_PAGE: (f64, f64) = (140.0, 100.0);

/// The specimen page's size, in points.
const SPECIMEN_PAGE: (f64, f64) = (220.0, 130.0);

/// The page of text darkening leaves alone, in points.
const UNDARKENED_PAGE: (f64, f64) = (200.0, 70.0);

/// The face: glyph 1 `-`, glyph 2 `I`.
fn stems() -> Face {
    Face {
        name: "TinkerStems-Regular",
        glyphs: vec![
            Glyph {
                ch: '-',
                advance: 1000,
                width: HORIZONTAL.0,
                height: HORIZONTAL.1,
            },
            Glyph {
                ch: 'I',
                advance: 600,
                width: VERTICAL.0,
                height: VERTICAL.1,
            },
        ],
        units_per_em: 1000,
        fs_type: 0,
        family_class: 0x0801,
        mapped: true,
        names: Vec::new(),
    }
}

/// The design's amounts a side at `ppem` pixels an em, `(across, down)`.
fn amount(ppem: f64) -> (f64, f64) {
    let short = (24.0 - ppem).clamp(0.0, 16.0);
    (short / 64.0, short / 128.0)
}

/// What a glyph is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    /// Black, drawn from the glyph's mask.
    Solid,
    /// A shading pattern of one black, drawn as a path.
    Pattern,
}

/// A glyph the page shows, in a text object of its own.
#[derive(Clone, Copy, Debug)]
struct Shown {
    /// `I` or `-` of the face, or `a` of the Type 3 font.
    ch: char,
    /// The font size, in points.
    size: f64,
    /// The text matrix's origin.
    at: (f64, f64),
    /// The text matrix's 2x2.
    turn: [f64; 4],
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

impl Shown {
    /// Glyph `ch` at `size` points, its origin `at`, upright, solid black,
    /// filled.
    fn filled(ch: char, size: f64, at: (f64, f64)) -> Shown {
        Shown {
            ch,
            size,
            at,
            turn: UPRIGHT,
            paint: Paint::Solid,
            mode: 0,
        }
    }

    /// The same glyph turned by `turn`.
    fn turned(self, turn: [f64; 4]) -> Shown {
        Shown { turn, ..self }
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

/// A page of `size` points showing `shown`, each glyph in a text object of
/// its own, in the stem face as `/F0` under `WinAnsiEncoding` and a Type 3
/// font as `/F1` whose one glyph `a` fills the same box as `I`. A glyph in a
/// clipping mode clips a 20-point square filled black after its text object.
fn page(shown: &[Shown], (width, height): (f64, f64)) -> Vec<u8> {
    let face = stems();
    let program = face.truetype();
    let mut content = String::new();
    for glyph in shown {
        let colour = match glyph.paint {
            Paint::Solid => "0 g",
            Paint::Pattern => "/Pattern cs /P0 scn",
        };
        let font = if glyph.ch == 'a' { "F1" } else { "F0" };
        let [a, b, c, d] = glyph.turn;
        let (x, y) = glyph.at;
        let clipped = if glyph.mode >= 4 {
            format!(" 0 g {} {} 20 20 re f", x - 10.0, y - 5.0)
        } else {
            String::new()
        };
        content.push_str(&format!(
            "q {colour} 0 G 0.4 w BT {} Tr /{font} {} Tf {a} {b} {c} {d} {x} {y} Tm ({}) Tj \
             ET{clipped} Q\n",
            glyph.mode, glyph.size, glyph.ch
        ));
    }
    pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        object("<< /Type /Pages /Count 1 /Kids [3 0 R] >>"),
        object(&format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /Font << /F0 4 0 R /F1 7 0 R >> /Pattern << /P0 6 0 R >> >> \
             /Contents 10 0 R >>"
        )),
        object(&format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /TinkerStems-Regular \
             /Encoding /WinAnsiEncoding {} /FontDescriptor 5 0 R >>",
            widths_of(&face, 45, 73)
        )),
        object(
            "<< /Type /FontDescriptor /FontName /TinkerStems-Regular /Flags 32 \
             /FontBBox [0 0 800 700] /ItalicAngle 0 /Ascent 700 /Descent 0 /CapHeight 700 \
             /StemV 150 /FontFile2 8 0 R >>",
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
        stream(&format!("/Length1 {}", program.len()), &program),
        stream("", b"1000 0 0 0 1000 1000 d1 0 0 150 700 re f"),
        stream("", content.as_bytes()),
    ])
}

/// The six stems measured at `size` points: `I`, `-` and `I` turned a
/// quarter turn, in black and in the pattern. The origins fall at many
/// phases of a pixel; at 1x every stem lies clear of the others, and the row
/// or column through its middle crosses nothing else.
fn stem_glyphs(size: f64) -> Vec<Shown> {
    let mut shown = Vec::new();
    for (paint, y) in [(Paint::Solid, 60.6), (Paint::Pattern, 15.65)] {
        shown.push(Shown::filled('I', size, (10.3, y)).in_paint(paint));
        shown.push(Shown::filled('-', size, (40.45, y)).in_paint(paint));
        shown.push(
            Shown::filled('I', size, (100.7, y - 8.4))
                .turned(QUARTER)
                .in_paint(paint),
        );
    }
    shown
}

/// Every route darkening takes and every one it leaves alone, on one page:
/// `I` and `-` at each whole size from 8 to 16 points in black, a few in the
/// pattern, turned a quarter turn and tilted; text stroked, filled and
/// stroked, and clipping; a Type 3 glyph; and glyphs of 24 points and more.
fn specimen() -> Vec<Shown> {
    let mut shown = Vec::new();
    for (i, size) in (8..=16).enumerate() {
        let (i, size) = (i as f64, f64::from(size));
        shown.push(Shown::filled('I', size, (4.3 + 12.1 * i, 108.6)));
        shown.push(Shown::filled('-', size, (4.45 + 23.3 * i, 98.4)));
    }
    for (i, size) in [9.0, 12.0, 15.0].into_iter().enumerate() {
        let i = i as f64;
        shown.push(Shown::filled('I', size, (6.2 + 30.0 * i, 80.2)).in_paint(Paint::Pattern));
        shown.push(Shown::filled('-', size, (110.3 + 35.0 * i, 80.2)).in_paint(Paint::Pattern));
    }
    for (i, size) in [8.0, 11.0, 14.0, 16.0].into_iter().enumerate() {
        let i = i as f64;
        shown.push(Shown::filled('I', size, (20.5 + 25.0 * i, 56.7)).turned(QUARTER));
    }
    for (i, size) in [10.0, 13.0].into_iter().enumerate() {
        let i = i as f64;
        shown.push(Shown::filled('I', size, (130.3 + 30.0 * i, 50.1)).turned(TILTED));
        shown.push(Shown::filled('-', size, (140.6 + 30.0 * i, 62.35)).turned(TILTED));
    }
    shown.push(Shown::filled('I', 12.0, (10.2, 25.3)).in_mode(1));
    shown.push(Shown::filled('-', 12.0, (30.5, 25.3)).in_mode(2));
    shown.push(Shown::filled('I', 12.0, (60.25, 25.3)).in_mode(7));
    shown.push(Shown::filled('a', 12.0, (90.4, 25.3)));
    shown.push(Shown::filled('I', 30.0, (120.3, 8.2)));
    shown.push(Shown::filled('-', 48.0, (140.1, 10.6)));
    shown.push(Shown::filled('I', 24.0, (215.0, 5.0)).turned(QUARTER));
    shown
}

/// Text darkening leaves alone: stroked, filled and stroked, filling and
/// clipping, stroking and clipping, and clipping, in black and in the
/// pattern; Type 3 glyphs; and glyphs filled at 30 points and more, upright,
/// turned and tilted, which at 1x and above are past 24 pixels an em.
fn undarkened() -> Vec<Shown> {
    let mut shown = Vec::new();
    for (i, mode) in [1u8, 2, 4, 5, 6, 7].into_iter().enumerate() {
        let x = 8.3 + 30.0 * i as f64;
        shown.push(Shown::filled('I', 10.0, (x, 50.6)).in_mode(mode));
        shown.push(Shown::filled('-', 12.0, (x + 6.0, 45.2)).in_mode(mode));
        shown.push(
            Shown::filled('I', 11.0, (x + 14.0, 50.6))
                .in_mode(mode)
                .in_paint(Paint::Pattern),
        );
    }
    shown.push(Shown::filled('a', 9.0, (8.2, 30.3)));
    shown.push(Shown::filled('a', 14.0, (20.7, 30.3)).turned(QUARTER));
    shown.push(Shown::filled('I', 30.0, (40.3, 5.2)));
    shown.push(Shown::filled('-', 36.0, (52.6, 12.7)));
    shown.push(Shown::filled('I', 30.0, (120.4, 30.35)).turned(QUARTER));
    shown.push(Shown::filled('-', 30.0, (140.15, 6.4)).turned(TILTED));
    shown.push(Shown::filled('I', 40.0, (100.2, 4.1)).in_paint(Paint::Pattern));
    shown
}

/// The coverage of a grey page's pixel `(x, y)`, black on white: 255 less
/// its byte, and none outside the page.
fn coverage(bitmap: &Bitmap, x: i64, y: i64) -> u32 {
    let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
        return 0;
    };
    if x >= bitmap.width as usize || y >= bitmap.height as usize {
        return 0;
    }
    255 - u32::from(bitmap.data[y * bitmap.stride + x])
}

/// The width, in pixels, of what row `row` crosses from column `from` up to
/// `to`.
fn along_row(bitmap: &Bitmap, row: i64, from: i64, to: i64) -> f64 {
    let sum: u32 = (from..to).map(|x| coverage(bitmap, x, row)).sum();
    f64::from(sum) / 255.0
}

/// The height, in pixels, of what column `column` crosses from row `from` up
/// to `to`.
fn along_column(bitmap: &Bitmap, column: i64, from: i64, to: i64) -> f64 {
    let sum: u32 = (from..to).map(|y| coverage(bitmap, column, y)).sum();
    f64::from(sum) / 255.0
}

/// A stem measured: what it is, its width read from the page, its width by
/// the design, and how far apart the two may be.
struct Measured {
    what: String,
    got: f64,
    want: f64,
    within: f64,
}

/// The stem `glyph` draws, measured on `bitmap`, a page `height` points tall
/// drawn at `scale`, and its width by the design, darkened or not. A
/// vertical stem is read across the row through its middle and a horizontal
/// one down the column through its middle, two pixels past each side.
fn measure(bitmap: &Bitmap, height: f64, scale: f64, glyph: &Shown, darkened: bool) -> Measured {
    let size = glyph.size;
    let (across, down) = if darkened {
        amount(size * scale)
    } else {
        (0.0, 0.0)
    };
    let em = |units: i16| f64::from(units) / 1000.0 * size;
    let (x, y) = glyph.at;
    let row = |user_y: f64| ((height - user_y) * scale).floor() as i64;
    let column = |user_x: f64| (user_x * scale).floor() as i64;
    let span = |low: f64, high: f64| {
        (
            (low * scale).floor() as i64 - 2,
            (high * scale).ceil() as i64 + 3,
        )
    };
    let what = format!(
        "{} at {size} points, {:?}, turned {:?}",
        glyph.ch, glyph.paint, glyph.turn
    );
    match (glyph.ch, glyph.turn == QUARTER) {
        ('I', false) => {
            let (width, tall) = (em(VERTICAL.0), em(VERTICAL.1));
            let (from, to) = span(x, x + width);
            Measured {
                what,
                got: along_row(bitmap, row(y + tall / 2.0), from, to),
                want: width * scale + 2.0 * across,
                within: ACROSS_TOLERANCE,
            }
        }
        ('-', false) => {
            let (long, thick) = (em(HORIZONTAL.0), em(HORIZONTAL.1));
            let (from, to) = span(height - y - thick, height - y);
            Measured {
                what,
                got: along_column(bitmap, column(x + long / 2.0), from, to),
                want: thick * scale + 2.0 * down,
                within: DOWN_TOLERANCE,
            }
        }
        ('I', true) => {
            // A quarter turn lays the stem along the page's x, its width
            // down: the glyph's own vertical stem still takes across.
            let (width, tall) = (em(VERTICAL.0), em(VERTICAL.1));
            let (from, to) = span(height - y - width, height - y);
            Measured {
                what,
                got: along_column(bitmap, column(x - tall / 2.0), from, to),
                want: width * scale + 2.0 * across,
                within: DOWN_TOLERANCE,
            }
        }
        _ => panic!("{what} is not a stem this test measures"),
    }
}

/// `options` with darkening `on`.
fn darkening(options: &RenderOptions, on: bool) -> RenderOptions {
    RenderOptions {
        stem_darkening: on,
        ..options.clone()
    }
}

/// Grey at 1x and 1.5x, and stripes at 1x and at 1.25x in the other order.
fn renders() -> [(&'static str, RenderOptions); 4] {
    let grey = |scale| RenderOptions {
        scale,
        format: PixelFormat::Gray8,
        ..RenderOptions::default()
    };
    let stripes = |scale, order| RenderOptions {
        scale,
        subpixel: Some(order),
        ..RenderOptions::default()
    };
    [
        ("grey at 1x", grey(1.0)),
        ("grey at 1.5x", grey(1.5)),
        ("RGB stripes at 1x", stripes(1.0, SubpixelOrder::Rgb)),
        ("BGR stripes at 1.25x", stripes(1.25, SubpixelOrder::Bgr)),
    ]
}

/// **A stem's width at 8 to 16 pixels an em is the designed amount**
/// (FT-04a.3): at each whole size from 8 to 16 pixels an em, a vertical stem
/// darkened is its own width plus twice the table's `across` within 1/64 of a
/// pixel, and a horizontal one its height plus twice `down` within 9/128;
/// a stem turned a quarter turn still gains twice `across` on its own width,
/// read down a column. Each holds drawn from the glyph's mask in black and
/// drawn as a path in the pattern, and undarkened each stem is its own width
/// within the same tolerance, which is the measurement holding.
#[test]
fn stem_width_at_8_to_16_px_is_the_designed_amount() {
    for size in 8..=16 {
        let size = f64::from(size);
        let shown = stem_glyphs(size);
        let document = Document::open(page(&shown, STEM_PAGE)).expect("it opens");
        let page = document.page(0).expect("a page");
        let grey = RenderOptions {
            format: PixelFormat::Gray8,
            ..RenderOptions::default()
        };
        for on in [false, true] {
            let bitmap = page.render(&darkening(&grey, on));
            assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
            assert_eq!(bitmap.format, PixelFormat::Gray8);
            for glyph in &shown {
                let Measured {
                    what,
                    got,
                    want,
                    within,
                } = measure(&bitmap, STEM_PAGE.1, 1.0, glyph, on);
                assert!(
                    (got - want).abs() <= within,
                    "{what}, darkened {on}: {got} pixels against {want}, within {within}"
                );
            }
        }
    }
}

/// **Darkening off changes no pixel** (FT-04a.3): the option is off by
/// default, and with it off the specimen page — every route darkening takes
/// and every one it leaves alone — renders, in grey and in stripes, the very
/// bytes it rendered before darkening existed, whose fingerprints are pinned
/// here. Turned on, it changes no pixel of what it does not darken: text
/// stroked or clipping, a Type 3 glyph's procedure, and glyphs at 24 pixels
/// an em and more.
#[test]
fn darkening_off_changes_no_pixel() {
    assert!(!RenderOptions::default().stem_darkening, "off by default");

    // Recorded from the renderer before darkening existed.
    let pins = [
        "ece4c92ccba2b938605f90efa55e44ebcb47ab5be9619f499c9a233a7b647090",
        "2b4793b6acbdd4c8ac83bbf30f08a9796acb2b9af478e4dd7b12caaa9d534392",
        "9bc8c4556fa3a9485cbcb20d67ff2425e477147d23af196d9b4f06e970a29eb0",
        "95ff06669f995b4a07b5064a954dc50da0ce8feac0eb6791c64250e0153e93a4",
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
            "{what}: the specimen page as it rendered before darkening existed"
        );
        let off = specimen.render(&darkening(&options, false));
        assert_eq!(off.data, default.data, "{what}: off is the default");
    }

    let document = Document::open(page(&undarkened(), UNDARKENED_PAGE)).expect("it opens");
    let left_alone = document.page(0).expect("a page");
    for (what, options) in renders() {
        let off = left_alone.render(&darkening(&options, false));
        let on = left_alone.render(&darkening(&options, true));
        assert!(off.warnings.is_empty(), "{what}: {:?}", off.warnings);
        assert!(ink(&off) > 0, "{what}: the page draws");
        assert_eq!(
            fingerprint(&on),
            fingerprint(&off),
            "{what}: darkening changed text it leaves alone"
        );
    }
}

/// **A darkened page tiles byte-equal to itself** (FT-04a.3, ruling 5): the
/// specimen page darkened, in grey at 1x and 1.5x and in stripes at 1x and
/// 1.25x, rendered whole and again a tile at a time — tiles of 13 pixels,
/// which cut through its glyphs, and of 48 — is the same bytes in every tile
/// as the page under it. Each darkened page differs from the page drawn
/// plain, so the darkening is there to be tiled.
#[test]
fn a_darkened_page_tiles_byte_equal_to_itself() {
    let document = Document::open(page(&specimen(), SPECIMEN_PAGE)).expect("it opens");
    let specimen = document.page(0).expect("a page");
    for (what, options) in renders() {
        let options = darkening(&options, true);
        let whole = specimen.render(&options);
        assert!(whole.warnings.is_empty(), "{what}: {:?}", whole.warnings);
        let plain = specimen.render(&darkening(&options, false));
        assert_ne!(whole.data, plain.data, "{what}: darkening changes the page");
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
