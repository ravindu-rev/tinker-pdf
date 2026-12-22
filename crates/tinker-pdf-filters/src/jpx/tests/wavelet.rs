//! Gate 2: the fixed-point 9/7 against an `f64` reference of F.3.8.2's own
//! lifting steps, and Table F.4's constants recomputed rather than restated.
//!
//! # Why an `f64` reference and not just the oracle
//!
//! Gap 18 pre-argued the obvious oracle away: a fixed-point 9/7 differs from
//! every float-based reference decoder, OpenJPEG included, so a disagreement
//! with `opj_decompress` cannot by itself tell a defect from the arithmetic
//! doing what it was designed to do. The reference below runs F.3.8.2's six
//! steps in `f64` over **the same dequantised coefficients**, walking the same
//! ladder through [`super::super::wavelet::ladder`], so the *only* difference
//! between the two sides is the arithmetic — which is what makes a tolerance
//! of one level of 255 a real gate rather than a negotiation.
//!
//! It also catches what an oracle cannot cheaply catch: OpenJPEG's own
//! irreversible path is `f32` and it rounds the final sample half-to-even,
//! where this build rounds half-up (the plan's choice, because half-up on an
//! arithmetic shift is identical on every target and `lrintf` is not). So the
//! oracle comparison carries a systematic one-level residual wherever a
//! reconstruction lands exactly on a tie, and a gate at *zero* against
//! OpenJPEG would be a gate against its rounding rather than against this
//! decoder.
//!
//! The reference is test-only and must stay so: shipping it would put a float
//! on a pixel path, which is what `cargo run -p xtask -- libm` exists to
//! stop.

use std::ops::Range;
use std::thread::{self, ThreadId};

use super::parallel::{Ran, Spread};
use crate::jpx::codestream::Roi;
use crate::jpx::wavelet::{
    into_samples, ladder, level_shift, line_at_a_time, lines_copied, maxshift, mul_q24,
    synthesise_97, synthesise_on, synthesise_split, Arith, Exact, Fixed, Realigned, ALPHA, BETA,
    DELTA, GAMMA, IN_PLACE_BOUND, K, MAX_PRODUCT, PLANE_BOUND, Q, QC, TWO_OVER_K,
};
use crate::jpx::{boxes, codestream, tier1, tier2};
use tinker_pdf_pool::Parallelism;

// --- T.800 Table F.4, as decimals -----------------------------------------
//
// Transcribed from the standard, and used two ways: the reference arithmetic
// lifts with them, and `table_f4_constants_are_recomputed_not_restated`
// derives the shipped integers from them. Restating the integers here would
// let a transcription slip in the constant agree with a transcription slip in
// the test, which is the one thing this test exists to prevent.
//
// The signs are Table F.4's: alpha and beta negative, gamma and delta
// positive. The shipped constants carry magnitudes and write the sign into
// the lifting step, so the recomputation below takes absolute values.
const F4_ALPHA: f64 = -1.586134342059924;
const F4_BETA: f64 = -0.052980118572961;
const F4_GAMMA: f64 = 0.882911075530934;
const F4_DELTA: f64 = 0.443506852043971;
const F4_K: f64 = 1.230174104914001;

/// The `f64` reference arithmetic: F.3.8.2 as the standard writes it.
///
/// `pub(super)` because `tests::colour` instantiates the same ladder through
/// it to put the fixed-point **ICT** against the same reference — G.2.2 is a
/// float transform in the standard exactly as F.3.8.2 is, so it gets the same
/// gate rather than a weaker one of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Reference(pub(super) f64);

impl Arith for Reference {
    fn dyadic(m: i64, e: i32) -> Self {
        // `m` is at most 2^44 and so is exact in an `f64`; the scale is a
        // power of two. The reference therefore starts from the *exact*
        // dequantised coefficient, and every difference below is the
        // fixed-point path's.
        Reference(m as f64 * 2.0f64.powi(e))
    }

    fn synthesise(line: &mut [Self], i0: u32) {
        let mut y: Vec<f64> = line.iter().map(|v| v.0).collect();
        reference_97(&mut y, i0);
        for (dst, src) in line.iter_mut().zip(y) {
            *dst = Reference(src);
        }
    }

    /// Each row through [`reference_97`]: F.3.4's HOR_SR as the standard
    /// draws it.
    fn horizontal(rows: &mut [&mut [Self]], i0: u32) {
        for line in rows.iter_mut() {
            Self::synthesise(line, i0);
        }
    }

    /// Each column copied out, through [`reference_97`] and back: F.3.4's
    /// VER_SR as the standard draws it.
    fn vertical(rows: &mut [&mut [Self]], i0: u32) {
        let across = rows.iter().map(|line| line.len()).min().unwrap_or(0);
        let mut column = vec![Reference::default(); rows.len()];
        for x in 0..across {
            for (at, line) in column.iter_mut().zip(rows.iter()) {
                *at = line[x];
            }
            Self::synthesise(&mut column, i0);
            for (&at, line) in column.iter().zip(rows.iter_mut()) {
                line[x] = at;
            }
        }
    }

    fn sample(self) -> i32 {
        // Round-half-up, matching `Fixed::sample`'s `(v + (1 << 11)) >> 12`.
        // `f64::round` is half-away-from-zero and would disagree on negative
        // ties, which is precisely the kind of difference this gate must not
        // be measuring.
        (self.0 + 0.5).floor() as i32
    }

    fn inverse_mct(y0: Self, y1: Self, y2: Self) -> (Self, Self, Self) {
        // G.2.2 in `f64`, from the standard's decimals rather than from the
        // shipped Q24 integers. The shipped path rounds four products to Q12;
        // this one does not round at all, so the difference between them is
        // the fixed point's and nothing else.
        use super::colour::{G2_B_CB, G2_G_CB, G2_G_CR, G2_R_CR};
        (
            Reference(y0.0 + G2_R_CR * y2.0),
            Reference(y0.0 - G2_G_CB * y1.0 - G2_G_CR * y2.0),
            Reference(y0.0 + G2_B_CB * y1.0),
        )
    }
}

