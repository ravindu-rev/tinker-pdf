//! The bitmap toolbox's arithmetic (`docs/design/bitmap-toolbox.md`): the
//! per-pixel maps, the reductions, scale and subsample, and conversion between
//! formats, over a buffer of pixels in any [`PixelFormat`] and stride.
//!
//! On `PIXEL_PATHS`, so gamma's table is built through `tinker_pdf_math::pow`
//! and no transcendental of the platform's reaches a pixel (ruling 4); every
//! other form is integer arithmetic, scale's the image sampler's own area
//! filter over spans planned in integers ([`crate::image::resample`]).
//! `tinker_pdf::Bitmap`'s methods are one call each into here with the
//! bitmap's own fields, and add nothing.
//!
//! What follows is a byte a component. A picture of sixteen bits goes through
//! the same forms in `toolbox/wide.rs`, which calls these for the top bytes.
//!
//! **Each form is the design's, as its test computes it.** A pixel is decoded
//! to sRGB as [`crate::Canvas::pixel`] decodes one and a colour encoded as a
//! canvas is filled with one; `the_decoding_and_encoding_are_the_canvass` holds
//! the two copies here to the canvas's so they cannot drift.

use std::collections::BTreeSet;

use crate::canvas::{cmyk_to_rgb, lab_bytes, lab_to_rgb, rgb_to_cmyk, Color, PixelFormat};
use crate::image::{resample, ImageSource};

mod wide;

/// What a buffer of pixels is: its format, its size, how far apart its rows
/// start, and whether its colour is premultiplied by its alpha — the fields
/// `tinker_pdf::Bitmap` carries beside its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// How each pixel is stored.
    pub format: PixelFormat,
    /// Pixels across.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// Bytes from one row's start to the next.
    pub stride: usize,
    /// Whether each colour component has been multiplied by its pixel's
    /// alpha. Meaningless, and ignored, for a format with no alpha.
    pub premultiplied: bool,
}

impl Layout {
    /// The bytes one row's pixels take, `width * pixel_bytes`.
    fn row_bytes(&self) -> Option<usize> {
        (self.width as usize).checked_mul(self.format.pixel_bytes())
    }

    /// Whether `len` bytes laid out so are a picture: a width and a height
    /// that are not zero, a stride that holds a row, and every row the other
    /// fields promise inside the bytes — `Bitmap::to_png`'s condition — in a
    /// format of light or of process ink, at either depth. A map on anything
    /// else changes nothing and a reduction answers `None`, and plates are
    /// anything else: their spot channels are tints of colorants whose colours
    /// the bytes do not carry, so they have no tone to map, as they have no
    /// light to write (`docs/design/bitmap-toolbox.md`).
    #[must_use]
    pub fn is_picture(&self, len: usize) -> bool {
        if matches!(self.format.narrow(), PixelFormat::Plates { .. }) {
            return false;
        }
        let Some(row) = self.row_bytes() else {
            return false;
        };
        if self.width == 0 || self.height == 0 || self.stride < row {
            return false;
        }
        (self.height as usize - 1)
            .checked_mul(self.stride)
            .and_then(|start| start.checked_add(row))
            .is_some_and(|end| end <= len)
    }

    /// Whether the colour is premultiplied in fact: asked for, and a format
    /// with an alpha to have been multiplied by.
    fn premultiplied(&self) -> bool {
        self.premultiplied && self.format.has_alpha()
    }
}

/// How many of a pixel's components are colour: all of them, or all but the
/// alpha.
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

/// Every pixel of a picture, each the `pixel_bytes` of it and nothing of a
/// row's padding. `false`, with nothing done, for a buffer that is not a
/// picture.
fn each_pixel_mut(layout: &Layout, data: &mut [u8], mut f: impl FnMut(&mut [u8])) -> bool {
    if !layout.is_picture(data.len()) {
        return false;
    }
    let pixel_bytes = layout.format.pixel_bytes();
    let row = layout.width as usize * pixel_bytes;
    for y in 0..layout.height as usize {
        let start = y * layout.stride;
        if let Some(pixels) = data.get_mut(start..start + row) {
            for pixel in pixels.chunks_exact_mut(pixel_bytes) {
                f(pixel);
            }
        }
    }
    true
}

/// Every pixel of a picture, read, until `f` answers `false`. `false`, with
/// nothing read, for a buffer that is not a picture.
fn each_pixel(layout: &Layout, data: &[u8], mut f: impl FnMut(&[u8]) -> bool) -> bool {
    if !layout.is_picture(data.len()) {
        return false;
    }
    let pixel_bytes = layout.format.pixel_bytes();
    let row = layout.width as usize * pixel_bytes;
    for y in 0..layout.height as usize {
        let start = y * layout.stride;
        if let Some(pixels) = data.get(start..start + row) {
            for pixel in pixels.chunks_exact(pixel_bytes) {
                if !f(pixel) {
                    return true;
                }
            }
        }
    }
    true
}

/// `round(c * 255 / a)`, clamped to 255 for a component the premultiplied
/// convention does not allow, and 0 where the alpha is: `Bitmap::straightened`'s
/// arithmetic. `c * 255` is an integer and `a / 2` rounds the division half up.
fn straighten(c: u8, a: u8) -> u8 {
    let a = u32::from(a);
    (u32::from(c) * 255 + a / 2)
        .checked_div(a)
        .map_or(0, |v| v.min(255)) as u8
}

/// `round(s * a / 255)`, `Bitmap::premultiply`'s arithmetic: `s * a` is an
/// integer and 255 is odd, so the fraction is never a half.
fn premultiply(s: u8, a: u8) -> u8 {
    ((u32::from(s) * u32::from(a) + 127) / 255) as u8
}

/// Applies `f` to every pixel's straight colour: a premultiplied pixel is
/// straightened first and premultiplied again after, so `f` is written once,
/// for straight colour, and the alpha is never its to change.
fn map_straight(layout: &Layout, data: &mut [u8], mut f: impl FnMut(&mut [u8])) -> bool {
    let format = layout.format;
    let colours = colours(format);
    let premultiplied = layout.premultiplied();
    each_pixel_mut(layout, data, |pixel| {
        let alpha = pixel.get(colours).copied().unwrap_or(255);
        if premultiplied {
            for c in pixel.iter_mut().take(colours) {
                *c = straighten(*c, alpha);
            }
        }
        f(pixel);
        if premultiplied {
            for c in pixel.iter_mut().take(colours) {
                *c = premultiply(*c, alpha);
            }
        }
        // The alpha byte is the format's, written back whatever `f` did.
        if let Some(a) = pixel.get_mut(colours) {
            *a = alpha;
        }
    })
}

