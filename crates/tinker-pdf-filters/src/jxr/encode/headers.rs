//! T.832 8.2 to 8.6: the headers of a coded image, as this encoder fills them
//! and as they are written.
//!
//! The fields are the decoder's own types ([`crate::jxr::headers`]), so the
//! tiles' boundaries and the extended size are worked out as a reader works them
//! out, and [`write()`] puts down each field where [`CodedImageHeaders::read`]
//! takes it up.

use super::{JxrBandQuantizers, JxrEncodeError, JxrOptions, JxrOrder, JxrOverlap, JxrSource};
use crate::jxr::bitstream::BitWriter;
use crate::jxr::container::GDI_SIGNATURE;
use crate::jxr::headers::{
    boundaries, BandsPresent, CodedImageHeaders, ImageHeader, InternalClrFmt, OutputBitdepth,
    OutputClrFmt, PlaneHeader, QpSet, QpSets,
};
use crate::jxr::MAX_JXR_TILES;

/// The most tiles that 8.3.23 and 8.3.24 have room for in a row or a column.
const TILES_ACROSS: u32 = 1 << 12;

/// The headers of a coded image of `source` whose samples are in `format`, the
/// output colour format and the internal one, and whose components have these
/// `quantizers`, or none to be coded without loss.
///
/// # Errors
/// [`JxrEncodeError`] for tiles 8.3 has no fields for.
pub(super) fn of(
    source: &JxrSource<'_>,
    options: &JxrOptions,
    (output_clr_fmt, internal_clr_fmt): (OutputClrFmt, InternalClrFmt),
    quantizers: Option<&[JxrBandQuantizers]>,
) -> Result<CodedImageHeaders, JxrEncodeError> {
    let (width, height) = (source.width, source.height);
    let (mb_width, mb_height) = (width.div_ceil(16), height.div_ceil(16));
    let (left_mb_of_tile, top_mb_of_tile) = tiles(options, mb_width, mb_height)?;
    let (num_ver_tiles, num_hor_tiles) = (
        left_mb_of_tile.len() as u32 - 1,
        top_mb_of_tile.len() as u32 - 1,
    );
    let several = num_ver_tiles > 1 || num_hor_tiles > 1;
    let frequency_mode = options.order == JxrOrder::Frequency;
    // 8.3.11: sixteen bits a side, and eight for a tile's.
    let widest = |of: &[u32]| of.windows(2).map(|side| side[1] - side[0]).max();
    let short_header = width <= 1 << 16
        && height <= 1 << 16
        && (!several
            || [&left_mb_of_tile, &top_mb_of_tile]
                .iter()
                .all(|of| of.len() == 2 || widest(of) < Some(1 << 8)));
    let image = ImageHeader {
        hard_tiling: several && options.tiles.is_some_and(|tiles| tiles.hard),
        tiling: several,
        frequency_mode,
        spatial_xfrm_subordinate: options.orientation.spatial_transform(),
        index_table_present: several || frequency_mode,
        overlap_mode: match options.overlap {
            JxrOverlap::None => 0,
            JxrOverlap::Samples => 1,
            JxrOverlap::SamplesAndMeans => 2,
        },
        short_header,
        // 8.3.12: whether 16 bits hold every value a decode comes to. It is a
        // promise, and one that the coefficients of a coarse quantizer can
        // break, so it is not made.
        long_word: true,
        windowing: false,
        trim_flexbits: false,
        red_blue_not_swapped: false,
        premultiplied_alpha: false,
        // A.7.29 would have this set in the coded image of an alpha plane that
        // stands apart. Table 18 then has a second plane header and a second
        // plane follow, in an image Table A.6 gives one component; no field but
        // this one says so, and the platform's own files leave it clear
        // (`tests/jxr/bgra32.jxr`).
        alpha_image_plane: false,
        output_clr_fmt,
        output_bitdepth: if source.bits_per_component == 16 {
            OutputBitdepth::Bd16
        } else {
            OutputBitdepth::Bd8
        },
        width,
        height,
        num_ver_tiles,
        num_hor_tiles,
        left_mb_of_tile,
        top_mb_of_tile,
        top_margin: 0,
        left_margin: 0,
        bottom_margin: 16 * mb_height - height,
        right_margin: 16 * mb_width - width,
        extended_width: 16 * mb_width,
        extended_height: 16 * mb_height,
        mb_width,
        mb_height,
    };
    let num_components = if internal_clr_fmt == InternalClrFmt::YOnly {
        1
    } else {
        3
    };
    let set = |band: fn(&JxrBandQuantizers) -> u8| QpSet {
        per_component: match quantizers {
            Some(by) => by.iter().take(num_components).map(band).collect(),
            // 9.8.4: a parameter of 0 is a quantizer of 1.
            None => vec![0; num_components],
        },
    };
    let primary = PlaneHeader {
        internal_clr_fmt,
        // 9.10.6: three bits more than the samples have go through the
        // transform, which "typically improves rate-distortion performance for
        // lossy coding" (6.7) and has nothing to do where nothing is lost.
        scaled: quantizers.is_some(),
        bands_present: BandsPresent::All,
        chroma_centering_x: 0,
        chroma_centering_y: 0,
        num_components: num_components as u32,
        shift_bits: 0,
        len_mantissa: 0,
        exp_bias: 0,
        dc_uniform: true,
        lp_uniform: true,
        hp_uniform: true,
        dc_qp: Some(set(|by| by.dc)),
        lp_qp: Some(QpSets::one(set(|by| by.lowpass))),
        hp_qp: Some(QpSets::one(set(|by| by.highpass))),
    };
    let tile_mb_counts = image.tile_mb_counts();
    Ok(CodedImageHeaders {
        image,
        primary,
        alpha: None,
        index_offsets: Vec::new(),
        tile_base: 0,
        tile_mb_counts,
    })
}

