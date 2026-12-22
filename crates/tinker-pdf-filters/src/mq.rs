//! The MQ arithmetic decoder (ITU-T T.88 Annex E).
//!
//! A binary adaptive arithmetic coder. It carries no notion of what it is
//! coding: a caller supplies a *context* — one adaptive probability state —
//! per decision, and gets one bit back. Everything that makes a decision
//! predictable lives in how the caller chooses the context, which is why the
//! same coder serves JBIG2's generic regions (T.88 6.2) and JPEG 2000's
//! code-block coder (T.800 Annex D), per gap 18a.
//!
//! The two codecs differ in two places. One is where a context starts: T.88
//! E.3.6 starts all of them at zero and T.800 Table D.7 fixes three, which is
//! what [`MqContexts::set_state`] is for. The other is how a coded segment
//! ends: [`encoder::MqEncoder`] has an ending for each.
//!
//! **This is a module of its own from the first commit, deliberately.** T.88
//! Annex E and T.800 Annex C are the same coder with different prose around
//! them, and the two consumers would otherwise each grow a copy. The
//! consequence is the test at the bottom: Annex H.2's published test sequence
//! is a **permanent** fixture rather than scaffolding, because a change made
//! for one codec that silently altered the other is exactly the failure a
//! shared module invites.
//!
//! # Which formulation
//!
//! T.88 states the decoder twice — Annex E in terms of the C register whole,
//! and Annex G in "software conventions" with C inverted. This follows Annex
//! E: `C` is a 32-bit register whose top sixteen bits are the `Chigh` the
//! figures compare against `Qe`, so the code reads next to E.3.2's flowcharts
//! rather than next to a transformation of them.
//!
//! # Bounded on any input
//!
//! Ruling 1. There is no input this can panic on and none it can loop on:
//! reading past the end of the data yields `0xFF`, which is what the marker
//! convention of E.3.4 asks for and what makes `BYTEIN` stop advancing; the
//! renormalisation shifts a register that is provably non-zero by its leading
//! zeros, at most fifteen of them, and stops after sixteen even were it zero.
//!
//! # In registers
//!
//! E.3's registers are a value the decoder holds, and a caller about to make
//! a run of decisions — a JPEG 2000 coding pass, a JBIG2 row — takes them
//! into locals for the run and writes them back once (`MqDecoder::run`).
//! RENORMD shifts by a leading-zero count, as many bits at a step as the byte
//! being read has left, so it runs `BYTEIN` exactly where E.3.3's
//! bit-at-a-time flowchart runs it and takes at most one step more than the
//! bytes it reads. E.3's flowcharts themselves, register for register, stay in the
//! tests as the reference the register form is held to decision for
//! decision.

/// One row of T.88 Table E.1: the LPS probability estimate, where the state
/// moves on each renormalisation, and whether the sense of the MPS flips.
#[derive(Clone, Copy)]
struct QeRow {
    qe: u16,
    nmps: u8,
    nlps: u8,
    switch: bool,
}

const fn row(qe: u16, nmps: u8, nlps: u8, switch: bool) -> QeRow {
    QeRow {
        qe,
        nmps,
        nlps,
        switch,
    }
}

/// T.88 Table E.1 — the 47-row Qe table, verbatim.
///
/// The table is the coder. An index off by one row anywhere in it produces a
/// decoder that decodes the first few decisions correctly and then diverges,
/// which looks like a corrupt file rather than like a wrong table; the Annex
/// H.2 test below is what distinguishes the two.
const QE: [QeRow; 47] = [
    row(0x5601, 1, 1, true),
    row(0x3401, 2, 6, false),
    row(0x1801, 3, 9, false),
    row(0x0AC1, 4, 12, false),
    row(0x0521, 5, 29, false),
    row(0x0221, 38, 33, false),
    row(0x5601, 7, 6, true),
    row(0x5401, 8, 14, false),
    row(0x4801, 9, 14, false),
    row(0x3801, 10, 14, false),
    row(0x3001, 11, 17, false),
    row(0x2401, 12, 18, false),
    row(0x1C01, 13, 20, false),
    row(0x1601, 29, 21, false),
    row(0x5601, 15, 14, true),
    row(0x5401, 16, 14, false),
    row(0x5101, 17, 15, false),
    row(0x4801, 18, 16, false),
    row(0x3801, 19, 17, false),
    row(0x3401, 20, 18, false),
    row(0x3001, 21, 19, false),
    row(0x2801, 22, 19, false),
    row(0x2401, 23, 20, false),
    row(0x2201, 24, 21, false),
    row(0x1C01, 25, 22, false),
    row(0x1801, 26, 23, false),
    row(0x1601, 27, 24, false),
    row(0x1401, 28, 25, false),
    row(0x1201, 29, 26, false),
    row(0x1101, 30, 27, false),
    row(0x0AC1, 31, 28, false),
    row(0x09C1, 32, 29, false),
    row(0x08A1, 33, 30, false),
    row(0x0521, 34, 31, false),
    row(0x0441, 35, 32, false),
    row(0x02A1, 36, 33, false),
    row(0x0221, 37, 34, false),
    row(0x0141, 38, 35, false),
    row(0x0111, 39, 36, false),
    row(0x0085, 40, 37, false),
    row(0x0049, 41, 38, false),
    row(0x0025, 42, 39, false),
    row(0x0015, 43, 40, false),
    row(0x0009, 44, 41, false),
    row(0x0005, 45, 42, false),
    row(0x0001, 45, 43, false),
    row(0x5601, 46, 46, false),
];

/// Table E.1's `Qe` column, for `qm.rs`'s assertion that T.81 Table D.3 shares
/// no value with it.
///
/// That claim is the reason the two coders are two modules, and a claim of
/// that weight is worth being a test rather than a sentence in a header — so
/// the table is readable from inside the crate at test time and nowhere else.
#[cfg(test)]
pub(crate) fn table_e_1_qe_values() -> Vec<u16> {
    QE.iter().map(|r| r.qe).collect()
}

/// One adaptive probability state: a row of [`QE`] and the current sense of
/// the more probable symbol.
///
/// T.88 E.3.6 initialises every context to index 0 with MPS 0, which is what
/// [`Default`] gives — and it is what makes the *numbering* of contexts a free
/// choice for a caller as long as it is a bijection, since all states start
/// identical. The one place that stops being true is a pseudo-context whose
/// value the standard fixes (T.88 6.2.5.7's TPGDON), because there the
/// encoder and decoder have to agree on which slot a decision shares with
/// which neighbourhood.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MqContext {
    /// Row of T.88 Table E.1. Always below 47: every write comes from the
    /// table's own NMPS/NLPS columns.
    index: u8,
    /// The more probable symbol, 0 or 1.
    mps: u8,
}

/// An array of adaptive contexts, all starting at T.88 E.3.6's initial state
/// unless [`MqContexts::set_state`] says otherwise.
///
/// JBIG2's generic-region templates index this by a value formed from the
/// pixels around the one being decoded, so its length is `1 << (template
/// bits)` — 65 536 at most. JPEG 2000 uses nineteen (T.800 Table D.7).
#[derive(Clone, Debug)]
pub struct MqContexts {
    states: Vec<MqContext>,
    /// The contexts [`MqContexts::set_state`] fixed, and what it fixed them
    /// to. Sparse rather than a second full array: JPEG 2000 sets three of
    /// nineteen and JBIG2 sets none of 65 536, so a parallel `Vec` would
    /// double the 64 KB that [`MqContexts::reset`] exists to avoid
    /// reallocating.
    initial: Vec<(usize, MqContext)>,
}

impl MqContexts {
    /// `len` contexts, each in the initial state.
    #[must_use]
    pub fn new(len: usize) -> MqContexts {
        MqContexts {
            states: vec![MqContext::default(); len],
            initial: Vec::new(),
        }
    }

