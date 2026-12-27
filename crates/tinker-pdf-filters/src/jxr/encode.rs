//! JPEG XR, the encoder: a raster in, an Annex A file out (ITU-T T.832).
//!
//! [`jxr_encode`] runs Annex D's steps in their order. The samples become the
//! components of the internal colour format, extended to whole macroblocks
//! ([`samples`]); the pre-filters and the core transform turn those into
//! coefficients at two levels ([`super::overlap`], [`super::transform`], beside
//! the filters and the transform that undo them); the coefficients are divided
//! by their quantizers and coded tile by tile ([`coefficients`]); and clause 8's
//! headers ([`headers`]) and Annex A's directory ([`super::container`]) go in
//! front. An alpha channel is a coded image of its own (A.3.2), whose bands
//! have their own quantizers.
//!
//! # Two copies of nothing
//!
//! The headers are the types the decoder fills, so the geometry of the tiles is
//! worked out once. The state that adapts as a tile is coded, and the direction
//! a macroblock is predicted in, are the decoder's too: neither is said in the
//! codestream, so a writer that had its own would be read wrongly the first time
//! the two differed. What is written twice is what T.832 writes twice, the
//! filters and the transform, which have their forward text in Annex D.
//!
//! # What holds it
//!
//! A decoder that shares its tables reads an encoder's file however it was meant
//! to be written. So the encoder is held to another's files first: the
//! fixtures' rasters, coded as the fixtures were without loss, come to the
//! fixtures' own tile packets, byte for byte (`tests::encode`). A lossless
//! codestream leaves an encoder no choice below its headers.
//!
//! # Lossless
//!
//! T.832's colour transform, core transform and overlap filters are lifting
//! structures over integers, and with every quantizer 1 the coefficients are
//! coded to their last bit, so a decode is the source, sample for sample,
//! whatever the overlap, the tiles and the order.
//!
//! # Bounds
//!
//! The input is a caller's raster and not a file, so nothing here degrades: a
//! description that is no picture, or options T.832 has no field for, are
//! refused by name ([`JxrEncodeError`]) before anything is coded. No sample
//! budget is charged, for `png_encode`'s reason — a decoder's ceiling is against
//! a hostile header. The work is a fixed amount for each sample of the extended
//! image, and what is held is four bytes for each beside the packets. The
//! partition into tiles is held to the decoder's [`MAX_JXR_TILES`], because it
//! is the caller's parameter.

#![deny(clippy::float_arithmetic)]

mod coefficients;
mod headers;
mod samples;

use super::bitstream::BitWriter;
use super::container::{self, JxrChannels};
use super::headers::{CodedImageHeaders, InternalClrFmt, OutputClrFmt};
use super::MAX_JXR_TILES;
use crate::exif::ImageOrientation;

/// A raster to be encoded: the caller's buffer, and what is in it.
///
/// The samples are interleaved and unsigned, one byte each at eight bits and
/// two, **little-endian**, at sixteen: the layout of [`super::JxrImage::data`].
#[derive(Clone, Copy, Debug)]
pub struct JxrSource<'a> {
    pub width: u32,
    pub height: u32,
    /// The samples a pixel has, in the order the buffer has them.
    ///
    /// The file's pixel format (Table A.6) is the one of the same samples at the
    /// same depth, and where the table has it in one order only, that one: blue
    /// first with alpha at eight bits, red first at sixteen. A decoder then gives
    /// the same picture back in that order.
    pub channels: JxrChannels,
    /// 8 or 16.
    pub bits_per_component: u8,
    /// Bytes from the start of one row to the start of the next. At least a
    /// row's own; more means the buffer is padded and each row's tail is not
    /// read.
    pub stride: usize,
    pub data: &'a [u8],
}

/// Whether anything of the picture is given up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JxrCoding {
    /// Nothing: a decode is the source exactly.
    #[default]
    Lossless,
    /// Each coefficient goes to the nearest multiple of its band's and its
    /// channel's quantizer.
    Lossy(JxrQuantizers),
}

/// The quantization parameters of T.832's 9.7, one for each frequency band of
/// each channel. There is no quality number, for [`crate::jpeg_encode`]'s
/// reason: no published document says what one means, and what the format
/// carries is these.
///
/// A parameter is on one scale for every band and every channel (9.8.4). Up to
/// 16 it is the quantizer in quarters of one sample value, at eight bits a
/// sample or at sixteen; from there on each 16 more doubles it, by sixteenths of
/// it between: 16 is 4 values, 32 is 8, 48 is 16 and 255 is 126 976. 0 is the
/// least there is, an eighth of a value for the luma and a quarter for the
/// lower bands of the chroma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JxrQuantizers {
    /// The luma of an RGB image, and the one channel of a grey one.
    pub luma: JxrBandQuantizers,
    /// The two chroma channels, in the order of 9.10.4.3's `U` and `V`: green
    /// against red and blue, and blue against red.
    pub chroma: [JxrBandQuantizers; 2],
    /// The alpha channel's, or `None` to code it without loss.
    pub alpha: Option<JxrBandQuantizers>,
}

