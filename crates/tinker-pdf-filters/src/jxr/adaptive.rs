//! ITU-T T.832 8.8 to 8.12: the state that adapts as a tile is coded.
//!
//! Which of its code tables a symbol is written by (8.8), where a coded block
//! pattern is expected to have its bits (8.9, 8.10), the order a block's
//! coefficients are taken in (8.11) and how many of a coefficient's low bits
//! are left out of its variable-length code (8.12) are none of them said in the
//! codestream. A decoder has them from what it has read before, and an encoder
//! from what it has written: "As the discriminants are computed based on
//! previously coded symbols both at the encoder and at the decoder" (8.8.1),
//! one state serves both, and it is here, apart from the reader
//! ([`super::coefficients`]) and the writer ([`super::encode`]) that carry it
//! along.
//!
//! A function here takes what was coded, after it was: a table is chosen, the
//! symbol read or written by it, and the symbol then counted.

#![deny(clippy::float_arithmetic)]

use super::headers::InternalClrFmt;
use super::tables;

// --- 8.8: adaptive VLC code table selection -----------------------------

/// 8.8's `AdaptiveVLC` data structure.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AdaptiveVlc {
    pub(crate) table_index: usize,
    pub(crate) delta_table_index: usize,
    pub(crate) delta2_table_index: usize,
    pub(crate) discrim1: i32,
    pub(crate) discrim2: i32,
}

impl AdaptiveVlc {
    /// 8.8.3.5's `InitializeVLCTable1( )` — a symbol with exactly two code
    /// tables, where only `DiscrimVal1` exists.
    pub(crate) const fn init1() -> Self {
        Self {
            table_index: 0,
            delta_table_index: 0,
            delta2_table_index: 0,
            discrim1: 0,
            discrim2: 0,
        }
    }

    /// 8.8.3.6's `InitializeVLCTable2( )` — three or more code tables.
    /// `TableIndex` starts at **1**, not 0; that is the clause's own choice.
    pub(crate) const fn init2() -> Self {
        Self {
            table_index: 1,
            delta_table_index: 0,
            delta2_table_index: 1,
            discrim1: 0,
            discrim2: 0,
        }
    }

    /// The code table in force of `codes`, all those the symbol has.
    pub(crate) fn table<'a>(&self, codes: &[&'a [tables::Code]]) -> &'a [tables::Code] {
        let at = self.table_index.min(codes.len().saturating_sub(1));
        codes.get(at).copied().unwrap_or_default()
    }

    /// `value` coded, of a symbol with exactly two code tables: `delta` is the
    /// one row its table of 8.8.2 has.
    pub(crate) fn count1(&mut self, delta: &[i32], value: u8) {
        let by = delta.get(usize::from(value)).copied().unwrap_or(0);
        self.discrim1 = self.discrim1.saturating_add(by);
    }

    /// `value` coded, of a symbol with three code tables or more, whose table of
    /// 8.8.2 has a row for each step between two of them.
    pub(crate) fn count2<const N: usize>(&mut self, deltas: &[[i32; N]], value: u8) {
        let last = deltas.len().saturating_sub(1);
        let by = |row: usize| {
            let row = deltas.get(row.min(last));
            row.and_then(|row| row.get(usize::from(value)))
                .copied()
                .unwrap_or(0)
        };
        let (down, up) = (by(self.delta_table_index), by(self.delta2_table_index));
        self.discrim1 = self.discrim1.saturating_add(down);
        self.discrim2 = self.discrim2.saturating_add(up);
    }

    /// 8.8.4.4's `AdaptVLCTable1( )`.
    pub(crate) fn adapt1(&mut self) {
        if self.discrim1 < -8 && self.table_index != 0 {
            self.table_index -= 1;
            self.discrim1 = 0;
        } else if self.discrim1 > 8 && self.table_index != 1 {
            self.table_index += 1;
            self.discrim1 = 0;
        } else {
            self.discrim1 = self.discrim1.clamp(-64, 64);
        }
    }

    /// 8.8.4.5's `AdaptVLCTable2( )`. `DiscrimVal1` only ever moves the table
    /// index down and `DiscrimVal2` only ever moves it up.
    pub(crate) fn adapt2(&mut self, max_table_index: usize) {
        let mut changed = false;
        if self.discrim1 < -8 && self.table_index != 0 {
            self.table_index -= 1;
            changed = true;
        } else if self.discrim2 > 8 && self.table_index != max_table_index {
            self.table_index += 1;
            changed = true;
        }
        if changed {
            self.discrim1 = 0;
            self.discrim2 = 0;
            if self.table_index == max_table_index {
                self.delta_table_index = self.table_index.saturating_sub(1);
                self.delta2_table_index = self.table_index.saturating_sub(1);
            } else if self.table_index == 0 {
                self.delta_table_index = 0;
                self.delta2_table_index = 0;
            } else {
                self.delta_table_index = self.table_index - 1;
                self.delta2_table_index = self.table_index;
            }
        } else {
            self.discrim1 = self.discrim1.clamp(-64, 64);
            self.discrim2 = self.discrim2.clamp(-64, 64);
        }
    }
}

