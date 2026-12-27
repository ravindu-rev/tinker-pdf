//! The encoder's codes one by one, each read back by the decoder's reader of it.
//!
//! `tests/encode.rs` holds whole files, whose pictures reach only so far: no
//! picture of sixteen bits has a level of 2^19, which takes the last of
//! `ABS_LEVEL_INDEX`'s lengths, and the rarer patterns of blocks come up as they
//! may.

use super::*;
use crate::jxr::bitstream::BitReader;
use crate::jxr::coefficients::PlaneDecoder;

/// **A level is read back**: each of the first few thousand, and both sides of
/// every power of two up to the most a stream can say.
#[test]
fn levels_read_back() {
    let powers = (4..=29).flat_map(|bits| [1u32 << bits, (1 << bits) + 1, (1 << bits) + 2]);
    let levels: Vec<u32> = (2..3000).chain(powers).chain([1 + (1 << 30)]).collect();
    for (band, chroma, context) in [(0, false, 0), (0, true, 0), (1, false, 1), (2, true, 0)] {
        let mut w = BitWriter::default();
        let mut ctx = Context::new();
        for (n, &level) in levels.iter().enumerate() {
            abs_level(&mut w, &mut ctx, band, chroma, context, level);
            // As a macroblock's end does, so that both code tables are written.
            if n % 40 == 0 {
                ctx.adapt_dc();
                ctx.adapt_lp();
                ctx.adapt_hp();
            }
        }
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        let mut ctx = Context::new();
        for (n, &level) in levels.iter().enumerate() {
            let read = PlaneDecoder::decode_abs_level(&mut r, &mut ctx, band, chroma, context);
            assert_eq!(read, Ok(i64::from(level)));
            if n % 40 == 0 {
                ctx.adapt_dc();
                ctx.adapt_lp();
                ctx.adapt_hp();
            }
        }
        assert!(r.bits_left() < 8);
    }
}

/// **A run is read back**, of every length there is room for wherever it stands.
#[test]
fn runs_read_back() {
    let all = || (1..15u32).flat_map(|most| (1..=most).map(move |length| (length, most)));
    let mut w = BitWriter::default();
    for (length, most) in all() {
        run(&mut w, length, most);
    }
    let bytes = w.finish();
    let mut r = BitReader::new(&bytes);
    for (length, most) in all() {
        let read = PlaneDecoder::decode_run(&mut r, most as i32);
        assert_eq!(read, Ok(length as i32), "{length} of {most}");
    }
    assert!(r.bits_left() < 8);
}

/// **Any fifteen coefficients are read back** as their runs and levels, by the
/// codes and the scan that both sides adapt alike: many and few, small and
/// large, in every position alone.
#[test]
fn blocks_read_back() {
    let mut state = 0x2545_F491u32;
    let mut draw = |bound: u32| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) % bound
    };
    let mut blocks: Vec<[i32; 16]> = Vec::new();
    for at in 1..16 {
        for value in [1, -1, 2, -40_000] {
            let mut block = [0; 16];
            block[at] = value;
            blocks.push(block);
        }
    }
    for n in 0..4000u32 {
        let (some, large) = (1 + n % 16, [1, 2, 5, 300][(n / 16 % 4) as usize]);
        let mut block = [0; 16];
        for value in &mut block[1..] {
            if draw(16) < some {
                *value = draw(2 * large + 1) as i32 - large as i32;
            }
        }
        if block == [0; 16] {
            block[15] = 1;
        }
        blocks.push(block);
    }
    for (band, chroma) in [(1, false), (1, true), (2, false), (2, true)] {
        let mut w = BitWriter::default();
        let mut ctx = Context::new();
        let mut scan = Scan::new(tables::SCAN_ORDER_1);
        for (n, values) in blocks.iter().enumerate() {
            let count = block(&mut w, &mut ctx, &mut scan, values, 0, (band, chroma));
            let there = values.iter().filter(|&&value| value != 0).count();
            assert_eq!(count, there as i64);
            if n % 8 == 0 {
                ctx.adapt_lp();
                ctx.adapt_hp();
            }
        }
        let bytes = w.finish();
        let mut r = BitReader::new(&bytes);
        let mut ctx = Context::new();
        let mut scan = Scan::new(tables::SCAN_ORDER_1);
        for (n, values) in blocks.iter().enumerate() {
            let mut pairs = [0; 32];
            let read = PlaneDecoder::decode_block(&mut r, &mut ctx, &mut pairs, band, chroma, 1);
            let (mut back, mut at) = ([0; 16], 1);
            for pair in pairs.chunks(2).take(read.expect("a block")) {
                at += pair[0] as usize;
                back[scan.place(at).expect("a place in the block")] = pair[1];
                at += 1;
            }
            assert_eq!(back, *values, "block {n} of band {band}");
            if n % 8 == 0 {
                ctx.adapt_lp();
                ctx.adapt_hp();
            }
        }
        assert!(r.bits_left() < 8);
    }
}