impl JxrQuantizers {
    /// One parameter for every band of every channel but the alpha, which is
    /// coded without loss.
    #[must_use]
    pub const fn uniform(parameter: u8) -> JxrQuantizers {
        let bands = JxrBandQuantizers::uniform(parameter);
        JxrQuantizers {
            luma: bands,
            chroma: [bands, bands],
            alpha: None,
        }
    }
}

/// One channel's quantization parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JxrBandQuantizers {
    /// The mean of each macroblock of 16 by 16 samples.
    pub dc: u8,
    /// How the means of its sixteen blocks vary.
    pub lowpass: u8,
    /// How the samples vary within a block.
    pub highpass: u8,
}

impl JxrBandQuantizers {
    /// One parameter for the three bands.
    #[must_use]
    pub const fn uniform(parameter: u8) -> JxrBandQuantizers {
        JxrBandQuantizers {
            dc: parameter,
            lowpass: parameter,
            highpass: parameter,
        }
    }
}

/// How far the transform laps over the edges of its blocks (8.3.10's
/// `OVERLAP_MODE`). D.4 says what each is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JxrOverlap {
    /// Not at all: "usually best or sufficient for lossless coding", and the
    /// least to do. Coarse quantizers show the blocks' edges.
    #[default]
    None,
    /// Over the edges of the 4 by 4 blocks of samples: "the shortest codestream
    /// for a large class of images and quantization levels".
    Samples,
    /// Over those and the edges of the macroblocks' own means, which D.4
    /// recommends "for high quantization levels".
    SamplesAndMeans,
}

/// The order a codestream has its coefficients in (8.3.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JxrOrder {
    /// A macroblock after another, each whole: a reader that takes a tile's
    /// bytes as they come has its rows as they come.
    #[default]
    Spatial,
    /// A frequency band after another, each in a packet of its own for every
    /// tile: the means of the whole image first, and the lowest bits of the
    /// finest detail last, so that the start of the file is a small picture of
    /// it all.
    Frequency,
}

/// The tiles an image is coded in, each on its own, so that a reader of a part
/// of the image reads the tiles it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JxrTiles {
    /// A tile's width and height in macroblocks of 16 by 16 samples. The last of
    /// a row and the last of a column are what is left of the image.
    pub size: (u32, u32),
    /// Whether the overlap stops at a tile's edges (8.3.4's `HARD_TILING_FLAG`).
    /// A tile whose edges are lapped over takes a strip of those beside it to
    /// decode, and one whose edges are not may show them.
    pub hard: bool,
}

/// How to code it. The default is [`JxrCoding::Lossless`] with no overlap, in
/// spatial order, in one tile, upright and at no resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JxrOptions {
    pub coding: JxrCoding,
    pub overlap: JxrOverlap,
    pub order: JxrOrder,
    /// `None` is one tile, the whole image.
    pub tiles: Option<JxrTiles>,
    /// Where the first row and column go when the picture is shown (A.7.19).
    pub orientation: ImageOrientation,
    /// Pixels an inch along the rows and along the columns (A.7.25, A.7.26).
    pub resolution: Option<(f32, f32)>,
}

/// Why a raster could not be encoded. Every variant is the caller describing
/// its own buffer or its own intent wrongly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JxrEncodeError {
    /// No pixels, or a side that 32 bits cannot hold once it is extended to whole
    /// macroblocks, or an image that memory cannot.
    BadDimensions { width: u32, height: u32 },
    /// Neither 8 nor 16 bits a component.
    BadDepth(u8),
    /// The stride is shorter than one row of pixels.
    ShortStride { stride: usize, row_bytes: u64 },
    /// The buffer ends before the last row does.
    ShortData { have: usize, need: u64 },
    /// A tile of no macroblocks, or one of several with a side of more than the
    /// 65 535 that 8.3.25 has room for.
    BadTileSize { width: u32, height: u32 },
    /// More tiles than 4 096 in a row or a column (8.3.23, 8.3.24), or than this
    /// crate's decoder reads in one image.
    TooManyTiles { across: u32, down: u32 },
    /// A resolution that is not a positive number.
    BadResolution { across: f32, down: f32 },
    /// The coded images come to more than the four gigabytes that Annex A's
    /// offsets reach.
    TooLong { bytes: u64 },
}

