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

/// A one-page document of `width` by `height` points drawing one image
/// XObject over the whole page, 1:1 at 72 dpi: its dictionary's keys past
/// its kind and size `keys`, and its stream `data`.
fn page_with_image(width: u32, height: u32, keys: &str, data: &[u8]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let mut object = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    object(&mut out, b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>");
    object(
        &mut out,
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] \
             /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>"
        )
        .as_bytes(),
    );
    let content = format!("q {width} 0 0 {height} 0 0 cm /Im0 Do Q");
    object(
        &mut out,
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
        .as_bytes(),
    );
    let mut image = format!(
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} {keys} \
         /Length {} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    image.extend_from_slice(data);
    image.extend_from_slice(b"\nendstream");
    object(&mut out, &image);
    let start = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for at in &offsets {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// Sixteen-bit samples, big-endian, as a stream holds them.
fn big_endian(samples: &[u32]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|&s| (s as u16).to_be_bytes())
        .collect()
}

/// **A sixteen-bit image keeps its samples** (RC-07.12): an image of
/// `/BitsPerComponent 16`, in DeviceRGB and in DeviceCMYK, drawn 1:1 on a
/// 16-bit page comes back as its samples through its colour space, each
/// pixel `q16` of the light its components give — the components
/// themselves, and 8.6.4.4's `(1 − c)(1 − k)` — computed here from the
/// samples; an 8-bit render reads them as it always has.
#[test]
fn a_sixteen_bit_image_keeps_its_samples() {
    let raw = |x: u32, y: u32, c: u32| (x * 13_001 + y * 4_099 + c * 21_871 + 1_234) % 65_536;
    let fraction = |s: u32| f64::from(s) / 65_535.0;

    let rgb: Vec<u32> = (0..4)
        .flat_map(|y| (0..4).flat_map(move |x| (0..3).map(move |c| raw(x, y, c))))
        .collect();
    let (_, wide) = both(&page_with_image(
        4,
        4,
        "/ColorSpace /DeviceRGB /BitsPerComponent 16",
        &big_endian(&rgb),
    ));
    let mut refined = 0;
    for y in 0..4 {
        for x in 0..4 {
            for c in 0..3 {
                let expected = q16(fraction(raw(x, y, c)));
                let got = sample(&wide, x, y, c as usize);
                assert_eq!(got, expected, "DeviceRGB at ({x}, {y}), channel {c}");
                refined += usize::from(got % 257 != 0);
            }
        }
    }
    assert!(refined > 0, "an image that refines no byte shows nothing");

    let cmyk: Vec<u32> = (0..4)
        .flat_map(|y| (0..4).flat_map(move |x| (0..4).map(move |c| raw(x, y, c) / 3)))
        .collect();
    let (_, wide) = both(&page_with_image(
        4,
        4,
        "/ColorSpace /DeviceCMYK /BitsPerComponent 16",
        &big_endian(&cmyk),
    ));
    for y in 0..4 {
        for x in 0..4 {
            let ink = |c: u32| fraction(raw(x, y, c) / 3);
            let k = ink(3);
            for c in 0..3 {
                let expected = q16((1.0 - ink(c)) * (1.0 - k));
                assert_eq!(
                    sample(&wide, x, y, c as usize),
                    expected,
                    "DeviceCMYK at ({x}, {y}), channel {c}"
                );
            }
        }
    }
}

/// The samples `sixteen_bit/deep_ramp.j2k` holds, row-major: a byte of
/// position on top of a byte of scramble, so every high byte and every low
/// byte differs from its neighbours'.
fn deep_ramp() -> Vec<u32> {
    (0..16u32)
        .flat_map(|y| (0..16u32).map(move |x| 256 * (x * 16 + y) + (x * 37 + y * 11 + 5) % 256))
        .collect()
}

/// **A high-precision JPEG 2000 image keeps its samples** (RC-07.12): a
/// codestream of sixteen bits a sample drawn 1:1 on a 16-bit page comes back
/// as its samples, where an 8-bit render keeps the high byte alone. In the
/// codestream's own grey each pixel is its sample exactly, held to that high
/// byte. Through a `/Separation`, whose tint transform reads `1 − t` onto
/// DeviceGray, each pixel is `q16` of that light: a space other than the
/// device space of the codestream's components reads the samples at their
/// own precision.
///
/// The codestream, `sixteen_bit/deep_ramp.j2k`, was written once from
/// [`deep_ramp`]'s samples by Pillow 13.0.0's JPEG 2000 writer over OpenJPEG
/// 2.5.4, reversibly: `Image.frombytes("I;16", (16, 16), samples).save(path,
/// "JPEG2000", irreversible=False, no_jp2=True)`, the samples little-endian.
/// The test holds the render to `deep_ramp`, so the tool supplied an input
/// and decides nothing (ruling 13).
#[test]
fn a_high_precision_jpx_keeps_its_samples() {
    let codestream = include_bytes!("sixteen_bit/deep_ramp.j2k");
    let samples = deep_ramp();

    let (narrow, wide) = both(&page_with_image(16, 16, "/Filter /JPXDecode", codestream));
    let mut refined = 0;
    for y in 0..16u32 {
        for x in 0..16u32 {
            let s = samples[(y * 16 + x) as usize];
            assert_eq!(
                u32::from(component(&narrow, x, y, 0)),
                s >> 8,
                "the 8-bit render's high byte at ({x}, {y})"
            );
            for c in 0..3 {
                assert_eq!(
                    sample(&wide, x, y, c),
                    s,
                    "its own grey at ({x}, {y}), channel {c}"
                );
            }
            refined += usize::from(s % 257 != 0);
        }
    }
    assert!(refined > 0, "a ramp that refines no byte shows nothing");

    let (_, wide) = both(&page_with_image(
        16,
        16,
        "/ColorSpace [/Separation /Ink /DeviceGray \
         << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>] /Filter /JPXDecode",
        codestream,
    ));
    for y in 0..16u32 {
        for x in 0..16u32 {
            let s = samples[(y * 16 + x) as usize];
            assert_eq!(
                sample(&wide, x, y, 0),
                q16(1.0 - f64::from(s) / 65_535.0),
                "through the /Separation at ({x}, {y})"
            );
        }
    }
}