    /// Number of contexts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Whether there are no contexts at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// One context's starting state, and its state right now (T.800 Table
    /// D.7).
    ///
    /// **T.88 E.3.6 starts every context at index 0 with MPS 0, and T.800
    /// does not.** That difference is the whole reason this method exists.
    /// JBIG2 can number its contexts however it likes precisely because all
    /// of them start identical — any bijection of the numbering is invisible
    /// to encoder and decoder alike. JPEG 2000 fixes three: the
    /// all-insignificant zero-coding context starts at state 4, the
    /// run-length context at 3, and UNIFORM at 46. A JPEG 2000 decoder that
    /// starts those three at zero decodes a *plausible* code-block rather
    /// than failing, which is the failure mode this whole codec is dangerous
    /// for.
    ///
    /// `state` is a row of Table E.1 and is refused above 46; `mps` is
    /// refused above 1, and an `index` past the end is refused too. A refusal
    /// is inert — the array is untouched and nothing panics (ruling 1) —
    /// because every one of the three is a caller error rather than a data
    /// condition, exactly like [`MqDecoder::decode_at`]'s out-of-range index.
    ///
    /// The state survives [`MqContexts::reset`]. That is not a convenience:
    /// a code-block after the first would otherwise decode against T.88's
    /// initial probabilities instead of T.800's.
    pub fn set_state(&mut self, index: usize, state: u8, mps: u8) {
        if index >= self.states.len() || state as usize >= QE.len() || mps > 1 {
            return;
        }
        let cx = MqContext { index: state, mps };
        self.states[index] = cx;
        match self.initial.iter_mut().find(|(at, _)| *at == index) {
            // Replaced rather than appended: a caller that configures its
            // contexts inside a per-code-block loop would otherwise grow this
            // without bound, which is a leak dressed as a last-one-wins rule.
            Some(slot) => slot.1 = cx,
            None => self.initial.push((index, cx)),
        }
    }

    /// One context's current `(state, mps)`, or `None` past the end.
    ///
    /// The fields are private because nothing outside the coder may write
    /// them, but T.800 Table D.7 is asserted from another module and a table
    /// that can only be checked through a round-trip is a table that is not
    /// checked (gap 17's finding).
    #[must_use]
    pub fn state(&self, index: usize) -> Option<(u8, u8)> {
        self.states.get(index).map(|cx| (cx.index, cx.mps))
    }

    /// Returns every context to its starting state.
    ///
    /// T.88 6.2.5.7 resets a region's contexts between regions unless the
    /// segment says to retain them, and T.800 D.2 resets them at the start of
    /// every code-block that does not retain them. So this is the reset
    /// rather than a fresh allocation: the array is up to 64 KB and a page
    /// may hold many regions.
    ///
    /// "Starting state" means whatever [`MqContexts::set_state`] fixed, and
    /// T.88 E.3.6's zero everywhere else. A caller that set nothing — every
    /// JBIG2 caller — gets exactly the old behaviour.
    pub fn reset(&mut self) {
        for state in &mut self.states {
            *state = MqContext::default();
        }
        for &(at, cx) in &self.initial {
            // `set_state` refused an out-of-range index, so this cannot miss;
            // it is written to be inert rather than indexing if it ever did.
            if let Some(slot) = self.states.get_mut(at) {
                *slot = cx;
            }
        }
    }
}

/// The MQ decoder over one span of bytes (T.88 E.3).
///
/// Its registers are a value, `Registers`, so that a caller about to make a
/// run of decisions — a JPEG 2000 coding pass, a JBIG2 row — takes them into
/// locals for the run (`MqDecoder::run`) and writes them back once, rather
/// than reading and writing them through the decoder at every decision.
/// [`MqDecoder::decode`] and [`MqDecoder::decode_at`] decide on them where
/// they are, a decision at a time, by the same code.
pub struct MqDecoder<'a> {
    data: &'a [u8],
    registers: Registers,
}

/// E.3's registers, with the decisions counted beside them.
#[derive(Clone, Copy, Debug)]
struct Registers {
    /// `BP` in E.3: the byte the coder is reading. At most the data's length:
    /// it moves only past a byte that is not a marker's first, and past the
    /// end every byte reads as a marker's.
    bp: usize,
    /// `C`, whole. `C >> 16` is the figures' `Chigh`.
    c: u32,
    /// `A`, the interval.
    a: u32,
    /// `CT`, the count of bits left in the current byte: 0 to 8.
    ct: u32,
    /// Decisions made since [`MqDecoder::take_decisions`] last emptied it.
    ///
    /// Not a register of the coder: E.3 has no such count, and nothing in
    /// [`Registers::decide`] reads it. It is here because an adaptive coder's
    /// decisions per byte are not bounded by anything a caller can see — a
    /// context that has walked to Table E.1's smallest `Qe` spends about one
    /// bit per 32 768 decisions, and past a marker it spends no data at all —
    /// so a caller that has to bound its own work has to count decisions
    /// rather than bytes. See `MAX_JBIG2_WORK_MULTIPLE`.
    decisions: u64,
    /// What the renormalisations did, for
    /// `a_renormalisation_shifts_once_per_byte_it_reads`.
    #[cfg(test)]
    renorms: RenormTally,
}

/// The renormalisations a decoder made, counted: how many, the shift steps
/// and the `BYTEIN`s they took, and the most steps any one took beyond its
/// `BYTEIN`s.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RenormTally {
    pub(crate) renorms: u64,
    pub(crate) steps: u64,
    pub(crate) byte_ins: u64,
    /// The bits shifted, which E.3.3's flowchart shifts one at a time.
    pub(crate) bits: u64,
    pub(crate) most_steps_beyond_byte_ins: u32,
}

/// The byte at `at`, or `0xFF` past the end.
///
/// E.3.4 treats `0xFF` followed by a value above `0x8F` as a marker and feeds
/// 1-bits forever without consuming anything. Reading the end of the data as
/// `0xFF` puts a truncated stream on exactly that path, so it terminates
/// instead of running off the buffer — which is the whole of this decoder's
/// truncation policy.
fn byte_at(data: &[u8], at: usize) -> u8 {
    data.get(at).copied().unwrap_or(0xFF)
}

impl Registers {
    /// `BYTEIN` (T.88 E.3.4).
    #[inline]
    fn byte_in(&mut self, data: &[u8]) {
        if byte_at(data, self.bp) == 0xFF {
            if byte_at(data, self.bp + 1) > 0x8F {
                // A marker. The coder feeds 1-bits and never moves past it.
                self.c = self.c.wrapping_add(0xFF00);
                self.ct = 8;
            } else {
                self.bp += 1;
                self.c = self.c.wrapping_add(u32::from(byte_at(data, self.bp)) << 9);
                self.ct = 7;
            }
        } else {
            self.bp += 1;
            self.c = self.c.wrapping_add(u32::from(byte_at(data, self.bp)) << 8);
            self.ct = 8;
        }
    }