/// F.3.8.2's six steps, in `f64`, written from the equations rather than
/// from the shipped code.
fn reference_97(y: &mut [f64], i0: u32) {
    let n = y.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        // F.3.6 halves a lone sample at an odd index, and Table E.1's gain
        // doubles it there: in the plane's scale, which has no gain, neither
        // happens. `parity.rs` works it from (E-3), (E-4) and F.3.6.
        return;
    }
    let odd_first = i0 % 2 == 1;
    let is_even = |k: usize| (k % 2 == 0) != odd_first;

    // STEP1 and STEP2 of (F-7): the low band by K, the high band by 2/K, which
    // is (F-7)'s 1/K and the gain the plane leaves out. Derived from K
    // rather than transcribed, so the reference states the relationship the
    // shipped `TWO_OVER_K` only stores the answer to.
    for (k, v) in y.iter_mut().enumerate() {
        *v *= if is_even(k) { F4_K } else { 2.0 / F4_K };
    }
    // STEP3 to STEP6, all four subtracting, with Table F.4's signed values.
    reference_lift(y, odd_first, true, -F4_DELTA);
    reference_lift(y, odd_first, false, -F4_GAMMA);
    reference_lift(y, odd_first, true, -F4_BETA);
    reference_lift(y, odd_first, false, -F4_ALPHA);
}

fn reference_lift(y: &mut [f64], odd_first: bool, target_even: bool, c: f64) {
    let n = y.len() as i64;
    let mirror = |mut i: i64| -> usize {
        while i < 0 || i >= n {
            if i < 0 {
                i = -i;
            }
            if i >= n {
                i = 2 * (n - 1) - i;
            }
        }
        i as usize
    };
    for k in 0..y.len() {
        if ((k % 2 == 0) != odd_first) != target_even {
            continue;
        }
        let i = k as i64;
        y[k] += c * (y[mirror(i - 1)] + y[mirror(i + 1)]);
    }
}

// --- the constants --------------------------------------------------------

/// Every shipped constant equals `round(c * 2^24)` recomputed from Table
/// F.4's decimals, with a residual under 2^-25.
///
/// The residual bound is not decoration. The plan's error analysis assumes it
/// when it concludes that constant rounding costs 0.03 sample units for an
/// 8-bit image against the 1.9 it would cost at Q16, and a constant that
/// missed it would break the argument for Q24 rather than merely be slightly
/// off.
#[test]
fn table_f4_constants_are_recomputed_not_restated() {
    let scale = 2.0f64.powi(QC as i32);
    let cases: &[(&str, f64, i64)] = &[
        ("alpha", F4_ALPHA.abs(), ALPHA),
        ("beta", F4_BETA.abs(), BETA),
        ("gamma", F4_GAMMA.abs(), GAMMA),
        ("delta", F4_DELTA.abs(), DELTA),
        ("K", F4_K, K),
        ("2/K", 2.0 / F4_K, TWO_OVER_K),
    ];
    for &(name, decimal, shipped) in cases {
        let recomputed = (decimal * scale).round() as i64;
        assert_eq!(
            recomputed, shipped,
            "{name}: Table F.4's decimal rounds to {recomputed} at Q{QC}, not {shipped}"
        );
        let residual = (shipped as f64 / scale - decimal).abs();
        assert!(
            residual < 2.0f64.powi(-25),
            "{name}: residual {residual:e} is past the 2^-25 the plan's error \
             analysis assumes, so Q{QC} no longer buys what it was chosen for"
        );
    }
    assert_eq!(
        Q, 12,
        "the plane format is Q12 by decision, not by accident"
    );
}

/// The Q36-to-Q12 rounding is round-half-up, not a truncating shift.
///
/// This test exists because of what an injection found: replacing
/// `(p + (1 << 23)) >> 24` with a bare `p >> 24` was caught by **nothing in
/// the repository** — not gate 2 against the `f64` reference, not gate 3
/// against `opj_decompress`, not one of the two hundred unit tests. That is
/// the two gates behaving correctly rather than failing: the error is under
/// 2^-12 of a sample unit per multiply, which is inside what the plan's own
/// error analysis bounds and far inside a level of 255.
///
/// It is still a defect, and the reason is that it is a **bias** rather than
/// noise. An arithmetic right shift floors, so every one of the sixty
/// multiplies on the longest path moves the same way, and a systematic
/// downward drift is exactly the kind of thing that shows up as a black point
/// creeping on a 16-bit medical image and nowhere on an 8-bit test fixture.
/// "Round to nearest" has three meanings and only one of them is a
/// specification, so the specification is pinned here directly rather than
/// hoped for through an image.
#[test]
fn the_q24_product_rounds_half_up_rather_than_truncating() {
    let half = 1i64 << (QC - 1);
    // Exactly +0.5 of a Q12 unit goes up to 1; a truncating shift gives 0.
    assert_eq!(mul_q24(1, half), 1, "+0.5 must round up");
    // Exactly -0.5 goes up to 0; a truncating shift gives -1. This asymmetry
    // is what makes it half-*up* rather than half-away-from-zero, and it is
    // what an arithmetic shift gives for free on every target — where
    // `lrintf` and `f64::round` each give something else.
    assert_eq!(
        mul_q24(-1, half),
        0,
        "-0.5 must round up, not away from zero"
    );
    assert_eq!(mul_q24(1, half - 1), 0, "just under a half stays down");
    assert_eq!(mul_q24(1, half + 1), 1, "just over a half goes up");
    // A whole Q12 unit times K is K, which says the scale is Q24 and not
    // something a factor of two away from it.
    assert_eq!(mul_q24(1 << QC, K), K);
}

