//! The bitmap toolbox held to its closed forms (`docs/design/bitmap-toolbox.md`).
//!
//! Every reviewed raster golden in `tests/goldens/` and `tests/goldens/surfaces/`
//! is read through `golden_support`'s PPM reader — never rewritten here, since
//! only `render_goldens.rs`'s and `surface_goldens.rs`'s writers write a
//! golden, once the change that moves it is checked (ruling 24) — and laid out
//! in each of the eight pixel formats, and, where the format has an alpha,
//! with an alpha plane this file lays on, straight and premultiplied. Each
//! map, each reduction, the scale, the subsample and every conversion between
//! two formats run over every one of those, and every byte and every answer
//! is held to the closed form the design states, computed here from the
//! formula and the canvas's own colour relations (`tinker_pdf_raster::canvas`),
//! never from the toolbox.
//!
//! Gamma is taken at exponents of one half, one and two, whose powers this
//! file computes exactly in integers: `floor(255 * pow(v / 255, g) + 0.5)` is
//! `round(sqrt(255 v))`, `v` and `(v^2 + 127) / 255` there, and no value of
//! either lies within a rounding of `pow` of a tie. A scale's average is
//! computed from its definition with rationals in `u128`: each pixel's
//! rectangle of the source, measured in fractions of a sample, against each
//! sample's.
//!
//! At sixteen bits the bitmaps are those with low bytes that this file gives
//! them, and what comes out is held twice: its top bytes to what comes of the
//! 8-bit bitmap, and the whole of each sample to the same forms over
//! `0..=65 535`, worked out here at both depths beside each other
//! (`docs/design/sixteen-bit.md`).

mod golden_support;
mod written_support;

use std::collections::BTreeSet;
use std::path::Path;

use tinker_pdf::{Bitmap, Color, PixelFormat, RenderWarning};
use tinker_pdf_raster::canvas::{cmyk_to_rgb, lab_bytes, lab_to_rgb, rgb_to_cmyk};

const FORMATS: [PixelFormat; 8] = [
    PixelFormat::Gray8,
    PixelFormat::GrayA8,
    PixelFormat::Rgb8,
    PixelFormat::Rgba8,
    PixelFormat::CmykA8,
    PixelFormat::LabA8,
    PixelFormat::Bgr8,
    PixelFormat::Bgra8,
];

// ---- the inputs -------------------------------------------------------------------

/// Every reviewed raster golden, by its name, as the `Rgb8` picture it holds.
fn goldens() -> Vec<(String, Bitmap)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens");
    let mut paths = Vec::new();
    for dir in [root.clone(), root.join("surfaces")] {
        for entry in std::fs::read_dir(&dir).expect("the goldens are committed") {
            let path = entry.expect("a directory entry").path();
            if path.extension().is_some_and(|extension| extension == "ppm") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    assert!(
        paths.len() >= 9,
        "the nine operator families' goldens at least: {paths:?}"
    );
    paths
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).expect("a committed golden");
            let name = path.display().to_string();
            let bitmap = golden_support::ppm_bitmap(&bytes)
                .unwrap_or_else(|| panic!("{name} is a raster golden"));
            (name, bitmap)
        })
        .collect()
}

/// Rec.601 luma in thousandths, rounded: `Color::luma`'s closed form.
fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 + 500) / 1000) as u8
}

/// The alpha plane laid on a golden: every level, zero and opaque among
/// them, in a pattern no golden's content lines up with.
fn alpha(x: u32, y: u32) -> u8 {
    ((x * 37 + y * 101 + (x * y) % 7) % 256) as u8
}

/// How many of a format's bytes are colour.
fn colours(format: PixelFormat) -> usize {
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => 1,
        PixelFormat::Rgb8
        | PixelFormat::Rgba8
        | PixelFormat::Bgr8
        | PixelFormat::Bgra8
        | PixelFormat::LabA8 => 3,
        PixelFormat::CmykA8 => 4,
        PixelFormat::Plates { spots } => 4 + spots.count(),
        // A 16-bit format has the components of its 8-bit one.
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => colours(format.narrow()),
    }
}

/// `round(s * a / 255)`.
fn premultiply(s: u8, a: u8) -> u8 {
    ((u32::from(s) * u32::from(a) + 127) / 255) as u8
}

/// `round(c * 255 / a)`, clamped, 0 where `a` is.
fn straighten(c: u8, a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
}

/// A golden laid out in `format`: a grey of its luma, its RGB, red first or
/// blue first, an ink of its complement over a black ink that runs across it
/// so rich and plain inks both occur, its RGB bytes read as Lab bytes — any
/// bytes are a Lab bitmap — and the alpha plane where the format has one,
/// premultiplied when asked.
fn variant(golden: &Bitmap, format: PixelFormat, premultiplied: bool) -> Bitmap {
    let (width, height) = (golden.width, golden.height);
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let at = ((y * width + x) * 3) as usize;
            let (r, g, b) = (golden.data[at], golden.data[at + 1], golden.data[at + 2]);
            let a = alpha(x, y);
            let mut pixel = match format {
                PixelFormat::Gray8 => vec![luma(r, g, b)],
                PixelFormat::GrayA8 => vec![luma(r, g, b), a],
                PixelFormat::Rgb8 => vec![r, g, b],
                PixelFormat::Rgba8 | PixelFormat::LabA8 => vec![r, g, b, a],
                PixelFormat::Bgr8 => vec![b, g, r],
                PixelFormat::Bgra8 => vec![b, g, r, a],
                PixelFormat::CmykA8 => {
                    vec![255 - r, 255 - g, 255 - b, ((x + 3 * y) % 256) as u8, a]
                }
                // The ink layout, and no ink on any spot.
                PixelFormat::Plates { spots } => {
                    let mut pixel = vec![255 - r, 255 - g, 255 - b, ((x + 3 * y) % 256) as u8];
                    pixel.resize(4 + spots.count(), 0);
                    pixel.push(a);
                    pixel
                }
                PixelFormat::Gray16
                | PixelFormat::GrayA16
                | PixelFormat::Rgb16
                | PixelFormat::Rgba16
                | PixelFormat::CmykA16
                | PixelFormat::LabA16
                | PixelFormat::Bgr16
                | PixelFormat::Bgra16
                | PixelFormat::Plates16 { .. } => {
                    panic!("a closed form of bytes")
                }
            };
            if premultiplied && format.has_alpha() {
                let colours = colours(format);
                for c in pixel.iter_mut().take(colours) {
                    *c = premultiply(*c, a);
                }
            }
            data.extend_from_slice(&pixel);
        }
    }
    Bitmap {
        width,
        height,
        format,
        stride: width as usize * format.components(),
        data,
        warnings: Vec::new(),
        premultiplied: premultiplied && format.has_alpha(),
        stats: None,
        space: tinker_pdf::BitmapSpace::Srgb,
    }
}

/// Every variant of a golden: each format straight, and each format with
/// an alpha premultiplied too.
fn variants(golden: &Bitmap) -> Vec<Bitmap> {
    let mut out = Vec::new();
    for format in FORMATS {
        out.push(variant(golden, format, false));
        if format.has_alpha() {
            out.push(variant(golden, format, true));
        }
    }
    out
}

// ---- the closed forms, computed here ---------------------------------------------

/// A pixel's sRGB as the canvas reads its format.
fn srgb(format: PixelFormat, px: &[u8]) -> (u8, u8, u8) {
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => (px[0], px[0], px[0]),
        PixelFormat::Rgb8 | PixelFormat::Rgba8 => (px[0], px[1], px[2]),
        PixelFormat::Bgr8 | PixelFormat::Bgra8 => (px[2], px[1], px[0]),
        PixelFormat::CmykA8 | PixelFormat::Plates { .. } => cmyk_to_rgb(px[0], px[1], px[2], px[3]),
        PixelFormat::LabA8 => lab_to_rgb(px[0], px[1], px[2]),
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => panic!("a closed form of bytes"),
    }
}

/// A colour's components written over a pixel as the canvas encodes it.
fn write(format: PixelFormat, px: &mut [u8], (r, g, b): (u8, u8, u8)) {
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => px[0] = luma(r, g, b),
        PixelFormat::Rgb8 | PixelFormat::Rgba8 => px[..3].copy_from_slice(&[r, g, b]),
        PixelFormat::Bgr8 | PixelFormat::Bgra8 => px[..3].copy_from_slice(&[b, g, r]),
        PixelFormat::CmykA8 | PixelFormat::Plates { .. } => {
            let (c, m, y, k) = rgb_to_cmyk(r, g, b);
            px[..4].copy_from_slice(&[c, m, y, k]);
        }
        PixelFormat::LabA8 => {
            let (l, a, bb) = lab_bytes(Color::rgb(r, g, b));
            px[..3].copy_from_slice(&[l, a, bb]);
        }
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => panic!("a closed form of bytes"),
    }
}

/// What a map should make of `bitmap`: `map` over each pixel's straight
/// colour, a premultiplied pixel straightened first and premultiplied after,
/// the alpha kept.
fn expected(bitmap: &Bitmap, map: &dyn Fn(PixelFormat, &mut [u8])) -> Vec<u8> {
    let format = bitmap.format;
    let colours = colours(format);
    let premultiplied = bitmap.premultiplied && format.has_alpha();
    let mut data = bitmap.data.clone();
    for pixel in data.chunks_exact_mut(format.components()) {
        let a = if format.has_alpha() {
            pixel[colours]
        } else {
            255
        };
        if premultiplied {
            for c in &mut pixel[..colours] {
                *c = straighten(*c, a);
            }
        }
        map(format, pixel);
        if premultiplied {
            for c in &mut pixel[..colours] {
                *c = premultiply(*c, a);
            }
        }
        if format.has_alpha() {
            pixel[colours] = a;
        }
    }
    data
}

/// Gamma's table at an exponent this file computes exactly.
fn gamma_table(gamma: f64) -> [u8; 256] {
    let mut table = [0u8; 256];
    for (v, slot) in table.iter_mut().enumerate() {
        let v = v as u32;
        let level: u32 = if gamma == 1.0 {
            v
        } else if gamma == 2.0 {
            (v * v + 127) / 255
        } else {
            // One half: the integer nearest sqrt(255 v), which is never a tie
            // because (2t + 1)^2 is odd and 4 * 255 v even.
            let n = 255 * v;
            let mut t = 0u32;
            while (t + 1) * (t + 1) <= n {
                t += 1;
            }
            if 4 * n >= (2 * t + 1) * (2 * t + 1) {
                t + 1
            } else {
                t
            }
        };
        *slot = level as u8;
    }
    table
}

/// Gamma's closed form for one format's pixel.
fn gamma_pixel(table: &[u8; 256], format: PixelFormat, px: &mut [u8]) {
    let t = |v: u8| table[usize::from(v)];
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::LabA8 => px[0] = t(px[0]),
        PixelFormat::Rgb8 | PixelFormat::Rgba8 | PixelFormat::Bgr8 | PixelFormat::Bgra8 => {
            for v in &mut px[..3] {
                *v = t(*v);
            }
        }
        PixelFormat::CmykA8 => {
            for v in &mut px[..4] {
                *v = 255 - t(255 - *v);
            }
        }
        // Plates are not a picture, and no map changes them.
        PixelFormat::Plates { .. } => {}
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => panic!("a closed form of bytes"),
    }
}

