//! JPEG 2000, the encoder: a raster in, a codestream out (ITU-T T.800).
//!
//! [`jpx_encode`] chains the forward halves of this module's stages: G.1's
//! level shift and F.4's analysis ([`super::wavelet`]), Annex D's coding
//! passes ([`super::tier1::encoder`]), B.9 and B.10's packets
//! ([`super::tier2::encoder`]) and Annex A's marker segments, which are here.
//! `docs/design/jpx-encoder.md` settles what it writes and why.
//!
//! # The headers are the decoder's own
//!
//! What a call asks for becomes a [`Codestream`], the type the parser fills,
//! before anything is coded. The tiles, resolutions, sub-bands, precincts and
//! code-blocks are then the ones [`super::tier2`] lays out from it, and the
//! marker segments are written from its fields. So the encoder has no second
//! copy of Annex B's geometry to drift from the decoder's — and a round trip
//! says nothing about that geometry, which `tests::encode_tier2` holds to
//! partitions worked by hand instead.
//!
//! # J.10's choices
//!
//! T.800 leaves an encoder a great deal, and J.10 publishes one encoder's
//! answers to all of it: the marker order (SIZ, QCD, COD), a `TNsot` that says
//! how many tile-parts there are, two guard bits, every coding pass down to
//! plane 0, the fewest `Lblock` increments, and D.4.2's termination. These are
//! this encoder's answers too, which is what lets nine samples be asked for a
//! hundred published bytes (`tests/jpx_annex_j.rs`).
//!
//! # Bounds
//!
//! The input is a caller's raster and not a file, so nothing here degrades: a
//! description that is not an encodable image is refused by name
//! ([`JpxEncodeError`]) before anything is coded, wherever that can be known.
//! No sample budget is charged, for `png_encode`'s reason — a decoder's
//! ceiling is against a hostile header — and the partition is held to
//! [`MAX_JPX_CODE_BLOCKS`], because it is the caller's parameter.

use super::codestream::{
    marker, Cod, Codestream, CodingStyle, Component, Progression, Quant, QuantStyle, Siz,
};
use super::tier1;
use super::tier2::encoder::{PacketWriter, Share};
use super::tier2::{self, TileComponent};
use super::wavelet::{analyse, forward_level_shift, from_samples, Arith, Band, Exact, Plane};
use super::{MAX_JPX_CODE_BLOCKS, MAX_JPX_COMPONENTS, MAX_JPX_LEVELS, MAX_JPX_PRECISION};

/// A raster to be encoded: the caller's buffer, and what is in it.
///
/// A sample is one byte up to eight bits of precision and two, big-endian,
/// above, and holds the value itself, not one scaled to fill the byte. That is
/// the layout of [`super::JpxImage::samples`] at eight and at sixteen bits.
#[derive(Clone, Copy, Debug)]
pub struct JpxSource<'a> {
    pub width: u32,
    pub height: u32,
    /// Samples a pixel, interleaved: 1 to 64.
    pub components: u16,
    /// Bits a sample, 1 to 16, which is as deep as this crate decodes.
    pub precision: u8,
    /// Whether a sample is two's complement, `-2^(precision - 1)` to
    /// `2^(precision - 1) - 1`, rather than `0` to `2^precision - 1`.
    pub signed: bool,
    /// Bytes from the start of one row to the start of the next. At least a
    /// row's own; more means the buffer is padded and each row's tail is not
    /// read.
    pub stride: usize,
    pub data: &'a [u8],
}

/// How to code it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JpxOptions {
    /// Decomposition levels, 0 to 32 (T.800 Table A.15): how many times the
    /// image is halved, and so how many smaller sizes a decoder can stop at.
    pub levels: u8,
    /// A code-block's width and height as exponents of two (`xcb` and `ycb`,
    /// Table A.18): 2 to 10 each, 12 together. It is made smaller where a
    /// precinct is ((B-17), (B-18)).
    pub code_block: (u8, u8),
}

impl Default for JpxOptions {
    /// Five levels and 64 by 64 code-blocks, the largest square Table A.18
    /// allows.
    fn default() -> JpxOptions {
        JpxOptions {
            levels: 5,
            code_block: (6, 6),
        }
    }
}