/// The `i64` product bound, exercised at the clamped worst case rather than
/// asserted about it.
///
/// A plane entry is bounded by `PLANE_BOUND` because the dequantiser clamps
/// it there, and every figure in the overflow proof follows from that one
/// number. This drives a line of alternating extremes — the shape that
/// maximises every lifting step at once — through the line-at-a-time
/// synthesis, and a plane of them laid out as a checkerboard through the
/// shipped row-blocked one, both passes, so the `debug_assert` inside
/// `mul_q24` is the thing under test.
#[test]
fn the_lifting_stays_inside_the_i64_product_bound() {
    for i0 in 0..2u32 {
        for n in [2usize, 3, 5, 8, 33, 64] {
            let mut line: Vec<i64> = (0..n)
                .map(|k| {
                    if k % 2 == 0 {
                        PLANE_BOUND
                    } else {
                        -PLANE_BOUND
                    }
                })
                .collect();
            synthesise_97(&mut line, i0);
            // The plan's growth figure: 24.08 across the four lifting steps
            // on top of 1.6258 from the scaling, which is 2^35.30 from 2^30.
            for v in line {
                assert!(
                    v.unsigned_abs() < 1 << 36,
                    "a clamped line grew to {v}, past the 2^35.30 the overflow \
                     proof bounds it by"
                );
            }
        }
    }
    // Past the in-place bound, so the passes lift in `i64` rows and strips,
    // the vertical one over more columns than a strip holds.
    for (w, h) in [(2usize, 2usize), (5, 3), (8, 8), (33, 2), (70, 9)] {
        for i0 in [(0, 0), (1, 1), (0, 1)] {
            let mut plane: Vec<Fixed> = (0..w * h)
                .map(|k| {
                    let corner = (k % w + k / w) % 2 == 0;
                    Fixed::dyadic(if corner { PLANE_BOUND } else { -PLANE_BOUND }, -12)
                })
                .collect();
            let mut lined = plane.clone();
            synthesise_on(&mut plane, w, 0..h, 0..w, 0..w, i0, &Parallelism::Serial);
            line_at_a_time(&mut lined, w, 0..h, 0..w, 0..w, i0);
            assert_eq!(plane, lined, "{w}x{h} at {i0:?}");
        }
    }
    assert_eq!(MAX_PRODUCT, 1 << 60, "the asserted product bound moved");
}

// --- gate 2 ---------------------------------------------------------------

fn fixture(name: &str) -> Vec<u8> {
    let path =
        std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/jpx")).join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"))
}

/// Gate 2: no sample differs from the `f64` reference by more than one level
/// of 255, and at most 1 per cent differ at all.
///
/// Both budgets are an order of magnitude inside what the fixed-point
/// analysis bounds — 0.09 sample units for an 8-bit image, an eleventh of a
/// level — so a failure here is evidence of a defect and not of a tolerance
/// wanting renegotiation.
#[test]
fn the_fixed_point_97_tracks_an_f64_reference_of_f382() {
    let cases: &[&str] = &[
        "r1-i2", "r1-i3", "r2-i2", "r2-i3", "r3-i2", "r3-i3", "r4-i1", "r5-i1", "r1-q20", "r2-q20",
    ];

    let mut compared = 0;
    for &name in cases {
        let bytes = fixture(&format!("{name}.jp2"));
        let container = boxes::parse(&bytes).expect("the fixture is a JP2");
        let stream = codestream::parse(container.codestream).expect("the codestream parses");
        assert!(
            !stream.cod_for(0).style.reversible,
            "{name} is supposed to be an irreversible 9/7 fixture"
        );
        let mut tiles = tier2::decode_tiles(&stream).expect("tier-2 runs");
        tier1::decode_tiles(&stream, &mut tiles, 0, None).expect("tier-1 runs");
        let precision = stream.siz.components[0].precision;
        let signed = stream.siz.components[0].signed;

        let (mut total, mut differing, mut worst) = (0usize, 0usize, 0i32);
        for tile in &tiles {
            let mut clamped = false;
            let mut fixed = into_samples(
                ladder::<Fixed>(
                    &stream,
                    tile,
                    0,
                    0,
                    None,
                    &Parallelism::Serial,
                    &mut clamped,
                )
                .expect("fixed"),
            );
            let mut reference = into_samples(
                ladder::<Reference>(
                    &stream,
                    tile,
                    0,
                    0,
                    None,
                    &Parallelism::Serial,
                    &mut clamped,
                )
                .expect("reference"),
            );
            assert!(!clamped, "{name} should not reach E.1's clamp");
            level_shift(&mut fixed, precision, signed);
            level_shift(&mut reference, precision, signed);

            for (&got, &want) in fixed.samples.iter().zip(&reference.samples) {
                total += 1;
                let moved = (got - want).abs();
                worst = worst.max(moved);
                if moved != 0 {
                    differing += 1;
                }
            }
        }

        assert!(
            worst <= 1,
            "{name}: a sample moved {worst} levels from the f64 reference, \
             where the fixed-point analysis bounds the whole path at an \
             eleventh of one"
        );
        let fraction = differing as f64 / total as f64;
        assert!(
            fraction <= 0.01,
            "{name}: {differing} of {total} samples differ from the f64 \
             reference ({fraction:.4}), past the 1 per cent budget"
        );
        compared += 1;
    }

    assert!(
        compared >= 10,
        "only {compared} fixtures were compared; a gate that silently stops \
         comparing is worse than no gate"
    );
}