/// **The parts are Table 57's**: each pattern of four blocks is where `iOff[ ]`,
/// `iFLC[ ]` and `iOut[ ]` have it.
#[test]
fn every_pattern_of_four_blocks_has_its_part() {
    const FLC: [u32; 6] = [0, 2, 1, 2, 2, 0];
    const OFF: [u32; 6] = [0, 4, 2, 8, 12, 1];
    const OUT: [u32; 16] = [0, 15, 3, 12, 1, 2, 4, 8, 5, 6, 9, 10, 7, 11, 13, 14];
    for (pattern, &(part, bits, which)) in PARTS.iter().enumerate() {
        let part = usize::from(part);
        assert_eq!(bits, FLC[part]);
        assert!(which < 1 << bits);
        assert_eq!(OUT[(OFF[part] + which) as usize], pattern as u32);
    }
}

/// **What differs is what a prediction is given back from**, for patterns of
/// every kind of sixteen blocks, in each state the model comes to.
#[test]
fn patterns_are_given_back() {
    use crate::jxr::adaptive::CbpHpModel;
    let mut states = [0usize; 3];
    let (mut ours, mut theirs) = (CbpHpModel::init(), CbpHpModel::init());
    for n in 0..=0xFFFFu32 {
        // Runs of like patterns, which are what moves the model: few blocks, then
        // any, and then nearly all.
        let pattern = match n / 64 % 3 {
            0 => n & 0x0101,
            1 => n.wrapping_mul(0x9E37) & 0xFFFF,
            _ => 0xFFFF ^ (n & 0x0011),
        };
        let (chroma, beside) = (n as usize & 1, n >> 1 & 1);
        states[ours.state[chroma] as usize] += 1;
        let difference = ours.difference(chroma, pattern, beside);
        assert_eq!(theirs.pattern(chroma, difference, beside), pattern);
    }
    assert!(states.iter().all(|&count| count > 1000), "{states:?}");
}

/// **Rounding is to the nearest**, but for a coefficient that is to be made
/// nothing more readily, and the same on both sides of nothing.
#[test]
fn coefficients_go_to_their_multiples() {
    for by in [2, 3, 8, 31, 1 << 19] {
        for value in [
            0,
            1,
            by / 2 - 1,
            by / 2 + 1,
            by,
            7 * by + by / 3,
            i32::MAX - by,
        ] {
            let near = quantized(value, by, Rounding::Nearest);
            let off = i64::from(value) - i64::from(near) * i64::from(by);
            assert!(off.abs() * 2 <= i64::from(by), "{value} by {by}: {near}");
            let less = quantized(value, by, Rounding::TowardsNought);
            assert!(less == near || less == near - 1);
            for rounding in [Rounding::Nearest, Rounding::TowardsNought] {
                assert_eq!(
                    quantized(-value, by, rounding),
                    -quantized(value, by, rounding)
                );
            }
        }
    }
    // Five eighths of a quantizer is what it takes to be something.
    for (value, of) in [(79, 0), (80, 1), (207, 1), (208, 2)] {
        assert_eq!(quantized(value, 128, Rounding::TowardsNought), of);
    }
    assert_eq!(quantized(i32::MIN, 1, Rounding::Nearest), i32::MIN);
}