    /// `RENORMD` (T.88 E.3.3), a step for each byte it reads rather than a
    /// turn for each bit.
    ///
    /// E.3.3 shifts `A` and `C` left a bit at a time until `A`'s bit 15 is
    /// set, running `BYTEIN` before a shift whenever `CT` has run out. `A` is
    /// below `0x8000` and above zero here — it is either `A - Qe` with
    /// `A >= 0x8000` and `Qe <= 0x5601`, or `Qe` itself, which is at least 1 —
    /// so the shifts it takes are its leading zeros below bit 16, one to
    /// fifteen, and a step shifts as many of them as `CT` has bits left, so
    /// `BYTEIN` runs exactly where the bit-at-a-time loop runs it and each
    /// step after the first follows one. The count also ends the loop where
    /// `A` were zero, which cannot happen, after sixteen shifts: an
    /// unreachable state must still not hang (ruling 1).
    #[inline]
    fn renorm(&mut self, data: &[u8]) {
        let mut shifts = self.a.leading_zeros().saturating_sub(16);
        #[cfg(test)]
        let mut tally = (0u32, 0u32, shifts);
        loop {
            if self.ct == 0 {
                self.byte_in(data);
                #[cfg(test)]
                {
                    tally.1 += 1;
                }
            }
            let step = shifts.min(self.ct);
            self.a <<= step;
            self.c <<= step;
            self.ct -= step;
            shifts -= step;
            #[cfg(test)]
            {
                tally.0 += 1;
            }
            if shifts == 0 {
                break;
            }
        }
        #[cfg(test)]
        {
            let (steps, byte_ins, bits) = tally;
            let r = &mut self.renorms;
            r.renorms += 1;
            r.steps += u64::from(steps);
            r.byte_ins += u64::from(byte_ins);
            r.bits += u64::from(bits);
            r.most_steps_beyond_byte_ins = r
                .most_steps_beyond_byte_ins
                .max(steps.saturating_sub(byte_ins));
        }
    }

    /// `DECODE` (T.88 E.3.2): one decision against one context.
    #[inline(always)]
    fn decide(&mut self, data: &[u8], cx: &mut MqContext) -> u8 {
        self.decisions = self.decisions.saturating_add(1);
        // `index` is only ever written from the table's own NMPS/NLPS
        // columns, so this cannot miss; a corrupt state would decode as the
        // last row rather than panic.
        let Some(&QeRow {
            qe,
            nmps,
            nlps,
            switch,
        }) = QE.get(cx.index as usize)
        else {
            return cx.mps;
        };
        let qe = u32::from(qe);

        self.a = self.a.wrapping_sub(qe);
        if (self.c >> 16) < qe {
            // LPS_EXCHANGE (E.3.3). The interval collapses to Qe either way;
            // which symbol that is depends on whether the sub-interval left
            // for the MPS ended up the smaller of the two.
            let d = if self.a < qe {
                cx.index = nmps;
                cx.mps
            } else {
                let d = 1 - cx.mps;
                if switch {
                    cx.mps = d;
                }
                cx.index = nlps;
                d
            };
            self.a = qe;
            self.renorm(data);
            d
        } else {
            self.c -= qe << 16;
            if self.a & 0x8000 != 0 {
                return cx.mps;
            }
            // MPS_EXCHANGE (E.3.3).
            let d = if self.a < qe {
                let d = 1 - cx.mps;
                if switch {
                    cx.mps = d;
                }
                cx.index = nlps;
                d
            } else {
                cx.index = nmps;
                cx.mps
            };
            self.renorm(data);
            d
        }
    }

    /// One decision against `contexts[index]`, or against a context in the
    /// initial state for an index past the end, which then adapts nothing.
    #[inline(always)]
    fn decide_at(&mut self, data: &[u8], contexts: &mut MqContexts, index: usize) -> u8 {
        let mut scratch = MqContext::default();
        let cx = contexts.states.get_mut(index).unwrap_or(&mut scratch);
        self.decide(data, cx)
    }
}

impl<'a> MqDecoder<'a> {
    /// `INITDEC` (T.88 E.3.5).
    #[must_use]
    pub fn new(data: &'a [u8]) -> MqDecoder<'a> {
        let mut registers = Registers {
            bp: 0,
            c: u32::from(byte_at(data, 0)) << 16,
            a: 0,
            ct: 0,
            decisions: 0,
            #[cfg(test)]
            renorms: RenormTally::default(),
        };
        registers.byte_in(data);
        registers.c <<= 7;
        // `BYTEIN` left seven or eight.
        registers.ct -= 7;
        registers.a = 0x8000;
        MqDecoder { data, registers }
    }

    /// How far into the data the coder has read.
    ///
    /// A segment can hold a region's coded data followed by more segments, so
    /// a caller that has to carry on parsing needs this. It saturates at the
    /// end of the data, because past the end the coder stops advancing.
    #[must_use]
    pub fn position(&self) -> usize {
        self.registers.bp.min(self.data.len())
    }

    /// How many decisions this coder has made since the last call, and starts
    /// counting again from zero.
    ///
    /// Emptied rather than read so that a coder shared between two loops — a
    /// symbol dictionary and the text region it aggregates a symbol with, over
    /// one decoder (6.5.8.2.1) — is charged once whichever of them asks.
    pub fn take_decisions(&mut self) -> u64 {
        std::mem::take(&mut self.registers.decisions)
    }

    /// `DECODE` (T.88 E.3.2): one decision against one context.
    pub fn decode(&mut self, cx: &mut MqContext) -> u8 {
        self.registers.decide(self.data, cx)
    }

    /// One decision against `contexts[index]`.
    ///
    /// An index past the end cannot come from a template — the array is sized
    /// `1 << template bits` and the template forms fewer bits than that — so
    /// it is a caller error rather than a data condition. It yields the
    /// decision of a context in the initial state, and adapts no context of
    /// the array, rather than panicking (ruling 1).
    pub fn decode_at(&mut self, contexts: &mut MqContexts, index: usize) -> u8 {
        self.registers.decide_at(self.data, contexts, index)
    }

    /// A run of decisions on this decoder's registers held in locals: the
    /// run decides as the decoder would, decision for decision and with the
    /// same count, and writes the registers back when it is dropped.
    pub(crate) fn run(&mut self) -> MqRun<'_, 'a> {
        MqRun {
            data: self.data,
            registers: self.registers,
            decoder: self,
        }
    }

    /// What the renormalisations have done so far.
    #[cfg(test)]
    pub(crate) fn renorm_tally(&self) -> RenormTally {
        self.registers.renorms
    }
}

/// [`MqDecoder`]'s registers taken into a run of decisions — a JPEG 2000
/// coding pass, a JBIG2 row — and written back to it once, when the run is
/// dropped.
///
/// A, C, CT and the byte position are a local value for as long as the run
/// lasts, so a pass's every decision works on them where they are rather than
/// through the decoder; the run is the decoder for its length, since it holds
/// the decoder borrowed.
pub(crate) struct MqRun<'r, 'a> {
    data: &'a [u8],
    registers: Registers,
    decoder: &'r mut MqDecoder<'a>,
}

impl MqRun<'_, '_> {
    /// [`MqDecoder::decode_at`] on the run's registers.
    #[inline(always)]
    pub(crate) fn decode_at(&mut self, contexts: &mut MqContexts, index: usize) -> u8 {
        self.registers.decide_at(self.data, contexts, index)
    }
}

impl Drop for MqRun<'_, '_> {
    fn drop(&mut self) {
        self.decoder.registers = self.registers;
    }
}

/// The MQ *encoder* (T.88 E.3.7 and E.3.8, which are T.800 C.2).
///
/// [`crate::jbig2_generic_encode`] is built on it, and so is JPEG 2000's
/// tier-1 encoder (`jpx::tier1::encoder`). The two standards code a decision
/// alike and end a run of them differently, so there are two endings:
/// [`encoder::MqEncoder::flush`] is T.88's, with the marker JBIG2 wants, and
/// [`encoder::MqEncoder::terminate`] is T.800's.
///
/// **It is pinned against published data itself**, on both sides: Annex H.2's
/// 256 decisions encode to Annex H.2's thirty bytes
/// ([`tests::annex_h2_re_encodes_to_the_published_bytes`]), and the decisions
/// T.800 prints in Tables J.22 and J.23 to J.10.4's nine
/// ([`tests::tables_j22_and_j23_terminate_to_j10_4s_bytes`]). Without that, a
/// round-trip would only prove the two halves of one misunderstanding agree.
pub mod encoder {
    use super::QE;

