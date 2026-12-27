//! The toolbox at sixteen bits a component (`docs/design/bitmap-toolbox.md`,
//! "At sixteen bits"): each form of the parent module over the whole of every
//! sample, by **twin arithmetic** (`docs/design/sixteen-bit.md`). The 8-bit
//! form answers for the top bytes, by its own function, called rather than
//! transcribed; the same formula answers over `0..=65 535`; and the second is
//! held into the interval of the first. So the top byte of every sample of a
//! result is the byte that the 8-bit bitmap's result has in its place, and
//! the low byte refines it.

use super::{
    colours, decode, each_pixel, each_pixel_mut, encode, gamma_pixel, on_ramp, turned, zeroed,
    Layout,
};
use crate::canvas::{
    encode16_in, hold, luma16, mul16, pixel16_of, sample, set_sample, widen, Color, Color16,
    PixelFormat,
};
use crate::image::{resample_wide, ImageSource, WideSamples};

/// The most components that a picture's pixel has: four inks and an alpha.
pub(super) const MOST: usize = 5;

/// A pixel at both depths: its samples, and the pixel of the 8-bit bitmap that
/// they refine, which is their top bytes.
#[derive(Clone, Copy, Debug, Default)]
struct Twin {
    samples: [u32; MOST],
    bytes: [u8; MOST],
}

impl Twin {
    /// The first `count` samples of `pixel`.
    fn read(pixel: &[u8], count: usize) -> Twin {
        let mut twin = Twin::default();
        let slots = twin.samples.iter_mut().zip(&mut twin.bytes);
        for (i, (value, byte)) in slots.enumerate().take(count) {
            *value = sample(pixel, i);
            *byte = (*value >> 8) as u8;
        }
        twin
    }

    /// Writes its first `count` samples over those of `pixel`.
    fn write(&self, pixel: &mut [u8], count: usize) {
        for (i, value) in self.samples.iter().enumerate().take(count) {
            set_sample(pixel, i, *value);
        }
    }

    /// Component `i` at both depths; nothing past the last.
    fn at(&self, i: usize) -> (u32, u8) {
        let value = self.samples.get(i).copied().unwrap_or(0);
        (value, self.bytes.get(i).copied().unwrap_or(0))
    }

    /// Makes component `i` `byte` at eight bits, and at sixteen `value` held to
    /// that.
    fn set(&mut self, i: usize, value: u32, byte: u8) {
        if let (Some(slot), Some(own)) = (self.samples.get_mut(i), self.bytes.get_mut(i)) {
            *slot = hold(value, byte);
            *own = byte;
        }
    }

    /// Makes each of the first `count` components what `wide` makes of its
    /// sample, held to what `narrow` makes of its byte.
    fn each(&mut self, count: usize, wide: impl Fn(u32) -> u32, narrow: impl Fn(u8) -> u8) {
        for i in 0..count {
            let (value, byte) = self.at(i);
            self.set(i, wide(value), narrow(byte));
        }
    }

    /// Divides its colour, `colours` components, by the alpha after it:
    /// `round(c * 65 535 / a)`, clamped to 65 535, and 0 where the alpha is.
    fn straighten(&mut self, colours: usize) {
        let (a, alpha) = self.at(colours);
        let a = u64::from(a);
        let wide = |c: u32| {
            (u64::from(c) * 65_535 + a / 2)
                .checked_div(a)
                .map_or(0, |v| v.min(65_535)) as u32
        };
        self.each(colours, wide, |c| super::straighten(c, alpha));
    }

    /// Multiplies its colour, `colours` components, by the alpha after it.
    fn premultiply(&mut self, colours: usize) {
        let (a, alpha) = self.at(colours);
        self.each(colours, |s| mul16(s, a), |s| super::premultiply(s, alpha));
    }

    /// Its light and its alpha, as a canvas of `format`, a format of bytes,
    /// reads them at both depths.
    fn colour(&self, format: PixelFormat) -> Option<(Color16, Color)> {
        let count = format.components();
        let (samples, bytes) = (self.samples.get(..count)?, self.bytes.get(..count)?);
        Some((pixel16_of(format, samples, bytes)?, decode(format, bytes)?))
    }

