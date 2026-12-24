//! The device-dependent graphics state, applied
//! (`docs/design/device-dependent-state.md`): each key a `gs` stores, drawn
//! as its clause says, every effect computed here from the clause rather
//! than read back from the engine.
//!
//! Every fixture draws pixel-aligned shapes at 72 dpi, so each object covers
//! whole pixels and none partly: the clause's per-point rules (11.7.5.2)
//! then have one answer at every pixel, which these tests compute.

use tinker_pdf::{Bitmap, Document, PixelFormat, PixelRegion, RenderOptions};

mod render_support;
mod written_support;

/// A one-page document `width` by `height` points, its resources `resources`
/// (object 4) and its content `content` (object 5), with `extra` as objects 6
/// onward for the resources to name.
fn page(width: u32, height: u32, resources: &str, content: &str, extra: &[String]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Resources 4 0 R \
             /Contents 5 0 R >>"
        ),
        resources.to_string(),
        stream("", content),
    ];
    objects.extend(extra.iter().cloned());
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A stream object of `dict`'s entries and `body`.
fn stream(dict: &str, body: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{body}\nendstream",
        body.len()
    )
}

/// A type 4 (PostScript calculator) function of one input over `[0 1]`.
fn calculator(program: &str) -> String {
    stream("/FunctionType 4 /Domain [0 1] /Range [0 1]", program)
}

/// [`calculator`] with outputs in `[-1 1]`: an undercolour removal, which
/// 10.4.2.4 lets return "even a negative amount", and which `/Range [0 1]`
/// would clip to none (7.10.1).
fn signed_calculator(program: &str) -> String {
    stream("/FunctionType 4 /Domain [0 1] /Range [-1 1]", program)
}

fn render(bytes: Vec<u8>, options: &RenderOptions) -> Bitmap {
    Document::open(bytes)
        .expect("the document opens")
        .page(0)
        .expect("a page")
        .render(options)
}

fn options(format: PixelFormat) -> RenderOptions {
    RenderOptions {
        format,
        allow_cmyk: format == PixelFormat::CmykA8,
        ..RenderOptions::default()
    }
}

/// A curve of one input as the engine samples a transfer function: 256
/// entries, each the function at `i / 255` clamped to `[0 1]`, rounded.
fn table(curve: fn(f64) -> f64) -> [u8; 256] {
    core::array::from_fn(|i| {
        let x = f64::from(i as u8) / 255.0;
        let v = curve(x);
        let v = if v.is_finite() { v } else { x };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

// The four curves, each a calculator whose arithmetic is IEEE's own, so the
// test computes exactly what the function returns, in Table 42's operators
// alone: it has no `min`, so the doubling holds itself to 1 with `gt` and
// `if`.
const INVERT: &str = "{ 1 exch sub }";
fn invert(x: f64) -> f64 {
    1.0 - x
}
const SQUARE: &str = "{ dup mul }";
fn square(x: f64) -> f64 {
    x * x
}
const HALF: &str = "{ 0.5 mul 0.25 add }";
fn half(x: f64) -> f64 {
    x * 0.5 + 0.25
}
const DOUBLE: &str = "{ 2 mul dup 1 gt { pop 1 } if }";
fn double(x: f64) -> f64 {
    (x * 2.0).min(1.0)
}

/// Objects 6 to 9: the four curves.
fn curves() -> Vec<String> {
    [INVERT, SQUARE, HALF, DOUBLE].map(calculator).to_vec()
}

/// The pixel rectangle `[x0, x1) × [y0, y1)` a PDF rectangle of `x`, `y`,
/// `w`, `h` points covers on a page `height` points tall at 72 dpi.
fn pixels(x: u32, y: u32, w: u32, h: u32, height: u32) -> (u32, u32, u32, u32) {
    (x, height - y - h, x + w, height - y)
}

fn inside(rect: (u32, u32, u32, u32), x: u32, y: u32) -> bool {
    x >= rect.0 && x < rect.2 && y >= rect.1 && y < rect.3
}

/// `without`, with every pixel `mapped` says is covered passed through `map`.
fn expected(
    without: &Bitmap,
    mapped: impl Fn(u32, u32) -> bool,
    map: impl Fn(&mut [u8]),
) -> Vec<u8> {
    let n = without.components();
    let mut data = without.data.clone();
    for y in 0..without.height {
        for x in 0..without.width {
            if mapped(x, y) {
                let at = y as usize * without.stride + x as usize * n;
                map(&mut data[at..at + n]);
            }
        }
    }
    data
}

/// An RGB image of two by two samples, object 10, and an axial shading,
/// object 11, for the fill, image and shading page.
fn image_and_shading() -> Vec<String> {
    vec![
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode",
            "C83214 1478DC 50A03C F0C850>",
        ),
        "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [42 0 58 0] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0.1 0.8 0.3] /C1 [0.9 0.2 0.6] /N 1 >> \
         /Extend [true true] >>"
            .to_string(),
    ]
}

/// A fill, an image and a shading, side by side on a 60 by 40 page, after
/// `/T gs`.
const OBJECTS: &str = "/T gs 0.2 0.6 0.9 rg 2 2 16 16 re f \
                       q 16 0 0 16 22 2 cm /Im0 Do Q \
                       q 42 2 16 16 re W n /Sh0 sh Q";

/// The three objects' pixels.
fn objects_cover(x: u32, y: u32) -> bool {
    [2, 22, 42]
        .iter()
        .any(|x0| inside(pixels(*x0, 2, 16, 16, 40), x, y))
}

fn objects_page(transfer: &str) -> Vec<u8> {
    let mut extra = curves();
    extra.extend(image_and_shading());
    page(
        60,
        40,
        &format!(
            "<< /ExtGState << /T << {transfer} >> >> /XObject << /Im0 10 0 R >> \
             /Shading << /Sh0 11 0 R >> >>"
        ),
        OBJECTS,
        &extra,
    )
}

/// **A transfer function maps each component of what is painted through its
/// curve** (10.5): a fill, an image and a shading under one function and
/// under four render as the page without them with each covered pixel passed
/// through the curves; `/TR2` wins over `/TR`; `/Identity` and `/Default` move
/// no byte; a light page uses the first three functions, a grey one the
/// fourth, and an ink page all four in additive form; and the white the
/// objects leave is never painted, so it keeps the page's default.
#[test]
fn a_transfer_function_maps_each_component_through_its_curve() {
    let [inv, sq, hf, db] = [table(invert), table(square), table(half), table(double)];
    for format in [PixelFormat::Rgb8, PixelFormat::Gray8, PixelFormat::CmykA8] {
        let options = options(format);
        let without = render(objects_page(""), &options);

        let one = render(objects_page("/TR 6 0 R"), &options);
        let four = render(objects_page("/TR [6 0 R 7 0 R 8 0 R 9 0 R]"), &options);
        let second_wins = render(objects_page("/TR 7 0 R /TR2 6 0 R"), &options);
        let (want_one, want_four) = match format {
            PixelFormat::Rgb8 => (
                expected(&without, objects_cover, |px| {
                    for c in px.iter_mut() {
                        *c = inv[usize::from(*c)];
                    }
                }),
                expected(&without, objects_cover, |px| {
                    for (c, t) in px.iter_mut().zip([&inv, &sq, &hf]) {
                        *c = t[usize::from(*c)];
                    }
                }),
            ),
            PixelFormat::Gray8 => (
                expected(&without, objects_cover, |px| {
                    px[0] = inv[usize::from(px[0])]
                }),
                expected(&without, objects_cover, |px| px[0] = db[usize::from(px[0])]),
            ),
            _ => (
                expected(&without, objects_cover, |px| {
                    for c in px.iter_mut().take(4) {
                        *c = 255 - inv[usize::from(255 - *c)];
                    }
                }),
                expected(&without, objects_cover, |px| {
                    for (c, t) in px.iter_mut().zip([&inv, &sq, &hf, &db]) {
                        *c = 255 - t[usize::from(255 - *c)];
                    }
                }),
            ),
        };
        assert_ne!(
            one.data, without.data,
            "{format:?}: the transfer moved nothing"
        );
        assert_eq!(one.data, want_one, "{format:?}: one function");
        assert_eq!(four.data, want_four, "{format:?}: four functions");
        assert_eq!(second_wins.data, want_one, "{format:?}: /TR2 over /TR");
        for device in ["/TR /Identity", "/TR2 /Default", "/TR 6 0 R /TR2 /Default"] {
            assert_eq!(
                render(objects_page(device), &options).data,
                without.data,
                "{format:?}: {device} is the device's own"
            );
        }
    }
}

/// **DeviceGray on an ink page takes the grey function alone, on black**
/// (10.5's special case): `0.3 g` and `0.2 0.6 0.9 rg` under four functions
/// on the ink page — the grey fill's cyan, magenta and yellow are left as the
/// conversion made them, nothing, where the RGB fill's pass through theirs.
#[test]
fn a_device_gray_colour_on_ink_takes_the_grey_function_alone() {
    let options = options(PixelFormat::CmykA8);
    let content = "/T gs 0.3 g 2 2 16 16 re f 0.2 0.6 0.9 rg 22 2 16 16 re f";
    let doc = |transfer: &str| {
        page(
            40,
            20,
            &format!("<< /ExtGState << /T << {transfer} >> >> >>"),
            content,
            &curves(),
        )
    };
    let without = render(doc(""), &options);
    let four = render(doc("/TR [6 0 R 7 0 R 8 0 R 9 0 R]"), &options);
    let tables = [table(invert), table(square), table(half), table(double)];
    let grey = pixels(2, 2, 16, 16, 20);
    let colour = pixels(22, 2, 16, 16, 20);
    let mut want = without.data.clone();
    let n = without.components();
    for y in 0..without.height {
        for x in 0..without.width {
            let at = y as usize * without.stride + x as usize * n;
            let px = &mut want[at..at + n];
            if inside(grey, x, y) {
                assert_eq!(&px[..3], &[0, 0, 0], "the grey fill is black ink alone");
                px[3] = 255 - tables[3][usize::from(255 - px[3])];
            } else if inside(colour, x, y) {
                for (c, t) in px.iter_mut().zip(&tables) {
                    *c = 255 - t[usize::from(255 - *c)];
                }
            }
        }
    }
    assert_eq!(four.data, want);
}

/// **The topmost fully opaque object's transfer, at every point**
/// (11.7.5.2): an opaque fill under `1 − x` covers the page, and over its
/// middle each case below lays an object that is not fully opaque — at
/// `ca 0.5`, under a soft mask, inside a group invoked at `ca 0.5`, an image
/// with a soft mask — or one that is, under the device's own transfer. Where
/// that object lies the page's default applies, so those pixels are the
/// page without any transfer; elsewhere the fill's own.
#[test]
fn a_transfer_function_is_the_topmost_fully_opaque_object_s() {
    let options = options(PixelFormat::Rgb8);
    let inv = table(invert);
    // Object 10: a luminosity mask white over the left half of the middle,
    // black over the right; object 11: a group drawing a fill; object 12: an
    // image whose /SMask is object 13.
    let mut extra = curves();
    let mask = "1 g 20 0 10 40 re f 0 g 30 0 10 40 re f";
    extra.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 60 40] \
         /Group << /S /Transparency /CS /DeviceGray >>",
        mask,
    ));
    extra.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Group << /S /Transparency >>",
        "0.9 0.2 0.1 rg 20 2 20 16 re f",
    ));
    extra.push(stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /SMask 13 0 R /Filter /ASCIIHexDecode",
        "30C060>",
    ));
    extra.push(stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode",
        "FF>",
    ));
    let cases = [
        (
            "a translucent fill",
            "/Half gs 0.9 0.2 0.1 rg 20 2 20 16 re f",
        ),
        (
            "a soft-masked fill",
            "/Masked gs 0.9 0.2 0.1 rg 20 2 20 16 re f",
        ),
        ("a group at ca 0.5", "/Half gs /Fm0 Do"),
        ("an image with a soft mask", "q 20 0 0 16 20 2 cm /Im0 Do Q"),
        (
            "an opaque fill under the identity",
            "/Plain gs 0.9 0.2 0.1 rg 20 2 20 16 re f",
        ),
    ];
    let middle = pixels(20, 2, 20, 16, 40);
    for (what, case) in cases {
        let doc = |transfer: &str| {
            page(
                60,
                40,
                &format!(
                    "<< /ExtGState << /T << {transfer} >> /Half << /ca 0.5 >> \
                     /Masked << /SMask << /S /Luminosity /G 10 0 R >> >> \
                     /Plain << /TR /Identity >> >> \
                     /XObject << /Fm0 11 0 R /Im0 12 0 R >> >>"
                ),
                &format!("q /T gs 0.2 0.6 0.9 rg 2 2 56 16 re f {case} Q"),
                &extra,
            )
        };
        let without = render(doc(""), &options);
        let with = render(doc("/TR 6 0 R"), &options);
        let fill = pixels(2, 2, 56, 16, 40);
        let want = expected(
            &without,
            |x, y| inside(fill, x, y) && !inside(middle, x, y),
            |px| {
                for c in px.iter_mut() {
                    *c = inv[usize::from(*c)];
                }
            },
        );
        assert_eq!(with.data, want, "{what}");
    }
}

/// **A tile of a transferred page is the page under it** (ruling 5): the
/// plane is kept in device pixels of the page, so every tile of the fill,
/// image and shading page under four functions is its rectangle of the page.
#[test]
fn a_transferred_tile_is_the_page_under_it() {
    let doc = Document::open(objects_page("/TR [6 0 R 7 0 R 8 0 R 9 0 R]")).expect("it opens");
    let page = doc.page(0).expect("a page");
    for format in [PixelFormat::Rgb8, PixelFormat::CmykA8] {
        let options = options(format);
        let whole = page.render(&options);
        let n = whole.components();
        for (x, y, w, h) in [(0, 0, 23, 17), (23, 17, 37, 23), (11, 5, 31, 29)] {
            let tile = page.render(&RenderOptions {
                region: Some(PixelRegion::new(x, y, w, h)),
                ..options.clone()
            });
            for row in 0..h {
                let from = (y + row) as usize * whole.stride + x as usize * n;
                assert_eq!(
                    &tile.data[row as usize * tile.stride..][..w as usize * n],
                    &whole.data[from..from + w as usize * n],
                    "{format:?}: tile ({x}, {y}) row {row}"
                );
            }
        }
    }
}

/// A Type0 face of `render_support::curvy_font`'s shapes as objects `first`
/// to `first + 3`, its font dictionary object `first`: `/Identity-H` codes and
/// `/CIDToGIDMap /Identity`, so a two-byte code is the glyph it shows.
fn curvy_type0(first: usize) -> Vec<String> {
    let program = render_support::curvy_font();
    let hex: String = program.iter().map(|b| format!("{b:02X}")).collect();
    vec![
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /Curvy /Encoding /Identity-H \
             /DescendantFonts [{} 0 R] >>",
            first + 1
        ),
        format!(
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Curvy \
             /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> \
             /FontDescriptor {} 0 R /CIDToGIDMap /Identity /DW 640 >>",
            first + 2
        ),
        format!(
            "<< /Type /FontDescriptor /FontName /Curvy /Flags 4 /FontBBox [0 0 1000 1000] \
             /ItalicAngle 0 /Ascent 800 /Descent -200 /CapHeight 700 /StemV 80 \
             /FontFile2 {} 0 R >>",
            first + 3
        ),
        stream(
            &format!("/Length1 {} /Filter /ASCIIHexDecode", program.len()),
            &format!("{hex}>"),
        ),
    ]
}

