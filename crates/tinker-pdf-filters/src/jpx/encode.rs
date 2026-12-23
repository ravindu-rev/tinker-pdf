//! JPEG 2000, the encoder: a raster in, a codestream or a JP2 file out (ITU-T
//! T.800).
//!
//! [`jpx_encode`] chains the forward halves of this module's stages: G.1's
//! level shift and F.4's analysis ([`super::wavelet`]), Annex D's coding
//! passes ([`super::tier1::encoder`]), B.9 and B.10's packets
//! ([`super::tier2::encoder`]) and Annex A's marker segments and Annex I's
//! boxes, which are here.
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
    marker, Cod, Codestream, CodingStyle, Component, PartIndex, Progression, Quant, QuantStyle, Siz,
};
use super::colour::forward_mct;
use super::rate::{self, Candidate};
use super::tier1::{self, encoder};
use super::tier2::encoder::{PacketWriter, Share};
use super::tier2::{self, TileComponent};
use super::wavelet::{
    analyse, forward_level_shift, from_samples, Analysis, Band, Exact, Fixed, Plane,
};
use super::{
    JpxColour, MAX_JPX_CODE_BLOCKS, MAX_JPX_COMPONENTS, MAX_JPX_LEVELS, MAX_JPX_PRECISION,
    MAX_JPX_TILES,
};

/// A raster to be encoded: the caller's buffer, and what is in it.
///
/// Its pixels are the points of T.800's reference grid that the image area
/// covers (B.2), and it holds a sample of every component for each, whatever
/// separation a component is given ([`JpxOptions::subsampling`]).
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
    /// What the components mean. A JP2 file says so ([`JpxContainer::Jp2`]); a
    /// bare codestream has nowhere to, and is the same whatever this is.
    pub colour: JpxColour,
    /// Bytes from the start of one row to the start of the next. At least a
    /// row's own; more means the buffer is padded and each row's tail is not
    /// read.
    pub stride: usize,
    pub data: &'a [u8],
}

/// Which of T.800's two paths codes the samples.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum JpxCoding {
    /// The 5/3 wavelet in integers and no quantisation: a decode is the source
    /// exactly.
    #[default]
    Reversible,
    /// The 9/7 wavelet, each sub-band quantised in the step named for it.
    Irreversible(JpxSteps),
}

/// The irreversible path's quantisation steps, in the two forms a QCD marker
/// carries (T.800 Table A.28).
///
/// There is no quality number, for [`crate::jpeg_encode`]'s reason: no
/// published document says what one means, and what the format carries is the
/// steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JpxSteps {
    /// "Scalar derived": the lowest sub-band's step, from which (E-5) derives
    /// every other's: the same mantissa, and an exponent one less for each
    /// resolution above the first.
    Derived(JpxStep),
    /// "Scalar expounded": a step for each sub-band, in the order of F.3.1 —
    /// the lowest LL, then HL, LH and HH of each resolution from the second
    /// up, so `3 * levels + 1` of them.
    Expounded(Vec<JpxStep>),
}

/// One sub-band's quantisation step as (E-3) writes it: `2^(R - exponent) *
/// (1 + mantissa / 2048)`, where `R` is the precision, and a bit more for each
/// direction the band is high-pass in (Table E.1).
///
/// So the same exponent divides every sub-band's nominal range into the same
/// number of steps, `2^exponent` of them. In the lowest sub-band an exponent
/// equal to the precision, with no mantissa, is a step of one sample unit, and
/// each one more halves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JpxStep {
    /// 0 to 31.
    pub exponent: u8,
    /// 0 to 2047.
    pub mantissa: u16,
}

/// What the codestream is wrapped in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JpxContainer {
    /// Nothing: the codestream of T.800 Annex A.
    #[default]
    Codestream,
    /// The JP2 file of Annex I, which says what the components mean: red, green
    /// and blue in sRGB, or grey, of unsigned samples, those being the two an
    /// enumerated `colr` names that a [`JpxSource`] can be.
    Jp2,
}

/// The order a tile's packets are written in (T.800 Table A.16 and B.12.1).
/// It changes what a reader who stops early has, and nothing of what one who
/// reads it all does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JpxProgression {
    /// Layer, resolution, component, position: every sub-band a little better
    /// at each layer.
    #[default]
    Lrcp,
    /// Resolution, layer, component, position: the smaller sizes first, each
    /// whole.
    Rlcp,
    /// Resolution, position, component, layer. Every separation has to be a
    /// power of two (B.12.1.3).
    Rpcl,
    /// Position, component, resolution, layer: from the top of the tile down.
    /// Every separation has to be a power of two (B.12.1.4).
    Pcrl,
    /// Component, position, resolution, layer.
    Cprl,
}

/// Where the image and its tiles stand on the reference grid (T.800 B.2 and
/// B.3, SIZ's offsets and tile size).
///
/// The default is an image at the grid's origin in one tile. A tile is coded
/// on its own, so a reader of a part of a tiled image reads the tiles it
/// needs; an offset puts the image where another codestream's grid has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JpxGrid {
    /// The image area's top-left corner, `XOsiz` and `YOsiz`.
    pub image_offset: (u32, u32),
    /// A tile's width and height, `XTsiz` and `YTsiz`, or `None` for one tile
    /// that covers the image.
    pub tile_size: Option<(u32, u32)>,
    /// The first tile's top-left corner, `XTOsiz` and `YTOsiz`: not past the
    /// image's, and within a tile of it.
    pub tile_offset: (u32, u32),
}