/// The two scaling constants are not interchangeable, and the failure they
/// produce is the one the plan warns reads as a colour bug.
///
/// F.3.8.2 scales the low band by `K` and the high band by `2/K`. Swapping
/// them leaves the structure of the picture intact and moves its contrast,
/// which is why this is pinned by arithmetic here rather than left to
/// inspection: `2/K` over `K` is 1.3216, so a swap is a 32 per cent error on
/// every low-band sample and the image still looks like an image.
#[test]
fn the_scaling_constants_are_k_and_two_over_k() {
    // 2/K is the larger of the two: JPEG 2000 normalises the analysis
    // highpass to Nyquist gain 2 and the factor of two rides on the high
    // band's scaling.
    assert_eq!(
        TWO_OVER_K.max(K),
        TWO_OVER_K,
        "the high band's scaling constant must be the larger one"
    );
    // K * (2/K) is 2 exactly, which 1/K and K would make 1.
    let product =
        (K as f64 / 2.0f64.powi(QC as i32)) * (TWO_OVER_K as f64 / 2.0f64.powi(QC as i32));
    assert!(
        (product - 2.0).abs() < 1e-7,
        "K * 2/K is {product}, not the 2 that says the factor of two is on \
         the high band"
    );
}

// --- T.800 H.1's three branches, worked by hand ---------------------------

/// **H.1 step by step, on cases derived from the clause rather than from a
/// decode.**
///
/// This is a *transcription pin*, not an adjudication, and the difference is
/// worth stating: T.800 publishes no ROI test data at all — Annex H is prose
/// and seven equations, `0xFF5E` appears only in Tables A.2 and A.24, and no
/// codestream the standard prints carries an RGN. What adjudicates the
/// Maxshift decode against the standard is `tests/jpx_annex_h.rs`, which runs
/// H.1 over the coefficients T.800 J.10.4 publishes and demands the samples
/// J.10.5 publishes. What this test adds is reach: the branch boundaries, and
/// the one case — (H-1)'s mask, which needs `s > Mb` — that no codestream in
/// this repository produces and no fixture therefore covers.
///
/// Every case below is `(magnitude, half, align, s, Mb)` with the branch and
/// the arithmetic named.
#[test]
fn h1s_three_branches_land_where_the_clause_puts_them() {
    let at =
        |magnitude, half, align, shift, mb| maxshift(magnitude, half, align, Roi { shift }, mb);

    // **Step 2**, `Nb(u, v) < Mb`: "no modification takes place". That is
    // `align + half > 0` — every decoded bit is of weight 2^1 or more, so
    // there is no Maxshift headroom under the coefficient. A truncated
    // stream, nothing to do with an ROI, and the shift must not touch it.
    assert_eq!(
        at(5, 0, 2, 7, 9),
        Realigned {
            magnitude: 5,
            half: 0,
            exponent: 2
        },
        "step 2 leaves the coefficient, its lowest plane and its alignment"
    );
    // The boundary is `align + half`, not `align`: a coefficient whose own
    // passes stopped one plane early is still step 2's.
    assert_eq!(
        at(5, 1, 0, 7, 9),
        Realigned {
            magnitude: 5,
            half: 1,
            exponent: 0
        },
        "half is part of Nb(u, v) and so part of step 2's test"
    );

    // **Step 3**, the ROI branch: `Nb(u, v) >= Mb` and at least one of the
    // first Mb MSBs is non-zero, so `Nb(u, v) = Mb`. The first Mb MSBs are
    // the bits of weight 2^0 and above, so the test is `floor(|q|) != 0` and
    // the action is that floor. With `align = -3` the value is `m / 8`:
    // 26/8 -> 3, landing on 2^0 with its interval one whole unit wide.
    assert_eq!(
        at(26, 0, -3, 3, 6),
        Realigned {
            magnitude: 3,
            half: 0,
            exponent: 0
        },
        "step 3 truncates to the integer part and sets Nb(u, v) = Mb"
    );
    // The boundary: 8/8 is exactly 1, which has a bit among the first Mb
    // MSBs, and 7/8 does not.
    assert_eq!(at(8, 0, -3, 3, 6).magnitude, 1, "8/8 = 1 is step 3's");
    assert_eq!(
        at(7, 0, -3, 3, 6),
        Realigned {
            magnitude: 7,
            half: 0,
            exponent: 0
        },
        "7/8 < 1 is step 4's, and x 2^3 puts it back on 2^0"
    );
    // Step 3 is a truncation and **not** a shift by s: the two coincide only
    // when `s` happens to equal the headroom. Here the headroom is 3 and the
    // shift is 5, and the answer is the headroom's.
    assert_eq!(at(26, 0, -3, 5, 6).magnitude, 3, "step 3 never reads s");

    // **Step 4**, the background branch: all of the first Mb MSBs are zero,
    // so H-1 shifts the rest s places and H-2 sets
    // `Nb(u, v) = max(0, Nb(u, v) - s)`. That is a multiplication by 2^s,
    // and the lowest decoded plane rides with it.
    assert_eq!(
        at(5, 0, -3, 3, 7),
        Realigned {
            magnitude: 5,
            half: 0,
            exponent: 0
        },
        "s equal to the headroom puts a background coefficient back on 2^0"
    );
    assert_eq!(
        at(5, 0, -3, 4, 7),
        Realigned {
            magnitude: 5,
            half: 0,
            exponent: 1
        },
        "s and the headroom are independent: a truncated Maxshift stream has \
         fewer planes than the shift it declares, and H-1 shifts by s anyway"
    );
    assert_eq!(
        at(5, 2, -3, 3, 7).half,
        2,
        "step 4 keeps the coefficient's own lowest plane, which E.1.1.2's \
         reconstruction offset is half of"
    );

    // **(H-1) discards, and only a malformed s makes it bite.** H-1 is
    // `MSBi <- MSB(i+s)`, so the s most significant positions leave the
    // coefficient. In step 4's branch the first Mb of them are known to be
    // zero, so while `s <= Mb` nothing is lost. With `Mb = 3`, `align = -6`
    // and `s = 6`, positions 4, 5 and 6 are discarded although they are set:
    // bit b of the magnitude carries E-1 index `Mb - align - b`, so the bits
    // that survive are `b < Mb - align - s = 3`.
    //
    // 26 is `0b11010`, whose bits 1, 3 and 4 are set; masking to `b < 3`
    // leaves bit 1 alone, which is 2.
    assert_eq!(
        at(26, 0, -6, 6, 3),
        Realigned {
            magnitude: 2,
            half: 0,
            exponent: 0
        },
        "H-1 keeps the MSB positions above s and discards the rest"
    );
    // And when the mask takes everything, the coefficient is zero rather
    // than an arbitrary remainder.
    assert_eq!(at(26, 0, -6, 9, 0).magnitude, 0, "every position discarded");

    // Ruling 1: `SPrgn` is one attacker-controlled byte and Table A.26 lets
    // it be 255. Nothing here may shift past what an `i64` holds, index a
    // shift by a negative amount, or return a negative magnitude.
    for shift in [0u8, 1, 31, 32, 63, 64, 200, 255] {
        for align in [-80i32, -37, -1, 0, 1, 37] {
            let r = maxshift(u32::MAX, 31, align, Roi { shift }, 37);
            assert!(r.magnitude >= 0, "shift {shift}, align {align}");
        }
    }
}