    /// The encoder state of T.88 E.3.7: the A and C registers, the bit
    /// counter, the bytes written so far, and one adaptive state per context.
    pub struct MqEncoder {
        /// The output, with one scratch byte in front. E.3.8's `INITENC`
        /// leaves `BP` pointing one byte *before* the first it will write,
        /// and `BYTEOUT` reads that byte to decide whether to stuff — so the
        /// slot has to exist. It is dropped by [`MqEncoder::flush`].
        out: Vec<u8>,
        bp: usize,
        a: u32,
        c: u32,
        ct: i32,
        /// `(index, mps)` per context, the same state the decoder keeps.
        states: Vec<(u8, u8)>,
    }

    impl MqEncoder {
        /// `INITENC` (T.88 E.3.8).
        #[must_use]
        pub fn new(contexts: usize) -> MqEncoder {
            MqEncoder {
                out: vec![0],
                bp: 0,
                a: 0x8000,
                c: 0,
                ct: 12,
                states: vec![(0, 0); contexts.max(1)],
            }
        }

        /// One context's starting state, the encoder's side of
        /// [`super::MqContexts::set_state`].
        ///
        /// T.800 Table D.7 fixes three of JPEG 2000's nineteen, and an
        /// encoder that started them at T.88's zero would produce a stream
        /// this crate's decoder cannot read — so a tier-1 round trip needs
        /// this to mean anything. Refused above Table E.1's last row, and
        /// inert past the end of the array, exactly as the decoder's is.
        pub fn set_state(&mut self, index: usize, state: u8, mps: u8) {
            if state as usize >= QE.len() || mps > 1 {
                return;
            }
            if let Some(slot) = self.states.get_mut(index) {
                *slot = (state, mps);
            }
        }

        /// `BYTEOUT` (T.88 E.3.8), including the carry that propagates into
        /// the byte already written and the 0xFF stuffing that keeps a marker
        /// from appearing by accident.
        fn byte_out(&mut self) {
            if self.out[self.bp] == 0xFF {
                self.push(self.c >> 20);
                self.c &= 0x000F_FFFF;
                self.ct = 7;
            } else if self.c < 0x0800_0000 {
                self.push(self.c >> 19);
                self.c &= 0x0007_FFFF;
                self.ct = 8;
            } else {
                self.out[self.bp] = self.out[self.bp].wrapping_add(1);
                if self.out[self.bp] == 0xFF {
                    self.c &= 0x07FF_FFFF;
                    self.push(self.c >> 20);
                    self.c &= 0x000F_FFFF;
                    self.ct = 7;
                } else {
                    self.push(self.c >> 19);
                    self.c &= 0x0007_FFFF;
                    self.ct = 8;
                }
            }
        }

        fn push(&mut self, byte: u32) {
            self.out.push(byte as u8);
            self.bp += 1;
        }

        /// `RENORME` (T.88 E.3.8).
        fn renorm(&mut self) {
            loop {
                self.a <<= 1;
                self.c <<= 1;
                self.ct -= 1;
                if self.ct == 0 {
                    self.byte_out();
                }
                if self.a & 0x8000 != 0 {
                    return;
                }
            }
        }

        /// `ENCODE` (T.88 E.3.7): one decision against one context.
        pub fn encode_at(&mut self, index: usize, decision: u8) {
            let Some(&(state, mps)) = self.states.get(index) else {
                return;
            };
            let row = QE[state as usize];
            let qe = u32::from(row.qe);
            self.a -= qe;
            if decision == mps {
                // CODEMPS.
                if self.a & 0x8000 == 0 {
                    if self.a < qe {
                        self.a = qe;
                    } else {
                        self.c = self.c.wrapping_add(qe);
                    }
                    self.states[index].0 = row.nmps;
                    self.renorm();
                } else {
                    self.c = self.c.wrapping_add(qe);
                }
            } else {
                // CODELPS.
                if self.a < qe {
                    self.c = self.c.wrapping_add(qe);
                } else {
                    self.a = qe;
                }
                if row.switch {
                    self.states[index].1 = 1 - mps;
                }
                self.states[index].0 = row.nlps;
                self.renorm();
            }
        }

        /// `FLUSH` (T.88 E.3.8), which ends every arithmetically coded
        /// segment in Annex H.1 with the same `FF AC` this produces.
        #[must_use]
        pub fn flush(mut self) -> Vec<u8> {
            // SETBITS.
            let temp = self.c.wrapping_add(self.a);
            self.c |= 0xFFFF;
            if self.c >= temp {
                self.c -= 0x8000;
            }
            self.c <<= self.ct;
            self.byte_out();
            self.c <<= self.ct;
            self.byte_out();
            if self.out[self.bp] != 0xFF {
                self.push(0xFF);
            }
            self.out.push(0xAC);
            self.out.remove(0);
            self.out
        }

        /// T.800 D.4.2's termination: the end of a JPEG 2000 codeword segment,
        /// with no marker after it.
        ///
        /// D.4.2's own steps, in C.2's registers. `k = (11 - CT) + 1` bits of
        /// `C` are what places the interval, whose width is at least `2^15`,
        /// for a decoder that fills with ones; they are pushed out a byte at a
        /// time, and then the byte buffer, unless it holds 0xFF. That byte is
        /// left out because the decoder supplies it (D.4.1) and no code-block's
        /// contribution may end on it (B.10.7).
        ///
        /// **It is not C.2.9's FLUSH with the marker dropped.** SETBITS fills
        /// `C` with ones, so FLUSH ends J.10.4's first code-block in 0x7F where
        /// the standard prints 0x5D. D.4.2 requires these steps only where
        /// predictable termination is signalled, and J.10 signals none; its
        /// published bytes are what says they are used all the same.
        #[must_use]
        pub fn terminate(mut self) -> Vec<u8> {
            let mut k = (11 - self.ct) + 1;
            while k > 0 {
                self.c <<= self.ct;
                self.ct = 0;
                // Sets `CT` to the bits it cleared out of `C`: eight, or seven
                // after a 0xFF.
                self.byte_out();
                k -= self.ct;
            }
            if self.out[self.bp] == 0xFF {
                self.out.pop();
            }
            self.out.remove(0);
            self.out
        }

        /// Where the decisions coded so far leave the interval, for
        /// [`CodingEnd::length`] to read against the finished codeword.
        pub(crate) fn coding_end(&self) -> CodingEnd {
            CodingEnd {
                written: self.bp,
                last: self.out[self.bp],
                bottom: self.c,
                top: self.c + self.a,
                weight: (27 - self.ct) as u32,
            }
        }
    }

    /// A place in a codeword between two decisions: what D.4.3's length
    /// computation needs of the registers there.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct CodingEnd {
        /// The bytes written by then, and the last of them as it stood, to
        /// which a later carry may add one.
        written: usize,
        last: u8,
        /// The interval, `C` to `C + A`: the codewords every decision up to
        /// here decodes from, and no others.
        bottom: u32,
        top: u32,
        /// The power of two of `C` that the last written byte's low bit is
        /// worth: 19 when BYTEOUT has just run and left `CT` at eight, 20 when
        /// it left seven, and one more for each shift since.
        weight: u32,
    }