/// How to code it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JpxOptions {
    pub coding: JpxCoding,
    /// Whether the first three components are turned into a luminance and two
    /// chrominances before the wavelet (T.800 Annex G), by the reversible
    /// transform or the irreversible one as `coding` has it. It is worth
    /// asking for where they are a red, a green and a blue, and needs three.
    pub component_transform: bool,
    /// Decomposition levels, 0 to 32 (T.800 Table A.15): how many times the
    /// image is halved, and so how many smaller sizes a decoder can stop at.
    pub levels: u8,
    /// A code-block's width and height as exponents of two (`xcb` and `ycb`,
    /// Table A.18): 2 to 10 each, 12 together. It is made smaller where a
    /// precinct is ((B-17), (B-18)).
    pub code_block: (u8, u8),
    /// Each resolution's precinct width and height as exponents of two (`PPx`
    /// and `PPy`, Table A.21), the lowest resolution first, so `levels + 1` of
    /// them: 1 to 15 each, and 0 in the lowest resolution alone. Empty is 15
    /// for all of them, which leaves a resolution whole up to 32 768 samples.
    ///
    /// A precinct is what one packet holds of a resolution, so small ones let a
    /// reader of a window read the packets it needs, at a header a precinct.
    pub precincts: Vec<(u8, u8)>,
    pub progression: JpxProgression,
    /// The quality layers before the last, each as its byte budget (T.800 B.8):
    /// the most the codestream may come to when it is cut after that layer —
    /// the headers, the packets of the layers up to it, and EOC. The boxes of a
    /// JP2 file are not counted. Empty is one layer.
    ///
    /// Each layer takes the coding passes that improve the image most for their
    /// bytes, over every tile at once, until its budget is met. The last layer
    /// takes all that is left, passes that improve nothing among them, and has
    /// no budget, so the whole codestream decodes as one of a single layer does.
    /// Budgets may not fall from one layer to the next, and each has to hold the
    /// headers and a byte a packet.
    pub layers: Vec<u64>,
    pub grid: JpxGrid,
    /// Each component's horizontal and vertical separation on the reference
    /// grid, `XRsiz` and `YRsiz`, 1 to 255; empty is 1 and 1 for all of them.
    ///
    /// A component of separation 2 and 2 is coded at a quarter of the samples:
    /// the raster's own at every second column and row of the grid, the points
    /// B.2 puts them at. Nothing is averaged, so a caller who wants a filter
    /// runs it first. The factors are named and never inferred, as
    /// [`crate::JpegSampling`]'s are.
    pub subsampling: Vec<(u8, u8)>,
    pub container: JpxContainer,
}

impl Default for JpxOptions {
    /// Reversible, no component transform, five levels, 64 by 64 code-blocks,
    /// the largest square Table A.18 allows, no precincts named, one layer in
    /// layer order, and one tile at the origin with every component at full
    /// size, as a bare codestream.
    fn default() -> JpxOptions {
        JpxOptions {
            coding: JpxCoding::Reversible,
            component_transform: false,
            levels: 5,
            code_block: (6, 6),
            precincts: Vec::new(),
            progression: JpxProgression::Lrcp,
            layers: Vec::new(),
            grid: JpxGrid::default(),
            subsampling: Vec::new(),
            container: JpxContainer::Codestream,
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
    /// Precincts that are not one size for each resolution.
    PrecinctCount { have: usize, need: usize },
    /// A precinct Table A.21 does not allow, as its two exponents: past 15, or
    /// 0 above the lowest resolution, whose sub-bands would hold half a sample
    /// of it (B.6).
    BadPrecinct {
        resolution: usize,
        width: u8,
        height: u8,
    },
    /// The image area ends past the reference grid's 2^32 - 1.
    PastGrid { offset: (u32, u32) },
    /// A tile with no width or no height.
    BadTileSize { width: u32, height: u32 },
    /// A tile grid that begins past the image's corner ((B-3)), or whose first
    /// tile ends before it ((B-4)).
    BadTileOffset { offset: (u32, u32) },
    /// More tiles than A.5.1's 65 535.
    TooManyTiles { across: u32, down: u32 },
    /// Separations that are not one pair for each component.
    SubsamplingCount { have: usize, need: usize },
    /// A component separated by zero.
    BadSubsampling { component: u16 },
    /// A component transform asked of fewer than three components.
    TransformComponents(u16),
    /// A component transform asked of three components that are not all at one
    /// separation, and so have no pixel in common (G.2, G.3).
    TransformSeparations,
    /// A quantisation step whose exponent or mantissa is past what a QCD holds
    /// of either (Table A.30); `band` is its place among the steps.
    BadStep {
        band: usize,
        exponent: u8,
        mantissa: u16,
    },
    /// Expounded steps that are not one for each sub-band.
    StepCount { have: usize, need: usize },
    /// A derived step whose exponent (E-5) would take below zero in the
    /// highest resolution: it needs at least one less than the levels.
    DerivedExponent { exponent: u8, levels: u8 },
    /// A component whose separation is not a power of two in one of the two
    /// progression orders that need it to be.
    ProgressionSeparation { component: u16 },
    /// More layers than `SGcod`'s 65 535.
    TooManyLayers(usize),
    /// A layer whose budget is less than the layer's before it.
    LayerBelowLast { layer: usize },
    /// A layer whose budget does not hold the headers and one empty packet for
    /// each precinct of each layer up to it, which are `need` bytes.
    LayerBudget {
        layer: usize,
        budget: u64,
        need: u64,
    },
    /// The partition is into more than 4 194 304 precincts, code-blocks and
    /// packets, and places a position-driven progression order looks for a
    /// precinct at: more than this crate would lay out to read it back.
    TooManyCodeBlocks,
    /// A colour a JP2 file's enumerated `colr` has no value for that a source
    /// can be (Table I.10): anything but sRGB and greyscale.
    UnnamedColour(JpxColour),
    /// A colour of so many components given another number of them.
    ColourComponents { colour: JpxColour, components: u16 },
    /// Signed samples in a JP2 file, both of whose colours are of unsigned ones
    /// alone (Table I.10).
    SignedColour,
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
            Self::PrecinctCount { have, need } => {
                write!(f, "{have} precinct sizes for {need} resolutions")
            }
            Self::BadPrecinct {
                resolution,
                width,
                height,
            } => write!(
                f,
                "precinct exponents {width} and {height} at resolution {resolution}"
            ),
            Self::PastGrid { offset: (x, y) } => {
                write!(f, "an image from ({x}, {y}) ends past the reference grid")
            }
            Self::BadTileSize { width, height } => write!(f, "tiles of {width} x {height}"),
            Self::BadTileOffset { offset: (x, y) } => {
                write!(f, "a tile grid from ({x}, {y}) whose first tile misses the image")
            }
            Self::TooManyTiles { across, down } => {
                write!(f, "{across} x {down} tiles, of {MAX_JPX_TILES}")
            }
            Self::SubsamplingCount { have, need } => {
                write!(f, "{have} separations for {need} components")
            }
            Self::BadSubsampling { component } => {
                write!(f, "component {component} separated by zero")
            }
            Self::TransformSeparations => {
                write!(f, "a component transform of components at different separations")
            }
            Self::TransformComponents(count) => {
                write!(f, "a component transform of {count} components, not three")
            }
            Self::BadStep {
                band,
                exponent,
                mantissa,
            } => write!(
                f,
                "sub-band {band}'s step has exponent {exponent} of 31 and mantissa {mantissa} of 2047"
            ),
            Self::StepCount { have, need } => {
                write!(f, "{have} quantisation steps for {need} sub-bands")
            }
            Self::DerivedExponent { exponent, levels } => {
                write!(f, "a derived exponent of {exponent} over {levels} levels")
            }
            Self::ProgressionSeparation { component } => write!(
                f,
                "component {component}'s separation is no power of two, which this progression \
                 order needs"
            ),
            Self::TooManyLayers(layers) => write!(f, "{layers} layers, of 65535"),
            Self::LayerBelowLast { layer } => {
                write!(f, "layer {layer}'s budget is below the layer's before it")
            }
            Self::LayerBudget {
                layer,
                budget,
                need,
            } => write!(
                f,
                "a budget of {budget} bytes for layer {layer}, whose headers are {need}"
            ),
            Self::TooManyCodeBlocks => {
                write!(
                    f,
                    "more than {MAX_JPX_CODE_BLOCKS} precincts, code-blocks and packets"
                )
            }
            Self::UnnamedColour(colour) => {
                write!(f, "a JP2 file has no enumerated colour for {colour:?}")
            }
            Self::ColourComponents { colour, components } => {
                write!(f, "{colour:?} in {components} components")
            }
            Self::SignedColour => write!(f, "signed samples in a JP2 file's colour"),
            Self::TileTooLong { tile, bytes } => {
                write!(f, "tile {tile} is {bytes} bytes, more than Psot can say")
            }
        }
    }
}