impl core::fmt::Display for JxrEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadDimensions { width, height } => {
                write!(f, "{width} x {height} is not an encodable image")
            }
            Self::BadDepth(bits) => write!(f, "{bits} bits a component, neither 8 nor 16"),
            Self::ShortStride { stride, row_bytes } => {
                write!(f, "a stride of {stride} for rows of {row_bytes} bytes")
            }
            Self::ShortData { have, need } => {
                write!(f, "{have} bytes of raster, {need} needed")
            }
            Self::BadTileSize { width, height } => {
                write!(f, "tiles of {width} x {height} macroblocks")
            }
            Self::TooManyTiles { across, down } => {
                write!(f, "{across} x {down} tiles, of {MAX_JXR_TILES}")
            }
            Self::BadResolution { across, down } => {
                write!(f, "{across} by {down} pixels an inch")
            }
            Self::TooLong { bytes } => {
                write!(f, "{bytes} bytes, more than an offset of 32 bits says")
            }
        }
    }
}

impl std::error::Error for JxrEncodeError {}

/// Encodes a raster as a JPEG XR file (T.832 Annex A).
///
/// [`JxrCoding::Lossless`] gives back every sample. [`JxrCoding::Lossy`] codes
/// every bit of what its quantizers leave, so how far a decode stands from the
/// source is set by them alone.
///
/// # Errors
///
/// [`JxrEncodeError`], when the source or the options describe no image that can
/// be encoded.
pub fn jxr_encode(source: &JxrSource<'_>, options: &JxrOptions) -> Result<Vec<u8>, JxrEncodeError> {
    let raster = samples::Raster::new(source)?;
    if let Some((across, down)) = options.resolution {
        if ![across, down].iter().all(|&v| v.is_finite() && v > 0.0) {
            return Err(JxrEncodeError::BadResolution { across, down });
        }
    }
    let grey = source.channels == JxrChannels::Gray;
    let (output, internal) = if grey {
        (OutputClrFmt::YOnly, InternalClrFmt::YOnly)
    } else {
        (OutputClrFmt::Rgb, InternalClrFmt::Yuv444)
    };
    let lossy = match options.coding {
        JxrCoding::Lossless => None,
        JxrCoding::Lossy(by) => Some(by),
    };
    let quantizers = lossy.map(|by| [by.luma, by.chroma[0], by.chroma[1]]);
    let quantizers = quantizers.as_ref().map(|by| &by[..]);
    let image = headers::of(source, options, (output, internal), quantizers)?;
    let image = coded_image(image, |scaled| raster.colours(scaled));

    let alpha = if source.channels.has_alpha() {
        let format = (OutputClrFmt::YOnly, InternalClrFmt::YOnly);
        let quantizers = lossy.and_then(|by| by.alpha).map(|by| [by]);
        let quantizers = quantizers.as_ref().map(|by| &by[..]);
        let alpha = headers::of(source, options, format, quantizers)?;
        Some(coded_image(alpha, |scaled| vec![raster.alpha(scaled)]))
    } else {
        None
    };
    let shown = container::Shown {
        orientation: options.orientation,
        resolution: options.resolution,
    };
    let format = container::pixel_format_of(source.channels, source.bits_per_component);
    let size = (source.width, source.height);
    container::write(format, size, shown, &image, alpha.as_deref())
        .map_err(|bytes| JxrEncodeError::TooLong { bytes })
}

/// `CODED_IMAGE( )` (8.2): the headers, 8.5's index table, and the tile packets
/// they locate.
///
/// `components` gives the samples in the internal colour format, eight times as
/// large where it is told the image is scaled (9.10.6).
fn coded_image(
    mut headers: CodedImageHeaders,
    components: impl FnOnce(bool) -> Vec<Vec<i32>>,
) -> Vec<u8> {
    let planes = components(headers.primary.scaled);
    let packets = coefficients::packets(&headers, planes);
    // 8.5.3 has the offsets a tile after another, and each tile's in the order
    // of its bands. The packets themselves come a band after another, which is
    // the order 8.7.1 reads them in: the start of the file is all of the image
    // at its smallest.
    let bands = packets.first().map_or(1, Vec::len);
    headers.index_offsets = vec![0; packets.len() * bands];
    let mut at = 0u64;
    for band in 0..bands {
        for (tile, packets) in packets.iter().enumerate() {
            headers.index_offsets[tile * bands + band] = at;
            at += packets[band].len() as u64;
        }
    }
    let mut w = BitWriter::default();
    headers::write(&headers, &mut w);
    let mut out = w.finish();
    out.reserve_exact(usize::try_from(at).unwrap_or(0));
    for band in 0..bands {
        for packets in &packets {
            out.extend_from_slice(&packets[band]);
        }
    }
    out
}