    impl CodingEnd {
        /// T.800 D.4.3: how many bytes of `coded`, the codeword
        /// [`MqEncoder::terminate`] made of these decisions and any after
        /// them, are enough to decode every decision up to here.
        ///
        /// It is the fewest there are. A decoder fills with ones past the
        /// bytes it has (D.4.1), so what it reads of a prefix is the prefix and
        /// one unit of its last bit, less nothing that a finite codeword could
        /// tell; the prefix is enough exactly when that is past the interval's
        /// bottom and not past its top. The bottom is a condition too: the byte
        /// after a 0xFF can be 0x80 to 0x8F, a carry in its stuffed bit, and a
        /// fill of ones cannot supply one. And what is itself all ones at the
        /// end is what the decoder would have filled with: a 0xFF, which may
        /// not end a contribution in any case (B.10.7), and a 0xFF with the
        /// 0x7F that stuffing makes of the seven ones after it.
        ///
        /// The comparison is in units of `C` and settled within its bits: past
        /// the last of them the prefix is a whole number in the interval, so
        /// the one unit more, a fraction, cannot pass its top.
        pub(crate) fn length(&self, coded: &[u8]) -> usize {
            // Sixteen bits under `C`'s, room for the byte that crosses its
            // lowest.
            const UNDER: u32 = 16;
            let interval = u64::from(self.bottom) << UNDER..u64::from(self.top) << UNDER;
            let mut weight = self.weight + UNDER;
            // The last written byte as it ended, which termination left out if
            // it was 0xFF: one more than it stood at where a carry came.
            let mut before = match self.written.checked_sub(1) {
                None => self.last,
                Some(at) => coded.get(at).copied().unwrap_or(0xFF),
            };
            let mut value = u64::from(before.wrapping_sub(self.last)) << weight;
            let mut length = self.written;
            // What the reader makes of the prefix is a moment under this.
            while !interval.contains(&(value + (1 << weight) - 1)) {
                let Some(&byte) = coded.get(length) else {
                    break;
                };
                weight -= if before == 0xFF { 7 } else { 8 };
                value += u64::from(byte) << weight;
                before = byte;
                length += 1;
            }
            let mut prefix = &coded[..length.min(coded.len())];
            while let [shorter @ .., 0xFF] | [shorter @ .., 0xFF, 0x7F] = prefix {
                prefix = shorter;
            }
            prefix.len()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::encoder::MqEncoder;
    use super::*;

    /// ITU-T T.88 Annex H.2, "Test sequence for arithmetic coder" — the
    /// thirty compressed bytes.
    const H2_ENCODED: [u8; 30] = [
        0x84, 0xC7, 0x3B, 0xFC, 0xE1, 0xA1, 0x43, 0x04, 0x02, 0x20, 0x00, 0x00, 0x41, 0x0D, 0xBB,
        0x86, 0xF4, 0x31, 0x7F, 0xFF, 0x88, 0xFF, 0x37, 0x47, 0x1A, 0xDB, 0x6A, 0xDF, 0xFF, 0xAC,
    ];

    /// The 256 decisions they decode to, packed most significant bit first —
    /// thirty-two bytes, the same figure's test data.
    const H2_DECODED: [u8; 32] = [
        0x00, 0x02, 0x00, 0x51, 0x00, 0x00, 0x00, 0xC0, 0x03, 0x52, 0x87, 0x2A, 0xAA, 0xAA, 0xAA,
        0xAA, 0x82, 0xC0, 0x20, 0x00, 0xFC, 0xD7, 0x9E, 0xF6, 0xBF, 0x7F, 0xED, 0x90, 0x4F, 0x46,
        0xA3, 0xBF,
    ];

    /// **Permanent, not scaffolding.** The plan's risk table names the
    /// failure this guards: the coder is shared, so a change made for JPEG
    /// 2000 that shifted a row of the Qe table or reordered an exchange would
    /// otherwise break JBIG2 in silence — a wrong table still decodes, it
    /// just decodes something else.
    ///
    /// Everything is pinned at once by these thirty bytes: the table, both
    /// exchange procedures, `BYTEIN`'s marker rule, `INITDEC`'s seven-bit
    /// shift and the renormalisation. Two hundred and fifty-six decisions all
    /// on one context is enough to walk a long way up and down the state
    /// machine, so a single wrong row diverges well before the end.
    #[test]
    fn annex_h2_test_sequence_reproduces_exactly() {
        let mut decoder = MqDecoder::new(&H2_ENCODED);
        let mut cx = MqContext::default();
        let mut out = [0u8; 32];
        for bit in 0..256usize {
            let d = decoder.decode(&mut cx);
            assert!(d <= 1, "a decision is one bit");
            out[bit / 8] |= d << (7 - (bit % 8));
        }
        assert_eq!(
            out, H2_DECODED,
            "T.88 Annex H.2 did not reproduce; the Qe table or an exchange is wrong"
        );
    }

    /// The same sequence through the context-array entry point, which is how
    /// every real caller reaches the coder.
    #[test]
    fn annex_h2_through_the_context_array() {
        let mut decoder = MqDecoder::new(&H2_ENCODED);
        let mut contexts = MqContexts::new(1 << 16);
        let mut out = [0u8; 32];
        for bit in 0..256usize {
            let d = decoder.decode_at(&mut contexts, 0);
            out[bit / 8] |= d << (7 - (bit % 8));
        }
        assert_eq!(out, H2_DECODED);
    }

    /// The encoder, against the same published data, from the other side.
    ///
    /// This is what stops a generic-region round-trip from being circular.
    /// An encoder written to match a wrong decoder would round-trip
    /// perfectly and reproduce nothing; these thirty bytes are the standard's
    /// and they leave it nowhere to hide — the carry propagation, the 0xFF
    /// stuffing and `FLUSH`'s trailing `FF AC` are all in them.
    #[test]
    fn annex_h2_re_encodes_to_the_published_bytes() {
        let mut encoder = MqEncoder::new(1);
        for bit in 0..256usize {
            let d = (H2_DECODED[bit / 8] >> (7 - (bit % 8))) & 1;
            encoder.encode_at(0, d);
        }
        assert_eq!(
            encoder.flush(),
            H2_ENCODED.to_vec(),
            "T.88 Annex H.2 did not re-encode; the test encoder is not the \
             standard's and no round-trip built on it means anything"
        );
    }

    /// T.800 Table J.22, "Arithmetic decode of first code-block": each row's
    /// context label and bit, in the table's order.
    const TABLE_J22: [(usize, u8); 34] = [
        (17, 1),
        (18, 1),
        (18, 1),
        (9, 1),
        (3, 0),
        (3, 1),
        (10, 0),
        (3, 1),
        (10, 0),
        (15, 0),
        (0, 1),
        (9, 1),
        (4, 1),
        (10, 0),
        (15, 1),
        (15, 0),
        (15, 1),
        (16, 0),
        (15, 0),
        (16, 0),
        (16, 1),
        (16, 1),
        (16, 0),
        (16, 0),
        (16, 1),
        (16, 1),
        (16, 1),
        (16, 0),
        (16, 1),
        (16, 0),
        (16, 0),
        (16, 0),
        (16, 0),
        (16, 1),
    ];

    /// T.800 Table J.23, "Arithmetic decode of second code-block".
    const TABLE_J23: [(usize, u8); 16] = [
        (17, 1),
        (18, 0),
        (18, 1),
        (9, 0),
        (3, 0),
        (0, 0),
        (3, 0),
        (3, 0),
        (14, 0),
        (0, 0),
        (3, 1),
        (10, 0),
        (3, 1),
        (10, 0),
        (3, 0),
        (16, 1),
    ];

    /// An encoder of nineteen contexts in Table D.7's states.
    fn at_table_d7() -> MqEncoder {
        let mut encoder = MqEncoder::new(19);
        for (context, state) in [(0, 4), (17, 3), (18, 46)] {
            encoder.set_state(context, state, 0);
        }
        encoder
    }

    /// **The decisions T.800 prints, ended as T.800 ends them**: Tables J.22
    /// and J.23 name every decision of J.10's two code-blocks by its context
    /// and its bit, and J.10.4 prints the bytes they were decoded from. The
    /// standard's decisions in, the standard's bytes out, and no context
    /// formation in between.
    #[test]
    fn tables_j22_and_j23_terminate_to_j10_4s_bytes() {
        for (table, published) in [
            (&TABLE_J22[..], &[0x01, 0x8F, 0x0D, 0xC8, 0x75, 0x5D][..]),
            (&TABLE_J23[..], &[0x0F, 0xB1, 0x76][..]),
        ] {
            let mut encoder = at_table_d7();
            let mut flushed = at_table_d7();
            for &(context, bit) in table {
                encoder.encode_at(context, bit);
                flushed.encode_at(context, bit);
            }
            assert_eq!(encoder.terminate(), published);
            // T.88's ending of the same decisions is another last byte, so
            // these bytes tell the two endings apart.
            assert_ne!(flushed.flush()[..published.len()], *published);
        }
    }

    /// A terminated segment decodes to every decision coded into it, whatever
    /// they were and wherever in a byte they stopped, and never ends on 0xFF
    /// (B.10.7). A coder that made no decision is no bytes at all.
    #[test]
    fn a_terminated_segment_decodes_whole_and_never_ends_in_ff() {
        assert!(at_table_d7().terminate().is_empty(), "no decision, no byte");
        let mut seed = 0x5445_524D;
        let mut lengths = std::collections::BTreeSet::new();
        for length in 1..600usize {
            // Contexts drawn unevenly and bits skewed by context, so states
            // walk to both ends of Table E.1.
            let decisions: Vec<(usize, u8)> = (0..length)
                .map(|_| {
                    let roll = next(&mut seed);
                    let context = (roll % 19) as usize;
                    let skew = 1 + (context as u64 % 7) * 9;
                    (context, u8::from((roll >> 32) % (skew + 1) == 0))
                })
                .collect();
            let mut encoder = at_table_d7();
            for &(context, bit) in &decisions {
                encoder.encode_at(context, bit);
            }
            let coded = encoder.terminate();
            assert_ne!(coded.last(), Some(&0xFF), "{length} decisions");
            lengths.insert(coded.len());
            let mut decoder = MqDecoder::new(&coded);
            let mut contexts = contexts_for_noise();
            for (at, &(context, bit)) in decisions.iter().enumerate() {
                assert_eq!(
                    decoder.decode_at(&mut contexts, context),
                    bit,
                    "{length} decisions: decision {at}"
                );
            }
        }
        assert!(lengths.len() > 30, "only {} lengths met", lengths.len());
    }

    /// **A run's length is the fewest bytes it decodes from** (D.4.3): at
    /// every decision of long skewed and even runs, the prefix the registers
    /// give decodes every decision up to there, and the prefix a byte shorter
    /// does not.
    #[test]
    fn a_coding_ends_length_is_the_fewest_bytes_that_decode_it() {
        /// Whether the first `count` of `decisions` decode from `bytes`.
        fn decodes(bytes: &[u8], decisions: &[(usize, u8)], count: usize) -> bool {
            let mut decoder = MqDecoder::new(bytes);
            let mut contexts = contexts_for_noise();
            decisions[..count]
                .iter()
                .all(|&(context, bit)| decoder.decode_at(&mut contexts, context) == bit)
        }
        let mut seed = 0x4C45_4E47_5448_5321;
        let (mut shorter, mut carried, mut ones) = (0, 0, 0);
        for run in 0..650u64 {
            let decisions: Vec<(usize, u8)> = (0..250)
                .map(|_| {
                    let roll = next(&mut seed);
                    let context = (roll % 19) as usize;
                    // From even odds to one in twenty-five.
                    let bit = u8::from((roll >> 32) % (2 + run % 24) == 0);
                    (context, bit)
                })
                .collect();
            let mut encoder = at_table_d7();
            let mut ends = vec![encoder.coding_end()];
            for &(context, bit) in &decisions {
                encoder.encode_at(context, bit);
                ends.push(encoder.coding_end());
            }
            let coded = encoder.terminate();
            for pair in coded.windows(2).filter(|pair| pair[0] == 0xFF) {
                carried += usize::from(pair[1] >= 0x80);
                ones += usize::from(pair[1] == 0x7F);
            }
            let mut previous = 0;
            for (count, end) in ends.iter().enumerate() {
                let length = end.length(&coded);
                assert!(length >= previous, "run {run}: {count} decisions");
                previous = length;
                assert_ne!(coded[..length].last(), Some(&0xFF), "B.10.7");
                assert!(
                    decodes(&coded[..length], &decisions, count),
                    "run {run}: {count} decisions do not decode from {length} bytes"
                );
                if length > 0 {
                    assert!(
                        !decodes(&coded[..length - 1], &decisions, count),
                        "run {run}: {count} decisions decode from {} bytes",
                        length - 1
                    );
                    shorter += 1;
                }
            }
            assert_eq!(ends[0].length(&coded), 0, "no decision is no byte");
        }
        assert!(shorter > 50_000, "only {shorter} lengths cut by a byte");
        // The two endings a fill of ones treats differently from any other.
        assert!(
            carried > 0 && ones > 0,
            "{carried} carries into a stuffed bit and {ones} stuffed bytes of ones"
        );
    }

    /// Every NMPS and NLPS names a row that exists, and the three rows with
    /// SWITCH set are the ones T.88 Table E.1 marks.
    #[test]
    fn qe_table_is_well_formed() {
        assert_eq!(QE.len(), 47);
        for (i, r) in QE.iter().enumerate() {
            assert!((r.nmps as usize) < QE.len(), "row {i} NMPS out of range");
            assert!((r.nlps as usize) < QE.len(), "row {i} NLPS out of range");
            assert!(r.qe > 0 && r.qe <= 0x5601, "row {i} Qe out of range");
        }
        let switches: Vec<usize> = QE
            .iter()
            .enumerate()
            .filter(|(_, r)| r.switch)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(switches, vec![0, 6, 14]);
    }

    /// Ruling 1: no input makes the coder panic, hang or read past its data.
    #[test]
    fn empty_and_truncated_input_terminate() {
        for data in [&[][..], &[0xFF][..], &[0xFF, 0xFF][..], &[0x00][..]] {
            let mut decoder = MqDecoder::new(data);
            let mut cx = MqContext::default();
            for _ in 0..4096 {
                let _ = decoder.decode(&mut cx);
            }
            assert!(decoder.position() <= data.len());
        }
    }

    #[test]
    fn out_of_range_context_index_is_inert() {
        let mut decoder = MqDecoder::new(&H2_ENCODED);
        let mut contexts = MqContexts::new(4);
        assert_eq!(decoder.decode_at(&mut contexts, 99), 0);
        assert_eq!(contexts.len(), 4);
        assert!(!contexts.is_empty());
    }

    #[test]
    fn reset_returns_contexts_to_the_initial_state() {
        let mut decoder = MqDecoder::new(&H2_ENCODED);
        let mut contexts = MqContexts::new(2);
        for _ in 0..64 {
            let _ = decoder.decode_at(&mut contexts, 0);
        }
        assert_ne!(contexts.states[0], MqContext::default());
        contexts.reset();
        assert_eq!(contexts.states[0], MqContext::default());
    }

    /// **The guard on the shared module.** Every JBIG2 caller sets no state
    /// at all, and for those `reset` must still be T.88 E.3.6's zero — which
    /// is the assertion above, kept, plus this one: an array that was never
    /// configured carries no configuration.
    #[test]
    fn contexts_nobody_configured_still_reset_to_t88_zero() {
        let mut contexts = MqContexts::new(1 << 8);
        assert_eq!(contexts.state(0), Some((0, 0)));
        contexts.set_state(7, 46, 1);
        contexts.reset();
        for i in 0..contexts.len() {
            let want = if i == 7 { (46, 1) } else { (0, 0) };
            assert_eq!(contexts.state(i), Some(want), "context {i}");
        }
    }

    /// T.800 Table D.7's three non-zero starting states, through the API that
    /// exists to express them, and across a reset.
    ///
    /// The numbering here is this module's caller's business — the table is
    /// asserted against the real context indices in `jpx::tier1`. What is
    /// asserted here is the *mechanism*: a state set is a state kept, and a
    /// reset returns to it rather than to zero. A `reset` that returned to
    /// zero would leave every code-block after the first decoding against
    /// the wrong probabilities, which produces a plausible picture rather
    /// than a failure.
    #[test]
    fn set_state_survives_a_reset() {
        let mut contexts = MqContexts::new(19);
        contexts.set_state(0, 4, 0);
        contexts.set_state(17, 3, 0);
        contexts.set_state(18, 46, 0);
        let configured = |c: &MqContexts| {
            assert_eq!(c.state(0), Some((4, 0)));
            assert_eq!(c.state(17), Some((3, 0)));
            assert_eq!(c.state(18), Some((46, 0)));
            for i in 1..17 {
                assert_eq!(c.state(i), Some((0, 0)), "context {i} is not T.88 zero");
            }
        };
        configured(&contexts);

        let mut decoder = MqDecoder::new(&H2_ENCODED);
        for _ in 0..64 {
            let _ = decoder.decode_at(&mut contexts, 0);
        }
        assert_ne!(
            contexts.state(0),
            Some((4, 0)),
            "the decode adapted nothing"
        );
        contexts.reset();
        configured(&contexts);
    }

    /// Setting the same context twice replaces rather than appends, so a
    /// caller configuring its contexts once per code-block does not grow an
    /// unbounded list (ruling 1).
    #[test]
    fn set_state_twice_replaces() {
        let mut contexts = MqContexts::new(4);
        for _ in 0..1000 {
            contexts.set_state(1, 4, 0);
            contexts.set_state(1, 9, 1);
        }
        assert_eq!(contexts.initial.len(), 1);
        contexts.reset();
        assert_eq!(contexts.state(1), Some((9, 1)));
    }

    /// A state past Table E.1's last row, an MPS that is not a bit, and an
    /// index past the end are all caller errors; each is inert.
    #[test]
    fn set_state_refuses_what_is_not_a_state() {
        let mut contexts = MqContexts::new(2);
        contexts.set_state(0, 47, 0);
        contexts.set_state(0, 255, 0);
        contexts.set_state(0, 5, 2);
        contexts.set_state(99, 5, 0);
        assert_eq!(contexts.state(0), Some((0, 0)));
        assert_eq!(contexts.state(1), Some((0, 0)));
        assert_eq!(contexts.state(2), None);
        assert!(contexts.initial.is_empty());
        // Row 46 is the last and is accepted: the boundary is inclusive.
        contexts.set_state(0, 46, 1);
        assert_eq!(contexts.state(0), Some((46, 1)));
    }

    /// Annex H.2's sequence again, on an array whose *other* contexts were
    /// configured. Nothing the JBIG2 path decodes may move because a JPEG
    /// 2000 caller exists.
    #[test]
    fn annex_h2_is_unmoved_by_a_configured_neighbour() {
        let mut decoder = MqDecoder::new(&H2_ENCODED);
        let mut contexts = MqContexts::new(1 << 16);
        contexts.set_state(1, 46, 1);
        contexts.set_state(0xFFFF, 4, 0);
        let mut out = [0u8; 32];
        for bit in 0..256usize {
            out[bit / 8] |= decoder.decode_at(&mut contexts, 0) << (7 - (bit % 8));
        }
        assert_eq!(out, H2_DECODED);
    }

    // --- the register form against E.3's flowcharts (P-10.6) ------------

    /// The decoder as E.3's flowcharts draw it, register for register:
    /// `A`, `C`, `CT` and `BP` read and written through the struct at every
    /// decision, and RENORMD a bit at a time. The decoder this module ships
    /// is held to it decision for decision.
    struct StructDecoder<'a> {
        data: &'a [u8],
        bp: usize,
        c: u32,
        a: u32,
        ct: i32,
        decisions: u64,
        /// The single-bit shifts RENORMD has made.
        shifts: u64,
    }