impl std::error::Error for JpxEncodeError {}

/// Encodes a raster as a JPEG 2000 codestream (T.800 Annex A), bare or in a JP2
/// file (Annex I).
///
/// [`JpxCoding::Reversible`] codes every bit-plane of every coefficient, so a
/// decode is the source, sample for sample. [`JpxCoding::Irreversible`] codes
/// every bit-plane of what its steps leave, so how far a decode stands from
/// the source is set by them alone; `docs/design/jpx-encoder.md`, "The
/// irreversible bound", works out the most it can be.
///
/// # Errors
///
/// [`JpxEncodeError`], when the source or the options describe no image that
/// can be encoded.
pub fn jpx_encode(source: &JpxSource<'_>, options: &JpxOptions) -> Result<Vec<u8>, JpxEncodeError> {
    let boxes = match options.container {
        JpxContainer::Codestream => None,
        JpxContainer::Jp2 => Some(colour_value(source)?),
    };
    let mut plan = Plan::new(source, options)?;
    let count = tile_count(&plan.stream.siz);
    let precincts = partition(&plan.stream, count)?;
    // The headers' size is known before a coefficient is: what the guard bits
    // change in them is three bits.
    let headers = main_header(&plan.stream).len() as u64
        + u64::from(count) * TILE_PART_HEADER
        + marker::EOC.to_be_bytes().len() as u64;
    let budgets = budgets(&options.layers, headers, precincts)?;
    let raster = Raster::new(source)?;

    let tiles = (0..count)
        .map(|t| code_tile(&plan, &raster, t))
        .collect::<Result<Vec<_>, _>>()?;
    // The guard bits come from the coefficients, so the main header is
    // written after they are coded.
    plan.stream.qcd.guard_bits = guard_bits(&plan.steps, &tiles);

    let mut out = main_header(&plan.stream);
    let packets = packets(&plan, &tiles, &budgets, headers);
    for ((t, tile), packets) in (0u32..).zip(&tiles).zip(&packets) {
        tile_part(t, &tile_data(&plan.stream.cod, tile, packets), &mut out)?;
    }
    out.extend_from_slice(&marker::EOC.to_be_bytes());
    Ok(match boxes {
        None => out,
        Some(colour) => jp2(&plan.stream.siz, colour, &out),
    })
}

/// How many precincts the whole codestream has, once they, their code-blocks,
/// their packets and the walk that orders those are all inside
/// [`MAX_JPX_CODE_BLOCKS`], as a reader charges them.
fn partition(stream: &Codestream<'_>, tiles: u32) -> Result<u64, JpxEncodeError> {
    let layers = u64::from(stream.cod.layers);
    let (mut precincts, mut total) = (0u64, 0u64);
    for t in 0..tiles {
        let (own, blocks) = tier2::partition_size(stream, t);
        precincts += own;
        total += own + blocks + own * layers + tier2::positions(stream, t);
        if total > MAX_JPX_CODE_BLOCKS {
            return Err(JpxEncodeError::TooManyCodeBlocks);
        }
    }
    Ok(precincts)
}

/// The most the codestream may come to when it is cut after each layer that
/// has a budget, once every layer leaves the ones after it a byte a packet.
///
/// `headers` is what it comes to with no packet in it.
fn budgets(asked: &[u64], headers: u64, precincts: u64) -> Result<Vec<u64>, JpxEncodeError> {
    let mut before = 0;
    for (layer, &budget) in asked.iter().enumerate() {
        if budget < before {
            return Err(JpxEncodeError::LayerBelowLast { layer });
        }
        before = budget;
        let need = headers + (layer as u64 + 1) * precincts;
        if budget < need {
            return Err(JpxEncodeError::LayerBudget {
                layer,
                budget,
                need,
            });
        }
    }
    let mut budgets = asked.to_vec();
    for layer in (1..budgets.len()).rev() {
        budgets[layer - 1] = budgets[layer - 1].min(budgets[layer] - precincts);
    }
    Ok(budgets)
}

/// How many tiles A.5.1's grid has.
fn tile_count(siz: &Siz) -> u32 {
    siz.tiles_x * siz.tiles_y
}

/// What a call asks for, held to what T.800 allows.
struct Plan {
    /// The headers it asks for. Their guard bits are J.10's two until the
    /// coefficients are known.
    stream: Codestream<'static>,
    /// The exponent and mantissa in force in each sub-band, in F.3.1's order,
    /// however the QCD says them: what (E-2) and (E-3) read.
    steps: Vec<(u8, u16)>,
}

