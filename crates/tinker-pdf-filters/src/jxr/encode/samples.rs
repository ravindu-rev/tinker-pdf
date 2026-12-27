//! D.2 and D.3: a caller's raster into the components of the internal colour
//! format, extended to whole macroblocks.

use super::{JxrEncodeError, JxrSource};
use crate::jxr::colour::{channel_order, scaled_by, ALPHA_CHANNEL};

/// The source, once its buffer is known to hold it.
pub(super) struct Raster<'a> {
    source: &'a JxrSource<'a>,
    /// Bytes a sample and bytes a pixel.
    sample: usize,
    pixel: usize,
}

/// `side` made a multiple of 16 (6.2). [`Raster::new`] refuses one that 32 bits
/// do not hold.
fn extended(side: u32) -> usize {
    side.div_ceil(16) as usize * 16
}

impl<'a> Raster<'a> {
    /// # Errors
    /// [`JxrEncodeError`] where the source describes no picture.
    pub(super) fn new(source: &'a JxrSource<'a>) -> Result<Raster<'a>, JxrEncodeError> {
        let JxrSource {
            width,
            height,
            channels,
            bits_per_component,
            stride,
            data,
        } = *source;
        let room = |side: u32| (1..=u32::MAX - 15).contains(&side);
        if !room(width) || !room(height) {
            return Err(JxrEncodeError::BadDimensions { width, height });
        }
        if !matches!(bits_per_component, 8 | 16) {
            return Err(JxrEncodeError::BadDepth(bits_per_component));
        }
        let sample = usize::from(bits_per_component / 8);
        let pixel = sample * usize::from(channels.count());
        let row_bytes = u64::from(width) * pixel as u64;
        if (stride as u64) < row_bytes {
            return Err(JxrEncodeError::ShortStride { stride, row_bytes });
        }
        // The last row may end where its own pixels do.
        let need = (stride as u64)
            .checked_mul(u64::from(height) - 1)
            .and_then(|above| above.checked_add(row_bytes))
            .unwrap_or(u64::MAX);
        if (data.len() as u64) < need {
            let have = data.len();
            return Err(JxrEncodeError::ShortData { have, need });
        }
        // A column of single pixels is sixteen wide once it is extended, and a
        // component of that has to be one allocation of 32-bit samples.
        let bytes = (extended(width) as u64)
            .checked_mul(extended(height) as u64)
            .and_then(|samples| samples.checked_mul(4));
        if bytes.is_none_or(|bytes| bytes > isize::MAX as u64) {
            return Err(JxrEncodeError::BadDimensions { width, height });
        }
        Ok(Raster {
            source,
            sample,
            pixel,
        })
    }

    /// The rows' own bytes, from the top.
    fn rows(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        let (width, height) = (self.source.width as usize, self.source.height as usize);
        let rows = self.source.data.chunks(self.source.stride).take(height);
        rows.map(move |row| &row[..width * self.pixel])
    }

    /// A pixel's sample in `channel` of the buffer, with 9.10.5's bias taken from
    /// it and at the scale the image is coded at (D.3.1).
    fn sample(&self, pixel: &[u8], channel: usize, scaled: bool) -> i32 {
        let at = channel * self.sample;
        let value = match pixel.get(at..at + self.sample) {
            Some(&[low, high]) => i32::from(u16::from_le_bytes([low, high])),
            Some(&[byte]) => i32::from(byte),
            _ => 0,
        };
        (value - (1 << (self.source.bits_per_component - 1))) << scaled_by(scaled)
    }

    /// The components the primary image plane codes: grey, or Y, U and V.
    pub(super) fn colours(&self, scaled: bool) -> Vec<Vec<i32>> {
        let order = channel_order(self.source.channels);
        // Which channel of the buffer has red, green and blue.
        let of = |plane: usize| order.iter().position(|&at| at == plane);
        match [of(0), of(1), of(2)] {
            [Some(red), Some(green), Some(blue)] => {
                let mut planes = [self.plane(), self.plane(), self.plane()];
                for row in self.rows() {
                    for pixel in row.chunks_exact(self.pixel) {
                        let of = |channel| self.sample(pixel, channel, scaled);
                        let yuv = fwd_colour_convert1([of(red), of(green), of(blue)]);
                        for (plane, value) in planes.iter_mut().zip(yuv) {
                            plane.push(value);
                        }
                    }
                    planes.iter_mut().for_each(|plane| self.extend_row(plane));
                }
                planes.iter_mut().for_each(|plane| self.extend_rows(plane));
                planes.into()
            }
            _ => vec![self.channel(0, scaled)],
        }
    }

    /// The alpha channel, which A.3.2 codes as an image of one component.
    pub(super) fn alpha(&self, scaled: bool) -> Vec<i32> {
        let order = channel_order(self.source.channels);
        let channel = order.iter().position(|&at| at == ALPHA_CHANNEL);
        self.channel(channel.unwrap_or(0), scaled)
    }

    fn channel(&self, channel: usize, scaled: bool) -> Vec<i32> {
        let mut plane = self.plane();
        for row in self.rows() {
            let pixels = row.chunks_exact(self.pixel);
            plane.extend(pixels.map(|pixel| self.sample(pixel, channel, scaled)));
            self.extend_row(&mut plane);
        }
        self.extend_rows(&mut plane);
        plane
    }

    /// Room for a component of the extended image.
    fn plane(&self) -> Vec<i32> {
        Vec::with_capacity(extended(self.source.width) * extended(self.source.height))
    }

    /// D.3.5: a row goes on past the picture's right edge as it was at it, which
    /// leaves the least there to code.
    fn extend_row(&self, plane: &mut Vec<i32>) {
        let more = extended(self.source.width) - self.source.width as usize;
        let last = plane.last().copied().unwrap_or(0);
        plane.extend(core::iter::repeat_n(last, more));
    }

    /// And the last row goes on past the bottom one.
    fn extend_rows(&self, plane: &mut Vec<i32>) {
        let across = extended(self.source.width);
        let more = extended(self.source.height) - self.source.height as usize;
        for _ in 0..more {
            plane.extend_from_within(plane.len() - across..);
        }
    }
}

/// D.3.2's `FwdColorFmtConvert1( )`: red, green and blue into Y, U and V, by
/// three integer steps that 9.10.4.3's undo.
fn fwd_colour_convert1([r, g, b]: [i32; 3]) -> [i32; 3] {
    let v = b - r;
    // `Ceiling(V / 2)` and `Floor(t / 2)`, both of them exact below zero.
    let t = r - g + ((v + 1) >> 1);
    [g + (t >> 1), -t, v]
}
