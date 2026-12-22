//! Dequantisation (T.800 E.1), the inverse wavelet (F.3) and the forward one
//! (F.4).
//!
//! This is where a code-block's signed magnitudes stop being integers from an
//! arithmetic coder and become a picture, and it is the first stage with an
//! **independent oracle**: a reversible 5/3 decode must be byte-identical to
//! `opj_decompress`, because both decoders are exact. Everything before this
//! could only be checked against transcribed tables and a round trip through
//! a writer sharing its own assumptions.
//!
//! That gate does more work than it looks like. Byte-identity here pins the
//! container, tier-2's packet arithmetic, tier-1's context *numbering*,
//! dequantisation, and the DC level shift, all at once, against a decoder
//! sharing no code with this one.
//!
//! *Corrected 14 September 2026.* This paragraph used to continue: "T.800
//! publishes no datastream annex — there is no equivalent of T.88's Annex
//! H.1, which is what gap 17 leaned on — so this comparison carries that
//! weight instead." **T.800 does publish one.** Annex J.10, "An example of
//! decoding showing intermediate steps", gives a complete 100-byte codestream
//! in hex, walks its headers field by field, and states the nine decoded
//! samples in J.10.5. It is decoded and asserted in
//! `tests/jpx_annex_j.rs`, and it exercises this file's inverse 5/3 and level
//! shift among everything else. The comparison below no longer carries that
//! weight alone.
//!
//! # Two arithmetics, deliberately not mixed
//!
//! The **5/3** transform is reversible and exact: integer lifting, no rounding
//! beyond the floors the standard writes down, and therefore no fixed-point
//! format at all. Coefficient planes are `i32` at Q0 there.
//!
//! The **9/7** is irreversible and is specified in floating point (Table F.4),
//! which ruling 4 forbids on a pixel path: a float comparison that lands
//! differently on a 32-bit target does not shift a result slightly, it changes
//! which quantisation bucket a coefficient falls in and therefore which
//! integer a sample rounds to. So it runs in the fixed-point format
//! gap 18a settled **before any decoder code
//! existed**, precisely so the decision would not be made implicitly by
//! whoever wrote the wavelet: `i32` planes at Q12, `i64` constants at Q24,
//! every product formed in `i64` at Q36 and rounded back with
//! `(p + (1 << 23)) >> 24`.
//!
//! The two live behind one [`Arith`] trait rather than in two ladders,
//! because the interleave, the subband placement and the resolution walk of
//! F.3.3 are the *same* for both and a second copy of them is a second thing
//! to get wrong. What differs is three methods: what a dequantised
//! coefficient is, what one line of synthesis does to it, and what integer it
//! finally rounds to.
//!
//! # Why the constants are wider than the data
//!
//! This is the counter-intuitive half of the fixed-point answer and it is
//! worth stating where the constants are, not only in the plan. A constant
//! rounded to Q fractional bits is wrong *relative to the coefficient it
//! multiplies*, where a value rounded into the plane is wrong absolutely. So
//! the data need only enough fraction to stay under an output LSB in absolute
//! terms — Q12 gives 2^-4 of a sample unit over the longest path — while the
//! constants need enough to stay under it against the *largest* coefficient
//! in the file. At Q16 that term is 1.9 sample units for an 8-bit image,
//! which is past a whole level; at Q24 it is 0.03.
//!
//! # The overflow bound is a proof, not a hope
//!
//! Every quantity below is bounded because the input is, and the clamp in
//! [`clamp_dyadic`] is what turns the assumption into a bound: a QCD marker's
//! exponent and mantissa are attacker-controlled and a hostile stream can
//! otherwise ask for any magnitude at all (ruling 1). With a plane entry at
//! most [`PLANE_BOUND`]:
//!
//! - the two scaling steps multiply by at most 2/K = 1.6258, giving 2^30.71;
//! - the four lifting steps each compute `X <- X + c*(A + B)` and so multiply
//!   the running bound by `1 + 2|c|` — x1.887 for delta, x2.766 for gamma,
//!   x1.106 for beta, x4.172 for alpha, 24.08 in total and 4.59 bits — giving
//!   2^35.30;
//! - that value times alpha at Q24 is 2^59.96, against `i64`'s 2^63.
//!
//! Three bits of headroom for the worst case a clamped input can construct.
//! The tightest step-by-step figure is smaller still — the largest product any
//! single step can form is 2^58.90, at the alpha step — and [`MAX_PRODUCT`]
//! pins the plan's own conservative 2^59.96 in a `debug_assert`.
//!
//! # The analysis, and its own bound
//!
//! The encoder's forward transform ([`analyse`]) walks the same two
//! arithmetics the other way, over the same constants and the same two row
//! walks. Its input is a caller's samples, already held to their precision, so
//! nothing here is clamped and the bound is a property of the filters:
//!
//! - a level-shifted sample of the 16 bits this codec takes is at most
//!   2^27 in Q12, and so is what the ICT makes of three of them;
//! - the low-pass filter's magnitudes sum to at most 1.3804 whichever level it
//!   is iterated to, and the high-pass one's to 1.3127 without its band's gain,
//!   so whatever enters a pass is at most 1.3804^2 * 2^27, which is 1.906 * 2^27
//!   and inside [`PLANE_BOUND`];
//! - inside a pass the four steps `X <- X - c*(A + B)` take a magnitude to at
//!   most 4.173, 1.443, 6.719 and 7.402 times what entered, so no intermediate
//!   passes 14.11 * 2^27, under 2^30.82: every line lifts in the plane's own
//!   `i32`;
//! - the largest product is that value's by `2/K` in the scaling, under 2^56,
//!   far inside [`MAX_PRODUCT`].
//!
//! The 5/3's low-pass magnitudes sum to at most 1.716 at any level and its
//! high-pass ones to 2.868, so a coefficient of 16 bits through the RCT is
//! under 2^20.

use super::codestream::{Codestream, Quant, QuantStyle, Roi};
use super::colour;
use super::tier2::{CodeBlock, Orientation, Subband, Tile, TileComponent};
use super::Refusal;
use std::ops::Range;
use std::sync::{Mutex, PoisonError};
use tinker_pdf_pool::Executor;

// --- the fixed-point format ---------------------------------------------

/// Fractional bits in a 9/7 coefficient plane. 5/3 planes are Q0.
pub(crate) const Q: u32 = 12;

/// Fractional bits in the six constants of T.800 Table F.4.
pub(crate) const QC: u32 = 24;

/// T.800 Table F.4's `alpha`, as `round(1.586134342059924 * 2^24)`.
///
/// The six below are transcribed as integers and *recomputed from Table F.4's
/// decimals* by `tests::wavelet`, rather than restated there, so a
/// transcription slip in the constant cannot agree with a transcription slip
/// in the test. Every residual is under 2^-25, which is the bound the error
/// analysis in the module documentation assumes.
///
/// The signs live in the lifting steps rather than here: Table F.4 gives
/// `alpha` and `beta` as negative and F.3.8.2 subtracts all four, so two of
/// the four steps add and two subtract. Carrying magnitudes and writing the
/// sign at the point of use keeps the recomputation test comparing decimals
/// against integers rather than against a convention.
pub(crate) const ALPHA: i64 = 26_610_918;
/// Table F.4's `beta`, as `round(0.052980118572961 * 2^24)`.
pub(crate) const BETA: i64 = 888_859;
/// Table F.4's `gamma`, as `round(0.882911075530934 * 2^24)`.
pub(crate) const GAMMA: i64 = 14_812_790;
/// Table F.4's `delta`, as `round(0.443506852043971 * 2^24)`.
pub(crate) const DELTA: i64 = 7_440_810;
/// Table F.4's `K`, as `round(1.230174104914001 * 2^24)`.
///
/// F.3.8.2's first two steps scale the **low** band by `K` and the **high**
/// band by `2/K` — not by `1/K` and `K`. JPEG 2000 normalises the analysis
/// lowpass to DC gain 1 and the analysis highpass to Nyquist gain 2, and the
/// factor of two rides on the high band's scaling. Getting this backwards
/// produces an image with correct structure at wrong contrast, which reads as
/// a colour-management problem rather than a wavelet one — which is exactly
/// how milestone 4's halved dequantisation looked before the oracle caught
/// it.
///
/// T.800 writes the same arithmetic another way. (F-7) scales the high band
/// by `1/K`, and (E-3) and (E-4) put a factor of two for each high-pass
/// direction, Table E.1's gain, into the band's quantisation step. This
/// decoder's step is without it ([`dequantise`]) and its scaling carries it,
/// so its planes hold each coefficient without its band's gain.
pub(crate) const K: i64 = 20_638_897;
/// Table F.4's `2/K`, as `round(1.625786132231922 * 2^24)`.
pub(crate) const TWO_OVER_K: i64 = 27_276_165;

/// What a coefficient plane entry may hold, in Q12: 2^30, which is 2^18
/// sample units.
///
/// This is the plan's clamped worst case at the maximum supported precision
/// of 16 bits, where the dequantisation clamp of `2^(R+2)` is 2^18 exactly.
/// It is deliberately *not* scaled down with the component precision, because
/// it guards two different things: the dequantiser clamps a coefficient to
/// `2^(R+2)` and reports it, while this bounds every intermediate the lifting
/// stores back between the horizontal and the vertical pass. An 8-bit image's
/// intermediates live around 2^9 and a 16-bit image's around 2^17, so nothing
/// legitimate comes near it and the [`MAX_PRODUCT`] proof holds at every
/// precision from one figure.
pub(crate) const PLANE_BOUND: i64 = 1 << 30;

/// The largest `i64` product the lifting can form from a clamped plane.
///
/// The plan proves 2^59.96 and this is 2^60, a hair above it, so the
/// `debug_assert` fires on a defect rather than on the bound being tight. The
/// worst single step is smaller — 2^58.90 at the alpha step, which is where
/// both the largest constant and the largest running value meet.
pub(crate) const MAX_PRODUCT: i64 = 1 << 60;

// --- planes ---------------------------------------------------------------

/// One tile-component's samples, after the wavelet and the level shift.
///
/// Generic over the arithmetic so that the ladder is written once. The
/// shipped instantiations are [`Exact`] and [`Fixed`]; the test module adds
/// an `f64` one, which is what makes gate 2 a comparison of *arithmetic*
/// rather than of two independently written wavelets.
pub(crate) struct Plane<T = i32> {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) samples: Vec<T>,
}

impl<T: Copy + Default> Plane<T> {
    pub(crate) fn at(&self, x: u32, y: u32) -> T {
        self.get(x, y)
    }

    fn get(&self, x: u32, y: u32) -> T {
        if x < self.width && y < self.height {
            self.samples[(y as usize) * (self.width as usize) + (x as usize)]
        } else {
            T::default()
        }
    }

    fn set(&mut self, x: u32, y: u32, v: T) {
        if x < self.width && y < self.height {
            self.samples[(y as usize) * (self.width as usize) + (x as usize)] = v;
        }
    }
}

// --- the two arithmetics --------------------------------------------------

/// The arithmetic one tile-component is reconstructed in.
///
/// Five methods, which is exactly what the 5/3 and the 9/7 disagree about.
/// Everything else — B.5's subband geometry, F.3.3's interleave, the walk up
/// the resolution ladder, the cutting of a synthesis into jobs — is shared,
/// and is shared deliberately: it is the part gate 1 already pins
/// byte-identically against `opj_decompress`, and a second copy written for
/// the 9/7 would be a second copy outside that gate.
///
/// `Send`, because a synthesis hands a plane's rows and columns to the
/// decode's executor ([`synthesise_on`]).
pub(crate) trait Arith: Copy + Default + Send {
    /// A dequantised coefficient, given exactly as `m * 2^e`.
    ///
    /// E.1's step size and E.1.1.2's reconstruction offset are both dyadic
    /// rationals, so the dequantiser can hand every arithmetic the same exact
    /// pair and let each round it its own way — which is the property that
    /// keeps the `f64` reference reading the *same* coefficients as the
    /// fixed-point path rather than a separately derived set.
    fn dyadic(m: i64, e: i32) -> Self;

    /// F.3.8's 1D synthesis over one interleaved line, whose first sample
    /// sits at index `i0` of the subband coordinate system — so `i0`'s parity
    /// is what says which end the low band starts on: the line at a time
    /// [`line_at_a_time`] lifts, which the tests hold the shipped
    /// [`synthesise_on`] to.
    #[cfg(test)]
    fn synthesise(line: &mut [Self], i0: u32);

    /// F.3.4's HOR_SR over each of `rows`, the samples one row of a plane
    /// holds of the columns a synthesis reads, each row's first sample at
    /// absolute index `i0`: the rows one job of [`synthesise_on`] lifts.
    fn horizontal(rows: &mut [&mut [Self]], i0: u32);