impl Plan {
    fn new(source: &JpxSource<'_>, options: &JpxOptions) -> Result<Plan, JpxEncodeError> {
        let &JpxSource {
            width,
            height,
            components,
            precision,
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
        let levels = options.levels;
        if levels > MAX_JPX_LEVELS {
            return Err(JpxEncodeError::BadLevels(levels));
        }
        let (cb_width, cb_height) = options.code_block;
        let legal = 2..=10;
        if !legal.contains(&cb_width) || !legal.contains(&cb_height) || cb_width + cb_height > 12 {
            return Err(JpxEncodeError::BadCodeBlock {
                width: cb_width,
                height: cb_height,
            });
        }
        if !options.precincts.is_empty() {
            let need = usize::from(levels) + 1;
            if options.precincts.len() != need {
                return Err(JpxEncodeError::PrecinctCount {
                    have: options.precincts.len(),
                    need,
                });
            }
            for (resolution, &(width, height)) in options.precincts.iter().enumerate() {
                let legal = u8::from(resolution > 0)..=15;
                if !legal.contains(&width) || !legal.contains(&height) {
                    return Err(JpxEncodeError::BadPrecinct {
                        resolution,
                        width,
                        height,
                    });
                }
            }
        }
        let siz = image_and_tiles(source, options)?;
        let mct = options.component_transform;
        if mct {
            let [a, b, c, ..] = &siz.components[..] else {
                return Err(JpxEncodeError::TransformComponents(components));
            };
            if [(b.dx, b.dy), (c.dx, c.dy)] != [(a.dx, a.dy); 2] {
                return Err(JpxEncodeError::TransformSeparations);
            }
        }
        if matches!(
            options.progression,
            JpxProgression::Rpcl | JpxProgression::Pcrl
        ) {
            for (component, at) in (0u16..).zip(&siz.components) {
                if !at.dx.is_power_of_two() || !at.dy.is_power_of_two() {
                    return Err(JpxEncodeError::ProgressionSeparation { component });
                }
            }
        }
        let Some(layers) = u16::try_from(options.layers.len())
            .ok()
            .and_then(|budgeted| budgeted.checked_add(1))
        else {
            return Err(JpxEncodeError::TooManyLayers(options.layers.len() + 1));
        };
        let (qcd, steps) = quantisation(options, precision)?;

        let components = usize::from(components);
        let stream = Codestream {
            short_tiles: Vec::new(),
            siz,
            cod: Cod {
                progression: match options.progression {
                    JpxProgression::Lrcp => Progression::Lrcp,
                    JpxProgression::Rlcp => Progression::Rlcp,
                    JpxProgression::Rpcl => Progression::Rpcl,
                    JpxProgression::Pcrl => Progression::Pcrl,
                    JpxProgression::Cprl => Progression::Cprl,
                },
                layers,
                mct,
                sop: false,
                eph: false,
                style: CodingStyle {
                    levels,
                    cb_width,
                    cb_height,
                    cb_style: 0,
                    reversible: options.coding == JpxCoding::Reversible,
                    precincts: options.precincts.clone(),
                },
            },
            coc: vec![None; components],
            qcd,
            qcc: vec![None; components],
            rgn: vec![None; components],
            poc: None,
            tile_parts: Vec::new(),
            part_index: PartIndex::default(),
            ppm: None,
            registration: None,
        };
        Ok(Plan { stream, steps })
    }

    /// (E-2)'s `Mb`, the magnitude bit-planes sub-band `band` is coded in.
    fn magnitude_planes(&self, band: usize) -> u32 {
        u32::from(self.stream.qcd.guard_bits) + u32::from(self.steps[band].0) - 1
    }
}

/// SIZ as the call asks for it: the image area and the tile grid under
/// A.5.1's constraints, and each component's separation.
pub(super) fn image_and_tiles(
    source: &JpxSource<'_>,
    options: &JpxOptions,
) -> Result<Siz, JpxEncodeError> {
    let JpxGrid {
        image_offset,
        tile_size,
        tile_offset,
    } = options.grid;
    let past = JpxEncodeError::PastGrid {
        offset: image_offset,
    };
    let xsiz = image_offset.0.checked_add(source.width).ok_or(past)?;
    let ysiz = image_offset.1.checked_add(source.height).ok_or(past)?;

    let misplaced = JpxEncodeError::BadTileOffset {
        offset: tile_offset,
    };
    // (B-3): the grid's corner is not past the image's.
    if tile_offset.0 > image_offset.0 || tile_offset.1 > image_offset.1 {
        return Err(misplaced);
    }
    let (width, height) = tile_size.unwrap_or((xsiz - tile_offset.0, ysiz - tile_offset.1));
    if width == 0 || height == 0 {
        return Err(JpxEncodeError::BadTileSize { width, height });
    }
    // (B-4): the first tile holds some of the image.
    if image_offset.0 - tile_offset.0 >= width || image_offset.1 - tile_offset.1 >= height {
        return Err(misplaced);
    }
    // (B-5).
    let across = (xsiz - tile_offset.0).div_ceil(width);
    let down = (ysiz - tile_offset.1).div_ceil(height);
    if u64::from(across) * u64::from(down) > MAX_JPX_TILES {
        return Err(JpxEncodeError::TooManyTiles { across, down });
    }

    let components = usize::from(source.components);
    let separations = match options.subsampling.len() {
        0 => vec![(1, 1); components],
        have if have == components => options.subsampling.clone(),
        have => {
            return Err(JpxEncodeError::SubsamplingCount {
                have,
                need: components,
            })
        }
    };
    let components = (0u16..)
        .zip(separations)
        .map(|(component, (dx, dy))| {
            if dx == 0 || dy == 0 {
                return Err(JpxEncodeError::BadSubsampling { component });
            }
            Ok(Component {
                precision: source.precision,
                signed: source.signed,
                dx,
                dy,
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(Siz {
        xsiz,
        ysiz,
        xosiz: image_offset.0,
        yosiz: image_offset.1,
        xtsiz: width,
        ytsiz: height,
        xtosiz: tile_offset.0,
        ytosiz: tile_offset.1,
        components,
        tiles_x: across,
        tiles_y: down,
    })
}

/// J.10's guard bits, and the fewest this encoder writes.
const GUARD_BITS: u8 = 2;

/// The QCD the options ask for, and the exponent and mantissa it puts in force
/// in each sub-band.
fn quantisation(
    options: &JpxOptions,
    precision: u8,
) -> Result<(Quant, Vec<(u8, u16)>), JpxEncodeError> {
    let levels = options.levels;
    let checked = |(band, step): (usize, &JpxStep)| {
        let &JpxStep { exponent, mantissa } = step;
        if exponent > 31 || mantissa > 2047 {
            return Err(JpxEncodeError::BadStep {
                band,
                exponent,
                mantissa,
            });
        }
        Ok((exponent, mantissa))
    };
    let (style, written, in_force) = match &options.coding {
        JpxCoding::Reversible => {
            // (E-10)'s `zeta`: the RCT makes its two chrominances a bit wider,
            // and one QCD serves every component.
            let bits = precision + u8::from(options.component_transform);
            let exponents = reversible_exponents(bits, levels);
            (QuantStyle::None, exponents.clone(), exponents)
        }
        JpxCoding::Irreversible(JpxSteps::Derived(step)) => {
            let (exponent, mantissa) = checked((0, step))?;
            if exponent + 1 < levels {
                return Err(JpxEncodeError::DerivedExponent { exponent, levels });
            }
            // (E-5): `exponent - levels + nb`, the lowest three sub-bands and
            // the LL standing on the last level, the highest three on the
            // first.
            let derived = (1..=levels)
                .rev()
                .flat_map(|nb| [(exponent + nb - levels, mantissa); 3]);
            let in_force = core::iter::once((exponent, mantissa))
                .chain(derived)
                .collect();
            (QuantStyle::Derived, vec![(exponent, mantissa)], in_force)
        }
        JpxCoding::Irreversible(JpxSteps::Expounded(steps)) => {
            let need = 3 * usize::from(levels) + 1;
            if steps.len() != need {
                return Err(JpxEncodeError::StepCount {
                    have: steps.len(),
                    need,
                });
            }
            let steps = steps
                .iter()
                .enumerate()
                .map(checked)
                .collect::<Result<Vec<_>, _>>()?;
            (QuantStyle::Expounded, steps.clone(), steps)
        }
    };
    let quant = Quant {
        style,
        guard_bits: GUARD_BITS,
        steps: written,
    };
    Ok((quant, in_force))
}

/// (E-10)'s exponents for the reversible path, a sub-band each in F.3.1's
/// order: the `bits` a level-shifted sample goes into the wavelet with, and
/// Table E.1's gain — a bit for each direction the band is high-pass in.
fn reversible_exponents(bits: u8, levels: u8) -> Vec<(u8, u16)> {
    let of = |gain: u8| (bits + gain, 0);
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

    /// Component `c` of tile `t`: the raster at the component's own points of
    /// the reference grid inside the tile (B.2, (B-12)).
    ///
    /// Sample `(x, y)` of a component stands at `(XRsiz x, YRsiz y)`, and every
    /// one from the tile-component's first to its last is a point of the tile.
    fn tile_component(&self, siz: &Siz, t: u32, c: usize) -> Result<Plane, JpxEncodeError> {
        let (x0, y0, x1, y1) = siz.tile_component_bounds(t, c);
        let (width, height) = (x1 - x0, y1 - y0);
        let component = &siz.components[c];
        let (dx, dy) = (u32::from(component.dx), u32::from(component.dy));
        let mut samples = Vec::with_capacity(width as usize * height as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                samples.push(self.sample(x * dx - siz.xosiz, y * dy - siz.yosiz, c)?);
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
    /// Where it may stop at the end of a layer, in the order its slope falls.
    /// None where there is one layer, which stops nowhere.
    candidates: Vec<Candidate>,
}

/// One precinct: each sub-band's code-blocks across and down, and all of them,
/// band after band and each band in raster order.
struct CodedPrecinct {
    place: Place,
    grids: Vec<(u32, u32)>,
    blocks: Vec<CodedBlock>,
}

/// A tile's precincts, by component, resolution and index.
type CodedTile = Vec<CodedPrecinct>;

/// Which precinct of a tile one is, and where it stands on the reference grid.
#[derive(Clone, Copy, Debug)]
pub(super) struct Place {
    pub(super) component: u16,
    pub(super) resolution: u8,
    pub(super) index: u32,
    /// The row and the column at which B.12.1.3 to B.12.1.5 come to it: its own
    /// corner, or the tile's first row or column where the tile starts inside
    /// it.
    pub(super) at: (u32, u32),
}

impl Place {
    /// Precinct `index` of `resolution`, the `r`th of component `c` of tile
    /// `t`.
    ///
    /// B.6's precincts stand at multiples of `2^PPx` of the resolution's own
    /// grid, a point of which is `XRsiz * 2^(NL - r)` points of the reference
    /// grid. B.12.1.3's first condition is that of a precinct whose corner is
    /// in the tile, and its second, the tile's first column where `trx0` is no
    /// multiple of the precinct, that of one whose corner is not.
    pub(super) fn new(
        siz: &Siz,
        t: u32,
        (c, r): (usize, usize),
        levels: u8,
        resolution: &tier2::Resolution,
        index: u32,
    ) -> Place {
        let (tx0, ty0, ..) = siz.tile_bounds(t);
        let component = &siz.components[c];
        let down = u32::from(levels) - r as u32;
        let along = |k: u32, first: u32, exponent: u8, separation: u8, edge: u32| {
            let corner = (u64::from(first >> exponent) + u64::from(k)) << exponent;
            if corner < u64::from(first) {
                edge
            } else {
                // A corner in the tile, so under its last row or column.
                ((corner << down) * u64::from(separation)) as u32
            }
        };
        let (across, over) = (index % resolution.pw, index / resolution.pw);
        Place {
            component: c as u16,
            resolution: r as u8,
            index,
            at: (
                along(over, resolution.y0, resolution.ppy, component.dy, ty0),
                along(across, resolution.x0, resolution.ppx, component.dx, tx0),
            ),
        }
    }

    /// B.12.1's five loop nests as what they sort a packet by, the outermost
    /// first. The position-driven three reach a precinct at [`Place::at`] and
    /// the other two at its index.
    fn key(&self, progression: Progression, layer: u16) -> [u32; 5] {
        let (l, c, r) = (
            u32::from(layer),
            u32::from(self.component),
            u32::from(self.resolution),
        );
        let (y, x) = self.at;
        match progression {
            Progression::Lrcp => [l, r, c, self.index, 0],
            Progression::Rlcp => [r, l, c, self.index, 0],
            Progression::Rpcl => [r, y, x, c, l],
            Progression::Pcrl => [y, x, c, r, l],
            Progression::Cprl => [c, y, x, r, l],
        }
    }
}

/// The order `layers` packets of each of `places` are written in, each as its
/// layer and its precinct's place in the list.
///
/// A sort, where the reader walks the reference grid (`tier2::packet_order`):
/// two ways to B.12.1's order, so that one wrong is not both.
pub(super) fn sequence(
    progression: Progression,
    layers: u16,
    places: &[Place],
) -> Vec<(u16, usize)> {
    let mut order: Vec<(u16, usize)> = (0..layers)
        .flat_map(|layer| (0..places.len()).map(move |p| (layer, p)))
        .collect();
    crate::sort::by_key(&mut order, |&(layer, p)| places[p].key(progression, layer));
    order
}

fn code_tile(plan: &Plan, raster: &Raster<'_>, t: u32) -> Result<CodedTile, JpxEncodeError> {
    if plan.stream.cod.style.reversible {
        code_tile_in::<Exact>(plan, raster, t)
    } else {
        code_tile_in::<Fixed>(plan, raster, t)
    }
}

/// Tile `t` through every stage up to its packets: each component read and
/// level-shifted, the component transform across them where there is one, then
/// each analysed and its code-blocks coded.
fn code_tile_in<A: Analysis>(
    plan: &Plan,
    raster: &Raster<'_>,
    t: u32,
) -> Result<CodedTile, JpxEncodeError> {
    let stream = &plan.stream;
    // The whole partition is inside the budget already.
    let mut budget = MAX_JPX_CODE_BLOCKS;
    let tile = tier2::build_tile(stream, t, t as u16, &mut budget)
        .map_err(|_| JpxEncodeError::TooManyCodeBlocks)?;
    let mut planes = (0..)
        .zip(&stream.siz.components)
        .map(|(c, component)| {
            let mut samples = raster.tile_component(&stream.siz, t, c)?;
            forward_level_shift(&mut samples, component.precision, component.signed);
            Ok(from_samples::<A>(&samples))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if stream.cod.mct {
        forward_mct(&mut planes);
    }
    Ok(tile
        .components
        .iter()
        .enumerate()
        .zip(planes)
        .flat_map(|((c, layout), plane)| {
            code_component(plan, t, c, layout, &analyse(plane, stream.cod.style.levels))
        })
        .collect())
}

/// Every code-block of component `c` of tile `t` coded, by resolution and
/// precinct.
fn code_component<A: Analysis>(
    plan: &Plan,
    t: u32,
    c: usize,
    layout: &TileComponent,
    bands: &[Band<A>],
) -> Vec<CodedPrecinct> {
    let mut out = Vec::new();
    let mut first = 0;
    for (r, resolution) in layout.resolutions.iter().enumerate() {
        let coders: Vec<BandCoder<'_, A, _>> = (first..)
            .zip(&bands[first..])
            .zip(&resolution.bands)
            .map(|((index, band), layout)| {
                debug_assert_eq!(
                    (band.orientation, band.level),
                    (layout.orientation, layout.level)
                );
                BandCoder::new(plan, c, index, band)
            })
            .collect();
        first += resolution.bands.len();
        for p in 0..resolution.pw * resolution.ph {
            let own = || {
                resolution
                    .bands
                    .iter()
                    .map(|band| &band.precincts[p as usize])
            };
            out.push(CodedPrecinct {
                place: Place::new(
                    &plan.stream.siz,
                    t,
                    (c, r),
                    plan.stream.cod.style.levels,
                    resolution,
                    p,
                ),
                grids: own().map(|precinct| (precinct.w, precinct.h)).collect(),
                blocks: coders
                    .iter()
                    .zip(own())
                    .flat_map(|(coder, precinct)| precinct.blocks.iter().map(|b| coder.code(b)))
                    .collect(),
            });
        }
    }
    out
}

/// One sub-band of a tile-component, ready for its code-blocks to be coded.
struct BandCoder<'a, A, F> {
    index: usize,
    band: &'a Band<A>,
    /// The integer a coefficient is coded as.
    coded_as: F,
    reversible: bool,
    /// What a quarter of a squared step of error in one of its coefficients is
    /// worth to the image, or `None` where nothing asks.
    weight: Option<i64>,
}

impl<'a, A: Analysis> BandCoder<'a, A, ()> {
    /// Sub-band `index` of component `c`.
    #[allow(
        clippy::new_ret_no_self,
        reason = "the closure's type is `A`'s to name"
    )]
    fn new(
        plan: &Plan,
        c: usize,
        index: usize,
        band: &'a Band<A>,
    ) -> BandCoder<'a, A, impl Fn(A) -> i32> {
        let Component {
            precision, dx, dy, ..
        } = plan.stream.siz.components[c];
        let reversible = plan.stream.cod.style.reversible;
        let step = plan.steps[index];
        let weight = (plan.stream.cod.layers > 1).then(|| {
            let transform = if plan.stream.cod.mct {
                rate::component_weight(reversible, c)
            } else {
                0
            };
            let step = if reversible {
                0
            } else {
                rate::step_weight(precision, step)
            };
            step + rate::band_weight(reversible, band.orientation, band.level)
                + transform
                // Each of its samples stands for this many of the image's.
                + rate::log2(u128::from(dx) * u128::from(dy))
        });
        BandCoder {
            index,
            band,
            coded_as: A::indexer(precision, step),
            reversible,
            weight,
        }
    }
}

impl<A: Analysis, F: Fn(A) -> i32> BandCoder<'_, A, F> {
    /// The coefficients of `block` out of the sub-band, through tier-1.
    fn code(&self, block: &tier2::CodeBlock) -> CodedBlock {
        let (w, h) = (block.width() as usize, block.height() as usize);
        let plane = &self.band.plane;
        let left = (block.x0 - plane.x0) as usize;
        let mut values = Vec::with_capacity(w * h);
        for y in block.y0..block.y1 {
            let start = (y - plane.y0) as usize * plane.width as usize + left;
            values.extend(
                plane.samples[start..start + w]
                    .iter()
                    .map(|&v| (self.coded_as)(v)),
            );
        }
        let largest = values.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        let planes = u32::BITS - largest.leading_zeros();
        let orientation = self.band.orientation;
        let (bytes, passes, candidates) = match self.weight {
            None => {
                let style = tier1::CodingStyle::default();
                let (bytes, passes) =
                    encoder::encode_code_block(&values, w, h, planes, orientation, style);
                (bytes, passes, Vec::new())
            }
            Some(weight) => {
                let (bytes, ends) =
                    encoder::encode_measured(&values, w, h, planes, orientation, self.reversible);
                (bytes, ends.len() as u32, rate::hull(&ends, weight))
            }
        };
        CodedBlock {
            band: self.index,
            planes,
            passes,
            bytes,
            candidates,
        }
    }
}

/// The guard bits the codestream signals: J.10's two, or as many more as the
/// largest coefficient of any sub-band needs.
///
/// (E-2) gives a band `Mb = G + exponent - 1` magnitude bit-planes. One guard
/// bit is what the 9/7's indices ask for, which are under `2^exponent`
/// ([`quantiser`]). Two are what the 5/3's filters ask for, their magnitudes
/// summing under four, and its floors can put a coefficient past them: each
/// rounds a value by less than one, which in an image of one bit is as much as
/// a sample. It is a few planes at the deepest decomposition an image can be
/// given and never reaches the seven that `Sqcd` holds.
fn guard_bits(steps: &[(u8, u16)], tiles: &[CodedTile]) -> u8 {
    let needed = tiles
        .iter()
        .flatten()
        .flat_map(|precinct| &precinct.blocks)
        .map(|block| (block.planes + 1).saturating_sub(u32::from(steps[block.band].0)))
        .max()
        .unwrap_or(0);
    debug_assert!(needed <= 7, "{needed} guard bits do not fit Sqcd");
    GUARD_BITS.max(needed as u8)
}

// --- layers and packets ---------------------------------------------------

/// A precinct whose packets are being written, a layer at a time.
struct Writing<'a> {
    precinct: &'a CodedPrecinct,
    writer: PacketWriter,
    /// The passes and bytes of each code-block that the layers so far hold.
    sent: Vec<(u32, usize)>,
    packets: Vec<Vec<u8>>,
}

/// How much of each code-block the layers up to one hold.
#[derive(Clone, Copy)]
enum Upto {
    /// Every candidate worth this slope or more, or no more than there was.
    Slope(Option<i64>),
    /// Everything.
    All,
}

impl<'a> Writing<'a> {
    fn new(plan: &Plan, precinct: &'a CodedPrecinct) -> Writing<'a> {
        let zero_planes: Vec<u32> = precinct
            .blocks
            .iter()
            .map(|block| plan.magnitude_planes(block.band) - block.planes)
            .collect();
        Writing {
            precinct,
            writer: PacketWriter::new(&precinct.grids, &zero_planes),
            sent: vec![(0, 0); precinct.blocks.len()],
            packets: Vec::with_capacity(usize::from(plan.stream.cod.layers)),
        }
    }

    /// The passes and bytes each code-block has sent by the end of a layer
    /// that goes up to `upto`.
    fn reach(&self, upto: Upto) -> Vec<(u32, usize)> {
        let blocks = self.precinct.blocks.iter().zip(&self.sent);
        blocks
            .map(|(block, &sent)| match upto {
                Upto::All => (block.passes, block.bytes.len()),
                Upto::Slope(None) => sent,
                Upto::Slope(Some(least)) => {
                    let within = block.candidates.partition_point(|c| c.slope >= least);
                    match within.checked_sub(1) {
                        Some(last) => {
                            let candidate = block.candidates[last];
                            (candidate.passes, candidate.length)
                        }
                        None => sent,
                    }
                }
            })
            .collect()
    }

    /// What each code-block puts into the layer that takes it to `reach`.
    fn shares(&self, reach: &[(u32, usize)]) -> Vec<Share<'a>> {
        let blocks = self.precinct.blocks.iter().zip(&self.sent).zip(reach);
        blocks
            .map(|((block, sent), to)| Share {
                passes: to.0 - sent.0,
                bytes: &block.bytes[sent.1..to.1],
            })
            .collect()
    }

    /// The bytes of the next layer's packet if it goes up to `upto`.
    fn length(&self, upto: Upto) -> u64 {
        let shares = self.shares(&self.reach(upto));
        let header = self
            .writer
            .clone()
            .header(self.packets.len() as u16, &shares);
        let body: usize = shares.iter().map(|share| share.bytes.len()).sum();
        (header.len() + body) as u64
    }

    /// Writes the next layer's packet, and returns its bytes.
    fn write(&mut self, upto: Upto) -> u64 {
        let reach = self.reach(upto);
        let shares = self.shares(&reach);
        let mut packet = Vec::new();
        self.writer
            .write(self.packets.len() as u16, &shares, &mut packet);
        let length = packet.len() as u64;
        self.sent = reach;
        self.packets.push(packet);
        length
    }
}

/// Every packet of every tile, by tile, precinct and layer.
///
/// Each layer with a budget is one slope over every code-block of every tile:
/// the lowest at which the codestream cut after the layer, headers and all, is
/// within the budget, its packets written to find out. The last layer takes
/// what is left.
fn packets(
    plan: &Plan,
    tiles: &[CodedTile],
    budgets: &[u64],
    headers: u64,
) -> Vec<Vec<Vec<Vec<u8>>>> {
    let mut writing: Vec<Writing<'_>> = tiles
        .iter()
        .flatten()
        .map(|precinct| Writing::new(plan, precinct))
        .collect();
    // Every slope a candidate has, the steepest first.
    let mut slopes: Vec<i64> = tiles
        .iter()
        .flatten()
        .flat_map(|precinct| &precinct.blocks)
        .flat_map(|block| block.candidates.iter().map(|c| c.slope))
        .collect();
    crate::sort::by_key(&mut slopes, |&slope| core::cmp::Reverse(slope));
    slopes.dedup();
    let down_to = |count: usize| Upto::Slope(count.checked_sub(1).map(|last| slopes[last]));

    let mut cut = headers;
    let mut taken = 0;
    for &budget in budgets {
        // Taking no slope more than the layer before is an empty packet a
        // precinct, which `budgets` left room for.
        let mut past = slopes.len() + 1;
        while past - taken > 1 {
            let middle = taken + (past - taken) / 2;
            let layer: u64 = writing.iter().map(|w| w.length(down_to(middle))).sum();
            if cut + layer <= budget {
                taken = middle;
            } else {
                past = middle;
            }
        }
        cut += writing
            .iter_mut()
            .map(|w| w.write(down_to(taken)))
            .sum::<u64>();
        debug_assert!(cut <= budget, "{cut} bytes in a budget of {budget}");
    }
    for precinct in &mut writing {
        precinct.write(Upto::All);
    }

    let mut packets = writing.into_iter().map(|precinct| precinct.packets);
    tiles
        .iter()
        .map(|tile| packets.by_ref().take(tile.len()).collect())
        .collect()
}

/// A tile's packets, one after another in its progression order.
fn tile_data(cod: &Cod, tile: &CodedTile, packets: &[Vec<Vec<u8>>]) -> Vec<u8> {
    let places: Vec<Place> = tile.iter().map(|precinct| precinct.place).collect();
    let mut data = Vec::with_capacity(packets.iter().flatten().map(Vec::len).sum());
    for (layer, p) in sequence(cod.progression, cod.layers, &places) {
        data.extend_from_slice(&packets[p][usize::from(layer)]);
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
        body.extend_from_slice(&[sample_depth(component), component.dx, component.dy]);
    }
    body
}

/// `Ssiz` (Table A.11): the precision less one, under a bit that says whether
/// it is signed. The JP2 header's `BPC` is the same byte.
fn sample_depth(component: &Component) -> u8 {
    u8::from(component.signed) << 7 | (component.precision - 1)
}

/// A.6.4's fields after `Lqcd`: the guard bits and Table A.28's style, then an
/// exponent a sub-band in Table A.29's eight bits, or each step the style
/// carries in Table A.30's sixteen.
fn qcd_body(quant: &Quant) -> Vec<u8> {
    let style = match quant.style {
        QuantStyle::None => 0,
        QuantStyle::Derived => 1,
        QuantStyle::Expounded => 2,
    };
    let mut body = vec![quant.guard_bits << 5 | style];
    for &(exponent, mantissa) in &quant.steps {
        if quant.style == QuantStyle::None {
            body.push(exponent << 3);
        } else {
            body.extend_from_slice(&(u16::from(exponent) << 11 | mantissa).to_be_bytes());
        }
    }
    body
}

/// A.6.1's fields after `Lcod`.
fn cod_body(cod: &Cod) -> Vec<u8> {
    let style = &cod.style;
    // Scod: whether the precincts are named, no SOP and no EPH. Then Table
    // A.16's progression order.
    let order = match cod.progression {
        Progression::Lrcp => 0,
        Progression::Rlcp => 1,
        Progression::Rpcl => 2,
        Progression::Pcrl => 3,
        Progression::Cprl => 4,
    };
    let mut body = vec![u8::from(!style.precincts.is_empty()), order];
    body.extend_from_slice(&cod.layers.to_be_bytes());
    body.push(u8::from(cod.mct));
    body.extend_from_slice(&[
        style.levels,
        style.cb_width - 2,
        style.cb_height - 2,
        style.cb_style,
        // Table A.20: 1 is the reversible 5/3 and 0 the irreversible 9/7.
        u8::from(style.reversible),
    ]);
    // Table A.21: `PPx` in the low four bits.
    body.extend(style.precincts.iter().map(|(ppx, ppy)| ppy << 4 | ppx));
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

// --- the JP2 file (Annex I) -----------------------------------------------

/// Table I.10's `EnumCS` of sRGB, and of its grey.
const SRGB: u32 = 16;
const GREYSCALE: u32 = 17;

/// Table I.10's `EnumCS` for the source's colour, or why a JP2 file cannot
/// state it.
fn colour_value(source: &JpxSource<'_>) -> Result<u32, JpxEncodeError> {
    let (value, components) = match source.colour {
        JpxColour::Srgb => (SRGB, 3),
        JpxColour::Greyscale => (GREYSCALE, 1),
        other => return Err(JpxEncodeError::UnnamedColour(other)),
    };
    if source.components != components {
        return Err(JpxEncodeError::ColourComponents {
            colour: source.colour,
            components: source.components,
        });
    }
    if source.signed {
        return Err(JpxEncodeError::SignedColour);
    }
    Ok(value)
}

/// The JP2 file (Annex I) that a bare codestream is, with not one of its bytes
/// changed: grey where it has one component and sRGB where it has three, which
/// is what a codestream of that many is read as where nothing says what they are.
///
/// `None` for one that does not read, or that a JP2 file could not say the
/// colour of: one of another number of components, of signed samples, or whose
/// components are not of one depth.
#[must_use]
pub fn jp2_file(codestream: &[u8]) -> Option<Vec<u8>> {
    let siz = super::codestream::parse(codestream).ok()?.siz;
    let first = siz.components.first()?;
    let alike = |other: &Component| sample_depth(other) == sample_depth(first);
    if first.signed || !siz.components.iter().all(alike) {
        return None;
    }
    let colour = match siz.components.len() {
        1 => GREYSCALE,
        3 => SRGB,
        _ => return None,
    };
    Some(jp2(&siz, colour, codestream))
}

/// The boxes of I.2.2 a file has to have, in their order, around `codestream`:
/// the signature, the file type, the header of an image header and one colour,
/// and the codestream itself.
fn jp2(siz: &Siz, colour: u32, codestream: &[u8]) -> Vec<u8> {
    // I.5.3.1: the image area, how many components, and their depth as SIZ
    // gives it, since every one has the same. Compression type 7 is the only
    // one; the colour is known; there is no rights box.
    let first = &siz.components[0];
    let mut ihdr = siz.height().to_be_bytes().to_vec();
    ihdr.extend_from_slice(&siz.width().to_be_bytes());
    ihdr.extend_from_slice(&(siz.components.len() as u16).to_be_bytes());
    ihdr.extend_from_slice(&[sample_depth(first), 7, 0, 0]);
    // I.5.3.3: method 1, enumerated, with a precedence and an approximation of
    // zero.
    let mut colr = vec![1, 0, 0];
    colr.extend_from_slice(&colour.to_be_bytes());

    let mut jp2h = Vec::new();
    boxed(&mut jp2h, *b"ihdr", &ihdr);
    boxed(&mut jp2h, *b"colr", &colr);
    let mut out = Vec::new();
    boxed(&mut out, *b"jP  ", &[0x0D, 0x0A, 0x87, 0x0A]);
    // I.5.2: the brand, its minor version, and a list of what it is compatible
    // with, which is itself.
    boxed(&mut out, *b"ftyp", b"jp2 \0\0\0\0jp2 ");
    boxed(&mut out, *b"jp2h", &jp2h);
    boxed(&mut out, *b"jp2c", codestream);
    out
}

/// One box (I.4).
fn boxed(out: &mut Vec<u8>, kind: [u8; 4], contents: &[u8]) {
    out.extend_from_slice(&box_header(kind, contents.len() as u64));
    out.extend_from_slice(contents);
}

/// `LBox` and `TBox` of a box of `contents` bytes, and `XLBox` where the whole
/// box's length is past what `LBox` holds, which then says one.
pub(super) fn box_header(kind: [u8; 4], contents: u64) -> Vec<u8> {
    let short = u32::try_from(contents + 8);
    let mut out = short.unwrap_or(1).to_be_bytes().to_vec();
    out.extend_from_slice(&kind);
    if short.is_err() {
        out.extend_from_slice(&(contents + 16).to_be_bytes());
    }
    out
}