    impl<'a> StructDecoder<'a> {
        /// `INITDEC` (T.88 E.3.5).
        fn new(data: &'a [u8]) -> StructDecoder<'a> {
            let mut d = StructDecoder {
                data,
                bp: 0,
                c: 0,
                a: 0,
                ct: 0,
                decisions: 0,
                shifts: 0,
            };
            d.c = u32::from(d.byte_at(0)) << 16;
            d.byte_in();
            d.c <<= 7;
            d.ct -= 7;
            d.a = 0x8000;
            d
        }

        fn position(&self) -> usize {
            self.bp.min(self.data.len())
        }

        fn take_decisions(&mut self) -> u64 {
            std::mem::take(&mut self.decisions)
        }

        fn byte_at(&self, at: usize) -> u8 {
            self.data.get(at).copied().unwrap_or(0xFF)
        }

        /// `BYTEIN` (T.88 E.3.4).
        fn byte_in(&mut self) {
            if self.byte_at(self.bp) == 0xFF {
                if self.byte_at(self.bp + 1) > 0x8F {
                    self.c = self.c.wrapping_add(0xFF00);
                    self.ct = 8;
                } else {
                    self.bp += 1;
                    self.c = self.c.wrapping_add(u32::from(self.byte_at(self.bp)) << 9);
                    self.ct = 7;
                }
            } else {
                self.bp += 1;
                self.c = self.c.wrapping_add(u32::from(self.byte_at(self.bp)) << 8);
                self.ct = 8;
            }
        }

        /// `RENORMD` (T.88 E.3.3), a bit at a time.
        fn renorm(&mut self) {
            for _ in 0..32 {
                if self.ct == 0 {
                    self.byte_in();
                }
                self.a <<= 1;
                self.c <<= 1;
                self.ct -= 1;
                self.shifts += 1;
                if self.a & 0x8000 != 0 {
                    break;
                }
            }
        }

        /// `DECODE` (T.88 E.3.2).
        fn decode(&mut self, cx: &mut MqContext) -> u8 {
            self.decisions = self.decisions.saturating_add(1);
            let Some(&QeRow {
                qe,
                nmps,
                nlps,
                switch,
            }) = QE.get(cx.index as usize)
            else {
                return cx.mps;
            };
            let qe = u32::from(qe);
            self.a = self.a.wrapping_sub(qe);
            if (self.c >> 16) < qe {
                let d = if self.a < qe {
                    cx.index = nmps;
                    cx.mps
                } else {
                    let d = 1 - cx.mps;
                    if switch {
                        cx.mps = d;
                    }
                    cx.index = nlps;
                    d
                };
                self.a = qe;
                self.renorm();
                d
            } else {
                self.c -= qe << 16;
                if self.a & 0x8000 != 0 {
                    return cx.mps;
                }
                let d = if self.a < qe {
                    let d = 1 - cx.mps;
                    if switch {
                        cx.mps = d;
                    }
                    cx.index = nlps;
                    d
                } else {
                    cx.index = nmps;
                    cx.mps
                };
                self.renorm();
                d
            }
        }

        fn decode_at(&mut self, contexts: &mut MqContexts, index: usize) -> u8 {
            let mut scratch = MqContext::default();
            let cx = contexts.states.get_mut(index).unwrap_or(&mut scratch);
            let mut state = *cx;
            let d = self.decode(&mut state);
            if let Some(slot) = contexts.states.get_mut(index) {
                *slot = state;
            }
            d
        }
    }