/// A pixel's colour as sRGB, and its alpha — 255 for a format with none —
/// decoded exactly as [`crate::Canvas::pixel`] decodes one: a grey replicated,
/// RGB as it is, a blue-first pixel read in its order, ink through 8.6.4.4's
/// relation, Lab through `tinker-pdf-color`.
#[must_use]
pub fn decode(format: PixelFormat, px: &[u8]) -> Option<Color> {
    Some(match format {
        PixelFormat::Gray8 => {
            let v = *px.first()?;
            Color::rgb(v, v, v)
        }
        PixelFormat::GrayA8 => {
            let v = *px.first()?;
            Color {
                r: v,
                g: v,
                b: v,
                a: *px.get(1)?,
            }
        }
        PixelFormat::Rgb8 => Color::rgb(*px.first()?, *px.get(1)?, *px.get(2)?),
        PixelFormat::Rgba8 => Color {
            r: *px.first()?,
            g: *px.get(1)?,
            b: *px.get(2)?,
            a: *px.get(3)?,
        },
        PixelFormat::Bgr8 => Color::rgb(*px.get(2)?, *px.get(1)?, *px.first()?),
        PixelFormat::Bgra8 => Color {
            r: *px.get(2)?,
            g: *px.get(1)?,
            b: *px.first()?,
            a: *px.get(3)?,
        },
        PixelFormat::CmykA8 => {
            let (r, g, b) = cmyk_to_rgb(*px.first()?, *px.get(1)?, *px.get(2)?, *px.get(3)?);
            Color {
                r,
                g,
                b,
                a: *px.get(4)?,
            }
        }
        PixelFormat::LabA8 => {
            let (r, g, b) = lab_to_rgb(*px.first()?, *px.get(1)?, *px.get(2)?);
            Color {
                r,
                g,
                b,
                a: *px.get(3)?,
            }
        }
        // The process channels' light, as the canvas reads a plates pixel.
        PixelFormat::Plates { spots } => {
            let (r, g, b) = cmyk_to_rgb(*px.first()?, *px.get(1)?, *px.get(2)?, *px.get(3)?);
            Color {
                r,
                g,
                b,
                a: *px.get(4 + spots.count())?,
            }
        }
        // A 16-bit pixel's samples are two bytes: no byte colour to decode.
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => return None,
    })
}

/// A colour's components in a format's bytes, its alpha left out, exactly as
/// a canvas of that format is filled with it: grey by [`Color::luma`], a
/// blue-first format blue first, ink by the maximum-undercolour-removal
/// inverse, Lab by [`lab_bytes`].
#[must_use]
pub fn encode(format: PixelFormat, color: Color) -> ([u8; 4], usize) {
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => ([color.luma(), 0, 0, 0], 1),
        PixelFormat::Rgb8 | PixelFormat::Rgba8 => ([color.r, color.g, color.b, 0], 3),
        PixelFormat::Bgr8 | PixelFormat::Bgra8 => ([color.b, color.g, color.r, 0], 3),
        PixelFormat::CmykA8 => {
            let (c, m, y, k) = rgb_to_cmyk(color.r, color.g, color.b);
            ([c, m, y, k], 4)
        }
        PixelFormat::LabA8 => {
            let (l, a, b) = lab_bytes(color);
            ([l, a, b, 0], 3)
        }
        // The process half of a plates pixel a canvas is filled with; its
        // spots, no ink, are the canvas's to write.
        PixelFormat::Plates { .. } => {
            let (c, m, y, k) = rgb_to_cmyk(color.r, color.g, color.b);
            ([c, m, y, k], 4)
        }
        // A 16-bit format's bytes are its 8-bit format's.
        PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => encode(format.narrow(), color),
    }
}

/// `color`'s components written over a pixel's colour bytes, its alpha byte
/// left alone.
fn write_colour(format: PixelFormat, pixel: &mut [u8], color: Color) {
    let (bytes, count) = encode(format, color);
    for (slot, byte) in pixel.iter_mut().zip(bytes.iter().take(count)) {
        *slot = *byte;
    }
}

/// A pixel's lightness: [`Color::luma`] of its sRGB.
fn lightness(format: PixelFormat, pixel: &[u8]) -> u8 {
    decode(format, pixel).map_or(0, Color::luma)
}

// ---- the maps -----------------------------------------------------------------

/// Gamma's table for `gamma`: `T[v] = floor(255 * pow(v / 255, gamma) + 0.5)`,
/// through `tinker_pdf_math::pow`, so every target builds the same 256 bytes.
/// `None` for a `gamma` that is not finite and greater than zero.
#[must_use]
pub fn gamma_table(gamma: f64) -> Option<[u8; 256]> {
    if !(gamma.is_finite() && gamma > 0.0) {
        return None;
    }
    let mut table = [0u8; 256];
    for (v, slot) in table.iter_mut().enumerate() {
        let x = 255.0 * tinker_pdf_math::pow(v as f64 / 255.0, gamma) + 0.5;
        // `floor` is correctly rounded by IEEE 754, so it is the same on
        // every target (ruling 4); a power of a value in 0..=1 to a positive
        // exponent is in 0..=1, and the clamp guards the cast all the same.
        *slot = x.floor().clamp(0.0, 255.0) as u8;
    }
    Some(table)
}

/// Every tone component through gamma's table: a grey or an RGB component
/// becomes `T[v]`, an ink `255 - T[255 - v]`, Lab's `L*` byte `T[v]` with
/// `a*` and `b*` kept. Changes nothing, and answers `false`, for a buffer
/// that is not a picture or a `gamma` that is not finite and positive.
pub fn gamma(layout: &Layout, data: &mut [u8], gamma: f64) -> bool {
    if layout.format.is_wide() {
        return wide::gamma(layout, data, gamma);
    }
    let Some(table) = gamma_table(gamma) else {
        return false;
    };
    let format = layout.format;
    map_straight(layout, data, |pixel| gamma_pixel(format, pixel, &table))
}

/// One straight pixel's tone components through gamma's table.
fn gamma_pixel(format: PixelFormat, pixel: &mut [u8], table: &[u8; 256]) {
    let tone = |v: u8| table[usize::from(v)];
    match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => {
            if let Some(v) = pixel.first_mut() {
                *v = tone(*v);
            }
        }
        PixelFormat::Rgb8 | PixelFormat::Rgba8 | PixelFormat::Bgr8 | PixelFormat::Bgra8 => {
            for v in pixel.iter_mut().take(3) {
                *v = tone(*v);
            }
        }
        PixelFormat::CmykA8 => {
            for v in pixel.iter_mut().take(4) {
                *v = 255 - tone(255 - *v);
            }
        }
        PixelFormat::LabA8 => {
            if let Some(l) = pixel.first_mut() {
                *l = tone(*l);
            }
        }
        // Plates are no picture, and sixteen bits go another way ([`wide`]).
        PixelFormat::Plates { .. }
        | PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => {}
    }
}

/// Every colour byte `v` becomes `255 - v`, in every format; the alpha is
/// kept. `false`, with nothing done, for a buffer that is not a picture.
pub fn invert(layout: &Layout, data: &mut [u8]) -> bool {
    if layout.format.is_wide() {
        return wide::invert(layout, data);
    }
    let colours = colours(layout.format);
    map_straight(layout, data, |pixel| {
        for v in pixel.iter_mut().take(colours) {
            *v = 255 - *v;
        }
    })
}

/// Lightness inverted and chroma kept: in sRGB each component `c` becomes
/// `clamp(c + 255 - 2Y, 0, 255)` for the pixel's lightness `Y`; a grey
/// becomes `255 - v`; Lab's `L*` byte `255 - L` with `a*` and `b*` kept; ink
/// is decoded to sRGB, mapped, and encoded back. `false`, with nothing done,
/// for a buffer that is not a picture.
pub fn invert_luminance(layout: &Layout, data: &mut [u8]) -> bool {
    if layout.format.is_wide() {
        return wide::invert_luminance(layout, data);
    }
    let format = layout.format;
    map_straight(layout, data, |pixel| match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::LabA8 => {
            if let Some(v) = pixel.first_mut() {
                *v = 255 - *v;
            }
        }
        PixelFormat::Rgb8
        | PixelFormat::Rgba8
        | PixelFormat::Bgr8
        | PixelFormat::Bgra8
        | PixelFormat::CmykA8 => {
            if let Some(color) = decode(format, pixel) {
                write_colour(format, pixel, turned(color));
            }
        }
        // Plates are no picture, and sixteen bits go another way ([`wide`]).
        PixelFormat::Plates { .. }
        | PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => {}
    })
}

