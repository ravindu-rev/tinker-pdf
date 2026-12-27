//! The encoder's codes one by one, each read back by the decoder's reader of it.
//!
//! `tests/encode.rs` holds whole files, whose pictures reach only so far: no
//! picture of sixteen bits has a level of 2^19, which takes the last of
//! `ABS_LEVEL_INDEX`'s lengths, and the rarer patterns of blocks come up as they
//! may.
//!
//! And the encoder's transform by itself, which the decoder's quantizers are
//! held by: [`the_platforms_lossy_files_hold_their_rasters_coefficients`].

use super::*;
use crate::jxr::bitstream::BitReader;
use crate::jxr::coefficients::PlaneDecoder;
use crate::jxr::container::{self, JxrChannels};
use crate::jxr::encode::samples::Raster;
use crate::jxr::encode::JxrSource;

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

// --- the platform's lossy files -------------------------------------------

/// One of the fixtures' rasters, as `tests/jxr_fixtures.rs` authors it: the
/// shapes of `Pattern::Mixed`, or the slope of `Pattern::Ramp`.
fn raster(width: u32, height: u32, ramp: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..height {
        for x in 0..width {
            for c in 0..3 {
                let base = (x * 2 + y * 3 + c * 37) % 256;
                let value = if ramp {
                    x * 255 / (width - 1)
                } else if (13..29).contains(&x) && (5..21).contains(&y) {
                    (base + 127) % 256
                } else if (x + y) % 17 == 0 {
                    255 - base
                } else {
                    base
                };
                out.push(value as u8);
            }
        }
    }
    out
}

fn fixture(name: &str) -> Vec<u8> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/jxr");
    std::fs::read(dir.join(format!("{name}.jxr"))).expect("a committed fixture")
}

/// One band of one component of a lossy fixture: its quantization parameter, and
/// for each coefficient the raster's own and the file's, dequantized.
struct Coded {
    what: String,
    band: usize,
    /// 9.8.4's `iScaledShift`.
    shift: u32,
    parameter: u8,
    pairs: Vec<(i32, i32)>,
}

/// Every band of `name`, whose raster is its author's.
fn coded(name: &str) -> Vec<Coded> {
    let file = fixture(name);
    let container = container::read(&file).expect("a container");
    let codestream = &file[container.image];
    let (mut r, mut warnings) = (BitReader::new(codestream), Vec::new());
    let h = CodedImageHeaders::read(&mut r, &mut warnings).expect("headers");
    let g = PlaneGeometry::from_headers(&h, &h.primary).expect("a geometry");
    let mut theirs = PlaneDecoder::new(&g).expect("room for it");
    theirs
        .parse_tiles(&mut r, &h, &h.primary, &mut warnings)
        .expect("tiles");
    assert_eq!(warnings, []);

    let (width, height) = (h.image.width, h.image.height);
    let data = raster(width, height, name.starts_with("seam"));
    let source = JxrSource {
        width,
        height,
        channels: JxrChannels::Rgb,
        bits_per_component: 8,
        stride: 3 * width as usize,
        data: &data,
    };
    let own = Raster::new(&source).expect("a raster");
    let mut highpass = own.colours(h.primary.scaled);
    let dclp = transformed(&g, &mut highpass);

    let sets = [&h.primary.lp_qp, &h.primary.hp_qp].map(|of| of.as_ref().expect("a set"));
    let sets = [
        h.primary.dc_qp.as_ref().expect("a set"),
        &sets[0].sets[0],
        &sets[1].sets[0],
    ];
    let mut of = Vec::new();
    for i in 0..g.components {
        let mut pairs = [const { Vec::new() }; 3];
        for (n, pair) in dclp
            .iter()
            .copied()
            .zip(theirs.dclp.iter().copied())
            .enumerate()
        {
            if n / 16 % g.components == i {
                pairs[usize::from(n % 16 > 0)].push(pair);
            }
        }
        let highpass = highpass[i].iter().copied();
        for (n, pair) in highpass.zip(theirs.plane[i].iter().copied()).enumerate() {
            // A block's first place is its DC coefficient's.
            if n % g.ext_width % 4 + n / g.ext_width % 4 > 0 {
                pairs[2].push(pair);
            }
        }
        for (band, pairs) in pairs.into_iter().enumerate() {
            of.push(Coded {
                what: format!("{name}, component {i}, band {band}"),
                band,
                shift: u32::from(i == 0 || band == 2),
                parameter: sets[band].get(i),
                pairs,
            });
        }
    }
    of
}

