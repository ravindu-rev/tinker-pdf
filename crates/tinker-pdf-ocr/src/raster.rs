//! The picture that every stage takes.

use std::fmt;

/// What a raster has of each pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channels {
    /// One sample, from 0 for black to 255 for white.
    Grey,
    /// Three: how much red, green and blue there is, from none to 255.
    Rgb,
}

impl Channels {
    /// How many samples a pixel has.
    #[must_use]
    pub const fn count(self) -> usize {
        match self {
            Channels::Grey => 1,
            Channels::Rgb => 3,
        }
    }
}

/// A picture: a byte for each sample, pixel after pixel from the left and row after row from the
/// top, with nothing between two rows.
///
/// It has a pixel at the least, and as many samples as its sides ask for, so that no stage has to
/// ask again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    width: u32,
    height: u32,
    channels: Channels,
    samples: Vec<u8>,
}

impl Raster {
    /// The picture of these sides that `samples` are.
    ///
    /// # Errors
    ///
    /// [`RasterError`]: a side is nought, or there are not as many samples as the sides ask for.
    pub fn new(
        width: u32,
        height: u32,
        channels: Channels,
        samples: Vec<u8>,
    ) -> Result<Raster, RasterError> {
        if width == 0 || height == 0 {
            return Err(RasterError::NoArea);
        }
        // Two sides of 32 bits and three channels come to 66 bits at the most.
        let asked = u128::from(width) * u128::from(height) * channels.count() as u128;
        if samples.len() as u128 != asked {
            return Err(RasterError::Length {
                asked,
                found: samples.len(),
            });
        }
        Ok(Raster {
            width,
            height,
            channels,
            samples,
        })
    }

    /// How many pixels a row has.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// How many rows there are.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// What it has of each pixel.
    #[must_use]
    pub fn channels(&self) -> Channels {
        self.channels
    }

    /// Every sample, in the order [`Raster`] has them.
    #[must_use]
    pub fn samples(&self) -> &[u8] {
        &self.samples
    }

    /// The samples of a row, counted from nought at the top, or `None` below the last.
    #[must_use]
    pub fn row(&self, row: u32) -> Option<&[u8]> {
        let length = self.width as usize * self.channels.count();
        self.samples.chunks_exact(length).nth(row as usize)
    }

    /// Its samples, for whoever makes another picture of them.
    #[must_use]
    pub fn into_samples(self) -> Vec<u8> {
        self.samples
    }
}

/// Why samples are no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RasterError {
    /// It would have no pixel: a side is nought.
    NoArea,
    /// There are not as many samples as its sides and its channels ask for.
    Length {
        /// How many they ask for.
        asked: u128,
        /// How many there are.
        found: usize,
    },
}

impl fmt::Display for RasterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RasterError::NoArea => f.write_str("a picture without a pixel"),
            RasterError::Length { asked, found } => {
                write!(f, "a picture of {asked} samples was handed {found}")
            }
        }
    }
}

impl std::error::Error for RasterError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture has as many samples as its sides and its channels ask for, no fewer and no more,
    /// and hands them out row by row as it was handed them.
    #[test]
    fn a_picture_has_the_samples_that_its_sides_ask_for() {
        for (channels, count) in [(Channels::Grey, 1), (Channels::Rgb, 3)] {
            assert_eq!(channels.count(), count);
            let samples: Vec<u8> = (0..6 * count as u8).collect();
            let raster = Raster::new(3, 2, channels, samples.clone()).expect("a picture");
            assert_eq!((raster.width(), raster.height()), (3, 2));
            assert_eq!(
                (raster.channels(), raster.samples()),
                (channels, &samples[..])
            );
            let (top, bottom) = samples.split_at(3 * count);
            assert_eq!([raster.row(0), raster.row(1)], [Some(top), Some(bottom)]);
            assert_eq!((raster.row(2), raster.row(u32::MAX)), (None, None));
            assert_eq!(raster.into_samples(), samples);

            for found in [0, 6 * count - 1, 6 * count + 1] {
                let refused = Raster::new(3, 2, channels, vec![0; found]);
                let asked = 6 * count as u128;
                assert_eq!(refused, Err(RasterError::Length { asked, found }));
            }
        }
    }

    /// A side of nought is no picture, and neither are sides that no memory has room for.
    #[test]
    fn a_picture_has_a_pixel() {
        for (width, height) in [(0, 0), (0, 5), (5, 0)] {
            let refused = Raster::new(width, height, Channels::Grey, Vec::new());
            assert_eq!(refused, Err(RasterError::NoArea));
        }
        let refused = Raster::new(u32::MAX, u32::MAX, Channels::Rgb, vec![0; 3]);
        let asked = u128::from(u32::MAX) * u128::from(u32::MAX) * 3;
        assert_eq!(refused, Err(RasterError::Length { asked, found: 3 }));
        let told = refused.expect_err("it is refused").to_string();
        assert_eq!(told, format!("a picture of {asked} samples was handed 3"));
    }
}