    /// F.3.4's VER_SR down every column of a block of rows: `rows[j]` holds
    /// row `j`'s samples of the block's columns, every row as many, and row
    /// 0 sits at absolute index `i0` of each column — the block of columns
    /// one job of [`synthesise_on`] lifts.
    fn vertical(rows: &mut [&mut [Self]], i0: u32);

    /// The integer sample this coefficient reconstructs to, before G.1's
    /// level shift.
    fn sample(self) -> i32;

    /// G.2's inverse multiple component transform over one pixel's three
    /// samples: the RCT for the reversible path, the ICT for the
    /// irreversible one.
    ///
    /// It is a method of *this* trait rather than a free function because
    /// A.6.1 ties the pairing to the transform -- the RCT rides with the 5/3
    /// and the ICT with the 9/7 -- so the arithmetic that decoded the
    /// coefficients has already chosen. Annex G's own equations are in
    /// [`super::colour`]; what lives here is the width they run at.
    ///
    /// **It runs before G.1's level shift**, which is why it takes
    /// coefficients rather than samples: G.2 is defined on the signed values
    /// the wavelet produced, and shifting first offsets all three alike,
    /// which the RCT's `Y0 - floor((Y1 + Y2) / 4)` turns into a green 64
    /// levels low beside a red and a blue 64 high -- a uniform magenta cast
    /// on a picture that is otherwise exactly right.
    fn inverse_mct(y0: Self, y1: Self, y2: Self) -> (Self, Self, Self);
}

/// The reversible 5/3's arithmetic: exact integers, Q0, no fraction at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Exact(i32);

/// The irreversible 9/7's arithmetic: Q12 in `i32`, products in `i64` at Q36.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fixed(i32);

impl Fixed {
    /// The plane entry itself, in Q12.
    #[cfg(test)]
    pub(crate) const fn q12(self) -> i32 {
        self.0
    }
}

impl Arith for Exact {
    fn dyadic(m: i64, e: i32) -> Self {
        Exact(clamp_i32(shift_round(m, e)))
    }

    #[cfg(test)]
    fn synthesise(line: &mut [Self], i0: u32) {
        let mut scratch: Vec<i32> = line.iter().map(|v| v.0).collect();
        synthesise_53(&mut scratch, i0);
        for (dst, src) in line.iter_mut().zip(scratch) {
            *dst = Exact(src);
        }
    }

    fn horizontal(rows: &mut [&mut [Self]], i0: u32) {
        // Each row lifted in place along its own samples.
        let (low, high) = parities(i0);
        for line in rows.iter_mut() {
            let line: &mut [Self] = line;
            if line.len() < 2 {
                lone(line, i0, |Exact(v)| Exact(v / 2));
                continue;
            }
            step_line(line, low, low_53);
            step_line(line, high, high_53);
        }
    }

    fn vertical(rows: &mut [&mut [Self]], i0: u32) {
        // Each lifting step over the whole rows of the block.
        if rows.len() < 2 {
            for line in rows.iter_mut() {
                let line: &mut [Self] = line;
                lone(line, i0, |Exact(v)| Exact(v / 2));
            }
            return;
        }
        let (low, high) = parities(i0);
        step_rows(rows, low, low_53);
        step_rows(rows, high, high_53);
    }

    fn sample(self) -> i32 {
        self.0
    }

    fn inverse_mct(y0: Self, y1: Self, y2: Self) -> (Self, Self, Self) {
        let (r, g, b) = colour::inverse_rct(i64::from(y0.0), i64::from(y1.0), i64::from(y2.0));
        (
            Exact(clamp_i32(r)),
            Exact(clamp_i32(g)),
            Exact(clamp_i32(b)),
        )
    }
}

impl Arith for Fixed {
    fn dyadic(m: i64, e: i32) -> Self {
        // Q12: the value is `m * 2^e`, so the plane holds `m * 2^(e + 12)`.
        Fixed(clamp_plane(shift_round(m, e + Q as i32)))
    }

    #[cfg(test)]
    fn synthesise(line: &mut [Self], i0: u32) {
        let mut scratch: Vec<i64> = line.iter().map(|v| i64::from(v.0)).collect();
        synthesise_97(&mut scratch, i0);
        for (dst, src) in line.iter_mut().zip(scratch) {
            *dst = Fixed(clamp_plane(src));
        }
    }

    /// The 9/7's horizontal pass over one job's rows, over the plane's own
    /// `i32` samples where the samples the job reads are small enough that no
    /// intermediate leaves an `i32` ([`IN_PLACE_BOUND`], thirty-two times an
    /// 8-bit picture's range), and in `i64` rows otherwise: the running value
    /// grows 4.59 bits inside a pass (the four steps multiply the bound by
    /// 24.08 in total) and from a sample near [`PLANE_BOUND`] does not fit
    /// the plane's own format mid-flight. Keeping the plane at `i32` is what
    /// holds a 4096x4096 four-component tile at 268 MB of scratch rather than
    /// 536. Either way every product is the same `i64` at Q36, rounded by
    /// [`mul_q24`] in the same order, and each pass ends clamped to
    /// [`PLANE_BOUND`], as the overflow proof in this module's header has it
    /// — so which way a job lifts moves no sample, and the jobs of one pass
    /// may each choose their own.
    fn horizontal(rows: &mut [&mut [Self]], i0: u32) {
        if magnitude(rows) <= IN_PLACE_BOUND {
            for line in rows.iter_mut() {
                let line: &mut [Self] = line;
                lift_97(line, i0, |Fixed(v)| i64::from(v), narrow);
                clamp_fixed(line);
            }
            return;
        }
        let mut wide = Vec::new();
        for line in rows.iter_mut() {
            wide.clear();
            wide.extend(line.iter().map(|&Fixed(v)| i64::from(v)));
            #[cfg(test)]
            count_line_copies(1);
            lift_97(&mut wide, i0, |v| v, |v| v);
            for (dst, &v) in line.iter_mut().zip(&wide) {
                *dst = Fixed(clamp_plane(v));
            }
        }
    }

    /// The 9/7's vertical pass over one job's block of columns, in place or
    /// widened as [`Fixed::horizontal`] chooses, the widened columns in
    /// strips of [`STRIP`].
    fn vertical(rows: &mut [&mut [Self]], i0: u32) {
        if rows.len() < 2 {
            // Columns of one sample each, which are what they came in as
            // ([`lift_97`]).
            return;
        }
        if magnitude(rows) <= IN_PLACE_BOUND {
            lift_97_rows(rows, i0, |Fixed(v)| i64::from(v), narrow);
            for line in rows.iter_mut() {
                clamp_fixed(line);
            }
            return;
        }
        // Past the bound, the columns in strips of `STRIP`, each strip's
        // rows widened into one block and lifted there, whole row by whole
        // row as above.
        let across_all = rows.iter().map(|line| line.len()).min().unwrap_or(0);
        let mut block: Vec<i64> = Vec::with_capacity(rows.len() * STRIP.min(across_all));
        let mut start = 0;
        while start < across_all {
            let strip = start..(start + STRIP).min(across_all);
            let across = strip.len();
            block.clear();
            for line in rows.iter() {
                block.extend(line[strip.clone()].iter().map(|&Fixed(v)| i64::from(v)));
            }
            #[cfg(test)]
            count_line_copies(across as u64);
            let mut widened: Vec<&mut [i64]> = block.chunks_mut(across).collect();
            lift_97_rows(&mut widened, i0, |v| v, |v| v);
            for (line, lifted) in rows.iter_mut().zip(block.chunks(across)) {
                for (dst, &v) in line[strip.clone()].iter_mut().zip(lifted) {
                    *dst = Fixed(clamp_plane(v));
                }
            }
            start = strip.end;
        }
    }

    fn sample(self) -> i32 {
        // Round-half-up on an arithmetic shift, which Rust guarantees for
        // signed integers and which is therefore the same on every target.
        // "Round to nearest" has three meanings and only one of them is a
        // specification.
        (self.0 + (1 << (Q - 1))) >> Q
    }

    fn inverse_mct(y0: Self, y1: Self, y2: Self) -> (Self, Self, Self) {
        // Q12 in, Q12 out: `mul_q24` is the 9/7's own rounding and G.2.2's
        // constants are at the 9/7's own QC. There is deliberately no second
        // fixed-point format here.
        let (r, g, b) = colour::inverse_ict(i64::from(y0.0), i64::from(y1.0), i64::from(y2.0));
        (
            Fixed(clamp_plane(r)),
            Fixed(clamp_plane(g)),
            Fixed(clamp_plane(b)),
        )
    }
}

/// `m * 2^e`, rounded half-up, saturating rather than wrapping.
///
/// Saturation is unreachable after [`clamp_dyadic`] has run, and is here
/// because "unreachable" is a claim about the clamp rather than about this
/// function, and ruling 1's inputs do not respect claims.
fn shift_round(m: i64, e: i32) -> i64 {
    if e >= 0 {
        if e >= 62 {
            return match m.signum() {
                1 => i64::MAX,
                -1 => i64::MIN,
                _ => 0,
            };
        }
        m.saturating_mul(1i64 << e)
    } else {
        let shift = e.unsigned_abs();
        if shift >= 63 {
            return 0;
        }
        m.saturating_add(1i64 << (shift - 1)) >> shift
    }
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn clamp_plane(v: i64) -> i32 {
    v.clamp(-PLANE_BOUND, PLANE_BOUND) as i32
}

/// One Q24 product, rounded back to the line's own Q12.
pub(crate) fn mul_q24(v: i64, c: i64) -> i64 {
    let p = v * c;
    debug_assert!(
        p.unsigned_abs() <= MAX_PRODUCT.unsigned_abs(),
        "the 9/7 lifting formed a product of {p}, past the {MAX_PRODUCT} the \
         clamped worst case bounds it by -- which means either the plane \
         clamp did not run or the bound in the module documentation is wrong"
    );
    (p + (1 << (QC - 1))) >> QC
}

// --- row-blocked lifting (F.3.8) ------------------------------------------
//
// A pass lifts the plane's samples where they lie: HOR_SR along each row, and
// VER_SR a whole row of a block of columns at a time, each lifting step
// updating every row of one parity from the rows beside it, so every step's
// inner loop runs along contiguous samples. F.3.7's symmetric extension is
// taken at a line's two ends by index; no line is copied out and back, and
// the 5/3 needs no scratch beyond the lists of rows that cut a pass into
// jobs (`synthesise_on`). The 9/7 keeps the standard's order exactly — the
// scaling, then delta, gamma, beta and alpha — every product in `i64` at Q36
// rounded by `mul_q24`, so each intermediate is the one a line at a time
// computes.

/// The magnitude, in Q12, up to which a 9/7 job lifts the plane's own `i32`
/// samples in place.
///
/// The overflow proof in this module's header, run from a smaller start: the
/// scaling multiplies a magnitude by at most 1.6258 and the four lifting steps
/// by 24.08 together, and each of the five rounds by at most one, so from
/// `2^25` no intermediate passes `39.15 * 2^25 + 5`, about `2^30.3`, inside
/// `i32`'s `2^31`. A job whose samples reach past it lifts in `i64` instead.
pub(crate) const IN_PLACE_BOUND: u32 = 1 << 25;

/// The columns a 9/7 vertical job past [`IN_PLACE_BOUND`] lifts at a time,
/// whole rows of them widened into one `i64` block; and the unit a vertical
/// pass's blocks of columns are cut in ([`synthesise_on`]).
const STRIP: usize = 64;

/// Where a line's two bands start, for a line whose first sample sits at
/// absolute index `i0`: the index of its first low-band sample and of its
/// first high-band one. F.3.3 puts low-pass samples at even indices.
const fn parities(i0: u32) -> (usize, usize) {
    if i0 % 2 == 1 {
        (1, 0)
    } else {
        (0, 1)
    }
}

/// F.3.6: a line of a single sample is scaled rather than lifted, and only
/// when it sits on an odd index — `halve` it then. Every sample of `samples`
/// is such a line: the one a row of one column holds, or each of a row's
/// samples where a column holds one row. The 5/3's alone, whose coefficients
/// carry their gain; [`lift_97`] says why the 9/7 halves nothing.
fn lone<T: Copy>(samples: &mut [T], i0: u32, halve: impl Fn(T) -> T) {
    if i0 % 2 == 1 {
        for v in samples {
            *v = halve(*v);
        }
    }
}

/// One lifting step along a line of two samples or more: every other sample
/// from index `first` on, each from its two neighbours, with F.3.7's
/// symmetric extension taken at the line's two ends by index — index −1 reads
/// index 1, and index `n` reads `n − 2`.
fn step_line<T: Copy>(line: &mut [T], first: usize, step: impl Fn(T, T, T) -> T) {
    let n = line.len();
    let mut k = first;
    if k == 0 {
        line[0] = step(line[0], line[1], line[1]);
        k = 2;
    }
    while k + 1 < n {
        line[k] = step(line[k], line[k - 1], line[k + 1]);
        k += 2;
    }
    if k + 1 == n {
        line[k] = step(line[k], line[k - 1], line[k - 1]);
    }
}

/// Row `target` of a block of rows, to be written, and rows `above` and
/// `below`, neither of them `target`, to be read.
fn three_rows<'a, T>(
    rows: &'a mut [&mut [T]],
    (target, above, below): (usize, usize, usize),
) -> (&'a mut [T], &'a [T], &'a [T]) {
    let (before, from) = rows.split_at_mut(target);
    let (row, after) = from.split_at_mut(1);
    let (before, after): (&'a [&mut [T]], &'a [&mut [T]]) = (before, after);
    // Row `r`, which is not `target`: `before` holds the rows above it and
    // `after` the rows below.
    let read = move |r: usize| -> &'a [T] {
        if r < target {
            &*before[r]
        } else {
            &*after[r - target - 1]
        }
    };
    (&mut *row[0], read(above), read(below))
}