    /// SplitMix64, so the noise is the same on every target.
    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The streams the two decoders are held to each other over: Annex
    /// H.2's; nothing at all, one byte, a lone `0xFF` and a run of them;
    /// noise; noise with a marker — `0xFF` and a byte above `0x8F` — part way
    /// through, which E.3.4 feeds 1-bits at from there on; noise with `0xFF`s
    /// that stuff the byte after them rather than end it, `0x8F` and below;
    /// and each noise stream cut short at a seeded length, so the decoders run
    /// on past the end of their data.
    fn streams() -> Vec<Vec<u8>> {
        let mut seed = 0x4D51_2E33;
        let mut out = vec![
            H2_ENCODED.to_vec(),
            Vec::new(),
            vec![0x00],
            vec![0xFF],
            vec![0xFF; 9],
            vec![0x7F, 0xFF, 0x8F, 0xFF, 0x90],
        ];
        for length in [3usize, 16, 97, 400, 2048] {
            let noise: Vec<u8> = (0..length).map(|_| next(&mut seed) as u8).collect();
            let at = (next(&mut seed) as usize) % length;
            let mut marked = noise[..at].to_vec();
            marked.extend([0xFF, 0x90 + (next(&mut seed) % 0x70) as u8]);
            marked.extend_from_slice(&noise[at..]);
            let mut stuffed = noise.clone();
            for i in (0..length).step_by(5) {
                stuffed[i] = 0xFF;
                if let Some(after) = stuffed.get_mut(i + 1) {
                    *after %= 0x90;
                }
            }
            let cut = noise[..(next(&mut seed) as usize) % length].to_vec();
            out.extend([noise, marked, stuffed, cut]);
        }
        out
    }