/// A colour with its lightness turned over and its chroma kept: each component
/// `c` becomes `clamp(c + 255 - 2Y, 0, 255)`.
fn turned(color: Color) -> Color {
    let shift = 255 - 2 * i32::from(color.luma());
    let turn = |c: u8| (i32::from(c) + shift).clamp(0, 255) as u8;
    Color::rgb(turn(color.r), turn(color.g), turn(color.b))
}

/// One channel of the ramp from `dark` to `light` at lightness `y`:
/// `(dark * (255 - y) + light * y + 127) / 255`.
fn ramp(dark: u8, light: u8, y: u8) -> u8 {
    let y = u32::from(y);
    ((u32::from(dark) * (255 - y) + u32::from(light) * y + 127) / 255) as u8
}

/// The colour of the ramp from `dark` to `light` at lightness `y`, opaque.
fn on_ramp(dark: Color, light: Color, y: u8) -> Color {
    Color::rgb(
        ramp(dark.r, light.r, y),
        ramp(dark.g, light.g, y),
        ramp(dark.b, light.b, y),
    )
}

/// Every pixel's lightness on the ramp from `dark` to `light`, each sRGB
/// channel [`ramp`]'s, the ramp's colour encoded into the format; the
/// alphas of `dark` and `light` are not read. `false`, with nothing done, for
/// a buffer that is not a picture.
pub fn tint(layout: &Layout, data: &mut [u8], dark: Color, light: Color) -> bool {
    if layout.format.is_wide() {
        return wide::tint(layout, data, dark, light);
    }
    let format = layout.format;
    map_straight(layout, data, |pixel| {
        let y = lightness(format, pixel);
        write_colour(format, pixel, on_ramp(dark, light, y));
    })
}

/// A grey picture tinted into `format`, opaque: each grey `v` — its own
/// lightness — placed on the ramp from `dark` to `light` exactly as [`tint`]
/// places a pixel, each sRGB channel [`ramp`]'s, and the ramp's colour
/// written as a canvas of `format` is filled, with an alpha of 255 where the
/// format has one; into a format of sixteen bits by the ramp at sixteen bits,
/// the grey widened. What a forced-colour render's black-on-white coverage
/// becomes (`docs/design/bitmap-toolbox.md`): black goes to `dark`, white to
/// `light`, and every pixel between by its coverage.
///
/// `None` for a buffer that is not a `Gray8` picture, for a `format` of
/// plates — not a picture ([`Layout::is_picture`]): their spots are tints of
/// colorants a colour does not name, which a ramp of light has none of — or a
/// result whose bytes cannot be had; otherwise the result's layout, its rows
/// packed, and its bytes.
#[must_use]
pub fn tint_grey(
    layout: &Layout,
    data: &[u8],
    dark: Color,
    light: Color,
    format: PixelFormat,
) -> Option<(Layout, Vec<u8>)> {
    let is_plates = matches!(format.narrow(), PixelFormat::Plates { .. });
    if layout.format != PixelFormat::Gray8 || is_plates {
        return None;
    }
    let pixel_bytes = format.pixel_bytes();
    let stride = (layout.width as usize).checked_mul(pixel_bytes)?;
    let mut out = Vec::new();
    out.try_reserve_exact(stride.checked_mul(layout.height as usize)?)
        .ok()?;
    // The 256 pixels a grey can become, worked out once.
    let mut table = [[0u8; 2 * wide::MOST]; 256];
    for (v, pixel) in table.iter_mut().enumerate() {
        let v = v as u8;
        if format.is_wide() {
            *pixel = wide::tinted_grey(format, dark, light, v);
            continue;
        }
        let (bytes, count) = encode(format, on_ramp(dark, light, v));
        pixel[..count].copy_from_slice(&bytes[..count]);
        if format.has_alpha() {
            pixel[count] = 255;
        }
    }
    let picture = each_pixel(layout, data, |grey| {
        if let Some(pixel) = grey.first().and_then(|&v| table.get(usize::from(v))) {
            out.extend_from_slice(&pixel[..pixel_bytes]);
        }
        true
    });
    picture.then_some((
        Layout {
            format,
            width: layout.width,
            height: layout.height,
            stride,
            premultiplied: false,
        },
        out,
    ))
}

/// Every pixel its own lightness, in its own format: a grey unchanged, RGB
/// `(Y, Y, Y)`, ink `rgb_to_cmyk(Y, Y, Y)`, Lab its `L*` with `a*` and `b*`
/// at the encoded zero, 128. `false`, with nothing done, for a buffer that is
/// not a picture.
pub fn grayscale(layout: &Layout, data: &mut [u8]) -> bool {
    if layout.format.is_wide() {
        return wide::grayscale(layout, data);
    }
    let format = layout.format;
    map_straight(layout, data, |pixel| match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => {}
        PixelFormat::Rgb8
        | PixelFormat::Rgba8
        | PixelFormat::Bgr8
        | PixelFormat::Bgra8
        | PixelFormat::CmykA8 => {
            let y = lightness(format, pixel);
            write_colour(format, pixel, Color::rgb(y, y, y));
        }
        PixelFormat::LabA8 => {
            for v in pixel.iter_mut().skip(1).take(2) {
                *v = 128;
            }
        }
        // Plates are no picture, and sixteen bits go another way ([`wide`]).
        PixelFormat::Plates { .. }
        | PixelFormat::Gray16
        | PixelFormat::GrayA16
        | PixelFormat::Rgb16
        | PixelFormat::Rgba16
        | PixelFormat::CmykA16
        | PixelFormat::LabA16
        | PixelFormat::Bgr16
        | PixelFormat::Bgra16
        | PixelFormat::Plates16 { .. } => {}
    })
}

// ---- the reductions -------------------------------------------------------------

/// A pixel's bytes as one number, so two pixels of one format are one number
/// exactly when every byte of them is equal. For a pixel of at most
/// [`WORD`] bytes.
fn packed(pixel: &[u8]) -> u64 {
    pixel
        .iter()
        .fold(0u64, |word, &byte| (word << 8) | u64::from(byte))
}

/// The bytes that [`packed`] has room for: those of every pixel but one of ink
/// at sixteen bits, which [`packed_wide`] is for.
const WORD: usize = 8;

/// [`packed`], for a pixel of any picture.
fn packed_wide(pixel: &[u8]) -> u128 {
    pixel
        .iter()
        .fold(0u128, |word, &byte| (word << 8) | u128::from(byte))
}

/// The number of distinct pixels, every byte compared as stored, or `limit`
/// once that many are found: counting stops there, so what is held is at most
/// `limit` pixels. `None` for a buffer that is not a picture.
#[must_use]
pub fn colour_count(layout: &Layout, data: &[u8], limit: usize) -> Option<usize> {
    if !layout.is_picture(data.len()) {
        return None;
    }
    if limit == 0 {
        return Some(0);
    }
    Some(match layout.format.pixel_bytes() <= WORD {
        true => distinct(layout, data, limit, packed),
        false => distinct(layout, data, limit, packed_wide),
    })
}