/// One lifting step down the columns of a block of rows, two or more of
/// them: every other row from the block's row `first` on, each from the rows
/// above and below it, with F.3.7's symmetric extension taken at the block's
/// first and last rows by index. So a step streams whole rows.
fn step_rows<T: Copy>(rows: &mut [&mut [T]], first: usize, step: impl Fn(T, T, T) -> T) {
    let m = rows.len();
    if m < 2 {
        return;
    }
    let mut j = first;
    while j < m {
        let above = if j == 0 { 1 } else { j - 1 };
        let below = if j + 1 == m { m - 2 } else { j + 1 };
        let (row, above, below) = three_rows(rows, (j, above, below));
        for ((v, &a), &b) in row.iter_mut().zip(above).zip(below) {
            *v = step(*v, a, b);
        }
        j += 2;
    }
}

/// F.3.8.1's first step, a low-band sample from its two high-band
/// neighbours: `x - floor((a + b + 2) / 4)`.
///
/// Wrapping, as the `i32` it is held in: the dequantiser holds each
/// coefficient to an `i32` alone, so a sum of two that only a hostile stream
/// asks for wraps, the same on every target, rather than panicking (ruling 1).
fn low_53(Exact(x): Exact, Exact(a): Exact, Exact(b): Exact) -> Exact {
    Exact(x.wrapping_sub(a.wrapping_add(b).wrapping_add(2).div_euclid(4)))
}

/// F.3.8.1's second step, a high-band sample from the two low-band samples
/// the first step wrote: `x + floor((a + b) / 2)`, wrapping as [`low_53`]
/// does.
fn high_53(Exact(x): Exact, Exact(a): Exact, Exact(b): Exact) -> Exact {
    Exact(x.wrapping_add(a.wrapping_add(b).div_euclid(2)))
}

/// F.3.8.2's six steps (F-7) along one line whose first sample sits at
/// absolute index `i0`, over samples `wide` reads as `i64` and `narrow` writes
/// back: STEP1 and STEP2 scale the low band by `K` and the high band by `2/K`;
/// STEP3 to STEP6 lift with delta, gamma, beta and alpha. Table F.4 gives
/// alpha and beta as negative and gamma and delta as positive and all four
/// equations subtract, so with the constants' magnitudes the last two steps
/// add.
///
/// **A line of one sample is left as it is**, at either parity. F.3.6 takes a
/// lone sample at an even index as it stands and halves one at an odd index,
/// and at an odd index the sample is a high-pass one, whose coefficient in
/// T.800's scale is twice what this plane holds, by Table E.1's gain
/// ([`K`]). The halving and the gain are one factor of two, and the plane has
/// already left it out.
fn lift_97<T: Copy>(
    line: &mut [T],
    i0: u32,
    wide: impl Fn(T) -> i64 + Copy,
    narrow: impl Fn(i64) -> T + Copy,
) {
    if line.len() < 2 {
        return;
    }
    let (low, high) = parities(i0);
    for v in line.iter_mut().skip(low).step_by(2) {
        *v = narrow(mul_q24(wide(*v), K));
    }
    for v in line.iter_mut().skip(high).step_by(2) {
        *v = narrow(mul_q24(wide(*v), TWO_OVER_K));
    }
    let lifting =
        move |c: i64| move |x: T, a: T, b: T| narrow(wide(x) + mul_q24(wide(a) + wide(b), c));
    step_line(line, low, lifting(-DELTA));
    step_line(line, high, lifting(-GAMMA));
    step_line(line, low, lifting(BETA));
    step_line(line, high, lifting(ALPHA));
}

/// [`lift_97`] down the columns of a block of rows, two or more of them,
/// whose first sits at absolute index `i0`: the scaling a row at a time, a
/// low-band row by `K` and a high-band one by `2/K`, then each lifting step
/// over whole rows.
fn lift_97_rows<T: Copy>(
    rows: &mut [&mut [T]],
    i0: u32,
    wide: impl Fn(T) -> i64 + Copy,
    narrow: impl Fn(i64) -> T + Copy,
) {
    let (low, high) = parities(i0);
    for (j, line) in rows.iter_mut().enumerate() {
        let c = if j % 2 == low { K } else { TWO_OVER_K };
        for v in line.iter_mut() {
            *v = narrow(mul_q24(wide(*v), c));
        }
    }
    let lifting =
        move |c: i64| move |x: T, a: T, b: T| narrow(wide(x) + mul_q24(wide(a) + wide(b), c));
    step_rows(rows, low, lifting(-DELTA));
    step_rows(rows, high, lifting(-GAMMA));
    step_rows(rows, low, lifting(BETA));
    step_rows(rows, high, lifting(ALPHA));
}

/// The largest magnitude among a block of rows' samples.
fn magnitude(rows: &[&mut [Fixed]]) -> u32 {
    rows.iter()
        .map(|line| {
            line.iter()
                .map(|&Fixed(v)| v.unsigned_abs())
                .max()
                .unwrap_or(0)
        })
        .max()
        .unwrap_or(0)
}

/// An `i64` intermediate back into the plane's `i32`, which a pass that began
/// within [`IN_PLACE_BOUND`] proves it fits.
fn narrow(v: i64) -> Fixed {
    debug_assert!(
        i32::try_from(v).is_ok(),
        "a 9/7 intermediate of {v} left the i32 a pass within IN_PLACE_BOUND keeps it in"
    );
    Fixed(v as i32)
}

/// The end of a 9/7 pass: every sample back inside [`PLANE_BOUND`], as each
/// line's synthesis ends.
fn clamp_fixed(samples: &mut [Fixed]) {
    for v in samples {
        *v = Fixed(clamp_plane(i64::from(v.0)));
    }
}

#[cfg(test)]
thread_local! {
    /// Lines the shipped synthesis has copied into a scratch: the 9/7's rows
    /// and columns widened to `i64` where a pass's samples reach past
    /// [`IN_PLACE_BOUND`].
    static LINES_COPIED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts `n` lines copied into a scratch.
#[cfg(test)]
fn count_line_copies(n: u64) {
    LINES_COPIED.with(|copied| copied.set(copied.get() + n));
}

/// The lines this thread's synthesis has copied into a scratch so far.
#[cfg(test)]
pub(crate) fn lines_copied() -> u64 {
    LINES_COPIED.with(std::cell::Cell::get)
}

// --- a line at a time (F.3.8, for the tests) ------------------------------
//
// The synthesis written a line at a time, each row and column copied into a
// line and lifted there with every neighbour read through `mirror`: F.3.4 and
// F.3.8 as the standard draws them, which `row_blocked_synthesis_is_the_
// column_synthesis_at_every_shape` holds the row-blocked lifting to, and the
// shape the `f64` reference's synthesis takes.

/// Symmetric extension (F.3.6): the signal is mirrored about its ends without
/// repeating the end sample, so index -1 reads index 1.
///
/// The mirroring repeats, which matters for a signal shorter than the
/// extension a filter asks for. Replacing this with zero padding leaves every
/// unit test in the crate passing and fails only the oracle comparison, which
/// is the sharpest available statement of what that gate buys.
#[cfg(test)]
fn mirror(n: i64, mut i: i64) -> usize {
    while i < 0 || i >= n {
        if i < 0 {
            i = -i;
        }
        if i >= n {
            i = 2 * (n - 1) - i;
        }
    }
    i as usize
}

/// F.3.8.1's 1D synthesis lifting for the reversible 5/3, in place.
///
/// `y` is the interleaved signal, `i0` its first index. The two steps are the
/// standard's own, and their **order is not interchangeable**: the even step
/// runs first and the odd step reads the evens it just produced. Swapping
/// them is the analysis order, and it decodes to something that still looks
/// like an image.
#[cfg(test)]
fn synthesise_53(y: &mut [i32], i0: u32) {
    let n = y.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        // F.3.6: a single sample is scaled rather than lifted, and only when
        // it sits on an odd index.
        if i0 % 2 == 1 {
            y[0] /= 2;
        }
        return;
    }

    let at = |y: &[i32], i: i64| -> i32 { y[mirror(n as i64, i)] };

    let odd_first = i0 % 2 == 1;
    let evens: Vec<usize> = (0..n).filter(|i| (*i % 2 == 0) != odd_first).collect();
    let odds: Vec<usize> = (0..n).filter(|i| (*i % 2 == 0) == odd_first).collect();

    // Step 1: every even sample, from its odd neighbours.
    let mut out = y.to_vec();
    for &i in &evens {
        let i = i as i64;
        out[i as usize] = at(y, i) - (at(y, i - 1) + at(y, i + 1) + 2).div_euclid(4);
    }
    // Step 2: every odd sample, from the evens step 1 just wrote.
    for &i in &odds {
        let i = i as i64;
        let left = at(&out, i - 1);
        let right = at(&out, i + 1);
        out[i as usize] = at(y, i) + (left + right).div_euclid(2);
    }
    y.copy_from_slice(&out);
}

/// F.3.8.2's 1D synthesis for the irreversible 9/7, over an `i64` Q12 line.
///
/// Six steps, in the standard's own order, and the order is the whole of it:
/// **scale, then delta, gamma, beta, alpha.** Running them as alpha, beta,
/// gamma, delta is the *analysis* order, which is a defect the eye cannot
/// find because an inverse wavelet run backwards is still a smoothing
/// operator and still produces a photograph.
///
/// Each lifting step reads only the opposite parity, which is why they are
/// safe in place and why lifting exists at all: there is no ordering hazard
/// within a step, only between them.
#[cfg(test)]
pub(crate) fn synthesise_97(y: &mut [i64], i0: u32) {
    let n = y.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        // F.3.6's halving of a lone sample at an odd index is Table E.1's
        // gain, which the plane does not carry ([`lift_97`]).
        return;
    }

    let odd_first = i0 % 2 == 1;
    // Element `k` sits at subband index `i0 + k`, so it is an even (low-band)
    // sample when `i0 + k` is even.
    let is_even = |k: usize| (k % 2 == 0) != odd_first;

    // STEP1 and STEP2 of (F-7): the low band by K, the high band by 2/K.
    for (k, v) in y.iter_mut().enumerate() {
        *v = mul_q24(*v, if is_even(k) { K } else { TWO_OVER_K });
    }

    // STEP3 to STEP6. Table F.4 gives alpha and beta as negative and gamma
    // and delta as positive, and all four equations *subtract*, so with
    // magnitudes the last two add, which is the detail a transcription loses.
    lift(y, odd_first, true, -DELTA);
    lift(y, odd_first, false, -GAMMA);
    lift(y, odd_first, true, BETA);
    lift(y, odd_first, false, ALPHA);
}

/// One lifting step: every sample of one parity, updated by `c` times the sum
/// of its two neighbours of the other parity.
#[cfg(test)]
fn lift(y: &mut [i64], odd_first: bool, target_even: bool, c: i64) {
    let n = y.len() as i64;
    for k in 0..y.len() {
        let even = (k % 2 == 0) != odd_first;
        if even != target_even {
            continue;
        }
        let i = k as i64;
        let left = y[mirror(n, i - 1)];
        let right = y[mirror(n, i + 1)];
        y[k] += mul_q24(left + right, c);
    }
}

/// F.3.4's 2D synthesis a line at a time: each row of `cols` copied into a
/// line, through [`Arith::synthesise`] and back, then each column of `out`.
#[cfg(test)]
pub(crate) fn line_at_a_time<A: Arith>(
    samples: &mut [A],
    width: usize,
    rows: Range<usize>,
    cols: Range<usize>,
    out: Range<usize>,
    (xi0, yi0): (u32, u32),
) {
    let mut line = vec![A::default(); cols.len()];
    for y in rows.clone() {
        line.copy_from_slice(&samples[y * width..][cols.clone()]);
        A::synthesise(&mut line, xi0);
        samples[y * width..][cols.clone()].copy_from_slice(&line);
    }
    let mut column = vec![A::default(); rows.len()];
    for x in out {
        for (at, y) in column.iter_mut().zip(rows.clone()) {
            *at = samples[y * width + x];
        }
        A::synthesise(&mut column, yi0);
        for (&at, y) in column.iter().zip(rows.clone()) {
            samples[y * width + x] = at;
        }
    }
}