    /// Writes `light` over its colour, as a canvas of `format`, a format of
    /// bytes, is filled with it at both depths, `byte` at eight bits.
    fn fill(&mut self, format: PixelFormat, light: Color16, byte: Color) {
        let samples = encode16_in(format, light, byte, None);
        let (bytes, count) = encode(format, byte);
        for (i, (value, byte)) in samples.into_iter().zip(bytes).enumerate().take(count) {
            self.set(i, value, byte);
        }
    }
}

/// [`super::map_straight`] at sixteen bits.
fn map_straight(layout: &Layout, data: &mut [u8], mut f: impl FnMut(&mut Twin)) -> bool {
    let format = layout.format;
    let (components, colours) = (format.components(), colours(format));
    let premultiplied = layout.premultiplied();
    each_pixel_mut(layout, data, |pixel| {
        let mut twin = Twin::read(pixel, components);
        if premultiplied {
            twin.straighten(colours);
        }
        f(&mut twin);
        if premultiplied {
            twin.premultiply(colours);
        }
        // The colour alone: the alpha is the format's, and stays.
        twin.write(pixel, colours);
    })
}

/// [`super::gamma_table`] at sixteen bits: `floor(65 535 * pow(S / 65 535,
/// gamma) + 0.5)` for each sample `S`, held to the entry of its top byte.
fn gamma_table(gamma: f64, bytes: &[u8; 256]) -> Vec<u16> {
    let entry = |v: u16| {
        let x = 65_535.0 * tinker_pdf_math::pow(f64::from(v) / 65_535.0, gamma) + 0.5;
        // In 0..=65 535 as the 8-bit table's are in 0..=255, and clamped as
        // they are.
        let value = x.floor().clamp(0.0, 65_535.0) as u32;
        hold(value, bytes[usize::from(v >> 8)]) as u16
    };
    (0..=u16::MAX).map(entry).collect()
}

/// [`super::gamma`] at sixteen bits, through a table of 65 536 entries made
/// once a call.
pub(super) fn gamma(layout: &Layout, data: &mut [u8], gamma: f64) -> bool {
    let bytes = super::gamma_table(gamma).filter(|_| layout.is_picture(data.len()));
    let Some(bytes) = bytes else {
        return false;
    };
    let table = gamma_table(gamma, &bytes);
    let tone = |v: u32| table.get(v as usize).map_or(v, |v| u32::from(*v));
    let format = layout.format.narrow();
    let is_ink = format == PixelFormat::CmykA8;
    let tones = match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::LabA8 => 1,
        _ => colours(format),
    };
    map_straight(layout, data, |pixel| {
        let mut after = pixel.bytes;
        gamma_pixel(format, &mut after, &bytes);
        for (i, byte) in after.into_iter().enumerate().take(tones) {
            let (value, _) = pixel.at(i);
            // An ink is the light it takes away.
            let value = match is_ink {
                true => 65_535 - tone(65_535 - value),
                false => tone(value),
            };
            pixel.set(i, value, byte);
        }
    })
}

/// [`super::invert`] at sixteen bits: every colour sample `S` becomes
/// `65 535 - S`, whose top byte is `255 - v` of its own.
pub(super) fn invert(layout: &Layout, data: &mut [u8]) -> bool {
    let colours = colours(layout.format);
    map_straight(layout, data, |pixel| {
        pixel.each(colours, |v| 65_535 - v, |v| 255 - v);
    })
}

/// A light's lightness at both depths.
fn lightness(light: Color16, byte: Color) -> (u32, u8) {
    let y = byte.luma();
    (luma16(light, y), y)
}