/// Slots for every `AdaptiveVLC` instance 8.8.3 names, in the order
/// 8.8.3.1 to 8.8.3.4 name them.
///
/// Plain constants rather than an enum: the only operation is indexing an
/// array, and an enum whose variants are never constructed — only cast for
/// their discriminant — reads to the compiler as dead code.
pub(crate) mod slot {
    pub(crate) const ABS_LEVEL_DC_LUM: usize = 0;
    pub(crate) const ABS_LEVEL_DC_CHR: usize = 1;
    pub(crate) const FIRST_IND_LP_LUM: usize = 2;
    pub(crate) const IND_LP_LUM0: usize = 3;
    pub(crate) const IND_LP_LUM1: usize = 4;
    pub(crate) const FIRST_IND_LP_CHR: usize = 5;
    pub(crate) const IND_LP_CHR0: usize = 6;
    pub(crate) const IND_LP_CHR1: usize = 7;
    pub(crate) const ABS_LEVEL_LP0: usize = 8;
    pub(crate) const ABS_LEVEL_LP1: usize = 9;
    pub(crate) const FIRST_IND_HP_LUM: usize = 10;
    pub(crate) const IND_HP_LUM0: usize = 11;
    pub(crate) const IND_HP_LUM1: usize = 12;
    pub(crate) const FIRST_IND_HP_CHR: usize = 13;
    pub(crate) const IND_HP_CHR0: usize = 14;
    pub(crate) const IND_HP_CHR1: usize = 15;
    pub(crate) const ABS_LEVEL_HP0: usize = 16;
    pub(crate) const ABS_LEVEL_HP1: usize = 17;
    pub(crate) const NUM_CBPHP: usize = 18;
    pub(crate) const NUM_BLK_CBPHP: usize = 19;
    pub(crate) const COUNT: usize = 20;

    /// `ABS_LEVEL_INDEX`'s structure for a coefficient of `band`, 0 for DC, 1 for
    /// LP and 2 for HP (Table 50): by its colour in the DC band, and by
    /// `iContext` in the other two.
    pub(crate) const fn abs_level(band: usize, chroma: bool, context: u8) -> usize {
        match (band, chroma, context != 0) {
            (0, false, _) => ABS_LEVEL_DC_LUM,
            (0, true, _) => ABS_LEVEL_DC_CHR,
            (1, _, false) => ABS_LEVEL_LP0,
            (1, _, true) => ABS_LEVEL_LP1,
            (_, _, false) => ABS_LEVEL_HP0,
            (_, _, true) => ABS_LEVEL_HP1,
        }
    }

    /// `FIRST_INDEX`'s structure (Table 75).
    pub(crate) const fn first_index(band: usize, chroma: bool) -> usize {
        match (band, chroma) {
            (1, false) => FIRST_IND_LP_LUM,
            (1, true) => FIRST_IND_LP_CHR,
            (_, false) => FIRST_IND_HP_LUM,
            (_, true) => FIRST_IND_HP_CHR,
        }
    }

    /// `INDEX_A`'s structure (Table 74).
    pub(crate) const fn index(band: usize, chroma: bool, context: u8) -> usize {
        match (band, chroma, context != 0) {
            (1, false, false) => IND_LP_LUM0,
            (1, false, true) => IND_LP_LUM1,
            (1, true, false) => IND_LP_CHR0,
            (1, true, true) => IND_LP_CHR1,
            (_, false, false) => IND_HP_LUM0,
            (_, false, true) => IND_HP_LUM1,
            (_, true, false) => IND_HP_CHR0,
            (_, true, true) => IND_HP_CHR1,
        }
    }
}