/// An 8×8 grey JPEG of twelve bits a sample (T.81 B.2.2, an SOF1 frame), made
/// here byte by byte: quantisation by ones, one DC code standing for category
/// 6 and one AC code for the end of block, and a block whose DC is 56 and
/// whose AC terms are all zero. Its sample is the middle level 2 048 plus the
/// transform's two floored products of that DC, 6, so 2 054 at every pixel:
/// a value whose low four bits narrowing to eight drops, `2 054 >> 4` being
/// the byte 128 an 8-bit render draws.
fn twelve_bit_jpeg() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    out.extend_from_slice(&[1; 64]);
    out.extend_from_slice(&[
        0xFF, 0xC1, 0x00, 0x0B, 0x0C, 0x00, 0x08, 0x00, 0x08, 0x01, 0x01, 0x11, 0x00,
    ]);
    for (class, symbol) in [(0x00, 6), (0x10, 0)] {
        out.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, class]);
        let mut counts = [0u8; 16];
        counts[1] = 1;
        out.extend_from_slice(&counts);
        out.push(symbol);
    }
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    // The DC code `00`, its six bits `111000`, the end of block `00`, and
    // ones to the byte.
    out.extend_from_slice(&[0b0011_1000, 0b0011_1111]);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// **A twelve-bit JPEG keeps its precision on a 16-bit page** (RC-07.13):
/// the frame's sample, 2 054 of 4 095, drawn in its own grey comes back as
/// `q16(2 054 / 4 095)` held to the 8-bit render's byte rather than that byte
/// widened; under a reversing `/Decode` as its negative; and through a
/// `/Separation` whose tint `t` gives the grey `1 − t` as `q16(1 − t)` held
/// to its byte. The 8-bit render draws the narrowed byte as it always has.
#[test]
fn a_twelve_bit_jpeg_keeps_its_precision_on_a_sixteen_bit_page() {
    let jpeg = twelve_bit_jpeg();
    let level = 2_054.0 / 4_095.0;
    let keys = |more: &str| format!("/BitsPerComponent 8 /Filter /DCTDecode {more}");

    let (narrow, wide) = both(&page_with_image(
        8,
        8,
        &keys("/ColorSpace /DeviceGray"),
        &jpeg,
    ));
    assert_eq!(component(&narrow, 3, 3, 0), 128, "the narrowed byte");
    held_everywhere(&narrow, &wide, "its own grey", |_, _| q16(level));
    assert_eq!(sample(&wide, 3, 3, 0), 32_872, "q16(2 054 / 4 095)");
    assert_ne!(sample(&wide, 3, 3, 0), 257 * 128, "not the byte widened");

    let (narrow, wide) = both(&page_with_image(
        8,
        8,
        &keys("/ColorSpace /DeviceGray /Decode [1 0]"),
        &jpeg,
    ));
    assert_eq!(component(&narrow, 3, 3, 0), 127, "the byte turned");
    held_everywhere(&narrow, &wide, "its own grey turned", |_, _| {
        65_535 - q16(level)
    });

    let (narrow, wide) = both(&page_with_image(
        8,
        8,
        &keys(
            "/ColorSpace [/Separation /Ink /DeviceGray \
             << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>]",
        ),
        &jpeg,
    ));
    held_everywhere(&narrow, &wide, "through the /Separation", |_, _| {
        q16(1.0 - level)
    });
    assert_ne!(
        sample(&wide, 3, 3, 0),
        257 * u32::from(component(&narrow, 3, 3, 0)),
        "not the byte widened"
    );
}

/// **An inline image keeps the precision a named one does** (8.9.7): the samples of a
/// sixteen-bit image and those of a twelve-bit JPEG, drawn from the content stream
/// itself, give a 16-bit page the pixels they give it from an object of their own.
#[test]
fn an_inline_image_keeps_the_precision_of_a_named_one() {
    let deep: Vec<u32> = (0..48).map(|at| (at * 13_001 + 1_234) % 65_536).collect();
    let jpeg = twelve_bit_jpeg();
    for (what, side, components, named, inline, data) in [
        (
            "sixteen bits in DeviceRGB",
            4,
            3,
            "/ColorSpace /DeviceRGB /BitsPerComponent 16",
            "/CS /RGB /BPC 16",
            big_endian(&deep),
        ),
        (
            "a JPEG of twelve bits",
            8,
            1,
            "/ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode",
            "/CS /G /BPC 8 /F /DCT",
            jpeg,
        ),
    ] {
        let (_, named) = both(&page_with_image(side, side, named, &data));
        let size = f64::from(side);
        let mut content =
            format!("q {side} 0 0 {side} 0 0 cm BI /W {side} /H {side} {inline} ID ").into_bytes();
        content.extend_from_slice(&data);
        content.extend_from_slice(b"\nEI Q");
        let mut builder = DocumentBuilder::new();
        builder.add_page(size, size, |page| page.raw(&content));
        let (_, inline) = both(&built(what, builder));
        assert_eq!(inline.data, named.data, "{what}");
        let low = (0..components).any(|c| sample(&inline, 1, 1, c) % 257 != 0);
        assert!(low, "{what}: a page of bytes widened shows nothing");
    }
}