/// Invert's closed form: every colour byte complemented.
fn invert_pixel(format: PixelFormat, px: &mut [u8]) {
    for v in &mut px[..colours(format)] {
        *v = 255 - *v;
    }
}

/// Invert by luminance's closed form.
fn invert_luminance_pixel(format: PixelFormat, px: &mut [u8]) {
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::LabA8 => px[0] = 255 - px[0],
        PixelFormat::Rgb8
        | PixelFormat::Rgba8
        | PixelFormat::Bgr8
        | PixelFormat::Bgra8
        | PixelFormat::CmykA8 => {
            let (r, g, b) = srgb(format, px);
            let y = i32::from(luma(r, g, b));
            let turn = |c: u8| (i32::from(c) + 255 - 2 * y).clamp(0, 255) as u8;
            write(format, px, (turn(r), turn(g), turn(b)));
        }
        // Plates are not a picture, and no map changes them.
        PixelFormat::Plates { .. } => {}
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => panic!("a closed form of bytes"),
    }
}

/// The two ends of the test's tint, neither grey.
const DARK: Color = Color::rgb(20, 40, 160);
const LIGHT: Color = Color::rgb(250, 230, 200);

/// Tint's closed form, from `DARK` to `LIGHT`.
fn tint_pixel(format: PixelFormat, px: &mut [u8]) {
    let (r, g, b) = srgb(format, px);
    let y = u32::from(luma(r, g, b));
    let ramp = |dark: u8, light: u8| {
        ((u32::from(dark) * (255 - y) + u32::from(light) * y + 127) / 255) as u8
    };
    write(
        format,
        px,
        (
            ramp(DARK.r, LIGHT.r),
            ramp(DARK.g, LIGHT.g),
            ramp(DARK.b, LIGHT.b),
        ),
    );
}

/// Grayscale's closed form.
fn grayscale_pixel(format: PixelFormat, px: &mut [u8]) {
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => {}
        PixelFormat::Rgb8
        | PixelFormat::Rgba8
        | PixelFormat::Bgr8
        | PixelFormat::Bgra8
        | PixelFormat::CmykA8 => {
            let (r, g, b) = srgb(format, px);
            let y = luma(r, g, b);
            write(format, px, (y, y, y));
        }
        PixelFormat::LabA8 => {
            px[1] = 128;
            px[2] = 128;
        }
        // Plates are not a picture, and no map changes them.
        PixelFormat::Plates { .. } => {}
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => panic!("a closed form of bytes"),
    }
}

/// Every map the toolbox has, by name: what it does to a bitmap through the
/// facade, and its closed form.
type Map = (
    &'static str,
    fn(&mut Bitmap),
    Box<dyn Fn(PixelFormat, &mut [u8])>,
);