/// Why a raster could not be encoded. Every variant is the caller describing
/// its own buffer or its own intent wrongly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpxEncodeError {
    /// No pixels.
    BadDimensions { width: u32, height: u32 },
    /// No components, or more than the 64 this crate decodes.
    BadComponents(u16),
    /// Outside 1 to 16 bits.
    BadPrecision(u8),
    /// The stride is shorter than one row of pixels.
    ShortStride { stride: usize, row_bytes: u64 },
    /// The buffer ends before the last row does.
    ShortData { have: usize, need: u64 },
    /// A sample the precision and signedness do not hold, at column `x` and
    /// row `y` of the raster.
    SampleOutOfRange {
        x: u32,
        y: u32,
        component: u16,
        value: i32,
    },
    /// More decomposition levels than Table A.15's 32.
    BadLevels(u8),
    /// A code-block Table A.18 does not allow, as its two exponents.
    BadCodeBlock { width: u8, height: u8 },
    /// The partition is into more than 4 194 304 precincts and code-blocks,
    /// more than this crate would lay out to read it back.
    TooManyCodeBlocks,
    /// A tile coded to more bytes than `Psot`'s 32 bits count (A.4.2).
    TileTooLong { tile: u32, bytes: u64 },
}

impl core::fmt::Display for JpxEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadDimensions { width, height } => {
                write!(f, "{width} x {height} is not an encodable image")
            }
            Self::BadComponents(count) => {
                write!(f, "{count} components, of 1 to {MAX_JPX_COMPONENTS}")
            }
            Self::BadPrecision(bits) => {
                write!(f, "{bits} bits a sample, of 1 to {MAX_JPX_PRECISION}")
            }
            Self::ShortStride { stride, row_bytes } => {
                write!(f, "a stride of {stride} for rows of {row_bytes} bytes")
            }
            Self::ShortData { have, need } => {
                write!(f, "{have} bytes of raster, {need} needed")
            }
            Self::SampleOutOfRange {
                x,
                y,
                component,
                value,
            } => write!(
                f,
                "component {component} of pixel ({x}, {y}) is {value}, past the stated precision"
            ),
            Self::BadLevels(levels) => {
                write!(f, "{levels} decomposition levels, of {MAX_JPX_LEVELS}")
            }
            Self::BadCodeBlock { width, height } => {
                write!(f, "code-block exponents {width} and {height}")
            }
            Self::TooManyCodeBlocks => {
                write!(
                    f,
                    "more than {MAX_JPX_CODE_BLOCKS} precincts and code-blocks"
                )
            }
            Self::TileTooLong { tile, bytes } => {
                write!(f, "tile {tile} is {bytes} bytes, more than Psot can say")
            }
        }
    }
}

impl std::error::Error for JpxEncodeError {}

/// Encodes a raster as a JPEG 2000 codestream (T.800 Annex A).
///
/// The reversible path: the 5/3 wavelet and every bit-plane of every
/// coefficient, so a decode is the source, sample for sample.
///
/// # Errors
///
/// [`JpxEncodeError`], when the source or the options describe no image that
/// can be encoded.
pub fn jpx_encode(source: &JpxSource<'_>, options: &JpxOptions) -> Result<Vec<u8>, JpxEncodeError> {
    let mut stream = headers(source, options)?;
    let count = tile_count(&stream.siz);
    let partition = (0..count).try_fold(0u64, |total, t| {
        Some(total + tier2::partition_size(&stream, t))
            .filter(|&total| total <= MAX_JPX_CODE_BLOCKS)
    });
    if partition.is_none() {
        return Err(JpxEncodeError::TooManyCodeBlocks);
    }
    let raster = Raster::new(source)?;

    let tiles = (0..count)
        .map(|t| code_tile(&stream, &raster, t))
        .collect::<Result<Vec<_>, _>>()?;
    // The guard bits come from the coefficients, so the main header is
    // written after they are coded.
    stream.qcd.guard_bits = guard_bits(&stream.qcd, &tiles);

    let mut out = main_header(&stream);
    for (t, tile) in (0u32..).zip(&tiles) {
        let data = packets(&stream, tile);
        tile_part(t, &data, &mut out)?;
    }
    out.extend_from_slice(&marker::EOC.to_be_bytes());
    Ok(out)
}