    /// The context set the two decoders decide against, the three states
    /// T.800 Table D.7 fixes among them, so contexts start apart as well as
    /// together.
    fn contexts_for_noise() -> MqContexts {
        let mut contexts = MqContexts::new(19);
        contexts.set_state(0, 4, 0);
        contexts.set_state(17, 3, 0);
        contexts.set_state(18, 46, 0);
        contexts
    }

    /// **The register decoder decides as E.3's flowcharts do**, decision for
    /// decision.
    ///
    /// Over every stream above, the shipped decoder — through runs of seeded
    /// lengths, empty ones among them, between single decisions made on the
    /// decoder itself through `decode_at` and `decode` — and [`StructDecoder`]
    /// make the same decision every time, against contexts chosen by the same
    /// seed (and now and then one past the end, which is a decision against
    /// an initial-state context). After each run the two have read as far,
    /// and at the end they have counted the same decisions — the count
    /// JBIG2's work budget is charged — and left every context in the same
    /// state.
    #[test]
    fn register_and_struct_decoders_agree_on_every_decision() {
        let mut seed = 0x5245_4753;
        let mut decisions = 0u64;
        for (n, data) in streams().iter().enumerate() {
            let mut shipped = MqDecoder::new(data);
            let mut reference = StructDecoder::new(data);
            let (mut ours, mut theirs) = (contexts_for_noise(), contexts_for_noise());
            let mut lone = (MqContext::default(), MqContext::default());
            let index = |seed: &mut u64| {
                let roll = next(seed);
                if roll % 61 == 0 {
                    99
                } else {
                    (roll % 19) as usize
                }
            };
            let mut made = 0;
            while made < 6000 {
                let length = (next(&mut seed) % 40) as usize;
                {
                    let mut run = shipped.run();
                    for _ in 0..length {
                        let at = index(&mut seed);
                        assert_eq!(
                            run.decode_at(&mut ours, at),
                            reference.decode_at(&mut theirs, at),
                            "stream {n}: decision {made} in a run, context {at}"
                        );
                        made += 1;
                    }
                }
                assert_eq!(
                    shipped.position(),
                    reference.position(),
                    "stream {n}: after decision {made}"
                );
                let at = index(&mut seed);
                assert_eq!(
                    shipped.decode_at(&mut ours, at),
                    reference.decode_at(&mut theirs, at),
                    "stream {n}: decision {made} on the decoder, context {at}"
                );
                assert_eq!(
                    shipped.decode(&mut lone.0),
                    reference.decode(&mut lone.1),
                    "stream {n}: decision {} on a lone context",
                    made + 1
                );
                made += 2;
            }
            assert_eq!(lone.0, lone.1, "stream {n}: the lone context");
            for i in 0..ours.len() {
                assert_eq!(ours.state(i), theirs.state(i), "stream {n}: context {i}");
            }
            let counted = shipped.take_decisions();
            assert_eq!(counted, reference.take_decisions(), "stream {n}");
            assert_eq!(counted, made, "stream {n}: every decision counted once");
            assert_eq!(shipped.take_decisions(), 0, "stream {n}: and emptied");
            decisions += counted;
        }
        assert!(decisions > 100_000, "only {decisions} decisions compared");
    }

    /// Annex H.2's 256 decisions come back through runs too: in runs of one,
    /// of seven, and in one run of all of them.
    #[test]
    fn annex_h2_through_runs() {
        for length in [1usize, 7, 256] {
            let mut decoder = MqDecoder::new(&H2_ENCODED);
            let mut contexts = MqContexts::new(1);
            let mut out = [0u8; 32];
            let mut bit = 0usize;
            while bit < 256 {
                let mut run = decoder.run();
                for _ in 0..length.min(256 - bit) {
                    out[bit / 8] |= run.decode_at(&mut contexts, 0) << (7 - (bit % 8));
                    bit += 1;
                }
            }
            assert_eq!(out, H2_DECODED, "runs of {length}");
            assert_eq!(decoder.take_decisions(), 256, "runs of {length}");
        }
    }

    /// **A renormalisation takes a step for each byte it reads, and one
    /// more.**
    ///
    /// E.3.3's flowchart shifts `A` and `C` one bit at a time, and the
    /// register form shifts as many bits a step as the byte being read has
    /// left. Over every stream above, no RENORMD took more steps than one
    /// beyond the `BYTEIN`s it made, the bits the steps shifted are exactly
    /// the single shifts [`StructDecoder`] made over the same decisions, and
    /// some renormalisations ran past a byte, so the case of two steps or
    /// three ran as well as the case of one.
    #[test]
    fn a_renormalisation_shifts_once_per_byte_it_reads() {
        let mut seed = 0x5348_4946;
        let mut total = RenormTally::default();
        let mut shifts = 0u64;
        for (n, data) in streams().iter().enumerate() {
            let mut shipped = MqDecoder::new(data);
            let mut reference = StructDecoder::new(data);
            let (mut ours, mut theirs) = (contexts_for_noise(), contexts_for_noise());
            for _ in 0..200 {
                let mut run = shipped.run();
                for _ in 0..30 {
                    let at = (next(&mut seed) % 19) as usize;
                    assert_eq!(
                        run.decode_at(&mut ours, at),
                        reference.decode_at(&mut theirs, at),
                        "stream {n}"
                    );
                }
            }
            let tally = shipped.renorm_tally();
            assert!(
                tally.most_steps_beyond_byte_ins <= 1,
                "stream {n}: a renormalisation took {} steps beyond its BYTEINs",
                tally.most_steps_beyond_byte_ins
            );
            assert!(
                tally.steps <= tally.renorms + tally.byte_ins,
                "stream {n}: {tally:?}"
            );
            assert_eq!(
                tally.bits, reference.shifts,
                "stream {n}: the bits shifted are the flowchart's"
            );
            total.renorms += tally.renorms;
            total.steps += tally.steps;
            total.byte_ins += tally.byte_ins;
            total.bits += tally.bits;
            shifts += reference.shifts;
        }
        assert!(total.renorms > 10_000, "{total:?}");
        assert!(
            total.steps > total.renorms,
            "no renormalisation ran past a byte: {total:?}"
        );
        assert!(
            total.bits > total.steps,
            "every step shifted one bit, which is the flowchart's loop: {total:?}"
        );
        assert_eq!(total.bits, shifts);
    }
}
