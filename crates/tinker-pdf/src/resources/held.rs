//! The samples that an image's stream holds, and those of them that a draw reads.
//!
//! What a draw reads an image into is as large as the dictionary says that the image is, and a
//! dictionary of a few bytes says any size. A stream that holds its image, or a good part of it,
//! is read whole, however large that is; of one that holds next to nothing of a very large image
//! a draw reads every second row and column, or every fourth and so on, until what it reads them
//! into is no larger than any picture's.

use tinker_pdf_cos::limits;

/// How many times the pixels that its stream holds an image is read at.
const TIMES_HELD: u64 = 4;

/// The pixels that an image is read at whatever its stream holds of them: as many as the largest
/// picture that is decoded from a file of its own has samples.
const ANY: u64 = tinker_pdf_filters::MAX_PNG_SAMPLES;

/// The most bytes that a stream holds, which is of one bit a pixel the largest image that one
/// holds whole.
const LARGEST: u64 = limits::MAX_DECODED_STREAM as u64;

/// What an image's stream holds, as its last filter leaves it: rows of whole bytes (8.9.3).
pub(crate) enum Held {
    /// The image's own rows, `bits` a component. What they stop short of is zero.
    Rows { data: Vec<u8>, bits: u32 },
    /// The rows of a fax.
    Fax(Fax),
}

/// The rows of a fax (7.4.6), of one bit a pixel. What they stop short of is white.
pub(crate) struct Fax {
    pub(super) rows: Vec<u8>,
    /// How many pixels a row has, `/Columns`, which need not be the image's width.
    pub(super) columns: u32,
    /// Eight pixels of white.
    pub(super) white: u8,
    /// The most bytes that a stream of the document holds.
    pub(super) largest: u64,
}

/// What a draw reads of an image.
pub(super) struct Drawn {
    /// Rows of whole bytes. What they stop short of is zero.
    pub(super) data: Vec<u8>,
    /// The bits of a component.
    pub(super) bits: u32,
    /// How many columns and rows are read: the image's own, or, spread as evenly over it, fewer.
    pub(super) size: (u32, u32),
}

impl Held {
    /// The rows of an image of `size`, every pixel of each, and the bits of a component. Those
    /// that a fax stops short of are among them, up to as many bytes as a stream holds.
    pub(super) fn whole(self, (width, height): (u32, u32)) -> (Vec<u8>, u32) {
        match self {
            Held::Rows { data, bits } => (data, bits),
            Held::Fax(fax) => {
                let rows = fax.largest / stride(width, 1).max(1);
                (fax.laid((width, u64::from(height).min(rows) as u32)), 1)
            }
        }
    }

    /// What a draw reads of an image of `size` and of `components` a pixel.
    pub(super) fn drawn(self, size: (u32, u32), components: usize) -> Drawn {
        match self {
            Held::Rows { data, bits } => {
                let pixel = (components as u64).saturating_mul(u64::from(bits)).max(1);
                let step = step(size, pixel, data.len());
                Drawn {
                    data: match step {
                        1 => data,
                        _ => thinned(&data, size.0, pixel, step, 0),
                    },
                    bits,
                    size: read_at(size, step),
                }
            }
            Held::Fax(fax) => {
                let step = step(size, 1, fax.rows.len());
                let size = read_at(size, step);
                Drawn {
                    data: fax.thinned(step).laid(size),
                    bits: 1,
                    size,
                }
            }
        }
    }
}

impl Fax {
    /// The rows of an image of `size`. The bits past a decoded row's last column are white, so
    /// that a wider image gains white, and no edge that is not in the fax.
    pub(super) fn laid(&self, (width, height): (u32, u32)) -> Vec<u8> {
        let coded_stride = (self.columns as usize).div_ceil(8);
        let stride = (width as usize).div_ceil(8);
        let mut samples = vec![self.white; (height as usize).saturating_mul(stride)];
        let run = stride.min(coded_stride);
        for y in 0..height as usize {
            let from = y * coded_stride;
            let to = y * stride;
            let (Some(source), Some(target)) = (
                self.rows.get(from..from + run),
                samples.get_mut(to..to + run),
            ) else {
                break;
            };
            target.copy_from_slice(source);
        }
        samples
    }