/// The boundaries of the tile columns and of the tile rows, in macroblocks and
/// closed with the image's (8.3.25, 8.3.26).
fn tiles(
    options: &JxrOptions,
    mb_width: u32,
    mb_height: u32,
) -> Result<(Vec<u32>, Vec<u32>), JxrEncodeError> {
    let (width, height) = options
        .tiles
        .map_or((mb_width, mb_height), |tiles| tiles.size);
    if width == 0 || height == 0 {
        return Err(JxrEncodeError::BadTileSize { width, height });
    }
    let (across, down) = (mb_width.div_ceil(width), mb_height.div_ceil(height));
    if across > TILES_ACROSS
        || down > TILES_ACROSS
        || u64::from(across) * u64::from(down) > MAX_JXR_TILES
    {
        return Err(JxrEncodeError::TooManyTiles { across, down });
    }
    let of = |size: u32, count: u32, total: u32| {
        // The last is not written: it is what the others leave.
        if count > 1 && size >= 1 << 16 {
            return Err(JxrEncodeError::BadTileSize { width, height });
        }
        let sizes = vec![size; count as usize - 1];
        boundaries(&sizes, total).map_err(|_| JxrEncodeError::BadTileSize { width, height })
    };
    Ok((of(width, across, mb_width)?, of(height, down, mb_height)?))
}

/// Everything of `CODED_IMAGE( )` that stands before the tiles.
pub(super) fn write(headers: &CodedImageHeaders, w: &mut BitWriter) {
    let CodedImageHeaders {
        image,
        primary,
        index_offsets,
        ..
    } = headers;
    image_header(image, w);
    plane_header(primary, image, w);
    if image.index_table_present {
        // 8.5.2's start code.
        w.put(0x0001, 16);
        index_offsets.iter().for_each(|&at| w.vlw_esc(at));
    }
    // 8.6: one profile and level, in four bytes.
    let (profile, level) = conformance(headers);
    w.vlw_esc(4);
    w.put(profile, 8);
    w.put(level, 8);
    w.put(0, 15); // RESERVED_L
    w.flag(true); // LAST_FLAG
}

/// `IMAGE_HEADER( )` (Table 20).
fn image_header(h: &ImageHeader, w: &mut BitWriter) {
    for byte in GDI_SIGNATURE {
        w.put(u32::from(byte), 8);
    }
    w.put(1, 4); // RESERVED_B
    w.flag(h.hard_tiling);
    w.put(1, 3); // RESERVED_C
    w.flag(h.tiling);
    w.flag(h.frequency_mode);
    w.put(u32::from(h.spatial_xfrm_subordinate), 3);
    w.flag(h.index_table_present);
    w.put(u32::from(h.overlap_mode), 2);
    w.flag(h.short_header);
    w.flag(h.long_word);
    w.flag(h.windowing);
    w.flag(h.trim_flexbits);
    w.flag(false); // RESERVED_D
    w.flag(h.red_blue_not_swapped);
    w.flag(h.premultiplied_alpha);
    w.flag(h.alpha_image_plane);
    w.put(h.output_clr_fmt.bits(), 4);
    w.put(h.output_bitdepth.bits(), 4);
    let (side, tile) = if h.short_header { (16, 8) } else { (32, 16) };
    w.put(h.width - 1, side);
    w.put(h.height - 1, side);
    if h.tiling {
        w.put(h.num_ver_tiles - 1, 12);
        w.put(h.num_hor_tiles - 1, 12);
    }
    for of in [&h.left_mb_of_tile, &h.top_mb_of_tile] {
        // All but the last, which a reader has by subtraction.
        for two in of[..of.len() - 1].windows(2) {
            w.put(two[1] - two[0], tile);
        }
    }
    if h.windowing {
        for margin in [h.top_margin, h.left_margin, h.bottom_margin, h.right_margin] {
            w.put(margin, 6);
        }
    }
}