/// **A glyph takes the device-dependent state as a path does**: four glyphs
/// in mode 0, each drawn from a mask of its own, with hard edges so that a
/// pixel is the fill colour or the page's own. Under `/TR` on a light page
/// each glyph pixel is its colour through the curve and the white the glyphs
/// leave is not, so the plane holds each glyph's shape; under `/BG2` and
/// `/UCR2` on the ink page each glyph pixel is the formula's ink of its light
/// and the paper keeps none.
#[test]
fn a_glyph_takes_the_transfer_and_the_ink_tables() {
    let mut extra = curves();
    extra.push(calculator(BLACK_HALF));
    extra.push(signed_calculator(REMOVE_LESS));
    extra.extend(curvy_type0(12));
    let doc = |state: &str| {
        page(
            90,
            40,
            &format!("<< /ExtGState << /G << {state} >> >> /Font << /F0 12 0 R >> >>"),
            "/G gs 0.2 0.6 0.9 rg BT /F0 30 Tf 4 8 Td <0004000500060001> Tj ET",
            &extra,
        )
    };
    let hard = |format: PixelFormat| RenderOptions {
        antialias: false,
        ..options(format)
    };

    // On light: where the glyphs painted, and in what.
    let light = hard(PixelFormat::Rgb8);
    let without = render(doc(""), &light);
    let lit = |x: u32, y: u32| y as usize * without.stride + x as usize * 3;
    let mut glyph = Vec::new();
    for y in 0..without.height {
        for x in 0..without.width {
            if without.data[lit(x, y)..lit(x, y) + 3] != [255, 255, 255] {
                glyph.push((x, y));
            }
        }
    }
    assert!(!glyph.is_empty(), "the glyphs drew nothing");
    let first = lit(glyph[0].0, glyph[0].1);
    let colour = [
        without.data[first],
        without.data[first + 1],
        without.data[first + 2],
    ];
    let inv = table(invert);
    let mut want = without.data.clone();
    for &(x, y) in &glyph {
        let at = lit(x, y);
        assert_eq!(
            &without.data[at..at + 3],
            &colour[..],
            "a hard edge is the colour or the white"
        );
        for c in &mut want[at..at + 3] {
            *c = inv[usize::from(*c)];
        }
    }
    assert_eq!(render(doc("/TR 6 0 R"), &light).data, want, "under /TR");

    // On ink: the same pixels, their light through the formula.
    let ink_options = hard(PixelFormat::CmykA8);
    let without = render(doc(""), &ink_options);
    let with = render(doc("/BG2 10 0 R /UCR2 11 0 R"), &ink_options);
    let formula = ink(colour, black_half, remove_less);
    let mut want = without.data.clone();
    for &(x, y) in &glyph {
        let at = y as usize * without.stride + x as usize * 5;
        want[at..at + 4].copy_from_slice(&formula);
    }
    assert_ne!(with.data, without.data, "the ink tables moved nothing");
    assert_eq!(with.data, want, "under /BG2 and /UCR2");
}

/// 10.4.2.4 in bytes, from tables sampled as the engine samples them: the
/// black generation to `[0 1]` and the undercolour removal to `[−1 1]`.
fn ink(light: [u8; 3], black: fn(f64) -> f64, removal: fn(f64) -> f64) -> [u8; 4] {
    let k = 255 - light.iter().copied().max().unwrap_or(0);
    let x = f64::from(k) / 255.0;
    let take = (removal(x).clamp(-1.0, 1.0) * 255.0).round() as i32;
    let black = (black(x).clamp(0.0, 1.0) * 255.0).round() as u8;
    let c = |v: u8| (255 - i32::from(v) - take).clamp(0, 255) as u8;
    [c(light[0]), c(light[1]), c(light[2]), black]
}

const BLACK_HALF: &str = "{ 0.5 mul }";
fn black_half(x: f64) -> f64 {
    x * 0.5
}
const REMOVE_LESS: &str = "{ 0.25 mul 0.1 sub }";
fn remove_less(x: f64) -> f64 {
    x * 0.25 - 0.1
}
fn unchanged(x: f64) -> f64 {
    x
}

/// **Black generation and undercolour removal make the ink the test
/// computes** (10.4.2.4), and only where DeviceRGB becomes DeviceCMYK
/// (11.7.5.3): on the ink page, under `/BG2 { 0.5 mul }` and
/// `/UCR2 { 0.25 mul 0.1 sub }` — negative for a pale colour, so it adds ink
/// — an `rg` fill, an RGB image, an RGB group and an uncoloured pattern of
/// `[/Pattern /DeviceRGB]` take their light into ink by the formula, the
/// group by the functions in force at its `Do`; a `g` fill
/// is 10.4.2.3's black alone and a `k` fill its own components, as without
/// the keys; with `/BG` alone the removal is `k` itself; inside a
/// `/DeviceCMYK` group on a light page the `rg` fill's ink is the formula's,
/// shown as its light; and without the keys every byte is today's.
#[test]
fn black_generation_and_undercolour_removal_make_the_ink_the_test_computes() {
    let mut extra = vec![calculator(BLACK_HALF), signed_calculator(REMOVE_LESS)];
    extra.push(stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB \
         /BitsPerComponent 8 /Filter /ASCIIHexDecode",
        "C83214 1478DC 50A03C F0C8F0>",
    ));
    extra.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 80 20] \
         /Group << /S /Transparency /CS /DeviceRGB >>",
        "0.8 0.7 0.1 rg 62 2 16 16 re f",
    ));
    extra.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 80 20] \
         /Group << /S /Transparency /CS /DeviceCMYK >>",
        "0.2 0.6 0.9 rg 2 2 16 16 re f",
    ));
    extra.push(stream(
        "/Type /Pattern /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 4 4] \
         /XStep 4 /YStep 4 /Resources << >>",
        "0 0 4 4 re f",
    ));
    let content = "/G gs 0.2 0.6 0.9 rg 2 2 16 16 re f \
                   0.3 g 22 2 16 16 re f \
                   q 16 0 0 16 42 2 cm /Im0 Do Q \
                   /Fm0 Do \
                   0.1 0.2 0.3 0.4 k 82 2 16 16 re f \
                   /CS0 cs 0.7 0.3 0.5 /P0 scn 102 2 16 16 re f";
    let doc = |state: &str| {
        page(
            120,
            20,
            &format!(
                "<< /ExtGState << /G << {state} >> >> /XObject << /Im0 8 0 R /Fm0 9 0 R >> \
                 /ColorSpace << /CS0 [/Pattern /DeviceRGB] >> /Pattern << /P0 11 0 R >> >>"
            ),
            content,
            &extra,
        )
    };
    let ink_options = options(PixelFormat::CmykA8);
    let light_options = options(PixelFormat::Rgb8);
    let without = render(doc(""), &ink_options);
    let light = render(doc(""), &light_options);
    let rgb_fill = pixels(2, 2, 16, 16, 20);
    let image = pixels(42, 2, 16, 16, 20);
    let group = pixels(62, 2, 16, 16, 20);
    let pattern = pixels(102, 2, 16, 16, 20);
    let rgb = |x: u32, y: u32| {
        inside(rgb_fill, x, y)
            || inside(image, x, y)
            || inside(group, x, y)
            || inside(pattern, x, y)
    };
    let light_at = |x: u32, y: u32| {
        let at = y as usize * light.stride + x as usize * 3;
        [light.data[at], light.data[at + 1], light.data[at + 2]]
    };

    for (state, black, removal) in [
        (
            "/BG2 6 0 R /UCR2 7 0 R",
            black_half as fn(f64) -> f64,
            remove_less as fn(f64) -> f64,
        ),
        ("/BG 6 0 R", black_half, unchanged),
        ("/UCR 7 0 R", unchanged, remove_less),
    ] {
        let with = render(doc(state), &ink_options);
        let mut want = without.data.clone();
        for y in 0..without.height {
            for x in 0..without.width {
                if rgb(x, y) {
                    let at = y as usize * without.stride + x as usize * 5;
                    want[at..at + 4].copy_from_slice(&ink(light_at(x, y), black, removal));
                }
            }
        }
        assert_ne!(with.data, without.data, "{state}: nothing moved");
        assert_eq!(with.data, want, "{state}");
    }
    assert_eq!(
        render(doc("/BG2 /Default /UCR2 /Default"), &ink_options).data,
        without.data,
        "the device's own is maximum removal"
    );

    // A /DeviceCMYK group on a light page: the fill's ink is the formula's,
    // shown as 8.6.4.4's light.
    let cmyk_group = page(
        20,
        20,
        "<< /ExtGState << /G << /BG2 6 0 R /UCR2 7 0 R >> >> /XObject << /Fm0 10 0 R >> >>",
        "/G gs /Fm0 Do",
        &extra,
    );
    let shown = render(cmyk_group, &light_options);
    let [c, m, y, k] = ink([51, 153, 230], black_half, remove_less);
    let want = tinker_pdf_raster::canvas::cmyk_to_rgb(c, m, y, k);
    let at = 10 * shown.stride + 10 * 3;
    assert_eq!(
        (shown.data[at], shown.data[at + 1], shown.data[at + 2]),
        want,
        "inside the /DeviceCMYK group"
    );
}

// ---- flatness (10.7.2) --------------------------------------------------------

/// A cubic in device pixels, as four points.
type Cubic = [(f64, f64); 4];

/// The flattener's control-polygon rule (`tinker-pdf-raster`'s `geom.rs`),
/// written out here: the control polygon's length, one segment within the
/// tolerance, and otherwise `ceil(1.5 × √(polygon / tolerance))` steps, one to
/// 512, each point the Bernstein form at `i / steps` in the same order of
/// operations. Appends the points after the first.
fn flatten_cubic(p: Cubic, tolerance: f64, out: &mut Vec<(f64, f64)>) {
    let distance = |a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        (dx * dx + dy * dy).sqrt()
    };
    let polygon = distance(p[0], p[1]) + distance(p[1], p[2]) + distance(p[2], p[3]);
    if !polygon.is_finite() || polygon <= tolerance {
        out.push(p[3]);
        return;
    }
    let steps = ((polygon / tolerance).sqrt() * 1.5)
        .ceil()
        .clamp(1.0, 512.0) as u32;
    for i in 1..=steps {
        let t = f64::from(i) / f64::from(steps);
        let u = 1.0 - t;
        let x = u * u * u * p[0].0
            + 3.0 * u * u * t * p[1].0
            + 3.0 * u * t * t * p[2].0
            + t * t * t * p[3].0;
        let y = u * u * u * p[0].1
            + 3.0 * u * u * t * p[1].1
            + 3.0 * u * t * t * p[2].1
            + t * t * t * p[3].1;
        out.push((x, y));
    }
}

/// An ellipse about `(cx, cy)` with radii `rx`, `ry` as four cubics in PDF
/// space, its handles `9/16` of each radius: every coordinate a short dyadic
/// fraction, so the page transform's `64 − y` is exact and the device points
/// are the ones the test computes.
fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64) -> [Cubic; 4] {
    let (hx, hy) = (rx * 0.5625, ry * 0.5625);
    [
        [
            (cx + rx, cy),
            (cx + rx, cy + hy),
            (cx + hx, cy + ry),
            (cx, cy + ry),
        ],
        [
            (cx, cy + ry),
            (cx - hx, cy + ry),
            (cx - rx, cy + hy),
            (cx - rx, cy),
        ],
        [
            (cx - rx, cy),
            (cx - rx, cy - hy),
            (cx - hx, cy - ry),
            (cx, cy - ry),
        ],
        [
            (cx, cy - ry),
            (cx + hx, cy - ry),
            (cx + rx, cy - hy),
            (cx + rx, cy),
        ],
    ]
}

/// The content drawing `curves` as one closed path.
fn curve_operators(curves: &[Cubic]) -> String {
    let mut out = format!("{} {} m", curves[0][0].0, curves[0][0].1);
    for c in curves {
        out.push_str(&format!(
            " {} {} {} {} {} {} c",
            c[1].0, c[1].1, c[2].0, c[2].1, c[3].0, c[3].1
        ));
    }
    out.push_str(" h");
    out
}

/// The two shapes every flatness page draws: a circle and an ellipse.
fn flatness_shapes() -> [[Cubic; 4]; 2] {
    [
        ellipse(32.0, 32.0, 24.0, 24.0),
        ellipse(96.0, 32.0, 24.0, 12.0),
    ]
}

/// A 128 by 64 page drawing `body` after `/F gs`, `/F` setting `state`.
fn flatness_page(state: &str, body: &str) -> Vec<u8> {
    page(
        128,
        64,
        &format!("<< /ExtGState << /F << {state} >> >> >>"),
        &format!("/F gs {body}"),
        &[],
    )
}

/// Both shapes filled, `0.2 0.4 0.8 rg`.
fn filled_shapes() -> String {
    let [circle, oval] = flatness_shapes();
    format!(
        "0.2 0.4 0.8 rg {} f {} f",
        curve_operators(&circle),
        curve_operators(&oval)
    )
}

/// **Flatness sets the tolerance a curve is flattened to** (10.7.2): a circle
/// and an ellipse filled under `/FL` 1, 5 and 20 are byte for byte the
/// polygons the test derives from the flattener's rule at that tolerance,
/// filled through the same rasterizer onto a white canvas; `5 i` draws as
/// `/FL 5` filled, stroked and as a clip; 0, a negative value and the
/// device's own 0.2 draw as no flatness at all; a value past 100 draws as 100
/// and one finer than 1/256 of a pixel as 1/256; and a coarse flatness moves a
/// stroke, a clip and a glyph, filled and as a text clip, so each of those
/// paths takes it too.
#[test]
fn flatness_sets_the_tolerance_a_curve_is_flattened_to() {
    use tinker_pdf_raster::{fill, Canvas, Color, FillRule, Path};
    let options = RenderOptions::default();
    let none = render(flatness_page("", &filled_shapes()), &options);

    for flatness in [1.0, 5.0, 20.0] {
        let page = render(
            flatness_page(&format!("/FL {flatness}"), &filled_shapes()),
            &options,
        );
        let mut twin = Canvas::new(128, 64, tinker_pdf_raster::PixelFormat::Rgb8, Color::WHITE);
        for shape in flatness_shapes() {
            // Device space: x as it is, y counted down from the top.
            let device = shape.map(|c| c.map(|(x, y)| (x, 64.0 - y)));
            let mut points = vec![device[0][0]];
            for cubic in device {
                flatten_cubic(cubic, flatness, &mut points);
            }
            let mut path = Path::new();
            path.move_to(points[0].0, points[0].1);
            for (x, y) in &points[1..] {
                path.line_to(*x, *y);
            }
            path.close();
            let mask = fill(&path, FillRule::NonZero, 0, 0, 128, 64, flatness, None);
            twin.fill_mask(&mask, Color::rgb(51, 102, 204), 1.0);
        }
        assert_eq!(
            page.data, twin.data,
            "/FL {flatness}: not the derived polygons"
        );
        if flatness >= 5.0 {
            assert_ne!(page.data, none.data, "/FL {flatness} moved nothing");
        }
    }

    // The operator's twin, and the readings of what Table 56 does not allow.
    let [circle, _] = flatness_shapes();
    let stroked = format!("0 0 1 RG 3 w {} S", curve_operators(&circle));
    let clipped = format!(
        "q {} W n 0.9 0.1 0.1 rg 0 0 128 64 re f Q",
        curve_operators(&circle)
    );
    for body in [filled_shapes(), stroked.clone(), clipped.clone()] {
        let gs = render(flatness_page("/FL 5", &body), &options);
        let operator = render(flatness_page("", &format!("5 i {body}")), &options);
        assert_eq!(gs.data, operator.data, "5 i against /FL 5: {body}");
        let without = render(flatness_page("", &body), &options);
        for device in ["/FL 0.2", "/FL 0", "/FL -3"] {
            assert_eq!(
                render(flatness_page(device, &body), &options).data,
                without.data,
                "{device} is the device's own: {body}"
            );
        }
        assert_eq!(
            render(flatness_page("/FL 1000", &body), &options).data,
            render(flatness_page("/FL 100", &body), &options).data,
            "past 100 is 100: {body}"
        );
        assert_eq!(
            render(flatness_page("/FL 0.000000001", &body), &options).data,
            render(flatness_page("/FL 0.00390625", &body), &options).data,
            "finer than 1/256 is 1/256: {body}"
        );
    }
    for body in [stroked, clipped] {
        assert_ne!(
            render(flatness_page("/FL 40", &body), &options).data,
            render(flatness_page("", &body), &options).data,
            "a coarse flatness moved nothing: {body}"
        );
    }

    // A glyph of the curved face, filled and as a text clip, under `i`.
    let glyph = |flatness: &str, mode: u8| {
        let mut builder = tinker_pdf::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"Curvy", &render_support::curvy_font()));
        builder.add_page(96.0, 48.0, |page| {
            page.raw(flatness.as_bytes());
            page.raw(format!("{mode} Tr").as_bytes());
            page.text(b"F0", 30.0, 4.0, 10.0, "0123");
            // What the clip lets through; a filled glyph is the page itself.
            if mode == 7 {
                page.raw(b"0.9 0.1 0.1 rg 0 0 96 48 re f");
            }
        });
        let bytes = builder.finish();
        written_support::authored(
            &format!("the glyph under {flatness:?} in mode {mode}"),
            &bytes,
        );
        render(bytes, &options).data
    };
    for mode in [0, 7] {
        assert_eq!(glyph("0.2 i", mode), glyph("", mode), "mode {mode}: 0.2 i");
        assert_eq!(glyph("0 i", mode), glyph("", mode), "mode {mode}: 0 i");
        assert_ne!(
            glyph("30 i", mode),
            glyph("", mode),
            "mode {mode}: 30 i moved nothing"
        );
    }
}

