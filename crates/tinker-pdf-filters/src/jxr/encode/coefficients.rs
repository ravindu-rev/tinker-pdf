//! D.4 to D.9: the transform of an image plane, its quantizers, and the tile
//! packets its coefficients are coded in (T.832 8.7).
//!
//! Each function here writes what one of the decoder's reads, and they stand in
//! its order: `DECODE_BLOCK( )` is [`Tile::block`], `DECODE_RUN( )` is [`run`], and so
//! on, by the same code tables, scans and models ([`crate::jxr::adaptive`]).
//! What a decoder adds up is taken apart: a prediction is subtracted, and a
//! coefficient's magnitude is parted into the high bits that a variable-length
//! code says and the low ones that follow as they are.
//!
//! # Predictions of what is quantized
//!
//! 9.6 has the DC and LP coefficients predicted before they are dequantized and
//! the HP ones after. Here all three are taken from the quantized ones: a
//! macroblock's HP coefficients of a component have one quantizer, so the
//! difference of two dequantized ones is the dequantized difference.

use crate::jxr::adaptive::{slot, Context, Scan};
use crate::jxr::bitstream::BitWriter;
use crate::jxr::coefficients::{quant_map, MbPos, PlaneGeometry};
use crate::jxr::headers::{BandsPresent, CodedImageHeaders, InternalClrFmt, PlaneHeader, QpSet};
use crate::jxr::{overlap, prediction, tables, transform};

/// The tile packets of an image plane whose samples are `planes`: for each tile
/// one, or in frequency mode one for each band.
pub(super) fn packets(headers: &CodedImageHeaders, planes: Vec<Vec<i32>>) -> Vec<Vec<Vec<u8>>> {
    let Ok(g) = PlaneGeometry::from_headers(headers, &headers.primary) else {
        // 32 bits of a side fit a `usize` wherever this engine builds.
        return Vec::new();
    };
    let plane = Plane::new(&g, headers, planes);
    let mut patterns = vec![0; g.mb_width * g.mb_height * g.components];
    let tiles = headers.tile_mb_counts.iter().enumerate();
    tiles
        .map(|(tile, &count)| {
            let mut coder = Tile::new(&plane, headers, &mut patterns);
            for n in 0..count {
                // Every macroblock counted is in the grid the count is of.
                if let Ok(pos) = g.position(tile, n) {
                    coder.macroblock(&pos);
                }
            }
            coder.finish()
        })
        .collect()
}

/// How a transform coefficient's magnitude is rounded to a multiple of its
/// quantizer: what of one is added before the rest is dropped, in sixteenths.
///
/// A decoder makes no more of a coefficient than its multiple (9.8), so nearest
/// is least wrong. A highpass coefficient that comes to nothing is also cheapest
/// to say, and most of them are near it: one has to be a little nearer to 1 than
/// to 0 to be worth its bits.
#[derive(Clone, Copy)]
enum Rounding {
    Nearest = 8,
    TowardsNought = 6,
}

fn quantized(value: i32, by: i32, rounding: Rounding) -> i32 {
    if by <= 1 {
        return value;
    }
    // A quantizer is at most 31 * 2^15 (9.8.4), so none of this leaves 32 bits,
    // and a half of the magnitude there can be is an `i32`.
    let by = by as u32;
    let magnitude = value.unsigned_abs() + by * rounding as u32 / 16;
    if magnitude < by {
        return 0;
    }
    let of = (magnitude / by) as i32;
    if value < 0 {
        -of
    } else {
        of
    }
}

/// An image plane's quantized coefficients.
struct Plane<'a> {
    g: &'a PlaneGeometry,
    /// The DC and LP ones, `(mb * components + i) * 16 + j` as the decoder has
    /// them.
    dclp: Vec<i32>,
    /// The HP ones, each where 9.9.4 has it in the plane of its component. The
    /// places of the DC and LP ones are of no meaning.
    hp: Vec<Vec<i32>>,
    /// What each component's LP coefficients are multiplied by.
    lp_quantizers: Vec<i32>,
}

