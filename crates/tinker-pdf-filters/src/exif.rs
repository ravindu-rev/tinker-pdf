//! What a picture file says of how it is to be shown: where its first row and
//! column go, and how many samples it has to a length.
//!
//! Exif (CIPA DC-008) says both in the tags of TIFF 6.0, in the first directory
//! of a TIFF file with no picture in it, and other formats carry that file
//! whole: a JPEG in an `APP1` segment, a PNG in its `eXIf` chunk, a WebP in its
//! `EXIF` chunk. JFIF's `APP0` segment and PNG's `pHYs` chunk state a resolution
//! of their own besides, as a Windows bitmap's header and a JPEG 2000 file's `res `
//! box do, and a JPEG XR's container states both.
//!
//! # Which of two is believed
//!
//! - A JPEG's Exif, and then its JFIF segment: the order ECMA-388 9.1.5.1 gives.
//! - A PNG's `pHYs`, and then its `eXIf`: the PNG specification has a decoder
//!   take what an Exif profile says for history unless it knows better, and the
//!   chunk is what says how this picture is to be shown.
//! - A TIFF's own tags. The Exif directory a TIFF points at has neither.
//! - A JPEG 2000 file's `resd`, the resolution it is to be shown at, and then its
//!   `resc`, the one it was taken at (T.800 I.5.3.7).
//!
//! No file states an orientation twice.
//!
//! Nothing here turns or scales a picture. A statement that is no statement —
//! an orientation that is not one of the eight, a resolution of nothing, or one
//! in no unit of length — reads as none.

use crate::tiff::directory_shown;
use crate::PNG_SIGNATURE;

/// Where the first row and the first column of a picture's samples go when it is
/// shown (TIFF 6.0 p.36, tag 274; Exif 4.6.4), each variant naming the sides that
/// row 0 and column 0 are.
///
/// ```
/// use tinker_pdf_filters::ImageOrientation;
///
/// // What a telephone held upright writes: to be turned a quarter clockwise.
/// let upright = ImageOrientation::from_tag(6).ok_or("it is one of the eight")?;
/// assert_eq!(upright, ImageOrientation::RightTop);
/// // 4 032 samples across and 3 024 down are shown the other way about.
/// assert!(upright.swaps_sides());
/// assert_eq!(upright.shown((4032, 3024)), (3024, 4032));
/// // At its top left corner stands the first sample of the last row.
/// assert_eq!(upright.sample_at((0, 0), (3024, 4032)), (0, 3023));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageOrientation {
    /// 1: the samples run as they are shown.
    #[default]
    TopLeft,
    /// 2: mirrored left to right.
    TopRight,
    /// 3: turned upside down.
    BottomRight,
    /// 4: mirrored top to bottom.
    BottomLeft,
    /// 5: rows for columns.
    LeftTop,
    /// 6: to be turned a quarter clockwise.
    RightTop,
    /// 7: rows for columns, and then turned upside down.
    RightBottom,
    /// 8: to be turned a quarter anticlockwise.
    LeftBottom,
}

impl ImageOrientation {
    /// Every orientation, in the order of the tag's values from 1.
    ///
    /// ```
    /// use tinker_pdf_filters::ImageOrientation;
    ///
    /// for (value, orientation) in (1..).zip(ImageOrientation::ALL) {
    ///     assert_eq!(orientation.tag(), value);
    ///     assert_eq!(ImageOrientation::from_tag(value.into()), Some(orientation));
    /// }
    /// ```
    pub const ALL: [ImageOrientation; 8] = [
        ImageOrientation::TopLeft,
        ImageOrientation::TopRight,
        ImageOrientation::BottomRight,
        ImageOrientation::BottomLeft,
        ImageOrientation::LeftTop,
        ImageOrientation::RightTop,
        ImageOrientation::RightBottom,
        ImageOrientation::LeftBottom,
    ];