// --- row-blocked lifting against a line at a time (P-10.7) --------------

/// SplitMix64, so the planes are the same on every target.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A seeded value in `[-bound, bound]`.
fn noise(seed: &mut u64, bound: i64) -> i64 {
    (next(seed) % (2 * bound as u64 + 1)) as i64 - bound
}

/// The widths and heights the planes take: one sample, both parities of
/// every small size, and one wider than a 9/7 strip of columns.
const SIZES: [usize; 9] = [1, 2, 3, 4, 5, 6, 7, 16, 67];

/// What a plane `w` by `h` is synthesised over, as `(rows, cols, out)`: the
/// whole plane, and three seeded sub-rectangles, `out` inside `cols` as a
/// window's `out` is inside what its synthesis reads.
fn windows(w: usize, h: usize, seed: &mut u64) -> Vec<(Range<usize>, Range<usize>, Range<usize>)> {
    let mut out = vec![(0..h, 0..w, 0..w)];
    let span = |seed: &mut u64, n: usize| {
        let start = (next(seed) % n as u64) as usize;
        let end = start + 1 + (next(seed) % (n - start) as u64) as usize;
        start..end
    };
    for _ in 0..3 {
        let rows = span(seed, h);
        let cols = span(seed, w);
        let inner = span(seed, cols.len());
        let outs = cols.start + inner.start..cols.start + inner.end;
        out.push((rows, cols, outs));
    }
    out
}

/// `samples` synthesised by the shipped row-blocked lifting and a line at a
/// time, which must agree sample for sample.
fn agree<A: Arith + PartialEq + std::fmt::Debug>(
    samples: &[A],
    w: usize,
    (rows, cols, out): (Range<usize>, Range<usize>, Range<usize>),
    i0: (u32, u32),
    label: &str,
) {
    let mut blocked = samples.to_vec();
    let mut lined = samples.to_vec();
    synthesise_on(
        &mut blocked,
        w,
        rows.clone(),
        cols.clone(),
        out.clone(),
        i0,
        &Parallelism::Serial,
    );
    line_at_a_time(&mut lined, w, rows.clone(), cols.clone(), out.clone(), i0);
    assert_eq!(
        blocked, lined,
        "{label}: rows {rows:?}, columns {cols:?}, out {out:?}, i0 {i0:?}"
    );
}