/// D.4's transform of an image plane's samples: its DC and LP coefficients as
/// [`Plane::dclp`] has them, and its HP ones, left in `planes` where the samples
/// of their blocks were.
fn transformed(g: &PlaneGeometry, planes: &mut [Vec<i32>]) -> Vec<i32> {
    let geometry = g.overlap();
    let mb_count = g.mb_width * g.mb_height;
    let mut dclp = vec![0; mb_count * g.components * 16];
    for (i, samples) in planes.iter_mut().enumerate() {
        if g.overlap_mode != 0 {
            overlap::forward_second_level(samples, &geometry);
        }
        transform::forward_second_level(samples, g.ext_width, g.ext_height);
        // 9.9.4's combination the other way: a block's first coefficient is one
        // of its macroblock's sixteen.
        for (mb, dclp) in dclp.chunks_exact_mut(16 * g.components).enumerate() {
            let (x, y) = (16 * (mb % g.mb_width), 16 * (mb / g.mb_width));
            for (j, value) in dclp[16 * i..16 * (i + 1)].iter_mut().enumerate() {
                *value = samples[(y + 4 * (j / 4)) * g.ext_width + x + 4 * (j % 4)];
            }
        }
    }
    if g.overlap_mode == 2 {
        overlap::forward_first_level(&mut dclp, &geometry);
    }
    transform::forward_first_level(&mut dclp, g.components, g.scaled, mb_count);
    dclp
}

/// 9.8's quantizers of component `i`, of its DC, its LP and its HP coefficients.
fn quantizers(plane: &PlaneHeader, i: usize) -> [i32; 3] {
    let of = |set: Option<&QpSet>, shift: u32| {
        quant_map(set.map_or(0, |set| set.get(i)), shift, plane.scaled)
    };
    let lp = plane.lp_qp.as_ref().and_then(|sets| sets.select(0));
    let hp = plane.hp_qp.as_ref().and_then(|sets| sets.select(0));
    // A scaled image's chroma has half the luma's in the lower two bands, being
    // half as large there itself.
    let shift = u32::from(i == 0);
    [of(plane.dc_qp.as_ref(), shift), of(lp, shift), of(hp, 1)]
}

impl<'a> Plane<'a> {
    fn new(g: &'a PlaneGeometry, headers: &CodedImageHeaders, mut planes: Vec<Vec<i32>>) -> Self {
        let mut dclp = transformed(g, &mut planes);
        let mut lp_quantizers = Vec::with_capacity(g.components);
        for (i, samples) in planes.iter_mut().enumerate() {
            let [dc, lp, hp] = quantizers(&headers.primary, i);
            lp_quantizers.push(lp);
            if [dc, lp] != [1, 1] {
                for dclp in dclp.chunks_exact_mut(16 * g.components) {
                    let dclp = &mut dclp[16 * i..16 * (i + 1)];
                    for (j, value) in dclp.iter_mut().enumerate() {
                        let by = if j == 0 { dc } else { lp };
                        *value = quantized(*value, by, Rounding::Nearest);
                    }
                }
            }
            if hp != 1 {
                for value in samples.iter_mut() {
                    *value = quantized(*value, hp, Rounding::TowardsNought);
                }
            }
        }
        Plane {
            g,
            dclp,
            hp: planes,
            lp_quantizers,
        }
    }

    fn dclp(&self, mb: usize, i: usize, j: usize) -> i32 {
        self.dclp[(mb * self.g.components + i) * 16 + j]
    }

    /// Component `i` of a macroblock's sixteen blocks of HP coefficients, in
    /// raster order at `16 * block + j`, with 9.6.3.3's prediction taken from
    /// them.
    fn highpass(&self, pos: &MbPos, i: usize, mode: u8) -> [i32; 256] {
        let mut of = [0; 256];
        for (block, of) in of.chunks_exact_mut(16).enumerate() {
            let (x, y) = (16 * pos.x + 4 * (block % 4), 16 * pos.y + 4 * (block / 4));
            for (row, of) in of.chunks_exact_mut(4).enumerate() {
                let at = (y + row) * self.g.ext_width + x;
                of.copy_from_slice(&self.hp[i][at..at + 4]);
            }
        }
        // From the last block back, so that each is taken from before it is
        // changed itself.
        let (along, beside): (_, fn(usize) -> Option<usize>) = match mode {
            0 => ([4, 8, 12], |block| (block % 4 > 0).then(|| block - 1)),
            1 => ([1, 2, 3], |block| block.checked_sub(4)),
            _ => return of,
        };
        for block in (0..16).rev() {
            if let Some(beside) = beside(block) {
                for j in along {
                    of[16 * block + j] = of[16 * block + j].wrapping_sub(of[16 * beside + j]);
                }
            }
        }
        of
    }
}