// --- dequantisation (E.1) -------------------------------------------------

/// Everything a subband's dequantisation needs that is not in the code-block.
struct BandContext<'a, 'b> {
    stream: &'a Codestream<'b>,
    tile: u16,
    component: usize,
    /// This subband's index in the quantisation marker's list: 0 for
    /// resolution 0's LL, then `3(r-1) + 1` for HL, LH and HH of resolution
    /// `r`. E.1's own band order, and QCD writes its step sizes in it.
    band: usize,
    /// The component's bit depth, which is `R_b` for the irreversible
    /// transform.
    precision: u8,
    /// The region of interest in force for this tile-component (A.6.3), or
    /// `None` for the overwhelming majority of files, which have no RGN at
    /// all. Resolved once per band rather than per coefficient because
    /// A.6.3's precedence is a per-tile-component question.
    roi: Option<Roi>,
}

/// E.1's step size for one subband, resolving A.6.4's two spellings.
///
/// Expounded carries one `(exponent, mantissa)` per subband and is a lookup.
/// Derived carries one for the whole component and E-5 derives the rest:
/// `eps_b = eps_0 - N_L + n_b`, which for the band ordering above is
/// `eps_0 - (r - 1)`. Reading a derived marker as though it were expounded
/// takes the LL band's step for every subband, which is a picture with soft
/// detail rather than an error.
fn step_for(quant: &Quant, band: usize) -> Result<(u8, u16), Refusal> {
    match quant.style {
        QuantStyle::Derived => {
            let &(exponent, mantissa) = quant
                .steps
                .first()
                .ok_or(Refusal::Structure("a derived quantisation with no step"))?;
            let resolution = if band == 0 { 0 } else { (band - 1) / 3 + 1 };
            let drop = u8::try_from(resolution.saturating_sub(1)).unwrap_or(u8::MAX);
            Ok((exponent.saturating_sub(drop), mantissa))
        }
        _ => quant
            .steps
            .get(band)
            .copied()
            .ok_or(Refusal::Structure("a subband with no quantisation step")),
    }
}

/// The plan's clamp, applied in the dyadic domain so that nothing has to be
/// evaluated to find out whether it overflows.
///
/// An irreversible coefficient is held to `+/- 2^bound` sample units, which is
/// E.1's nominal dynamic range plus one guard bit. This is not tidiness: the
/// exponent and mantissa in a QCD marker are attacker-controlled and a
/// hostile stream can otherwise ask for any magnitude at all, which is what
/// turns the overflow figures in the module documentation from an assumption
/// into a bound (ruling 1). The 5/3's integers have no such figures to keep,
/// and are held by their plane alone.
fn clamp_dyadic(m: i64, e: i32, bound: i32, clamped: &mut bool) -> (i64, i32) {
    // |m * 2^e| <= 2^bound is |m| <= 2^(bound - e).
    let headroom = bound - e;
    if headroom >= 63 {
        return (m, e);
    }
    if headroom < 0 {
        *clamped = true;
        return (m.signum(), bound);
    }
    let limit = 1i64 << headroom;
    if m > limit {
        *clamped = true;
        (limit, e)
    } else if m < -limit {
        *clamped = true;
        (-limit, e)
    } else {
        (m, e)
    }
}

// --- the region of interest (H.1) -----------------------------------------

/// One coefficient's decoded bits after T.800 H.1 has realigned them.
///
/// The value is `magnitude * 2^exponent`, and `half` is the bit of
/// `magnitude` that the lowest *decoded* bit sits in — which is what
/// E.1.1.2's reconstruction offset is half of. H.1 moves all three, and
/// moving the value without moving `half` is the defect
/// [`dequantise`] already records for truncated streams: it puts a
/// coefficient a quarter of its own magnitude low.
///
/// `pub(crate)` for the same reason [`ladder`] is: the test module works
/// H.1's three branches by hand and compares the triple, which is the only
/// place the `s > Mb` mask of (H-1) can be reached — no fixture in this
/// repository carries a codestream that asks for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Realigned {
    pub(crate) magnitude: i64,
    pub(crate) half: u8,
    pub(crate) exponent: i32,
}

/// **T.800 H.1, "Decoding of ROI", applied to one coefficient.**
///
/// This is the whole of the Maxshift decoder, and it is four lines of
/// arithmetic because Maxshift's entire point is that **the decoder never
/// sees the region**. H.3: "The ROI functionality described in H.2 depends
/// only on the scaling value chosen on the encoder side and hence only on the
/// amplitude of the coefficients on the decoder side." There is no mask in
/// the codestream, no rectangle, and nothing to intersect with a tile — only
/// a per-component shift `s` and a magnitude test.
///
/// # Which stage owns the shift
///
/// D.2.2 settles it: "In the case of the presence of the RGN marker segment
/// (indicating the presence of an ROI), modifications need to be made to the
/// decoded bits, as well as the number of decoded bits `Nb(u, v)`. These
/// modifications are specified in H.1." So H.1 rewrites what tier-1 produced,
/// **before** E-1 sums it and before E.1.1.2's reconstruction offset — it is
/// the head of the dequantiser, not a stage of its own and not a tier-1 one.
///
/// # The three branches, and the coordinate they are written in
///
/// E-1 fixes the alignment and is the only reason any of this is
/// unambiguous: `q̄b(u, v) = (1 - 2 sb(u, v)) · Σ MSBi(b, u, v) · 2^(Mb - i)`
/// for `i = 1 … Nb(u, v)`. So `MSB₁` has weight `2^(Mb - 1)`, the first `Mb`
/// MSBs are exactly the bits of weight `2^0` and above, and a coefficient
/// with `Nb(u, v) > Mb` has bits of **fractional** weight. That is how the
/// Maxshift budget fits: the ROI's coefficients sit in the top `Mb` planes
/// and the background's in the `s` below the point.
///
/// `align` is `Mb - zero_planes - planes`, the exponent tier-1's lowest coded
/// plane carries, so `Nb(u, v) = Mb - align - half` and the whole of H.1's
/// case analysis is about `align + half` and `magnitude * 2^align`:
///
/// - **Step 2**, `Nb(u, v) < Mb`: no modification. That is `align + half > 0`
///   — every decoded bit has weight above `2^0`, so there is no Maxshift
///   headroom under this coefficient at all.
/// - **Step 3**, `Nb(u, v) >= Mb` and at least one of the first `Mb` MSBs is
///   non-zero: `Nb(u, v)` becomes `Mb`. The first `Mb` MSBs are the integer
///   bits, so the test is `floor(|q̄|) != 0` and the action is that floor —
///   the fractional bits are dropped and the lowest bit lands on `2^0`. This
///   is the **ROI** branch, and it is a truncation rather than a shift.
/// - **Step 4**, `Nb(u, v) >= Mb` and all first `Mb` MSBs are zero: H-1
///   shifts every remaining MSB `s` places and H-2 sets
///   `Nb(u, v) = max(0, Nb(u, v) - s)`, which is a multiplication by `2^s`.
///   This is the **background** branch.
///
/// # H-1 discards bits, and only a malformed `s` makes it bite
///
/// H-1 is `MSBi ← MSB(i+s)` for `i + s <= Nb(u, v)` and `0` above, so the
/// `s` most significant positions leave the coefficient. In step 4's branch
/// the first `Mb` of them are known to be zero, so while `s <= Mb` nothing is
/// lost and the step is exactly `× 2^s`. When `s > Mb` — which H.2.2's own
/// `s >= max(Mb)` cannot produce against a budget that holds both halves —
/// positions `Mb + 1 … s` are discarded although they may be set. `keep`
/// below is that mask, written out rather than assumed away, because "the
/// encoder would not do that" is not a property of an attacker's bytes
/// (ruling 1).
pub(crate) fn maxshift(magnitude: u32, half: u8, align: i32, roi: Roi, mb: i32) -> Realigned {
    let magnitude = i64::from(magnitude);
    if align + i32::from(half) > 0 {
        // H.1 step 2.
        return Realigned {
            magnitude,
            half,
            exponent: align,
        };
    }
    let s = i32::from(roi.shift);
    // `floor(|q̄|)`: the first Mb MSBs read as an integer. `align` is at most
    // `-half <= 0` on this path, so this is a right shift, and a shift of 63
    // or more is every bit gone rather than a panic.
    let integer = if align <= -64 { 0 } else { magnitude >> -align };
    if integer != 0 {
        // H.1 step 3: an ROI coefficient. Nb(u, v) = Mb puts the lowest bit
        // on 2^0, so the reconstruction offset is half of one — which is
        // `half = 0` against an exponent of zero.
        return Realigned {
            magnitude: integer,
            half: 0,
            exponent: 0,
        };
    }
    // H.1 step 4: a background coefficient. Bit `b` of `magnitude` carries
    // E-1 index `Mb - align - b`, and H-1 keeps the indices above `s`, so
    // the surviving bits are `b < Mb - align - s`.
    let keep = mb - align - s;
    let kept = if keep <= 0 {
        0
    } else if keep >= 63 {
        magnitude
    } else {
        magnitude & ((1i64 << keep) - 1)
    };
    Realigned {
        magnitude: kept,
        half,
        exponent: align.saturating_add(s),
    }
}