    /// The orientation the tag's `value` is, 1 to 8.
    #[must_use]
    pub fn from_tag(value: u32) -> Option<ImageOrientation> {
        let at = usize::try_from(value).ok()?.checked_sub(1)?;
        ImageOrientation::ALL.get(at).copied()
    }

    /// The tag's value, 1 to 8.
    #[must_use]
    pub const fn tag(self) -> u16 {
        self as u16 + 1
    }

    /// The orientation a JPEG XR spatial transformation is, by the
    /// correspondence T.832's 8.3.8 gives between its values 0 to 7 and TIFF's.
    #[must_use]
    pub(crate) const fn from_spatial_transform(value: u8) -> ImageOrientation {
        match value {
            1 => ImageOrientation::BottomLeft,
            2 => ImageOrientation::TopRight,
            3 => ImageOrientation::BottomRight,
            4 => ImageOrientation::RightTop,
            5 => ImageOrientation::RightBottom,
            6 => ImageOrientation::LeftTop,
            7 => ImageOrientation::LeftBottom,
            _ => ImageOrientation::TopLeft,
        }
    }

    /// [`ImageOrientation::from_spatial_transform`] the other way.
    #[must_use]
    pub(crate) const fn spatial_transform(self) -> u8 {
        match self {
            ImageOrientation::TopLeft => 0,
            ImageOrientation::BottomLeft => 1,
            ImageOrientation::TopRight => 2,
            ImageOrientation::BottomRight => 3,
            ImageOrientation::RightTop => 4,
            ImageOrientation::RightBottom => 5,
            ImageOrientation::LeftTop => 6,
            ImageOrientation::LeftBottom => 7,
        }
    }

    /// Whether the rows of the samples are columns of the picture shown, so that
    /// it is as wide as they are high.
    #[must_use]
    pub const fn swaps_sides(self) -> bool {
        matches!(
            self,
            ImageOrientation::LeftTop
                | ImageOrientation::RightTop
                | ImageOrientation::RightBottom
                | ImageOrientation::LeftBottom
        )
    }

    /// What `(across, down)` of the samples is of the picture shown.
    #[must_use]
    pub fn shown<T>(self, (across, down): (T, T)) -> (T, T) {
        if self.swaps_sides() {
            (down, across)
        } else {
            (across, down)
        }
    }

    /// Where the unit square a PDF image fills as it is stored (8.9.5.2: its first
    /// row along the top, its first column up the left) goes in the unit square it
    /// fills as it is shown, as `[a b c d e f]`.
    ///
    /// ```
    /// use tinker_pdf_filters::ImageOrientation;
    ///
    /// let [a, b, c, d, e, f] = ImageOrientation::RightTop.matrix();
    /// // The first sample stands at the top left of the square, and is shown at its top right.
    /// let (x, y) = (0.0, 1.0);
    /// assert_eq!((a * x + c * y + e, b * x + d * y + f), (1.0, 1.0));
    /// ```
    #[must_use]
    pub const fn matrix(self) -> [f64; 6] {
        match self {
            ImageOrientation::TopLeft => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            ImageOrientation::TopRight => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
            ImageOrientation::BottomRight => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
            ImageOrientation::BottomLeft => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
            ImageOrientation::LeftTop => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
            ImageOrientation::RightTop => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
            ImageOrientation::RightBottom => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            ImageOrientation::LeftBottom => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
        }
    }

    /// The column and row of the samples that are shown at column `x` and row `y`
    /// of the picture, which is `size` as it is shown.
    ///
    /// `x` and `y` are inside that size.
    #[must_use]
    pub const fn sample_at(self, (x, y): (u32, u32), size: (u32, u32)) -> (u32, u32) {
        // From the other side.
        let (back_x, back_y) = (
            size.0.saturating_sub(1).saturating_sub(x),
            size.1.saturating_sub(1).saturating_sub(y),
        );
        match self {
            ImageOrientation::TopLeft => (x, y),
            ImageOrientation::TopRight => (back_x, y),
            ImageOrientation::BottomRight => (back_x, back_y),
            ImageOrientation::BottomLeft => (x, back_y),
            ImageOrientation::LeftTop => (y, x),
            ImageOrientation::RightTop => (y, back_x),
            ImageOrientation::RightBottom => (back_y, back_x),
            ImageOrientation::LeftBottom => (back_y, x),
        }
    }
}