/// How many tiles A.5.1's grid has.
fn tile_count(siz: &Siz) -> u32 {
    siz.tiles_x * siz.tiles_y
}

/// The headers the call asks for, or what is wrong with it.
///
/// The guard bits are J.10's two until the coefficients are known.
fn headers(
    source: &JpxSource<'_>,
    options: &JpxOptions,
) -> Result<Codestream<'static>, JpxEncodeError> {
    let &JpxSource {
        width,
        height,
        components,
        precision,
        signed,
        ..
    } = source;
    if width == 0 || height == 0 {
        return Err(JpxEncodeError::BadDimensions { width, height });
    }
    if components == 0 || u32::from(components) > MAX_JPX_COMPONENTS {
        return Err(JpxEncodeError::BadComponents(components));
    }
    if !(1..=MAX_JPX_PRECISION).contains(&precision) {
        return Err(JpxEncodeError::BadPrecision(precision));
    }
    if options.levels > MAX_JPX_LEVELS {
        return Err(JpxEncodeError::BadLevels(options.levels));
    }
    let (cb_width, cb_height) = options.code_block;
    let legal = 2..=10;
    if !legal.contains(&cb_width) || !legal.contains(&cb_height) || cb_width + cb_height > 12 {
        return Err(JpxEncodeError::BadCodeBlock {
            width: cb_width,
            height: cb_height,
        });
    }

    let components = usize::from(components);
    Ok(Codestream {
        short_tiles: Vec::new(),
        siz: Siz {
            xsiz: width,
            ysiz: height,
            xosiz: 0,
            yosiz: 0,
            xtsiz: width,
            ytsiz: height,
            xtosiz: 0,
            ytosiz: 0,
            components: vec![
                Component {
                    precision,
                    signed,
                    dx: 1,
                    dy: 1,
                };
                components
            ],
            tiles_x: 1,
            tiles_y: 1,
        },
        cod: Cod {
            progression: Progression::Lrcp,
            layers: 1,
            mct: false,
            sop: false,
            eph: false,
            style: CodingStyle {
                levels: options.levels,
                cb_width,
                cb_height,
                cb_style: 0,
                reversible: true,
                precincts: Vec::new(),
            },
        },
        coc: vec![None; components],
        qcd: Quant {
            style: QuantStyle::None,
            guard_bits: GUARD_BITS,
            steps: reversible_exponents(precision, options.levels),
        },
        qcc: vec![None; components],
        rgn: vec![None; components],
        poc: None,
        tile_parts: Vec::new(),
        ppm: None,
        registration: None,
    })
}

/// J.10's guard bits, and the fewest this encoder writes.
const GUARD_BITS: u8 = 2;

/// (E-10)'s exponents for the reversible path, a sub-band each in F.3.1's
/// order: the precision, and Table E.1's gain — a bit for each direction the
/// band is high-pass in.
fn reversible_exponents(precision: u8, levels: u8) -> Vec<(u8, u16)> {
    let of = |gain: u8| (precision + gain, 0);
    core::iter::once(of(0))
        .chain((0..levels).flat_map(|_| [of(1), of(1), of(2)]))
        .collect()
}

// --- the raster -----------------------------------------------------------

/// The caller's buffer, held to its own description.
struct Raster<'a> {
    source: &'a JpxSource<'a>,
    /// Bytes a sample.
    wide: bool,
    /// The values the precision and signedness hold.
    range: core::ops::RangeInclusive<i32>,
}