/// A coefficient's magnitude above its low `bits`, which is what a
/// variable-length code says of it.
fn high(value: i32, bits: u32) -> u32 {
    value.unsigned_abs() >> bits
}

/// The low bits.
fn low(value: i32, bits: u32) -> u32 {
    value.unsigned_abs() & ((1 << bits) - 1)
}

/// `iModelBits` as a shift: 8.12 holds it to 0 to 15.
fn model(bits: i32) -> u32 {
    bits.clamp(0, 15) as u32
}

/// `value` in `table`'s code. Every table has a code for each value its caller
/// gives it.
fn vlc(w: &mut BitWriter, table: &[tables::Code], value: u8) {
    if let Some(&(length, code, _)) = table.iter().find(|&&(_, _, of)| of == value) {
        w.put(u32::from(code), u32::from(length));
    }
}

/// What 8.7.10.1 and 8.7.10.2 begin every tile packet with.
fn packet() -> BitWriter {
    let mut w = BitWriter::default();
    w.put(0x00_0001, 24); // TILE_STARTCODE
    w.put(0, 8); // ARBITRARY_BYTE
    w
}

/// One tile's packets as they are written, and the state they adapt.
struct Tile<'a> {
    plane: &'a Plane<'a>,
    /// `MBCBPHP[ ]` of the macroblocks coded, by which the next are predicted.
    patterns: &'a mut [u32],
    context: Context,
    colour: InternalClrFmt,
    out: Vec<BitWriter>,
}

/// The bands a packet has, in the order of 8.5.3's index table.
#[derive(Clone, Copy)]
enum Band {
    Dc,
    Lowpass,
    Highpass,
    Flexbits,
}

impl<'a> Tile<'a> {
    fn new(plane: &'a Plane<'a>, headers: &CodedImageHeaders, patterns: &'a mut [u32]) -> Self {
        debug_assert_eq!(headers.primary.bands_present, BandsPresent::All);
        // Table 39 and Tables 40 to 46: the quantizers are all in the plane's
        // header, so a tile's own headers say nothing.
        let count = if headers.image.frequency_mode { 4 } else { 1 };
        Tile {
            plane,
            patterns,
            context: Context::new(),
            colour: headers.primary.internal_clr_fmt,
            out: (0..count).map(|_| packet()).collect(),
        }
    }

    /// The packet `band` goes in: its own, or the tile's only one.
    fn to(out: &mut [BitWriter], band: Band) -> &mut BitWriter {
        let at = (band as usize).min(out.len() - 1);
        &mut out[at]
    }

    fn finish(self) -> Vec<Vec<u8>> {
        self.out.into_iter().map(BitWriter::finish).collect()
    }

    /// Table 39's body, or a turn of each of the loops of Tables 40, 42, 44 and
    /// 46.
    fn macroblock(&mut self, pos: &MbPos) {
        let (g, mb) = (self.plane.g, pos.index);
        let dc = |mb, i| self.plane.dclp(mb, i, 0);
        let mode = prediction::dc_mode(pos, g.mb_width, g.components, dc);
        self.dc(pos, mode);
        // 9.6.2.3: the LP coefficients go the way of the DC ones where that is
        // one way, there being one set of quantizers.
        self.lowpass(pos, mode);
        let lp = |i: usize, j| {
            let by = self.plane.lp_quantizers[i];
            self.plane.dclp(mb, i, j).wrapping_mul(by)
        };
        let mode = prediction::hp_mode(g.components, lp);
        self.highpass(pos, mode);
    }