    fn thinned(self, step: u64) -> Fax {
        match step {
            1 => self,
            _ => Fax {
                rows: thinned(&self.rows, self.columns, 1, step, self.white),
                columns: read_at((self.columns, 1), step).0,
                ..self
            },
        }
    }
}

/// How many columns and rows an image of `size` has where every `step`th is read.
fn read_at((width, height): (u32, u32), step: u64) -> (u32, u32) {
    let of = |side: u32| u64::from(side).div_ceil(step) as u32;
    (of(width), of(height))
}

/// The bytes of a row of `width` pixels, `bits` each.
fn stride(width: u32, bits: u64) -> u64 {
    u64::from(width).saturating_mul(bits).div_ceil(8)
}

/// Every how manieth column and row is read of an image of `size`, `bits` a pixel, whose stream
/// holds `held` bytes: 1, or a power of two.
fn step(size: (u32, u32), bits: u64, held: usize) -> u64 {
    let held = (held as u64).saturating_mul(8) / bits;
    let most = held.saturating_mul(TIMES_HELD).clamp(ANY, LARGEST * 8);
    let is_read = |step: u64| {
        let (width, height) = read_at(size, step);
        let (pixels, rows) = (u64::from(width) * u64::from(height), u64::from(height));
        // Fewer bits than 32 can count, by which each is found.
        let bytes = stride(width, bits).saturating_mul(rows);
        pixels <= most && bytes < LARGEST * TIMES_HELD
    };
    let mut step = 1;
    // Of a single pixel, nothing is left to leave out.
    while !is_read(step) && read_at(size, step) != (1, 1) {
        step *= 2;
    }
    step
}