/// The raster the lossy fixtures were made from is the one here: the platform's
/// lossless file of the same shapes decodes to it.
#[test]
fn the_shapes_here_are_the_fixtures() {
    let image = crate::jxr_decode(&fixture("rgb24"), &crate::Limits::new(1 << 16));
    assert_eq!(image.expect("it decodes").data, raster(48, 32, false));
}

/// **The platform's lossy files hold their rasters' own coefficients**, each to
/// within five eighths of the quantizer that its band has in its component, and
/// one more for the chroma's halving.
///
/// The raster is this repository's, so what its coefficients are is not another
/// program's to say: D.4's transform gives them, which the lossless fixtures
/// hold to the last bit (`tests/encode.rs`). The file says how many quantizers
/// each came to, and 9.8.4 how large a quantizer is. Were `QuantMap( )` wrong at
/// a parameter that a fixture has, or read of the wrong band or component, or
/// the chroma not half as large where 9.9.2 doubles it, what the file says would
/// be off by as much for each of its quantizers.
///
/// How finely that tells one parameter from the next goes by how many quantizers
/// the largest coefficient of a band comes to. So the parameters on either side
/// are put in each one's place, and both are refused for all but three of the
/// twenty-one there are.
#[test]
fn the_platforms_lossy_files_hold_their_rasters_coefficients() {
    let near =
        |own: i32, coded: i32, by: i32| i64::from(own.abs_diff(coded)) * 8 <= i64::from(by) * 5 + 8;
    let (mut held, mut told) = (Vec::new(), Vec::new());
    for name in ["quant4", "quant16", "quant48", "seam0", "seam1", "seam2"] {
        for of in coded(name) {
            let by = quant_map(of.parameter, of.shift, true);
            for &(own, coded) in &of.pairs {
                assert_eq!(coded % by, 0, "{}", of.what);
                assert!(
                    near(own, coded, by),
                    "{}: {own} as {coded}, by {by}",
                    of.what
                );
            }
            if of.pairs.iter().all(|&(_, coded)| coded == 0) {
                // The ramp is grey, and has no chroma.
                continue;
            }
            let this = (of.band, of.parameter);
            held.push(this);
            let beside = [of.parameter - 1, of.parameter + 1];
            let refused = |parameter| {
                let other = quant_map(parameter, of.shift, true);
                let as_other = |&(own, coded): &(i32, i32)| near(own, coded / by * other, other);
                !of.pairs.iter().all(as_other)
            };
            if beside.into_iter().all(refused) {
                told.push(this);
            }
        }
    }
    held.sort_unstable();
    held.dedup();
    let (dc, lowpass, highpass) = (
        [4, 7, 8, 16, 27, 48, 59],
        [4, 8, 11, 16, 36, 48, 68],
        [6, 12, 15, 24, 42, 56, 74],
    );
    let bands = [dc, lowpass, highpass].into_iter().enumerate();
    let every: Vec<_> = bands
        .flat_map(|(band, of)| of.map(|parameter| (band, parameter)))
        .collect();
    assert_eq!(held, every);
    // The ramp has next to nothing in its highpass band, and the two coarsest
    // quantizers of that band go into the shapes' largest coefficient seven
    // times at most.
    held.retain(|this| !told.contains(this));
    assert_eq!(held, [(2, 12), (2, 56), (2, 74)]);
}