/// The twelve slots 8.8.3.6 initializes — every `FIRST_INDEX` and `INDEX_A`
/// structure, which are the ones with more than two code tables.
const MULTI_TABLE_SLOTS: [usize; 12] = [
    slot::FIRST_IND_LP_LUM,
    slot::IND_LP_LUM0,
    slot::IND_LP_LUM1,
    slot::FIRST_IND_LP_CHR,
    slot::IND_LP_CHR0,
    slot::IND_LP_CHR1,
    slot::FIRST_IND_HP_LUM,
    slot::IND_HP_LUM0,
    slot::IND_HP_LUM1,
    slot::FIRST_IND_HP_CHR,
    slot::IND_HP_CHR0,
    slot::IND_HP_CHR1,
];

// --- 8.12: adaptive coefficient normalization ---------------------------

/// 8.12's `Model` data structure: `MState` and `MBits`, luma and chroma.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Model {
    state: [i32; 2],
    pub(crate) bits: [i32; 2],
}

impl Model {
    /// 8.12.1's `InitializeModelMB( )`.
    pub(crate) const fn init(band: i32) -> Self {
        let b = (2 - band) * 4;
        Self {
            state: [0, 0],
            bits: [b, b],
        }
    }

    /// 8.12.2's `UpdateModelMB( )` for the 4:4:4 and single-component
    /// layouts. `iWeight2[ ]`'s YUV420 and YUV422 rows are absent because no
    /// codestream reaching here has those internal formats.
    pub(crate) fn update(
        &mut self,
        lap_mean: [i64; 2],
        band: usize,
        fmt: InternalClrFmt,
        components: usize,
    ) {
        const MODEL_WEIGHT: i64 = 70;
        let mut mean = lap_mean;
        mean[0] = mean[0].saturating_mul(i64::from(tables::MODEL_WEIGHT_0[band]));
        let w1 = tables::MODEL_WEIGHT_1[band]
            .get(components.saturating_sub(1))
            .copied()
            .unwrap_or(0);
        mean[1] = mean[1].saturating_mul(i64::from(w1));
        if band == 2 {
            mean[1] >>= 4;
        }
        let models = usize::from(!matches!(fmt, InternalClrFmt::YOnly)) + 1;
        for (j, &lap) in mean.iter().enumerate().take(models) {
            let mut ms = i64::from(self.state[j]);
            let mut delta = (lap - MODEL_WEIGHT) >> 2;
            if delta <= -8 {
                delta += 4;
                if delta < -16 {
                    delta = -16;
                }
                ms += delta;
                if ms < -8 {
                    if self.bits[j] == 0 {
                        ms = -8;
                    } else {
                        ms = 0;
                        self.bits[j] -= 1;
                    }
                }
            } else if delta >= 8 {
                delta -= 4;
                if delta > 15 {
                    delta = 15;
                }
                ms += delta;
                if ms > 8 {
                    if self.bits[j] >= 15 {
                        self.bits[j] = 15;
                        ms = 8;
                    } else {
                        ms = 0;
                        self.bits[j] += 1;
                    }
                }
            }
            // Bounded by the branches above plus a delta in [-16, 15]; the
            // clamp guards a future edit rather than a reachable path.
            self.state[j] = ms.clamp(-64, 64) as i32;
        }
    }
}

// --- 8.10: adaptive CBPHP prediction ------------------------------------

/// 8.10's `CBPHPModelHP` data structure.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CbpHpModel {
    pub(crate) state: [i32; 2],
    ones: [i32; 2],
    zeroes: [i32; 2],
}

impl CbpHpModel {
    /// 8.10.1's `InitializeCBPHPModel( )`.
    pub(crate) const fn init() -> Self {
        Self {
            state: [0, 0],
            ones: [-4, -4],
            zeroes: [4, 4],
        }
    }