/// E.1: turn a code-block's coded magnitudes into coefficients.
///
/// Tier-1 hands over magnitudes whose lowest **decoded** plane is bit 0. A
/// sub-band has `Mb = G + exponent - 1` planes (E-2), the packet header takes
/// `zero_planes` off the top, and tier-1 decoded `planes` below those, so
/// `t = Mb - zero_planes - planes` are left at the bottom: none of a complete
/// codestream's, and some of one whose passes stop short, by design where a
/// layer was left out or because a rate was asked for. The magnitude goes up
/// by them, never down.
///
/// For the **reversible** path that is E.1.2.2. With every bit decoded the
/// coefficient is the magnitude itself (E-7). Where a coefficient's bits stop
/// at plane `p` of the band it is `(E-8)`: the magnitude in its place and half
/// of `2^p` more, away from zero, which is the decoder's `r` of a half. Taking
/// the magnitude as it stands instead is right for every complete codestream
/// and leaves a truncated one `2^t` too small, which an inverse wavelet turns
/// into the right picture at nearly no contrast.
///
/// For the **irreversible** path there are three factors and E.1.1.2 supplies
/// the third:
///
/// - the step size `delta_b = 2^(R_b - eps_b) * (1 + mu_b / 2^11)`, where
///   `R_b` is the component precision. The subband gains of Table E.1 are the
///   *reversible* filter's; the 9/7's analysis filters are normalised, so
///   the irreversible gain is zero. Applying Table E.1's gains here scales
///   HL, LH and HH by two, two and four — a picture with the wrong detail
///   contrast, which is precisely the failure this codec is dangerous for.
/// - `2^(Mb - zero_planes - planes)`, the distance a **truncated** stream
///   left at the bottom. A lossy codestream stops sending bit-planes part way
///   down and tier-1 decodes only the ones it was sent, so its magnitudes
///   need putting back where they belong.
/// - `r = 0.5`, E.1.1.2's reconstruction point inside the quantisation
///   interval, which the standard leaves to the decoder. A coefficient that
///   became significant is known to lie in one interval and the midpoint is
///   the choice OpenJPEG makes. One that never became significant stays at
///   zero rather than at half a step, which is the asymmetry a decoder that
///   adds `r` unconditionally gets wrong.
///
///   **Which interval is per coefficient, not per code-block**, and that only
///   shows on a truncated stream. A code-block whose passes stop part way
///   down a plane leaves some coefficients known to the bottom and others
///   known only to the plane they became significant on -- the ones the
///   missing refinement pass would have narrowed. Adding the half at the
///   block's lowest plane for all of them puts the second kind a quarter of
///   its own magnitude low, which is a soft dark patch on a picture that is
///   otherwise right. `CodeBlock::half_planes` is tier-1 recording the depth
///   it reached for each, and `1 << h` below is what spends it.
///
/// All three are dyadic, so the result is exact as `m * 2^e` with
/// `m = +/-(2q + 2^h)(2048 + mu)` and `e = t - 12 + R_b - eps_b`.
fn dequantise<A: Arith>(
    ctx: &BandContext<'_, '_>,
    block: &CodeBlock,
    clamped: &mut bool,
) -> Result<Vec<A>, Refusal> {
    let quant = ctx.stream.quant_for(ctx.tile, ctx.component);
    match quant.style {
        QuantStyle::None => {
            // (E-2) needs the band's exponent, which RGN's Maxshift cannot do
            // without either. A QCD that stops short of the band and has no
            // RGN to answer to says nothing of how many planes there were, and
            // what it codes is taken as whole.
            let exponent = match (step_for(quant, ctx.band), ctx.roi) {
                (Ok((exponent, _)), _) => Some(exponent),
                (Err(refusal), Some(_)) => return Err(refusal),
                (Err(_), None) => None,
            };
            let coded = i32::from(block.zero_planes) + i32::from(block.planes);
            let mb = exponent.map_or(coded, |exponent| {
                i32::from(quant.guard_bits) + i32::from(exponent) - 1
            });
            let align = mb - coded;
            Ok(block
                .coefficients
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    if v == 0 {
                        return A::default();
                    }
                    let half = block.half_planes.get(i).copied().unwrap_or(0);
                    let (magnitude, half, e) = match ctx.roi {
                        // A conformant stream with no RGN codes at most `Mb`
                        // planes; one that codes more has nowhere below the
                        // radix point to put them.
                        None => (i64::from(v.unsigned_abs()), half, align.max(0)),
                        // Maxshift codes `Mb + s` (H-3), so its lowest plane is
                        // `2^-s`, and a decoder that took it for `2^0` would
                        // read every background coefficient `2^s` too large.
                        Some(roi) => {
                            let r = maxshift(v.unsigned_abs(), half, align, roi, mb);
                            (r.magnitude, r.half, r.exponent)
                        }
                    };
                    if magnitude == 0 {
                        // H-1 shifted every bit this coefficient had past
                        // MSB₁. Zero, and no reconstruction offset under it.
                        return A::default();
                    }
                    // (E-8) while the lowest decoded bit is above the band's
                    // plane 0, and (E-7) once it is there.
                    let (m, e) = if e.saturating_add(i32::from(half)) > 0 {
                        (2 * magnitude + (1i64 << half.min(62)), e - 1)
                    } else {
                        (magnitude, e)
                    };
                    // Held to the plane and to nothing narrower. H.1 leaves a
                    // coefficient under `2^Mb` in each of its branches, as
                    // (E-2)'s planes do one of no region, and a legal one
                    // passes the bound the irreversible path is held to: the
                    // 5/3 takes the RCT's chrominances past it in its
                    // high-pass bands.
                    A::dyadic(m * i64::from(v.signum()), e)
                })
                .collect())
        }
        QuantStyle::Derived | QuantStyle::Expounded => {
            let bound = i32::from(ctx.precision) + 2;
            let (exponent, mantissa) = step_for(quant, ctx.band)?;
            // E-2's Mb, and the bit-planes a truncated stream never sent.
            let mb = i32::from(quant.guard_bits) + i32::from(exponent) - 1;
            let truncated =
                (mb - i32::from(block.zero_planes) - i32::from(block.planes)).clamp(0, 64);
            // `(2q + 2^h)` carries a factor of two and `(2048 + mu)` carries
            // 2^11, so the twelve below is the two of them together.
            let step = -12 + i32::from(ctx.precision) - i32::from(exponent);
            let e = truncated + step;
            let scale = 2048 + i64::from(mantissa);
            // H.1 needs the unclamped alignment: Maxshift puts `s` planes
            // *below* E-1's radix point, which is exactly the negative
            // `truncated` the clamp above exists to refuse. The clamp stays
            // on the path with no RGN, so nothing about a file without one
            // moves.
            let align = mb - i32::from(block.zero_planes) - i32::from(block.planes);
            Ok(block
                .coefficients
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    if v == 0 {
                        // Never significant: zero, not half a step.
                        return A::default();
                    }
                    // The plane this coefficient's own interval bottoms out
                    // at, which is the block's lowest only when the passes
                    // ran all the way down for it.
                    let half = block.half_planes.get(i).copied().unwrap_or(0);
                    let (magnitude, half, e) = match ctx.roi {
                        None => (i64::from(v.unsigned_abs()), half, e),
                        Some(roi) => {
                            let r = maxshift(v.unsigned_abs(), half, align, roi, mb);
                            (r.magnitude, r.half, r.exponent + step)
                        }
                    };
                    if magnitude == 0 {
                        return A::default();
                    }
                    let m =
                        (2 * magnitude + (1i64 << half.min(62))) * scale * i64::from(v.signum());
                    let (m, e) = clamp_dyadic(m, e, bound, clamped);
                    A::dyadic(m, e)
                })
                .collect())
        }
    }
}

// --- synthesis on the pool (P-10.11) --------------------------------------
//
// HOR_SR lifts each row on its own and VER_SR each column, so within one
// resolution step the rows are independent of one another, and once the
// horizontal pass is done so are the columns. A synthesis cuts the rows into
// jobs of whole rows and then the columns into blocks of whole columns, each
// job a pre-sized slice of the plane that no other job touches, and hands
// them to the decode's executor (`docs/design/jpx-speed.md`, "Code-blocks and
// synthesis on P-15's pool"). Nothing a job computes reads what another
// writes, so the plane is the serial synthesis's at every thread count and
// however it is cut.

/// The samples a synthesis job lifts at the least: a pass over fewer is one
/// job, lifted on the caller, and a larger one is cut into jobs of about this
/// many — whole rows for the horizontal pass, and whole columns, in
/// multiples of [`STRIP`], for the vertical one.
const JOB_SAMPLES: usize = 1 << 15;

/// F.3.4's 2D synthesis of one resolution step over a plane's samples,
/// `width` to a row, on `executor`: HOR_SR over the columns `cols` of the
/// rows `rows`, each row's first sample at absolute index `i0.0`, then VER_SR
/// over the columns `out` of the same rows, each column's first sample at
/// absolute index `i0.1` — so the windowed synthesis lifts the sub-lines it
/// always has (`synthesise_2d`). The horizontal pass goes to the executor in
/// jobs of whole rows and the vertical one in blocks of whole columns, each
/// about [`JOB_SAMPLES`] samples ([`synthesise_split`]).
pub(crate) fn synthesise_on<A: Arith>(
    samples: &mut [A],
    width: usize,
    rows: Range<usize>,
    cols: Range<usize>,
    out: Range<usize>,
    i0: (u32, u32),
    executor: &dyn Executor,
) {
    let per_job = (
        JOB_SAMPLES.div_ceil(cols.len().max(1)),
        JOB_SAMPLES.div_ceil(rows.len().max(1)).div_ceil(STRIP) * STRIP,
    );
    synthesise_split(samples, width, (rows, cols, out), i0, per_job, executor);
}

/// [`synthesise_on`], cut as `per_job` says: `per_job.0` rows to a job of
/// the horizontal pass and `per_job.1` columns to a block of the vertical
/// one, the last of each taking what is left. The horizontal pass's jobs all
/// end before the vertical pass's begin, each job's rows behind a lock only
/// it takes.
pub(crate) fn synthesise_split<A: Arith>(
    samples: &mut [A],
    width: usize,
    (rows, cols, out): (Range<usize>, Range<usize>, Range<usize>),
    (xi0, yi0): (u32, u32),
    (per_row_job, per_column_job): (usize, usize),
    executor: &dyn Executor,
) {
    if width == 0 || rows.is_empty() {
        return;
    }
    // HOR_SR: each row's `cols`, whole rows to a job.
    let mut lines: Vec<&mut [A]> = samples
        .chunks_mut(width)
        .skip(rows.start)
        .take(rows.len())
        .filter_map(|row| row.get_mut(cols.clone()))
        .collect();
    share(
        executor,
        lines.chunks_mut(per_row_job.max(1)).collect(),
        &|job| {
            #[cfg(test)]
            count_lifted(job.len() as u64, 0);
            A::horizontal(job, xi0);
        },
    );
    // VER_SR: every row's `out`, cut into blocks of whole columns, a block
    // to a job.
    let per_column_job = per_column_job.max(1);
    let mut blocks: Vec<Vec<&mut [A]>> = (0..out.len().div_ceil(per_column_job))
        .map(|_| Vec::with_capacity(rows.len()))
        .collect();
    for row in samples.chunks_mut(width).skip(rows.start).take(rows.len()) {
        if let Some(row) = row.get_mut(out.clone()) {
            for (block, piece) in blocks.iter_mut().zip(row.chunks_mut(per_column_job)) {
                block.push(piece);
            }
        }
    }
    share(
        executor,
        blocks.iter_mut().map(Vec::as_mut_slice).collect(),
        &|job| {
            #[cfg(test)]
            count_lifted(0, job.first().map_or(0, |line| line.len() as u64));
            A::vertical(job, yi0);
        },
    );
}

/// `lift` over each of `jobs` on `executor`, each job's rows behind a lock
/// of its own that only its own job takes; a pass of one job is lifted on
/// the caller.
fn share<A: Send>(
    executor: &dyn Executor,
    mut jobs: Vec<&mut [&mut [A]]>,
    lift: &(dyn Fn(&mut [&mut [A]]) + Sync),
) {
    if jobs.len() <= 1 {
        for job in &mut jobs {
            lift(job);
        }
        return;
    }
    let slots: Vec<Mutex<&mut [&mut [A]]>> = jobs.into_iter().map(Mutex::new).collect();
    executor.run(slots.len(), &|k| {
        if let Some(slot) = slots.get(k) {
            let mut job = slot.lock().unwrap_or_else(PoisonError::into_inner);
            lift(&mut job);
        }
    });
}