/// How many pixels of a picture `word` tells apart, up to `limit`.
fn distinct<W: Ord>(
    layout: &Layout,
    data: &[u8],
    limit: usize,
    word: impl Fn(&[u8]) -> W,
) -> usize {
    let mut seen = BTreeSet::new();
    each_pixel(layout, data, |pixel| {
        seen.insert(word(pixel));
        seen.len() < limit
    });
    seen.len().min(limit)
}

/// Whether every pixel is the first, every byte compared as stored. `None`
/// for a buffer that is not a picture.
#[must_use]
pub fn is_unicolour(layout: &Layout, data: &[u8]) -> Option<bool> {
    match layout.format.pixel_bytes() <= WORD {
        true => all_alike(layout, data, packed),
        false => all_alike(layout, data, packed_wide),
    }
}

/// Whether `word` tells no pixel of a picture from the first; `None` for a
/// buffer that is not a picture.
fn all_alike<W: PartialEq>(
    layout: &Layout,
    data: &[u8],
    word: impl Fn(&[u8]) -> W,
) -> Option<bool> {
    let mut first: Option<W> = None;
    let mut same = true;
    let picture = each_pixel(layout, data, |pixel| {
        let this = word(pixel);
        match &first {
            None => first = Some(this),
            Some(first) if *first != this => same = false,
            Some(_) => {}
        }
        same
    });
    picture.then_some(same)
}

/// Whether every pixel is opaque black or opaque white: its sRGB `(0, 0, 0)`
/// or `(255, 255, 255)` and its alpha, where the format has one, 255; at
/// sixteen bits 65 535 for each, no bit of it less. `None` for a buffer that is
/// not a picture.
#[must_use]
pub fn is_monochrome(layout: &Layout, data: &[u8]) -> Option<bool> {
    let format = layout.format;
    let mut monochrome = true;
    let picture = each_pixel(layout, data, |pixel| {
        monochrome = match format.is_wide() {
            true => wide::is_black_or_white(format, pixel),
            false => decode(format, pixel).is_some_and(|c| {
                c.a == 255 && matches!((c.r, c.g, c.b), (0, 0, 0) | (255, 255, 255))
            }),
        };
        monochrome
    });
    picture.then_some(monochrome)
}

// ---- scale and subsample ----------------------------------------------------------

/// `len` zeroes, or `None` where so many cannot be had: a result's size is the
/// caller's to ask for, so it is reserved fallibly rather than assumed.
fn zeroed<T: Clone + Default>(len: usize) -> Option<Vec<T>> {
    let mut data = Vec::new();
    data.try_reserve_exact(len).ok()?;
    data.resize(len, T::default());
    Some(data)
}

/// The bitmap resized to `width` by `height` through the image sampler's
/// area filter ([`resample`]): every pixel of the result the average of the
/// source rectangle it covers, `[x · W / width, (x + 1) · W / width)` across
/// by `[y · H / height, (y + 1) · H / height)` down, each sample weighted by
/// how much of it the rectangle covers and each byte rounded half up — down
/// or up, at any ratio, with no pyramid.
///
/// The sampler takes three channels of colour and an alpha, so the colour is
/// handed over in groups of three — a grey as one, ink as two — every group
/// through the same weights, and the alpha rides the sampler's own. Colour is
/// averaged premultiplied, so a transparent sample's colour carries no
/// weight: a straight bitmap's colour is premultiplied for the average and
/// straightened after, `round(c · 255 / a)`, and a premultiplied one's is
/// averaged as it is stored. A format with no alpha is opaque throughout and
/// averaged as it is.
///
/// A scale to the bitmap's own size is its bytes, stride and all. `None` for
/// a buffer that is not a picture, a width or height of zero, and a result
/// whose bytes cannot be had; otherwise the result's layout, its rows packed,
/// and its bytes.
#[must_use]
pub fn scale(layout: &Layout, data: &[u8], width: u32, height: u32) -> Option<(Layout, Vec<u8>)> {
    if !layout.is_picture(data.len()) || width == 0 || height == 0 {
        return None;
    }
    if (width, height) == (layout.width, layout.height) {
        return Some((*layout, data.to_vec()));
    }
    if layout.format.is_wide() {
        return wide::scale(layout, data, width, height);
    }
    let format = layout.format;
    let components = format.components();
    let colours = colours(format);
    let alpha = format.has_alpha();
    let straight = !layout.premultiplied();
    let stride = (width as usize).checked_mul(components)?;
    let mut out = zeroed(stride.checked_mul(height as usize)?)?;

    // The source as the sampler holds an image: three bytes of colour a
    // sample in each group, the second group's last two unused, and a byte
    // of alpha a sample where the format has one.
    let samples = (layout.width as usize).checked_mul(layout.height as usize)?;
    let mut planes = Vec::new();
    for _ in 0..colours.div_ceil(3) {
        planes.push(zeroed(samples.checked_mul(3)?)?);
    }
    let mut alphas = if alpha { zeroed(samples)? } else { Vec::new() };
    let mut index = 0usize;
    each_pixel(layout, data, |pixel| {
        let a = if alpha {
            pixel.get(colours).copied().unwrap_or(255)
        } else {
            255
        };
        for (c, &v) in pixel.iter().take(colours).enumerate() {
            let v = if straight { premultiply(v, a) } else { v };
            if let Some(slot) = planes
                .get_mut(c / 3)
                .and_then(|plane| plane.get_mut(index * 3 + c % 3))
            {
                *slot = v;
            }
        }
        if let Some(slot) = alphas.get_mut(index) {
            *slot = a;
        }
        index += 1;
        true
    });

    for (group, plane) in planes.iter().enumerate() {
        let source = ImageSource {
            wide: None,
            width: layout.width,
            height: layout.height,
            rgb: plane,
            alpha: &alphas,
            two_colour: None,
            window: None,
        };
        let first = group * 3;
        let count = (colours - first).min(3);
        let drawn = resample(&source, width, height, |x, y, (r, g, b, a)| {
            let at = y as usize * stride + x as usize * components;
            let Some(pixel) = out.get_mut(at..at + components) else {
                return;
            };
            for (slot, value) in pixel.iter_mut().skip(first).zip([r, g, b]).take(count) {
                *slot = value;
            }
            if alpha {
                if let Some(slot) = pixel.get_mut(colours) {
                    *slot = a;
                }
            }
        });
        if !drawn {
            return None;
        }
    }

    // Averaged premultiplied, handed back as the bitmap holds its colour.
    if straight && alpha {
        for pixel in out.chunks_exact_mut(components) {
            let a = pixel.get(colours).copied().unwrap_or(255);
            for c in pixel.iter_mut().take(colours) {
                *c = straighten(*c, a);
            }
        }
    }
    Some((
        Layout {
            width,
            height,
            stride,
            ..*layout
        },
        out,
    ))
}