impl<'a> Raster<'a> {
    fn new(source: &'a JpxSource<'a>) -> Result<Raster<'a>, JpxEncodeError> {
        let wide = source.precision > 8;
        // At most 2^32 pixels of 64 samples of two bytes.
        let row_bytes =
            u64::from(source.width) * u64::from(source.components) * (1 + u64::from(wide));
        if (source.stride as u64) < row_bytes {
            return Err(JpxEncodeError::ShortStride {
                stride: source.stride,
                row_bytes,
            });
        }
        let need = (source.stride as u64)
            .saturating_mul(u64::from(source.height) - 1)
            .saturating_add(row_bytes);
        if (source.data.len() as u64) < need {
            return Err(JpxEncodeError::ShortData {
                have: source.data.len(),
                need,
            });
        }
        let half = 1i32 << (source.precision - 1);
        Ok(Raster {
            source,
            wide,
            range: if source.signed {
                -half..=half - 1
            } else {
                0..=2 * half - 1
            },
        })
    }

    /// Component `c`'s sample at column `x` and row `y`.
    fn sample(&self, x: u32, y: u32, c: usize) -> Result<i32, JpxEncodeError> {
        let source = self.source;
        let place = x as usize * usize::from(source.components) + c;
        let at = y as usize * source.stride + place * (1 + usize::from(self.wide));
        // `Raster::new` held every one of these inside the buffer.
        let value = if self.wide {
            let bytes = [source.data[at], source.data[at + 1]];
            if source.signed {
                i32::from(i16::from_be_bytes(bytes))
            } else {
                i32::from(u16::from_be_bytes(bytes))
            }
        } else if source.signed {
            i32::from(source.data[at] as i8)
        } else {
            i32::from(source.data[at])
        };
        if !self.range.contains(&value) {
            return Err(JpxEncodeError::SampleOutOfRange {
                x,
                y,
                component: c as u16,
                value,
            });
        }
        Ok(value)
    }

    /// Component `c` of tile `t`: the raster at the component's own grid
    /// points inside the tile (B.2, (B-12)).
    fn tile_component(&self, siz: &Siz, t: u32, c: usize) -> Result<Plane, JpxEncodeError> {
        let (x0, y0, x1, y1) = siz.tile_component_bounds(t, c);
        let (width, height) = (x1 - x0, y1 - y0);
        let mut samples = Vec::with_capacity(width as usize * height as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                samples.push(self.sample(x, y, c)?);
            }
        }
        Ok(Plane {
            x0,
            y0,
            width,
            height,
            samples,
        })
    }
}

// --- tiles ----------------------------------------------------------------

/// One code-block as tier-1 left it.
struct CodedBlock {
    /// Its sub-band's place in F.3.1's order, which is its place in the QCD.
    band: usize,
    /// The bit-planes its largest coefficient needs. None for a block of
    /// zeros, which no packet includes.
    planes: u32,
    passes: u32,
    bytes: Vec<u8>,
}

/// One precinct: each sub-band's code-blocks across and down, and all of
/// them, band after band and each band in raster order.
struct CodedPrecinct {
    grids: Vec<(u32, u32)>,
    blocks: Vec<CodedBlock>,
}

/// A tile's precincts, by component and resolution.
type CodedTile = Vec<Vec<Vec<CodedPrecinct>>>;

fn code_tile(
    stream: &Codestream<'_>,
    raster: &Raster<'_>,
    t: u32,
) -> Result<CodedTile, JpxEncodeError> {
    // The whole partition is inside the budget already.
    let mut budget = MAX_JPX_CODE_BLOCKS;
    let tile = tier2::build_tile(stream, t, t as u16, &mut budget)
        .map_err(|_| JpxEncodeError::TooManyCodeBlocks)?;
    let mut planes = (0..tile.components.len())
        .map(|c| raster.tile_component(&stream.siz, t, c))
        .collect::<Result<Vec<_>, _>>()?;
    for (plane, component) in planes.iter_mut().zip(&stream.siz.components) {
        forward_level_shift(plane, component.precision, component.signed);
    }
    Ok(tile
        .components
        .iter()
        .zip(&planes)
        .map(|(layout, plane)| code_component(stream, layout, plane))
        .collect())
}

