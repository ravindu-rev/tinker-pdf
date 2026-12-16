//! The facade at sixteen bits a component (RC-07.9,
//! `docs/design/sixteen-bit.md`, "The page, the facade, and the output until
//! FO-05").
//!
//! A page asked for in a 16-bit format comes back at two bytes a component,
//! and its top bytes are the bytes the 8-bit format's render holds: every page
//! `render_support` builds, in every format family, is held to that, its PNG
//! included. The low bytes are the design's arithmetic: for a half-covered
//! edge, a fill and a group at half opacity, the blend grid and a soft mask's
//! transfer function, each value is computed here from the design's closed
//! forms — the coverage `16·units`, `q16`, the composite, 11.3.5's clauses and
//! `/TR` at 65 536 entries — and held to the 8-bit render's byte, which is the
//! only thing read off the engine.

mod written_support;

mod render_support;

use render_support::{
    axial_page, blend_cell_origin, blend_grid_page, byte, image_page, intents_page,
    jpeg_minified_page, jpx_minified_page, pen_page, radial_page, BLEND_BACKDROPS, BLEND_CELL,
    BLEND_SOURCE, MODES, SIZE,
};
use tinker_pdf::{
    Bitmap, BlendMode, DeviceSpace, Document, DocumentBuilder, ExtGState, FormXObject, Function,
    MaskKind, PixelFormat, RenderOptions, StateMask, TransparencyGroup,
};

// ---- the design's arithmetic, written here ------------------------------------

/// `hold(S, v)`: `S` clamped into `256·v ..= 256·v + 255`.
fn hold(value: u32, byte: u8) -> u32 {
    let low = 256 * u32::from(byte);
    value.clamp(low, low + 255)
}

/// A pixel's coverage at sixteen bits from the filler's units, 4 096 a whole
/// pixel: `min(16·units, 65 535)`.
fn coverage16(units: u32) -> u32 {
    (16 * units).min(65_535)
}

/// An operation's alpha at sixteen bits: `q16(a) = hold(round(65 535·a),
/// q8(a))`, `q8(a)` the 8-bit level `round(255·a)`.
fn q16(alpha: f64) -> u32 {
    hold((alpha * 65_535.0).round() as u32, byte(alpha))
}

/// A flat colour component as the renderer resolves it at sixteen bits, as a
/// fraction of 65 535: today its byte widened, `257·b`.
fn resolved16(value: f64) -> f64 {
    f64::from(257 * u32::from(byte(value))) / 65_535.0
}

/// 11.3.5's separable blend functions, transcribed from the clause.
fn blend(mode: BlendMode, b: f64, s: f64) -> f64 {
    match mode {
        BlendMode::Normal => s,
        BlendMode::Multiply => b * s,
        BlendMode::Screen => b + s - b * s,
        BlendMode::Overlay => blend(BlendMode::HardLight, s, b),
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        BlendMode::ColorDodge => {
            if b <= 0.0 {
                0.0
            } else if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        BlendMode::ColorBurn => {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - b) / s).min(1.0)
            }
        }
        BlendMode::HardLight => {
            if s <= 0.5 {
                b * (2.0 * s)
            } else {
                let d = 2.0 * s - 1.0;
                b + d - b * d
            }
        }
        BlendMode::SoftLight => {
            let d = if b <= 0.25 {
                ((16.0 * b - 12.0) * b + 4.0) * b
            } else {
                b.sqrt()
            };
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        BlendMode::Difference => (b - s).abs(),
        BlendMode::Exclusion => b + s - 2.0 * b * s,
        other => panic!("{other:?} is not one of the grid's separable modes"),
    }
}

// ---- helpers --------------------------------------------------------------------

/// The first page of `bytes`, rendered with `options`.
fn render_with(bytes: &[u8], options: &RenderOptions) -> Bitmap {
    Document::open(bytes.to_vec())
        .expect("the document opens")
        .page(0)
        .expect("a page")
        .render(options)
}

/// A bitmap's rows, packed: for a 16-bit bitmap each sample's top byte.
fn packed(bitmap: &Bitmap) -> Vec<u8> {
    let row = bitmap.width as usize * bitmap.format.pixel_bytes();
    let step = if bitmap.format.is_wide() { 2 } else { 1 };
    let mut out = Vec::with_capacity(row / step * bitmap.height as usize);
    for y in 0..bitmap.height as usize {
        let start = y * bitmap.stride;
        out.extend(bitmap.data[start..start + row].iter().step_by(step));
    }
    out
}

/// Sample `i` of pixel `(x, y)` of a 16-bit bitmap.
fn sample(bitmap: &Bitmap, x: u32, y: u32, i: usize) -> u32 {
    let at = y as usize * bitmap.stride + x as usize * bitmap.format.pixel_bytes() + 2 * i;
    u32::from(u16::from_be_bytes([bitmap.data[at], bitmap.data[at + 1]]))
}