/// One sample of each `x` by `y` block, the first: the result is
/// `ceil(W / x)` by `ceil(H / y)`, and its pixel `(X, Y)` is the source's
/// `(X · x, Y · y)`, every byte as it is stored, alpha and premultiplied
/// colour alike.
///
/// A factor of one on both axes is the bitmap's bytes, stride and all. `None`
/// for a buffer that is not a picture, a factor of zero, and a result whose
/// bytes cannot be had; otherwise the result's layout, its rows packed, and
/// its bytes.
#[must_use]
pub fn subsample(layout: &Layout, data: &[u8], x: u32, y: u32) -> Option<(Layout, Vec<u8>)> {
    if !layout.is_picture(data.len()) || x == 0 || y == 0 {
        return None;
    }
    if (x, y) == (1, 1) {
        return Some((*layout, data.to_vec()));
    }
    let pixel_bytes = layout.format.pixel_bytes();
    let width = layout.width.div_ceil(x);
    let height = layout.height.div_ceil(y);
    let stride = (width as usize).checked_mul(pixel_bytes)?;
    let mut out = zeroed(stride.checked_mul(height as usize)?)?;
    for row in 0..height as usize {
        // `row · y` is a row of the source, and `col · x` a column of it:
        // both below the extents `ceil` divided, so inside the picture.
        let start = row * y as usize * layout.stride;
        for col in 0..width as usize {
            let from = start + col * x as usize * pixel_bytes;
            let to = row * stride + col * pixel_bytes;
            if let (Some(source), Some(target)) = (
                data.get(from..from + pixel_bytes),
                out.get_mut(to..to + pixel_bytes),
            ) {
                target.copy_from_slice(source);
            }
        }
    }
    Some((
        Layout {
            width,
            height,
            stride,
            ..*layout
        },
        out,
    ))
}

// ---- conversion ---------------------------------------------------------------