/// **A text clip's glyphs are each flattened at the flatness they were shown
/// at**: a clipping text object whose glyphs are all shown at one coarse
/// flatness clips as it does with that flatness set before `BT`, and one
/// whose second glyph is shown after `i` changed it differs from both
/// readings that hold one flatness for the whole object.
#[test]
fn a_text_clip_flattens_each_glyph_at_its_own_flatness() {
    let options = RenderOptions::default();
    let clip = |before: &str, between: &str| {
        let mut builder = tinker_pdf::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"Curvy", &render_support::curvy_font()));
        builder.add_page(96.0, 48.0, |page| {
            // Shown invisibly, which binds the face to the page.
            page.raw(b"3 Tr");
            page.text(b"F0", 30.0, 4.0, 10.0, "0123");
            page.raw(before.as_bytes());
            // One text object: its glyphs clip together at its `ET`.
            page.raw(format!("BT /F0 30 Tf 7 Tr 4 10 Td (01) Tj {between} (23) Tj ET").as_bytes());
            page.raw(b"0 Tr 0.9 0.1 0.1 rg 0 0 96 48 re f");
        });
        let bytes = builder.finish();
        written_support::authored(&format!("the clip under {before:?}, {between:?}"), &bytes);
        render(bytes, &options).data
    };
    let coarse = clip("30 i", "");
    assert_eq!(clip("30 i", "30 i"), coarse, "one flatness, set twice");
    let mixed = clip("30 i", "0.2 i");
    assert_ne!(mixed, coarse, "the second glyphs took the first's flatness");
    assert_ne!(
        mixed,
        clip("", ""),
        "the first glyphs took the second's flatness"
    );
}

/// **A glyph's mask is kept per flatness**: within one render, the same four
/// glyphs at the same phases, shown once at the device's flatness and once at
/// a coarse one, in either order, each draw as they do on a page that shows
/// them alone — so neither run is drawn from the other's masks — and the
/// coarse run is not the device's.
#[test]
fn a_glyph_mask_is_kept_per_flatness() {
    let options = RenderOptions::default();
    // "0123" at x 4 and at x 100, a whole 96 pixels apart, so each glyph of
    // the second run stands at its twin's phase; `None` leaves a run out.
    let shown = |left: Option<&str>, right: Option<&str>| {
        let mut builder = tinker_pdf::DocumentBuilder::new();
        builder.set_subset_fonts(false);
        assert!(builder.add_embedded_font(b"F0", b"Curvy", &render_support::curvy_font()));
        builder.add_page(192.0, 48.0, |page| {
            for (flatness, x) in [(left, 4.0), (right, 100.0)] {
                if let Some(flatness) = flatness {
                    page.raw(format!("q {flatness}").as_bytes());
                    page.text(b"F0", 30.0, x, 10.0, "0123");
                    page.raw(b"Q");
                }
            }
        });
        let bytes = builder.finish();
        written_support::authored(&format!("the runs {left:?} and {right:?}"), &bytes);
        render(bytes, &options)
    };
    // The left or the right 96 columns, row after row.
    let half = |bitmap: &Bitmap, right: bool| -> Vec<u8> {
        let from = if right { 96 * 3 } else { 0 };
        (0..bitmap.height as usize)
            .flat_map(|row| bitmap.data[row * bitmap.stride + from..][..96 * 3].to_vec())
            .collect()
    };
    for (first, second) in [("", "30 i"), ("30 i", "")] {
        let both = shown(Some(first), Some(second));
        assert_eq!(
            half(&both, false),
            half(&shown(Some(first), None), false),
            "{first:?} then {second:?}: the first run"
        );
        assert_eq!(
            half(&both, true),
            half(&shown(None, Some(second)), true),
            "{first:?} then {second:?}: the second run"
        );
    }
    assert_ne!(
        half(&shown(None, Some("30 i")), true),
        half(&shown(None, Some("")), true),
        "30 i moved nothing"
    );
}

/// **A flattened tile is the page under it** (ruling 5): the tolerance is a
/// device-pixel measure of device geometry, so a tile flattens the page's
/// curves and is its rectangle of the page.
#[test]
fn a_flattened_tile_is_the_page_under_it() {
    let [circle, _] = flatness_shapes();
    let body = format!(
        "{} 0 0 1 RG 2 w {} S",
        filled_shapes(),
        curve_operators(&circle)
    );
    let doc = Document::open(flatness_page("/FL 6", &body)).expect("it opens");
    let page = doc.page(0).expect("a page");
    let options = RenderOptions::default();
    let whole = page.render(&options);
    for (x, y, w, h) in [(0, 0, 37, 23), (37, 23, 64, 41), (90, 5, 38, 59)] {
        let tile = page.render(&RenderOptions {
            region: Some(PixelRegion::new(x, y, w, h)),
            ..options.clone()
        });
        for row in 0..h {
            let from = (y + row) as usize * whole.stride + x as usize * 3;
            assert_eq!(
                &tile.data[row as usize * tile.stride..][..w as usize * 3],
                &whole.data[from..from + w as usize * 3],
                "tile ({x}, {y}) row {row}"
            );
        }
    }
}

// ---- smoothness (10.7.3) -------------------------------------------------------

/// Packs values of a fixed bit width, most significant bit first: 8.7.4.5.5's
/// vertex stream, written out as `ASCIIHexDecode` text.
#[derive(Default)]
struct Bits {
    data: Vec<u8>,
    bit: u32,
}

impl Bits {
    fn push(&mut self, value: u64, bits: u32) {
        for index in (0..bits).rev() {
            if self.bit == 0 {
                self.data.push(0);
            }
            if let Some(byte) = self.data.last_mut() {
                *byte |= (((value >> index) & 1) as u8) << (7 - self.bit);
            }
            self.bit = (self.bit + 1) % 8;
        }
    }

    /// 8.7.4.5.7 pads each patch of a type 6 or 7 stream to a byte, and
    /// 8.7.4.5.5 each vertex of a type 4 one.
    fn align(&mut self) {
        self.bit = 0;
    }

    fn hex(&self) -> String {
        let mut out: String = self.data.iter().map(|byte| format!("{byte:02X}")).collect();
        out.push('>');
        out
    }
}

/// The smoothness page, 32 points square; the patch on it, 12 points square
/// with its lower-left corner at (10, 10), so at 72 dpi its edges are pixel
/// boundaries and each of its 144 pixels is wholly inside it.
const SMOOTH_PAGE: u32 = 32;
const SMOOTH_AT: f64 = 10.0;
const SMOOTH_SIDE: f64 = 12.0;

/// The packing every stream below shares. Sixteen bits a number, read through
/// `/Decode` as a quarter of its raw value for a coordinate (`raw × 16383.75 /
/// 65535`, which IEEE 754 rounds to `raw / 4` exactly) and a 256th for a colour
/// or a parametric value: every point and every corner value written below is
/// one of those, so each reads back as the number the test wrote.
const SMOOTH_KEYS: &str = "/BitsPerCoordinate 16 /BitsPerComponent 16 /BitsPerFlag 8 \
                           /Decode [0 16383.75 0 16383.75 0 255.99609375]";

/// The patch's corner colours, `c1` to `c4`: 1, 0, 1, 0 — a saddle, all
/// bilinear term (`|c1 − c2 + c3 − c4| = 2`, the most a component inside its
/// range can make) and nothing a triangle carries.
const SADDLE: [f64; 4] = [1.0, 0.0, 1.0, 0.0];

/// The patch's colour at `(u, v)`: 8.7.4.5.7's bilinear interpolation of
/// [`SADDLE`], in the order the renderer evaluates its grid.
fn saddle(u: f64, v: f64) -> f64 {
    let [c1, c2, c3, c4] = SADDLE;
    (1.0 - u) * (1.0 - v) * c1 + (1.0 - u) * v * c2 + u * v * c3 + u * (1.0 - v) * c4
}

/// `value` as the raw sixteen bits `/Decode` reads back as it, `scale` raw
/// units to one: a quarter point, or a 256th of a colour.
fn raw(value: f64, scale: f64) -> u64 {
    let raw = value * scale;
    assert!(
        raw.fract() == 0.0 && (0.0..65536.0).contains(&raw),
        "{value} is not a whole {scale}th"
    );
    raw as u64
}

/// One flat patch's record, flag 0: the square `(x0, y0)` to `(x1, y1)`, its
/// twelve boundary points on its thirds in 8.7.4.5.7's spiral order, a tensor
/// patch's four interior points on the thirds too, and `corners` at `c1` to
/// `c4`. `u` runs along `x` and `v` along `y`, so `c1` is at `(x0, y0)`, `c2`
/// at `(x0, y1)`, `c3` at `(x1, y1)` and `c4` at `(x1, y0)`.
fn flat_patch(out: &mut Bits, tensor: bool, rect: (f64, f64, f64, f64), corners: [f64; 4]) {
    let (x0, y0, x1, y1) = rect;
    let x = |i: u32| x0 + (x1 - x0) * f64::from(i) / 3.0;
    let y = |j: u32| y0 + (y1 - y0) * f64::from(j) / 3.0;
    let mut points = vec![
        (x(0), y(0)),
        (x(0), y(1)),
        (x(0), y(2)),
        (x(0), y(3)),
        (x(1), y(3)),
        (x(2), y(3)),
        (x(3), y(3)),
        (x(3), y(2)),
        (x(3), y(1)),
        (x(3), y(0)),
        (x(2), y(0)),
        (x(1), y(0)),
    ];
    if tensor {
        // p11, p12, p22, p21 (8.7.4.5.8).
        points.extend([(x(1), y(1)), (x(1), y(2)), (x(2), y(2)), (x(2), y(1))]);
    }
    out.push(0, 8);
    for (px, py) in points {
        out.push(raw(px, 4.0), 16);
        out.push(raw(py, 4.0), 16);
    }
    for corner in corners {
        out.push(raw(corner, 256.0), 16);
    }
    out.align();
}

/// The whole saddle patch, as one record.
fn whole_patch(tensor: bool) -> Bits {
    let mut out = Bits::default();
    let far = SMOOTH_AT + SMOOTH_SIDE;
    flat_patch(&mut out, tensor, (SMOOTH_AT, SMOOTH_AT, far, far), SADDLE);
    out
}

/// The saddle patch cut by the test into `n` by `n` patches, each a cell of
/// the grid the renderer cuts the whole one into at `n` steps a side, its
/// corners the saddle's colour there, in the order the renderer walks its
/// grid — along `u`, and along `v` inside it. Each is at most three pixels a
/// side, so its device length asks for one step and it is drawn as the cell's
/// two triangles; the whole patch drawn at `n` steps draws exactly these.
fn cut_patch(n: u32) -> Bits {
    let mut out = Bits::default();
    let at = |i: u32| SMOOTH_AT + SMOOTH_SIDE * f64::from(i) / f64::from(n);
    let t = |i: u32| f64::from(i) / f64::from(n);
    for i in 0..n {
        for j in 0..n {
            flat_patch(
                &mut out,
                false,
                (at(i), at(j), at(i + 1), at(j + 1)),
                [
                    saddle(t(i), t(j)),
                    saddle(t(i), t(j + 1)),
                    saddle(t(i + 1), t(j + 1)),
                    saddle(t(i + 1), t(j)),
                ],
            );
        }
    }
    out
}

/// A grey patch shading of `kind` over `stream`, its corners carrying
/// parametric values through `function` where one is given.
fn patch_shading(kind: u32, function: Option<&str>, data: &Bits) -> String {
    let function = function.map_or(String::new(), |f| format!("/Function {f} "));
    stream(
        &format!(
            "/ShadingType {kind} /ColorSpace /DeviceGray {function}{SMOOTH_KEYS} \
             /Filter /ASCIIHexDecode"
        ),
        &data.hex(),
    )
}

/// The smoothness page: `/S gs /Sh sh`, `/S` setting `state` and the shading
/// object 6, `extra[0]`, with any further objects after it.
fn smooth_page(state: &str, extra: &[String]) -> Vec<u8> {
    page(
        SMOOTH_PAGE,
        SMOOTH_PAGE,
        &format!("<< /ExtGState << /S << {state} >> >> /Shading << /Sh 6 0 R >> >>"),
        "/S gs /Sh sh",
        extra,
    )
}

/// The steps a side the design's rule gives a patch
/// (`docs/design/device-dependent-state.md`), computed here: its device
/// length's count — the least power of two `n` with `3n` at least the longest
/// edge's control-polygon leg sum, `edge` pixels — and under a smoothness the
/// least `n` whose bilinear error, `measure / (4 n²)`, is within it read in 0
/// to 1 and no finer than 1/255; the larger, at most 32.
fn rule_steps(edge: f64, measure: f64, smoothness: Option<f64>) -> u32 {
    let mut steps = 1u32;
    while 3.0 * f64::from(steps) < edge && steps < 32 {
        steps *= 2;
    }
    if let Some(smoothness) = smoothness {
        let tolerance = smoothness.clamp(0.0, 1.0).max(1.0 / 255.0);
        let mut colour = 1u32;
        while 4.0 * f64::from(colour * colour) * tolerance < measure && colour < 32 {
            colour *= 2;
        }
        steps = steps.max(colour);
    }
    steps
}

/// How far each pixel of the patch strays from its colour evaluated here, in
/// levels of 255: the largest, over the patch's 144 pixels, each read at its
/// centre's `(u, v)`.
fn worst_error(bitmap: &Bitmap) -> f64 {
    let mut worst = 0.0f64;
    let first = SMOOTH_AT as u32;
    let last = (SMOOTH_AT + SMOOTH_SIDE) as u32;
    for py in first..last {
        for px in first..last {
            // Device y counts down from the top of the page.
            let x = f64::from(px) + 0.5;
            let y = f64::from(SMOOTH_PAGE) - (f64::from(py) + 0.5);
            let (u, v) = ((x - SMOOTH_AT) / SMOOTH_SIDE, (y - SMOOTH_AT) / SMOOTH_SIDE);
            let at = py as usize * bitmap.stride + px as usize * bitmap.components();
            let error = (f64::from(bitmap.data[at]) - 255.0 * saddle(u, v)).abs();
            worst = worst.max(error);
        }
    }
    worst
}