    /// 8.7.11's `MB_DC( )`, and 9.6.1.4 undone.
    fn dc(&mut self, pos: &MbPos, mode: u8) {
        const BAND: usize = 0;
        let (plane, count) = (self.plane, self.plane.g.components);
        let left = |i| plane.dclp(pos.index - 1, i, 0);
        let above = |i| plane.dclp(pos.index - plane.g.mb_width, i, 0);
        let mut values = [0i32; 3];
        for (i, value) in values.iter_mut().enumerate().take(count) {
            let beside = match mode {
                0 => left(i),
                1 => above(i),
                2 => above(i).wrapping_add(left(i)) >> 1,
                _ => 0,
            };
            *value = plane.dclp(pos.index, i, 0).wrapping_sub(beside);
        }
        let w = Tile::to(&mut self.out, Band::Dc);
        let ctx = &mut self.context;
        let bits = |ctx: &Context, i: usize| model(ctx.model_dc.bits[usize::from(i > 0)]);
        let joint = self.colour != InternalClrFmt::YOnly;
        if joint {
            let coded = |i: usize| u8::from(high(values[i], bits(ctx, i)) > 0);
            vlc(
                w,
                tables::VAL_DC_YUV,
                coded(0) << 2 | coded(1) << 1 | coded(2),
            );
        }
        let mut means = [0i64; 2];
        for (i, &value) in values.iter().enumerate().take(count) {
            let bits = bits(ctx, i);
            let level = high(value, bits);
            if !joint {
                w.flag(level > 0); // IS_DC_CH_FLAG
            }
            means[usize::from(i > 0)] += i64::from(level > 0);
            // 8.7.12's `DECODE_DC( )`.
            if level > 0 {
                abs_level(w, ctx, BAND, i > 0, 0, level + 1);
            }
            w.put(low(value, bits), bits);
            if value != 0 {
                w.flag(value < 0);
            }
        }
        ctx.model_dc.update(means, BAND, self.colour, count);
        if pos.reset_context {
            ctx.adapt_dc();
        }
    }

    /// 8.7.16.1's `MB_LP( )`, and 9.6.2.4 undone.
    fn lowpass(&mut self, pos: &MbPos, mode: u8) {
        const BAND: usize = 1;
        let (plane, count) = (self.plane, self.plane.g.components);
        let mut values = [[0i32; 16]; 3];
        for (i, values) in values.iter_mut().enumerate().take(count) {
            for (j, value) in values.iter_mut().enumerate().skip(1) {
                let beside = match (mode, j) {
                    (0, 4 | 8 | 12) => plane.dclp(pos.index - 1, i, j),
                    (1, 1..=3) => plane.dclp(pos.index - plane.g.mb_width, i, j),
                    _ => 0,
                };
                *value = plane.dclp(pos.index, i, j).wrapping_sub(beside);
            }
        }
        let w = Tile::to(&mut self.out, Band::Lowpass);
        let ctx = &mut self.context;
        if pos.reset_totals {
            ctx.scan_lp.reset_totals();
        }
        let bits = [0, 1].map(|index| model(ctx.model_lp.bits[index]));
        let bits = |i: usize| bits[usize::from(i > 0)];
        let coded = |i: usize| values[i].iter().any(|&value| high(value, bits(i)) > 0);
        let pattern = (0..count).fold(0, |of, i| of | i32::from(coded(i)) << i);
        if self.colour == InternalClrFmt::Yuv444 {
            // The cast is exact: there are three components here.
            let max = count as i32 * 4 - 5;
            match ctx.cbplp_code() {
                Some(true) => vlc(w, tables::CBPLP_YUV1_444, (max - pattern) as u8),
                Some(false) => vlc(w, tables::CBPLP_YUV1_444, pattern as u8),
                None => w.put(pattern as u32, count as u32),
            }
            ctx.count_cbplp(pattern, max);
        } else {
            (0..count).for_each(|i| w.flag(pattern >> i & 1 != 0));
        }
        let mut means = [0i64; 2];
        for (i, values) in values.iter().enumerate().take(count) {
            let bits = bits(i);
            if pattern >> i & 1 != 0 {
                let mut scan = ctx.scan_lp;
                means[usize::from(i > 0)] += block(w, ctx, &mut scan, values, bits, (BAND, i > 0));
                ctx.scan_lp = scan;
            }
            // 8.7.16.2's `REFINE_LP( )`.
            refined(w, values, bits);
        }
        ctx.model_lp.update(means, BAND, self.colour, count);
        if pos.reset_context {
            ctx.adapt_lp();
        }
    }