/// **Row-blocked lifting is the line-at-a-time synthesis**, at every shape.
///
/// Planes of every width and height in [`SIZES`] — one-row and one-column
/// ones among them — with their first sample at absolute indices of both
/// parities on each axis, synthesised whole and over seeded sub-rectangles a
/// window's synthesis lifts, in both arithmetics: the 5/3 at coefficients a
/// 16-bit picture reaches, and the 9/7 inside the in-place bound, at it,
/// past it and at the plane's own bound, where its passes lift in `i64` rows
/// and strips. Every sample equals the line at a time's, which reads every
/// neighbour through `mirror` and lifts each line copied out on its own.
#[test]
fn row_blocked_synthesis_is_the_column_synthesis_at_every_shape() {
    let mut seed = 0x5031_3037;
    let mut compared = 0u64;
    for w in SIZES {
        for h in SIZES {
            for origin in [(0u32, 0u32), (1, 0), (0, 1), (1, 1), (6, 9)] {
                for window in windows(w, h, &mut seed) {
                    let i0 = (
                        origin.0 + window.1.start as u32,
                        origin.1 + window.0.start as u32,
                    );
                    let label = format!("{w}x{h}");
                    let exact: Vec<Exact> = (0..w * h)
                        .map(|_| Exact::dyadic(noise(&mut seed, 1 << 18), 0))
                        .collect();
                    agree(&exact, w, window.clone(), i0, &format!("5/3, {label}"));
                    for bound in [1i64 << 20, 1 << 25, 1 << 27, PLANE_BOUND] {
                        let fixed: Vec<Fixed> = (0..w * h)
                            .map(|_| Fixed::dyadic(noise(&mut seed, bound), -12))
                            .collect();
                        agree(
                            &fixed,
                            w,
                            window.clone(),
                            i0,
                            &format!("9/7 within {bound}, {label}"),
                        );
                    }
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, (SIZES.len() * SIZES.len() * 5 * 4) as u64);
}

/// **A synthesis copies no line into scratch.**
///
/// Every committed codestream under `tests/jpx/`, reversible and
/// irreversible, one component and three, reconstructed tile by tile, and
/// planes of every shape in both arithmetics — the 5/3's coefficients at
/// 2^14, and the 9/7's at the in-place bound over 40, about 205 sample
/// units, from which the module's overflow proof keeps every sample either
/// pass reads within the bound, since a pass multiplies a magnitude by at
/// most 39.16 and rounds five times: the passes lift the plane where it
/// lies, and not one line is copied out and back. The count is live — a 9/7
/// pass over samples past the in-place bound widens its lines to `i64`, and
/// counts them.
#[test]
fn a_synthesis_copies_no_line_into_scratch() {
    let before = lines_copied();

    let directory = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/jpx"));
    let mut names: Vec<_> = std::fs::read_dir(&directory)
        .expect("tests/jpx")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "jp2"))
        .collect();
    names.sort();
    let mut reconstructed = 0;
    for path in &names {
        let bytes = std::fs::read(path).expect("a fixture");
        let container = boxes::parse(&bytes).expect("the fixture is a JP2");
        let stream = codestream::parse(container.codestream).expect("the codestream parses");
        let mut tiles = tier2::decode_tiles(&stream).expect("tier-2 runs");
        tier1::decode_tiles(&stream, &mut tiles, 0, None).expect("tier-1 runs");
        for tile in &tiles {
            let mut clamped = false;
            crate::jpx::wavelet::reconstruct_tile(
                &stream,
                tile,
                0,
                None,
                &Parallelism::Serial,
                &mut clamped,
            )
            .unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
        }
        reconstructed += 1;
    }
    assert!(
        reconstructed >= 39,
        "only {reconstructed} fixtures reconstructed"
    );

    let mut seed = 0x434F_5059;
    for w in SIZES {
        for h in SIZES {
            for i0 in [(0u32, 0u32), (1, 1), (0, 1), (1, 0)] {
                let mut exact: Vec<Exact> = (0..w * h)
                    .map(|_| Exact::dyadic(noise(&mut seed, 1 << 14), 0))
                    .collect();
                synthesise_on(&mut exact, w, 0..h, 0..w, 0..w, i0, &Parallelism::Serial);
                let mut fixed: Vec<Fixed> = (0..w * h)
                    .map(|_| Fixed::dyadic(noise(&mut seed, i64::from(IN_PLACE_BOUND / 40)), -12))
                    .collect();
                synthesise_on(&mut fixed, w, 0..h, 0..w, 0..w, i0, &Parallelism::Serial);
            }
        }
    }
    assert_eq!(
        lines_copied(),
        before,
        "a synthesis copied lines into scratch"
    );

    // A row of 9/7 samples past the in-place bound: its horizontal pass
    // widens the row, and its one-row vertical pass has nothing to lift.
    let mut wide: Vec<Fixed> = (0..9)
        .map(|_| Fixed::dyadic(noise(&mut seed, PLANE_BOUND), -12))
        .collect();
    wide[0] = Fixed::dyadic(PLANE_BOUND, -12);
    synthesise_on(&mut wide, 9, 0..1, 0..9, 0..9, (0, 0), &Parallelism::Serial);
    assert_eq!(lines_copied(), before + 1, "the widened row is counted");
}

// --- synthesis on the pool (P-10.11) --------------------------------------

/// How the every-shape comparison cuts a synthesis, as rows to a job of the
/// horizontal pass and columns to a block of the vertical one: a row and a
/// column, the finest cut there is, and two coarser ones.
const CUTS: [(usize, usize); 3] = [(1, 1), (2, 3), (3, 2)];

/// `samples`, a plane `w` samples to a row, synthesised over `window` from
/// `i0` on `threads` threads of the test's own — cut as `cut` says, or as a
/// decode cuts it — and serially: the two agree sample for sample.
fn pooled<A: Arith + PartialEq>(
    samples: &[A],
    w: usize,
    (rows, cols, out): &(Range<usize>, Range<usize>, Range<usize>),
    i0: (u32, u32),
    cut: Option<(usize, usize)>,
    threads: usize,
) {
    let mut serial = samples.to_vec();
    synthesise_on(
        &mut serial,
        w,
        rows.clone(),
        cols.clone(),
        out.clone(),
        i0,
        &Parallelism::Serial,
    );
    let mut pooled = samples.to_vec();
    let spread = Spread::new(threads);
    match cut {
        Some(cut) => synthesise_split(
            &mut pooled,
            w,
            (rows.clone(), cols.clone(), out.clone()),
            i0,
            cut,
            &spread,
        ),
        None => synthesise_on(
            &mut pooled,
            w,
            rows.clone(),
            cols.clone(),
            out.clone(),
            i0,
            &spread,
        ),
    }
    assert!(
        pooled == serial,
        "{threads} threads, cut {cut:?}: {w} wide, rows {rows:?}, columns {cols:?}, \
         out {out:?}, i0 {i0:?}"
    );
}

/// **A synthesis on 2, 3, 4 and 7 workers is the serial synthesis.**
///
/// Planes of every width and height in [`SIZES`] — one-row and one-column
/// ones among them — with their first sample at absolute indices of both
/// parities, synthesised whole and over seeded sub-rectangles a window's
/// synthesis lifts, in both arithmetics: the 5/3, and the 9/7 inside the
/// in-place bound, at the plane's own bound, where a job widens its rows and
/// its strips, and past it in every third row or column alone, where a job
/// of a few rows or columns lifts in place a pass the whole plane's samples
/// would widen. Each is cut a row and a column to a job, or coarser, and
/// run on 2, 3, 4 and 7 threads of the test's own; and planes a decode cuts
/// into many jobs of its own size — a single row and a single column among
/// them, cut only one way — are run as a decode runs them. Every sample
/// equals the serial synthesis's.
#[test]
fn synthesis_on_2_3_4_and_7_workers_is_the_serial_synthesis() {
    let workers = [2usize, 3, 4, 7];
    let mut seed = 0x5031_3131;
    let mut compared = 0u64;
    let shapes = SIZES
        .iter()
        .flat_map(|&w| SIZES.iter().map(move |&h| (w, h)));
    for (shape, (w, h)) in shapes.enumerate() {
        let cut = CUTS[shape % CUTS.len()];
        for origin in [(0u32, 0u32), (1, 1)] {
            for window in windows(w, h, &mut seed) {
                let i0 = (
                    origin.0 + window.1.start as u32,
                    origin.1 + window.0.start as u32,
                );
                let exact: Vec<Exact> = (0..w * h)
                    .map(|_| Exact::dyadic(noise(&mut seed, 1 << 18), 0))
                    .collect();
                // The 9/7 inside the in-place bound, at the plane's own
                // bound, and with every third row, then every third column,
                // past it: a job of a few rows or columns then lifts in place
                // where the whole pass would widen.
                let past = |by: usize| -> i64 {
                    if by % 3 == 0 {
                        PLANE_BOUND
                    } else {
                        1 << 22
                    }
                };
                let fixed: Vec<Vec<Fixed>> = (0..4)
                    .map(|kind| {
                        (0..w * h)
                            .map(|at| {
                                let bound = match kind {
                                    0 => 1i64 << 20,
                                    1 => PLANE_BOUND,
                                    2 => past(at / w),
                                    _ => past(at % w),
                                };
                                Fixed::dyadic(noise(&mut seed, bound), -12)
                            })
                            .collect()
                    })
                    .collect();
                for threads in workers {
                    pooled(&exact, w, &window, i0, Some(cut), threads);
                    for plane in &fixed {
                        pooled(plane, w, &window, i0, Some(cut), threads);
                    }
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(
        compared,
        (SIZES.len() * SIZES.len() * 2 * 4 * workers.len()) as u64
    );

    // Planes a decode's own cut makes many jobs of, the 9/7 inside the
    // in-place bound and past it.
    for (w, h) in [
        (1031usize, 777usize),
        (700, 70),
        (70, 700),
        (40_000, 1),
        (1, 40_000),
    ] {
        let whole = (0..h, 0..w, 0..w);
        let exact: Vec<Exact> = (0..w * h)
            .map(|_| Exact::dyadic(noise(&mut seed, 1 << 14), 0))
            .collect();
        let fixed: Vec<Fixed> = (0..w * h)
            .map(|_| Fixed::dyadic(noise(&mut seed, 1 << 24), -12))
            .collect();
        let wide: Vec<Fixed> = (0..w * h)
            .map(|_| Fixed::dyadic(noise(&mut seed, PLANE_BOUND), -12))
            .collect();
        for threads in workers {
            for i0 in [(0u32, 0u32), (1, 1)] {
                pooled(&exact, w, &whole, i0, None, threads);
                pooled(&fixed, w, &whole, i0, None, threads);
                pooled(&wide, w, &whole, i0, None, threads);
            }
        }
    }
}

/// `samples`, a plane `w` by `h`, synthesised whole on four threads of the
/// test's own: the serial synthesis's samples, each row lifted once by the
/// horizontal pass and each column once by the vertical one, and of each
/// pass's four threads — none of them the caller — every one lifted some:
/// some rows, and some blocks of columns.
fn shares<A: Arith + PartialEq>(samples: &[A], w: usize, h: usize, label: &str) {
    let mut serial = samples.to_vec();
    synthesise_on(
        &mut serial,
        w,
        0..h,
        0..w,
        0..w,
        (0, 0),
        &Parallelism::Serial,
    );
    let spread = Spread::new(4);
    let mut pooled = samples.to_vec();
    synthesise_on(&mut pooled, w, 0..h, 0..w, 0..w, (0, 0), &spread);
    assert!(pooled == serial, "{label}: the serial synthesis");

    let ran = spread.ran.into_inner().expect("the record");
    assert_eq!(
        ran.iter().map(|job| job.rows).sum::<u64>(),
        h as u64,
        "{label}: each row lifted once"
    );
    assert_eq!(
        ran.iter().map(|job| job.columns).sum::<u64>(),
        w as u64,
        "{label}: each column lifted once"
    );
    let caller = thread::current().id();
    // How much of a pass one job lifted.
    type Lifted = fn(&Ran) -> u64;
    let passes: [(&str, Lifted); 2] = [
        ("rows", |job| job.rows),
        ("blocks of columns", |job| u64::from(job.columns > 0)),
    ];
    for (pass, count) in passes {
        let mut workers: Vec<(ThreadId, u64)> = Vec::new();
        for job in &ran {
            let n = count(job);
            if n == 0 {
                continue;
            }
            match workers.iter_mut().find(|(thread, _)| *thread == job.thread) {
                Some((_, total)) => *total += n,
                None => workers.push((job.thread, n)),
            }
        }
        assert_eq!(workers.len(), 4, "{label}: four workers lifted {pass}");
        assert!(
            workers
                .iter()
                .all(|&(thread, total)| thread != caller && total > 0),
            "{label}: every worker took some {pass}, and none is the caller"
        );
    }
}

/// **A synthesis on four workers shares its rows.** A plane a decode cuts
/// into many jobs, 1 031 by 777, synthesised whole on four threads of the
/// test's own in both arithmetics: the serial synthesis's samples, the
/// horizontal pass's rows and the vertical pass's columns each lifted once,
/// and every one of each pass's four workers lifted some rows and some
/// blocks of columns.
#[test]
fn a_synthesis_on_four_workers_shares_its_rows() {
    let (w, h) = (1031usize, 777usize);
    let mut seed = 0x5348_4152;
    let exact: Vec<Exact> = (0..w * h)
        .map(|_| Exact::dyadic(noise(&mut seed, 1 << 14), 0))
        .collect();
    let fixed: Vec<Fixed> = (0..w * h)
        .map(|_| Fixed::dyadic(noise(&mut seed, 1 << 24), -12))
        .collect();
    shares(&exact, w, h, "5/3");
    shares(&fixed, w, h, "9/7");
}

// --- E.1.2.2, a reversible code-block short of its passes ------------------

/// **A reversible coefficient whose lowest bits were not sent is (E-8)'s.**
///
/// > If `Nb(u, v) < Mb`, then the reconstructed transform coefficient is
/// > `floor((qb + r 2^(Mb - Nb)) Δb)`
///
/// and its negative for a negative one, with `Δb` one and the decoder's `r` of
/// a half. `Nb` is a coefficient's own: a code-block that stops after a
/// significance propagation pass knows the coefficients that pass coded a plane
/// further down than the rest.
///
/// One code-block of an image of no decomposition levels, so a sample is its
/// coefficient and G.1's 128, coded whole and signalled with each number of
/// passes there is. With all of them it is (E-7), the coefficient itself.
#[test]
fn a_reversible_code_block_short_of_passes_is_e_8s_reconstruction() {
    use super::writer::Spec;
    use crate::jpx::jpx_decode;
    use crate::jpx::tier1::encoder::encode_code_block_observed;
    use crate::jpx::tier1::{pass_at, CodingStyle, Pass};
    use crate::jpx::tier2::encoder::{PacketWriter, Share};
    use crate::jpx::tier2::Orientation;
    use crate::Limits;

    let spec = Spec {
        xsiz: 8,
        ysiz: 8,
        xtsiz: 8,
        ytsiz: 8,
        levels: 0,
        ..Spec::default()
    };
    // (E-2): two guard bits and the writer's exponent of eight.
    let mb = 2 + 8 - 1;
    let mut seed = 0x455F_385F_5445_5354;
    let values: Vec<i32> = (0..64)
        .map(|k| {
            // Every magnitude from nothing to 127, most of them small.
            let magnitude = noise(&mut seed, 128) as i32 >> (k % 5);
            magnitude.clamp(-127, 127)
        })
        .collect();
    let largest = values.iter().map(|v| v.unsigned_abs()).max().expect("some");
    let planes = 32 - largest.leading_zeros();
    assert!(planes >= 6, "enough planes to leave some off");

    // The lowest plane each coefficient is known to after each pass: the
    // pass's own for those it took, and for a significance or refinement pass
    // the one above for those it left.
    let mut known: Vec<Vec<u32>> = Vec::new();
    let (bytes, passes) = encode_code_block_observed(
        &values,
        8,
        8,
        planes,
        Orientation::Ll,
        CodingStyle::default(),
        |i, block| {
            let (pass, plane) = pass_at(i, planes);
            known.push(
                (0..64)
                    .map(|k| {
                        let (significant, _, visited, _) = block.flags_at(k % 8, k / 8);
                        let took = match pass {
                            Pass::Significance => visited,
                            Pass::Refinement => visited || significant,
                            Pass::Cleanup => true,
                        };
                        if took {
                            plane
                        } else {
                            plane + 1
                        }
                    })
                    .collect(),
            );
        },
    );
    for sent in 1..=passes {
        let mut data = Vec::new();
        PacketWriter::new(&[(1, 1)], &[mb - planes]).write(
            0,
            &[Share {
                passes: sent,
                bytes: &bytes,
            }],
            &mut data,
        );
        let mut warnings = Vec::new();
        let image = jpx_decode(
            &spec.codestream(&[(0, &data)]),
            &Limits::new(1 << 20),
            &mut warnings,
        )
        .expect("it decodes");
        let want: Vec<u8> = values
            .iter()
            .zip(&known[sent as usize - 1])
            .map(|(value, &lowest)| {
                let magnitude = value.unsigned_abs() >> lowest << lowest;
                let half = if lowest > 0 { 1 << (lowest - 1) } else { 0 };
                let rebuilt = if magnitude == 0 { 0 } else { magnitude + half };
                (128 + rebuilt as i32 * value.signum()).clamp(0, 255) as u8
            })
            .collect();
        assert_eq!(image.samples, want, "{sent} passes of {passes}");
    }
}

/// A coefficient (E-8) puts past what an `i32` holds, which only a hostile QCD
/// asks for, saturates and is clamped to the sample's range, at either sign:
/// one plane sent of a sub-band of thirty-seven.
#[test]
fn a_reversible_coefficient_past_an_i32_is_clamped_to_the_range() {
    use super::writer::{segment, tile_part, Spec};
    use crate::jpx::codestream::marker;
    use crate::jpx::jpx_decode;
    use crate::jpx::tier1::encoder::encode_code_block;
    use crate::jpx::tier1::CodingStyle;
    use crate::jpx::tier2::encoder::{PacketWriter, Share};
    use crate::jpx::tier2::Orientation;
    use crate::Limits;

    let spec = Spec {
        xsiz: 2,
        ysiz: 1,
        xtsiz: 2,
        ytsiz: 1,
        levels: 0,
        ..Spec::default()
    };
    // Seven guard bits and an exponent of thirty-one: (E-2)'s Mb is 37.
    let mut stream = marker::SOC.to_be_bytes().to_vec();
    stream.extend_from_slice(&spec.siz());
    stream.extend_from_slice(&spec.cod());
    stream.extend_from_slice(&segment(marker::QCD, &[7 << 5, 31 << 3]));
    let (bytes, passes) =
        encode_code_block(&[1, -1], 2, 1, 1, Orientation::Ll, CodingStyle::default());
    let mut data = Vec::new();
    PacketWriter::new(&[(1, 1)], &[0]).write(
        0,
        &[Share {
            passes,
            bytes: &bytes,
        }],
        &mut data,
    );
    stream.extend_from_slice(&tile_part(0, 0, 1, &[], &data));
    stream.extend_from_slice(&marker::EOC.to_be_bytes());
    let image = jpx_decode(&stream, &Limits::new(1 << 20), &mut Vec::new()).expect("it decodes");
    assert_eq!(image.samples, [255, 0]);
}