/// **Smoothness bounds a patch's colour error** (10.7.3): a 12-pixel Coons
/// patch whose colour is a saddle — all bilinear term — asks four steps a
/// side of its length, which leaves its colour eight levels out at a cell's
/// centre. Under `/SM 0.02` and `/SM 0.005` it subdivides to the eight and
/// sixteen steps the rule gives, computed here: each renders byte for byte as
/// the patch cut by the test into that many cells, and every pixel is within
/// the smoothness of the saddle evaluated here, a level allowed for the
/// byte's rounding. Without `/SM`, and under 1 or more, it is cut by its
/// length alone; 0 and a negative value read as the finest, one level; a
/// tensor patch of the same net, and a patch carrying its colour as a
/// parametric value, take the same rule — the function's slope weighing the
/// value, so a quarter of the identity asks for half the steps.
#[test]
fn smoothness_bounds_a_patch_s_colour_error() {
    let options = RenderOptions::default();
    let whole = |state: &str| {
        render(
            smooth_page(state, &[patch_shading(6, None, &whole_patch(false))]),
            &options,
        )
    };
    let cut = |n: u32| {
        render(
            smooth_page("", &[patch_shading(6, None, &cut_patch(n))]),
            &options,
        )
    };

    // The rule's counts for this patch: an edge of 12 pixels, a bilinear term
    // of 2 in a range of 1.
    let steps = |smoothness| rule_steps(SMOOTH_SIDE, 2.0, smoothness);
    assert_eq!(steps(None), 4, "the length's count");
    assert_eq!(steps(Some(0.02)), 8);
    assert_eq!(steps(Some(0.005)), 16);

    let plain = whole("");
    assert_eq!(
        plain.data,
        cut(4).data,
        "without /SM: the length's four steps"
    );
    let coarse = worst_error(&plain);
    assert!(
        coarse > 255.0 * 0.02 + 1.0,
        "the saddle strays {coarse} levels at four steps, within what the test asks"
    );
    for smoothness in [0.02, 0.005] {
        let smoothed = whole(&format!("/SM {smoothness}"));
        let n = steps(Some(smoothness));
        assert_eq!(
            smoothed.data,
            cut(n).data,
            "/SM {smoothness}: not the patch cut into {n} steps a side"
        );
        let error = worst_error(&smoothed);
        assert!(
            error <= 255.0 * smoothness + 1.0,
            "/SM {smoothness}: a pixel strays {error} levels from the saddle"
        );
    }

    // The readings of what 10.7.3's range does not hold.
    assert_eq!(whole("/SM 1").data, plain.data, "1 asks nothing more");
    assert_eq!(whole("/SM 7").data, plain.data, "past 1 is 1");
    let finest = cut(16);
    assert_eq!(steps(Some(0.0)), 16);
    assert_eq!(whole("/SM 0").data, finest.data, "0 is the finest");
    assert_eq!(whole("/SM -2").data, finest.data, "under 0 is the finest");

    // A tensor patch with its interior on the thirds is the same surface.
    let tensor = render(
        smooth_page("/SM 0.005", &[patch_shading(7, None, &whole_patch(true))]),
        &options,
    );
    assert_eq!(tensor.data, finest.data, "a tensor patch under /SM 0.005");

    // The saddle carried as a parametric value: through the identity it is the
    // colour patch; through a quarter of it the slope is a quarter, the
    // measure a half, and 0.005 asks for eight steps a side.
    let identity = "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";
    let quarter = "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [0.25] /N 1 >>";
    let through = |function: &str, state: &str, data: &Bits| {
        render(
            smooth_page(state, &[patch_shading(6, Some(function), data)]),
            &options,
        )
    };
    assert_eq!(
        through(identity, "/SM 0.005", &whole_patch(false)).data,
        through(identity, "", &cut_patch(16)).data,
        "the identity's patch under /SM 0.005"
    );
    assert_eq!(rule_steps(SMOOTH_SIDE, 0.5, Some(0.005)), 8);
    assert_eq!(
        through(quarter, "/SM 0.005", &whole_patch(false)).data,
        through(quarter, "", &cut_patch(8)).data,
        "a quarter of the identity under /SM 0.005"
    );
}

/// **Smoothness moves no byte of a shading it does not approximate**: a
/// function-based, an axial and a radial shading are evaluated at every pixel,
/// and a free-form and a lattice mesh interpolate their vertices as
/// 8.7.4.5.5 defines them, so under the finest `/SM` each draws as it does
/// without it.
#[test]
fn smoothness_moves_no_shading_it_does_not_approximate() {
    let options = RenderOptions::default();
    // Two triangles over the patch's square, the saddle's corners at their
    // vertices: four vertices for the lattice, six for the free-form mesh.
    let far = SMOOTH_AT + SMOOTH_SIDE;
    let corner = |x: f64, y: f64, value: f64, flag: bool, out: &mut Bits| {
        if flag {
            out.push(0, 8);
        }
        out.push(raw(x, 4.0), 16);
        out.push(raw(y, 4.0), 16);
        out.push(raw(value, 256.0), 16);
        if flag {
            out.align();
        }
    };
    let mut free = Bits::default();
    for (x, y, value) in [
        (SMOOTH_AT, SMOOTH_AT, 1.0),
        (far, SMOOTH_AT, 0.0),
        (SMOOTH_AT, far, 0.0),
        (far, SMOOTH_AT, 0.0),
        (far, far, 1.0),
        (SMOOTH_AT, far, 0.0),
    ] {
        corner(x, y, value, true, &mut free);
    }
    let mut lattice = Bits::default();
    for (x, y, value) in [
        (SMOOTH_AT, SMOOTH_AT, 1.0),
        (far, SMOOTH_AT, 0.0),
        (SMOOTH_AT, far, 0.0),
        (far, far, 1.0),
    ] {
        corner(x, y, value, false, &mut lattice);
    }
    let lattice_keys = "/BitsPerCoordinate 16 /BitsPerComponent 16 /VerticesPerRow 2 \
                        /Decode [0 16383.75 0 16383.75 0 255.99609375]";
    let ramp = "/Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >>";
    let shadings = [
        (
            "function-based",
            vec![
                "<< /ShadingType 1 /ColorSpace /DeviceGray /Domain [0 32 0 32] \
                 /Function 7 0 R >>"
                    .to_string(),
                stream(
                    "/FunctionType 4 /Domain [0 32 0 32] /Range [0 1]",
                    "{ mul 1024 div }",
                ),
            ],
        ),
        (
            "axial",
            vec![format!(
                "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 32 32] {ramp} \
                 /Extend [true true] >>"
            )],
        ),
        (
            "radial",
            vec![format!(
                "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [16 16 2 16 16 14] {ramp} \
                 /Extend [true true] >>"
            )],
        ),
        (
            "free-form",
            vec![stream(
                &format!(
                    "/ShadingType 4 /ColorSpace /DeviceGray {SMOOTH_KEYS} /Filter /ASCIIHexDecode"
                ),
                &free.hex(),
            )],
        ),
        (
            "lattice",
            vec![stream(
                &format!(
                    "/ShadingType 5 /ColorSpace /DeviceGray {lattice_keys} \
                     /Filter /ASCIIHexDecode"
                ),
                &lattice.hex(),
            )],
        ),
    ];
    for (what, extra) in shadings {
        let without = render(smooth_page("", &extra), &options);
        assert!(
            without.data.iter().any(|&byte| byte != 255),
            "the {what} shading painted nothing"
        );
        assert_eq!(
            render(smooth_page("/SM 0", &extra), &options).data,
            without.data,
            "the {what} shading moved under /SM"
        );
    }
}

/// **A smoothed tile is the page under it** (ruling 5): the count smoothness
/// asks of a patch is a function of the patch alone, and its length's of the
/// page's transform, so a tile cuts the page's mesh and is its rectangle of
/// the page byte for byte.
#[test]
fn a_smoothed_tile_is_the_page_under_it() {
    let doc = Document::open(smooth_page(
        "/SM 0.005",
        &[patch_shading(6, None, &whole_patch(false))],
    ))
    .expect("it opens");
    let page = doc.page(0).expect("a page");
    for scale in [1.0, 2.0] {
        let options = RenderOptions {
            scale,
            ..RenderOptions::default()
        };
        let whole = page.render(&options);
        let side = whole.width;
        for (x, y, w, h) in [(0, 0, 13, 17), (13, 9, 11, 7), (5, 15, side - 5, side - 15)] {
            let tile = page.render(&RenderOptions {
                region: Some(PixelRegion::new(x, y, w, h)),
                ..options.clone()
            });
            for row in 0..h {
                let from = (y + row) as usize * whole.stride + x as usize * 3;
                assert_eq!(
                    &tile.data[row as usize * tile.stride..][..w as usize * 3],
                    &whole.data[from..from + w as usize * 3],
                    "tile ({x}, {y}) row {row} at {scale}x"
                );
            }
        }
    }
}

// ---- stroke adjustment (10.7.5) -------------------------------------------------

/// The stroke adjustment page, 64 points square: `body` after `/A gs 0 G`,
/// `/A` setting `state`, black on white, so a pixel a stroke covers wholly is
/// 0 and one it misses 255.
fn adjusted_page(state: &str, body: &str) -> Vec<u8> {
    page(
        64,
        64,
        &format!("<< /ExtGState << /A << {state} >> >> >>"),
        &format!("/A gs 0 G {body}"),
        &[],
    )
}

/// The whole pixels the design's rule makes of a stroke `width` pixels wide,
/// computed here: the nearest whole number, never under one.
fn whole_pixels(width: f64) -> u32 {
    width.round().max(1.0) as u32
}

/// The device rows or columns a line the content centres on device
/// coordinate `at` covers under the rule, `width` whole pixels across: centred
/// on the middle of the pixel `at` is in for an odd width, on the pixel
/// boundary nearest `at` for an even one.
fn covered(at: f64, width: u32) -> core::ops::Range<u32> {
    let centre = if width % 2 == 1 {
        at.floor() + 0.5
    } else {
        (at + 0.5).floor()
    };
    let first = (centre - f64::from(width) / 2.0) as u32;
    first..first + width
}

/// A bitmap's red byte at `(x, y)`: the stroke's ink on these pages.
fn red(bitmap: &Bitmap, x: u32, y: u32) -> u8 {
    bitmap.data[y as usize * bitmap.stride + x as usize * bitmap.components()]
}

/// **Stroke adjustment gives a thin line one width** (10.7.5): horizontal and
/// vertical strokes narrower than three pixels, at three fractional offsets,
/// under `/SA true` paint exactly the whole rows or columns the design's rule
/// gives, computed here — the width rounded to whole pixels, never under one,
/// the line centred where that width's edges fall on pixel boundaries — every
/// covered pixel wholly black and every other wholly white along the line's
/// length; each copy at another offset, a diagonal's and a line's under a map
/// that stretches one axis too, paints the same; a stroked glyph's straight
/// edges are as many whole pixels across as the rule gives, its copies at two
/// offsets the same; without the key the offsets paint differently and a
/// covered pixel is part-covered; and `/SA false` and no key move no byte.
#[test]
fn stroke_adjustment_gives_a_thin_line_one_width() {
    let options = RenderOptions::default();
    let shown = |state: &str, body: &str| render(adjusted_page(state, body), &options);
    let phases = [0.1, 0.3, 0.45];

    // Each width, and whether its page without the key is held to differing
    // across offsets.
    for (width, contrasted) in [
        (0.0, false),
        (0.3, false),
        (1.3, true),
        (1.6, false),
        (2.4, false),
        (2.9, false),
    ] {
        let whole = whole_pixels(width);
        for horizontal in [true, false] {
            let mut copies = Vec::new();
            for phase in phases {
                // A horizontal line at user y = 20 + phase, device y = 44 −
                // phase; a vertical one at x = 20 + phase.
                let (a, b) = (8.0 + phase, 56.0 + phase);
                let at = 20.0 + phase;
                let body = if horizontal {
                    format!("{width} w {a} {at} m {b} {at} l S")
                } else {
                    format!("{width} w {at} {a} m {at} {b} l S")
                };
                let page = shown("/SA true", &body);
                let lines = if horizontal {
                    covered(64.0 - at, whole)
                } else {
                    covered(at, whole)
                };
                for along in 12..52 {
                    for across in 0..64 {
                        let (x, y) = if horizontal {
                            (along, across)
                        } else {
                            (across, along)
                        };
                        let want = if lines.contains(&across) { 0 } else { 255 };
                        assert_eq!(
                            red(&page, x, y),
                            want,
                            "width {width} as {whole}, {}, phase {phase}: pixel ({x}, {y})",
                            if horizontal { "horizontal" } else { "vertical" }
                        );
                    }
                }
                assert_eq!(
                    shown("/SA false", &body).data,
                    shown("", &body).data,
                    "/SA false moved a byte: {body}"
                );
                copies.push((page, shown("", &body)));
            }
            for (page, _) in &copies[1..] {
                assert_eq!(page.data, copies[0].0.data, "width {width}: a copy differs");
            }
            if contrasted {
                assert_ne!(
                    copies[0].1.data, copies[1].1.data,
                    "without the key the offsets paint alike"
                );
                let line = &copies[1].1;
                assert!(
                    (12..52).any(|along| (0..64).any(|across| {
                        let (x, y) = if horizontal {
                            (along, across)
                        } else {
                            (across, along)
                        };
                        let value = red(line, x, y);
                        value != 0 && value != 255
                    })),
                    "without the key the line covers whole pixels already"
                );
            }
        }

        // A diagonal, at a slope of a half, and a line under a map that
        // stretches y three times: no whole width to count, so the copies
        // paint alike.
        let diagonal = |phase: f64| {
            format!(
                "{} {} m {} {} l S",
                8.0 + phase,
                8.0 + phase,
                56.0 + phase,
                32.0 + phase
            )
        };
        let stretched = |phase: f64| {
            let y = 5.0 + phase / 3.0;
            format!("{} {y} m {} {y} l S", 8.0 + phase, 56.0 + phase)
        };
        let lines: [(&str, &dyn Fn(f64) -> String); 2] =
            [("", &diagonal), ("1 0 0 3 0 0 cm ", &stretched)];
        for (cm, body) in lines {
            let draw = |state: &str, phase: f64| {
                shown(state, &format!("{cm}{width} w {}", body(phase))).data
            };
            let first = draw("/SA true", phases[0]);
            for phase in &phases[1..] {
                assert_eq!(
                    draw("/SA true", *phase),
                    first,
                    "{cm}width {width}, phase {phase}"
                );
            }
            assert_eq!(draw("/SA false", 0.3), draw("", 0.3), "{cm}/SA false");
            if contrasted {
                assert_ne!(draw("", 0.1), draw("", 0.45), "{cm}the offsets paint alike");
            }
        }
    }

    // A stroked glyph: the wedge, `<0003>`, its left edge straight up from
    // its corner at the text origin and its bottom edge along the baseline, at
    // two offsets that round alike. At 20 points the corner is at device x
    // 10 + phase and the baseline at device y 38 − phase on the 48-point page.
    let glyph = |state: &str, width: f64, phase: f64| {
        let origin = 10.0 + phase;
        render(
            page(
                48,
                48,
                &format!("<< /ExtGState << /A << {state} >> >> /Font << /F0 6 0 R >> >>"),
                &format!("/A gs 0 G {width} w BT /F0 20 Tf 1 Tr {origin} {origin} Td <0003> Tj ET"),
                &curvy_type0(6),
            ),
            &options,
        )
    };
    for width in [1.3, 2.4] {
        let whole = whole_pixels(width);
        let page = glyph("/SA true", width, 0.1);
        assert!(page.data.contains(&0), "the glyph stroked nothing");
        assert_eq!(
            glyph("/SA true", width, 0.25).data,
            page.data,
            "width {width}: the glyph's copy differs"
        );
        assert_ne!(
            glyph("", width, 0.1).data,
            glyph("", width, 0.25).data,
            "width {width}: without the key the glyph's copies paint alike"
        );
        assert_eq!(
            glyph("/SA false", width, 0.1).data,
            glyph("", width, 0.1).data,
            "width {width}: /SA false moved the glyph"
        );
        // The left edge across rows 26 to 36, the bottom edge across columns
        // 12 to 18: whole pixels, none beside them. Column 19 is left out:
        // the curve rising from the bottom edge's far corner, at device x 21
        // once the grid moves it, bends left as it rises, so at two pixels
        // wide its stroke reaches a few hundredths of a pixel into column 19
        // in the row above the bottom edge, as a curve the grid keeps the
        // shape of does.
        let columns = covered(10.1, whole);
        for y in 26..37 {
            for x in columns.start - 1..columns.end + 1 {
                let want = if columns.contains(&x) { 0 } else { 255 };
                assert_eq!(
                    red(&page, x, y),
                    want,
                    "width {width}: left edge ({x}, {y})"
                );
            }
        }
        let rows = covered(37.9, whole);
        for x in 12..19 {
            for y in rows.start - 1..rows.end + 1 {
                let want = if rows.contains(&y) { 0 } else { 255 };
                assert_eq!(
                    red(&page, x, y),
                    want,
                    "width {width}: bottom edge ({x}, {y})"
                );
            }
        }
    }
}