/// [`super::invert_luminance`] at sixteen bits: each component `C` of a light
/// becomes `clamp(C + 65 535 - 2Y, 0, 65 535)`.
pub(super) fn invert_luminance(layout: &Layout, data: &mut [u8]) -> bool {
    let format = layout.format.narrow();
    map_straight(layout, data, |pixel| match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 | PixelFormat::LabA8 => {
            pixel.each(1, |v| 65_535 - v, |v| 255 - v);
        }
        _ => {
            let Some((light, byte)) = pixel.colour(format) else {
                return;
            };
            let (y, _) = lightness(light, byte);
            let after = turned(byte);
            let turn = |c: u16, byte: u8| {
                let value = i64::from(c) + 65_535 - 2 * i64::from(y);
                hold(value.clamp(0, 65_535) as u32, byte) as u16
            };
            let light = Color16 {
                r: turn(light.r, after.r),
                g: turn(light.g, after.g),
                b: turn(light.b, after.b),
                a: light.a,
            };
            pixel.fill(format, light, after);
        }
    })
}

/// [`super::on_ramp`] at sixteen bits, each channel `(dark * (65 535 - Y) +
/// light * Y + 32 767) / 65 535` of the ends widened, held to `byte`, what the
/// ramp of bytes has at the top byte of `y`. Opaque.
fn on_ramp16(dark: Color, light: Color, y: u32, byte: Color) -> Color16 {
    let channel = |dark: u8, light: u8, byte: u8| {
        let (dark, light) = (u64::from(widen(dark)), u64::from(widen(light)));
        let y = u64::from(y.min(65_535));
        let value = (dark * (65_535 - y) + light * y + 32_767) / 65_535;
        hold(value as u32, byte) as u16
    };
    Color16 {
        r: channel(dark.r, light.r, byte.r),
        g: channel(dark.g, light.g, byte.g),
        b: channel(dark.b, light.b, byte.b),
        a: 65_535,
    }
}

/// [`super::tint`] at sixteen bits, the ends of the ramp widened.
pub(super) fn tint(layout: &Layout, data: &mut [u8], dark: Color, light: Color) -> bool {
    let format = layout.format.narrow();
    map_straight(layout, data, |pixel| {
        let Some((own, byte)) = pixel.colour(format) else {
            return;
        };
        let (y, today) = lightness(own, byte);
        let after = on_ramp(dark, light, today);
        pixel.fill(format, on_ramp16(dark, light, y, after), after);
    })
}

/// The pixel of `format`, a 16-bit one, that [`super::tint_grey`] makes of the
/// grey `v`, whose sample is `v` widened: its bytes, and nothing past them.
pub(super) fn tinted_grey(format: PixelFormat, dark: Color, light: Color, v: u8) -> [u8; 2 * MOST] {
    let narrow = format.narrow();
    let after = on_ramp(dark, light, v);
    let mut twin = Twin::default();
    let ramp = on_ramp16(dark, light, u32::from(widen(v)), after);
    twin.fill(narrow, ramp, after);
    if narrow.has_alpha() {
        twin.set(colours(narrow), 65_535, 255);
    }
    let mut pixel = [0; 2 * MOST];
    twin.write(&mut pixel, narrow.components());
    pixel
}

/// [`super::grayscale`] at sixteen bits. Lab's encoded zero is 128 of 255 and
/// so 32 896 of 65 535, the byte widened.
pub(super) fn grayscale(layout: &Layout, data: &mut [u8]) -> bool {
    let format = layout.format.narrow();
    map_straight(layout, data, |pixel| match format {
        PixelFormat::Gray8 | PixelFormat::GrayA8 => {}
        PixelFormat::LabA8 => {
            for i in 1..3 {
                pixel.set(i, u32::from(widen(128)), 128);
            }
        }
        _ => {
            let Some((light, byte)) = pixel.colour(format) else {
                return;
            };
            let (y, today) = lightness(light, byte);
            let grey = Color16 {
                r: y as u16,
                g: y as u16,
                b: y as u16,
                a: light.a,
            };
            pixel.fill(format, grey, Color::rgb(today, today, today));
        }
    })
}