/// `IMAGE_PLANE_HEADER( )` (Table 27), of a grey plane or one of 4:4:4.
fn plane_header(h: &PlaneHeader, image: &ImageHeader, w: &mut BitWriter) {
    w.put(h.internal_clr_fmt.bits(), 3);
    w.flag(h.scaled);
    w.put(h.bands_present.bits(), 4);
    if h.internal_clr_fmt == InternalClrFmt::Yuv444 {
        w.put(0, 8); // RESERVED_F, RESERVED_H
    }
    if image.output_bitdepth == OutputBitdepth::Bd16 {
        w.put(h.shift_bits, 8);
    }
    let sets = [&h.lp_qp, &h.hp_qp].map(|of| of.as_ref().and_then(|sets| sets.select(0)));
    for (band, set) in [h.dc_qp.as_ref()].into_iter().chain(sets).enumerate() {
        if band > 0 {
            w.flag(false); // RESERVED_I_BIT, RESERVED_J_BIT
        }
        w.flag(set.is_some()); // DC_, LP_ and HP_IMAGE_PLANE_UNIFORM_FLAG
        if let Some(set) = set {
            quantizers(&set.per_component, w);
        }
    }
    w.align();
}

/// `DC_QP( )`, `LP_QP( )` and `HP_QP( )` (Tables 32, 34 and 35) for one set, in
/// the shortest `COMPONENT_MODE` that says it.
fn quantizers(per_component: &[u8], w: &mut BitWriter) {
    let mut put = |values: &[u8]| {
        for &value in values {
            w.put(u32::from(value), 8);
        }
    };
    match *per_component {
        [luma, u, v] if luma != u || luma != v => {
            // Table 33: 1 is SEPARATE and 2 is INDEPENDENT.
            let separate = u == v;
            let values = [luma, u, v];
            let (mode, values) = if separate {
                (1, &values[..2])
            } else {
                (2, &values[..])
            };
            w.put(mode, 2);
            for &value in values {
                w.put(u32::from(value), 8);
            }
        }
        [one, _, _] => {
            w.put(0, 2); // UNIFORM
            w.put(u32::from(one), 8);
        }
        _ => put(per_component),
    }
}

/// Annex B's profile and level that the coded image keeps to: the lowest of
/// each.
fn conformance(h: &CodedImageHeaders) -> (u32, u32) {
    /// Table B.1: the level, and the most of a side, of tiles in a row or a
    /// column, of a tile's side and of the bytes of the samples, each as a power
    /// of two that none may reach.
    const LEVELS: [(u32, [u32; 4]); 6] = [
        (4, [10, 4, 10, 22]),
        (8, [11, 5, 11, 24]),
        (16, [12, 6, 12, 26]),
        (32, [13, 7, 12, 28]),
        (64, [14, 8, 12, 30]),
        (128, [16, 10, 12, 32]),
    ];
    let image = &h.image;
    let widest = |of: &[u32]| of.windows(2).map(|side| side[1] - side[0]).max();
    let tile = [&image.left_mb_of_tile, &image.top_mb_of_tile].map(|of| widest(of));
    let bytes = u64::from(image.extended_width)
        * u64::from(image.extended_height)
        * u64::from(h.primary.num_components)
        * if image.output_bitdepth == OutputBitdepth::Bd16 {
            2
        } else {
            1
        };
    let least = LEVELS.iter().find(|(_, [side, tiles, tile_side, buffer])| {
        let below = |value: u32, power: &u32| u64::from(value) < 1 << power;
        // "WIDTH_MINUS1 + LEFT_MARGIN + RIGHT_MARGIN shall be less than
        // MaxImageDimension", and the rest of B.3 in its order.
        below(image.extended_width - 1, side)
            && below(image.extended_height - 1, side)
            && below(image.num_ver_tiles - 1, tiles)
            && below(image.num_hor_tiles - 1, tiles)
            && tile
                .iter()
                .all(|side| below(side.unwrap_or(0).saturating_mul(16), tile_side))
            && bytes < 1 << buffer
            && image.short_header
    });
    // B.2.2: grey and RGB at eight and at sixteen bits are the baseline
    // profile's, whose only bound is on the pixel format. A plane of alpha is a
    // grey image to its codestream.
    (55, least.map_or(255, |&(level, _)| level))
}