/// **Stroke adjustment rounds the thinnest line** (10.7.5 over 8.4.3.2): the
/// width made whole is the one the stroke would draw at, the asked width
/// raised to `RenderOptions::thinnest_line`. Under `/SA true` a hairline and a
/// 1.3-pixel line at floors of 2, 2.4, 3 and 3.6 pixels, at three fractional
/// offsets, paint exactly the whole rows the rule gives the raised width,
/// computed here, and a 2.9-pixel line at a floor of 2 its own three; a
/// hairline under a map that stretches y three times, whose pen has no
/// extent, takes the floor's grid, two whole rows at a floor of 2; and a floor
/// of one pixel — under a pixel and a half, as every floor of the table is —
/// paints every adjusted line as the default floor does.
#[test]
fn stroke_adjustment_rounds_the_thinnest_line() {
    let at_floor = |floor: Option<f64>, body: &str| {
        render(
            adjusted_page("/SA true", body),
            &RenderOptions {
                thinnest_line: floor,
                ..RenderOptions::default()
            },
        )
    };
    // Along columns 12 to 51, inside every line's ends: `lines` wholly black,
    // every other row wholly white.
    let rows_painted = |page: &Bitmap, lines: core::ops::Range<u32>, what: &str| {
        for x in 12..52 {
            for y in 0..64 {
                let want = if lines.contains(&y) { 0 } else { 255 };
                assert_eq!(red(page, x, y), want, "{what}: pixel ({x}, {y})");
            }
        }
    };
    let phases = [0.1, 0.3, 0.45];

    for (width, floor) in [
        (0.0, 2.0),
        (0.0, 2.4),
        (0.0, 3.0),
        (0.0, 3.6),
        (1.3, 2.4),
        (1.3, 3.0),
        (2.9, 2.0),
    ] {
        let whole = whole_pixels(f64::max(width, floor));
        for phase in phases {
            // A horizontal line at user y = 20 + phase, device y = 44 − phase.
            let at = 20.0 + phase;
            let body = format!("{width} w {} {at} m {} {at} l S", 8.0 + phase, 56.0 + phase);
            rows_painted(
                &at_floor(Some(floor), &body),
                covered(64.0 - at, whole),
                &format!("width {width} at floor {floor} as {whole}, phase {phase}"),
            );
        }
    }

    // Under `1 0 0 3 0 0 cm` a hairline at user y = 5 + phase / 3 is at
    // device y = 49 − phase: the floor's two pixels are the stroke, on the
    // pixel boundary nearest its line.
    for phase in phases {
        let y = 5.0 + phase / 3.0;
        let body = format!(
            "1 0 0 3 0 0 cm 0 w {} {y} m {} {y} l S",
            8.0 + phase,
            56.0 + phase
        );
        rows_painted(
            &at_floor(Some(2.0), &body),
            covered(49.0 - phase, 2),
            &format!("a stretched hairline at floor 2, phase {phase}"),
        );
    }

    // A floor of one pixel rounds as the table's 0.8 does.
    for width in [0.0, 0.3, 1.3, 2.4] {
        let body = format!("{width} w 8.3 20.3 m 56.3 20.3 l S 20.3 8.3 m 20.3 56.3 l S");
        assert_eq!(
            at_floor(Some(1.0), &body).data,
            at_floor(None, &body).data,
            "width {width}: a floor of one pixel moved an adjusted line"
        );
    }
}

/// **An adjusted tile is the page under it** (ruling 5): the grid is the
/// page's device pixels, the frame a tile's canvas stands in, so a tile
/// adjusts the page's strokes and is its rectangle of the page byte for byte.
#[test]
fn an_adjusted_tile_is_the_page_under_it() {
    let body = "1.3 w 5.3 7.7 m 58.4 7.7 l S 2.4 w 20.2 10.1 m 20.2 60.6 l S \
                0.7 w 10.3 20.6 m 50.1 55.9 l S \
                1.6 w 30.2 30.4 m 55 30 55 50 30 50 c S";
    let doc = Document::open(adjusted_page("/SA true", body)).expect("it opens");
    let page = doc.page(0).expect("a page");
    for scale in [1.0, 2.0] {
        let options = RenderOptions {
            scale,
            ..RenderOptions::default()
        };
        let whole = page.render(&options);
        let side = whole.width;
        for (x, y, w, h) in [
            (0, 0, 21, 13),
            (21, 13, 17, 29),
            (7, 37, side - 7, side - 37),
        ] {
            let tile = page.render(&RenderOptions {
                region: Some(PixelRegion::new(x, y, w, h)),
                ..options.clone()
            });
            for row in 0..h {
                let from = (y + row) as usize * whole.stride + x as usize * 3;
                assert_eq!(
                    &tile.data[row as usize * tile.stride..][..w as usize * 3],
                    &whole.data[from..from + w as usize * 3],
                    "tile ({x}, {y}) row {row} at {scale}x"
                );
            }
        }
    }
}

// ---- halftones on the 1-bit output (RC-08.9) -------------------------------

/// A threshold array's rectangles as the test lays them: the first, `(w, h)`,
/// and under it the second, `(w2, h2)` — its first row right under the
/// first's last row, from its column (10.6.5.4, 10.6.5.5) — `(0, 0)` for
/// none.
#[derive(Clone, Copy, Debug)]
struct Rectangles {
    first: (i64, i64),
    second: (i64, i64),
}

/// **The test's own tiling** of `cell` over a page `width` by `height`
/// pixels: its first pixel at device pixel `origin` and a copy at every point
/// `a·(w, −h2) + b·(w2, h)` of the lattice from there, the copy one step
/// along either filling the notch beside the narrower rectangle. For each
/// pixel, row by row, the index into the array — the first rectangle's
/// thresholds row by row, then the second's — of the copy's pixel lying on
/// it. Asserts every pixel lies under exactly one copy.
fn tiling(cell: Rectangles, origin: (i64, i64), width: u32, height: u32) -> Vec<usize> {
    let ((w, h), (w2, h2)) = (cell.first, cell.second);
    let (pw, ph) = (i64::from(width), i64::from(height));
    let mut under: Vec<Option<usize>> = vec![None; (pw * ph) as usize];
    let reach = [origin.0, pw - origin.0, origin.1, ph - origin.1]
        .iter()
        .map(|v| v.abs())
        .max()
        .unwrap_or(0)
        + w
        + h
        + w2
        + h2
        + 2;
    for a in -reach..=reach {
        for b in -reach..=reach {
            let (cx, cy) = (origin.0 + a * w + b * w2, origin.1 - a * h2 + b * h);
            if cx + w.max(w2) <= 0 || cx >= pw || cy + h + h2 <= 0 || cy >= ph {
                continue;
            }
            let pixels = (0..h)
                .flat_map(|v| (0..w).map(move |u| (u, v)))
                .chain((0..h2).flat_map(|v| (0..w2).map(move |u| (u, h + v))));
            for (index, (u, v)) in pixels.enumerate() {
                let (x, y) = (cx + u, cy + v);
                if x < 0 || x >= pw || y < 0 || y >= ph {
                    continue;
                }
                let slot = &mut under[(y * pw + x) as usize];
                assert!(slot.is_none(), "{cell:?}: ({x}, {y}) under two copies");
                *slot = Some(index);
            }
        }
    }
    under
        .into_iter()
        .enumerate()
        .map(|(i, index)| index.unwrap_or_else(|| panic!("{cell:?}: pixel {i} under no copy")))
        .collect()
}

/// A threshold array the test screens with: its halftone's entries, its
/// thresholds as written — bytes, or sixteen-bit values, the high byte first
/// (10.6.5.5) — and how they are laid.
struct Array {
    entries: &'static str,
    thresholds: Vec<u32>,
    sixteen: bool,
    cell: Rectangles,
}

impl Array {
    /// The array's stream, `more` entries beside its own, its thresholds in
    /// hexadecimal.
    fn object_with(&self, more: &str) -> String {
        let hex: String = self
            .thresholds
            .iter()
            .map(|t| {
                if self.sixteen {
                    format!("{t:04X}")
                } else {
                    format!("{t:02X}")
                }
            })
            .collect();
        stream(
            &format!("{} {more} /Filter /ASCIIHexDecode", self.entries),
            &format!("{hex}>"),
        )
    }

    /// Whether grey `g` is black under threshold `t` of this array: 10.6.4's
    /// comparison, a threshold of 0 read as 1, an 8-bit array's in 8 bits
    /// and a 16-bit one's with the grey at its level of 65 535.
    fn black(&self, g: u8, t: u32) -> bool {
        let t = t.max(1);
        if self.sixteen {
            257 * u32::from(g) < t
        } else {
            u32::from(g) < t
        }
    }
}

/// The arrays, objects 9 to 12: a type 6 of 5 by 3; a type 10 of squares of
/// 3 and 2; a type 16 of one rectangle, 4 by 3; and a type 16 of two, 3 by 2
/// over 4 by 3. Each holds a threshold of 0 and its depth's white, the rest
/// spread over its depth.
fn arrays() -> [Array; 4] {
    let spread = |count: u32, top: u32, step: u32| -> Vec<u32> {
        (0..count)
            .map(|i| match i {
                0 => 0,
                1 => top,
                _ => (i * step + 37) % (top + 1),
            })
            .collect()
    };
    [
        Array {
            entries: "/HalftoneType 6 /Width 5 /Height 3",
            thresholds: spread(15, 255, 239),
            sixteen: false,
            cell: Rectangles {
                first: (5, 3),
                second: (0, 0),
            },
        },
        Array {
            entries: "/HalftoneType 10 /Xsquare 3 /Ysquare 2",
            thresholds: spread(13, 255, 151),
            sixteen: false,
            cell: Rectangles {
                first: (3, 3),
                second: (2, 2),
            },
        },
        Array {
            entries: "/HalftoneType 16 /Width 4 /Height 3",
            thresholds: spread(12, 65_535, 40_503),
            sixteen: true,
            cell: Rectangles {
                first: (4, 3),
                second: (0, 0),
            },
        },
        Array {
            entries: "/HalftoneType 16 /Width 3 /Height 2 /Width2 4 /Height2 3",
            thresholds: spread(18, 65_535, 25_013),
            sixteen: true,
            cell: Rectangles {
                first: (3, 2),
                second: (4, 3),
            },
        },
    ]
}

/// What every halftone page paints: flat greys of 0.2, 0.5 and 0.85 in bands
/// 10, 10 and 8 points wide, and over the last 12 points a ramp — a
/// DeviceGray image of 12 samples from black up, each a pixel wide at 72 dpi.
const GREYS: &str = "0.2 g 0 0 10 30 re f 0.5 g 10 0 10 30 re f 0.85 g 20 0 8 30 re f \
                     q 12 0 0 30 28 0 cm /Ramp Do Q";

/// Object 6, the ramp; 7 and 8, the inverting and halving curves; 9 to 12,
/// the arrays.
fn halftone_objects(arrays: &[Array]) -> Vec<String> {
    let ramp: String = (0..12u32).map(|i| format!("{:02X}", i * 23)).collect();
    let mut objects = vec![
        stream(
            "/Type /XObject /Subtype /Image /Width 12 /Height 1 /ColorSpace /DeviceGray \
             /BitsPerComponent 8 /Filter /ASCIIHexDecode",
            &format!("{ramp}>"),
        ),
        calculator(INVERT),
        calculator(HALF),
    ];
    objects.extend(arrays.iter().map(|array| array.object_with("")));
    objects
}

/// A 40 by 30 point page drawing `content`, its graphics states `states` and
/// the ramp in its resources, over `objects`.
fn halftone_page(states: &str, content: &str, objects: &[String]) -> Vec<u8> {
    page(
        40,
        30,
        &format!("<< /ExtGState << {states} >> /XObject << /Ramp 6 0 R >> >>"),
        content,
        objects,
    )
}

/// The grey a 1-bit render reads at every pixel of `bytes`'s page: its
/// opaque `Rgba8` render, each pixel as `Gray8` stores it, row by row. A
/// halftone moves no pixel of it, a continuous-tone render using none.
fn page_grey(bytes: Vec<u8>) -> Vec<u8> {
    let bitmap = render(bytes, &options(PixelFormat::Rgba8));
    let (w, h) = (bitmap.width as usize, bitmap.height as usize);
    (0..w * h)
        .map(|i| {
            let at = (i / w) * bitmap.stride + (i % w) * 4;
            render_support::grey_of(bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2])
        })
        .collect()
}

/// `bytes`'s page rendered to one bit at 72 dpi by `screening`, asserting
/// its display list screens the same bits.
fn one_bit(bytes: Vec<u8>, screening: tinker_pdf::Screening) -> tinker_pdf::Bilevel {
    let doc = Document::open(bytes).expect("the document opens");
    let page = doc.page(0).expect("a page");
    let options = RenderOptions::default();
    let direct = page.render_bilevel(&options, screening);
    let listed = page.display_list().render_bilevel(&options, screening);
    assert_eq!(
        listed.data, direct.data,
        "a display list screens the same bits"
    );
    direct
}

/// Asserts `bilevel`'s bits are `black`'s, pixel by pixel, row by row, and
/// that they hold black and white both.
#[track_caller]
fn screened_bits_are(bilevel: &tinker_pdf::Bilevel, black: &[bool], what: &str) {
    let w = bilevel.width as usize;
    assert_eq!(black.len(), w * bilevel.height as usize, "{what}: the size");
    for (i, &want) in black.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        assert_eq!(
            render_support::bit_at(&bilevel.data, bilevel.stride, x, y),
            want,
            "{what}: pixel ({x}, {y})"
        );
    }
    assert!(
        black.iter().any(|&b| b) && black.iter().any(|&b| !b),
        "{what}: black and white both"
    );
}

/// Whether grey `g` at device pixel `(x, y)` is black under the default
/// screen: the dispersed-dot matrix from its recurrence, `min(B₁₆ + 1, 255)`,
/// anchored at the page frame.
fn default_black(g: u8, x: usize, y: usize) -> bool {
    u32::from(g) < (render_support::dispersed_dot(x % 16, y % 16, 16) + 1).min(255)
}