/// Whether a pixel of `format`, a 16-bit one, is opaque black or opaque white
/// to the last bit of every sample.
pub(super) fn is_black_or_white(format: PixelFormat, pixel: &[u8]) -> bool {
    let twin = Twin::read(pixel, format.components());
    twin.colour(format.narrow()).is_some_and(|(light, _)| {
        light.a == 65_535
            && matches!(
                (light.r, light.g, light.b),
                (0, 0, 0) | (65_535, 65_535, 65_535)
            )
    })
}

/// [`super::scale`] at sixteen bits, of a picture that is to have another
/// size: the same groups of three channels through the sampler's area filter
/// at both depths ([`resample_wide`]), premultiplied for the average and
/// straightened after it where the bitmap is straight.
pub(super) fn scale(
    layout: &Layout,
    data: &[u8],
    width: u32,
    height: u32,
) -> Option<(Layout, Vec<u8>)> {
    let format = layout.format;
    let (components, colours) = (format.components(), colours(format));
    let has_alpha = format.has_alpha();
    // Colour that is to be multiplied by its alpha first, and divided after.
    let is_straight = has_alpha && !layout.premultiplied();
    let pixel_bytes = format.pixel_bytes();
    let stride = (width as usize).checked_mul(pixel_bytes)?;
    let mut out = zeroed(stride.checked_mul(height as usize)?)?;

    let count = (layout.width as usize).checked_mul(layout.height as usize)?;
    let mut groups: Vec<(Vec<u8>, Vec<u16>)> = Vec::new();
    for _ in 0..colours.div_ceil(3) {
        let len = count.checked_mul(3)?;
        groups.push((zeroed(len)?, zeroed(len)?));
    }
    let len = if has_alpha { count } else { 0 };
    let mut alphas: (Vec<u8>, Vec<u16>) = (zeroed(len)?, zeroed(len)?);
    let mut index = 0usize;
    each_pixel(layout, data, |pixel| {
        let mut twin = Twin::read(pixel, components);
        if is_straight {
            twin.premultiply(colours);
        }
        for c in 0..colours {
            let (value, byte) = twin.at(c);
            let Some((bytes, samples)) = groups.get_mut(c / 3) else {
                continue;
            };
            let at = index * 3 + c % 3;
            if let (Some(own), Some(slot)) = (bytes.get_mut(at), samples.get_mut(at)) {
                (*own, *slot) = (byte, value as u16);
            }
        }
        let (value, byte) = twin.at(colours);
        if let (Some(own), Some(slot)) = (alphas.0.get_mut(index), alphas.1.get_mut(index)) {
            (*own, *slot) = (byte, value as u16);
        }
        index += 1;
        true
    });

    for (group, (bytes, samples)) in groups.iter().enumerate() {
        let source = ImageSource {
            wide: Some(WideSamples {
                rgb: samples,
                alpha: &alphas.1,
            }),
            width: layout.width,
            height: layout.height,
            rgb: bytes,
            alpha: &alphas.0,
            two_colour: None,
            window: None,
        };
        let first = group * 3;
        let count = (colours - first).min(3);
        let drawn = resample_wide(&source, width, height, |x, y, [r, g, b, a]| {
            let at = y as usize * stride + x as usize * pixel_bytes;
            let Some(pixel) = out.get_mut(at..at + pixel_bytes) else {
                return;
            };
            for (i, value) in [r, g, b].into_iter().enumerate().take(count) {
                set_sample(pixel, first + i, value);
            }
            if has_alpha {
                set_sample(pixel, colours, a);
            }
        });
        if !drawn {
            return None;
        }
    }

    if is_straight {
        for pixel in out.chunks_exact_mut(pixel_bytes) {
            let mut twin = Twin::read(pixel, components);
            twin.straighten(colours);
            twin.write(pixel, colours);
        }
    }
    let layout = Layout {
        width,
        height,
        stride,
        ..*layout
    };
    Some((layout, out))
}