    /// 8.7.17.2's `MB_CBPHP( )`, and 8.7.18.2's `MB_HP( )` with 8.7.19.1's
    /// `MB_FLEXBITS( )`, or 8.7.18.3's `MB_HP_FLEX( )` where they share a
    /// packet.
    fn highpass(&mut self, pos: &MbPos, mode: u8) {
        const BAND: usize = 2;
        let (plane, count) = (self.plane, self.plane.g.components);
        let bits = [0, 1].map(|index| model(self.context.model_hp.bits[index]));
        let bits = |i: usize| bits[usize::from(i > 0)];
        let mut values = [[0i32; 256]; 3];
        let mut patterns = [0u32; 3];
        for i in 0..count {
            values[i] = plane.highpass(pos, i, mode);
            for (at, &block) in tables::HIER_SCAN_ORDER.iter().enumerate() {
                let block = &values[i][16 * block + 1..16 * block + 16];
                let coded = block.iter().any(|&value| high(value, bits(i)) > 0);
                patterns[i] |= u32::from(coded) << at;
            }
        }
        let differences = self.differences(pos, &patterns[..count]);
        let ctx = &mut self.context;
        coded_block_patterns(
            Tile::to(&mut self.out, Band::Highpass),
            ctx,
            &differences[..count],
        );

        if pos.reset_totals {
            ctx.scan_hp_hor.reset_totals();
            ctx.scan_hp_ver.reset_totals();
        }
        // 8.11.7: one scan where the coefficients are predicted from above, and
        // the other everywhere else.
        let mut scan = if mode == 1 {
            ctx.scan_hp_ver
        } else {
            ctx.scan_hp_hor
        };
        let mut means = [0i64; 2];
        for (i, values) in values.iter().enumerate().take(count) {
            for (at, &of) in tables::HIER_SCAN_ORDER.iter().enumerate() {
                let mut values16 = [0; 16];
                values16[1..].copy_from_slice(&values[16 * of + 1..16 * of + 16]);
                if patterns[i] >> at & 1 != 0 {
                    let w = Tile::to(&mut self.out, Band::Highpass);
                    means[usize::from(i > 0)] +=
                        block(w, ctx, &mut scan, &values16, bits(i), (BAND, i > 0));
                }
                // 8.7.19.2's `BLOCK_FLEXBITS( )`.
                refined(Tile::to(&mut self.out, Band::Flexbits), &values16, bits(i));
            }
        }
        if mode == 1 {
            ctx.scan_hp_ver = scan;
        } else {
            ctx.scan_hp_hor = scan;
        }
        ctx.model_hp.update(means, BAND, self.colour, count);
        if pos.reset_context {
            ctx.adapt_hp();
        }
    }

    /// 8.7.17.5's prediction taken from the patterns of a macroblock's blocks,
    /// which are kept for those after it.
    fn differences(&mut self, pos: &MbPos, patterns: &[u32]) -> [u32; 3] {
        let g = self.plane.g;
        let mut differences = [0; 3];
        for (i, &pattern) in patterns.iter().enumerate() {
            let beside = pos.pattern_beside(g, i, self.patterns);
            let cbphp = &mut self.context.cbphp;
            differences[i] = cbphp.difference(usize::from(i > 0), pattern, beside);
            self.patterns[pos.index * g.components + i] = pattern;
        }
        differences
    }
}

/// 8.7.13's `DECODE_ABS_LEVEL( )`: a level of 2 or more.
fn abs_level(
    w: &mut BitWriter,
    ctx: &mut Context,
    band: usize,
    chroma: bool,
    context: u8,
    level: u32,
) {
    /// `iRemap[ ]` and `iFixedLen[ ]`: the first level of each index and how
    /// many bits say which of those from it on.
    const FROM: [(u32, u32); 6] = [(2, 0), (3, 0), (4, 1), (6, 2), (10, 2), (14, 2)];
    /// The index whose level has its own length written, and the first it has.
    const ESCAPE: u8 = 6;
    const ESCAPED: u32 = 2 + (1 << 4);
    let of = &mut ctx.vlc[slot::abs_level(band, chroma, context)];
    let mut index = |w: &mut BitWriter, index: u8| {
        vlc(w, of.table(&tables::ABS_LEVEL_INDEX), index);
        of.count1(&tables::ABS_LEVEL_INDEX_DELTA[0], index);
    };
    if level < ESCAPED {
        let at = FROM.partition_point(|&(from, _)| from <= level).max(1) - 1;
        let (from, bits) = FROM[at];
        index(w, at as u8);
        w.put(level - from, bits);
        return;
    }
    index(w, ESCAPE);
    // 2 + 2^iFixed and up, from an `iFixed` of 4: FIXED_NUM is what it is past
    // that, and where four bits don't hold it FIXED_NUM_EXT goes on, and then
    // FIXED_NUM_EXT2.
    let past = level - 2;
    let fixed = past.ilog2();
    let more = fixed.saturating_sub(19);
    w.put((fixed - 4).min(15), 4);
    if fixed >= 19 {
        w.put(more.min(3), 2);
        if more >= 3 {
            w.put(more - 3, 3);
        }
    }
    w.put(past - (1 << fixed), fixed);
}