#[cfg(test)]
thread_local! {
    /// What the synthesis jobs this thread has run lifted: the rows of the
    /// horizontal passes' jobs, and the columns of the vertical passes'.
    static LIFTED: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// Counts a job of `rows` rows of a horizontal pass, or of `columns`
/// columns of a vertical one.
#[cfg(test)]
fn count_lifted(rows: u64, columns: u64) {
    LIFTED.with(|lifted| {
        let (r, c) = lifted.get();
        lifted.set((r + rows, c + columns));
    });
}

/// The rows and the columns this thread's synthesis jobs have lifted so far.
#[cfg(test)]
pub(crate) fn lifted() -> (u64, u64) {
    LIFTED.with(std::cell::Cell::get)
}

// --- the ladder (F.3.3 and F.3.4) -----------------------------------------

/// F.3.4's 2D synthesis for one resolution step, over what the decode needs
/// of it: `read`, the samples it reads, and `out`, the samples that must come
/// out right, both on the resolution's grid, whose origin is `(x0, y0)`.
///
/// Rows first, then columns — F.3.4's HOR_SR followed by VER_SR. Every row
/// the column pass reads is lifted, along the columns `read` spans; then each
/// of `out`'s columns is lifted along the rows `read` spans, a whole row of
/// them at each lifting step, the rows and then the columns in jobs on
/// `executor` ([`synthesise_on`]). A sub-line is lifted with its first
/// sample's own absolute index as `i0`, so its parities are the whole
/// line's. A value within the filter's reach of a sub-line's end that is not
/// the resolution's own end comes out wrong — the symmetric extension
/// reflects at the wrong place — and is never read: `read` is `out` widened
/// by that reach, and a sample of `out` depends on nothing outside it
/// (`Needs::of`). With nothing windowed, `read` and `out` are the whole grid
/// and this is the whole-plane synthesis. Both rectangles lie inside the
/// grid by construction, and are held to the plane besides, so no sample
/// outside it is ever reached (ruling 1).
fn synthesise_2d<A: Arith>(
    plane: &mut Plane<A>,
    (x0, y0): (u32, u32),
    read: Rect,
    out: Rect,
    executor: &dyn Executor,
) {
    if read.is_empty() || out.is_empty() {
        return;
    }
    let (width, height) = (plane.width as usize, plane.height as usize);
    let span = |from: u32, to: u32, origin: u32, limit: usize| {
        let start = (from.saturating_sub(origin) as usize).min(limit);
        start..(to.saturating_sub(origin) as usize).clamp(start, limit)
    };
    let rows = span(read.y0, read.y1, y0, height);
    let cols = span(read.x0, read.x1, x0, width);
    let outs = span(out.x0, out.x1, x0, width);
    synthesise_on(
        &mut plane.samples,
        width,
        rows,
        cols,
        outs,
        (read.x0, read.y0),
        executor,
    );
}

// --- what a window needs (P-10.3) -----------------------------------------

/// A rectangle `[x0, x1) x [y0, y1)` of one grid, in that grid's absolute
/// coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

impl Rect {
    /// Whether it holds no sample.
    pub(crate) const fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    /// The samples both hold; empty where they share none.
    pub(crate) fn and(&self, other: &Rect) -> Rect {
        let r = Rect {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        if r.is_empty() {
            Rect::default()
        } else {
            r
        }
    }

    /// Whether the two share a sample.
    pub(crate) fn meets(&self, other: &Rect) -> bool {
        !self.and(other).is_empty()
    }

    /// Widened by `reach` on every side.
    fn widened(&self, reach: u32) -> Rect {
        Rect {
            x0: self.x0.saturating_sub(reach),
            y0: self.y0.saturating_sub(reach),
            x1: self.x1.saturating_add(reach),
            y1: self.y1.saturating_add(reach),
        }
    }
}

/// A resolution's own grid as a [`Rect`].
fn grid_of(resolution: &super::tier2::Resolution) -> Rect {
    Rect {
        x0: resolution.x0,
        y0: resolution.y0,
        x1: resolution.x1,
        y1: resolution.y1,
    }
}

/// How far F.3.8's synthesis of one level reaches: an output sample depends
/// on the interleaved inputs within this many samples of it. The 5/3's two
/// lifting steps reach one sample each and the 9/7's four do, and its
/// scaling none.
pub(crate) const fn reach(reversible: bool) -> u32 {
    if reversible {
        2
    } else {
        4
    }
}

/// What a decode needs of one tile-component, resolution by resolution from
/// 0 up to the top one it keeps (`docs/design/jpx-speed.md`, "A window").
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Needs {
    /// Each resolution's samples that must come out right: at the top, what
    /// the blit reads; below it, what the resolution above reads as its low
    /// band.
    out: Vec<Rect>,
    /// What each resolution's synthesis reads: `out` widened by the filter's
    /// reach and clamped to the resolution. Resolution 0 is not synthesised
    /// and reads its own `out`.
    read: Vec<Rect>,
    /// The coefficients each subband must supply, in the band's own
    /// coordinates (B-15), by `[resolution][band]` in tier-2's band order.
    bands: Vec<Vec<Rect>>,
}

impl Needs {
    /// Everything of the resolutions a decode dropping `discard` keeps:
    /// every grid and every band whole, which is the decode as it runs with
    /// no window.
    pub(crate) fn whole(tc: &TileComponent, discard: u8) -> Needs {
        let kept = kept(tc, discard);
        let out: Vec<Rect> = tc.resolutions.iter().take(kept).map(grid_of).collect();
        let bands = tc
            .resolutions
            .iter()
            .take(kept)
            .map(|resolution| {
                resolution
                    .bands
                    .iter()
                    .map(|band| Rect {
                        x0: band.x0,
                        y0: band.y0,
                        x1: band.x1,
                        y1: band.y1,
                    })
                    .collect()
            })
            .collect();
        Needs {
            read: out.clone(),
            out,
            bands,
        }
    }

    /// What `top`, a rectangle of the top kept resolution's grid, needs of
    /// every resolution and band below it.
    ///
    /// From the top down: a level's synthesis of `out` reads `out` widened by
    /// `reach` (the filter's, [`reach`]) and clamped to the resolution — a
    /// symmetric extension at the resolution's edge reflects within `reach`
    /// of that edge, inside the widened rectangle, so it needs nothing more.
    /// Of what it reads, F.3.3 puts low-pass sample `u` at `2u` and
    /// high-pass sample `u` at `2u + 1`, so the even positions of `[a, b)`
    /// are `[ceil(a / 2), ceil(b / 2))` of the resolution below, which is its
    /// `out`, and the odd ones are `[floor(a / 2), floor(b / 2))` of a high
    /// band. An empty `top` needs nothing at all.
    pub(crate) fn of(tc: &TileComponent, discard: u8, top: Rect, reach: u32) -> Needs {
        let kept = kept(tc, discard);
        let mut out = vec![Rect::default(); kept];
        let mut read = vec![Rect::default(); kept];
        let mut bands: Vec<Vec<Rect>> = vec![Vec::new(); kept];
        out[kept - 1] = top.and(&grid_of(&tc.resolutions[kept - 1]));
        for r in (1..kept).rev() {
            let resolution = &tc.resolutions[r];
            let wide = if out[r].is_empty() {
                Rect::default()
            } else {
                out[r].widened(reach).and(&grid_of(resolution))
            };
            read[r] = wide;
            let half = |high: bool, a: u32, b: u32| {
                if high {
                    (a / 2, b / 2)
                } else {
                    (a.div_ceil(2), b.div_ceil(2))
                }
            };
            bands[r] = resolution
                .bands
                .iter()
                .map(|band| {
                    if wide.is_empty() {
                        return Rect::default();
                    }
                    let (hx, hy) = match band.orientation {
                        Orientation::Ll => (false, false),
                        Orientation::Hl => (true, false),
                        Orientation::Lh => (false, true),
                        Orientation::Hh => (true, true),
                    };
                    let (x0, x1) = half(hx, wide.x0, wide.x1);
                    let (y0, y1) = half(hy, wide.y0, wide.y1);
                    Rect { x0, y0, x1, y1 }
                })
                .collect();
            out[r - 1] = if wide.is_empty() {
                Rect::default()
            } else {
                let (x0, x1) = half(false, wide.x0, wide.x1);
                let (y0, y1) = half(false, wide.y0, wide.y1);
                Rect { x0, y0, x1, y1 }.and(&grid_of(&tc.resolutions[r - 1]))
            };
        }
        read[0] = out[0];
        bands[0] = tc.resolutions[0].bands.iter().map(|_| out[0]).collect();
        Needs { out, read, bands }
    }

    /// The top kept resolution's samples that must come out right.
    pub(crate) fn top(&self) -> Rect {
        self.out.last().copied().unwrap_or_default()
    }

    /// Whether tier-1 must decode `block`, of band `band` at resolution
    /// `resolution`: whether it holds a coefficient the decode reads.
    pub(crate) fn wants(&self, resolution: usize, band: usize, block: &CodeBlock) -> bool {
        self.bands
            .get(resolution)
            .and_then(|bands| bands.get(band))
            .is_some_and(|rect| {
                rect.meets(&Rect {
                    x0: block.x0,
                    y0: block.y0,
                    x1: block.x1,
                    y1: block.y1,
                })
            })
    }
}

/// The resolutions a decode dropping `discard` keeps of `tc`: at least its
/// resolution 0.
fn kept(tc: &TileComponent, discard: u8) -> usize {
    tc.resolutions
        .len()
        .saturating_sub(usize::from(discard))
        .max(1)
}

/// Reconstruct one tile-component in `A`'s arithmetic: dequantise every
/// subband, then run the inverse wavelet up the resolution ladder, stopping
/// `discard` resolutions short of the top.
///
/// The plane that comes back is resolution `N_L - discard`'s, whose
/// rectangle is B.5's `ceil(tcx0 / 2^discard)` to `ceil(tcx1 / 2^discard)`
/// (B-14) — which is the resolution's own `x0..x1`, as tier-2 built it. The
/// resolutions above it are never dequantised or synthesised. `discard` is
/// already clamped to the fewest levels any tile-component has, and is
/// clamped here again to this one's, so it can never leave no resolution.
///
/// `needs` says which of each plane's samples must come out right
/// ([`Needs`]): only those are interleaved up from the resolution below and
/// synthesised, and of the plane that comes back only `needs.top()` is the
/// decode — the rest is whatever the window left there. `None` is
/// [`Needs::whole`], every sample.
///
/// `pub(crate)` because the test module instantiates it a third time, with an
/// `f64` arithmetic that performs F.3.8.2's steps in floating point. That is
/// the plan's gate 2, and it is only a gate on the *arithmetic* if both sides
/// walk the same ladder over the same coefficients.
pub(crate) fn ladder<A: Arith>(
    stream: &Codestream<'_>,
    tile: &Tile,
    component: usize,
    discard: u8,
    needs: Option<&Needs>,
    executor: &dyn Executor,
    clamped: &mut bool,
) -> Result<Plane<A>, Refusal> {
    let tc = tile
        .components
        .get(component)
        .ok_or(Refusal::Structure("a tile with no such component"))?;
    let whole;
    let needs = match needs {
        Some(needs) => needs,
        None => {
            whole = Needs::whole(tc, discard);
            &whole
        }
    };
    let precision = stream
        .siz
        .components
        .get(component)
        .ok_or(Refusal::Structure(
            "a component the SIZ marker does not declare",
        ))?
        .precision;
    // A.6.3's precedence is per tile-component, so it is resolved once here
    // rather than per subband or per coefficient.
    let roi = stream.roi_for(tile.index, component);

    // Start from the coarsest LL, which is resolution 0's only subband.
    let mut plane = Plane {
        x0: tc.x0,
        y0: tc.y0,
        width: 0,
        height: 0,
        samples: Vec::new(),
    };

    let kept = tc
        .resolutions
        .len()
        .saturating_sub(usize::from(discard))
        .max(1);
    for (r, resolution) in tc.resolutions.iter().enumerate().take(kept) {
        let width = resolution.x1.saturating_sub(resolution.x0);
        let height = resolution.y1.saturating_sub(resolution.y0);
        let mut next = Plane {
            x0: resolution.x0,
            y0: resolution.y0,
            width,
            height,
            samples: vec![A::default(); (width as usize) * (height as usize)],
        };

        if r == 0 {
            // Resolution 0 is the LL band alone, placed as it stands.
            for band in &resolution.bands {
                let ctx = BandContext {
                    stream,
                    tile: tile.index,
                    component,
                    band: 0,
                    precision,
                    roi,
                };
                write_band(&ctx, band, &mut next, (0, 0), false, clamped)?;
            }
        } else {
            // F.3.3's interleave places every subband by its **absolute**
            // position on this resolution's grid: LL's `(u, v)` at `(2u, 2v)`,
            // HL's at `(2u + 1, 2v)`, LH's at `(2u, 2v + 1)`, HH's at
            // `(2u + 1, 2v + 1)`. The plane starts at `(x0, y0)`, so a low
            // sample sits at an even index of it when `x0` is even and at an
            // odd one when `x0` is odd, a high sample the other way — the
            // parity `synthesise_2d` hands the synthesis as `i0`. An origin
            // of either parity is legal: an odd `XOsiz`, a tile or a
            // subsampled component starting at an odd sample, or the
            // rounding up of B-14 at a lower resolution.
            let (px, py) = (resolution.x0 % 2, resolution.y0 % 2);
            // Of the resolution below, the samples this one's synthesis
            // reads: `needs.out[r - 1]`, which is all of it unwindowed.
            let low = needs.out.get(r - 1).copied().unwrap_or_default();
            for v in low.y0..low.y1 {
                for u in low.x0..low.x1 {
                    let (x, y) = (u - plane.x0, v - plane.y0);
                    next.set(2 * x + px, 2 * y + py, plane.get(x, y));
                }
            }
            for (k, band) in resolution.bands.iter().enumerate() {
                let offsets = match band.orientation {
                    Orientation::Hl => (1 - px, py),
                    Orientation::Lh => (px, 1 - py),
                    Orientation::Hh => (1 - px, 1 - py),
                    Orientation::Ll => (px, py),
                };
                let ctx = BandContext {
                    stream,
                    tile: tile.index,
                    component,
                    band: 3 * (r - 1) + 1 + k,
                    precision,
                    roi,
                };
                write_band(&ctx, band, &mut next, offsets, true, clamped)?;
            }
            synthesise_2d(
                &mut next,
                (resolution.x0, resolution.y0),
                needs.read.get(r).copied().unwrap_or_default(),
                needs.out.get(r).copied().unwrap_or_default(),
                executor,
            );
        }
        plane = next;
    }

    Ok(plane)
}

/// Place one subband's dequantised coefficients into the plane.
fn write_band<A: Arith>(
    ctx: &BandContext<'_, '_>,
    band: &Subband,
    plane: &mut Plane<A>,
    (ox, oy): (u32, u32),
    interleaved: bool,
    clamped: &mut bool,
) -> Result<(), Refusal> {
    let bw = band.x1.saturating_sub(band.x0);
    for precinct in &band.precincts {
        for block in &precinct.blocks {
            if block.coefficients.is_empty() {
                continue;
            }
            let values = dequantise::<A>(ctx, block, clamped)?;
            let w = block.width();
            for (i, &v) in values.iter().enumerate() {
                let i = i as u32;
                if w == 0 {
                    break;
                }
                let (lx, ly) = (i % w, i / w);
                let bx = block.x0.saturating_sub(band.x0) + lx;
                let by = block.y0.saturating_sub(band.y0) + ly;
                if bx >= bw && bw != 0 {
                    continue;
                }
                if interleaved {
                    plane.set(2 * bx + ox, 2 * by + oy, v);
                } else {
                    plane.set(bx, by, v);
                }
            }
        }
    }
    Ok(())
}

/// Which of Annex F's two filters a tile-component was coded with.
///
/// A.6.1 pairs the transform with the quantisation style and Table A.28
/// permits only two combinations: the reversible 5/3 with no quantisation,
/// the irreversible 9/7 with a scalar one. The mismatch is refused rather
/// than resolved in favour of one of them, because either choice decodes --
/// exactly the plausible-picture failure this codec is dangerous for.
fn arithmetic(stream: &Codestream<'_>, tile: u16, component: usize) -> Result<bool, Refusal> {
    let reversible = stream.style_for(tile, component).reversible;
    let style = stream.quant_for(tile, component).style;
    match (reversible, style) {
        (true, QuantStyle::None) => Ok(true),
        (false, QuantStyle::Derived | QuantStyle::Expounded) => Ok(false),
        _ => Err(Refusal::Structure(
            "a wavelet transform and a quantisation style Table A.28 does not pair",
        )),
    }
}

/// Reconstruct one tile-component, choosing the arithmetic Annex F's two
/// filters need.
///
/// `clamped` records whether E.1's clamp ever fired, which the caller turns
/// into a warning: a stream whose declared step size asks for a magnitude the
/// format cannot hold has been altered to fit, and ruling 10 wants that
/// recorded rather than silently absorbed. Each level's synthesis runs its
/// rows and columns on `executor`.
pub(crate) fn reconstruct(
    stream: &Codestream<'_>,
    tile: &Tile,
    component: usize,
    discard: u8,
    needs: Option<&Needs>,
    executor: &dyn Executor,
    clamped: &mut bool,
) -> Result<Plane, Refusal> {
    if arithmetic(stream, tile.index, component)? {
        Ok(into_samples(ladder::<Exact>(
            stream, tile, component, discard, needs, executor, clamped,
        )?))
    } else {
        Ok(into_samples(ladder::<Fixed>(
            stream, tile, component, discard, needs, executor, clamped,
        )?))
    }
}

/// Parts `0..len`, each made by `make` with a clamp flag of its own,
/// concurrently on `executor` ([`super::map_in_turn`]), and joined in index
/// order as one loop making them in turn would have met them: each one's
/// clamp recorded up to the first refusal, which is the answer, and nothing
/// of what was made after it — so the planes, the refusal and E.1's warning
/// are the serial decode's whichever finished first.
fn apart<T: Send>(
    executor: &dyn Executor,
    len: usize,
    make: impl Fn(usize, &mut bool) -> Result<T, Refusal> + Sync,
    clamped: &mut bool,
) -> Result<Vec<T>, Refusal> {
    let make = |i: usize| {
        let mut own = false;
        let made = make(i, &mut own);
        (made, own)
    };
    let slots = super::map_in_turn(executor, len, make, |(made, _)| made.is_err());
    let mut parts = Vec::with_capacity(len);
    for (i, slot) in slots.into_iter().enumerate() {
        let (made, own) = slot.unwrap_or_else(|| make(i));
        *clamped |= own;
        parts.push(made?);
    }
    Ok(parts)
}

/// Whether tile `tile`'s component `component` is coded with the reversible
/// 5/3, refused as [`arithmetic`] refuses a transform Table A.28 does not
/// pair with its quantisation.
pub(crate) fn reversible(
    stream: &Codestream<'_>,
    tile: u16,
    component: usize,
) -> Result<bool, Refusal> {
    arithmetic(stream, tile, component)
}

/// The inverse-wavelet levels a decode dropping `discard` resolutions
/// synthesises for one tile, every component summed: each tile-component's
/// resolutions above its 0th that the ladder keeps.
pub(crate) fn levels_synthesised(tile: &Tile, discard: u8) -> u64 {
    tile.components
        .iter()
        .map(|component| {
            let kept = component
                .resolutions
                .len()
                .saturating_sub(usize::from(discard))
                .max(1);
            (kept - 1) as u64
        })
        .sum()
}

/// The first three components of one tile, reconstructed and passed through
/// G.2's inverse component transform **before** they are rounded to integers.
///
/// Rounding first would be a second rounding site on the pixel path for the
/// ICT's benefit alone, and the plan's error analysis has no term for it. The
/// transform therefore runs in the plane's own arithmetic, which is also what
/// `opj_decompress` does -- its irreversible path carries floats through the
/// MCT and rounds once, at the level shift.
fn transformed<A: Arith>(
    stream: &Codestream<'_>,
    tile: &Tile,
    discard: u8,
    needs: Option<&[Needs]>,
    executor: &dyn Executor,
    clamped: &mut bool,
) -> Result<Vec<Plane>, Refusal> {
    // The three in turn, each level's rows and columns on `executor`: the
    // transform joins them.
    let mut planes = Vec::with_capacity(3);
    for c in 0..3 {
        let need = needs.and_then(|needs| needs.get(c));
        planes.push(ladder::<A>(
            stream, tile, c, discard, need, executor, clamped,
        )?);
    }
    // G.2 over the samples the decode reads: one rectangle, since the three
    // planes share their grid, or all of them where the components' needs
    // part, which only a window over components of different grids could
    // make them do.
    let region = needs.and_then(|needs| {
        let top = needs.first()?.top();
        needs
            .iter()
            .take(3)
            .all(|need| need.top() == top)
            .then_some(top)
    });
    colour::inverse_mct(&mut planes, region)?;
    Ok(planes.into_iter().map(into_samples).collect())
}

/// Every component of one tile, with G.2's transform applied when the COD
/// asked for it.
///
/// This is a tile-level entry point rather than a component-level one because
/// the component transform is not a component's business: it reads three
/// planes at once, and a caller that reconstructed them one at a time would
/// have to hold them anyway and would be free to apply the transform in the
/// wrong place.
///
/// The components no transform joins are reconstructed [`apart`],
/// concurrently on `executor` and joined in index order; the three G.2 joins
/// are reconstructed in turn, each level's rows and columns on `executor`.
pub(crate) fn reconstruct_tile(
    stream: &Codestream<'_>,
    tile: &Tile,
    discard: u8,
    needs: Option<&[Needs]>,
    executor: &dyn Executor,
    clamped: &mut bool,
) -> Result<Vec<Plane>, Refusal> {
    let count = stream.siz.components.len();
    let need = |c: usize| needs.and_then(|needs| needs.get(c));
    // Components `from` to the last, each on its own.
    let rest = |from: usize, clamped: &mut bool| {
        apart(
            executor,
            count.saturating_sub(from),
            |k, own| {
                let c = from + k;
                reconstruct(stream, tile, c, discard, need(c), executor, own)
            },
            clamped,
        )
    };
    if !stream.cod_for(tile.index).mct {
        return rest(0, clamped);
    }
    if count < 3 {
        return Err(Refusal::Structure(
            "a multiple component transform on fewer than three components",
        ));
    }
    let reversible = arithmetic(stream, tile.index, 0)?;
    for c in 1..3 {
        if arithmetic(stream, tile.index, c)? != reversible {
            // A COC may give component 1 the 9/7 while component 0 keeps the
            // 5/3, and then G.2 has no answer: the RCT is exact integers and
            // the ICT is a float transform in fixed point, and there is no
            // pixel the two share.
            return Err(Refusal::Structure(
                "a multiple component transform over components with different wavelets",
            ));
        }
    }
    let mut planes = if reversible {
        transformed::<Exact>(stream, tile, discard, needs, executor, clamped)?
    } else {
        transformed::<Fixed>(stream, tile, discard, needs, executor, clamped)?
    };
    planes.extend(rest(3, clamped)?);
    Ok(planes)
}

/// The last rounding: one coefficient plane becomes one plane of integers.
pub(crate) fn into_samples<A: Arith>(plane: Plane<A>) -> Plane<i32> {
    Plane {
        x0: plane.x0,
        y0: plane.y0,
        width: plane.width,
        height: plane.height,
        samples: plane.samples.into_iter().map(A::sample).collect(),
    }
}

/// What reconstructing every component of `tile` would refuse, without a
/// plane: the refusals of [`reconstruct_tile`], in its order, for a tile a
/// window misses and so does not reconstruct (`docs/design/jpx-speed.md`, "A
/// window").
///
/// They are the codestream's statements about the tile — G.2's transform
/// over fewer than three components or over components of two wavelets or
/// two sizes, a wavelet Table A.28 does not pair with its quantisation, a
/// component SIZ does not declare — and E.1's step for every subband
/// [`dequantise`] would read one from: a subband of a kept resolution with a
/// code-block holding coefficients, which is one of some area with passes,
/// where the quantisation has steps or a region of interest asks for one. So
/// a window refuses for its tiles' structure exactly where the decode of the
/// whole image does.
pub(crate) fn check_tile(stream: &Codestream<'_>, tile: &Tile, discard: u8) -> Result<(), Refusal> {
    let count = stream.siz.components.len();
    if !stream.cod_for(tile.index).mct {
        for c in 0..count {
            arithmetic(stream, tile.index, c)?;
            check_ladder(stream, tile, c, discard)?;
        }
        return Ok(());
    }
    if count < 3 {
        return Err(Refusal::Structure(
            "a multiple component transform on fewer than three components",
        ));
    }
    let reversible = arithmetic(stream, tile.index, 0)?;
    for c in 1..3 {
        if arithmetic(stream, tile.index, c)? != reversible {
            return Err(Refusal::Structure(
                "a multiple component transform over components with different wavelets",
            ));
        }
    }
    // `transformed`'s three ladders, then `colour::inverse_mct`'s test of
    // their planes, which are each component's top kept resolution.
    let mut shapes = Vec::with_capacity(3);
    for c in 0..3 {
        shapes.push(check_ladder(stream, tile, c, discard)?);
    }
    if shapes.iter().any(|shape| *shape != shapes[0]) {
        return Err(Refusal::Structure(
            "a multiple component transform over components of different sizes",
        ));
    }
    for c in 3..count {
        arithmetic(stream, tile.index, c)?;
        check_ladder(stream, tile, c, discard)?;
    }
    Ok(())
}

/// What [`ladder`] would refuse for one tile-component, in its order, and
/// the size of the plane it would return: the top kept resolution's.
fn check_ladder(
    stream: &Codestream<'_>,
    tile: &Tile,
    component: usize,
    discard: u8,
) -> Result<(u32, u32), Refusal> {
    let tc = tile
        .components
        .get(component)
        .ok_or(Refusal::Structure("a tile with no such component"))?;
    stream
        .siz
        .components
        .get(component)
        .ok_or(Refusal::Structure(
            "a component the SIZ marker does not declare",
        ))?;
    let roi = stream.roi_for(tile.index, component);
    let quant = stream.quant_for(tile.index, component);
    // `dequantise` reads a step for a block with coefficients unless the
    // quantisation is none and no region of interest shifts it.
    let reads_a_step = !(matches!(quant.style, QuantStyle::None) && roi.is_none());
    let kept = tc
        .resolutions
        .len()
        .saturating_sub(usize::from(discard))
        .max(1);
    let mut shape = (0, 0);
    for (r, resolution) in tc.resolutions.iter().enumerate().take(kept) {
        shape = (
            resolution.x1.saturating_sub(resolution.x0),
            resolution.y1.saturating_sub(resolution.y0),
        );
        for (k, band) in resolution.bands.iter().enumerate() {
            let coded = band.precincts.iter().any(|precinct| {
                precinct
                    .blocks
                    .iter()
                    .any(|block| block.width() > 0 && block.height() > 0 && block.passes > 0)
            });
            if coded && reads_a_step {
                step_for(quant, if r == 0 { 0 } else { 3 * (r - 1) + 1 + k })?;
            }
        }
    }
    Ok(shape)
}

/// G.1's DC level shift, and the clamp to the component's precision, over
/// `region` of the plane's grid where a window names one, or the whole
/// plane.
pub(crate) fn level_shift_in(plane: &mut Plane, precision: u8, signed: bool, region: Option<Rect>) {
    let Some(region) = region else {
        level_shift(plane, precision, signed);
        return;
    };
    let shift = if signed {
        0
    } else {
        1i32 << (i32::from(precision) - 1)
    };
    let (lo, hi) = if signed {
        (
            -(1i32 << (i32::from(precision) - 1)),
            (1i32 << (i32::from(precision) - 1)) - 1,
        )
    } else {
        (0, (1i32 << i32::from(precision)) - 1)
    };
    let within = region.and(&Rect {
        x0: plane.x0,
        y0: plane.y0,
        x1: plane.x0.saturating_add(plane.width),
        y1: plane.y0.saturating_add(plane.height),
    });
    for y in within.y0..within.y1 {
        for x in within.x0..within.x1 {
            let at = ((y - plane.y0) as usize) * (plane.width as usize) + (x - plane.x0) as usize;
            plane.samples[at] = plane.samples[at].saturating_add(shift).clamp(lo, hi);
        }
    }
}

/// G.1's DC level shift, and the clamp to the component's precision.
pub(crate) fn level_shift(plane: &mut Plane, precision: u8, signed: bool) {
    let shift = if signed {
        0
    } else {
        1i32 << (i32::from(precision) - 1)
    };
    let (lo, hi) = if signed {
        (
            -(1i32 << (i32::from(precision) - 1)),
            (1i32 << (i32::from(precision) - 1)) - 1,
        )
    } else {
        (0, (1i32 << i32::from(precision)) - 1)
    };
    // Saturating, because a reversible coefficient is held to an `i32` and to
    // nothing narrower, and what a hostile stream puts there is out of range at
    // the end it is out of range at.
    for sample in &mut plane.samples {
        *sample = sample.saturating_add(shift).clamp(lo, hi);
    }
}

// --- the analysis (F.4) ---------------------------------------------------

/// The encoder's half of an arithmetic: Annex G's forward transform of a
/// pixel, F.4's one-dimensional decomposition of the lines of a plane, in
/// place, and what tier-1 codes of a coefficient.
///
/// The two passes run through the walks the synthesis lifts with
/// ([`step_line`], [`step_rows`]) and undo it: each lifting step takes away
/// exactly what the synthesis's adds, on the same operands, so the 5/3 is
/// inverted to the bit and the 9/7 to the roundings of its two scalings.
pub(crate) trait Analysis: Arith {
    /// F.4.3's VER_SD down every column of a plane's rows, the first of them
    /// at absolute index `i0` of each column.
    fn split_columns(rows: &mut [&mut [Self]], i0: u32);

    /// F.4.4's HOR_SD along each of a plane's rows, the first sample of each
    /// at absolute index `i0`.
    fn split_rows(rows: &mut [&mut [Self]], i0: u32);

    /// G.2.1's forward RCT or G.3.1's forward ICT over one pixel's three
    /// level-shifted samples: what [`Arith::inverse_mct`] undoes.
    fn forward_mct(i0: Self, i1: Self, i2: Self) -> (Self, Self, Self);

    /// The integer a coefficient is coded as: itself, or its index in steps of
    /// its sub-band's ([`quantiser`]), for a component of `precision` bits.
    fn indexer(precision: u8, step: (u8, u16)) -> impl Fn(Self) -> i32;
}

impl Analysis for Exact {
    fn split_columns(rows: &mut [&mut [Self]], i0: u32) {
        if rows.len() < 2 {
            for line in rows.iter_mut() {
                lone(line, i0, |Exact(v)| Exact(2 * v));
            }
            return;
        }
        let (low, high) = parities(i0);
        step_rows(rows, high, split_high_53);
        step_rows(rows, low, split_low_53);
    }

    fn split_rows(rows: &mut [&mut [Self]], i0: u32) {
        let (low, high) = parities(i0);
        for line in rows.iter_mut() {
            let line: &mut [Self] = line;
            if line.len() < 2 {
                // F.4.6: a lone sample at an odd index is doubled, which is
                // what F.3.6 halves.
                lone(line, i0, |Exact(v)| Exact(2 * v));
                continue;
            }
            step_line(line, high, split_high_53);
            step_line(line, low, split_low_53);
        }
    }

    fn forward_mct(i0: Self, i1: Self, i2: Self) -> (Self, Self, Self) {
        let (y0, y1, y2) = colour::forward_rct(i64::from(i0.0), i64::from(i1.0), i64::from(i2.0));
        // Seventeen bits of a sixteen-bit source.
        (Exact(y0 as i32), Exact(y1 as i32), Exact(y2 as i32))
    }

    fn indexer(_precision: u8, _step: (u8, u16)) -> impl Fn(Self) -> i32 {
        Exact::sample
    }
}

impl Analysis for Fixed {
    fn split_columns(rows: &mut [&mut [Self]], i0: u32) {
        if rows.len() < 2 {
            // Columns of one sample each, which stay as they are, as
            // [`lift_97`] says of the way back.
            return;
        }
        let (low, high) = parities(i0);
        step_rows(rows, high, unlift(ALPHA));
        step_rows(rows, low, unlift(BETA));
        step_rows(rows, high, unlift(-GAMMA));
        step_rows(rows, low, unlift(-DELTA));
        for (j, line) in rows.iter_mut().enumerate() {
            let c = if j % 2 == low { TWO_OVER_K } else { K };
            for v in line.iter_mut() {
                *v = halved_product(*v, c);
            }
        }
    }

    fn split_rows(rows: &mut [&mut [Self]], i0: u32) {
        let (low, high) = parities(i0);
        for line in rows.iter_mut() {
            let line: &mut [Self] = line;
            if line.len() < 2 {
                continue;
            }
            step_line(line, high, unlift(ALPHA));
            step_line(line, low, unlift(BETA));
            step_line(line, high, unlift(-GAMMA));
            step_line(line, low, unlift(-DELTA));
            for v in line.iter_mut().skip(low).step_by(2) {
                *v = halved_product(*v, TWO_OVER_K);
            }
            for v in line.iter_mut().skip(high).step_by(2) {
                *v = halved_product(*v, K);
            }
        }
    }

    fn forward_mct(i0: Self, i1: Self, i2: Self) -> (Self, Self, Self) {
        let (y0, y1, y2) = colour::forward_ict(i64::from(i0.0), i64::from(i1.0), i64::from(i2.0));
        (plane_entry(y0), plane_entry(y1), plane_entry(y2))
    }

    fn indexer(precision: u8, step: (u8, u16)) -> impl Fn(Self) -> i32 {
        quantiser(precision, step)
    }
}

/// (F-9), a high-pass sample from its two neighbours, which are samples of
/// the signal: `x - floor((a + b) / 2)`, what [`high_53`] adds.
fn split_high_53(Exact(x): Exact, Exact(a): Exact, Exact(b): Exact) -> Exact {
    Exact(x - (a + b).div_euclid(2))
}

/// (F-10), a low-pass sample from the two high-pass samples the first step
/// wrote: `x + floor((a + b + 2) / 4)`, what [`low_53`] takes away.
fn split_low_53(Exact(x): Exact, Exact(a): Exact, Exact(b): Exact) -> Exact {
    Exact(x + (a + b + 2).div_euclid(4))
}

/// One of (F-11)'s four lifting steps, with the constant [`lift_97`] adds
/// that step's product with, so what the synthesis adds is what is taken
/// away here, rounding and all.
fn unlift(c: i64) -> impl Fn(Fixed, Fixed, Fixed) -> Fixed {
    move |Fixed(x), Fixed(a), Fixed(b)| {
        plane_entry(i64::from(x) - mul_q24(i64::from(a) + i64::from(b), c))
    }
}

/// (F-11)'s last two steps in the plane's scale: `v * c / 2`, rounded half
/// up.
///
/// The standard scales a high-pass sample by `K` and a low-pass one by `1/K`.
/// This plane holds a high-pass coefficient without its band's gain of two
/// ([`K`]), so its scaling is `K / 2`, and `1/K` is half of the synthesis's
/// `2/K`: both ways the constants are the two the synthesis scales with, one
/// bit further down.
fn halved_product(Fixed(v): Fixed, c: i64) -> Fixed {
    let p = i64::from(v) * c;
    debug_assert!(p.abs() <= MAX_PRODUCT, "the scaling formed {p}");
    plane_entry((p + (1 << QC)) >> (QC + 1))
}

/// An intermediate of the analysis back in the plane's `i32`, which this
/// module's header proves it fits for the samples an encoder takes.
fn plane_entry(v: i64) -> Fixed {
    debug_assert!(
        i32::try_from(v).is_ok(),
        "an analysis intermediate of {v} left the plane's i32"
    );
    Fixed(v as i32)
}

/// One sub-band of a decomposed tile-component: its coefficients on the
/// rectangle (B-15) gives it.
pub(crate) struct Band<T> {
    pub(crate) orientation: Orientation,
    /// `n_b` of (B-15): the decomposition level the band is from, 1 for the
    /// highest resolution's three. The LL band's is the number of levels.
    pub(crate) level: u8,
    pub(crate) plane: Plane<T>,
}

/// F.4.1's FDWT: `levels` decompositions of a tile-component's samples, each
/// taking the last one's LL apart, as sub-bands in F.3.1's order — the LL,
/// then HL, LH and HH of each level from the lowest resolution up, which is
/// the order a QCD marker's steps and the resolutions' bands come in.
pub(crate) fn analyse<A: Analysis>(samples: Plane<A>, levels: u8) -> Vec<Band<A>> {
    let mut low = samples;
    let mut from_the_top = Vec::with_capacity(usize::from(levels));
    for level in 1..=levels {
        let [ll, hl, lh, hh] = split_2d(low);
        from_the_top.push([
            (Orientation::Hl, level, hl),
            (Orientation::Lh, level, lh),
            (Orientation::Hh, level, hh),
        ]);
        low = ll;
    }
    core::iter::once((Orientation::Ll, levels, low))
        .chain(from_the_top.into_iter().rev().flatten())
        .map(|(orientation, level, plane)| Band {
            orientation,
            level,
            plane,
        })
        .collect()
}

/// F.4.2's 2D_SD: VER_SD, HOR_SD and 2D_DEINTERLEAVE, the columns first.
///
/// The order is the standard's and it is not free. Annex F's synthesis runs
/// the rows first and the columns after, and the 5/3's floors do not commute,
/// so an analysis in the other order would still give a plausible
/// decomposition and lose the one property the reversible path has.
///
/// 2D_DEINTERLEAVE takes a sample's band from the parity of its **absolute**
/// position, a low-pass one at an even index and a high-pass one at an odd
/// one, so a tile that starts at an odd coordinate starts on a high-pass
/// sample.
fn split_2d<A: Analysis>(mut plane: Plane<A>) -> [Plane<A>; 4] {
    let across = plane.width as usize;
    if !plane.samples.is_empty() {
        let mut rows: Vec<&mut [A]> = plane.samples.chunks_mut(across).collect();
        A::split_columns(&mut rows, plane.y0);
        A::split_rows(&mut rows, plane.x0);
    }
    let plane = &plane;
    [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(high_x, high_y)| {
        let (x0, width, first_x) = halved(plane.x0, plane.width, high_x);
        let (y0, height, first_y) = halved(plane.y0, plane.height, high_y);
        let mut samples = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height as usize {
            let start = (first_y + 2 * y) * across;
            let row = plane.samples.get(start..start + across).unwrap_or_default();
            samples.extend(row.iter().skip(first_x).step_by(2));
        }
        Plane {
            x0,
            y0,
            width,
            height,
            samples,
        }
    })
}

/// (B-15) one level down along one axis: of the samples from absolute index
/// `from` on, `count` of them, the ones of the band whose offset is `high` (0
/// for a low-pass band, 1 for a high-pass one) — the first's index in the
/// band's own coordinates, how many there are, and where in the line the first
/// sits.
fn halved(from: u32, count: u32, high: u32) -> (u32, u32, usize) {
    let to = from + count;
    let (start, end) = if high == 0 {
        (from.div_ceil(2), to.div_ceil(2))
    } else {
        (from / 2, to / 2)
    };
    (start, end - start, ((from ^ high) & 1) as usize)
}

/// E.2's scalar quantiser for one sub-band of the 9/7: (E-9),
/// `sign(a) * floor(|a| / step)`, for a component of `precision` bits and the
/// band's exponent and mantissa.
///
/// (E-3) makes the step `2^(Rb - exponent) * (1 + mantissa / 2^11)`, and (E-4)
/// puts the band's gain in `Rb`. A plane entry is a coefficient without that
/// gain ([`K`]) in units of 2^-12, so against it the step is without the gain
/// too, and is `(2048 + mantissa) * 2^(precision - exponent + 1)`: whole, or
/// the entry is shifted up until it is. So the division is one of integers and
/// its floor is the quantiser's.
///
/// An index is under `2^exponent`: an entry is at most `1.906 * 2^(precision +
/// 11)` (this module's header), which an exponent of 31 takes to 2^42 shifted
/// up and to `1.906 * 2^30` divided, inside an `i32`.
pub(crate) fn quantiser(precision: u8, (exponent, mantissa): (u8, u16)) -> impl Fn(Fixed) -> i32 {
    let shift = i32::from(precision) - i32::from(exponent) + 1;
    let scale = 2048 + u64::from(mantissa);
    let (up, step) = if shift < 0 {
        (shift.unsigned_abs(), scale)
    } else {
        (0, scale << shift)
    };
    move |Fixed(v)| ((u64::from(v.unsigned_abs()) << up) / step) as i32 * v.signum()
}

/// (G-1): G.1.1's forward DC level shift, half the range off every sample of
/// an unsigned component. A signed one is already centred and is left alone.
pub(crate) fn forward_level_shift(plane: &mut Plane, precision: u8, signed: bool) {
    if signed {
        return;
    }
    let half = 1i32 << (i32::from(precision) - 1);
    for sample in &mut plane.samples {
        *sample -= half;
    }
}

/// Samples in the arithmetic their transform runs in: what [`into_samples`]
/// undoes.
pub(crate) fn from_samples<A: Arith>(plane: &Plane) -> Plane<A> {
    Plane {
        x0: plane.x0,
        y0: plane.y0,
        width: plane.width,
        height: plane.height,
        samples: plane
            .samples
            .iter()
            .map(|&v| A::dyadic(i64::from(v), 0))
            .collect(),
    }
}