/// The 8-bit picture that a 16-bit one's top bytes are, its rows packed.
fn narrowed(layout: &Layout, data: &[u8]) -> Option<(Layout, Vec<u8>)> {
    let format = layout.format.narrow();
    let stride = (layout.width as usize).checked_mul(format.components())?;
    let mut out = Vec::new();
    out.try_reserve_exact(stride.checked_mul(layout.height as usize)?)
        .ok()?;
    let is_picture = each_pixel(layout, data, |pixel| {
        out.extend(pixel.iter().step_by(2));
        true
    });
    let layout = Layout {
        format,
        stride,
        ..*layout
    };
    is_picture.then_some((layout, out))
}

/// An 8-bit picture's bytes, each widened, as a picture of the 16-bit format
/// of the same components, its rows packed.
fn widened(layout: &Layout, data: &[u8]) -> Option<(Layout, Vec<u8>)> {
    let format = layout.format.wide();
    let stride = (layout.width as usize).checked_mul(format.pixel_bytes())?;
    let mut out = Vec::new();
    out.try_reserve_exact(stride.checked_mul(layout.height as usize)?)
        .ok()?;
    let is_picture = each_pixel(layout, data, |pixel| {
        out.extend(pixel.iter().flat_map(|byte| widen(*byte).to_be_bytes()));
        true
    });
    let layout = Layout {
        format,
        stride,
        ..*layout
    };
    is_picture.then_some((layout, out))
}

/// [`super::convert`] of a picture where one of the two formats is of sixteen
/// bits. Into bytes it is the conversion of the top bytes, which the top bytes
/// of the conversion at sixteen bits are; out of bytes that of the bytes
/// widened.
pub(super) fn convert(
    layout: &Layout,
    data: &[u8],
    format: PixelFormat,
    premultiplied: bool,
) -> Option<(Layout, Vec<u8>)> {
    if !format.is_wide() {
        let (narrow, bytes) = narrowed(layout, data)?;
        return super::convert(&narrow, &bytes, format, premultiplied);
    }
    if !layout.format.is_wide() {
        let (wide, bytes) = widened(layout, data)?;
        return convert(&wide, &bytes, format, premultiplied);
    }
    let from = layout.premultiplied();
    let to = premultiplied && format.has_alpha();
    if format == layout.format && from == to {
        let layout = Layout {
            premultiplied: to,
            ..*layout
        };
        return Some((layout, data.to_vec()));
    }
    let (read, made) = (layout.format.narrow(), format.narrow());
    let pixel_bytes = format.pixel_bytes();
    let stride = (layout.width as usize).checked_mul(pixel_bytes)?;
    let mut out = zeroed(stride.checked_mul(layout.height as usize)?)?;
    let mut slots = out.chunks_exact_mut(pixel_bytes);
    each_pixel(layout, data, |pixel| {
        let mut twin = Twin::read(pixel, read.components());
        let (alpha, opacity) = match read.has_alpha() {
            true => twin.at(colours(read)),
            false => (65_535, 255),
        };
        if from {
            twin.straighten(colours(read));
        }
        if read != made {
            let Some((light, byte)) = twin.colour(read) else {
                return false;
            };
            twin = Twin::default();
            twin.fill(made, light, byte);
        }
        if made.has_alpha() {
            twin.set(colours(made), alpha, opacity);
        }
        if to {
            twin.premultiply(colours(made));
        }
        let slot = slots.next();
        slot.map(|slot| twin.write(slot, made.components()))
            .is_some()
    });
    let layout = Layout {
        format,
        width: layout.width,
        height: layout.height,
        stride,
        premultiplied: to,
    };
    Some((layout, out))
}

#[cfg(test)]
mod tests {
    use super::super::{
        colour_count, convert, gamma, gamma_table as gamma_bytes, invert, is_monochrome,
        is_unicolour, scale, subsample, tint_grey,
    };
    use super::*;
    use crate::canvas::Spots;

    const DARK: Color = Color::rgb(20, 40, 160);
    const LIGHT: Color = Color::rgb(250, 230, 200);

    /// A row of `width` pixels of `format`, packed.
    fn row(format: PixelFormat, width: u32) -> Layout {
        Layout {
            format,
            width,
            height: 1,
            stride: width as usize * format.pixel_bytes(),
            premultiplied: false,
        }
    }

