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

mod icc_support;
mod render_support;

use icc_support::grey_profile;
use icc_support::reference::{shown, xyz_of, GreyProof, Model, D50};
use render_support::{
    axial_page, blend_cell_origin, blend_grid_page, byte, centre, image_page, intents_page,
    jpeg_minified_page, jpx_minified_page, pen_page, radial_page, AXIAL_AXIS, AXIAL_STOPS,
    BLEND_BACKDROPS, BLEND_CELL, BLEND_SOURCE, MODES, RADIAL_CENTRE, RADIAL_R0, RADIAL_R1,
    RADIAL_STOPS, SIZE,
};
use tinker_pdf::{
    Bitmap, BlendMode, CieSpace, DeviceSpace, Document, DocumentBuilder, ExtGState, FormXObject,
    Function, MaskKind, PixelFormat, RenderOptions, StateMask, TransparencyGroup,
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

/// A value in `0..=1` at sixteen bits, an operation's alpha or a component's
/// light: `q16(x) = hold(round(65 535·x), q8(x))`, `q8(x)` the byte
/// `round(255·x)`.
fn q16(value: f64) -> u32 {
    hold((value * 65_535.0).round() as u32, byte(value))
}

/// A flat colour component as the renderer resolves it at sixteen bits, as a
/// fraction of 65 535: `q16` of it (RC-07.11).
fn resolved16(value: f64) -> f64 {
    f64::from(q16(value)) / 65_535.0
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

/// Asserts every sample of a 16-bit page is `light`'s channel at sixteen
/// bits held to the 8-bit page's byte, `hold(round(65 535·light), byte)`,
/// within `within`, and that some sample refines its byte.
#[track_caller]
fn light_everywhere(narrow: &Bitmap, wide: &Bitmap, what: &str, light: [f64; 3], within: u32) {
    let mut refined = 0;
    for y in 0..wide.height {
        for x in 0..wide.width {
            for (i, value) in light.iter().enumerate() {
                let today = component(narrow, x, y, i);
                let expected = hold((value * 65_535.0).round() as u32, today);
                let got = sample(wide, x, y, i);
                assert!(
                    got.abs_diff(expected) <= within,
                    "{what}: component {i} at ({x}, {y}) is {got}, the colour {expected}"
                );
                refined += usize::from(got != 257 * u32::from(today));
            }
        }
    }
    assert!(
        refined > 0,
        "{what}: a colour that refines no byte shows nothing"
    );
}

/// **A flat colour keeps its low byte** (RC-07.11): a page filled in
/// DeviceGray, DeviceRGB, DeviceCMYK, an ICC-based grey and `/Lab`, stroked,
/// and painted through a stencil mask comes back at sixteen bits as the
/// colour's light at sixteen bits, computed here from its components and held
/// to the 8-bit page's byte.
///
/// - The device spaces exactly: the components, and 8.6.4.4's ink to light
///   `(1 − c)(1 − k)` for DeviceCMYK, each `q16`.
/// - The ICC grey through its profile's curve, as stored, onto D50's white
///   and shown in sRGB, within the fixed point the design compiles a
///   matrix/TRC transform to (`docs/design/icc.md`): its linear light is
///   whole 65 536ths, and the curve's entry, the matrix's entries and its
///   three truncated products move it by six of them at most, which the
///   encode's slope at that light carries to the shown value.
/// - `/Lab` through 8.6.5.4's relation over a D50 white and the same display,
///   within the two units an `f64` evaluation in another order moves by.
#[test]
fn a_flat_colour_keeps_its_low_byte() {
    let page = |content: &[u8], add: &dyn Fn(&mut DocumentBuilder), label: &str| {
        let mut builder = DocumentBuilder::new();
        add(&mut builder);
        let content = content.to_vec();
        builder.add_page(SIZE, SIZE, move |page| page.raw(&content));
        both(&built(label, builder))
    };
    let none = |_: &mut DocumentBuilder| {};

    let (narrow, wide) = page(b"0.3 g 0 0 16 16 re f", &none, "a DeviceGray fill");
    light_everywhere(&narrow, &wide, "DeviceGray", [0.3; 3], 0);

    let (narrow, wide) = page(b"0.2 0.45 0.7 rg 0 0 16 16 re f", &none, "a DeviceRGB fill");
    light_everywhere(&narrow, &wide, "DeviceRGB", [0.2, 0.45, 0.7], 0);

    // The same colour stroked over the whole page, and through a stencil
    // mask, an inline image of one painted sample, spread over it.
    let (narrow, wide) = page(
        b"0.2 0.45 0.7 RG 32 w 0 8 m 16 8 l S",
        &none,
        "a DeviceRGB stroke",
    );
    light_everywhere(&narrow, &wide, "a stroke", [0.2, 0.45, 0.7], 0);
    let (narrow, wide) = page(
        b"0.2 0.45 0.7 rg q 16 0 0 16 0 0 cm BI /W 1 /H 1 /IM true ID \x00\nEI Q",
        &none,
        "a stencil",
    );
    light_everywhere(&narrow, &wide, "a stencil", [0.2, 0.45, 0.7], 0);

    let (c, m, y, k) = (0.1, 0.3, 0.5, 0.2);
    let (narrow, wide) = page(
        b"0.1 0.3 0.5 0.2 k 0 0 16 16 re f",
        &none,
        "a DeviceCMYK fill",
    );
    let ink = [
        (1.0 - c) * (1.0 - k),
        (1.0 - m) * (1.0 - k),
        (1.0 - y) * (1.0 - k),
    ];
    light_everywhere(&narrow, &wide, "DeviceCMYK", ink, 0);

    let icc = |builder: &mut DocumentBuilder| {
        assert!(builder.add_icc_color_space(b"G", &grey_profile(), 1));
    };
    let (narrow, wide) = page(b"/G cs 0.4 sc 0 0 16 16 re f", &icc, "an ICC grey fill");
    let grey = GreyProof::new();
    let linear = 0.4f64.powf(grey.gamma);
    let slope = 1.055 / 2.4 * linear.powf(1.0 / 2.4 - 1.0);
    let fixed_point = (6.0 * slope * 65_535.0 / 65_536.0).ceil() as u32 + 1;
    light_everywhere(
        &narrow,
        &wide,
        "the ICC grey",
        grey.display(&[0.4]),
        fixed_point,
    );

    let lab = |builder: &mut DocumentBuilder| {
        assert!(builder.add_cie_color_space(
            b"L",
            &CieSpace::Lab {
                white: D50,
                black: [0.0; 3],
                range: [-100.0, 100.0, -100.0, 100.0],
            }
        ));
    };
    let (narrow, wide) = page(b"/L cs 60 20 -30 sc 0 0 16 16 re f", &lab, "a /Lab fill");
    light_everywhere(
        &narrow,
        &wide,
        "/Lab",
        shown(xyz_of([60.0, 20.0, -30.0])),
        2,
    );
}

/// **A gradient ramps at sixteen bits** (RC-07.11): every pixel of
/// `render_support`'s axial and radial pages, at sixteen bits, is `q16` of
/// the colour the clause gives at the pixel's centre, computed here as
/// `render_analytic.rs` computes the 8-bit page: the projection onto the
/// axis, or the distance between the circles. It is within the one unit by
/// which a parameter at a byte's boundary moves it.
#[test]
fn a_gradient_ramps_at_sixteen_bits() {
    let check =
        |what: &str, wide: &Bitmap, t_at: &dyn Fn(f64, f64) -> f64, stops: ([f64; 3], [f64; 3])| {
            let (c0, c1) = stops;
            let mut refined = 0;
            for y in 0..wide.height {
                for x in 0..wide.width {
                    let (px, py) = centre(x, y);
                    let t = t_at(px, py).clamp(0.0, 1.0);
                    for i in 0..3 {
                        let expected = q16(c0[i] + t * (c1[i] - c0[i]));
                        let got = sample(wide, x, y, i);
                        assert!(
                        got.abs_diff(expected) <= 1,
                        "{what}: component {i} at ({x}, {y}), t = {t}: {got}, the clause {expected}"
                    );
                        refined += usize::from(got % 257 != 0);
                    }
                }
            }
            assert!(
                refined > 0,
                "{what}: a gradient that refines no byte shows nothing"
            );
        };

    let (_, wide) = both(&axial_page());
    let axis = AXIAL_AXIS;
    let (dx, dy) = (axis[2] - axis[0], axis[3] - axis[1]);
    let length_squared = dx * dx + dy * dy;
    check(
        "the axial shading",
        &wide,
        &|px, py| ((px - axis[0]) * dx + (py - axis[1]) * dy) / length_squared,
        AXIAL_STOPS,
    );

    let (_, wide) = both(&radial_page());
    check(
        "the radial shading",
        &wide,
        &|px, py| {
            let distance = ((px - RADIAL_CENTRE.0).powi(2) + (py - RADIAL_CENTRE.1).powi(2)).sqrt();
            (distance - RADIAL_R0) / (RADIAL_R1 - RADIAL_R0)
        },
        RADIAL_STOPS,
    );
}