/// Every `step`th pixel of every `step`th of `rows`, `width` pixels of `bits` each a row, laid as
/// rows of their own. What there is no pixel for is of `rest`.
fn thinned(rows: &[u8], width: u32, bits: u64, step: u64, rest: u8) -> Vec<u8> {
    let columns = u64::from(read_at((width, 1), step).0);
    let count = |bytes: u64| usize::try_from(bytes).unwrap_or(usize::MAX).max(1);
    let (own, laid) = (stride(width, bits), stride(columns as u32, bits));
    let mut read = Vec::new();
    for row in rows.chunks(count(own)).step_by(count(step)) {
        let mut to = vec![rest; count(laid)];
        let places = (0..columns).flat_map(|at| (0..bits).map(move |bit| (at, bit)));
        for (at, bit) in places {
            let (held, set) = (at * step * bits + bit, at * bits + bit);
            let Some(byte) = usize::try_from(held / 8).ok().and_then(|at| row.get(at)) else {
                break;
            };
            let Some(target) = to.get_mut((set / 8) as usize) else {
                break;
            };
            let mask = 0x80 >> (set % 8);
            *target = match byte & (0x80 >> (held % 8)) {
                0 => *target & !mask,
                _ => *target | mask,
            };
        }
        read.append(&mut to);
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image that its stream holds a quarter of, or that is no larger than a picture with a
    /// file of its own may be, is read whole, and so is every one that a stream can hold.
    #[test]
    fn an_image_that_is_mostly_there_is_read_whole() {
        let quarter = 10_000 * 10_000 / 4;
        for (size, bits, held) in [
            ((1, 1), 8, 0),
            ((8192, 8192), 8, 0),
            ((8192, 8192), 1, 0),
            ((70_000, 2), 8, 140_000),
            ((10_000, 10_000), 8, quarter),
            ((8_000, 6_000), 24, limits::MAX_DECODED_STREAM),
            ((32_768, 32_768), 1, limits::MAX_DECODED_STREAM),
            ((1 << 27, 1), 8, limits::MAX_DECODED_STREAM),
            ((1 << 30, 1), 1, limits::MAX_DECODED_STREAM),
        ] {
            assert_eq!(
                step(size, bits, held),
                1,
                "{size:?}, {bits} bits, {held} held"
            );
        }
    }

    /// One that its stream holds next to nothing of is read at the least of powers of two that
    /// leaves it no larger than such a picture, whatever its dictionary says.
    #[test]
    fn a_very_large_image_that_is_not_there_is_read_at_fewer_samples() {
        for (size, bits, held, every) in [
            ((8193, 8192), 8, 0, 2),
            ((65_536, 65_536), 8, 0, 8),
            ((65_536, 65_536), 1, 1000, 8),
            ((10_000, 10_000), 8, 10_000 * 10_000 / 4 - 1, 2),
            ((u32::MAX, u32::MAX), 8, 0, 1 << 19),
            ((u32::MAX, 1), 8, 0, 64),
            // More than a stream of one bit a pixel holds.
            ((65_536, 65_536), 1, limits::MAX_DECODED_STREAM, 2),
            // Few pixels, and more bits than 32 can count.
            ((8192, 8192), 512, 0, 4),
            ((2, 1), 1 << 40, 0, 2),
        ] {
            assert_eq!(
                step(size, bits, held),
                every,
                "{size:?}, {bits} bits, {held} held"
            );
        }
    }

    /// The pixels that are read are the first of each square of `step` by `step`, of as many bits
    /// as they had, in rows of whole bytes; a row that is not there is left out.
    #[test]
    fn what_is_read_is_every_so_manieth_pixel_and_row() {
        // Five columns of a byte, of which the third row has two.
        let bytes = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        assert_eq!(thinned(&bytes, 5, 8, 2, 0), [1, 3, 5, 11, 0, 0]);
        assert_eq!(thinned(&bytes, 5, 8, 4, 0), [1, 5]);
        assert_eq!(thinned(&[], 5, 8, 2, 0), []);
        // Three columns of twelve bits, in rows of five bytes.
        let twelve = [0x12, 0x34, 0x56, 0x78, 0x90];
        assert_eq!(thinned(&twelve, 3, 12, 2, 0), [0x12, 0x37, 0x89]);
        // Ten columns of a bit: the first, third and so on, and past them what there is no pixel of.
        let bits = [0b1010_1000, 0b1100_0000];
        assert_eq!(thinned(&bits, 10, 1, 2, 0), [0b1110_1000]);
        assert_eq!(thinned(&bits, 10, 1, 2, 0xFF), [0b1110_1111]);
    }

    /// A fax is white where it holds no pixel, to the right of its columns and under its rows, be
    /// it read whole or not.
    #[test]
    fn a_fax_is_white_where_it_holds_nothing() {
        let fax = |white| Fax {
            rows: vec![0b0101_1111, 0b0011_1111],
            columns: 4,
            white,
            largest: LARGEST,
        };
        assert_eq!(
            fax(0xFF).laid((12, 3)),
            [0b0101_1111, 0xFF, 0b0011_1111, 0xFF, 0xFF, 0xFF]
        );
        let thin = fax(0xFF).thinned(2);
        assert_eq!(
            (thin.columns, thin.rows.as_slice()),
            (2, &[0b0011_1111][..])
        );

        let held = Held::Fax(fax(0xFF));
        let read = held.drawn((65_536, 65_536), 1);
        assert_eq!((read.size, read.bits), ((8192, 8192), 1));
        assert_eq!(read.data.len(), 8192 * 1024);
        // The one row that is read has a pixel of the fax, which is black.
        assert_eq!(read.data.first(), Some(&0b0111_1111));
        assert!(read.data.iter().skip(1).all(|byte| *byte == 0xFF));

        // Whole, it has as many rows as a stream holds, and no more.
        let (rows, bits) = Held::Fax(fax(0xFF)).whole((65_536, 3));
        assert_eq!((rows.len(), bits), (3 * 8192, 1));
        let (rows, _) = Held::Fax(fax(0xFF)).whole((65_536, 65_536));
        assert_eq!(rows.len(), limits::MAX_DECODED_STREAM);
    }
}