/// The bitmap re-expressed in `format`, premultiplied where `premultiplied`
/// asks and `format` has an alpha to multiply by: [`crate::Canvas::extract`]'s
/// per-pixel relation. Each pixel is straightened where the source is
/// premultiplied, decoded to sRGB and alpha as [`decode`] reads it and
/// encoded as [`encode`] writes a fill — grey by [`Color::luma`], ink by
/// 8.6.4.4's maximum-undercolour-removal inverse, Lab by [`lab_bytes`], a
/// blue-first format blue first — its alpha carried where both formats have
/// one, 255 where the source has none, and dropped, the straight colour kept,
/// where `format` has none; then premultiplied, `round(s · a / 255)`, where
/// asked.
///
/// **A same-format copy never goes through a colour**, which is
/// [`crate::Canvas`]'s own rule for one: an ink pixel's split does not survive
/// the trip through light, so a format converted to itself only has its
/// colour straightened or premultiplied, byte by byte, and one converted to
/// itself premultiplied as it already is is its bytes, stride and padding
/// included.
///
/// Between two formats of sixteen bits the relation is taken at sixteen bits;
/// out of bytes into sixteen bits each byte is widened first, `257 * v`; and
/// into bytes it is the relation of the top bytes.
///
/// `None` for a buffer that is not a picture ([`Layout::is_picture`]), for a
/// `format` of plates — not a picture either: their spots are tints of
/// colorants a colour does not name — and for a result whose bytes cannot be
/// had; otherwise the result's layout, its rows packed, and its bytes.
#[must_use]
pub fn convert(
    layout: &Layout,
    data: &[u8],
    format: PixelFormat,
    premultiplied: bool,
) -> Option<(Layout, Vec<u8>)> {
    let is_plates = matches!(format.narrow(), PixelFormat::Plates { .. });
    if !layout.is_picture(data.len()) || is_plates {
        return None;
    }
    if layout.format.is_wide() || format.is_wide() {
        return wide::convert(layout, data, format, premultiplied);
    }
    let source = layout.format;
    let from = layout.premultiplied();
    let to = premultiplied && format.has_alpha();
    if format == source && from == to {
        return Some((
            Layout {
                premultiplied: to,
                ..*layout
            },
            data.to_vec(),
        ));
    }
    let colours_in = colours(source);
    let colours_out = colours(format);
    let components = format.components();
    let stride = (layout.width as usize).checked_mul(components)?;
    let mut out = zeroed(stride.checked_mul(layout.height as usize)?)?;
    let mut at = 0usize;
    each_pixel(layout, data, |pixel| {
        let alpha = if source.has_alpha() {
            pixel.get(colours_in).copied().unwrap_or(255)
        } else {
            255
        };
        // The pixel straight; a picture's pixel is at most five bytes, since
        // plates are no picture.
        let mut straight = [0u8; 5];
        for (slot, &byte) in straight.iter_mut().zip(pixel) {
            *slot = byte;
        }
        if from {
            for c in straight.iter_mut().take(colours_in) {
                *c = straighten(*c, alpha);
            }
        }
        let mut word = [0u8; 5];
        if format == source {
            word = straight;
        } else if let Some(colour) = straight
            .get(..pixel.len())
            .and_then(|straight| decode(source, straight))
        {
            let (bytes, count) = encode(format, colour);
            for (slot, byte) in word.iter_mut().zip(bytes.iter().take(count)) {
                *slot = *byte;
            }
            if format.has_alpha() {
                if let Some(slot) = word.get_mut(count) {
                    *slot = colour.a;
                }
            }
        }
        if to {
            for c in word.iter_mut().take(colours_out) {
                *c = premultiply(*c, alpha);
            }
        }
        if let (Some(slot), Some(word)) = (out.get_mut(at..at + components), word.get(..components))
        {
            slot.copy_from_slice(word);
        }
        at += components;
        true
    });
    Some((
        Layout {
            format,
            width: layout.width,
            height: layout.height,
            stride,
            premultiplied: to,
        },
        out,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;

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

    /// Colours over the cube: every corner and a lattice through it, at
    /// three alphas.
    fn colours_over_the_cube() -> Vec<Color> {
        let levels = [0u8, 1, 37, 64, 127, 128, 200, 254, 255];
        let mut out = Vec::new();
        for r in levels {
            for g in levels {
                for b in levels {
                    for a in [0u8, 128, 255] {
                        out.push(Color { r, g, b, a });
                    }
                }
            }
        }
        out
    }

    /// **The decoding and encoding are the canvas's.** A canvas filled with a
    /// colour holds the bytes [`encode`] writes, and a canvas's pixel reads
    /// back as [`decode`] reads its bytes, in every format.
    #[test]
    fn the_decoding_and_encoding_are_the_canvass() {
        for format in FORMATS {
            for color in colours_over_the_cube() {
                let canvas = Canvas::new(1, 1, format, color);
                let (bytes, count) = encode(format, color);
                assert_eq!(
                    &canvas.data[..count],
                    &bytes[..count],
                    "{format:?}: {color:?} encoded"
                );
                assert_eq!(
                    decode(format, &canvas.data),
                    canvas.pixel(0, 0),
                    "{format:?}: {color:?} decoded"
                );
            }
        }
    }

    /// **Plates are not a picture**: every map leaves a plates buffer as it
    /// was and answers `false`, and every reduction, a scale and a subsample
    /// answer `None`, with no spot, with some and at the cap — its spot
    /// channels are tints of colorants whose colours the bytes do not carry —
    /// and a grey is tinted into no plates. Its decoding and the encoding of
    /// its process half are still the canvas's.
    #[test]
    fn plates_are_not_a_picture() {
        for count in [0, 2, crate::canvas::MAX_SPOT_PLATES] {
            let spots = crate::canvas::Spots::new(count).expect("under the cap");
            let format = PixelFormat::Plates { spots };
            let layout = Layout {
                format,
                width: 2,
                height: 2,
                stride: 2 * format.components(),
                premultiplied: false,
            };
            let original: Vec<u8> = (0..4 * format.components())
                .map(|i| (i * 7) as u8)
                .collect();
            assert!(!layout.is_picture(original.len()), "{count} spots");
            let mut data = original.clone();
            assert!(!gamma(&layout, &mut data, 2.2));
            assert!(!invert(&layout, &mut data));
            assert!(!invert_luminance(&layout, &mut data));
            assert!(!tint(&layout, &mut data, Color::BLACK, Color::WHITE));
            assert!(!grayscale(&layout, &mut data));
            assert_eq!(data, original, "{count} spots: nothing mapped");
            assert_eq!(colour_count(&layout, &data, 10), None);
            assert_eq!(is_unicolour(&layout, &data), None);
            assert_eq!(is_monochrome(&layout, &data), None);
            assert_eq!(scale(&layout, &data, 4, 4), None, "{count} spots");
            assert_eq!(scale(&layout, &data, 2, 2), None, "{count} spots");
            assert_eq!(subsample(&layout, &data, 2, 2), None, "{count} spots");
            assert_eq!(subsample(&layout, &data, 1, 1), None, "{count} spots");
            let grey = Layout {
                format: PixelFormat::Gray8,
                width: 2,
                height: 2,
                stride: 2,
                premultiplied: false,
            };
            assert_eq!(
                tint_grey(
                    &grey,
                    &[0, 85, 170, 255],
                    Color::BLACK,
                    Color::WHITE,
                    format
                ),
                None,
                "{count} spots: no grey tinted into plates"
            );

            for color in [Color::WHITE, Color::rgb(10, 200, 90), Color::TRANSPARENT] {
                let canvas = Canvas::new(1, 1, format, color);
                let (bytes, process) = encode(format, color);
                assert_eq!(
                    &canvas.data[..process],
                    &bytes[..process],
                    "{count}: {color:?}"
                );
                assert_eq!(
                    decode(format, &canvas.data),
                    canvas.pixel(0, 0),
                    "{count}: {color:?}"
                );
            }
        }
    }

    /// Gamma's table is its closed form through the one `pow` every target
    /// shares, at exponents either side of one, and is refused for one that is
    /// not a finite positive number.
    #[test]
    fn gamma_s_table_is_its_closed_form() {
        for g in [0.45, 0.5, 1.0, 1.8, 2.0, 2.2, 3.0] {
            let table = gamma_table(g).expect("a positive exponent");
            for v in 0..=255u8 {
                let want = (255.0 * tinker_pdf_math::pow(f64::from(v) / 255.0, g) + 0.5).floor();
                assert_eq!(f64::from(table[usize::from(v)]), want, "g {g}, v {v}");
            }
            assert_eq!(
                (table[0], table[255]),
                (0, 255),
                "black and white are fixed"
            );
        }
        let identity = gamma_table(1.0).expect("one");
        assert!(identity
            .iter()
            .enumerate()
            .all(|(v, &t)| usize::from(t) == v));
        for g in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(gamma_table(g), None, "{g} is no exponent");
        }
    }

    /// A buffer is a picture only with a size, a stride that holds a row and
    /// every row inside it, and every operation refuses one that is not —
    /// changing nothing, answering `None`.
    #[test]
    fn a_buffer_that_is_not_a_picture_is_refused_whole() {
        let layout = |width, height, stride| Layout {
            format: PixelFormat::Rgb8,
            width,
            height,
            stride,
            premultiplied: false,
        };
        assert!(layout(2, 2, 6).is_picture(12));
        assert!(
            layout(2, 2, 8).is_picture(14),
            "the last row needs no padding"
        );
        assert!(!layout(2, 2, 8).is_picture(13), "the last row is cut");
        assert!(
            !layout(2, 2, 5).is_picture(100),
            "a stride narrower than a row"
        );
        assert!(!layout(0, 2, 0).is_picture(100), "no width");
        assert!(!layout(2, 0, 6).is_picture(100), "no height");
        assert!(!layout(u32::MAX, 2, usize::MAX).is_picture(usize::MAX));
        let short = layout(2, 2, 6);
        let mut data = vec![7u8; 11];
        let before = data.clone();
        assert!(!invert(&short, &mut data));
        assert!(!gamma(&short, &mut data, 2.0));
        assert!(!invert_luminance(&short, &mut data));
        assert!(!tint(&short, &mut data, Color::BLACK, Color::WHITE));
        assert!(!grayscale(&short, &mut data));
        assert_eq!(data, before, "nothing of a short buffer was written");
        assert_eq!(colour_count(&short, &data, 10), None);
        assert_eq!(is_unicolour(&short, &data), None);
        assert_eq!(is_monochrome(&short, &data), None);
    }

    /// The straightening and premultiplying the maps wrap themselves in are
    /// the facade's: an opaque pixel is untouched, a transparent one stays
    /// zero, and an impossible component clamps.
    #[test]
    fn premultiplied_colour_is_mapped_straight() {
        assert_eq!(straighten(100, 255), 100);
        assert_eq!(straighten(50, 0), 0);
        assert_eq!(straighten(200, 100), 255, "c > a clamps");
        assert_eq!(straighten(64, 128), 128);
        assert_eq!(premultiply(128, 128), 64);
        assert_eq!(premultiply(255, 0), 0);
        let layout = Layout {
            format: PixelFormat::Rgba8,
            width: 2,
            height: 1,
            stride: 8,
            premultiplied: true,
        };
        // An opaque pixel and one at half alpha holding half-dark grey.
        let mut data = vec![10, 20, 30, 255, 64, 64, 64, 128];
        assert!(invert(&layout, &mut data));
        assert_eq!(
            &data[..4],
            &[245, 235, 225, 255],
            "opaque: the straight map"
        );
        // Straight 128 inverted is 127, premultiplied by 128 is 64.
        assert_eq!(&data[4..], &[64, 64, 64, 128]);
    }

    /// The counting reductions stop where they say: the count at its limit,
    /// the unicolour test at the first pixel that differs.
    #[test]
    fn the_counts_stop_at_their_limit() {
        let layout = Layout {
            format: PixelFormat::Gray8,
            width: 256,
            height: 1,
            stride: 256,
            premultiplied: false,
        };
        let data: Vec<u8> = (0..=255).collect();
        assert_eq!(colour_count(&layout, &data, 0), Some(0));
        assert_eq!(colour_count(&layout, &data, 10), Some(10));
        assert_eq!(colour_count(&layout, &data, 256), Some(256));
        assert_eq!(colour_count(&layout, &data, 1_000), Some(256));
        assert_eq!(is_unicolour(&layout, &data), Some(false));
        let flat = vec![9u8; 256];
        assert_eq!(colour_count(&layout, &flat, 1_000), Some(1));
        assert_eq!(is_unicolour(&layout, &flat), Some(true));
        assert_eq!(is_monochrome(&layout, &flat), Some(false));
        let bilevel: Vec<u8> = (0..256).map(|x| if x % 3 == 0 { 0 } else { 255 }).collect();
        assert_eq!(is_monochrome(&layout, &bilevel), Some(true));
    }

    /// Ink is black by its light: all four inks at 255 is black, and so is
    /// `K` alone; a translucent black is not monochrome.
    #[test]
    fn ink_is_black_by_the_light_it_leaves() {
        let layout = Layout {
            format: PixelFormat::CmykA8,
            width: 3,
            height: 1,
            stride: 15,
            premultiplied: false,
        };
        let data = [
            255, 255, 255, 255, 255, //
            0, 0, 0, 255, 255, //
            0, 0, 0, 0, 255,
        ];
        assert_eq!(is_monochrome(&layout, &data), Some(true));
        let mut translucent = data;
        translucent[14] = 254;
        assert_eq!(is_monochrome(&layout, &translucent), Some(false));
    }

    /// A grey picture tinted into each format is the ramp's colour as a canvas
    /// of that format is filled with it, opaque: black at `dark`, white at
    /// `light`, a grey between; its padding is not read, and a buffer that is
    /// not a grey picture is refused.
    #[test]
    fn a_grey_tinted_into_a_format_is_the_ramp_filled_opaque() {
        let dark = Color::rgb(10, 40, 200);
        let light = Color::rgb(250, 240, 120);
        let grey = Layout {
            format: PixelFormat::Gray8,
            width: 3,
            height: 2,
            stride: 4,
            premultiplied: false,
        };
        let data = [0u8, 255, 100, 7, 255, 0, 200, 9];
        for format in FORMATS {
            let (layout, out) =
                tint_grey(&grey, &data, dark, light, format).expect("a grey picture");
            assert_eq!(
                (layout.width, layout.height, layout.stride, layout.format),
                (3, 2, 3 * format.components(), format)
            );
            assert!(!layout.premultiplied);
            let values = [0u8, 255, 100, 255, 0, 200];
            for (pixel, &v) in out.chunks_exact(format.components()).zip(&values) {
                let ramped = Color::rgb(
                    ramp(dark.r, light.r, v),
                    ramp(dark.g, light.g, v),
                    ramp(dark.b, light.b, v),
                );
                let canvas = Canvas::new(1, 1, format, ramped);
                assert_eq!(pixel, &canvas.data[..], "{format:?}, grey {v}");
            }
            assert_eq!(
                &out[..colours(format)],
                &encode(format, dark).0[..colours(format)]
            );
        }
        let not_grey = Layout {
            format: PixelFormat::GrayA8,
            ..grey
        };
        assert_eq!(
            tint_grey(&not_grey, &data, dark, light, PixelFormat::Rgb8),
            None
        );
        assert_eq!(
            tint_grey(&grey, &data[..6], dark, light, PixelFormat::Rgb8),
            None,
            "the last row is cut"
        );
    }

    /// A packed layout of `format`, `width` by `height`.
    fn packed_layout(format: PixelFormat, width: u32, height: u32) -> Layout {
        Layout {
            format,
            width,
            height,
            stride: width as usize * format.components(),
            premultiplied: false,
        }
    }

    /// **A scale is the area average of what each pixel covers**, worked by
    /// hand: two samples into one, three into two — two thirds of one sample
    /// and one third of the next, and the other way round — and two out to
    /// three, the middle pixel half of each.
    #[test]
    fn a_scale_is_the_area_average_of_what_each_pixel_covers() {
        let grey = |width| packed_layout(PixelFormat::Gray8, width, 1);
        // (10 + 21) / 2 is 15.5, which rounds up.
        let (layout, data) = scale(&grey(2), &[10, 21], 1, 1).expect("a picture");
        assert_eq!((layout.width, layout.height, layout.stride), (1, 1, 1));
        assert_eq!(data, [16]);
        // [0, 3) in halves of a sample: 2/3 of the first and 1/3 of the
        // second, then 1/3 of the second and 2/3 of the third.
        let (_, data) = scale(&grey(3), &[0, 30, 90], 2, 1).expect("a picture");
        assert_eq!(data, [10, 70]);
        // Up: the outer pixels inside one sample each, the middle one across
        // the boundary, half of each.
        let (_, data) = scale(&grey(2), &[0, 90], 3, 1).expect("a picture");
        assert_eq!(data, [0, 45, 90]);
        // Down one axis and up the other.
        let layout = packed_layout(PixelFormat::Gray8, 2, 1);
        let (out, data) = scale(&layout, &[0, 200], 1, 3).expect("a picture");
        assert_eq!((out.width, out.height), (1, 3));
        assert_eq!(data, [100, 100, 100]);
    }

    /// Ink is averaged as two groups of the sampler's three channels, so the
    /// black ink in the second group takes the same weights as the rest; and
    /// a format without alpha is averaged as it is.
    #[test]
    fn every_channel_of_every_format_takes_the_same_weights() {
        let ink = packed_layout(PixelFormat::CmykA8, 2, 1);
        let data = [10, 20, 30, 40, 255, 50, 60, 70, 81, 255];
        let (_, out) = scale(&ink, &data, 1, 1).expect("a picture");
        assert_eq!(out, [30, 40, 50, 61, 255], "(40 + 81) / 2 rounds up");
        let rgb = packed_layout(PixelFormat::Rgb8, 2, 1);
        let (_, out) = scale(&rgb, &[0, 100, 255, 255, 101, 0], 1, 1).expect("a picture");
        assert_eq!(out, [128, 101, 128]);
        let lab = packed_layout(PixelFormat::LabA8, 2, 1);
        let (_, out) = scale(&lab, &[0, 128, 255, 255, 100, 128, 0, 255], 1, 1).expect("a picture");
        assert_eq!(out, [50, 128, 128, 255]);
    }

    /// Colour is averaged premultiplied: a transparent white beside an opaque
    /// black averages to a half-transparent black, not to grey — straight,
    /// and the same pair stored premultiplied.
    #[test]
    fn a_transparent_sample_s_colour_carries_no_weight() {
        let straight = packed_layout(PixelFormat::GrayA8, 2, 1);
        let (out, data) = scale(&straight, &[255, 0, 0, 255], 1, 1).expect("a picture");
        assert!(!out.premultiplied);
        assert_eq!(data, [0, 128], "black at half alpha");
        let premultiplied = Layout {
            premultiplied: true,
            ..straight
        };
        let (out, data) = scale(&premultiplied, &[0, 0, 0, 255], 1, 1).expect("a picture");
        assert!(out.premultiplied);
        assert_eq!(data, [0, 128]);
        // A half-alpha grey and an opaque white, straight: premultiplied to
        // 50 and 255, averaged to 153 over an alpha of 192, straightened.
        let (_, data) = scale(&straight, &[100, 128, 255, 255], 1, 1).expect("a picture");
        let alpha = (128u32 + 255).div_ceil(2);
        let colour = (50u32 + 255).div_ceil(2);
        assert_eq!(
            data,
            [((colour * 255 + alpha / 2) / alpha) as u8, alpha as u8]
        );
    }

    /// A scale to the bitmap's own size is its bytes, padding and all, and a
    /// scale with no size or of a buffer that is not a picture is refused.
    #[test]
    fn a_scale_to_its_own_size_is_its_bytes_and_nothing_is_refused_partly() {
        let padded = Layout {
            stride: 5,
            ..packed_layout(PixelFormat::Gray8, 3, 2)
        };
        let data = [1, 2, 3, 99, 98, 4, 5, 6, 97, 96];
        let (layout, same) = scale(&padded, &data, 3, 2).expect("a picture");
        assert_eq!(layout, padded);
        assert_eq!(same, data);
        assert_eq!(scale(&padded, &data, 0, 2), None);
        assert_eq!(scale(&padded, &data, 2, 0), None);
        assert_eq!(
            scale(&padded, &data[..7], 1, 1),
            None,
            "the last row is cut"
        );
        // A padded source scales as its packed twin does: padding is not read.
        let packed = packed_layout(PixelFormat::Gray8, 3, 2);
        assert_eq!(
            scale(&padded, &data, 2, 3).map(|(_, data)| data),
            scale(&packed, &[1, 2, 3, 4, 5, 6], 2, 3).map(|(_, data)| data)
        );
    }

    /// Subsample keeps the first sample of each block, every byte as stored,
    /// over a result `ceil(W / x)` by `ceil(H / y)`; a factor of one on both
    /// axes is the bitmap, a factor of zero no picture.
    #[test]
    fn a_subsample_keeps_the_first_sample_of_each_block() {
        let layout = packed_layout(PixelFormat::Gray8, 5, 3);
        let data: Vec<u8> = (0..15).collect();
        let (out, kept) = subsample(&layout, &data, 2, 2).expect("a picture");
        assert_eq!((out.width, out.height, out.stride), (3, 2, 3));
        assert_eq!(kept, [0, 2, 4, 10, 12, 14]);
        let (out, kept) = subsample(&layout, &data, 9, 9).expect("a picture");
        assert_eq!((out.width, out.height), (1, 1));
        assert_eq!(kept, [0]);
        let (out, kept) = subsample(&layout, &data, 1, 3).expect("a picture");
        assert_eq!((out.width, out.height), (5, 1));
        assert_eq!(kept, [0, 1, 2, 3, 4]);
        assert_eq!(
            subsample(&layout, &data, 1, 1),
            Some((layout, data.clone()))
        );
        assert_eq!(subsample(&layout, &data, 0, 1), None);
        assert_eq!(subsample(&layout, &data, 1, 0), None);
        assert_eq!(subsample(&layout, &data[..14], 2, 2), None);
        // Every byte as stored: a premultiplied pixel's colour and alpha.
        let rgba = Layout {
            premultiplied: true,
            ..packed_layout(PixelFormat::Rgba8, 2, 1)
        };
        let (out, kept) = subsample(&rgba, &[9, 8, 7, 10, 1, 2, 3, 4], 2, 1).expect("a picture");
        assert!(out.premultiplied);
        assert_eq!(kept, [9, 8, 7, 10]);
    }

    /// **A conversion is the canvas's own extract**: over a row of pixels of
    /// every byte pattern in each format, straight, every pair of formats
    /// converts to the bytes [`Canvas::extract`] copies the same canvas into,
    /// a same-format copy among them.
    #[test]
    fn a_conversion_is_the_canvas_s_extract() {
        let width = 97u32;
        for from in FORMATS {
            let mut canvas = Canvas::new(width, 1, from, Color::TRANSPARENT);
            for (i, byte) in canvas.data.iter_mut().enumerate() {
                *byte = ((i * 151 + i / 7 * 29 + 13) % 256) as u8;
            }
            let layout = packed_layout(from, width, 1);
            for to in FORMATS {
                let (out, data) = convert(&layout, &canvas.data, to, false).expect("a picture");
                assert_eq!(
                    (out.format, out.width, out.height, out.premultiplied),
                    (to, width, 1, false),
                    "{from:?} to {to:?}"
                );
                let extracted = canvas.extract((0, 0), width, 1, to);
                assert_eq!(data, extracted.data, "{from:?} to {to:?}");
            }
        }
    }

    /// Conversion worked by hand: a grey is luma, a premultiplied pixel is
    /// straightened and its alpha dropped where the target has none, a format
    /// without alpha gains an opaque one, light black is black ink alone, a
    /// rich black reads as black light, and a blue-first pixel is reordered.
    #[test]
    fn a_conversion_worked_by_hand() {
        let rgb = packed_layout(PixelFormat::Rgb8, 2, 1);
        let (_, grey) =
            convert(&rgb, &[255, 0, 0, 10, 20, 30], PixelFormat::Gray8, false).expect("a picture");
        // (299 · 255 + 500) / 1000 is 76; (2990 + 11740 + 3420 + 500) / 1000 is 18.
        assert_eq!(grey, [76, 18]);
        let (_, rgba) =
            convert(&rgb, &[255, 0, 0, 10, 20, 30], PixelFormat::Rgba8, false).expect("a picture");
        assert_eq!(rgba, [255, 0, 0, 255, 10, 20, 30, 255]);
        let (_, ink) = convert(&rgb, &[0, 0, 0, 255, 255, 255], PixelFormat::CmykA8, false)
            .expect("a picture");
        assert_eq!(ink, [0, 0, 0, 255, 255, 0, 0, 0, 0, 255]);
        let (_, bgr) =
            convert(&rgb, &[1, 2, 3, 4, 5, 6], PixelFormat::Bgr8, false).expect("a picture");
        assert_eq!(bgr, [3, 2, 1, 6, 5, 4]);

        let premultiplied = Layout {
            premultiplied: true,
            ..packed_layout(PixelFormat::Rgba8, 2, 1)
        };
        // Half-alpha red stored as (128, 0, 0, 128) is straight red; nothing
        // painted stays nothing.
        let (out, light) = convert(
            &premultiplied,
            &[128, 0, 0, 128, 0, 0, 0, 0],
            PixelFormat::Rgb8,
            false,
        )
        .expect("a picture");
        assert!(!out.premultiplied);
        assert_eq!(light, [255, 0, 0, 0, 0, 0]);
        // Straight again, premultiplied into grey and alpha: luma of red is
        // 76, times 128 / 255 is 38.
        let (out, grey) = convert(
            &premultiplied,
            &[128, 0, 0, 128, 0, 0, 0, 0],
            PixelFormat::GrayA8,
            true,
        )
        .expect("a picture");
        assert!(out.premultiplied);
        assert_eq!(grey, [38, 128, 0, 0]);

        let rich = packed_layout(PixelFormat::CmykA8, 1, 1);
        let (_, black) = convert(&rich, &[255, 255, 255, 255, 200], PixelFormat::Rgba8, false)
            .expect("a picture");
        assert_eq!(black, [0, 0, 0, 200]);
        // Ink to itself premultiplied keeps all four inks: no trip through
        // light, which would leave black ink alone.
        let (out, kept) = convert(&rich, &[255, 255, 255, 255, 128], PixelFormat::CmykA8, true)
            .expect("a picture");
        assert!(out.premultiplied);
        assert_eq!(kept, [128, 128, 128, 128, 128]);
    }

    /// A format converted to itself, premultiplied as it already is, is its
    /// bytes, stride and padding included; a format without alpha is never
    /// premultiplied, whatever its flag says; plates and a buffer that is not
    /// a picture are refused.
    #[test]
    fn a_format_to_itself_is_its_bytes_and_plates_are_refused() {
        let padded = Layout {
            stride: 5,
            ..packed_layout(PixelFormat::Gray8, 3, 2)
        };
        let data = [1, 2, 3, 99, 98, 4, 5, 6, 97, 96];
        assert_eq!(
            convert(&padded, &data, PixelFormat::Gray8, false),
            Some((padded, data.to_vec()))
        );
        assert_eq!(
            convert(&padded, &data, PixelFormat::Gray8, true),
            Some((padded, data.to_vec())),
            "grey has no alpha to be premultiplied by"
        );
        let flagged = Layout {
            premultiplied: true,
            ..packed_layout(PixelFormat::Rgb8, 1, 1)
        };
        let (out, same) =
            convert(&flagged, &[10, 20, 30], PixelFormat::Rgb8, false).expect("a picture");
        assert!(!out.premultiplied, "a flag without alpha means nothing");
        assert_eq!(same, [10, 20, 30]);
        assert_eq!(
            convert(&padded, &data, PixelFormat::Rgb8, false).map(|(layout, _)| layout.stride),
            Some(9),
            "a conversion's rows are packed"
        );
        assert_eq!(convert(&padded, &data[..7], PixelFormat::Rgb8, false), None);
        let plates = PixelFormat::Plates {
            spots: crate::canvas::Spots::new(2).expect("under the cap"),
        };
        assert_eq!(convert(&padded, &data, plates, false), None);
        let from_plates = packed_layout(plates, 1, 1);
        assert_eq!(
            convert(&from_plates, &[0; 7], PixelFormat::Rgb8, false),
            None
        );
    }
}