/// **A threshold array's dot pattern is the test's** (10.6.4, 10.6.5.3 to
/// 10.6.5.6, ISO 32000-2's `/HTO`): flat greys and a ramp under a type 6, a
/// type 10, and a type 16 halftone of one rectangle and of two — each set
/// directly, from an `/HTO` point, as a type 5's `/Gray` entry beside
/// another `/Default`, as a type 5's `/Default` beside a `/Cyan`, and from an
/// `/HTO` set under a `cm` that a later `cm` does not move — screen to the
/// bits the test computes at every pixel from the threshold its own tiling
/// of the array lays there and the page's grey; a display list screens the
/// same bits; and a page without `/HT` screens as RC-06's ordered dither,
/// byte for byte.
#[test]
fn a_threshold_array_s_dot_pattern_is_the_test_s() {
    let arrays = arrays();
    let objects = halftone_objects(&arrays);
    let grey = page_grey(halftone_page("", GREYS, &objects));
    let (w, h) = (40u32, 30u32);
    for (index, array) in arrays.iter().enumerate() {
        let object = 9 + index;
        let other = 9 + (index + 1) % arrays.len();
        // The state, the `cm` before the `gs` and the one undoing it after,
        // and the origin in device pixels the test places the array at.
        let cases = [
            (
                format!("<< /HT {object} 0 R >>"),
                ("", ""),
                (0, 0),
                "set directly",
            ),
            (
                format!("<< /HT {object} 0 R /HTO [7 9] >>"),
                ("", ""),
                (7, 21),
                "from /HTO",
            ),
            (
                format!(
                    "<< /HT << /HalftoneType 5 /Gray {object} 0 R /Default {other} 0 R >> \
                     /HTO [7 9] >>"
                ),
                ("", ""),
                (7, 21),
                "a type 5's /Gray",
            ),
            (
                format!("<< /HT << /HalftoneType 5 /Cyan {other} 0 R /Default {object} 0 R >> >>"),
                ("", ""),
                (0, 0),
                "a type 5's /Default",
            ),
            (
                format!("<< /HT {object} 0 R /HTO [7 9] >>"),
                ("1 0 0 1 3 4 cm", "1 0 0 1 -3 -4 cm"),
                (10, 17),
                "an /HTO under a cm",
            ),
        ];
        for (state, (before, after), origin, how) in cases {
            let bytes = halftone_page(
                &format!("/H {state}"),
                &format!("{before} /H gs {after} {GREYS}"),
                &objects,
            );
            let bilevel = one_bit(bytes, tinker_pdf::Screening::Halftones);
            let what = format!("{}, {how}", array.entries);
            assert!(
                bilevel.warnings.is_empty(),
                "{what}: {:?}",
                bilevel.warnings
            );
            let laid = tiling(array.cell, origin, w, h);
            let black: Vec<bool> = (0..(w * h) as usize)
                .map(|i| array.black(grey[i], array.thresholds[laid[i]]))
                .collect();
            screened_bits_are(&bilevel, &black, &what);
        }
    }
    let plain = halftone_page("", GREYS, &objects);
    let by_halftones = one_bit(plain.clone(), tinker_pdf::Screening::Halftones);
    let dithered = one_bit(plain, tinker_pdf::Screening::OrderedDither);
    assert_eq!(
        by_halftones.data, dithered.data,
        "a page without /HT screens as RC-06's ordered dither"
    );
    let black: Vec<bool> = (0..(w * h) as usize)
        .map(|i| default_black(grey[i], i % w as usize, i / w as usize))
        .collect();
    screened_bits_are(&by_halftones, &black, "a page without /HT");
}

/// **Each point is screened by its topmost fully opaque object's halftone**
/// (11.7.5.2): a band painted under the type 6 array and the rest under the
/// type 16 pair, a square over the band painted at `ca 0.5` under the type
/// 10 array, and a strip at the right left unpainted. Each band's pixels
/// screen by its own array; the translucent square's, whose topmost object
/// is not fully opaque, and the strip's, which no object paints, by the
/// default screen. An ordered dither of the same page reads none of the
/// three.
#[test]
fn a_point_is_screened_by_its_topmost_fully_opaque_object_s_halftone() {
    let arrays = arrays();
    let objects = halftone_objects(&arrays);
    let states = "/A << /HT 9 0 R >> /B << /HT 12 0 R >> /C << /HT 10 0 R /ca 0.5 >>";
    let content = "/A gs 0.4 g 0 0 20 30 re f /B gs 0.6 g 20 0 16 30 re f /C gs 0.3 g 8 8 8 8 re f";
    let bytes = halftone_page(states, content, &objects);
    let grey = page_grey(bytes.clone());
    let bilevel = one_bit(bytes.clone(), tinker_pdf::Screening::Halftones);
    let (w, h) = (40u32, 30u32);
    let (band, pair) = (&arrays[0], &arrays[3]);
    let band_laid = tiling(band.cell, (0, 0), w, h);
    let pair_laid = tiling(pair.cell, (0, 0), w, h);
    let square = pixels(8, 8, 8, 8, 30);
    let black: Vec<bool> = (0..(w * h) as usize)
        .map(|i| {
            let (x, y) = ((i % w as usize) as u32, (i / w as usize) as u32);
            let g = grey[i];
            if inside(square, x, y) || x >= 36 {
                default_black(g, x as usize, y as usize)
            } else if x < 20 {
                band.black(g, band.thresholds[band_laid[i]])
            } else {
                pair.black(g, pair.thresholds[pair_laid[i]])
            }
        })
        .collect();
    screened_bits_are(&bilevel, &black, "each point by its own halftone");
    let dithered = one_bit(bytes, tinker_pdf::Screening::OrderedDither);
    let black: Vec<bool> = (0..(w * h) as usize)
        .map(|i| default_black(grey[i], i % w as usize, i / w as usize))
        .collect();
    screened_bits_are(&dithered, &black, "an ordered dither reads no /HT");
}

/// **A halftone's transfer function takes the grey function's place where
/// it screens** (10.5): under a `/TR` of the halving curve, the type 6 array
/// with a `/TransferFunction` of the inverting curve screens the page's grey
/// through the inverting curve alone; with `/TransferFunction /Identity`,
/// through neither; and with none, through the halving curve, the state's.
#[test]
fn a_halftone_s_transfer_function_takes_the_grey_one_s_place_where_it_screens() {
    let arrays = arrays();
    let mut objects = halftone_objects(&arrays);
    let six = &arrays[0];
    // Objects 13 and 14: the type 6 array with a transfer function of its own.
    objects.push(six.object_with("/TransferFunction 7 0 R"));
    objects.push(six.object_with("/TransferFunction /Identity"));
    let grey = page_grey(halftone_page("", GREYS, &objects));
    let (w, h) = (40u32, 30u32);
    let laid = tiling(six.cell, (0, 0), w, h);
    // The halftone's object and the curve the grey passes through under it.
    type Curve = Option<fn(f64) -> f64>;
    let curves: [(usize, Curve, &str); 3] = [
        (13, Some(invert), "its own curve"),
        (14, None, "/Identity"),
        (9, Some(half), "the state's curve"),
    ];
    for (object, curve, what) in curves {
        let bytes = halftone_page(
            &format!("/H << /TR 8 0 R /HT {object} 0 R >>"),
            &format!("/H gs {GREYS}"),
            &objects,
        );
        let bilevel = one_bit(bytes, tinker_pdf::Screening::Halftones);
        let mapped = curve.map(table);
        let black: Vec<bool> = (0..(w * h) as usize)
            .map(|i| {
                let g = mapped.map_or(grey[i], |table| table[usize::from(grey[i])]);
                six.black(g, six.thresholds[laid[i]])
            })
            .collect();
        screened_bits_are(&bilevel, &black, what);
    }
}

/// **A halftone that cannot screen screens as the default, and is named**
/// (rulings 2 and 10): a type 6 array whose stream holds fewer thresholds
/// than its cell, a type 16 of width 0 and a type 10 of two squares of no
/// pixels each screen the page by the default screen, named once by type and
/// reason though four objects paint under it; a halftone dictionary missing
/// a key the reader requires is no halftone, and the page screens by the
/// default screen with no word.
#[test]
fn a_halftone_that_cannot_screen_screens_as_the_default_and_is_named() {
    let arrays = arrays();
    let mut objects = halftone_objects(&arrays);
    // Objects 13 to 15.
    objects.push(stream(
        "/HalftoneType 6 /Width 5 /Height 3 /Filter /ASCIIHexDecode",
        "00112233445566778899>",
    ));
    objects.push(stream(
        "/HalftoneType 16 /Width 0 /Height 3 /Filter /ASCIIHexDecode",
        "0000>",
    ));
    objects.push(stream(
        "/HalftoneType 10 /Xsquare 0 /Ysquare 0 /Filter /ASCIIHexDecode",
        "00>",
    ));
    let grey = page_grey(halftone_page("", GREYS, &objects));
    let (w, h) = (40u32, 30u32);
    let black: Vec<bool> = (0..(w * h) as usize)
        .map(|i| default_black(grey[i], i % w as usize, i / w as usize))
        .collect();
    let cases: [(&str, Option<(i64, &str)>); 4] = [
        ("/HT 13 0 R", Some((6, "ThresholdsShort"))),
        ("/HT 14 0 R", Some((16, "NoCell"))),
        ("/HT 15 0 R", Some((10, "NoCell"))),
        ("/HT << /HalftoneType 6 /Width 2 >>", None),
    ];
    for (entry, refused) in cases {
        let bytes = halftone_page(
            &format!("/H << {entry} >>"),
            &format!("/H gs {GREYS}"),
            &objects,
        );
        let bilevel = one_bit(bytes, tinker_pdf::Screening::Halftones);
        screened_bits_are(&bilevel, &black, entry);
        let named: Vec<tinker_pdf::RenderWarning> = refused
            .into_iter()
            .map(
                |(kind, reason)| tinker_pdf::RenderWarning::UnsupportedHalftone {
                    kind,
                    reason: reason.to_string(),
                },
            )
            .collect();
        assert_eq!(bilevel.warnings, named, "{entry}");
    }
}

// ---- type 1 halftones (RC-08.10) -------------------------------------------

/// The ramp stretched over the whole 40 by 30 point page, after `/H gs`.
const RAMP: &str = "/H gs q 40 0 0 30 0 0 cm /Ramp Do Q";

/// A spot function of a cell's coordinates.
type Spot = fn(f64, f64) -> f64;

/// Table 126's round dot, in the table's mathematics.
fn round_dot(x: f64, y: f64) -> f64 {
    let (ax, ay) = (x.abs(), y.abs());
    if ax + ay <= 1.0 {
        1.0 - (x * x + y * y)
    } else {
        (ax - 1.0) * (ax - 1.0) + (ay - 1.0) * (ay - 1.0) - 1.0
    }
}

/// Table 126's line screen.
fn line(_: f64, y: f64) -> f64 {
    -y.abs()
}

/// The spot function object 13 writes, `{ dup mul 0.5 mul exch 0.5 mul add }`.
fn half_square(x: f64, y: f64) -> f64 {
    y * y * 0.5 + x * 0.5
}

/// **The cell the test builds by the design's rule** for a type 1 halftone
/// of `frequency` cells an inch at `angle` degrees, at 72 dpi (10.6.5.2;
/// `docs/design/device-dependent-state.md`, "Halftones and their origin"):
/// its side `s = 72 / frequency`, its step `(X, Y) = (round(s cos θ),
/// round(s sin θ))`, the angle counterclockwise in device space; the two
/// squares of its lattice — the step turned by quarter turns to `(p, q)` with
/// `p ≥ 0` and `q > 0`, the first of side `q`, the second of side `p` under
/// it — and each of their pixels, the first's row by row and then the
/// second's, at the cell coordinates of its centre, `(2u − 1, 2v − 1)` of its
/// projections on the step and its quarter turn; ranked by `spot` there,
/// ties in that order, rank `r` of `n` at `ceil((r + 1) × 65 535 / n)`. The
/// squares as the test tiles them, and their thresholds.
fn spot_cell(frequency: f64, angle: f64, spot: Spot) -> (Rectangles, Vec<u32>) {
    let side = 72.0 / frequency;
    let theta = angle.to_radians();
    let (x, y) = (side * theta.cos(), side * theta.sin());
    // Far from a half, so the rounding is the engine's whatever the sine.
    for v in [x, y] {
        assert!(
            (v - v.floor() - 0.5).abs() > 0.01,
            "{v} rounds alike anywhere"
        );
    }
    let (x, y) = (x.round() as i64, y.round() as i64);
    let (p, q) = [(x, y), (-y, x), (-x, -y), (y, -x)]
        .into_iter()
        .find(|&(p, q)| p >= 0 && q > 0)
        .expect("a step");
    let d = x * x + y * y;
    let pixels: Vec<(i64, i64)> = (0..q)
        .flat_map(|j| (0..q).map(move |i| (i, j)))
        .chain((0..p).flat_map(|j| (0..p).map(move |i| (i, q + j))))
        .collect();
    let values: Vec<f64> = pixels
        .iter()
        .map(|&(i, j)| {
            let along = ((2 * i + 1) * x + (2 * j + 1) * y).rem_euclid(2 * d);
            let across = ((2 * j + 1) * x - (2 * i + 1) * y).rem_euclid(2 * d);
            let value = spot(
                (along - d) as f64 / d as f64,
                (across - d) as f64 / d as f64,
            );
            value.clamp(-1.0, 1.0) + 0.0
        })
        .collect();
    let mut order: Vec<usize> = (0..pixels.len()).collect();
    order.sort_by(|&a, &b| values[a].total_cmp(&values[b]).then(a.cmp(&b)));
    let n = order.len() as u32;
    let mut thresholds = vec![0u32; order.len()];
    for (rank, &index) in order.iter().enumerate() {
        thresholds[index] = ((rank as u32 + 1) * 65_535).div_ceil(n);
    }
    (
        Rectangles {
            first: (q, q),
            second: (p, p),
        },
        thresholds,
    )
}

/// **A spot-function screen is the cell the test builds** (10.6.3,
/// 10.6.5.2): a grey ramp under a type 1 halftone of the predefined round
/// dot, of the line screen and of a spot function written as a type 4
/// function, each at 30 and 75 degrees and at 12 and 9 cells an inch,
/// screens at every pixel to the comparison of its grey with the threshold
/// the test's own tiling lays there of the cell the test builds by the
/// design's rule; the round dot from an `/HTO` point too; an array of names
/// screens by the first Table 126 holds; a display list screens the same
/// bits.
#[test]
fn a_spot_function_screen_is_the_cell_the_test_builds() {
    let arrays = arrays();
    let mut objects = halftone_objects(&arrays);
    // Object 13: the spot function written out.
    objects.push(stream(
        "/FunctionType 4 /Domain [-1 1 -1 1] /Range [-1 1]",
        "{ dup mul 0.5 mul exch 0.5 mul add }",
    ));
    let grey = page_grey(halftone_page("", RAMP, &objects));
    let (w, h) = (40u32, 30u32);
    let spots: [(&str, Spot); 3] = [
        ("/Round", round_dot),
        ("/Line", line),
        ("13 0 R", half_square),
    ];
    for (named, spot) in spots {
        for angle in [30.0, 75.0] {
            for frequency in [12.0, 9.0] {
                let (cell, thresholds) = spot_cell(frequency, angle, spot);
                let screen = format!(
                    "<< /HalftoneType 1 /Frequency {frequency} /Angle {angle} \
                     /SpotFunction {named} >>"
                );
                let mut cases = vec![(format!("<< /HT {screen} >>"), (0, 0))];
                if named == "/Round" {
                    cases.push((format!("<< /HT {screen} /HTO [7 9] >>"), (7, 21)));
                }
                for (state, origin) in cases {
                    let what = state.clone();
                    let bilevel = one_bit(
                        halftone_page(&format!("/H {state}"), RAMP, &objects),
                        tinker_pdf::Screening::Halftones,
                    );
                    assert!(
                        bilevel.warnings.is_empty(),
                        "{what}: {:?}",
                        bilevel.warnings
                    );
                    let laid = tiling(cell, origin, w, h);
                    let black: Vec<bool> = (0..(w * h) as usize)
                        .map(|i| 257 * u32::from(grey[i]) < thresholds[laid[i]])
                        .collect();
                    screened_bits_are(&bilevel, &black, &what);
                }
            }
        }
    }
    let by = |spot: &str| {
        let state = format!(
            "/H << /HT << /HalftoneType 1 /Frequency 12 /Angle 30 /SpotFunction {spot} >> >>"
        );
        one_bit(
            halftone_page(&state, RAMP, &objects),
            tinker_pdf::Screening::Halftones,
        )
    };
    assert_eq!(
        by("[/Vivid /Round /Line]").data,
        by("/Round").data,
        "an array of names screens by the first Table 126 holds"
    );
}