/// One tile-component analysed and each of its code-blocks coded, by
/// resolution and precinct.
fn code_component(
    stream: &Codestream<'_>,
    layout: &TileComponent,
    plane: &Plane,
) -> Vec<Vec<CodedPrecinct>> {
    let bands: Vec<Band<i32>> = analyse::<Exact>(from_samples(plane), stream.cod.style.levels)
        .iter()
        .map(|band| band.indices(Exact::sample))
        .collect();
    let mut first = 0;
    layout
        .resolutions
        .iter()
        .map(|resolution| {
            let from = first;
            first += resolution.bands.len();
            (0..resolution.pw as usize * resolution.ph as usize)
                .map(|p| {
                    let mut precinct = CodedPrecinct {
                        grids: Vec::with_capacity(resolution.bands.len()),
                        blocks: Vec::new(),
                    };
                    for ((index, band), layout) in
                        (from..).zip(&bands[from..]).zip(&resolution.bands)
                    {
                        debug_assert_eq!(
                            (band.orientation, band.level),
                            (layout.orientation, layout.level)
                        );
                        let own = &layout.precincts[p];
                        precinct.grids.push((own.w, own.h));
                        precinct.blocks.extend(
                            own.blocks
                                .iter()
                                .map(|block| code_block(index, band, block)),
                        );
                    }
                    precinct
                })
                .collect()
        })
        .collect()
}

/// The coefficients of `block` out of sub-band `band`, the `index`th of its
/// tile-component, through tier-1.
fn code_block(index: usize, band: &Band<i32>, block: &tier2::CodeBlock) -> CodedBlock {
    let (w, h) = (block.width() as usize, block.height() as usize);
    let plane = &band.plane;
    let left = (block.x0 - plane.x0) as usize;
    let mut values = Vec::with_capacity(w * h);
    for y in block.y0..block.y1 {
        let start = (y - plane.y0) as usize * plane.width as usize + left;
        values.extend_from_slice(&plane.samples[start..start + w]);
    }
    let largest = values.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
    let planes = u32::BITS - largest.leading_zeros();
    let (bytes, passes) = tier1::encoder::encode_code_block(
        &values,
        w,
        h,
        planes,
        band.orientation,
        tier1::CodingStyle::default(),
    );
    CodedBlock {
        band: index,
        planes,
        passes,
        bytes,
    }
}

/// The guard bits the codestream signals: J.10's two, or as many more as the
/// largest coefficient of any sub-band needs.
///
/// (E-2) gives a band `Mb = G + exponent - 1` magnitude bit-planes. Two guard
/// bits are what the 5/3's filters ask for, their magnitudes summing under
/// four, and its floors can put a coefficient past them: each rounds a value
/// by less than one, which in an image of one bit is as much as a sample. It
/// is a few planes at the deepest decomposition an image can be given and
/// never reaches the seven that `Sqcd` holds.
fn guard_bits(quant: &Quant, tiles: &[CodedTile]) -> u8 {
    let needed = tiles
        .iter()
        .flatten()
        .flatten()
        .flatten()
        .flat_map(|precinct| &precinct.blocks)
        .map(|block| (block.planes + 1).saturating_sub(u32::from(quant.steps[block.band].0)))
        .max()
        .unwrap_or(0);
    debug_assert!(needed <= 7, "{needed} guard bits do not fit Sqcd");
    GUARD_BITS.max(needed as u8)
}

/// A tile's packets, B.12.1.1's order: layer, resolution, component,
/// precinct.
fn packets(stream: &Codestream<'_>, tile: &CodedTile) -> Vec<u8> {
    let quant = &stream.qcd;
    let mut writers: Vec<Vec<Vec<PacketWriter>>> = tile
        .iter()
        .map(|component| {
            component
                .iter()
                .map(|precincts| {
                    precincts
                        .iter()
                        .map(|precinct| {
                            let zero_planes: Vec<u32> = precinct
                                .blocks
                                .iter()
                                .map(|block| {
                                    let mb = u32::from(quant.guard_bits)
                                        + u32::from(quant.steps[block.band].0)
                                        - 1;
                                    mb - block.planes
                                })
                                .collect();
                            PacketWriter::new(&precinct.grids, &zero_planes)
                        })
                        .collect()
                })
                .collect()
        })
        .collect();
    let mut data = Vec::new();
    for r in 0..=usize::from(stream.cod.style.levels) {
        for (component, writers) in tile.iter().zip(&mut writers) {
            for (precinct, writer) in component[r].iter().zip(&mut writers[r]) {
                let shares: Vec<Share<'_>> = precinct
                    .blocks
                    .iter()
                    .map(|block| Share {
                        passes: block.passes,
                        bytes: &block.bytes,
                    })
                    .collect();
                writer.write(0, &shares, &mut data);
            }
        }
    }
    data
}