/// A length a resolution is counted over.
///
/// ```
/// use tinker_pdf_filters::{ImageResolution, LengthUnit};
///
/// let dpi = |per: LengthUnit| ImageResolution { x: (100, 1), y: (100, 1), per }.dpi();
/// assert_eq!(dpi(LengthUnit::Inch), Some((100.0, 100.0)));
/// assert_eq!(dpi(LengthUnit::Centimetre), Some((254.0, 254.0)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LengthUnit {
    /// An inch.
    Inch,
    /// A centimetre.
    Centimetre,
    /// A metre.
    Metre,
}

/// How many samples a picture says it has to a length, across its rows and down
/// its columns: as it states them, each a numerator and a denominator.
///
/// ```
/// use tinker_pdf_filters::{ImageResolution, LengthUnit};
///
/// // 300 samples to an inch, as a file that counts them to a metre says it.
/// let stated = ImageResolution { x: (11_811, 1), y: (11_811, 1), per: LengthUnit::Metre };
/// let (across, down) = stated.dpi().ok_or("both are something")?;
/// assert_eq!((across.round(), down.round()), (300.0, 300.0));
/// let typical = ImageResolution::per_inch(72.5, 72.5).ok_or("both are something")?;
/// assert_eq!((typical.x, typical.dpi()), ((145, 2), Some((72.5, 72.5))));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageResolution {
    /// Across, along a row of the samples.
    pub x: (u32, u32),
    /// Down, along a column of them.
    pub y: (u32, u32),
    /// The length.
    pub per: LengthUnit,
}

impl ImageResolution {
    /// Samples to an inch, across and down; `None` where either is none, or is
    /// divided by nothing.
    #[must_use]
    pub fn dpi(&self) -> Option<(f64, f64)> {
        let inches = match self.per {
            LengthUnit::Inch => 1.0,
            LengthUnit::Centimetre => 2.54,
            LengthUnit::Metre => 0.0254,
        };
        let value = |(numerator, denominator): (u32, u32)| {
            (numerator != 0 && denominator != 0)
                .then(|| f64::from(numerator) / f64::from(denominator) * inches)
        };
        Some((value(self.x)?, value(self.y)?))
    }

    /// `x` and `y` samples to an inch, each the quotient of two whole numbers that
    /// a number of 32 bits is; `None` where one is nothing, or less, or so large or
    /// so small that the two are not of 32 bits themselves.
    #[must_use]
    pub fn per_inch(x: f32, y: f32) -> Option<ImageResolution> {
        Some(ImageResolution {
            x: quotient(x)?,
            y: quotient(y)?,
            per: LengthUnit::Inch,
        })
    }
}

/// `value` as a numerator and a denominator: its significant bits, and the power
/// of two they are times (IEEE 754 3.4).
fn quotient(value: f32) -> Option<(u32, u32)> {
    // The power of two is what the exponent has over this: its bias, and a place
    // for each bit after the point.
    const NO_POWER: u32 = 127 + 23;
    let bits = value.to_bits();
    let (sign, exponent) = (bits >> 31, (bits >> 23) & 0xFF);
    // Less than nothing; nothing, or all but that; and what is no number.
    if sign == 1 || exponent == 0 || exponent == 0xFF {
        return None;
    }
    let significant = (bits & 0x7F_FFFF) | 0x80_0000;
    let zeros = significant.trailing_zeros();
    let (significant, exponent) = (significant >> zeros, exponent + zeros);
    if exponent >= NO_POWER {
        let power = 1u32.checked_shl(exponent - NO_POWER)?;
        return Some((significant.checked_mul(power)?, 1));
    }
    Some((significant, 1u32.checked_shl(NO_POWER - exponent)?))
}