    /// 8.10.2's `UpdateCBPHPModel( )`.
    pub(crate) fn update(&mut self, i: usize, n_orig: i32) {
        const N_DIFF: i32 = 3;
        let i = i.min(1);
        self.ones[i] = (self.ones[i] + n_orig - N_DIFF).clamp(-16, 15);
        self.zeroes[i] = (self.zeroes[i] + 16 - n_orig - N_DIFF).clamp(-16, 15);
        self.state[i] = if self.ones[i] < 0 {
            if self.ones[i] < self.zeroes[i] {
                1
            } else {
                2
            }
        } else if self.zeroes[i] < 0 {
            2
        } else {
            0
        };
    }
}

/// 8.7.17.5.2's prediction of one block from another, a step after another: the
/// blocks predicted from, as a mask of the pattern, and how far on those
/// predicted are. No step reads what it writes, so each undoes itself.
const FROM_BLOCK_TO_BLOCK: [(u32, u32); 6] = [
    (0x0001, 1),
    (0x0002, 3),
    (0x0010, 1),
    (0x0033, 2),
    (0x00CC, 6),
    (0x3300, 2),
];

impl CbpHpModel {
    /// Which of a macroblock's sixteen blocks have coefficients that are coded,
    /// from how that differs from what is predicted (8.7.17.5.2). `chroma` is 0
    /// for the luma and 1 for the chroma, and `beside` says whether the block
    /// next to the first one had any.
    pub(crate) fn pattern(&mut self, chroma: usize, difference: u32, beside: u32) -> u32 {
        let mut pattern = difference;
        match self.state[chroma.min(1)] {
            0 => {
                pattern ^= beside;
                for (from, on) in FROM_BLOCK_TO_BLOCK {
                    pattern ^= (pattern & from) << on;
                }
            }
            2 => pattern ^= 0xFFFF,
            _ => {}
        }
        pattern &= 0xFFFF;
        // The cast is exact: a 16-bit population count is at most 16.
        self.update(chroma, pattern.count_ones() as i32);
        pattern
    }

    /// [`CbpHpModel::pattern`] the other way: what `pattern` differs by.
    pub(crate) fn difference(&mut self, chroma: usize, pattern: u32, beside: u32) -> u32 {
        let mut difference = pattern;
        match self.state[chroma.min(1)] {
            0 => {
                for (from, on) in FROM_BLOCK_TO_BLOCK.into_iter().rev() {
                    difference ^= (difference & from) << on;
                }
                difference ^= beside;
            }
            2 => difference ^= 0xFFFF,
            _ => {}
        }
        self.update(chroma, pattern.count_ones() as i32);
        difference & 0xFFFF
    }
}

// --- 8.11: adaptive inverse scanning ------------------------------------

/// One adaptive scan order and the totals that reorder it (8.11.1).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scan {
    pub(crate) order: [u8; 16],
    totals: [i32; 16],
}

impl Scan {
    pub(crate) const fn new(order: [u8; 16]) -> Self {
        Self {
            order,
            totals: tables::SCAN_TOTALS,
        }
    }

    /// The body 8.11.6's `AdaptiveLPScan( )` and 8.11.7's `AdaptiveHPScan( )`
    /// share: return the raster position, bump the total, and bubble the
    /// entry one place forward if it has overtaken its neighbour.
    ///
    /// `None` when `i` is outside 1..=15, which a conformant codestream never
    /// produces — a block holds fifteen coefficients at positions 1 to 15.
    pub(crate) fn place(&mut self, i: usize) -> Option<usize> {
        if !(1..=15).contains(&i) {
            return None;
        }
        let k = usize::from(self.order[i]);
        self.totals[i] += 1;
        if i > 1 && self.totals[i] > self.totals[i - 1] {
            self.totals.swap(i, i - 1);
            self.order.swap(i, i - 1);
        }
        Some(k)
    }

    /// 8.11.4 and 8.11.5's `ResetTotals...( )`.
    pub(crate) fn reset_totals(&mut self) {
        self.totals = tables::SCAN_TOTALS;
    }
}

// --- the per-tile adaptive state ----------------------------------------