/// **A type 1 halftone no cell is built for screens as the default, and is
/// named** (rulings 2 and 10): a spot function no name of which Table 126
/// holds, a frequency of 0, one so high that the cell holds no pixel at 72
/// dpi, and one so low that it holds more than 2²⁰, each screen the page by
/// the default screen, named by type 1 and the reason.
#[test]
fn a_type_1_halftone_no_cell_is_built_for_screens_as_the_default() {
    let arrays = arrays();
    let objects = halftone_objects(&arrays);
    let grey = page_grey(halftone_page("", RAMP, &objects));
    let (w, h) = (40u32, 30u32);
    let black: Vec<bool> = (0..(w * h) as usize)
        .map(|i| default_black(grey[i], i % w as usize, i / w as usize))
        .collect();
    for (frequency, spot, reason) in [
        (12.0, "[/Vivid /Bold]", "UnknownSpotFunction"),
        (0.0, "/Round", "NoCell"),
        (500.0, "/Round", "NoCell"),
        (0.01, "/Round", "CellTooLarge"),
    ] {
        let state = format!(
            "/H << /HT << /HalftoneType 1 /Frequency {frequency} /Angle 45 \
             /SpotFunction {spot} >> >>"
        );
        let bilevel = one_bit(
            halftone_page(&state, RAMP, &objects),
            tinker_pdf::Screening::Halftones,
        );
        screened_bits_are(&bilevel, &black, &state);
        assert_eq!(
            bilevel.warnings,
            vec![tinker_pdf::RenderWarning::UnsupportedHalftone {
                kind: 1,
                reason: reason.to_string(),
            }],
            "{state}"
        );
    }
}

/// An 8 × 4 page drawing one isolated knockout group (11.4.6) over white: an
/// opaque red fill over the whole group, then a blue fill of `0 0 4.5 4` under
/// the graphics state `state` (object 7), its right edge halfway across
/// column 4 — whole pixels in columns 0 to 3, a partly covered edge in column
/// 4 and nothing past it. `more` is object 8 onward, for the state to name.
fn knockout_page(state: &str, more: &[String]) -> Vec<u8> {
    let group = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 8 4] \
         /Group << /S /Transparency /I true /K true >> \
         /Resources << /ExtGState << /E 7 0 R >> >>",
        "1 0 0 rg 0 0 8 4 re f /E gs 0 0 1 rg 0 0 4.5 4 re f",
    );
    let mut extra = vec![group, state.to_string()];
    extra.extend(more.iter().cloned());
    page(8, 4, "<< /XObject << /G 6 0 R >> >>", "/G Do", &extra)
}

/// **The alpha source splits shape from opacity** (RC-08.6): in an isolated
/// knockout group, a blue element over an opaque red one, at `ca 0.5` and
/// under a soft mask of luminosity 0.5, with `/AIS` false and true, renders
/// at a whole pixel and at a partly covered edge as 11.4.6's composite
/// computed here. The element's shape `f` is its coverage `c` and its
/// opacity `q` the constant alpha or the mask, or under the alpha source
/// both are shape, `f = c·a` and `q = 1` (11.6.4.3, 11.6.4.4); the group
/// starts transparent, so the result is `αg = (1 − f) + f·q` over the red's
/// alpha of one, its colour `(1 − f)·red + f·q·blue` premultiplied, and the
/// page each channel `(1 − f)·red + f·q·blue + (1 − αg)·white`. The coverage
/// of the edge is read off the same rectangle painted opaque; the one-number
/// restore this replaced weights the red by the coverage before the paint,
/// and is held to differ from the clause at the edge.
#[test]
fn alpha_is_shape_splits_shape_from_opacity() {
    // The edge's coverage, as the rectangle paints it.
    let opaque = render(
        page(8, 4, "<< >>", "0 0 0 rg 0 0 4.5 4 re f", &[]),
        &options(PixelFormat::Rgb8),
    );
    let level = |bitmap: &Bitmap, x: u32, y: u32, c: usize| {
        f64::from(bitmap.data[y as usize * bitmap.stride + x as usize * 3 + c]) / 255.0
    };
    let edge = 1.0 - level(&opaque, 4, 1, 0);
    assert!(
        (0.4..0.6).contains(&edge),
        "the edge is about half covered: {edge}"
    );
    let coverage = |x: u32| match x {
        0..=3 => 1.0,
        4 => edge,
        _ => 0.0,
    };

    let mask = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 8 4] \
         /Group << /S /Transparency /CS /DeviceGray >>",
        "0.5 g 0 0 8 4 re f",
    );
    let cases = [
        ("ca 0.5", "/ca 0.5", false),
        ("ca 0.5", "/ca 0.5", true),
        (
            "a soft mask of 0.5",
            "/SMask << /Type /Mask /S /Luminosity /G 8 0 R >>",
            false,
        ),
        (
            "a soft mask of 0.5",
            "/SMask << /Type /Mask /S /Luminosity /G 8 0 R >>",
            true,
        ),
    ];
    for (what, keys, ais) in cases {
        let state = format!("<< /Type /ExtGState {keys} /AIS {ais} >>");
        let bitmap = render(
            knockout_page(&state, std::slice::from_ref(&mask)),
            &options(PixelFormat::Rgb8),
        );
        let a = 0.5;
        for y in 0..4u32 {
            for x in 0..8u32 {
                let c = coverage(x);
                let (f, q) = if ais { (c * a, 1.0) } else { (c, a) };
                let alpha = (1.0 - f) + f * q;
                let red = [1.0, 0.0, 0.0];
                let blue = [0.0, 0.0, 1.0];
                for channel in 0..3 {
                    let want = (1.0 - f) * red[channel] + f * q * blue[channel] + (1.0 - alpha);
                    let got = level(&bitmap, x, y, channel);
                    assert!(
                        (got - want).abs() * 255.0 <= 2.0,
                        "{what}, /AIS {ais}: channel {channel} at ({x}, {y}) is {} \
                         against 11.4.6's {}",
                        got * 255.0,
                        want * 255.0
                    );
                }
                if x == 4 && !ais {
                    // The one-number restore: the red weighted out by the
                    // coverage first, then the blue at coverage times alpha.
                    let kept = 1.0 - c;
                    let e = c * q;
                    let green = e * 0.0 + (1.0 - e) * kept * 0.0 + (1.0 - (e + (1.0 - e) * kept));
                    assert!(
                        (level(&bitmap, x, y, 1) - green).abs() * 255.0 > 8.0,
                        "{what}: the edge is not the one-number restore's"
                    );
                }
            }
        }
    }
}

/// The coverage of each pixel of an RGB render of black on white: `1 − v/255`
/// of its red, by row.
fn coverage_of(bitmap: &Bitmap) -> Vec<f64> {
    let mut out = Vec::with_capacity((bitmap.width * bitmap.height) as usize);
    for y in 0..bitmap.height as usize {
        for x in 0..bitmap.width as usize {
            out.push(1.0 - f64::from(bitmap.data[y * bitmap.stride + x * 3]) / 255.0);
        }
    }
    out
}

/// The light of each pixel of an RGB render, by row, as fractions.
fn light_of(bitmap: &Bitmap) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity((bitmap.width * bitmap.height) as usize);
    for y in 0..bitmap.height as usize {
        for x in 0..bitmap.width as usize {
            let at = y * bitmap.stride + x * 3;
            out.push(core::array::from_fn(|c| {
                f64::from(bitmap.data[at + c]) / 255.0
            }));
        }
    }
    out
}

/// A paint of colour `c` at shape `f` and opacity `q` over `prev`, with the
/// initial white backdrop of an implicit knockout group where `knockout`
/// (11.4.6: `(1 − f)·prev + f·(q·B(W, c) + (1 − q)·W)`), or composited over
/// `prev` as one paint at `f·q` (11.3.6) where not; `multiply` blends by
/// 11.3.5's `Multiply`.
fn painted(
    prev: [f64; 3],
    c: [f64; 3],
    f: f64,
    q: f64,
    multiply: bool,
    knockout: bool,
) -> [f64; 3] {
    core::array::from_fn(|i| {
        if knockout {
            // Over the white the group began on, `B(W, c)` is `c` under
            // `Normal` and `Multiply` alike.
            (1.0 - f) * prev[i] + f * (q * c[i] + (1.0 - q))
        } else {
            let source = if multiply { prev[i] * c[i] } else { c[i] };
            f * q * source + (1.0 - f * q) * prev[i]
        }
    })
}

/// Asserts each pixel of `got` is `want` within `levels` of 255, and returns
/// how many pixels `want` and `other` part by more than ten levels.
#[track_caller]
fn composites(
    got: &[[f64; 3]],
    want: &[[f64; 3]],
    other: &[[f64; 3]],
    levels: f64,
    what: &str,
) -> usize {
    let mut parted = 0;
    for (at, ((g, w), o)) in got.iter().zip(want).zip(other).enumerate() {
        for c in 0..3 {
            assert!(
                (g[c] - w[c]).abs() * 255.0 <= levels,
                "{what}: pixel {at} component {c} is {} against {}",
                g[c] * 255.0,
                w[c] * 255.0
            );
        }
        if (0..3).any(|c| (w[c] - o[c]).abs() * 255.0 > 10.0) {
            parted += 1;
        }
    }
    parted
}

/// **Text knockout composites a text object as one element** (RC-08.7,
/// 9.3.8): two overlapping glyphs of one text object, red then blue, at
/// `ca 0.5` and under `/BM /Multiply`, with `/TK` true composite as two
/// elements of a non-isolated knockout group over the page — the blue
/// against the white the object began on — and with `/TK` false the blue over
/// the red, each pixel computed here from the glyphs' coverages, read off
/// opaque black renders of each alone. A `/TK` set between `BT` and `ET` is
/// ignored. Opaque `Normal` text draws the same bytes either way. And
/// 11.7.4.4's pair: a `b` path at `ca 0.5` and `CA 0.5` is a knockout group
/// of its fill and its stroke, the stroke against the white rather than over
/// the fill, and a translucent mode 2 glyph's whole stroke pixels are its
/// stroke over the white.
#[test]
fn text_knockout_composites_a_text_object_as_one_element() {
    let extra = curvy_type0(6);
    let (width, height) = (60u32, 40u32);
    let doc = |states: &str, content: &str| {
        page(
            width,
            height,
            &format!(
                "<< /ExtGState << {states} /On << /TK true >> /Off << /TK false >> >> \
                 /Font << /F0 6 0 R >> >>"
            ),
            content,
            &extra,
        )
    };
    let rgb = options(PixelFormat::Rgb8);
    // The face's solid wedge, twice, the second eight points on.
    let first = "BT /F0 30 Tf 4 8 Td <0003> Tj ET";
    let second = "BT /F0 30 Tf 12 8 Td <0003> Tj ET";
    let a = coverage_of(&render(doc("", &format!("0 g {first}")), &rgb));
    let b = coverage_of(&render(doc("", &format!("0 g {second}")), &rgb));
    assert!(
        a.iter().zip(&b).any(|(a, b)| *a > 0.5 && *b > 0.5),
        "the glyphs overlap"
    );
    let object = |prefix: &str, inside: &str| {
        format!(
            "{prefix} BT /F0 30 Tf {inside} 4 8 Td 1 0 0 rg <0003> Tj 8 0 Td 0 0 1 rg <0003> Tj ET"
        )
    };
    let red = [1.0, 0.0, 0.0];
    let blue = [0.0, 0.0, 1.0];
    for (what, states, multiply) in [
        ("ca 0.5", "/S << /ca 0.5 >>", false),
        ("Multiply", "/S << /BM /Multiply >>", true),
    ] {
        let q = if multiply { 1.0 } else { 0.5 };
        let expect = |knockout: bool| -> Vec<[f64; 3]> {
            a.iter()
                .zip(&b)
                .map(|(&fa, &fb)| {
                    let after_red = painted([1.0; 3], red, fa, q, multiply, false);
                    painted(after_red, blue, fb, q, multiply, knockout)
                })
                .collect()
        };
        let (on, off) = (expect(true), expect(false));
        let knocked = light_of(&render(doc(states, &object("/S gs /On gs", "")), &rgb));
        let parted = composites(&knocked, &on, &off, 3.0, &format!("{what}, /TK true"));
        assert!(parted > 0, "{what}: knocking out and not part somewhere");
        let plain = light_of(&render(doc(states, &object("/S gs /Off gs", "")), &rgb));
        composites(&plain, &off, &on, 3.0, &format!("{what}, /TK false"));
        // Set between `BT` and `ET`, the flag is ignored: the object knocks
        // out as `/TK` was at its `BT`.
        let inside = light_of(&render(
            doc(states, &object("/S gs /On gs", "/Off gs")),
            &rgb,
        ));
        composites(
            &inside,
            &on,
            &off,
            3.0,
            &format!("{what}, /TK false inside"),
        );
    }

    // Text objects do not nest (9.4.1): a second `BT` goes on with the one open, until
    // the first `ET`.
    let nested = |second: &str| {
        let content = format!(
            "/S gs BT /F0 30 Tf 1 0 0 rg 4 8 Td <0003> Tj {second} 0 0 1 rg <0003> Tj ET {}",
            "ET".repeat(second.matches("BT").count())
        );
        render(doc("/S << /ca 0.5 >>", &content), &rgb).data
    };
    let one = nested("8 0 Td");
    assert_eq!(nested("BT 12 8 Td"), one, "one text object");
    assert_ne!(nested("ET BT 12 8 Td"), one, "two of them");

    // Opaque `Normal` text: the same bytes with the flag on and off.
    let on = render(doc("", &object("/On gs", "")), &rgb);
    let off = render(doc("", &object("/Off gs", "")), &rgb);
    assert_eq!(on.data, off.data, "opaque Normal text knocks nothing out");

    // 11.7.4.4: `b` at half alpha, a red fill and a thick blue stroke.
    let path = "10 10 30 20 re";
    let fill = coverage_of(&render(doc("", &format!("0 g {path} f")), &rgb));
    let stroke = coverage_of(&render(doc("", &format!("0 G 6 w {path} S")), &rgb));
    let pair = light_of(&render(
        doc(
            "/S << /ca 0.5 /CA 0.5 >>",
            &format!("/S gs 1 0 0 rg 0 0 1 RG 6 w {path} b"),
        ),
        &rgb,
    ));
    let expect = |knockout: bool| -> Vec<[f64; 3]> {
        fill.iter()
            .zip(&stroke)
            .map(|(&ff, &fs)| {
                let after_fill = painted([1.0; 3], red, ff, 0.5, false, false);
                painted(after_fill, blue, fs, 0.5, false, knockout)
            })
            .collect()
    };
    let parted = composites(&pair, &expect(true), &expect(false), 3.0, "b at half alpha");
    assert!(
        parted > 0,
        "the stroke over its fill and against the white part"
    );

    // A mode 2 glyph at half alpha, `/TK` false: its whole stroke pixels are
    // the stroke over the white, not over the fill.
    let glyph = "BT /F0 30 Tf 4 8 Td <0003> Tj ET";
    let edge = coverage_of(&render(doc("", &format!("0 G 2 w 1 Tr {glyph}")), &rgb));
    let shown = light_of(&render(
        doc(
            "/S << /ca 0.5 /CA 0.5 >>",
            &format!("/S gs /Off gs 1 0 0 rg 0 0 1 RG 2 w 2 Tr {glyph}"),
        ),
        &rgb,
    ));
    let whole = edge.iter().filter(|&&f| f >= 1.0).count();
    assert!(whole > 0, "the glyph's stroke covers whole pixels");
    for (at, (&f, got)) in edge.iter().zip(&shown).enumerate() {
        if f < 1.0 {
            continue;
        }
        let want = painted([1.0; 3], blue, 1.0, 0.5, false, true);
        for c in 0..3 {
            assert!(
                (got[c] - want[c]).abs() * 255.0 <= 3.0,
                "mode 2: pixel {at} component {c} is {} against the stroke over white's {}",
                got[c] * 255.0,
                want[c] * 255.0
            );
        }
    }
}