// --- marker segments (Annex A) --------------------------------------------

/// One marker segment: the marker, a length that counts itself, the body.
fn segment(out: &mut Vec<u8>, code: u16, body: &[u8]) {
    out.extend_from_slice(&code.to_be_bytes());
    // The longest here is SIZ's, 38 bytes and three a component.
    out.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
    out.extend_from_slice(body);
}

/// SOC, then SIZ, QCD and COD, the order J.10 has them in.
fn main_header(stream: &Codestream<'_>) -> Vec<u8> {
    let mut out = marker::SOC.to_be_bytes().to_vec();
    segment(&mut out, marker::SIZ, &siz_body(&stream.siz));
    segment(&mut out, marker::QCD, &qcd_body(&stream.qcd));
    segment(&mut out, marker::COD, &cod_body(&stream.cod));
    out
}

/// A.5.1's fields after `Lsiz`. `Rsiz` is 0: no profile is claimed.
fn siz_body(siz: &Siz) -> Vec<u8> {
    let mut body = 0u16.to_be_bytes().to_vec();
    for field in [
        siz.xsiz, siz.ysiz, siz.xosiz, siz.yosiz, siz.xtsiz, siz.ytsiz, siz.xtosiz, siz.ytosiz,
    ] {
        body.extend_from_slice(&field.to_be_bytes());
    }
    body.extend_from_slice(&(siz.components.len() as u16).to_be_bytes());
    for component in &siz.components {
        let depth = u8::from(component.signed) << 7 | (component.precision - 1);
        body.extend_from_slice(&[depth, component.dx, component.dy]);
    }
    body
}

/// A.6.4's fields after `Lqcd`: the guard bits and the style, then each
/// sub-band's exponent, in Table A.29's place.
fn qcd_body(quant: &Quant) -> Vec<u8> {
    let mut body = vec![quant.guard_bits << 5];
    body.extend(quant.steps.iter().map(|(exponent, _)| exponent << 3));
    body
}

/// A.6.1's fields after `Lcod`.
fn cod_body(cod: &Cod) -> Vec<u8> {
    let style = &cod.style;
    // Scod: default precincts, no SOP and no EPH. Then the progression order.
    let mut body = vec![0, 0];
    body.extend_from_slice(&cod.layers.to_be_bytes());
    body.push(u8::from(cod.mct));
    body.extend_from_slice(&[
        style.levels,
        style.cb_width - 2,
        style.cb_height - 2,
        style.cb_style,
        // Table A.20: 1 is the reversible 5/3.
        u8::from(style.reversible),
    ]);
    body
}

/// A tile as its one tile-part: SOT, SOD and the packets.
fn tile_part(t: u32, data: &[u8], out: &mut Vec<u8>) -> Result<(), JpxEncodeError> {
    let length = tile_part_length(t, data.len() as u64)?;
    // Isot, Psot, TPsot, and a TNsot that says this one is all there are.
    let mut body = (t as u16).to_be_bytes().to_vec();
    body.extend_from_slice(&length.to_be_bytes());
    body.extend_from_slice(&[0, 1]);
    segment(out, marker::SOT, &body);
    out.extend_from_slice(&marker::SOD.to_be_bytes());
    out.extend_from_slice(data);
    Ok(())
}

/// `Psot` (A.4.2): the tile-part from the first byte of SOT to the last of
/// `data` bytes of packets.
pub(super) fn tile_part_length(tile: u32, data: u64) -> Result<u32, JpxEncodeError> {
    let bytes = data + TILE_PART_HEADER;
    u32::try_from(bytes).map_err(|_| JpxEncodeError::TileTooLong { tile, bytes })
}

/// SOT's twelve bytes and SOD's two.
const TILE_PART_HEADER: u64 = 14;