fn maps() -> Vec<Map> {
    let mut maps: Vec<Map> = vec![
        ("invert", |b| b.invert(), Box::new(invert_pixel)),
        (
            "invert by luminance",
            |b| b.invert_luminance(),
            Box::new(invert_luminance_pixel),
        ),
        ("tint", |b| b.tint(DARK, LIGHT), Box::new(tint_pixel)),
        ("grayscale", |b| b.grayscale(), Box::new(grayscale_pixel)),
    ];
    // A gamma's name, what it does to a bitmap through the facade, and its
    // exponent.
    type Gamma = (&'static str, fn(&mut Bitmap), f64);
    let gammas: [Gamma; 3] = [
        ("gamma 1/2", |b| b.gamma(0.5), 0.5),
        ("gamma 1", |b| b.gamma(1.0), 1.0),
        ("gamma 2", |b| b.gamma(2.0), 2.0),
    ];
    for (name, apply, g) in gammas {
        let table = gamma_table(g);
        maps.push((
            name,
            apply,
            Box::new(move |format: PixelFormat, px: &mut [u8]| {
                gamma_pixel(&table, format, px);
            }),
        ));
    }
    maps
}

// ---- the tests ----------------------------------------------------------------------

/// **Each map is its closed form over a committed render**: every golden, in
/// every format, straight and premultiplied, every byte of every map the
/// design's formula — and the bitmap's other fields untouched.
#[test]
fn each_map_is_its_closed_form_over_a_committed_render() {
    let maps = maps();
    let mut held = 0usize;
    for (name, golden) in goldens() {
        for bitmap in variants(&golden) {
            for (map, apply, form) in &maps {
                let want = expected(&bitmap, form.as_ref());
                let mut got = bitmap.clone();
                apply(&mut got);
                let what = format!(
                    "{name}, {map}, {:?}{}",
                    bitmap.format,
                    if bitmap.premultiplied {
                        " premultiplied"
                    } else {
                        ""
                    }
                );
                assert_eq!(
                    (
                        got.width,
                        got.height,
                        got.format,
                        got.stride,
                        got.premultiplied
                    ),
                    (
                        bitmap.width,
                        bitmap.height,
                        bitmap.format,
                        bitmap.stride,
                        bitmap.premultiplied
                    ),
                    "{what}: a map changes the bytes alone"
                );
                if got.data != want {
                    let at = got
                        .data
                        .iter()
                        .zip(&want)
                        .position(|(a, b)| a != b)
                        .unwrap_or(0);
                    panic!(
                        "{what}: byte {at} is {} where the closed form is {}",
                        got.data[at], want[at]
                    );
                }
                held += 1;
            }
        }
    }
    println!("bitmap-toolbox maps: RAN, {held} bitmaps held to their closed forms");
}

/// A gamma that is no exponent changes nothing, and gamma 1 is the identity.
#[test]
fn a_gamma_that_is_no_exponent_changes_nothing() {
    let (_, golden) = goldens().remove(0);
    for bitmap in variants(&golden) {
        for g in [0.0, -2.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut got = bitmap.clone();
            got.gamma(g);
            assert_eq!(got.data, bitmap.data, "{g}, {:?}", bitmap.format);
        }
        if !bitmap.premultiplied {
            let mut identity = bitmap.clone();
            identity.gamma(1.0);
            assert_eq!(identity.data, bitmap.data, "{:?}", bitmap.format);
        }
    }
}

/// The distinct pixels of a bitmap, every byte compared.
fn distinct(bitmap: &Bitmap) -> BTreeSet<Vec<u8>> {
    let row = bitmap.width as usize * bitmap.components();
    (0..bitmap.height as usize)
        .flat_map(|y| {
            bitmap.data[y * bitmap.stride..y * bitmap.stride + row]
                .chunks_exact(bitmap.components())
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Whether every pixel is opaque black or opaque white by the canvas's
/// reading of its format.
fn monochrome(bitmap: &Bitmap) -> bool {
    let format = bitmap.format;
    let colours = colours(format);
    let row = bitmap.width as usize * bitmap.components();
    (0..bitmap.height as usize).all(|y| {
        bitmap.data[y * bitmap.stride..y * bitmap.stride + row]
            .chunks_exact(bitmap.components())
            .all(|px| {
                let opaque = !format.has_alpha() || px[colours] == 255;
                opaque && matches!(srgb(format, px), (0, 0, 0) | (255, 255, 255))
            })
    })
}

/// A golden turned to black and white by its luma, laid out in `format`
/// with every alpha opaque: the shapes on which the monochrome test answers
/// yes. Its ink is rich black where the luma is odd, black ink alone where it
/// is even, which are both black.
fn bilevel(golden: &Bitmap, format: PixelFormat) -> Bitmap {
    let mut out = variant(golden, format, false);
    let components = format.components();
    for (index, pixel) in out.data.chunks_exact_mut(components).enumerate() {
        let at = index * 3;
        let y = luma(golden.data[at], golden.data[at + 1], golden.data[at + 2]);
        let black = y < 128;
        let bytes: Vec<u8> = match (format, black) {
            (PixelFormat::Gray8, _) => vec![if black { 0 } else { 255 }],
            (PixelFormat::GrayA8, _) => vec![if black { 0 } else { 255 }, 255],
            (PixelFormat::Rgb8, true) => vec![0, 0, 0],
            (PixelFormat::Rgb8, false) => vec![255, 255, 255],
            (PixelFormat::Rgba8, true) => vec![0, 0, 0, 255],
            (PixelFormat::Rgba8, false) => vec![255, 255, 255, 255],
            (PixelFormat::Bgr8, true) => vec![0, 0, 0],
            (PixelFormat::Bgr8, false) => vec![255, 255, 255],
            (PixelFormat::Bgra8, true) => vec![0, 0, 0, 255],
            (PixelFormat::Bgra8, false) => vec![255, 255, 255, 255],
            (PixelFormat::CmykA8, true) if y % 2 == 1 => vec![255, 255, 255, 255, 255],
            (PixelFormat::CmykA8, true) => vec![0, 0, 0, 255, 255],
            (PixelFormat::CmykA8, false) => vec![0, 0, 0, 0, 255],
            (PixelFormat::LabA8, _) => {
                let (l, a, b) = lab_bytes(if black { Color::BLACK } else { Color::WHITE });
                vec![l, a, b, 255]
            }
            // Black ink or none, no spot, opaque: the shape a plates bitmap
            // would take, though it is no picture to test.
            (PixelFormat::Plates { spots }, _) => {
                let mut bytes = vec![0, 0, 0, if black { 255 } else { 0 }];
                bytes.resize(4 + spots.count(), 0);
                bytes.push(255);
                bytes
            }
            (
                PixelFormat::Gray16
                | PixelFormat::GrayA16
                | PixelFormat::Rgb16
                | PixelFormat::Rgba16
                | PixelFormat::CmykA16
                | PixelFormat::LabA16
                | PixelFormat::Bgr16
                | PixelFormat::Bgra16
                | PixelFormat::Plates16 { .. },
                _,
            ) => panic!("a closed form of bytes"),
        };
        pixel.copy_from_slice(&bytes);
    }
    out
}

/// **Each count and test is its closed form over a committed render**: the
/// colour count at several limits, the unicolour test and the monochrome
/// test, over every variant of every golden, over each golden made black and
/// white in every format — with and without one pixel spoiling it — and over
/// a flat bitmap of each.
#[test]
fn each_count_and_test_is_its_closed_form_over_a_committed_render() {
    let mut held = 0usize;
    for (name, golden) in goldens() {
        let mut bitmaps = variants(&golden);
        for format in FORMATS {
            let black_and_white = bilevel(&golden, format);
            // One pixel a little short of white, or of opaque: no longer
            // black and white.
            let mut spoiled = black_and_white.clone();
            let components = format.components();
            let last = spoiled.data.len() - components;
            if format.has_alpha() {
                spoiled.data[last + components - 1] = 254;
            } else {
                spoiled.data[last] = 128;
            }
            let mut flat = variant(&golden, format, false);
            let first: Vec<u8> = flat.data[..components].to_vec();
            for pixel in flat.data.chunks_exact_mut(components) {
                pixel.copy_from_slice(&first);
            }
            bitmaps.extend([black_and_white, spoiled, flat]);
        }
        for bitmap in &bitmaps {
            let what = format!(
                "{name}, {:?}{}",
                bitmap.format,
                if bitmap.premultiplied {
                    " premultiplied"
                } else {
                    ""
                }
            );
            let colours = distinct(bitmap);
            for limit in [0, 1, 2, 17, 1_000, usize::MAX] {
                assert_eq!(
                    bitmap.colour_count(limit),
                    Some(colours.len().min(limit)),
                    "{what}: the colour count to {limit}"
                );
            }
            assert_eq!(
                bitmap.is_unicolour(),
                Some(colours.len() <= 1),
                "{what}: unicolour"
            );
            assert_eq!(
                bitmap.is_monochrome(),
                Some(monochrome(bitmap)),
                "{what}: monochrome"
            );
            held += 1;
        }
    }
    println!("bitmap-toolbox reductions: RAN, {held} bitmaps held to their closed forms");
}

/// Every operation's answer on the bitmaps the counts and tests must say yes
/// to, so neither branch of either test goes unexercised. Lab's black and
/// white are held by the closed form above rather than here, since whether
/// its encoding of white reads back as exactly white is `tinker-pdf-color`'s
/// precision and not the toolbox's.
#[test]
fn the_tests_say_yes_where_they_should() {
    let (_, golden) = goldens().remove(0);
    for format in FORMATS {
        if format != PixelFormat::LabA8 {
            assert_eq!(
                bilevel(&golden, format).is_monochrome(),
                Some(true),
                "{format:?}"
            );
        }
        let mut flat = variant(&golden, format, false);
        let components = format.components();
        let first: Vec<u8> = flat.data[..components].to_vec();
        for pixel in flat.data.chunks_exact_mut(components) {
            pixel.copy_from_slice(&first);
        }
        assert_eq!(flat.is_unicolour(), Some(true), "{format:?}");
        assert_eq!(flat.colour_count(usize::MAX), Some(1), "{format:?}");
    }
}

/// `bitmap` with every row padded by `padding` bytes of a pattern no pixel
/// holds in that place.
fn padded(bitmap: &Bitmap, padding: usize) -> Bitmap {
    let row = bitmap.width as usize * bitmap.components();
    let mut data = Vec::new();
    for y in 0..bitmap.height as usize {
        data.extend_from_slice(&bitmap.data[y * bitmap.stride..y * bitmap.stride + row]);
        data.extend((0..padding).map(|k| (0xA5 ^ (y * 31 + k * 7)) as u8));
    }
    Bitmap {
        stride: row + padding,
        data,
        ..bitmap.clone()
    }
}

/// The pixels of a padded bitmap, its padding left out.
fn unpadded(bitmap: &Bitmap) -> Vec<u8> {
    let row = bitmap.width as usize * bitmap.components();
    (0..bitmap.height as usize)
        .flat_map(|y| bitmap.data[y * bitmap.stride..y * bitmap.stride + row].to_vec())
        .collect()
}

/// **A padded stride is neither read nor written**: every map over a bitmap
/// whose rows are padded writes the bytes it writes unpadded and leaves the
/// padding as it was, and every reduction answers what it answers unpadded,
/// though the padding holds values that would change each answer if read.
#[test]
fn a_padded_stride_is_neither_read_nor_written() {
    let maps = maps();
    let (_, golden) = goldens().remove(0);
    let mut cases = variants(&golden);
    for format in FORMATS {
        cases.push(bilevel(&golden, format));
    }
    for bitmap in cases {
        let wide = padded(&bitmap, 7);
        for (map, apply, _) in &maps {
            let mut plain = bitmap.clone();
            apply(&mut plain);
            let mut got = wide.clone();
            apply(&mut got);
            assert_eq!(unpadded(&got), plain.data, "{map}, {:?}", bitmap.format);
            let row = bitmap.width as usize * bitmap.components();
            for y in 0..bitmap.height as usize {
                let padding = y * wide.stride + row..(y + 1) * wide.stride;
                assert_eq!(
                    &got.data[padding.clone()],
                    &wide.data[padding],
                    "{map}, {:?}: row {y}'s padding was written",
                    bitmap.format
                );
            }
        }
        assert_eq!(
            wide.colour_count(usize::MAX),
            bitmap.colour_count(usize::MAX)
        );
        assert_eq!(wide.is_unicolour(), bitmap.is_unicolour());
        assert_eq!(wide.is_monochrome(), bitmap.is_monochrome());
    }
}

/// A bitmap that is not a picture — no width, no height, a stride narrower
/// than a row, a buffer short of its last row — is refused whole: no map
/// writes a byte of it and every reduction answers `None`.
#[test]
fn a_bitmap_that_is_not_a_picture_is_refused_whole() {
    let maps = maps();
    let (_, golden) = goldens().remove(0);
    let base = variant(&golden, PixelFormat::Rgba8, false);
    let mut short = base.clone();
    short.data.pop();
    let cases = [
        Bitmap {
            width: 0,
            ..base.clone()
        },
        Bitmap {
            height: 0,
            ..base.clone()
        },
        Bitmap {
            stride: base.stride - 1,
            ..base.clone()
        },
        short,
    ];
    for bitmap in cases {
        for (map, apply, _) in &maps {
            let mut got = bitmap.clone();
            apply(&mut got);
            assert_eq!(
                got.data, bitmap.data,
                "{map} wrote a bitmap that is no picture"
            );
        }
        assert_eq!(bitmap.colour_count(10), None);
        assert_eq!(bitmap.is_unicolour(), None);
        assert_eq!(bitmap.is_monochrome(), None);
    }
}

/// **A plates bitmap is not a picture, and is refused whole**: its spot
/// channels are tints of colorants whose colours the bitmap does not carry,
/// so no map writes a byte of one — with no spot, with some, at the cap,
/// straight and premultiplied — and every reduction, scale, subsample and
/// conversion answers `None`, its own size, a factor of one and its own format
/// among them, as `to_png` writes none; and no bitmap converts into plates.
#[test]
fn a_plates_bitmap_is_refused_whole() {
    let maps = maps();
    let (_, golden) = goldens().remove(0);
    for count in [0, 2, tinker_pdf::MAX_SPOT_PLATES] {
        let format = PixelFormat::Plates {
            spots: tinker_pdf::Spots::new(count).expect("under the cap"),
        };
        for premultiplied in [false, true] {
            let bitmap = variant(&golden, format, premultiplied);
            for (map, apply, _) in &maps {
                let mut got = bitmap.clone();
                apply(&mut got);
                assert_eq!(got.data, bitmap.data, "{map} wrote plates of {count} spots");
            }
            assert_eq!(bitmap.colour_count(10), None);
            assert_eq!(bitmap.is_unicolour(), None);
            assert_eq!(bitmap.is_monochrome(), None);
            assert!(bitmap.scaled(bitmap.width * 2, bitmap.height).is_none());
            assert!(bitmap.scaled(bitmap.width, bitmap.height).is_none());
            assert!(bitmap.subsampled(2, 2).is_none());
            assert!(bitmap.subsampled(1, 1).is_none());
            for format in FORMATS {
                assert!(bitmap.converted(format, false).is_none());
                assert!(bitmap.converted(format, true).is_none());
            }
            assert!(bitmap.converted(format, premultiplied).is_none());
            assert!(bitmap.to_png().is_none());
            // Nor are they at sixteen bits.
            let deep = deepened(&bitmap);
            for (map, apply, _) in &maps {
                let mut got = deep.clone();
                apply(&mut got);
                assert_eq!(got.data, deep.data, "{map} wrote plates of {count} spots");
            }
            assert_eq!((deep.colour_count(9), deep.is_monochrome()), (None, None));
            assert!(deep.scaled(1, 1).is_none() && deep.subsampled(2, 2).is_none());
            assert!(deep.converted(PixelFormat::Rgb16, false).is_none());
            assert!(deep.converted(PixelFormat::Rgb8, false).is_none());
        }
        // Nor is anything converted into plates.
        for bitmap in variants(&golden) {
            assert!(bitmap.converted(format, false).is_none(), "{count} spots");
            let (deep, plates) = (deepened(&bitmap), format.wide());
            assert!(bitmap.converted(plates, false).is_none(), "{count} spots");
            assert!(deep.converted(plates, false).is_none(), "{count} spots");
        }
    }
}

/// Black goes to the tint's dark end and white to its light end, in every
/// format that can say so exactly; and a premultiplied pixel of no alpha
/// stays nothing under every map.
#[test]
fn the_ends_of_every_map_are_where_the_design_puts_them() {
    let pixel = |format: PixelFormat, bytes: &[u8], premultiplied: bool| Bitmap {
        width: 1,
        height: 1,
        format,
        stride: bytes.len(),
        data: bytes.to_vec(),
        warnings: Vec::new(),
        premultiplied,
        stats: None,
        space: tinker_pdf::BitmapSpace::Srgb,
    };
    let mut black = pixel(PixelFormat::Rgb8, &[0, 0, 0], false);
    black.tint(DARK, LIGHT);
    assert_eq!(black.data, [DARK.r, DARK.g, DARK.b]);
    let mut white = pixel(PixelFormat::Rgb8, &[255, 255, 255], false);
    white.tint(DARK, LIGHT);
    assert_eq!(white.data, [LIGHT.r, LIGHT.g, LIGHT.b]);
    let mut white = pixel(PixelFormat::Rgb8, &[255, 255, 255], false);
    white.invert_luminance();
    assert_eq!(white.data, [0, 0, 0], "white turned over is black");
    let mut rich = pixel(PixelFormat::CmykA8, &[255, 255, 255, 255, 255], false);
    rich.grayscale();
    assert_eq!(
        rich.data,
        [0, 0, 0, 255, 255],
        "a rich black is black ink alone"
    );
    for format in [
        PixelFormat::GrayA8,
        PixelFormat::Rgba8,
        PixelFormat::CmykA8,
        PixelFormat::LabA8,
        PixelFormat::Bgra8,
    ] {
        let nothing = vec![0u8; format.components()];
        for (map, apply, _) in &maps() {
            let mut got = pixel(format, &nothing, true);
            apply(&mut got);
            assert_eq!(
                got.data, nothing,
                "{map}, {format:?}: a transparent pixel stays nothing"
            );
        }
    }
}

// ---- scale and subsample ----------------------------------------------------------

/// The overlaps of line `d` of `count` lines over an axis of `extent`
/// samples the lines cover exactly, in `1 / count` of a sample: the line
/// covers `[d * extent, (d + 1) * extent)` and sample `i` covers
/// `[i * count, (i + 1) * count)`. The definition, with nothing quantised.
fn overlaps(d: u32, count: u32, extent: u32) -> Vec<(usize, u128)> {
    let (lo, hi) = (
        u128::from(d) * u128::from(extent),
        u128::from(d + 1) * u128::from(extent),
    );
    (0..extent)
        .filter_map(|i| {
            let start = u128::from(i) * u128::from(count);
            let covered = hi
                .min(start + u128::from(count))
                .saturating_sub(lo.max(start));
            (covered > 0).then_some((i as usize, covered))
        })
        .collect()
}

/// What a scale should make of a packed `bitmap`: every byte the area average
/// of the rectangle each pixel covers, every sample under it weighted by the
/// product of its two overlaps and the sum rounded half up — the colour
/// premultiplied for the average where the bitmap is straight and
/// straightened after, the alpha averaged as a channel.
fn scaled_expected(bitmap: &Bitmap, width: u32, height: u32) -> Vec<u8> {
    let (sw, sh) = (bitmap.width, bitmap.height);
    let format = bitmap.format;
    let components = format.components();
    let colours = colours(format);
    let alpha = format.has_alpha();
    let straight = !bitmap.premultiplied;
    let columns: Vec<_> = (0..width).map(|x| overlaps(x, width, sw)).collect();
    let rows: Vec<_> = (0..height).map(|y| overlaps(y, height, sh)).collect();
    let mut out = Vec::with_capacity(width as usize * height as usize * components);
    for down in &rows {
        for across in &columns {
            let mut sums = [0u128; 5];
            let mut weight = 0u128;
            for &(ty, oy) in down {
                for &(tx, ox) in across {
                    let at = (ty * sw as usize + tx) * components;
                    let px = &bitmap.data[at..at + components];
                    let a = if alpha { px[colours] } else { 255 };
                    let w = ox * oy;
                    weight += w;
                    for c in 0..colours {
                        let v = if straight {
                            premultiply(px[c], a)
                        } else {
                            px[c]
                        };
                        sums[c] += w * u128::from(v);
                    }
                    if alpha {
                        sums[colours] += w * u128::from(a);
                    }
                }
            }
            let mut pixel = [0u8; 5];
            for (slot, sum) in pixel.iter_mut().zip(sums).take(components) {
                *slot = ((2 * sum + weight) / (2 * weight)) as u8;
            }
            if straight && alpha {
                let a = pixel[colours];
                for c in &mut pixel[..colours] {
                    *c = straighten(*c, a);
                }
            }
            out.extend_from_slice(&pixel[..components]);
        }
    }
    out
}

/// The sizes a golden is scaled to: whole and fractional ratios down and up,
/// the two axes going opposite ways, a hair either side of its own size, and
/// one pixel, which is the whole picture's average.
fn targets(width: u32, height: u32) -> Vec<(&'static str, u32, u32)> {
    vec![
        ("a half", width / 2, height / 2),
        ("a third", width / 3, height / 3),
        ("two thirds", width * 2 / 3, height * 2 / 3),
        ("five sevenths", width * 5 / 7, height * 5 / 7),
        ("double", width * 2, height * 2),
        ("one and a half", width * 3 / 2, height * 3 / 2),
        ("half across, double down", width / 2, height * 2),
        ("one less and one more", width - 1, height + 1),
        ("one pixel", 1, 1),
    ]
}

/// What a bitmap a toolbox operation made should carry besides its bytes:
/// its format, its size, a packed stride, the source's premultiplied flag
/// and warnings, and no stats.
fn assert_carried(got: &Bitmap, source: &Bitmap, width: u32, height: u32, what: &str) {
    assert_eq!(
        (
            got.width,
            got.height,
            got.format,
            got.stride,
            got.premultiplied
        ),
        (
            width,
            height,
            source.format,
            width as usize * source.components(),
            source.premultiplied
        ),
        "{what}: the result's fields"
    );
    assert_eq!(got.warnings, source.warnings, "{what}: the warnings travel");
    assert!(
        got.stats.is_none(),
        "{what}: a scaled bitmap counted nothing"
    );
}

/// The bitmap as its variants are, with a warning on it to see it carried.
fn warned(mut bitmap: Bitmap) -> Bitmap {
    bitmap.warnings = vec![RenderWarning::Cancelled];
    bitmap
}

/// **A scaled render is the area average the test computes**: every golden,
/// in every format, straight and premultiplied, at each of [`targets`] —
/// whole and fractional ratios, down and up, and the two axes apart — every
/// byte the average of the rectangle its pixel covers, computed here from the
/// definition.
#[test]
fn a_scaled_render_is_the_area_average_the_test_computes() {
    let mut held = 0usize;
    for (name, golden) in goldens() {
        for bitmap in variants(&golden).into_iter().map(warned) {
            for (ratio, width, height) in targets(bitmap.width, bitmap.height) {
                let what = format!(
                    "{name}, {:?}{}, {ratio} ({width}x{height})",
                    bitmap.format,
                    if bitmap.premultiplied {
                        " premultiplied"
                    } else {
                        ""
                    }
                );
                let got = bitmap
                    .scaled(width, height)
                    .unwrap_or_else(|| panic!("{what}: a picture scales"));
                assert_carried(&got, &bitmap, width, height, &what);
                let want = scaled_expected(&bitmap, width, height);
                if got.data != want {
                    let at = got
                        .data
                        .iter()
                        .zip(&want)
                        .position(|(a, b)| a != b)
                        .unwrap_or(0);
                    panic!(
                        "{what}: byte {at} is {} where the average is {}",
                        got.data[at], want[at]
                    );
                }
                held += 1;
            }
        }
    }
    println!("bitmap-toolbox scale: RAN, {held} scales held to the area average");
}

/// **A scale to the same size returns the same bytes**: every variant, and a
/// padded one, comes back as it went in, stride and padding included.
#[test]
fn a_scale_to_the_same_size_returns_the_same_bytes() {
    let (_, golden) = goldens().remove(0);
    for bitmap in variants(&golden) {
        for source in [bitmap.clone(), padded(&bitmap, 5)] {
            let same = source
                .scaled(source.width, source.height)
                .expect("a picture");
            assert_eq!(
                (same.width, same.height, same.stride, same.premultiplied),
                (
                    source.width,
                    source.height,
                    source.stride,
                    source.premultiplied
                ),
            );
            assert_eq!(same.data, source.data, "{:?}", source.format);
        }
    }
}

/// The samples a subsample should keep: the first of each `x` by `y` block.
fn subsampled_expected(bitmap: &Bitmap, x: u32, y: u32) -> Vec<u8> {
    let components = bitmap.components();
    let mut out = Vec::new();
    for row in (0..bitmap.height).step_by(y as usize) {
        for column in (0..bitmap.width).step_by(x as usize) {
            let at = row as usize * bitmap.stride + column as usize * components;
            out.extend_from_slice(&bitmap.data[at..at + components]);
        }
    }
    out
}

/// **A subsampled render is the samples the test takes**: every golden, in
/// every format, straight and premultiplied, by whole factors that divide it
/// and that do not, unequal on the two axes and past its extent, every byte
/// the first sample of its block as stored; a factor of one on both axes is
/// the bitmap.
#[test]
fn a_subsampled_render_is_the_samples_the_test_takes() {
    let mut held = 0usize;
    for (name, golden) in goldens() {
        for bitmap in variants(&golden).into_iter().map(warned) {
            let factors = [
                (2, 2),
                (3, 2),
                (2, 5),
                (7, 3),
                (bitmap.width, bitmap.height),
                (bitmap.width + 3, 1),
                (1, bitmap.height + 1),
            ];
            for (x, y) in factors {
                let what = format!("{name}, {:?}, by {x}x{y}", bitmap.format);
                let got = bitmap
                    .subsampled(x, y)
                    .unwrap_or_else(|| panic!("{what}: a picture subsamples"));
                let (width, height) = (bitmap.width.div_ceil(x), bitmap.height.div_ceil(y));
                assert_carried(&got, &bitmap, width, height, &what);
                assert_eq!(got.data, subsampled_expected(&bitmap, x, y), "{what}");
                held += 1;
            }
            let same = bitmap.subsampled(1, 1).expect("a picture");
            assert_eq!(same.data, bitmap.data, "{name}: by one is the bitmap");
            assert_eq!(same.stride, bitmap.stride);
        }
    }
    println!("bitmap-toolbox subsample: RAN, {held} subsamples held to their samples");
}

/// A padded stride is not read: a padded bitmap scales and subsamples to the
/// bytes its packed twin does.
#[test]
fn a_padded_stride_scales_and_subsamples_as_its_packed_twin() {
    let (_, golden) = goldens().remove(0);
    for bitmap in variants(&golden) {
        let wide = padded(&bitmap, 7);
        for (_, width, height) in targets(bitmap.width, bitmap.height) {
            assert_eq!(
                wide.scaled(width, height).map(|b| b.data),
                bitmap.scaled(width, height).map(|b| b.data),
                "{:?} to {width}x{height}",
                bitmap.format
            );
        }
        for (x, y) in [(2, 2), (3, 5)] {
            assert_eq!(
                wide.subsampled(x, y).map(|b| b.data),
                bitmap.subsampled(x, y).map(|b| b.data),
                "{:?} by {x}x{y}",
                bitmap.format
            );
        }
    }
}

/// Scale, subsample and conversion refuse a bitmap that is not a picture,
/// scale and subsample a size or a factor of zero, and scale a result too
/// large to hold, rather than handing back part of one.
#[test]
fn scale_and_subsample_refuse_what_is_no_picture() {
    let (_, golden) = goldens().remove(0);
    let base = variant(&golden, PixelFormat::Rgba8, false);
    let mut short = base.clone();
    short.data.pop();
    for bitmap in [
        Bitmap {
            width: 0,
            ..base.clone()
        },
        Bitmap {
            height: 0,
            ..base.clone()
        },
        Bitmap {
            stride: base.stride - 1,
            ..base.clone()
        },
        short,
    ] {
        assert!(bitmap.scaled(10, 10).is_none());
        assert!(bitmap.subsampled(2, 2).is_none());
        for format in FORMATS {
            assert!(bitmap.converted(format, false).is_none(), "{format:?}");
        }
        assert!(bitmap.converted(PixelFormat::Rgba8, true).is_none());
    }
    assert!(base.scaled(0, 10).is_none());
    assert!(base.scaled(10, 0).is_none());
    assert!(base.subsampled(0, 1).is_none());
    assert!(base.subsampled(1, 0).is_none());
    // More bytes than an address space holds: refused, not attempted.
    assert!(base.scaled(u32::MAX, u32::MAX).is_none());
}

// ---- conversion -----------------------------------------------------------------

/// What a conversion should make of a packed `bitmap`, from the relation the
/// design names: each pixel straightened where the bitmap is premultiplied;
/// then, into the bitmap's own format, those bytes as they are, and into any
/// other, its sRGB as the canvas reads its format written as the canvas
/// encodes a fill of `format`, the alpha carried, 255 where the bitmap has
/// none and dropped where `format` has none; premultiplied after where asked
/// and `format` has an alpha.
fn converted_expected(bitmap: &Bitmap, format: PixelFormat, premultiplied: bool) -> Vec<u8> {
    let source = bitmap.format;
    let colours_in = colours(source);
    let colours_out = colours(format);
    let mut out = Vec::new();
    for px in bitmap.data.chunks_exact(source.components()) {
        let a = if source.has_alpha() {
            px[colours_in]
        } else {
            255
        };
        let mut straight = px.to_vec();
        if bitmap.premultiplied {
            for c in &mut straight[..colours_in] {
                *c = straighten(*c, a);
            }
        }
        let mut pixel = if format == source {
            straight
        } else {
            let mut pixel = vec![0u8; format.components()];
            write(format, &mut pixel, srgb(source, &straight));
            if format.has_alpha() {
                pixel[colours_out] = a;
            }
            pixel
        };
        if premultiplied && format.has_alpha() {
            for c in &mut pixel[..colours_out] {
                *c = premultiply(*c, a);
            }
        }
        out.extend_from_slice(&pixel);
    }
    out
}

/// **Every conversion is the relation the test computes**: every golden, in
/// every format, straight and premultiplied, converted to each of the eight
/// formats straight and premultiplied — all 56 ordered pairs of formats and
/// each format to itself — every byte computed here from the canvas's
/// relations; the result packed, in the format and premultiplied state asked
/// for, carrying the source's warnings and no stats; and a format converted
/// to itself, premultiplied as it already is, the same bytes.
#[test]
fn every_conversion_is_the_relation_the_test_computes() {
    let mut held = 0usize;
    let mut pairs = BTreeSet::new();
    for (name, golden) in goldens() {
        for bitmap in variants(&golden).into_iter().map(warned) {
            for format in FORMATS {
                for premultiplied in [false, true] {
                    let what = format!(
                        "{name}, {:?}{} to {format:?}{}",
                        bitmap.format,
                        if bitmap.premultiplied {
                            " premultiplied"
                        } else {
                            ""
                        },
                        if premultiplied { " premultiplied" } else { "" }
                    );
                    let got = bitmap
                        .converted(format, premultiplied)
                        .unwrap_or_else(|| panic!("{what}: a picture converts"));
                    let to = premultiplied && format.has_alpha();
                    let itself = format == bitmap.format && to == bitmap.premultiplied;
                    assert_eq!(
                        (
                            got.width,
                            got.height,
                            got.format,
                            got.stride,
                            got.premultiplied
                        ),
                        (
                            bitmap.width,
                            bitmap.height,
                            format,
                            bitmap.width as usize * format.components(),
                            to
                        ),
                        "{what}: the result's fields"
                    );
                    assert_eq!(got.warnings, bitmap.warnings, "{what}: the warnings travel");
                    assert!(got.stats.is_none(), "{what}: a conversion counted nothing");
                    let want = if itself {
                        bitmap.data.clone()
                    } else {
                        converted_expected(&bitmap, format, premultiplied)
                    };
                    if got.data != want {
                        let at = got
                            .data
                            .iter()
                            .zip(&want)
                            .position(|(a, b)| a != b)
                            .unwrap_or(0);
                        panic!(
                            "{what}: byte {at} is {} where the relation gives {}",
                            got.data[at], want[at]
                        );
                    }
                    if format != bitmap.format {
                        pairs.insert((format!("{:?}", bitmap.format), format!("{format:?}")));
                    }
                    held += 1;
                }
            }
        }
    }
    assert_eq!(pairs.len(), 56, "every ordered pair of the eight formats");
    println!("bitmap-toolbox conversion: RAN, {held} conversions held to the relation");
}

/// **A format converted to itself is the same bytes**: every variant, packed
/// and padded, converted to its own format premultiplied as it already is
/// comes back as it went in, stride and padding included — and an ink bitmap
/// converted to itself premultiplied, or straight again, keeps every ink it
/// has, its rich blacks among them, which a trip through light would turn to
/// black ink alone.
#[test]
fn a_format_converted_to_itself_is_the_same_bytes() {
    let (_, golden) = goldens().remove(0);
    for bitmap in variants(&golden) {
        for source in [bitmap.clone(), padded(&bitmap, 5)] {
            let same = source
                .converted(source.format, source.premultiplied)
                .expect("a picture");
            assert_eq!(
                (same.stride, same.premultiplied, same.format),
                (source.stride, source.premultiplied, source.format),
                "{:?}",
                source.format
            );
            assert_eq!(same.data, source.data, "{:?}", source.format);
        }
    }
    let ink = variant(&golden, PixelFormat::CmykA8, false);
    assert!(
        ink.data
            .chunks_exact(5)
            .any(|px| px[3] > 0 && px[..3].iter().any(|&v| v > 0)),
        "the ink variant holds inks beside black"
    );
    let multiplied = ink.converted(PixelFormat::CmykA8, true).expect("a picture");
    for (got, px) in multiplied
        .data
        .chunks_exact(5)
        .zip(ink.data.chunks_exact(5))
    {
        let want: Vec<u8> = px[..4]
            .iter()
            .map(|&c| premultiply(c, px[4]))
            .chain([px[4]])
            .collect();
        assert_eq!(got, &want[..], "each ink premultiplied in place");
    }
    let back = multiplied
        .converted(PixelFormat::CmykA8, false)
        .expect("a picture");
    for (got, px) in back
        .data
        .chunks_exact(5)
        .zip(multiplied.data.chunks_exact(5))
    {
        let want: Vec<u8> = px[..4]
            .iter()
            .map(|&c| straighten(c, px[4]))
            .chain([px[4]])
            .collect();
        assert_eq!(got, &want[..], "each ink straightened in place");
    }
}

/// Light through ink and back is exact: 8.6.4.4's relation inverted with
/// maximum undercolour removal returns every colour it was given, so each
/// golden's light converted to ink and back is the light it was, alpha and
/// all.
#[test]
fn light_through_ink_and_back_is_exact() {
    for (name, golden) in goldens() {
        for format in [PixelFormat::Rgb8, PixelFormat::Rgba8] {
            let light = variant(&golden, format, false);
            let back = light
                .converted(PixelFormat::CmykA8, false)
                .and_then(|ink| ink.converted(format, false))
                .expect("a picture");
            assert_eq!(back.data, light.data, "{name}, {format:?}");
        }
    }
}

/// **`to_png` writes what conversion gives**: the PNG of every variant of a
/// golden is the PNG of the variant converted, straight, to the layout PNG
/// stores it in — itself for the four PNG has, red first for the blue-first
/// two, RGBA for ink and Lab — because the writer's conversions are the
/// toolbox's.
#[test]
fn to_png_writes_what_conversion_gives() {
    let (_, golden) = goldens().remove(0);
    for bitmap in variants(&golden) {
        let layout = match bitmap.format {
            PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::Rgb8 | PixelFormat::Rgba8 => {
                bitmap.format
            }
            PixelFormat::Bgr8 => PixelFormat::Rgb8,
            _ => PixelFormat::Rgba8,
        };
        let converted = bitmap.converted(layout, false).expect("a picture");
        assert_eq!(
            bitmap.to_png(),
            converted.to_png(),
            "{:?}{}",
            bitmap.format,
            if bitmap.premultiplied {
                " premultiplied"
            } else {
                ""
            }
        );
    }
}

// ---- at sixteen bits ----------------------------------------------------------------

/// The 16-bit formats, each in the place that its 8-bit one has in [`FORMATS`].
const WIDE: [PixelFormat; 8] = [
    PixelFormat::Gray16,
    PixelFormat::GrayA16,
    PixelFormat::Rgb16,
    PixelFormat::Rgba16,
    PixelFormat::CmykA16,
    PixelFormat::LabA16,
    PixelFormat::Bgr16,
    PixelFormat::Bgra16,
];

/// A 16-bit bitmap whose top bytes are `bitmap`, and whose low bytes run
/// through every value in an order that nothing in a picture follows.
fn deepened(bitmap: &Bitmap) -> Bitmap {
    let low = |at: usize| ((at * 151 + at / 256 * 7 + 90) % 256) as u8;
    let samples = bitmap.data.iter().enumerate();
    Bitmap {
        format: bitmap.format.wide(),
        stride: bitmap.stride * 2,
        data: samples.flat_map(|(at, byte)| [*byte, low(at)]).collect(),
        ..bitmap.clone()
    }
}

/// The 8-bit bitmap that a 16-bit one's top bytes are.
fn topped(bitmap: &Bitmap) -> Bitmap {
    Bitmap {
        format: bitmap.format.narrow(),
        stride: bitmap.stride / 2,
        data: bitmap.data.iter().step_by(2).copied().collect(),
        ..bitmap.clone()
    }
}

/// `value` held into the interval of `byte` (`docs/design/sixteen-bit.md`).
fn held(value: u64, byte: u8) -> u16 {
    let low = 256 * u64::from(byte);
    value.clamp(low, low + 255) as u16
}

/// `a / b` to the nearest whole number, a half up.
fn nearest(a: u64, b: u64) -> u64 {
    (2 * a + b) / (2 * b)
}

/// A pixel at both depths: its samples, and the 8-bit pixel that they refine.
#[derive(Clone, Copy, Debug, Default)]
struct Deep {
    samples: [u16; 5],
    bytes: [u8; 5],
}

impl Deep {
    fn of(pixel: &[u8]) -> Deep {
        let mut deep = Deep::default();
        for (at, sample) in pixel.chunks_exact(2).enumerate() {
            deep.samples[at] = u16::from_be_bytes([sample[0], sample[1]]);
            deep.bytes[at] = sample[0];
        }
        deep
    }

    fn at(&self, at: usize) -> (u64, u8) {
        (u64::from(self.samples[at]), self.bytes[at])
    }

    /// Component `at` made `byte` at eight bits, and at sixteen `value` held to it.
    fn set(&mut self, at: usize, value: u64, byte: u8) {
        self.samples[at] = held(value, byte);
        self.bytes[at] = byte;
    }

    fn straighten(&mut self, colours: usize) {
        let (a, alpha) = self.at(colours);
        for at in 0..colours {
            let (value, byte) = self.at(at);
            let value = match a {
                0 => 0,
                a => nearest(value * 65_535, a).min(65_535),
            };
            self.set(at, value, straighten(byte, alpha));
        }
    }

    fn premultiply(&mut self, colours: usize) {
        let (a, alpha) = self.at(colours);
        for at in 0..colours {
            let (value, byte) = self.at(at);
            self.set(at, nearest(value * a, 65_535), premultiply(byte, alpha));
        }
    }

    fn put(&self, count: usize, out: &mut Vec<u8>) {
        let samples = self.samples.iter().take(count);
        out.extend(samples.flat_map(|sample| sample.to_be_bytes()));
    }
}

/// A pixel's light at both depths, as the canvas reads `format`, an 8-bit
/// one: 8.6.4.4's relation of ink over the whole of each sample, and Lab's
/// through the colour crate.
fn deep_light(format: PixelFormat, pixel: &Deep) -> Deep {
    let (r, g, b) = srgb(format, &pixel.bytes);
    let s = pixel.samples.map(u64::from);
    let light = match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => [s[0]; 3],
        PixelFormat::Rgb8 | PixelFormat::Rgba8 => [s[0], s[1], s[2]],
        PixelFormat::Bgr8 | PixelFormat::Bgra8 => [s[2], s[1], s[0]],
        PixelFormat::CmykA8 => {
            [0, 1, 2].map(|at| nearest((65_535 - s[at]) * (65_535 - s[3]), 65_535))
        }
        _ => {
            let unit = |at: usize| s[at] as f64 / 65_535.0;
            let (l, a, b) = (unit(0) * 100.0, unit(1) * 255.0, unit(2) * 255.0);
            tinker_pdf_color::lab_to_srgb16(l, a - 128.0, b - 128.0).map(u64::from)
        }
    };
    let mut deep = Deep::default();
    for (at, (value, byte)) in light.into_iter().zip([r, g, b]).enumerate() {
        deep.set(at, value, byte);
    }
    deep
}

/// A light's lightness at both depths.
fn deep_luma(light: &Deep) -> (u64, u8) {
    let byte = luma(light.bytes[0], light.bytes[1], light.bytes[2]);
    let [r, g, b, ..] = light.samples.map(u64::from);
    let value = (299 * r + 587 * g + 114 * b + 500) / 1000;
    (u64::from(held(value, byte)), byte)
}

/// `light` written over a pixel's colour as the canvas encodes `format`, an
/// 8-bit one, at both depths.
fn deep_write(format: PixelFormat, pixel: &mut Deep, light: &Deep) {
    let mut bytes = [0u8; 5];
    let (r, g, b) = (light.bytes[0], light.bytes[1], light.bytes[2]);
    write(format, &mut bytes, (r, g, b));
    let [r, g, b, ..] = light.samples.map(u64::from);
    let samples = match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => vec![deep_luma(light).0],
        PixelFormat::Rgb8 | PixelFormat::Rgba8 => vec![r, g, b],
        PixelFormat::Bgr8 | PixelFormat::Bgra8 => vec![b, g, r],
        PixelFormat::CmykA8 => {
            let white = r.max(g).max(b);
            let ink = |v: u64| match white {
                0 => 0,
                white => 65_535 - nearest(v * 65_535, white),
            };
            vec![ink(r), ink(g), ink(b), 65_535 - white]
        }
        _ => {
            let [r, g, b, ..] = light.samples;
            let (l, a, b) = tinker_pdf_color::srgb_to_lab16(r, g, b);
            let parts = [l / 100.0, (a + 128.0) / 255.0, (b + 128.0) / 255.0];
            let sample = |v: f64| (v.clamp(0.0, 1.0) * 65_535.0).round() as u64;
            parts.map(sample).to_vec()
        }
    };
    for (at, value) in samples.into_iter().enumerate() {
        pixel.set(at, value, bytes[at]);
    }
}

/// A map at sixteen bits: its name, what it does to a bitmap through the
/// facade, and its closed form on a pixel of an 8-bit format at both depths.
type DeepMap = (
    &'static str,
    fn(&mut Bitmap),
    Box<dyn Fn(PixelFormat, &mut Deep)>,
);

/// `floor(65 535 * pow(S / 65 535, gamma) + 0.5)` at an exponent this file
/// computes exactly: no value of any lies within a rounding of `pow` of a tie.
fn deep_tone(gamma: f64, s: u64) -> u64 {
    if gamma == 1.0 {
        s
    } else if gamma == 2.0 {
        nearest(s * s, 65_535)
    } else {
        // One half, as [`gamma_table`] has it.
        let n = 65_535 * s;
        let t = n.isqrt();
        t + u64::from(4 * n >= (2 * t + 1) * (2 * t + 1))
    }
}

fn deep_maps() -> Vec<DeepMap> {
    let is_one_tone = |format: PixelFormat| {
        matches!(
            format,
            PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::LabA8
        )
    };
    let turned_over = |pixel: &mut Deep, count: usize| {
        for at in 0..count {
            let (value, byte) = pixel.at(at);
            pixel.set(at, 65_535 - value, 255 - byte);
        }
    };
    let mut maps: Vec<DeepMap> = vec![
        (
            "invert",
            |b| b.invert(),
            Box::new(move |format, pixel| turned_over(pixel, colours(format))),
        ),
        (
            "invert by luminance",
            |b| b.invert_luminance(),
            Box::new(move |format, pixel| {
                if is_one_tone(format) {
                    return turned_over(pixel, 1);
                }
                let mut light = deep_light(format, pixel);
                let (y, luma) = deep_luma(&light);
                for at in 0..3 {
                    let (value, byte) = light.at(at);
                    let value = (value as i64 + 65_535 - 2 * y as i64).clamp(0, 65_535);
                    let byte = (i32::from(byte) + 255 - 2 * i32::from(luma)).clamp(0, 255);
                    light.set(at, value as u64, byte as u8);
                }
                deep_write(format, pixel, &light);
            }),
        ),
        (
            "tint",
            |b| b.tint(DARK, LIGHT),
            Box::new(|format, pixel| {
                let (y, luma) = deep_luma(&deep_light(format, pixel));
                let ends = [(DARK.r, LIGHT.r), (DARK.g, LIGHT.g), (DARK.b, LIGHT.b)];
                let mut light = Deep::default();
                for (at, (dark, bright)) in ends.into_iter().enumerate() {
                    let (dark, bright) = (u64::from(dark), u64::from(bright));
                    let value = 257 * dark * (65_535 - y) + 257 * bright * y;
                    let luma = u64::from(luma);
                    let byte = nearest(dark * (255 - luma) + bright * luma, 255);
                    light.set(at, nearest(value, 65_535), byte as u8);
                }
                deep_write(format, pixel, &light);
            }),
        ),
        (
            "grayscale",
            |b| b.grayscale(),
            Box::new(|format, pixel| match format {
                PixelFormat::Gray8 | PixelFormat::GrayA8 => {}
                PixelFormat::LabA8 => {
                    // Neither one way nor the other: 128 of 255.
                    pixel.set(1, 32_896, 128);
                    pixel.set(2, 32_896, 128);
                }
                _ => {
                    let (y, luma) = deep_luma(&deep_light(format, pixel));
                    let mut light = Deep::default();
                    for at in 0..3 {
                        light.set(at, y, luma);
                    }
                    deep_write(format, pixel, &light);
                }
            }),
        ),
    ];
    type Gamma = (&'static str, fn(&mut Bitmap), f64);
    let gammas: [Gamma; 3] = [
        ("gamma 1/2", |b| b.gamma(0.5), 0.5),
        ("gamma 1", |b| b.gamma(1.0), 1.0),
        ("gamma 2", |b| b.gamma(2.0), 2.0),
    ];
    for (name, apply, gamma) in gammas {
        let table = gamma_table(gamma);
        let form = move |format: PixelFormat, pixel: &mut Deep| {
            let tone = |s: u64, v: u8| {
                let byte = table[usize::from(v)];
                (u64::from(held(deep_tone(gamma, s), byte)), byte)
            };
            let count = if is_one_tone(format) {
                1
            } else {
                colours(format)
            };
            for at in 0..count {
                let (value, byte) = pixel.at(at);
                // An ink is the light it takes away.
                let (value, byte) = match format {
                    PixelFormat::CmykA8 => {
                        let (value, byte) = tone(65_535 - value, 255 - byte);
                        (65_535 - value, 255 - byte)
                    }
                    _ => tone(value, byte),
                };
                pixel.set(at, value, byte);
            }
        };
        maps.push((name, apply, Box::new(form)));
    }
    maps
}

/// What a map should make of a packed 16-bit bitmap: [`expected`] at both
/// depths.
fn deep_expected(bitmap: &Bitmap, map: &dyn Fn(PixelFormat, &mut Deep)) -> Vec<u8> {
    let format = bitmap.format.narrow();
    let (count, colours) = (format.components(), colours(format));
    let mut out = Vec::with_capacity(bitmap.data.len());
    for pixel in bitmap.data.chunks_exact(2 * count) {
        let own = Deep::of(pixel);
        let mut deep = own;
        if bitmap.premultiplied {
            deep.straighten(colours);
        }
        map(format, &mut deep);
        if format.has_alpha() {
            (deep.samples[colours], deep.bytes[colours]) =
                (own.samples[colours], own.bytes[colours]);
        }
        if bitmap.premultiplied {
            deep.premultiply(colours);
        }
        deep.put(count, &mut out);
    }
    out
}

/// Holds the samples of `got` to `want`, by the first that differs.
#[track_caller]
fn same_samples(got: &[u8], want: &[u8], what: &str) {
    if got == want {
        return;
    }
    assert_eq!(got.len(), want.len(), "{what}: another size");
    let at = got.iter().zip(want).position(|(a, b)| a != b);
    let at = at.unwrap_or(0) / 2 * 2;
    panic!(
        "{what}: the sample at {at} is {:?} where the closed form is {:?}",
        &got[at..at + 2],
        &want[at..at + 2]
    );
}

/// **Each map works at sixteen bits as it does at eight**: in every 16-bit
/// format, straight and premultiplied, the top byte of every sample is what
/// the 8-bit map makes of the top bytes, and the sample is the same closed form
/// over the whole of each, held to that byte (`docs/design/sixteen-bit.md`). A
/// row's padding is neither read nor written.
#[test]
fn each_map_at_sixteen_bits_refines_its_eight_bit_twin() {
    let eight = maps();
    let mut checked = 0usize;
    for golden in [fingerprinted_golden(), goldens().remove(0).1] {
        for narrow in variants(&golden) {
            let bitmap = deepened(&narrow);
            for ((map, apply, form), (name, _, narrow_form)) in deep_maps().iter().zip(&eight) {
                assert_eq!(map, name, "the two lists are of the same maps");
                let what = format!("{map}, {:?}, {}", bitmap.format, bitmap.premultiplied);
                let mut got = bitmap.clone();
                apply(&mut got);
                let twin = expected(&narrow, narrow_form.as_ref());
                assert!(topped(&got).data == twin, "{what}: the top bytes");
                same_samples(&got.data, &deep_expected(&bitmap, form.as_ref()), &what);
                let mut wide = padded(&bitmap, 7);
                apply(&mut wide);
                assert_eq!(unpadded(&wide), got.data, "{what}: a padded one");
                checked += 1;
            }
        }
    }
    println!("bitmap-toolbox maps at sixteen bits: RAN, {checked} bitmaps held to their forms");
}

/// Two pixels that differ in a low byte alone are two colours, and one whose
/// last bit is not white is not: the counts and the tests read the whole of
/// each sample, as they are stored.
#[test]
fn each_count_and_test_at_sixteen_bits_reads_every_bit() {
    let white = |format: PixelFormat| -> Vec<u8> {
        let mut pixel = match format.narrow() {
            PixelFormat::CmykA8 => vec![0; 10],
            PixelFormat::LabA8 => vec![255, 255, 128, 128, 128, 128, 255, 255],
            _ => vec![255; format.pixel_bytes()],
        };
        if format.has_alpha() {
            let at = pixel.len() - 2;
            pixel[at..].copy_from_slice(&[255, 255]);
        }
        pixel
    };
    for format in WIDE {
        let count = format.pixel_bytes();
        let one = white(format);
        let row = |last: &[u8]| Bitmap {
            width: 3,
            height: 1,
            format,
            stride: 3 * count,
            data: [&one, &one, last].concat(),
            warnings: Vec::new(),
            premultiplied: false,
            stats: None,
            space: tinker_pdf::BitmapSpace::Srgb,
        };
        let plain = row(&one);
        let counted = |bitmap: &Bitmap| (bitmap.colour_count(9), bitmap.is_unicolour());
        assert_eq!(counted(&plain), (Some(1), Some(true)), "{format:?}");
        assert_eq!(plain.is_monochrome(), Some(true), "{format:?}");
        // The last bit of its first component is turned over.
        let mut other = one.clone();
        other[1] ^= 1;
        let mixed = row(&other);
        assert_eq!(counted(&mixed), (Some(2), Some(false)), "{format:?}");
        assert_eq!(mixed.colour_count(1), Some(1), "{format:?}: to a limit");
        assert_eq!(mixed.is_monochrome(), Some(false), "{format:?}");
    }
    let (_, golden) = goldens().remove(0);
    for bitmap in variants(&golden) {
        let deep = deepened(&bitmap);
        let pixels: BTreeSet<&[u8]> = deep.data.chunks_exact(deep.components()).collect();
        assert_eq!(deep.colour_count(usize::MAX), Some(pixels.len()));
    }
}

/// What a scale should make of a packed 16-bit `bitmap`: [`scaled_expected`]
/// over the whole of each sample, held to what it makes of the top bytes.
fn deep_scaled(bitmap: &Bitmap, width: u32, height: u32) -> Vec<u8> {
    let format = bitmap.format.narrow();
    let (count, colours) = (format.components(), colours(format));
    let is_straight = format.has_alpha() && !bitmap.premultiplied;
    let (sw, sh) = (bitmap.width, bitmap.height);
    let columns: Vec<_> = (0..width).map(|x| overlaps(x, width, sw)).collect();
    let rows: Vec<_> = (0..height).map(|y| overlaps(y, height, sh)).collect();
    let sources = bitmap.data.chunks_exact(2 * count).map(|pixel| {
        let mut deep = Deep::of(pixel);
        if is_straight {
            deep.premultiply(colours);
        }
        deep
    });
    let sources: Vec<Deep> = sources.collect();
    let mut out = Vec::new();
    for down in &rows {
        for across in &columns {
            let (mut samples, mut bytes, mut weight) = ([0u128; 5], [0u128; 5], 0u128);
            for &(ty, oy) in down {
                for &(tx, ox) in across {
                    let source = &sources[ty * sw as usize + tx];
                    let w = ox * oy;
                    weight += w;
                    for at in 0..count {
                        samples[at] += w * u128::from(source.samples[at]);
                        bytes[at] += w * u128::from(source.bytes[at]);
                    }
                }
            }
            let mean = |sum: u128| (2 * sum + weight) / (2 * weight);
            let mut pixel = Deep::default();
            for at in 0..count {
                pixel.set(at, mean(samples[at]) as u64, mean(bytes[at]) as u8);
            }
            if is_straight {
                pixel.straighten(colours);
            }
            pixel.put(count, &mut out);
        }
    }
    out
}

/// **A 16-bit bitmap is scaled and subsampled as its 8-bit twin is**: the top
/// bytes of what comes out are what the top bytes come to, the average is
/// taken over the whole of each sample, and a subsample keeps every byte.
#[test]
fn a_scale_and_a_subsample_at_sixteen_bits_refine_their_eight_bit_twins() {
    let golden = fingerprinted_golden();
    for narrow in variants(&golden).into_iter().map(warned) {
        let bitmap = deepened(&narrow);
        let (w, h) = (bitmap.width, bitmap.height);
        for (width, height) in [(w / 3, h * 2 / 3), (w * 3 / 2, h - 1), (1, 1), (w, h)] {
            let what = format!(
                "{:?}, {}, {width}x{height}",
                bitmap.format, bitmap.premultiplied
            );
            let got = bitmap.scaled(width, height).expect("a picture scales");
            assert_carried(&got, &bitmap, width, height, &what);
            let twin = narrow.scaled(width, height).expect("a picture scales");
            assert!(topped(&got).data == twin.data, "{what}: the top bytes");
            let want = match (width, height) == (w, h) {
                true => bitmap.data.clone(),
                false => deep_scaled(&bitmap, width, height),
            };
            same_samples(&got.data, &want, &what);
            let from = padded(&bitmap, 5).scaled(width + 1, height).expect("one");
            let packed = bitmap.scaled(width + 1, height).expect("a picture");
            assert_eq!(from.data, packed.data, "{what}: a padded one");
        }
        for (x, y) in [(2, 3), (w + 1, 1), (1, 1)] {
            let got = bitmap.subsampled(x, y).expect("a picture");
            assert_eq!(got.data, subsampled_expected(&bitmap, x, y));
            let twin = narrow.subsampled(x, y).expect("a picture");
            assert_eq!(topped(&got).data, twin.data);
        }
    }
}

/// What a conversion into `format`, a 16-bit one, should make of a packed
/// `bitmap`: [`converted_expected`] at both depths, a bitmap of bytes having
/// each of its bytes widened, and one that is of the format already, and as
/// premultiplied, no more done to it than that.
fn deep_converted(bitmap: &Bitmap, format: PixelFormat, premultiplied: bool) -> Vec<u8> {
    let (source, made) = (bitmap.format.narrow(), format.narrow());
    let widened: Vec<u8> = match bitmap.format == source {
        true => bitmap.data.iter().flat_map(|byte| [*byte; 2]).collect(),
        false => bitmap.data.clone(),
    };
    if source == made && bitmap.premultiplied == (premultiplied && made.has_alpha()) {
        return widened;
    }
    let mut out = Vec::new();
    for pixel in widened.chunks_exact(2 * source.components()) {
        let own = Deep::of(pixel);
        let mut deep = own;
        if bitmap.premultiplied {
            deep.straighten(colours(source));
        }
        let (alpha, opacity) = match source.has_alpha() {
            true => own.at(colours(source)),
            false => (65_535, 255),
        };
        if source != made {
            let light = deep_light(source, &deep);
            deep = Deep::default();
            deep_write(made, &mut deep, &light);
        }
        if made.has_alpha() {
            deep.set(colours(made), alpha, opacity);
        }
        if premultiplied && made.has_alpha() {
            deep.premultiply(colours(made));
        }
        deep.put(made.components(), &mut out);
    }
    out
}

/// **Every conversion between the two depths and within the deeper one**: into
/// a 16-bit format, the relation over the whole of each sample, its top bytes
/// the conversion of the top bytes; and into an 8-bit one that conversion
/// itself.
#[test]
fn every_conversion_at_sixteen_bits_refines_its_eight_bit_twin() {
    let golden = fingerprinted_golden();
    let mut pairs = BTreeSet::new();
    for narrow in variants(&golden).into_iter().map(warned) {
        let deep = deepened(&narrow);
        for (bitmap, formats) in [(&deep, &WIDE), (&deep, &FORMATS), (&narrow, &WIDE)] {
            for &format in formats {
                for premultiplied in [false, true] {
                    let what = format!(
                        "{:?}, {}, to {format:?}, {premultiplied}",
                        bitmap.format, bitmap.premultiplied
                    );
                    let got = bitmap.converted(format, premultiplied);
                    let got = got.unwrap_or_else(|| panic!("{what}: a picture converts"));
                    let to = premultiplied && format.has_alpha();
                    assert_eq!((got.format, got.premultiplied), (format, to), "{what}");
                    assert_eq!(got.stride, golden.width as usize * format.pixel_bytes());
                    assert_eq!(got.warnings, bitmap.warnings, "{what}: the warnings travel");
                    let twin = narrow.converted(format.narrow(), premultiplied);
                    let twin = twin.expect("a picture converts").data;
                    if format.is_wide() {
                        assert!(topped(&got).data == twin, "{what}: the top bytes");
                        let want = deep_converted(bitmap, format, premultiplied);
                        same_samples(&got.data, &want, &what);
                    } else {
                        assert!(got.data == twin, "{what}: the top bytes converted");
                    }
                    pairs.insert((format!("{:?}", bitmap.format), format!("{format:?}")));
                }
            }
        }
    }
    assert_eq!(
        pairs.len(),
        3 * 64,
        "each of the sixteen formats to each other"
    );
    // Of its own format, premultiplied as it is, it is the same, padding and all.
    let own = padded(&deepened(&variant(&golden, PixelFormat::CmykA8, true)), 6);
    let same = own
        .converted(PixelFormat::CmykA16, true)
        .expect("a picture");
    assert_eq!((same.stride, &same.data), (own.stride, &own.data));
}

/// **What is done to a page rendered at sixteen bits is done to the page**: the
/// same calls on its render at eight have the same top bytes, and what a page
/// needs of colours is asked of both alike.
#[test]
fn a_page_rendered_at_sixteen_bits_is_worked_on_as_at_eight() {
    let mut builder = tinker_pdf::DocumentBuilder::new();
    builder.add_page(90.0, 60.0, |page| {
        page.raw(
            b"0.8 0.1 0.3 rg 10 10 40 30 re f 0.35 g 30.5 20.25 40 30 re f 0.2 w 5 5 m 85 55 l S",
        );
    });
    let document = written_support::authored("three shapes", builder.finish());
    let page = document.page(0).expect("a page");
    for format in [PixelFormat::Gray8, PixelFormat::Rgb8, PixelFormat::Bgra8] {
        let rendered = |format: PixelFormat| {
            page.render(&tinker_pdf::RenderOptions {
                format,
                ..tinker_pdf::RenderOptions::default()
            })
        };
        let (eight, sixteen) = (rendered(format), rendered(format.wide()));
        assert!(topped(&sixteen).data == eight.data, "{format:?}");
        for (map, apply, _) in &maps() {
            let (mut narrow, mut wide) = (eight.clone(), sixteen.clone());
            apply(&mut narrow);
            apply(&mut wide);
            assert!(topped(&wide).data == narrow.data, "{map}, {format:?}");
        }
        let thresholds = tinker_pdf::GreyThresholds::default();
        assert_eq!(sixteen.greyness(&thresholds), eight.greyness(&thresholds));
        assert!(sixteen.greyness(&thresholds).is_some());
        let small = |bitmap: &Bitmap| bitmap.scaled(31, 17).expect("a picture");
        assert!(topped(&small(&sixteen)).data == small(&eight).data);
    }
}

// ---- the fingerprints -------------------------------------------------------------

/// The golden the toolbox's fingerprints are taken over: the shading
/// family's, whose two smooth ramps reach most of the 256 levels of every
/// channel, so gamma's table and Lab's arithmetic are read at nearly every
/// entry.
fn fingerprinted_golden() -> Bitmap {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/shading.ppm");
    let bytes = std::fs::read(&path).expect("the shading golden is committed");
    golden_support::ppm_bitmap(&bytes).expect("a raster golden")
}

/// The hash `determinism.rs` takes of a render: SHA-256 over the width and
/// height, big-endian, and then the bytes.
fn fingerprint(bitmap: &Bitmap) -> String {
    let mut input = Vec::with_capacity(bitmap.data.len() + 8);
    input.extend_from_slice(&bitmap.width.to_be_bytes());
    input.extend_from_slice(&bitmap.height.to_be_bytes());
    input.extend_from_slice(&bitmap.data);
    hex(&input)
}

/// SHA-256 of `bytes`, in hex.
fn hex(bytes: &[u8]) -> String {
    tinker_pdf_crypto::sha2::sha256(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The pinned outputs of [`the_toolbox_is_stable_across_targets`], each its
/// name and its committed hash, in the order [`toolbox_outputs`] makes them.
///
/// A value is a run's output: one left empty is recorded from the first
/// target's run, which prints the lines to paste, and held on every target
/// after it — Linux, Windows and `wasm32-wasip1` — and one two targets
/// disagree on is a determinism bug, never an edit of this table. Gamma's
/// table, built through `tinker_pdf_math::pow`, and Lab's conversions, through
/// `tinker-pdf-color`, are where a platform's transcendental would show first.
const TOOLBOX_FINGERPRINTS: [(&str, &str); 27] = [
    (
        "gamma 2.2",
        "add09af95298788ed01b829d2cda67735b3d0e531d6451866c8273ff47d4c5a7",
    ),
    (
        "gamma 1/2.2, premultiplied",
        "5e8051ef940d2e12b8b29697cedcd699445d4ffd67bb246e711ac6641d8cbe4a",
    ),
    (
        "gamma 1.8, ink",
        "0f08fdb38134deeb4e05ee6786164e89ecbd1c3e06defc82b313d323bf81d27e",
    ),
    (
        "gamma 2.4, Lab",
        "61d297c2bd4f38042f4a4f0ec2375e6d58964ca6d41bb5883180e62c1164db1a",
    ),
    (
        "invert",
        "bf03dc36edcde1137b4212ae0242dfe20c2eae139ec2d984bc4570922521b575",
    ),
    (
        "invert by luminance",
        "72909cb2143683f2b1f255f10dcfbb0db48dcaf4fdc16d7e57ee3ee9cc2e309b",
    ),
    (
        "invert by luminance, ink",
        "ddf0781f88a4a854677f9c1f2e121bd41cc6086db50f36840edade73c0acda4e",
    ),
    (
        "tint",
        "a45cede53164d785e0bbbf323670d2c3e1382a134d6504a3350bdb39056e2279",
    ),
    (
        "grayscale",
        "3f09a4fab3cd81855357b6d19de7fd8a9f55e1aacc805302b9762b8c6137dc00",
    ),
    (
        "grayscale, ink",
        "e3601813e26dd20ecf67b9372eeaed2a99e4dfc0def9f21df65dd7e24852b14b",
    ),
    (
        "the colour count, unicolour and monochrome tests",
        "109ef068c4fb77ee255df544ed358ca858c555fed532f3c6ceb817cc58ca966e",
    ),
    (
        "scaled to two thirds",
        "d08db6112a78638f582b5ee854a78bd2e875695736f0379e0d6d044bf7f49b1c",
    ),
    (
        "scaled to one and a half, premultiplied",
        "3d0b12f0b62e26514356b621a9bb112994e6e716eec6e53377eefe0d3ffcc645",
    ),
    (
        "scaled to a third, ink",
        "9d9215c69feee0e712f2bbf670595e647c67246e226ec9349e789026b9ef65e0",
    ),
    (
        "subsampled by 3 by 2",
        "e9f8cb0e85ed3f0c6cd2d1622675e2de8652d37c74beb48633fe761babf7a1f1",
    ),
    (
        "converted to Lab",
        "631ca86bdb3747ed8c7540a66a7a87f79561306b38fdc325df9e6aee718490c1",
    ),
    (
        "converted from Lab",
        "07451d410dbf442acc2f8d490c45b69cf4da45a8f49e416ff71f6ab2efcf4aca",
    ),
    (
        "converted to ink, premultiplied",
        "726affb17cd93b8162415beecb60436e1eec36b6ed680c97e53cc6787a193ed5",
    ),
    (
        "converted from ink to grey and alpha",
        "19e6a6caf5177889533ae924f2deb853a0a2d079fcffeec776f4e2088c0dfdf2",
    ),
    (
        "gamma 2.2, sixteen bits",
        "5675d999c62f3eda2ab8df6c0b2764571691818c3af584b54826fcef2a993205",
    ),
    (
        "gamma 2.4, Lab, sixteen bits",
        "bd461387e0e1f2285a3736d3dd6eeaa1c2abdd78ebeabbf65af1fdd3e4ee9f61",
    ),
    (
        "invert by luminance, ink, sixteen bits",
        "9f73bdd71696471c586f0992450bfaa73cc93d40c7ce88973a67174db85fe7c3",
    ),
    (
        "tint, premultiplied, sixteen bits",
        "febff4009c762aac865eea96e5acb0e864240f068aa8f61b80bb087e056c3fab",
    ),
    (
        "scaled to two thirds, sixteen bits",
        "43ed95130faed90e4ecfd14cb8ab47d2e6f157dfcf026177804e693a32efcffb",
    ),
    (
        "converted to Lab, sixteen bits",
        "df92dcb6d91bb75738949ce466ac65e733484e49f05e66ffb1a71cb58b790973",
    ),
    (
        "converted from Lab, sixteen bits",
        "18bcc06d35f08c6d9b106b78fa4225f563d7567e147e22b8ebf7d4152a247404",
    ),
    (
        "converted to ink, premultiplied, sixteen bits",
        "94645ae976a0803b598ba2a861f3c325caaf5c360ef9e0704a3a7454b7f582d0",
    ),
];

/// Each toolbox operation over [`fingerprinted_golden`], by the name
/// [`TOOLBOX_FINGERPRINTS`] pins it under, hashed: the golden laid out in
/// `Rgba8` with the alpha plane, and in ink and Lab where a row says so —
/// every map, the three reductions' answers, scales down and up, a
/// subsample, and conversions into and out of the two formats whose
/// arithmetic is not the bytes', and at sixteen bits those of them that work
/// anything out past a byte. Each map is checked to change the bitmap, so that
/// no row pins its input.
fn toolbox_outputs(golden: &Bitmap) -> Vec<(&'static str, String)> {
    let rgba = variant(golden, PixelFormat::Rgba8, false);
    let premultiplied = variant(golden, PixelFormat::Rgba8, true);
    let ink = variant(golden, PixelFormat::CmykA8, false);
    let lab = variant(golden, PixelFormat::LabA8, false);
    let (deep_rgba, deep_lab) = (deepened(&rgba), deepened(&lab));
    let mapped = |name: &'static str, source: &Bitmap, map: &dyn Fn(&mut Bitmap)| {
        let mut out = source.clone();
        map(&mut out);
        assert_ne!(out.data, source.data, "{name}: the map changed nothing");
        (name, fingerprint(&out))
    };
    let made = |name: &'static str, out: Option<Bitmap>| {
        let out = out.unwrap_or_else(|| panic!("{name}: a picture"));
        (name, fingerprint(&out))
    };
    let (w, h) = (golden.width, golden.height);
    let answers: String = [&rgba, &premultiplied, &ink, &lab]
        .iter()
        .map(|bitmap| {
            format!(
                "{:?} {:?} {:?} {:?} {:?};",
                bitmap.format,
                bitmap.colour_count(usize::MAX),
                bitmap.colour_count(100),
                bitmap.is_unicolour(),
                bitmap.is_monochrome()
            )
        })
        .collect();
    vec![
        mapped("gamma 2.2", &rgba, &|b| b.gamma(2.2)),
        mapped("gamma 1/2.2, premultiplied", &premultiplied, &|b| {
            b.gamma(1.0 / 2.2);
        }),
        mapped("gamma 1.8, ink", &ink, &|b| b.gamma(1.8)),
        mapped("gamma 2.4, Lab", &lab, &|b| b.gamma(2.4)),
        mapped("invert", &rgba, &|b| b.invert()),
        mapped("invert by luminance", &rgba, &|b| b.invert_luminance()),
        mapped("invert by luminance, ink", &ink, &|b| b.invert_luminance()),
        mapped("tint", &rgba, &|b| b.tint(DARK, LIGHT)),
        mapped("grayscale", &rgba, &|b| b.grayscale()),
        mapped("grayscale, ink", &ink, &|b| b.grayscale()),
        (
            "the colour count, unicolour and monochrome tests",
            hex(answers.as_bytes()),
        ),
        made("scaled to two thirds", rgba.scaled(w * 2 / 3, h * 2 / 3)),
        made(
            "scaled to one and a half, premultiplied",
            premultiplied.scaled(w * 3 / 2, h * 3 / 2),
        ),
        made("scaled to a third, ink", ink.scaled(w / 3, h / 3)),
        made("subsampled by 3 by 2", rgba.subsampled(3, 2)),
        made(
            "converted to Lab",
            rgba.converted(PixelFormat::LabA8, false),
        ),
        made(
            "converted from Lab",
            lab.converted(PixelFormat::Rgba8, false),
        ),
        made(
            "converted to ink, premultiplied",
            rgba.converted(PixelFormat::CmykA8, true),
        ),
        made(
            "converted from ink to grey and alpha",
            ink.converted(PixelFormat::GrayA8, false),
        ),
        mapped("gamma 2.2, sixteen bits", &deep_rgba, &|b| b.gamma(2.2)),
        mapped("gamma 2.4, Lab, sixteen bits", &deep_lab, &|b| b.gamma(2.4)),
        mapped(
            "invert by luminance, ink, sixteen bits",
            &deepened(&ink),
            &|b| b.invert_luminance(),
        ),
        mapped(
            "tint, premultiplied, sixteen bits",
            &deepened(&premultiplied),
            &|b| b.tint(DARK, LIGHT),
        ),
        made(
            "scaled to two thirds, sixteen bits",
            deep_rgba.scaled(w * 2 / 3, h * 2 / 3),
        ),
        made(
            "converted to Lab, sixteen bits",
            deep_rgba.converted(PixelFormat::LabA16, false),
        ),
        made(
            "converted from Lab, sixteen bits",
            deep_lab.converted(PixelFormat::Rgba16, false),
        ),
        made(
            "converted to ink, premultiplied, sixteen bits",
            deep_rgba.converted(PixelFormat::CmykA16, true),
        ),
    ]
}

/// **The toolbox is stable across targets** (RC-09.6): each operation's
/// output over one golden ([`toolbox_outputs`]) hashed as `determinism.rs`
/// hashes a render, to its committed value ([`TOOLBOX_FINGERPRINTS`]). Every
/// row is checked before any fails, and a failure prints every line that
/// moved; the golden is read, never rewritten: `render_goldens.rs`'s writer
/// alone writes it, once the change that moves it is checked (ruling 24).
/// In the determinism roster (`xtask/src/determinism.rs`), so
/// `cargo xtask determinism` holds it to running.
#[test]
fn the_toolbox_is_stable_across_targets() {
    let outputs = toolbox_outputs(&fingerprinted_golden());
    assert_eq!(
        outputs.len(),
        TOOLBOX_FINGERPRINTS.len(),
        "every operation has a pinned value, or the test passes by not looking"
    );
    let mut moved = Vec::new();
    for ((name, actual), (pinned, want)) in outputs.iter().zip(TOOLBOX_FINGERPRINTS) {
        assert_eq!(*name, pinned, "the table is in the outputs' order");
        if actual != want {
            moved.push(format!("    (\"{name}\", \"{actual}\"),"));
        }
    }
    assert!(
        moved.is_empty(),
        "{} of the {} pinned toolbox outputs moved.\n\n\
         If two targets disagree, this is a determinism bug: find the arithmetic that \
         is not target-stable and do not update the values.\n\
         If the table was committed empty, or this is a deliberate change said in its \
         commit, paste:\n\n{}",
        moved.len(),
        TOOLBOX_FINGERPRINTS.len(),
        moved.join("\n")
    );
    println!(
        "bitmap-toolbox fingerprints: RAN, {} outputs held to their pins",
        outputs.len()
    );
}