/// **A stream ends no text object but its own** (9.4.1): an `ET` with no `BT`
/// before it in a form, in the group of a soft mask or in a glyph's procedure
/// leaves the translucent text object that it is drawn in one element, whose
/// second glyph knocks out the first.
#[test]
fn a_stray_end_of_text_ends_no_text_object_of_the_page() {
    let doc = |stray: &str, between: &str| {
        let glyph = stream("", &format!("8 0 0 0 8 8 d1 {stray} 0 0 8 8 re f"));
        let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 8 8] /FontMatrix [1 0 0 1 0 0] \
             /CharProcs << /a 7 0 R >> /Encoding << /Type /Encoding /Differences [97 /a] >> \
             /FirstChar 97 /LastChar 97 /Widths [8] >>";
        let form = |extra: &str, content: &str| {
            let entries = format!("/Type /XObject /Subtype /Form /BBox [0 0 20 16] {extra}");
            stream(&entries, &format!("{stray} {content}"))
        };
        let group = "/Group << /S /Transparency /CS /DeviceGray >>";
        page(
            20,
            16,
            "<< /ExtGState << /S << /ca 0.5 >> /M << /SMask << /S /Luminosity /G 9 0 R >> >> >> \
             /Font << /T3 6 0 R >> /XObject << /F 8 0 R >> >>",
            &format!(
                "/S gs BT /T3 1 Tf 4 4 Td 1 0 0 rg (a) Tj {between} 4 0 Td 0 0 1 rg (a) Tj ET"
            ),
            &[
                font.to_string(),
                glyph,
                form("", ""),
                form(group, "1 g 0 0 20 16 re f"),
            ],
        )
    };
    let rgb = options(PixelFormat::Rgb8);
    let whole = render(doc("", ""), &rgb);
    for between in ["", "/F Do", "/M gs"] {
        let shown = render(doc("ET", between), &rgb);
        assert_eq!(
            shown.data, whole.data,
            "with {between:?} between the glyphs"
        );
    }
}

// ---- fingerprints (RC-08.11) ----------------------------------------------------

/// The SHA-256 of `width`, `height` (big-endian) and `data`, as
/// `determinism.rs` hashes a render, in hex.
fn fingerprint(width: u32, height: u32, data: &[u8]) -> String {
    let mut input = Vec::with_capacity(data.len() + 8);
    input.extend_from_slice(&width.to_be_bytes());
    input.extend_from_slice(&height.to_be_bytes());
    input.extend_from_slice(data);
    tinker_pdf_crypto::sha2::sha256(&input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A render's fingerprint, the render first held to have painted something
/// and to have warned of nothing.
fn hashed_render(bitmap: &Bitmap, what: &str) -> String {
    assert!(bitmap.warnings.is_empty(), "{what}: {:?}", bitmap.warnings);
    let pixel = bitmap.format.pixel_bytes();
    let first = &bitmap.data[..pixel];
    assert!(
        bitmap.data.chunks_exact(pixel).any(|p| p != first),
        "{what}: the page is one colour"
    );
    fingerprint(bitmap.width, bitmap.height, &bitmap.data)
}

/// Every device-dependent path's page, each named, as its fingerprint: a
/// page under each applied key — the transfer functions, black generation
/// and undercolour removal on ink, flatness, smoothness, stroke adjustment,
/// the alpha source and text knockout — and each halftone type screening the
/// 1-bit output.
fn device_dependent_pages() -> Vec<(&'static str, String)> {
    let rgb = options(PixelFormat::Rgb8);
    let mut out = Vec::new();

    out.push((
        "transfer",
        hashed_render(
            &render(objects_page("/TR [6 0 R 7 0 R 8 0 R 9 0 R]"), &rgb),
            "transfer",
        ),
    ));
    let ink = page(
        40,
        20,
        "<< /ExtGState << /G << /BG2 6 0 R /UCR2 7 0 R >> >> >>",
        "/G gs 0.2 0.6 0.9 rg 2 2 16 16 re f 0.8 0.3 0.1 rg 22 2 16 16 re f",
        &[calculator(BLACK_HALF), signed_calculator(REMOVE_LESS)],
    );
    out.push((
        "black generation and undercolour removal",
        hashed_render(&render(ink, &options(PixelFormat::CmykA8)), "ink"),
    ));
    out.push((
        "flatness",
        hashed_render(
            &render(flatness_page("/FL 20", &filled_shapes()), &rgb),
            "flatness",
        ),
    ));
    out.push((
        "smoothness",
        hashed_render(
            &render(
                smooth_page("/SM 0.05", &[patch_shading(6, None, &whole_patch(false))]),
                &rgb,
            ),
            "smoothness",
        ),
    ));
    out.push((
        "stroke adjustment",
        hashed_render(
            &render(
                adjusted_page(
                    "/SA true",
                    "1.3 w 8.3 20.3 m 56.3 20.3 l S 0.3 w 20.45 8 m 20.45 56 l S",
                ),
                &rgb,
            ),
            "stroke adjustment",
        ),
    ));
    let mask = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 8 4] \
         /Group << /S /Transparency /CS /DeviceGray >>",
        "0.5 g 0 0 8 4 re f",
    );
    out.push((
        "alpha source",
        hashed_render(
            &render(
                knockout_page(
                    "<< /Type /ExtGState /ca 0.75 \
                     /SMask << /Type /Mask /S /Luminosity /G 8 0 R >> /AIS true >>",
                    &[mask],
                ),
                &rgb,
            ),
            "alpha source",
        ),
    ));
    let text = page(
        60,
        40,
        "<< /ExtGState << /S << /ca 0.5 >> >> /Font << /F0 6 0 R >> >>",
        "/S gs BT /F0 30 Tf 4 8 Td 1 0 0 rg <0003> Tj 8 0 Td 0 0 1 rg <0003> Tj ET",
        &curvy_type0(6),
    );
    out.push((
        "text knockout",
        hashed_render(&render(text, &rgb), "text knockout"),
    ));

    let arrays = arrays();
    let objects = halftone_objects(&arrays);
    let bits = |state: &str, content: &str, what: &str| {
        let bilevel = one_bit(
            halftone_page(&format!("/H {state}"), content, &objects),
            tinker_pdf::Screening::Halftones,
        );
        assert!(
            bilevel.warnings.is_empty(),
            "{what}: {:?}",
            bilevel.warnings
        );
        fingerprint(bilevel.width, bilevel.height, &bilevel.data)
    };
    out.push((
        "halftone type 1",
        bits(
            "<< /HT << /HalftoneType 1 /Frequency 12 /Angle 30 /SpotFunction /Round >> >>",
            RAMP,
            "type 1",
        ),
    ));
    for (index, name) in [
        "halftone type 6",
        "halftone type 10",
        "halftone type 16",
        "halftone type 16, two rectangles",
    ]
    .into_iter()
    .enumerate()
    {
        let object = 9 + index;
        out.push((
            name,
            bits(
                &format!("<< /HT {object} 0 R >>"),
                &format!("/H gs {GREYS}"),
                name,
            ),
        ));
    }
    out.push((
        "halftone type 5",
        bits(
            "<< /HT << /HalftoneType 5 /Gray << /HalftoneType 1 /Frequency 10 /Angle 45 \
             /SpotFunction /Line >> /Default 9 0 R >> >>",
            &format!("/H gs {GREYS}"),
            "type 5",
        ),
    ));
    out
}

/// The committed fingerprint of every page [`device_dependent_pages`] draws.
/// A value two targets disagree on is a determinism bug — the spot-function
/// cell and the screened pages are where a platform transcendental would show
/// first — never a table edit.
const DEVICE_FINGERPRINTS: &[(&str, &str)] = &[
    (
        "transfer",
        "a81693ffa8061d82e013bafe1039024c735aa7409a791cb0615006d4275ff1fd",
    ),
    (
        "black generation and undercolour removal",
        "9aab38f823609dd7b0b465c51a5a21b93671ca9bfd89ce5ad0064cbedbd7a9a4",
    ),
    (
        "flatness",
        "b5f0ac068ba1e1b45b6e8a40eb1c51b5b588fee78c8caff462c9f47d9899c0bc",
    ),
    (
        "smoothness",
        "487efb37a48b0d4bf1f6df755b6baa5ae8793f335fefb04970f8e97bb02dba0f",
    ),
    (
        "stroke adjustment",
        "0d806c479ad1ceeb3cfe8e6297b4a0a1edd756928d1673cbfdc7a42401271ab0",
    ),
    (
        "alpha source",
        "050241b04c32d82ba298803af34abd941f679cec1019d480ba40f28be059c746",
    ),
    (
        "text knockout",
        "55a58f76dc3b2cf328476390549578be717cd268ef358e1d6a089859a88ca534",
    ),
    (
        "halftone type 1",
        "336cd8c1faefe115c5a13e7109aa7df8625fd8b6f9212eb1adc6d2023f017920",
    ),
    (
        "halftone type 6",
        "2c01e58214b888d8963636215d31d9b6c7bd64ea5372504962a342849342f050",
    ),
    (
        "halftone type 10",
        "29db0e2e7c58a5b999387c30b357f486ad642a4aa69c6f1f5cd84d9e783eec8f",
    ),
    (
        "halftone type 16",
        "6da9583bdb3db95584166c567caa8b19b35be1440d9a92c58e5b6c7853c1cc29",
    ),
    (
        "halftone type 16, two rectangles",
        "4d7b4c178f2af219e95fa61a65c613f8e7bef2cb99b3a2d1434064003a02856c",
    ),
    (
        "halftone type 5",
        "fc2dc6dbab1152363caeece3bc3009fd346b5152fd79067a89505d476d5150ec",
    ),
];

/// **Device-dependent rendering is stable across targets** (RC-08.11): each
/// page of [`device_dependent_pages`] hashes to its committed
/// [`DEVICE_FINGERPRINTS`] value, as `determinism.rs` holds the page
/// fingerprints; a mismatch prints the replacement lines.
#[test]
fn device_dependent_rendering_is_stable_across_targets() {
    let pages = device_dependent_pages();
    let mut wrong = Vec::new();
    for (name, actual) in &pages {
        let want = DEVICE_FINGERPRINTS
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, h)| *h)
            .unwrap_or_default();
        if *actual != want {
            wrong.push(format!(
                "    (\n        \"{name}\",\n        \"{actual}\",\n    ),"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "device-dependent rendering does not match the committed fingerprints.\n\n\
         If two targets disagree, this is a determinism bug — find the \
         arithmetic that is not target-stable, do not update the table.\n\
         If this is a deliberate rendering change, paste these in:\n\n{}\n",
        wrong.join("\n")
    );
    assert_eq!(
        DEVICE_FINGERPRINTS.len(),
        pages.len(),
        "every page has a fingerprint, or the test passes by not looking"
    );
}

/// **Glyphs drawn in stripes knock out by each channel's coverage**
/// (RC-08.7 with RC-10.4, 9.3.8, `docs/design/lcd-text.md`): two overlapping
/// glyphs of one text object, red then blue at `ca 0.5`, drawn in RGB
/// stripes, are two elements of the object's knockout group, each colour
/// channel weighed by its own coverage as a stripe composites it — computed
/// here per channel from each glyph's three coverages, read off opaque black
/// striped renders of each alone — and with `/TK` false the blue over the
/// red.
#[test]
fn glyphs_in_stripes_knock_out_by_each_channel_s_coverage() {
    let extra = curvy_type0(6);
    let doc = |states: &str, content: &str| {
        page(
            60,
            40,
            &format!("<< /ExtGState << {states} /Off << /TK false >> >> /Font << /F0 6 0 R >> >>"),
            content,
            &extra,
        )
    };
    let striped = RenderOptions {
        subpixel: Some(tinker_pdf::SubpixelOrder::Rgb),
        ..options(PixelFormat::Rgb8)
    };
    let channels = |bitmap: &Bitmap| -> Vec<[f64; 3]> {
        light_of(bitmap)
            .into_iter()
            .map(|light| light.map(|v| 1.0 - v))
            .collect()
    };
    let a = channels(&render(
        doc("", "0 g BT /F0 30 Tf 4 8 Td <0003> Tj ET"),
        &striped,
    ));
    let b = channels(&render(
        doc("", "0 g BT /F0 30 Tf 12 8 Td <0003> Tj ET"),
        &striped,
    ));
    assert!(
        a.iter().any(|c| c[0] != c[2]),
        "the glyphs are drawn in stripes"
    );
    let object = |prefix: &str| {
        format!("{prefix} BT /F0 30 Tf 4 8 Td 1 0 0 rg <0003> Tj 8 0 Td 0 0 1 rg <0003> Tj ET")
    };
    let red = [1.0, 0.0, 0.0];
    let blue = [0.0, 0.0, 1.0];
    let expect = |knockout: bool| -> Vec<[f64; 3]> {
        a.iter()
            .zip(&b)
            .map(|(fa, fb)| {
                core::array::from_fn(|c| {
                    let after_red = painted([1.0; 3], red, fa[c], 0.5, false, false)[c];
                    painted([after_red; 3], blue, fb[c], 0.5, false, knockout)[c]
                })
            })
            .collect()
    };
    let (on, off) = (expect(true), expect(false));
    let states = "/S << /ca 0.5 >>";
    let knocked = light_of(&render(doc(states, &object("/S gs")), &striped));
    let parted = composites(&knocked, &on, &off, 3.0, "stripes, /TK true");
    assert!(parted > 0, "knocking out and not part somewhere");
    let plain = light_of(&render(doc(states, &object("/S gs /Off gs")), &striped));
    composites(&plain, &off, &on, 3.0, "stripes, /TK false");
}

/// **A Type 3 glyph drawn by an image knocks out as one element** (RC-08.7,
/// 9.3.8): two overlapping glyphs of a Type 3 font whose procedure draws an
/// 8 × 8 image mask, red then blue at `ca 0.5` in one text object, leave
/// where they overlap the blue over the white the object began on, and
/// where the red alone reaches the red over white: each glyph's procedure is
/// one element of the object's knockout, gathered between the save and the
/// restore the interpreter brackets it with. With `/TK` false the blue lies
/// over the red.
#[test]
fn a_type_3_glyph_drawn_by_an_image_knocks_out_as_one_element() {
    let glyph = stream(
        "",
        "8 0 0 0 8 8 d1 q 8 0 0 8 0 0 cm BI /W 1 /H 1 /IM true /BPC 1 ID \u{0} EI Q",
    );
    let font = "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 8 8] /FontMatrix [1 0 0 1 0 0] \
                /CharProcs << /a 7 0 R >> /Encoding << /Type /Encoding /Differences [97 /a] >> \
                /FirstChar 97 /LastChar 97 /Widths [8] /Resources << >> >>"
        .to_string();
    let doc = |prefix: &str| {
        page(
            20,
            16,
            "<< /ExtGState << /S << /ca 0.5 >> /Off << /TK false >> >> /Font << /T3 6 0 R >> >>",
            &format!("{prefix} BT /T3 1 Tf 4 4 Td 1 0 0 rg (a) Tj 4 0 Td 0 0 1 rg (a) Tj ET"),
            &[font.clone(), glyph.clone()],
        )
    };
    let rgb = options(PixelFormat::Rgb8);
    let at = |bitmap: &Bitmap, x: u32, y: u32| -> [u8; 3] {
        let i = y as usize * bitmap.stride + x as usize * 3;
        [bitmap.data[i], bitmap.data[i + 1], bitmap.data[i + 2]]
    };
    let knocked = render(doc("/S gs"), &rgb);
    let plain = render(doc("/S gs /Off gs"), &rgb);
    // Rows 4 to 11 from the top; the red alone at columns 4 to 7, both at
    // 8 to 11.
    for y in 4..12u32 {
        for x in 4..8u32 {
            for bitmap in [&knocked, &plain] {
                let red = at(bitmap, x, y);
                assert!(
                    red[0] == 255 && red[1].abs_diff(128) <= 1 && red[2].abs_diff(128) <= 1,
                    "the red alone at ({x}, {y}): {red:?}"
                );
            }
        }
        for x in 8..12u32 {
            let blue = at(&knocked, x, y);
            assert!(
                blue[0].abs_diff(128) <= 1 && blue[1].abs_diff(128) <= 1 && blue[2] == 255,
                "/TK true, the blue over white at ({x}, {y}): {blue:?}"
            );
            let over = at(&plain, x, y);
            assert!(
                over[0].abs_diff(128) <= 1
                    && over[1].abs_diff(64) <= 1
                    && over[2].abs_diff(191) <= 1,
                "/TK false, the blue over the red at ({x}, {y}): {over:?}"
            );
        }
    }
}