    /// **A grey tinted into a 16-bit format is the ramp at sixteen bits**: its
    /// top bytes are the tint into bytes, in every format, and a light's
    /// samples the point of the ramp to the nearest of 65 535, held to that
    /// byte.
    #[test]
    fn a_grey_tinted_into_a_wide_format_refines_the_tint_into_bytes() {
        let greys: Vec<u8> = (0..=255).collect();
        let layout = row(PixelFormat::Gray8, 256);
        let tinted = |format| tint_grey(&layout, &greys, DARK, LIGHT, format).expect("a grey");
        for format in [
            PixelFormat::Gray16,
            PixelFormat::GrayA16,
            PixelFormat::Rgb16,
            PixelFormat::Rgba16,
            PixelFormat::CmykA16,
            PixelFormat::LabA16,
            PixelFormat::Bgr16,
            PixelFormat::Bgra16,
        ] {
            let (made, data) = tinted(format);
            assert!(made.is_picture(data.len()), "{format:?}");
            let top: Vec<u8> = data.iter().step_by(2).copied().collect();
            assert_eq!(top, tinted(format.narrow()).1, "{format:?}: the top bytes");
        }
        let (_, data) = tinted(PixelFormat::Rgba16);
        for (v, pixel) in data.chunks_exact(8).enumerate() {
            for (i, (dark, light)) in [(20, 250), (40, 230), (160, 200)].into_iter().enumerate() {
                let along = dark * (255 - v) + light * v;
                let byte = ((along + 127) / 255) as u8;
                let value = (2 * 257 * along + 255) / 510;
                assert_eq!(sample(pixel, i), hold(value as u32, byte), "{v}, {i}");
            }
            assert_eq!(sample(pixel, 3), 65_535, "opaque");
        }
    }

    /// Plates are no picture at sixteen bits either, and nothing is made one.
    #[test]
    fn wide_plates_are_not_a_picture() {
        let format = PixelFormat::Plates16 {
            spots: Spots::new(2).expect("under the cap"),
        };
        let layout = row(format, 2);
        let mut data = vec![7u8; layout.stride];
        assert!(!layout.is_picture(data.len()));
        assert!(!gamma(&layout, &mut data, 2.0) && !invert(&layout, &mut data));
        assert!(data.iter().all(|byte| *byte == 7), "as it was");
        assert_eq!(colour_count(&layout, &data, 9), None);
        assert_eq!(is_unicolour(&layout, &data), None);
        assert_eq!(is_monochrome(&layout, &data), None);
        assert_eq!(scale(&layout, &data, 1, 1), None);
        assert_eq!(subsample(&layout, &data, 2, 1), None);
        assert_eq!(convert(&layout, &data, PixelFormat::Rgb16, false), None);
        let light = row(PixelFormat::Rgb16, 2);
        assert_eq!(convert(&light, &[0; 12], format, false), None);
        let grey = row(PixelFormat::Gray8, 2);
        assert_eq!(tint_grey(&grey, &[0; 2], DARK, LIGHT, format), None);
    }

    /// Gamma's table at sixteen bits has the 8-bit table in its top bytes at
    /// exponents that no integer arithmetic checks, never falls, and leaves
    /// black and white where they are.
    #[test]
    fn a_wide_gamma_table_refines_the_table_of_bytes() {
        for exponent in [0.1, 1.0 / 2.2, 1.0, 1.8, 2.2, 10.0] {
            let bytes = gamma_bytes(exponent).expect("an exponent");
            let table = gamma_table(exponent, &bytes);
            assert_eq!(table.len(), 65_536);
            for (v, entry) in table.iter().enumerate() {
                assert_eq!((entry >> 8) as u8, bytes[v >> 8], "{exponent}: {v}");
            }
            assert!(table.windows(2).all(|pair| pair[0] <= pair[1]));
            assert_eq!((table[0], table[65_535]), (0, 65_535), "{exponent}");
            if exponent == 1.0 {
                assert!(table
                    .iter()
                    .enumerate()
                    .all(|(v, entry)| v == usize::from(*entry)));
            }
        }
    }
}
