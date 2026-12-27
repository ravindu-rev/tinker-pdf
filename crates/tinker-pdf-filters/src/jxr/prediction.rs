//! ITU-T T.832 9.6: which way a macroblock's coefficients are predicted.
//!
//! Nothing in the codestream says it. A decoder finds it from the coefficients
//! it has, and "the coefficient prediction process is the same as the
//! corresponding process in the decoder" (D.6): an encoder that takes a
//! prediction away finds it here too, from the coefficients a decoder will have.

#![deny(clippy::float_arithmetic)]

use super::coefficients::MbPos;

/// How many times as much one direction has to change as the other before it is
/// left alone, in 9.6.1.3 and 9.6.3.2 alike.
const OR_WT: i64 = 4;

/// The chroma loops of 9.6.1.3 and 9.6.3.2 run over components 1 and 2 only,
/// whatever `NumComponents` is.
const fn at_most_3(components: usize) -> usize {
    if components > 3 {
        3
    } else {
        components
    }
}

/// 9.6.1.3's `CalcDCPredMode( )` for the macroblock at `pos`, of an image plane
/// `across` macroblocks wide: 0 from the left, 1 from above, 2 from both and 3
/// from neither. `dc` is the DC coefficient of a macroblock's component as
/// 9.6.1.5 keeps it, before it is dequantized.
pub(crate) fn dc_mode(
    pos: &MbPos,
    across: usize,
    components: usize,
    dc: impl Fn(usize, usize) -> i32,
) -> u8 {
    if pos.left_edge && pos.top_edge {
        return 3;
    }
    if pos.left_edge {
        return 1;
    }
    if pos.top_edge {
        return 0;
    }
    let left_mb = pos.index - 1;
    let top_mb = pos.index - across;
    let top_left_mb = top_mb - 1;
    let abs = |a: i32, b: i32| i64::from(a.wrapping_sub(b).unsigned_abs());
    let mut hor = abs(dc(top_left_mb, 0), dc(left_mb, 0));
    let mut ver = abs(dc(top_left_mb, 0), dc(top_mb, 0));
    if components > 1 {
        // 4:4:4 is the only multi-component internal format there is here, so
        // 9.6.1.3's `iScale` is its default of 2.
        hor *= 2;
        ver *= 2;
        for i in 1..at_most_3(components) {
            let tl = dc(top_left_mb, i);
            hor += abs(tl, dc(left_mb, i));
            ver += abs(tl, dc(top_mb, i));
        }
    }
    if hor.saturating_mul(OR_WT) < ver {
        1
    } else if ver.saturating_mul(OR_WT) < hor {
        0
    } else {
        2
    }
}

/// 9.6.3.2's `CalcHPPredMode( )`: 0 from the block on the left, 1 from the one
/// above and 2 from neither. `lp` is a component's LP coefficient, in raster
/// order and dequantized.
pub(crate) fn hp_mode(components: usize, lp: impl Fn(usize, usize) -> i32) -> u8 {
    let abs = |i: usize, j: usize| i64::from(lp(i, j).unsigned_abs());
    let mut hor: i64 = [1usize, 2, 3].into_iter().map(|j| abs(0, j)).sum();
    let mut ver: i64 = [4usize, 8, 12].into_iter().map(|j| abs(0, j)).sum();
    for i in 1..at_most_3(components) {
        hor += abs(i, 1);
        ver += abs(i, 4);
    }
    if hor.saturating_mul(OR_WT) < ver {
        0
    } else if ver.saturating_mul(OR_WT) < hor {
        1
    } else {
        2
    }
}