/// 8.7.18.6's `DECODE_RUN( )`: a run of 1 to `most` coefficients of nothing.
fn run(w: &mut BitWriter, run: u32, most: u32) {
    /// `iRemap[ ]` and `iFixedLen[ ]`, five for each of the three bins.
    const FROM: [[(u32, u32); 5]; 3] = [
        [(1, 0), (2, 0), (3, 1), (5, 1), (7, 3)],
        [(1, 0), (2, 0), (3, 1), (5, 1), (7, 2)],
        [(1, 0), (2, 0), (3, 0), (4, 0), (5, 1)],
    ];
    match most {
        // One is all there is room for.
        0 | 1 => {}
        2 => vlc(w, tables::RUN_VALUE_2, run as u8),
        3 => vlc(w, tables::RUN_VALUE_3, run as u8),
        4 => vlc(w, tables::RUN_VALUE_4, run as u8),
        _ => {
            // `iRunBin[ ]`.
            let bin = match most {
                5 | 6 => 2,
                7..=10 => 1,
                _ => 0,
            };
            let at = FROM[bin].partition_point(|&(from, _)| from <= run).max(1) - 1;
            let (from, bits) = FROM[bin][at];
            vlc(w, tables::RUN_INDEX, at as u8);
            w.put(run - from, bits);
        }
    }
}

/// 8.7.18.5's `DECODE_BLOCK( )`: the high bits of a block's fifteen
/// coefficients, one of which at least is not nothing, as runs and levels along
/// `scan`. Returns how many there are.
fn block(
    w: &mut BitWriter,
    ctx: &mut Context,
    scan: &mut Scan,
    values: &[i32; 16],
    bits: u32,
    (band, chroma): (usize, bool),
) -> i64 {
    // Each coefficient that is there, and how many before it are not. The order
    // changes as they are taken, but only behind the one that is.
    let mut there = [(0u32, 0u32, false); 15];
    let (mut count, mut skipped) = (0, 0);
    for i in 1..16 {
        let value = values[usize::from(scan.order[i])];
        let level = high(value, bits);
        if level == 0 {
            skipped += 1;
            continue;
        }
        there[count] = (skipped, level, value < 0);
        (count, skipped) = (count + 1, 0);
        scan.place(i);
    }
    let there = &there[..count];
    // `iSRn`: nothing after this one, one at once, or one after a run.
    let after = |k: usize| match there.get(k + 1) {
        None => 0u8,
        Some((0, ..)) => 1,
        Some(_) => 2,
    };
    let (mut location, mut context) = (1u32, 0u8);
    for (k, &(skipped, level, negative)) in there.iter().enumerate() {
        let next = after(k);
        let many = u8::from(level > 1);
        if k == 0 {
            // 8.7.18.8's `DECODE_FIRST_INDEX( )`.
            let at_once = u8::from(skipped == 0);
            let index = at_once | many << 1 | next << 2;
            let of = &mut ctx.vlc[slot::first_index(band, chroma)];
            vlc(w, of.table(&tables::FIRST_INDEX), index);
            of.count2(&tables::FIRST_INDEX_DELTA, index);
            context = at_once & next;
        } else {
            if skipped > 0 {
                run(w, skipped, 15 - location);
            }
            location += skipped + 1;
            // 8.7.18.7's `DECODE_INDEX( )`, by how many places are left.
            let index = many | next << 1;
            match location {
                ..=14 => {
                    let of = &mut ctx.vlc[slot::index(band, chroma, context)];
                    vlc(w, of.table(&tables::INDEX_A), index);
                    of.count2(&tables::INDEX1_DELTA, index);
                }
                15 => vlc(w, tables::INDEX_B, index),
                _ => w.flag(many != 0), // INDEX_C_FLAG
            }
            context &= next;
        }
        w.flag(negative);
        if level > 1 {
            abs_level(w, ctx, band, chroma, context, level);
        }
        if k == 0 {
            if skipped > 0 {
                run(w, skipped, 15 - location);
            }
            location += skipped + 1;
        }
    }
    count as i64
}