/// Everything `bInitializeContext` resets at the top-left macroblock of a
/// tile, held together so that "initialize the context" is one expression.
pub(crate) struct Context {
    pub(crate) vlc: [AdaptiveVlc; slot::COUNT],
    pub(crate) model_dc: Model,
    pub(crate) model_lp: Model,
    pub(crate) model_hp: Model,
    pub(crate) cbphp: CbpHpModel,
    pub(crate) scan_lp: Scan,
    pub(crate) scan_hp_hor: Scan,
    pub(crate) scan_hp_ver: Scan,
    /// 8.9's `CountZeroCBPLP` and `CountMaxCBPLP`.
    pub(crate) count_zero_cbplp: i32,
    pub(crate) count_max_cbplp: i32,
}

impl Context {
    pub(crate) fn new() -> Self {
        let mut vlc = [AdaptiveVlc::init1(); slot::COUNT];
        for i in MULTI_TABLE_SLOTS {
            vlc[i] = AdaptiveVlc::init2();
        }
        Self {
            vlc,
            model_dc: Model::init(0),
            model_lp: Model::init(1),
            model_hp: Model::init(2),
            cbphp: CbpHpModel::init(),
            scan_lp: Scan::new(tables::SCAN_ORDER_0),
            scan_hp_hor: Scan::new(tables::SCAN_ORDER_0),
            scan_hp_ver: Scan::new(tables::SCAN_ORDER_1),
            count_zero_cbplp: 1,
            count_max_cbplp: 1,
        }
    }

    /// Whether the next macroblock's `CBPLP` is written in Table 55's code and
    /// not in a bit for each component, and if so whether it is taken from
    /// `iMax` first (Table 53).
    pub(crate) fn cbplp_code(&self) -> Option<bool> {
        (self.count_zero_cbplp <= 0 || self.count_max_cbplp < 0)
            .then_some(self.count_max_cbplp < self.count_zero_cbplp)
    }

    /// 8.9.3's `UpdateCountCBPLP( )`.
    pub(crate) fn count_cbplp(&mut self, cbplp: i32, max: i32) {
        self.count_zero_cbplp =
            (self.count_zero_cbplp + 1 - 4 * i32::from(cbplp == 0)).clamp(-8, 7);
        self.count_max_cbplp =
            (self.count_max_cbplp + 1 - 4 * i32::from(cbplp == max)).clamp(-8, 7);
    }

    /// 8.8.4.1's `AdaptDC( )`.
    pub(crate) fn adapt_dc(&mut self) {
        self.vlc[slot::ABS_LEVEL_DC_LUM].adapt1();
        self.vlc[slot::ABS_LEVEL_DC_CHR].adapt1();
    }

    /// 8.8.4.2's `AdaptLP( )`. The `iMaxTableIndex` arguments are the
    /// clause's: 4 for the five-table `FIRST_INDEX` structures and 3 for the
    /// four-table `INDEX_A` ones.
    pub(crate) fn adapt_lp(&mut self) {
        self.vlc[slot::FIRST_IND_LP_LUM].adapt2(4);
        self.vlc[slot::IND_LP_LUM0].adapt2(3);
        self.vlc[slot::IND_LP_LUM1].adapt2(3);
        self.vlc[slot::FIRST_IND_LP_CHR].adapt2(4);
        self.vlc[slot::IND_LP_CHR0].adapt2(3);
        self.vlc[slot::IND_LP_CHR1].adapt2(3);
        self.vlc[slot::ABS_LEVEL_LP0].adapt1();
        self.vlc[slot::ABS_LEVEL_LP1].adapt1();
    }

    /// 8.8.4.3's `AdaptHP( )`, which also adapts the two CBPHP structures.
    pub(crate) fn adapt_hp(&mut self) {
        self.vlc[slot::FIRST_IND_HP_LUM].adapt2(4);
        self.vlc[slot::IND_HP_LUM0].adapt2(3);
        self.vlc[slot::IND_HP_LUM1].adapt2(3);
        self.vlc[slot::FIRST_IND_HP_CHR].adapt2(4);
        self.vlc[slot::IND_HP_CHR0].adapt2(3);
        self.vlc[slot::IND_HP_CHR1].adapt2(3);
        self.vlc[slot::ABS_LEVEL_HP0].adapt1();
        self.vlc[slot::ABS_LEVEL_HP1].adapt1();
        self.vlc[slot::NUM_CBPHP].adapt1();
        self.vlc[slot::NUM_BLK_CBPHP].adapt1();
    }
}