/// What a picture file says of how it is shown.
///
/// ```
/// use tinker_pdf_filters::{picture_shown, ImageOrientation, PictureShown};
///
/// // A TIFF directory with one entry, the orientation: tag 274, whose value is 6.
/// let tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
/// let shown: PictureShown = picture_shown(tiff);
/// assert_eq!(shown.orientation, Some(ImageOrientation::RightTop));
/// assert_eq!(shown.resolution, None);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PictureShown {
    /// Where its first row and column go, or `None` where it does not say, which
    /// is as they are.
    pub orientation: Option<ImageOrientation>,
    /// Its resolution, along the rows and columns of its samples as they are
    /// stored; `None` where it states none.
    pub resolution: Option<ImageResolution>,
}

impl PictureShown {
    /// What this says, and `other` where it says nothing.
    fn or(self, other: PictureShown) -> PictureShown {
        PictureShown {
            orientation: self.orientation.or(other.orientation),
            resolution: self.resolution.or(other.resolution),
        }
    }
}

/// What the file `bytes` says of how it is shown, by the format its first bytes
/// are: a JPEG, a PNG, a WebP, a BMP, a JPEG 2000 or a JPEG XR file, or a TIFF,
/// whose first picture it is of. Nothing, for any other.
///
/// ```
/// use tinker_pdf_filters::{picture_shown, PictureShown};
///
/// // The head of a JPEG file that states 300 samples to an inch, 0x012C.
/// let jpeg = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x02\x01\x01\x2C\x01\x2C\0\0\xFF\xD9";
/// let resolution = picture_shown(jpeg).resolution.ok_or("it states one")?;
/// assert_eq!(resolution.dpi(), Some((300.0, 300.0)));
/// assert_eq!(picture_shown(b"no picture"), PictureShown::default());
/// # Ok::<(), &str>(())
/// ```
#[must_use]
pub fn picture_shown(bytes: &[u8]) -> PictureShown {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg(bytes)
    } else if bytes.starts_with(&PNG_SIGNATURE) {
        png(bytes)
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        webp(bytes)
    } else if bytes.starts_with(b"BM") {
        PictureShown {
            orientation: None,
            resolution: bitmap(bytes),
        }
    } else if bytes.starts_with(b"\0\0\0\x0CjP  ") {
        PictureShown {
            orientation: None,
            resolution: crate::jpx::resolution(bytes),
        }
    } else if bytes.starts_with(b"II\xBC") {
        crate::jxr::shown(bytes)
    } else {
        directory_shown(bytes)
    }
}

/// An Exif profile: a TIFF file, after the name an `APP1` segment gives it where
/// it still has that.
fn profile(bytes: &[u8]) -> PictureShown {
    directory_shown(named_exif(bytes).unwrap_or(bytes))
}

/// What follows `Exif` and its two bytes of padding (DC-008 4.7.2), of which the
/// second is not always the zero it should be.
fn named_exif(bytes: &[u8]) -> Option<&[u8]> {
    bytes.strip_prefix(b"Exif\0")?.get(1..)
}

/// The segments before the first scan (T.81 B.1.1).
fn jpeg(bytes: &[u8]) -> PictureShown {
    let (mut exif, mut jfif) = (None, None);
    for (marker, segment) in crate::jpeg::segments(bytes) {
        match marker {
            0xE1 if exif.is_none() => exif = named_exif(segment).map(profile),
            0xE0 if jfif.is_none() => jfif = density(segment),
            _ => {}
        }
    }
    let jfif = PictureShown {
        orientation: None,
        resolution: jfif,
    };
    exif.unwrap_or_default().or(jfif)
}