/// The low `bits` of a block's coefficients in the order of `iTranspose444[ ]`:
/// `REFINE_LP( )` (8.7.16.2) and `DECODE_FLEX( )` (8.7.19.3), which are the same
/// but for the packet. One whose high bits said nothing has its sign here, if
/// there is anything of it.
fn refined(w: &mut BitWriter, values: &[i32; 16], bits: u32) {
    if bits == 0 {
        return;
    }
    for &j in &tables::TRANSPOSE_444[1..] {
        let value = values[j];
        let rest = low(value, bits);
        w.put(rest, bits);
        if rest != 0 && high(value, bits) == 0 {
            w.flag(value < 0);
        }
    }
}

/// 8.7.17.2's `MB_CBPHP( )` for the patterns of a macroblock's blocks as they
/// differ from what is predicted of them.
fn coded_block_patterns(w: &mut BitWriter, ctx: &mut Context, patterns: &[u32]) {
    // Three components are coded at once, and one by itself.
    let joint = patterns.len() > 1;
    let nibble = |i: usize, group: u32| patterns.get(i).map_or(0, |of| of >> (4 * group) & 0xF);
    let any = |group: u32| (0..patterns.len()).any(|i| nibble(i, group) != 0);
    let groups = (0..4).fold(0, |of, group| of | u32::from(any(group)) << group);
    let count = groups.count_ones() as u8;
    let of = &mut ctx.vlc[slot::NUM_CBPHP];
    vlc(w, of.table(&tables::NUM_CBPHP), count);
    of.count1(&tables::NUM_CBPHP_DELTA[0], count);
    refined_pattern(w, groups);
    for group in (0..4).filter(|group| groups >> group & 1 != 0) {
        // Table 57 parts the sixteen patterns of four blocks into six, and says
        // which of a part's is meant in `iFLC[ ]` bits.
        let luma = nibble(0, group);
        let (part, bits, which) = PARTS[luma as usize];
        let chroma = u8::from(nibble(1, group) != 0) | u8::from(nibble(2, group) != 0) << 1;
        let of = &mut ctx.vlc[slot::NUM_BLK_CBPHP];
        let mut number = |w: &mut BitWriter, value: u8| {
            let (codes, delta): (&[&[tables::Code]; 2], &[i32]) = if joint {
                (
                    &tables::NUM_BLKCBPHP_CHROMA,
                    &tables::NUM_BLKCBPHP_DELTA_CHROMA[0],
                )
            } else {
                (
                    &tables::NUM_BLKCBPHP_YONLY,
                    &tables::NUM_BLKCBPHP_DELTA_YONLY[0],
                )
            };
            vlc(w, of.table(codes), value);
            of.count1(delta, value);
        };
        // `NUM_BLKCBPHP` is one less than the part, or with some of the chroma
        // the part and five; its last value stands for the last three of those.
        if chroma == 0 {
            number(w, part - 1);
        } else {
            number(w, part.min(3) + 5);
            vlc(w, tables::CHR_CBPHP, chroma - 1);
            if part >= 3 {
                vlc(w, tables::CHR_CBPHP, part - 3); // VAL_INC
            }
        }
        w.put(which, bits);
        for i in 1..patterns.len() {
            let blocks = nibble(i, group);
            if blocks != 0 {
                vlc(w, tables::NUM_CH_BLK, blocks.count_ones() as u8 - 1);
                refined_pattern(w, blocks);
            }
        }
    }
}

/// For each pattern of four blocks, which of the six parts it is in, and its
/// place there in a number of bits: Table 57's `iFLC[ ]`, `iOff[ ]` and `iOut[ ]`
/// read from the pattern's side.
const PARTS: [(u8, u32, u32); 16] = [
    (0, 0, 0),
    (1, 2, 0),
    (1, 2, 1),
    (2, 1, 0),
    (1, 2, 2),
    (3, 2, 0),
    (3, 2, 1),
    (4, 2, 0),
    (1, 2, 3),
    (3, 2, 2),
    (3, 2, 3),
    (4, 2, 1),
    (2, 1, 1),
    (4, 2, 2),
    (4, 2, 3),
    (5, 0, 0),
];

/// 8.7.17.3's `REFINE_CBPHP( )`: which of four, their number being known.
fn refined_pattern(w: &mut BitWriter, pattern: u32) {
    match pattern.count_ones() {
        1 => w.put(pattern.trailing_zeros(), 2),
        2 => vlc(w, tables::REF_CBPHP1, pattern as u8),
        // The one that is not there.
        3 => w.put((pattern ^ 0xF).trailing_zeros(), 2),
        _ => {}
    }
}

#[cfg(test)]
#[path = "../tests/encode_coefficients.rs"]
mod tests;