/// Component `i` of pixel `(x, y)` of an 8-bit bitmap.
fn component(bitmap: &Bitmap, x: u32, y: u32, i: usize) -> u8 {
    bitmap.data[y as usize * bitmap.stride + x as usize * bitmap.format.pixel_bytes() + i]
}

/// A built document's bytes, held to the validate-on-save helper as
/// authored.
fn built(label: &str, builder: DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// The same page at both depths in RGB: the 8-bit render and the 16-bit.
fn both(bytes: &[u8]) -> (Bitmap, Bitmap) {
    let at = |format| RenderOptions {
        format,
        ..RenderOptions::default()
    };
    let narrow = render_with(bytes, &at(PixelFormat::Rgb8));
    let wide = render_with(bytes, &at(PixelFormat::Rgb16));
    assert_eq!(wide.format, PixelFormat::Rgb16, "the format asked for");
    assert_eq!(packed(&wide), packed(&narrow), "the top bytes");
    (narrow, wide)
}

/// Asserts every sample of every pixel of a 16-bit page is `expected(x, y)`
/// held to the 8-bit page's byte, naming the first that is not.
#[track_caller]
fn held_everywhere(narrow: &Bitmap, wide: &Bitmap, what: &str, expected: impl Fn(u32, u32) -> u32) {
    for y in 0..wide.height {
        for x in 0..wide.width {
            for i in 0..3 {
                let today = component(narrow, x, y, i);
                assert_eq!(
                    sample(wide, x, y, i),
                    hold(expected(x, y), today),
                    "{what}: component {i} at ({x}, {y}), its byte {today}"
                );
            }
        }
    }
}

// ---- the exit tests -------------------------------------------------------------

/// **A 16-bit render tops out at the 8-bit render**: every analytic and
/// image page `render_support` builds — the axial and radial shadings, the
/// image, the blend grid, the pen, the minified JPEG and JPEG 2000 and the
/// intents — asked for in RGB, in RGBA on a transparent page straight and
/// premultiplied, in grey, blue first, and in ink with `allow_cmyk`, comes
/// back in the 16-bit format asked for with each sample's top byte the 8-bit
/// render's byte, and writes the 8-bit render's PNG.
#[test]
fn a_sixteen_bit_render_tops_out_at_the_eight_bit_render() {
    let pages = [
        ("the axial shading", axial_page()),
        ("the radial shading", radial_page()),
        ("the image", image_page()),
        ("the blend grid", blend_grid_page()),
        ("the pen", pen_page()),
        ("the minified JPEG", jpeg_minified_page()),
        ("the minified JPEG 2000", jpx_minified_page()),
        ("the intents", intents_page()),
    ];
    // The format, whether the page starts transparent, premultiplied, and
    // whether ink is asked for by name.
    let asks = [
        (PixelFormat::Rgb8, false, false, false),
        (PixelFormat::Rgba8, true, false, false),
        (PixelFormat::Rgba8, true, true, false),
        (PixelFormat::Gray8, false, false, false),
        (PixelFormat::Bgra8, true, false, false),
        (PixelFormat::CmykA8, false, false, true),
    ];
    for (what, bytes) in &pages {
        let document = Document::open(bytes.clone()).expect("the page opens");
        let page = document.page(0).expect("a page");
        for (format, transparent, premultiplied, allow_cmyk) in asks {
            let options = |format| RenderOptions {
                format,
                transparent,
                premultiplied,
                allow_cmyk,
                ..RenderOptions::default()
            };
            let what = format!("{what} in {format:?}, premultiplied {premultiplied}");
            let narrow = page.render(&options(format));
            let wide = page.render(&options(format.wide()));
            assert_eq!(narrow.format, format, "{what}");
            assert_eq!(wide.format, format.wide(), "{what}: the format asked for");
            assert_eq!(
                (wide.width, wide.height, wide.premultiplied),
                (narrow.width, narrow.height, narrow.premultiplied),
                "{what}"
            );
            assert_eq!(packed(&wide), packed(&narrow), "{what}: the top bytes");
            assert_eq!(wide.to_png(), narrow.to_png(), "{what}: the PNG");
        }
    }
}

/// **The low byte of each arithmetic fixture is its closed form**, computed
/// here and held to the 8-bit render's byte:
///
/// - **a half-covered edge**: black over white to `x = 8.5`, so column 8 is
///   2 048 units of 4 096 and composites `65 535 − 16·2 048`, the columns
///   before it black and those after it white;
/// - **a half-alpha fill**: black at `ca 0.5` over the whole page,
///   `65 535 − q16(0.5)`;
/// - **a group at half alpha**: an isolated group painting opaque black,
///   composited at `ca 0.5`, the same;
/// - **the blend grid**: each cell's centre is 11.3.5's clause at sixteen
///   bits over the colours as the renderer resolves them, within the one
///   level the integer forms round by (two for `SoftLight`, whose square root
///   rounds twice);
/// - **a soft mask's transfer function**: a luminosity mask painting grey 0.3
///   through `/TR` `x²`, read at 65 536 entries, `L²/65 535` rounded and held
///   to the 8-bit table's entry for `L`'s byte, and a black fill through it.
#[test]
fn the_low_byte_of_each_arithmetic_fixture_is_its_closed_form() {
    // A half-covered edge.
    let mut builder = DocumentBuilder::new();
    builder.add_page(SIZE, SIZE, |page| page.raw(b"0 g 0 0 8.5 16 re f"));
    let (narrow, wide) = both(&built("a half-covered edge", builder));
    held_everywhere(&narrow, &wide, "a half-covered edge", |x, _| match x {
        0..=7 => 0,
        8 => 65_535 - coverage16(2_048),
        _ => 65_535,
    });
    assert_eq!(
        sample(&wide, 8, 8, 0),
        32_767,
        "the edge's low byte refines"
    );

    // A half-alpha fill, and a group at half alpha.
    let half = ExtGState {
        fill_alpha: Some(0.5),
        ..ExtGState::default()
    };
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_ext_gstate(b"Half", &half));
    builder.add_page(SIZE, SIZE, |page| {
        page.raw(b"/Half gs 0 g 0 0 16 16 re f");
    });
    let (narrow, wide) = both(&built("a half-alpha fill", builder));
    held_everywhere(&narrow, &wide, "a half-alpha fill", |_, _| {
        65_535 - q16(0.5)
    });

    let mut builder = DocumentBuilder::new();
    assert!(builder.add_ext_gstate(b"Half", &half));
    assert!(builder.add_form(
        b"G",
        &FormXObject {
            bbox: [0.0, 0.0, SIZE, SIZE],
            matrix: None,
            group: Some(TransparencyGroup {
                color_space: DeviceSpace::Rgb,
                isolated: true,
                knockout: false,
            }),
            content: b"0 g 0 0 16 16 re f",
        }
    ));
    builder.add_page(SIZE, SIZE, |page| page.raw(b"/Half gs /G Do"));
    let (narrow, wide) = both(&built("a group at half alpha", builder));
    held_everywhere(&narrow, &wide, "a group at half alpha", |_, _| {
        65_535 - q16(0.5)
    });

    // The blend grid.
    let (narrow, wide) = both(&blend_grid_page());
    let half_cell = BLEND_CELL / 2.0;
    let mut refined = 0;
    for (index, mode) in MODES.iter().enumerate() {
        let (x, y) = blend_cell_origin(index);
        for (which, backdrop) in BLEND_BACKDROPS.iter().enumerate() {
            let px = x + which as f64 * half_cell + half_cell / 2.0;
            let py = y + BLEND_CELL / 2.0;
            let (column, row) = (px as u32, (f64::from(wide.height) - py) as u32);
            let clause = blend(*mode, resolved16(*backdrop), resolved16(BLEND_SOURCE));
            let today = component(&narrow, column, row, 0);
            let expected = hold((clause * 65_535.0).round() as u32, today);
            let got = sample(&wide, column, row, 0);
            let rounding = if *mode == BlendMode::SoftLight { 2 } else { 1 };
            assert!(
                got.abs_diff(expected) <= rounding,
                "{mode:?} over {backdrop}: {got} at sixteen bits, the clause {expected}"
            );
            refined += usize::from(got != 257 * u32::from(today));
        }
    }
    assert!(
        refined > 0,
        "a blend grid that refines no byte shows nothing"
    );

    // A soft mask's transfer function at 65 536 entries.
    let square = Function::Exponential {
        domain: [0.0, 1.0],
        c0: vec![0.0],
        c1: vec![1.0],
        n: 2.0,
    };
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_form(
        b"M",
        &FormXObject {
            bbox: [0.0, 0.0, SIZE, SIZE],
            matrix: None,
            group: Some(TransparencyGroup {
                color_space: DeviceSpace::Gray,
                isolated: true,
                knockout: false,
            }),
            content: b"0.3 g 0 0 16 16 re f",
        }
    ));
    assert!(builder.add_ext_gstate(
        b"Masked",
        &ExtGState {
            soft_mask: Some(StateMask::Group {
                kind: MaskKind::Luminosity,
                form: b"M",
                backdrop: None,
                transfer: Some(&square),
            }),
            ..ExtGState::default()
        }
    ));
    builder.add_page(SIZE, SIZE, |page| {
        page.raw(b"/Masked gs 0 g 0 0 16 16 re f");
    });
    let (narrow, wide) = both(&built("a soft mask's transfer", builder));
    // The mask's grey is its luminosity, a grey being its own; its byte's
    // entry in the 256 the facade samples is `round(255·(v/255)²)`.
    let light = resolved16(0.3) * 65_535.0;
    let entry = byte((f64::from(byte(0.3)) / 255.0).powi(2));
    let mask = hold((light * light / 65_535.0).round() as u32, entry);
    held_everywhere(&narrow, &wide, "a soft mask's transfer", |_, _| {
        65_535 - mask
    });
    assert_ne!(
        sample(&wide, 8, 8, 0),
        257 * u32::from(component(&narrow, 8, 8, 0)),
        "a transfer that refines no byte shows nothing"
    );
}