/// The density of a JFIF `APP0` segment (T.871 10.1): in dots to an inch or to a
/// centimetre, or the shape of a sample and no resolution.
fn density(segment: &[u8]) -> Option<ImageResolution> {
    let &[_, _, units, x1, x2, y1, y2] = segment.strip_prefix(b"JFIF\0")?.get(..7)? else {
        return None;
    };
    let whole = |high, low| (u32::from(u16::from_be_bytes([high, low])), 1);
    stated(ImageResolution {
        x: whole(x1, x2),
        y: whole(y1, y2),
        per: match units {
            1 => LengthUnit::Inch,
            2 => LengthUnit::Centimetre,
            _ => return None,
        },
    })
}

/// The `pHYs` chunk, which is one before the image data and nothing after it, and
/// the `eXIf` chunk, which may be after it.
fn png(bytes: &[u8]) -> PictureShown {
    let (mut physical, mut exif) = (None, None);
    let mut before_the_data = true;
    let mut at = PNG_SIGNATURE.len();
    while let Some((length, rest)) = bytes.get(at..).and_then(|b| b.split_first_chunk::<4>()) {
        let length = u32::from_be_bytes(*length) as usize;
        let Some((kind, rest)) = rest.split_first_chunk::<4>() else {
            break;
        };
        let Some(data) = rest.get(..length) else {
            break;
        };
        match kind {
            b"pHYs" if before_the_data && physical.is_none() => physical = dimensions(data),
            b"IDAT" => before_the_data = false,
            b"eXIf" if exif.is_none() => exif = Some(profile(data)),
            b"IEND" => break,
            _ => {}
        }
        // The length, the type and the check, which is not asked: what a damaged
        // chunk says of a resolution is still what the file says of it.
        at = at.saturating_add(length).saturating_add(12);
    }
    let physical = PictureShown {
        orientation: None,
        resolution: physical,
    };
    physical.or(exif.unwrap_or_default())
}

/// A `pHYs` chunk: samples to a metre, or the shape of a sample and no
/// resolution.
fn dimensions(data: &[u8]) -> Option<ImageResolution> {
    let (x, rest) = data.split_first_chunk::<4>()?;
    let (y, rest) = rest.split_first_chunk::<4>()?;
    if rest.first() != Some(&1) {
        return None;
    }
    stated(ImageResolution {
        x: (u32::from_be_bytes(*x), 1),
        y: (u32::from_be_bytes(*y), 1),
        per: LengthUnit::Metre,
    })
}

/// The `EXIF` chunk of a RIFF container (RFC 9649 2.7), each chunk padded to an
/// even length.
fn webp(bytes: &[u8]) -> PictureShown {
    let mut at = 12usize;
    while let Some((kind, rest)) = bytes.get(at..).and_then(|b| b.split_first_chunk::<4>()) {
        let Some((length, rest)) = rest.split_first_chunk::<4>() else {
            break;
        };
        let length = u32::from_le_bytes(*length) as usize;
        let Some(data) = rest.get(..length) else {
            break;
        };
        if kind == b"EXIF" {
            return profile(data);
        }
        at = at
            .saturating_add(8)
            .saturating_add(length.next_multiple_of(2));
    }
    PictureShown::default()
}

/// What a Windows bitmap's header has in `biXPelsPerMeter` and `biYPelsPerMeter`,
/// samples to a metre as whole numbers that may be less than nothing. OS/2 2.x's
/// header has the same two in the same place, and 1.x's twelve bytes do not
/// reach them.
fn bitmap(bytes: &[u8]) -> Option<ImageResolution> {
    let field = |at: usize| {
        let four = bytes.get(at..)?.first_chunk::<4>()?;
        u32::try_from(i32::from_le_bytes(*four)).ok()
    };
    // The file's own header is of fourteen bytes, and this one begins with its
    // length.
    if field(14)? < 32 {
        return None;
    }
    stated(ImageResolution {
        x: (field(38)?, 1),
        y: (field(42)?, 1),
        per: LengthUnit::Metre,
    })
}

/// `resolution`, where it is one.
pub(crate) fn stated(resolution: ImageResolution) -> Option<ImageResolution> {
    resolution.dpi().is_some().then_some(resolution)
}

#[cfg(test)]
mod tests;
