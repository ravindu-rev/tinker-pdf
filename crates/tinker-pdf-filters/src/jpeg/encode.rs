//! JPEG encoding (ITU-T T.81 Annex F.1.2 and Annex G) — the writer half of
//! [`super`].
//!
//! # What is written, and what is excluded by name
//!
//! T.81 4.11 names one process "baseline": the **sequential DCT, Huffman
//! coding, 8-bit sample precision**, with at most two DC and two AC table
//! destinations and at most four components in a frame. That is what this
//! writes unless it is asked for another — an SOF0 frame, one scan, `Ss = 0`,
//! `Se = 63`, `Ah = Al = 0` — and the other it writes is Annex G's
//! **progressive** process within the same bounds, an SOF2 frame.
//! [`JpegProcess`] names which, and everything else T.81 defines is excluded
//! rather than half-built:
//!
//! - **Extended sequential (SOF1)**. The decoder beside this reads it; at
//!   eight bits a sample it says nothing a baseline frame cannot.
//! - **Arithmetic coding** (SOF9 SOF10 SOF11 SOF13 SOF14 SOF15). Annex D's QM
//!   coder. The decoder beside this reads SOF9 and SOF10 — `crate::qm` is the
//!   coder and `super::arith` the models — so what is missing here is not the
//!   coder but an encoder-side model: Figures F.4 to F.6 and G.9 to G.11 are a
//!   second transcription of Annex F and Annex G, and nothing published would
//!   adjudicate it any more than it adjudicates the decoder's (ruling 13, and
//!   that file's header).
//! - **Lossless (SOF3, SOF7)** and **hierarchical/differential (SOF5, SOF6,
//!   SOF13..SOF15)**. Annexes H and J share no machinery with the DCT path.
//! - **12-bit precision.** T.81 B.2.2 allows `P = 12` outside the baseline
//!   process; this takes a byte per sample, and `P = 8`.
//! - **Four-component frames — CMYK and YCCK.** T.81 has no opinion about what
//!   four components mean; the meaning a reader would need comes from Adobe's
//!   APP14, which is not in T.81 or T.871, and inventing an APP14 here would be
//!   writing a convention rather than a standard. [`JpegSourceColour`] carries
//!   the two cases whose interpretation *is* published.
//! - **DNL**, sequential frames of several scans, and the abbreviated formats
//!   of B.4 (tables without a frame, or a frame without tables). One
//!   self-contained interchange-format datastream, SOI to EOI.
//!
//! # The five things this had to settle, each with its argument
//!
//! ## Colour transforms, and how a component's sampling factors are chosen
//!
//! **T.81 specifies no colour space at all** — it codes numbered components and
//! says nothing about what they mean (A.1: "the source image ... is not
//! restricted to a particular colour space"). The meaning comes from outside,
//! and the published outside is **ITU-T T.871 | ISO/IEC 10918-5 clause 7**,
//! whose YCbCr the decoder beside this already inverts. So exactly two source
//! colours are written, both of them ones T.871 defines:
//!
//! - [`JpegSourceColour::Gray`] — one component, no transform, no APP0
//!   ambiguity to resolve.
//! - [`JpegSourceColour::Rgb`] — three components through T.871 clause 7's
//!   forward equations, with the JFIF APP0 segment T.871 clause 10.1 requires
//!   so that a reader is *told* the components are that YCbCr rather than
//!   having to guess from the component count.
//!
//! The transform used is T.871's **exact** form, not the four-decimal
//! approximation printed under it, and it is arranged as the identity the
//! exact form is built on: `Cb = (B - Y) / 1.772 + 128` and
//! `Cr = (R - Y) / 1.402 + 128`, with `Y` unrounded. That is algebraically the
//! same as the printed `-0.299 R - 0.587 G + 0.886 B` over 1.772, and writing
//! it the other way is what makes
//! `the_colour_transform_is_t_871_clause_7_s` a check rather
//! than a tautology: the test computes the published expression literally, the
//! code computes the identity in fixed point, and the two have to meet.
//!
//! **Sampling factors are named by the caller and never inferred.**
//! [`JpegSampling`] offers 4:4:4 and 4:2:0 and the default is 4:4:4. Three
//! reasons, in order of weight. T.81 recommends no factors — Annex K's
//! quantisation tables mention "2:1 horizontal subsampling" in passing and that
//! is the whole of its advice. Choosing factors from the pixels would make the
//! output depend on image content in a way the caller cannot predict, which is
//! the opposite of what ruling 4 asks of this engine. And subsampling is a
//! *lossy colour decision*: `finish` upsamples by replicating a sample
//! over the block it covers, so a caller who did not ask for 4:2:0 should not
//! silently get chroma back through a box filter and a replicate.
//!
//! ## The quantisation tables, and the caller who wants a specific quality
//!
//! **T.81 publishes one pair of tables and one thing to do to it.** Tables K.1
//! and K.2 are the pair, and K.1's own second paragraph is the other: "if
//! these quantization values are divided by 2, the resulting reconstructed
//! image is usually nearly indistinguishable from the source image".
//! [`JpegPreset`] names those two and a rung on either side of them, and each
//! name is a scaling of the printed tables — a quarter of them, half, as they
//! are printed, twice — rather than a claim about how the result looks.
//! `docs/features/filters.md` lists every preset's tables, entry by entry.
//! [`JpegQuantisation::Tables`] is everything else: the caller's own.
//!
//! There is deliberately **no `quality: u8` from 1 to 100**. Every such scale
//! in circulation is some *program's* private convention — a linear ramp, a
//! reciprocal above 50, a floor at 1, a ceiling at 255, each choice arbitrary
//! and none of them in T.81, T.83 or T.871. Shipping one would put a number in
//! this crate's public API that no published document adjudicates, and then
//! every later change to it would be a silent change to every caller's bytes.
//! What the format actually carries is the table, so a caller who wants a
//! quality no preset is supplies the table and gets exactly it. T.83
//! clause 4.3.3 makes the same point from the other end: "required accuracy is
//! a function of the quantization tables used in these tests ... an encoder
//! which passes the test with a moderately coarse quantization table will not
//! be guaranteed to perform as well, with a finer quantization table".
//!
//! A quantiser value of zero is refused ([`JpegEncodeError::ZeroQuantiser`]):
//! B.2.4.1 gives `Qk` the range 1 to 255 at `Pq = 0`, and a zero is a division
//! the decoder cannot undo.
//!
//! ## The Huffman tables, and what building them costs
//!
//! A frame carries its own tables, so which they are changes what the stream
//! weighs and nothing about what it holds. [`JpegHuffman::AnnexK`], the
//! default, writes K.3.3's typical tables, which code every image, and the
//! raster is transformed and coded a block at a time with nothing kept.
//! [`JpegHuffman::Optimised`] writes the tables K.2's procedure builds from the
//! symbols the scan codes (`optimise`). They are known only once every block
//! has been coded, so the coefficients are kept, two bytes each, and the scan
//! runs over them twice: once to count its symbols and once to write them. The
//! coefficients are the same ones either way, and so is every decoded sample.
//! In a progressive frame every scan has tables of its own (`progressive`).
//!
//! ## The progressive process, and the scans it is written in
//!
//! A progressive frame holds the coefficients a baseline one does and decodes
//! to the same samples. It sends them for the whole image in every scan, coarse
//! before fine, so a reader that shows an image as it arrives has all of it to
//! show from the first scan on. The price is memory, here and in the reader:
//! no coefficient is finished before the last scan, so all of them are kept,
//! two bytes each. The process is therefore the caller's to name, and the
//! baseline one is the default.
//!
//! Which scans is not: `progressive` has one script, the same for every image,
//! and the argument for it. T.81 leaves the choice open and publishes no
//! script to take.
//!
//! ## An image whose dimensions are not a multiple of the MCU size
//!
//! **A.2.4, and its NOTE.** The clause requires the encoder to extend the
//! columns to complete the right-most blocks and the lines to complete the
//! bottom block-row, and — when the component is interleaved — to extend
//! further so the block count is a multiple of `Hi` and the block-row count a
//! multiple of `Vi`. The NOTE recommends how: "any incomplete MCUs be completed
//! by replication of the right-most column and the bottom line of each
//! component". That is what `pad_plane` does, and the last sentence of A.2.4
//! is why nothing else needs to happen: "Any sample added by an encoding
//! process to complete partial MCUs shall be removed by the decoding process",
//! so the padding never reaches a caller of the decoder.
//!
//! Replication is chosen over the two obvious alternatives for a reason that
//! outlives the NOTE. Zero-fill puts a step of up to 128 levels inside the edge
//! block, which costs bits in every AC coefficient and, after a lossy round
//! trip, rings back across the boundary into pixels the caller *can* see.
//! Mirroring costs no more than replication but is a different picture from the
//! one the standard recommends, for no gain. Replication puts a constant in the
//! padding, so the padding contributes to `S00` and to nothing else.
//!
//! # What adjudicates this, by name — and what does not
//!
//! ## Published tables, read twice
//!
//! `T-REC-T.81` — <https://www.w3.org/Graphics/JPEG/itu-t81.pdf>, the W3C's
//! copy of CCITT Rec. T.81 (1992) | ISO/IEC 10918-1 : 1993 — is read
//! **twice**, once out of the text layer `tpdf text` extracts and once off
//! `tpdf render`'s pages at 200 dpi with a face supplied. The two readings
//! agree on every one of the 604 entries the tables below are built from:
//!
//! | Read | Entries | Where |
//! | --- | --- | --- |
//! | Figure A.6, the zig-zag sequence | 64 | rendered p. 30, text layer |
//! | Table K.1, luminance quantisation | 64 | rendered p. 143, text layer |
//! | Table K.2, chrominance quantisation | 64 | rendered p. 143, text layer |
//! | K.3.3.1, BITS and HUFFVAL for Tables K.3 and K.4 | 2 x (16 + 12) | rendered p. 158, text layer |
//! | K.3.3.2, BITS and HUFFVAL for Tables K.5 and K.6 | 2 x (16 + 162) | rendered pp. 158-159, text layer |
//!
//! The text layer needs the second reading rather than merely confirming the
//! first. T.81's tables are typeset with column rules that `tpdf text` emits as
//! a literal `1`, so Table K.1's first row arrives as `16111016124140151161`
//! and is only resolvable into `16 11 10 16 24 40 51 61` against the picture.
//! K.3.3's byte lists are running text and come out clean, which is why they,
//! and not Tables K.3 to K.6's typeset grids, are what
//! `the_huffman_tables_are_itu_t_t_81_annex_k_s` asserts
//! against.
//!
//! ## Published bytes and a published procedure, not a round trip
//!
//! Three of them, and all are output rather than input:
//!
//! - **Every DHT segment of a frame on Annex K's tables is K.3.3's own byte
//!   list.** B.2.4.2's payload after `Tc`/`Th` is exactly BITS followed by
//!   HUFFVAL, so the bytes K.3.3.1 and K.3.3.2 print —
//!   `X'00010501010101010100000000000000'` and the rest — appear in the
//!   encoder's output verbatim. `a_grayscale_datastream_carries_annex_k_s_
//!   published_table_bytes` finds them there. A table transcribed wrong changes
//!   those bytes and the test fails; no decoder is involved on either side.
//! - **Every DHT segment of an optimised frame is K.2's procedure over the
//!   symbols that frame codes**, and of a progressive one, over each scan's.
//!   `the_optimised_tables_are_k_2_s_over_the_symbols_the_scan_codes` and
//!   `every_progressive_scan_has_k_2_s_tables_for_its_own_symbols` read the
//!   symbols back out of the coded segments and work the procedure through on
//!   their own.
//! - **Two whole entropy-coded segments are derived from the published code
//!   words rather than from this crate.** Tables K.3 and K.5 print a code
//!   length and a binary code word per symbol, and for two images the coded
//!   bits follow from them and from A.3.3 with no implementation in the middle:
//!   a flat 8x8 mid-grey block is `DIFF = 0` then EOB, which K.3 category 0
//!   (`00`, 2 bits) and K.5 0/0 (`1010`, 4 bits) fix at `001010`, padded with
//!   1-bits per B.1.1.5 NOTE 1 to `X'2B'`; a flat block of 144 has
//!   `S00 = 8 x 16 = 128` by A.3.3 and `Sq = 128/16 = 8` by K.1, so category 4
//!   (`101`) then the four bits `1000` then EOB, giving `X'B15F'`. See
//!   `the_flat_block_datastreams_are_annex_k_s_own_code_words`.
//!
//! ## What is *not* adjudicated, said plainly
//!
//! - **No published DCT vector set adjudicates the coefficients this
//!   produces.** ITU-T T.83 | ISO/IEC 10918-2 is the compliance-test data
//!   published to do exactly that, and the data is not in the document: its
//!   clause 4.4 says it is "available on 3 diskettes" that "are included with
//!   the copy of this ITU-T Recommendation | ISO/IEC International Standard",
//!   and the Recommendation is only available through payment.
//!   `the_forward_dct_matches_a_3_3_s_equation`
//!   holds the fixed-point transform to A.3.3's equation recomputed in `f64` in
//!   the test, which is the standard's *formula* and not the standard's
//!   *numbers*; it is a real check on the implementation, and it is not T.83.
//!   `docs/features/filters.md` says the same in the same words.
//!
//! - **The decoder beside this is not itself adjudicated by anything
//!   third-party, so "held to this decoder" is worth less than it sounds.**
//!   Every fixture in `jpeg.rs`'s test module is built by that module's own
//!   `BitWriter` and `marker` helpers; `fuzz/corpus/jpeg/` is files written out
//!   of those same fixtures; `crates/tinker-pdf/tests/cbz/source/page3.jpg` is
//!   one of them; `crates/tinker-pdf/tests/jpeg_census.rs` counts *frame types*
//!   and never compares a pixel; and there is no JPEG equivalent of the
//!   PngSuite files that adjudicate `png.rs` in both directions. The round-trip
//!   tests here therefore say "round trip" in their own doc comments and claim
//!   nothing else.
//!
//! # The shape, and the two rulings that fix it
//!
//! [`JpegSource`] is [`crate::PngSource`] with a different colour enum, for the
//! reason `ccitt/encode.rs` gives at more length: a borrowed raster with an
//! explicit stride, plain numbers beside it, a free function returning
//! `Result<Vec<u8>, _>`, and a refusal enum whose variants are all a caller
//! mis-describing its own buffer. **Ruling 8** is satisfied — six integers, a
//! few enums and a byte slice cross the boundary, and no COS type or PDF name
//! is among them. **Ruling 11** does not reach here: it makes `tinker_pdf` the
//! surface for a *document*, and a raster is not one; `png_encode` is projected
//! by the facade as `Bitmap::to_png` because a facade caller holds a rendered
//! page, and if one ever wants a JPEG of a page that projection is where it
//! belongs, not a re-export.
//!
//! # Who calls this
//!
//! The facade's image pass, on a save that names a JPEG coding and the tables
//! it is quantised by (`tinker_pdf::ContinuousCodec::Jpeg`). When a lossy
//! coding is acceptable is the caller's to say, there and here.

mod optimise;
mod progressive;
#[cfg(test)]
mod tests;

use super::ZIGZAG;

/// What the caller's interleaved raster holds.
///
/// Two, because these are the two whose interpretation is published: T.871
/// clause 7 says what three components mean and clause 8 what one does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegSourceColour {
    /// One byte per pixel, written as a single-component frame with no
    /// transform.
    Gray,
    /// Three bytes per pixel, R then G then B, written as T.871 clause 7's
    /// YCbCr with a JFIF APP0 segment saying so.
    Rgb,
}

impl JpegSourceColour {
    /// Bytes per pixel in the caller's raster.
    pub fn components(self) -> u8 {
        match self {
            JpegSourceColour::Gray => 1,
            JpegSourceColour::Rgb => 3,
        }
    }
}

/// The sampling factors written into SOF0, named by the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JpegSampling {
    /// Every component at `Hi = Vi = 1`: one 8 x 8 block each per MCU.
    #[default]
    FourFourFour,
    /// Luminance at `H = V = 2`, chrominance at 1: a 16 x 16 MCU of four
    /// luminance blocks and one of each chrominance. Refused for
    /// [`JpegSourceColour::Gray`], which has no chrominance to subsample.
    FourTwoZero,
}

/// A pair of quantisation tables by name: T.81 Tables K.1 and K.2 under one
/// scaling, each entry rounded half up.
///
/// A coefficient comes back a multiple of its table's entry, at most half of it
/// away, so every preset bounds about twice the error of the one before it. The
/// module header argues at length for why there is no 1-to-100 quality number
/// instead.
///
/// ```
/// use tinker_pdf_filters::JpegPreset;
///
/// let names = JpegPreset::ALL.map(|preset| preset.name());
/// assert_eq!(names, ["annex-k-quartered", "annex-k-halved", "annex-k", "annex-k-doubled"]);
/// let halved = JpegPreset::named("annex-k-halved").ok_or("it is one of them")?;
/// assert_eq!(halved.scaling(), (1, 2));
/// // The first entries of the tables: 16 and 17 as T.81 prints them.
/// let (luminance, chrominance) = halved.tables();
/// assert_eq!((luminance[0], chrominance[0]), (8, 9));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum JpegPreset {
    /// A quarter of the printed values.
    AnnexKQuartered,
    /// Half of them, the one other setting T.81 names: K.1's "if these
    /// quantization values are divided by 2, the resulting reconstructed image
    /// is usually nearly indistinguishable from the source image".
    AnnexKHalved,
    /// The tables exactly as printed.
    #[default]
    AnnexK,
    /// Twice the printed values.
    AnnexKDoubled,
}

impl JpegPreset {
    /// Every preset, the finest tables first.
    pub const ALL: [JpegPreset; 4] = [
        JpegPreset::AnnexKQuartered,
        JpegPreset::AnnexKHalved,
        JpegPreset::AnnexK,
        JpegPreset::AnnexKDoubled,
    ];

    /// The name a command line or a settings file spells it by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            JpegPreset::AnnexKQuartered => "annex-k-quartered",
            JpegPreset::AnnexKHalved => "annex-k-halved",
            JpegPreset::AnnexK => "annex-k",
            JpegPreset::AnnexKDoubled => "annex-k-doubled",
        }
    }

    /// The preset of that name.
    #[must_use]
    pub fn named(name: &str) -> Option<JpegPreset> {
        JpegPreset::ALL
            .into_iter()
            .find(|preset| preset.name() == name)
    }

    /// What the printed tables are multiplied by and then divided by.
    #[must_use]
    pub fn scaling(self) -> (u8, u8) {
        match self {
            JpegPreset::AnnexKQuartered => (1, 4),
            JpegPreset::AnnexKHalved => (1, 2),
            JpegPreset::AnnexK => (1, 1),
            JpegPreset::AnnexKDoubled => (2, 1),
        }
    }

    /// The luminance table and the chrominance one, in natural row-major order.
    #[must_use]
    pub fn tables(self) -> ([u8; 64], [u8; 64]) {
        let (by, over) = self.scaling();
        let (by, over) = (u16::from(by), u16::from(over));
        // The printed entries run from 10 to 121, so under every scaling here
        // they stay in B.2.4.1's 1 to 255.
        let scaled = |entry: u8| ((2 * u16::from(entry) * by + over) / (2 * over)) as u8;
        (
            ANNEX_K1_LUMINANCE.map(scaled),
            ANNEX_K2_CHROMINANCE.map(scaled),
        )
    }
}

/// Which quantisation tables to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegQuantisation {
    /// T.81 Tables K.1 and K.2, as printed or under one of the scalings that
    /// have a name.
    Preset(JpegPreset),
    /// The caller's own tables, in natural row-major order — *not* zig-zag;
    /// the zig-zag B.2.4.1 requires in the DQT segment is applied here.
    ///
    /// Every element must be 1 to 255. A grayscale source uses `luminance` and
    /// ignores `chrominance`.
    Tables {
        luminance: [u8; 64],
        chrominance: [u8; 64],
    },
}

/// Tables K.1 and K.2 as printed.
impl Default for JpegQuantisation {
    fn default() -> Self {
        JpegQuantisation::Preset(JpegPreset::default())
    }
}

/// Which Huffman tables the frame carries and is coded with.
///
/// Every decoder reads either, and the coefficients are the same under both;
/// what differs is how many bits they take.
///
/// ```
/// use tinker_pdf_filters::{jpeg_decode, jpeg_encode, JpegHuffman, JpegOptions};
/// use tinker_pdf_filters::{JpegSource, JpegSourceColour};
///
/// // A square of grey that grows lighter from left to right.
/// let data: Vec<u8> = (0..64 * 64u32).map(|at| (at % 64 * 4) as u8).collect();
/// let colour = JpegSourceColour::Gray;
/// let source = JpegSource { width: 64, height: 64, colour, stride: 64, data: &data };
/// let coded = |huffman| jpeg_encode(&source, &JpegOptions { huffman, ..JpegOptions::default() });
/// let (printed, own) = (coded(JpegHuffman::AnnexK)?, coded(JpegHuffman::Optimised)?);
/// assert!(own.len() < printed.len());
/// let samples = |file: &[u8]| jpeg_decode(file, 1 << 16).map(|image| image.data);
/// assert_eq!(samples(&own).ok(), samples(&printed).ok());
/// # Ok::<(), tinker_pdf_filters::JpegEncodeError>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JpegHuffman {
    /// T.81 Tables K.3 to K.6 exactly as printed, which code every image.
    #[default]
    AnnexK,
    /// Tables of the frame's own symbols, by T.81 K.2's procedure, and of each
    /// scan's own in a progressive frame. The coefficients are kept, two bytes
    /// each, and coded twice: once to count what the tables are built from,
    /// and once with them.
    Optimised,
}

/// Which of T.81's processes codes the frame.
///
/// The coefficients are the same under both, and so is every decoded sample;
/// what differs is the order they come in.
///
/// ```
/// use tinker_pdf_filters::{jpeg_encode, JpegOptions, JpegProcess, JpegSource, JpegSourceColour};
///
/// let colour = JpegSourceColour::Rgb;
/// let source = JpegSource { width: 1, height: 1, colour, stride: 3, data: &[200, 30, 40] };
/// // The marker of the frame's header, 0xFFC0 or 0xFFC2, and how many scans follow it.
/// let marked = |process: JpegProcess| {
///     let file = jpeg_encode(&source, &JpegOptions { process, ..JpegOptions::default() })?;
///     let count = |marker: u8| file.windows(2).filter(|two| *two == [0xFF, marker]).count();
///     Ok((count(0xC0), count(0xC2), count(0xDA)))
/// };
/// assert_eq!(marked(JpegProcess::Baseline)?, (1, 0, 1));
/// assert_eq!(marked(JpegProcess::Progressive)?.1, 1);
/// # Ok::<(), tinker_pdf_filters::JpegEncodeError>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JpegProcess {
    /// The baseline sequential process: one scan, a block whole at a time.
    #[default]
    Baseline,
    /// The progressive process (Annex G): the whole image in every scan,
    /// coarse first, by the script the module header describes. The
    /// coefficients are kept, two bytes each, for the scans to run over.
    Progressive,
}

/// Everything about the encode that is not the pixels.
#[derive(Clone, Copy, Debug, Default)]
pub struct JpegOptions {
    pub quantisation: JpegQuantisation,
    pub sampling: JpegSampling,
    /// T.81 4.10's restart interval, in MCUs. Zero writes no DRI segment and
    /// no RST markers. An MCU is what A.2 makes it for each scan: where a
    /// progressive frame scans a component alone, one block.
    pub restart_interval: u16,
    pub huffman: JpegHuffman,
    pub process: JpegProcess,
}

/// An interleaved 8-bit raster, and where its rows begin.
///
/// Borrowed for [`crate::PngSource`]'s reason: the caller already holds the
/// pixels.
#[derive(Clone, Copy, Debug)]
pub struct JpegSource<'a> {
    pub width: u32,
    pub height: u32,
    pub colour: JpegSourceColour,
    /// Bytes from the start of one row to the start of the next. At least
    /// `width x colour.components()`; more means the buffer is padded and the
    /// tail of each row is not read.
    pub stride: usize,
    pub data: &'a [u8],
}

/// Why a raster could not be encoded. Every variant is the caller describing
/// its own buffer or its own intent wrongly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpegEncodeError {
    /// Zero, or past B.2.2's `X`/`Y` ceiling of 65 535.
    BadDimensions { width: u32, height: u32 },
    /// The stride is shorter than one row of pixels.
    ShortStride { stride: usize, row_bytes: u64 },
    /// The buffer ends before the last row does.
    ShortData { have: usize, need: u64 },
    /// A quantisation table element outside B.2.4.1's 1 to 255 at `Pq = 0`.
    ZeroQuantiser { chrominance: bool, index: usize },
    /// 4:2:0 asked of a one-component image, which has nothing to subsample.
    SubsampledGrayscale,
}

impl core::fmt::Display for JpegEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::BadDimensions { width, height } => {
                write!(f, "{width} x {height} is not an encodable image")
            }
            Self::ShortStride { stride, row_bytes } => {
                write!(f, "a stride of {stride} for rows of {row_bytes} bytes")
            }
            Self::ShortData { have, need } => {
                write!(f, "{have} bytes of raster, {need} needed")
            }
            Self::ZeroQuantiser { chrominance, index } => {
                let which = if *chrominance {
                    "chrominance"
                } else {
                    "luminance"
                };
                write!(f, "{which} quantiser element {index} is zero")
            }
            Self::SubsampledGrayscale => {
                write!(f, "4:2:0 asked of a single-component image")
            }
        }
    }
}

impl std::error::Error for JpegEncodeError {}

/// B.2.2's ceiling on `X` and `Y`, which are two bytes each.
const MAX_DIMENSION: u32 = 65_535;

/// T.81 Table K.1, the luminance quantisation table, in natural order.
///
/// Read twice from `T-REC-T.81`; see the module header's table.
pub(super) const ANNEX_K1_LUMINANCE: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, //
    12, 12, 14, 19, 26, 58, 60, 55, //
    14, 13, 16, 24, 40, 57, 69, 56, //
    14, 17, 22, 29, 51, 87, 80, 62, //
    18, 22, 37, 56, 68, 109, 103, 77, //
    24, 35, 55, 64, 81, 104, 113, 92, //
    49, 64, 78, 87, 103, 121, 120, 101, //
    72, 92, 95, 98, 112, 100, 103, 99,
];

/// T.81 Table K.2, the chrominance quantisation table, in natural order.
pub(super) const ANNEX_K2_CHROMINANCE: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, //
    18, 21, 26, 66, 99, 99, 99, 99, //
    24, 26, 56, 99, 99, 99, 99, 99, //
    47, 66, 99, 99, 99, 99, 99, 99, //
    99, 99, 99, 99, 99, 99, 99, 99, //
    99, 99, 99, 99, 99, 99, 99, 99, //
    99, 99, 99, 99, 99, 99, 99, 99, //
    99, 99, 99, 99, 99, 99, 99, 99,
];

/// A Huffman table as B.2.4.2 carries it: sixteen code-length counts, then the
/// values, longest-code last. The constants below are literally K.3.3's
/// published byte lists.
#[derive(Clone, Copy)]
pub(super) struct HuffSpec<'a> {
    pub(super) bits: [u8; 16],
    pub(super) values: &'a [u8],
}

/// T.81 Table K.3, luminance DC. K.3.3.1's first byte list.
pub(super) const ANNEX_K3_DC_LUMA: HuffSpec<'static> = HuffSpec {
    bits: [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0],
    values: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
};

/// T.81 Table K.4, chrominance DC. K.3.3.1's second byte list.
pub(super) const ANNEX_K4_DC_CHROMA: HuffSpec<'static> = HuffSpec {
    bits: [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0],
    values: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
};

/// T.81 Table K.5, luminance AC. K.3.3.2's first byte list, 162 values.
pub(super) const ANNEX_K5_AC_LUMA: HuffSpec<'static> = HuffSpec {
    bits: [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D],
    values: &[
        0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61,
        0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52,
        0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25,
        0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44, 0x45,
        0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64,
        0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83,
        0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6,
        0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA, 0xD2, 0xD3,
        0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8,
        0xE9, 0xEA, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
    ],
};

/// T.81 Table K.6, chrominance AC. K.3.3.2's second byte list, 162 values.
pub(super) const ANNEX_K6_AC_CHROMA: HuffSpec<'static> = HuffSpec {
    bits: [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
    values: &[
        0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61,
        0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33,
        0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16, 0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18,
        0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x43, 0x44,
        0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63,
        0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A,
        0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97,
        0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4,
        0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA,
        0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7,
        0xE8, 0xE9, 0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
    ],
};

/// One symbol's code word: the code in the low `length` bits.
#[derive(Clone, Copy, Default)]
pub(super) struct Code {
    pub(super) bits: u16,
    pub(super) length: u8,
}

/// The canonical code words of a table, indexed by symbol value.
///
/// This is Annex C's procedure — Figures C.1 to C.3 — run forwards: codes are
/// assigned in increasing length, and within a length in HUFFVAL order,
/// starting at zero and shifting left at each length boundary. It is the same
/// assignment `HuffmanTable::build` inverts, written out here rather
/// than shared with it because the two want opposite indexings and a shared
/// intermediate would be a third representation to keep honest.
pub(super) fn canonical_codes(spec: &HuffSpec<'_>) -> [Code; 256] {
    let mut table = [Code::default(); 256];
    let mut code = 0u16;
    let mut index = 0usize;
    for length in 1..=16u8 {
        let count = usize::from(spec.bits.get(usize::from(length) - 1).copied().unwrap_or(0));
        for _ in 0..count {
            if let Some(&value) = spec.values.get(index) {
                if let Some(slot) = table.get_mut(usize::from(value)) {
                    *slot = Code { bits: code, length };
                }
            }
            index += 1;
            code = code.wrapping_add(1);
        }
        code <<= 1;
    }
    table
}

/// T.871 clause 7's exact forward transform, in 1/65536.
///
/// `[0..3]` are `0.299`, `0.587` and `0.114`; `[3]` is `1 / 1.772` and `[4]` is
/// `1 / 1.402`. Computed from the published decimals rather than written out,
/// for `COS_TABLE`'s reason: a constant that is derived cannot drift
/// from the formula it is supposed to be.
static YCBCR: std::sync::LazyLock<[i64; 5]> = std::sync::LazyLock::new(|| {
    let scale = 65_536.0f64;
    [
        (0.299 * scale).round() as i64,
        (0.587 * scale).round() as i64,
        (0.114 * scale).round() as i64,
        (scale / 1.772).round() as i64,
        (scale / 1.402).round() as i64,
    ]
});

/// Rounds `value / 2^bits` to nearest, ties away from zero.
fn round_shift(value: i64, bits: u32) -> i64 {
    let half = 1i64 << (bits - 1);
    if value >= 0 {
        (value + half) >> bits
    } else {
        -((-value + half) >> bits)
    }
}

/// Rounds `value / divisor` to nearest, ties away from zero. `divisor > 0`.
fn round_div(value: i64, divisor: i64) -> i64 {
    if value >= 0 {
        (value + divisor / 2) / divisor
    } else {
        -((-value + divisor / 2) / divisor)
    }
}

/// One pixel's `(Y, Cb, Cr)` by T.871 clause 7.
pub(super) fn rgb_to_ycbcr(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let k = &*YCBCR;
    let (kr, kg, kb) = (
        k.first().copied().unwrap_or(0),
        k.get(1).copied().unwrap_or(0),
        k.get(2).copied().unwrap_or(0),
    );
    // `luma` is Y at 1/65536, unrounded: the two chrominance equations are
    // built on the unrounded Y, which is what makes them the exact form rather
    // than the four-decimal one.
    let luma = kr * i64::from(r) + kg * i64::from(g) + kb * i64::from(b);
    let y = round_shift(luma, 16).clamp(0, 255) as u8;

    let cb_num = (i64::from(b) << 16) - luma;
    let cr_num = (i64::from(r) << 16) - luma;
    let cb = (round_shift(cb_num * k.get(3).copied().unwrap_or(0), 32) + 128).clamp(0, 255) as u8;
    let cr = (round_shift(cr_num * k.get(4).copied().unwrap_or(0), 32) + 128).clamp(0, 255) as u8;
    (y, cb, cr)
}

/// A.3.3's FDCT followed by A.3.4's quantisation, in one rounding.
///
/// `samples` are already level-shifted by A.3.1. The output is in **zig-zag
/// order** — `out[k]` is the coefficient A.6's scan visits `k`th — which is the
/// order F.1.2 codes in and the order `finish` reads back.
///
/// The cosines are `COS_TABLE`, which already carries `C(u)/2`, so
/// `S_vu` is the plain separable product: `(1/4) Cu Cv` is `(Cu/2)(Cv/2)`. Two
/// passes at 1/16384 leave the sum at 1/2^28, and the quantiser divides that
/// once rather than twice, so there is exactly one rounding between the
/// equation and the coded integer.
pub(super) fn forward_dct_quantise(samples: &[i32; 64], quant: &[u8; 64], out: &mut [i32; 64]) {
    let cos = &*super::COS_TABLE;

    // Pass one, over x: `rows[y][u] = sum_x s_yx T[x][u]`, at 1/16384.
    let mut rows = [0i64; 64];
    for y in 0..8usize {
        for u in 0..8usize {
            let mut sum = 0i64;
            for x in 0..8usize {
                let sample = samples.get(y * 8 + x).copied().unwrap_or(0);
                if sample == 0 {
                    continue;
                }
                let c = cos.get(x * 8 + u).copied().unwrap_or(0);
                sum += i64::from(sample) * i64::from(c);
            }
            if let Some(slot) = rows.get_mut(y * 8 + u) {
                *slot = sum;
            }
        }
    }

    // Pass two, over y, straight into zig-zag order and through the quantiser.
    for (k, &natural) in ZIGZAG.iter().enumerate() {
        let (v, u) = (natural / 8, natural % 8);
        let mut sum = 0i64;
        for y in 0..8usize {
            let value = rows.get(y * 8 + u).copied().unwrap_or(0);
            if value == 0 {
                continue;
            }
            let c = cos.get(y * 8 + v).copied().unwrap_or(0);
            sum += value * i64::from(c);
        }
        // 2^28 from the two 1/16384 passes, times the quantiser. `q` is at
        // least 1: `quantisation_tables` refuses a zero before anything is
        // coded.
        let q = i64::from(quant.get(natural).copied().unwrap_or(1)).max(1);
        let coefficient = round_div(sum, q << 28);
        if let Some(slot) = out.get_mut(k) {
            // Clamped to what Annex K's tables can code. **This clamp is
            // unreachable**: `no_quantiser_can_push_a_coefficient_past_annex_k`
            // enumerates the worst-case sample pattern for every one of the 64
            // coefficients at the finest legal quantiser and finds the largest
            // magnitude is 1 020 for an AC coefficient and 1 024 for the DC
            // one, inside K.5's size 10 and K.3's category 11. It is here so
            // that a later 12-bit path degrades to a coarse coefficient rather
            // than to a code word that does not exist (ruling 1).
            *slot = coefficient.clamp(-32_767, 32_767) as i32;
        }
    }
}

/// The magnitude category of F.1.2.1.1 and Table F.1: how many bits `|value|`
/// needs. Zero for zero.
pub(super) fn category(value: i32) -> u8 {
    if value == 0 {
        0
    } else {
        (32 - value.unsigned_abs().leading_zeros()) as u8
    }
}

/// F.1.2.1.1's additional bits: the low `size` bits of `value` when it is
/// positive, of `value - 1` when it is negative.
fn magnitude_bits(value: i32, size: u8) -> u16 {
    let raw = if value >= 0 { value } else { value - 1 };
    let mask = if size >= 16 {
        0xFFFFu32
    } else {
        (1u32 << size) - 1
    };
    ((raw as u32) & mask) as u16
}

/// Accumulates entropy-coded bits, stuffing per F.1.2.3 as it goes.
struct BitWriter {
    out: Vec<u8>,
    /// The bits not yet written, in its low `count` bits.
    accumulator: u32,
    /// Under eight between pushes.
    count: u32,
}

impl BitWriter {
    /// A writer that goes on from the end of `out`, on a byte boundary.
    fn after(out: Vec<u8>) -> BitWriter {
        BitWriter {
            out,
            accumulator: 0,
            count: 0,
        }
    }

    /// The low `length` bits of `bits`, at most sixteen of them.
    fn push(&mut self, bits: u16, length: u8) {
        let length = u32::from(length.min(16));
        self.accumulator = (self.accumulator << length) | (u32::from(bits) & ((1 << length) - 1));
        self.count += length;
        while self.count >= 8 {
            self.count -= 8;
            let byte = (self.accumulator >> self.count) as u8;
            self.out.push(byte);
            // F.1.2.3: an X'FF' in the entropy-coded segment is followed by a
            // stuffed zero, so that no marker can be read out of it.
            if byte == 0xFF {
                self.out.push(0x00);
            }
        }
    }

    fn code(&mut self, code: Code) {
        self.push(code.bits, code.length);
    }

    /// B.1.1.5 NOTE 1: pad the final byte of a segment with 1-bits. A byte of
    /// all ones so produced is itself stuffed, which [`Self::push`] does.
    fn pad_to_byte(&mut self) {
        if self.count != 0 {
            self.push(0xFF, (8 - self.count) as u8);
        }
    }
}

/// What a scan codes into: a count of its symbols, or its segment.
///
/// One function codes a scan into either, so the symbols counted are the
/// symbols written.
trait Sink {
    /// A DC difference's category, under the DC table at `table`.
    fn dc(&mut self, table: u8, category: u8);
    /// A run and a size, or a code that stands for no coefficient, under the
    /// AC table at `table`.
    fn ac(&mut self, table: u8, symbol: u8);
    /// The low `size` bits of `value`, as they are.
    fn bits(&mut self, value: u16, size: u8);
    /// The end of the restart interval `index`, counted from zero.
    fn restart(&mut self, index: usize);
}

/// The times a scan codes each symbol, for the two DC and the two AC tables.
struct Counts {
    dc: [[u64; 256]; 2],
    ac: [[u64; 256]; 2],
}

impl Counts {
    fn new() -> Counts {
        Counts {
            dc: [[0; 256]; 2],
            ac: [[0; 256]; 2],
        }
    }

    /// K.2's tables for the symbols counted.
    fn tables(&self) -> BuiltTables {
        BuiltTables {
            dc: self.dc.each_ref().map(optimise::table),
            ac: self.ac.each_ref().map(optimise::table),
        }
    }

    fn count(tables: &mut [[u64; 256]; 2], table: u8, symbol: u8) {
        if let Some(count) = tables
            .get_mut(usize::from(table))
            .and_then(|table| table.get_mut(usize::from(symbol)))
        {
            *count += 1;
        }
    }
}

impl Sink for Counts {
    fn dc(&mut self, table: u8, category: u8) {
        Counts::count(&mut self.dc, table, category);
    }

    fn ac(&mut self, table: u8, symbol: u8) {
        Counts::count(&mut self.ac, table, symbol);
    }

    fn bits(&mut self, _: u16, _: u8) {}

    fn restart(&mut self, _: usize) {}
}

/// The Huffman tables a scan is coded with, by destination: 0 for luminance, 1
/// for chrominance. One the scan never asks for may have no codes.
struct Tables<'a> {
    dc: [HuffSpec<'a>; 2],
    ac: [HuffSpec<'a>; 2],
}

/// The tables K.2 builds for a scan.
struct BuiltTables {
    dc: [optimise::Built; 2],
    ac: [optimise::Built; 2],
}

impl BuiltTables {
    fn specs(&self) -> Tables<'_> {
        Tables {
            dc: self.dc.each_ref().map(optimise::Built::spec),
            ac: self.ac.each_ref().map(optimise::Built::spec),
        }
    }
}

/// T.81 Tables K.3 to K.6.
const ANNEX_K_TABLES: Tables<'static> = Tables {
    dc: [ANNEX_K3_DC_LUMA, ANNEX_K4_DC_CHROMA],
    ac: [ANNEX_K5_AC_LUMA, ANNEX_K6_AC_CHROMA],
};

/// A scan's entropy-coded segment.
struct Segment {
    writer: BitWriter,
    dc: [[Code; 256]; 2],
    ac: [[Code; 256]; 2],
}

impl Segment {
    /// A segment coded with `tables`, after `out`.
    fn after(out: Vec<u8>, tables: &Tables<'_>) -> Segment {
        Segment {
            writer: BitWriter::after(out),
            dc: tables.dc.each_ref().map(canonical_codes),
            ac: tables.ac.each_ref().map(canonical_codes),
        }
    }

    fn write(&mut self, code: Option<Code>) {
        if let Some(code) = code {
            self.writer.code(code);
        }
    }

    /// The datastream with the segment at its end, whole bytes of it.
    fn finish(mut self) -> Vec<u8> {
        self.writer.pad_to_byte();
        self.writer.out
    }
}

/// The code `symbol` has in the table at `table`.
fn code_of(tables: &[[Code; 256]; 2], table: u8, symbol: u8) -> Option<Code> {
    tables
        .get(usize::from(table))
        .and_then(|codes| codes.get(usize::from(symbol)))
        .copied()
}

impl Sink for Segment {
    fn dc(&mut self, table: u8, category: u8) {
        self.write(code_of(&self.dc, table, category));
    }

    fn ac(&mut self, table: u8, symbol: u8) {
        self.write(code_of(&self.ac, table, symbol));
    }

    fn bits(&mut self, value: u16, size: u8) {
        self.writer.push(value, size);
    }

    /// F.1.2.3 and 4.10: the interval ends on a byte boundary, and the marker
    /// follows, RST0 to RST7 in turn.
    fn restart(&mut self, index: usize) {
        self.writer.pad_to_byte();
        self.writer.out.push(0xFF);
        self.writer.out.push(0xD0 + (index % 8) as u8);
    }
}

/// One component of a frame: what its headers say of it, and its blocks.
#[derive(Clone, Copy)]
struct Component {
    /// Component identifier written into the frame and scan headers.
    id: u8,
    h: usize,
    v: usize,
    /// Quantisation and Huffman destination: 0 for luminance, 1 otherwise.
    table: u8,
    /// Blocks across its plane, those that complete the MCUs included.
    across: usize,
    /// The blocks its own samples reach, across and down.
    own: (usize, usize),
}

/// One component's samples, padded to whole blocks.
struct Plane {
    component: Component,
    data: Vec<u8>,
}

/// A frame's quantisation tables in natural order, by destination.
type Quantisers = [[u8; 64]; 2];

/// The quantised coefficients of the block at (`bx`, `by`) of `plane`, in
/// zig-zag order.
fn transform(plane: &Plane, quantisers: &Quantisers, bx: usize, by: usize) -> [i32; 64] {
    let width = plane.component.across * 8;
    let mut samples = [0i32; 64];
    for (y, line) in samples.chunks_exact_mut(8).enumerate() {
        let at = (by * 8 + y) * width + bx * 8;
        let row = plane.data.get(at..at + 8).unwrap_or(&[128; 8]);
        for (slot, &value) in line.iter_mut().zip(row) {
            // A.3.1's level shift, `2^(P-1)` with `P = 8`.
            *slot = i32::from(value) - 128;
        }
    }
    let mut coefficients = [0i32; 64];
    let table = usize::from(plane.component.table).min(1);
    forward_dct_quantise(&samples, &quantisers[table], &mut coefficients);
    coefficients
}

/// Where a scan takes its blocks from.
trait Blocks {
    /// The quantised coefficients of the block at (`bx`, `by`) of the
    /// component at `component`, in zig-zag order.
    fn block(&mut self, component: usize, bx: usize, by: usize) -> [i32; 64];
}

/// Blocks transformed as the scan reaches them, and not kept.
struct Passing<'a> {
    planes: &'a [Plane],
    quantisers: &'a Quantisers,
}

impl Blocks for Passing<'_> {
    fn block(&mut self, component: usize, bx: usize, by: usize) -> [i32; 64] {
        self.planes
            .get(component)
            .map_or([0; 64], |plane| transform(plane, self.quantisers, bx, by))
    }
}

/// Every block of the frame, transformed once and kept at two bytes a
/// coefficient.
struct Kept {
    /// Each component's blocks across, and its coefficients.
    components: Vec<(usize, Vec<i16>)>,
}

impl Kept {
    /// The blocks of `planes`, whose samples go as their coefficients come.
    fn of(planes: Vec<Plane>, quantisers: &Quantisers) -> Kept {
        let keep = |plane: Plane| {
            let across = plane.component.across;
            let blocks = plane.data.len() / 64;
            let mut kept = Vec::with_capacity(blocks * 64);
            for at in 0..blocks {
                let block = transform(&plane, quantisers, at % across, at / across);
                // `forward_dct_quantise` clamps to what sixteen bits hold.
                kept.extend(block.iter().map(|&value| value as i16));
            }
            (across, kept)
        };
        Kept {
            components: planes.into_iter().map(keep).collect(),
        }
    }
}

impl Blocks for Kept {
    fn block(&mut self, component: usize, bx: usize, by: usize) -> [i32; 64] {
        let mut out = [0i32; 64];
        if let Some((across, kept)) = self.components.get(component) {
            let at = (by * across + bx) * 64;
            for (slot, &value) in out.iter_mut().zip(kept.get(at..at + 64).unwrap_or(&[])) {
                *slot = i32::from(value);
            }
        }
        out
    }
}

/// The frame's MCUs, across and down, and the interval between restarts.
#[derive(Clone, Copy)]
struct Grid {
    mcus: (usize, usize),
    restart_interval: usize,
}

/// What a scan comes to next.
enum Next {
    /// The end of the restart interval `0`, counted from zero.
    Restart(usize),
    /// A block of the component at `component`, coded with the tables at
    /// `table`.
    Block {
        component: usize,
        table: u8,
        bx: usize,
        by: usize,
    },
}

/// Takes `visit` over a scan of `parts` in the order of A.2: an MCU at a time
/// when they are several, and the component's own blocks, each an MCU and none
/// that only completes the frame's, when there is one.
fn walk(components: &[Component], parts: &[usize], grid: Grid, mut visit: impl FnMut(Next)) {
    let alone = match parts {
        [only] => components.get(*only),
        _ => None,
    };
    let (across, down) = alone.map_or(grid.mcus, |component| component.own);
    for mcu in 0..across * down {
        if grid.restart_interval != 0 && mcu != 0 && mcu % grid.restart_interval == 0 {
            visit(Next::Restart(mcu / grid.restart_interval - 1));
        }
        let (mx, my) = (mcu % across, mcu / across);
        for &at in parts {
            let Some(component) = components.get(at) else {
                continue;
            };
            let (h, v) = match alone {
                Some(_) => (1, 1),
                None => (component.h, component.v),
            };
            for by in my * v..(my + 1) * v {
                for bx in mx * h..(mx + 1) * h {
                    visit(Next::Block {
                        component: at,
                        table: component.table,
                        bx,
                        by,
                    });
                }
            }
        }
    }
}

/// Codes a sequential frame's one scan (F.1.2): every component's blocks, and
/// the whole of each.
fn sequential_scan(
    components: &[Component],
    blocks: &mut impl Blocks,
    grid: Grid,
    sink: &mut impl Sink,
) {
    let mut predictors = [0i32; 3];
    let every: Vec<usize> = (0..components.len()).collect();
    walk(components, &every, grid, |next| match next {
        Next::Restart(index) => {
            // F.1.2.3 and 4.10: every DC predictor goes back to zero.
            sink.restart(index);
            predictors = [0; 3];
        }
        Next::Block {
            component,
            table,
            bx,
            by,
        } => {
            let block = blocks.block(component, bx, by);
            if let Some(predictor) = predictors.get_mut(component) {
                encode_block(sink, &block, block[0] - *predictor, table);
                *predictor = block[0];
            }
        }
    });
}

/// A.2.4's completion of partial MCUs, by the NOTE's replication.
///
/// The source occupies the top-left `src_w x src_h` of a `dst_w x dst_h` plane;
/// every column past `src_w` repeats column `src_w - 1`, and every row past
/// `src_h` repeats row `src_h - 1`. Corner samples therefore come from the
/// bottom-right source pixel, which is what replicating a column and then a
/// line gives.
pub(super) fn pad_plane(data: &mut [u8], dst_w: usize, dst_h: usize, src_w: usize, src_h: usize) {
    if src_w == 0 || src_h == 0 {
        return;
    }
    for y in 0..src_h {
        let edge = data.get(y * dst_w + src_w - 1).copied().unwrap_or(0);
        for x in src_w..dst_w {
            if let Some(slot) = data.get_mut(y * dst_w + x) {
                *slot = edge;
            }
        }
    }
    for y in src_h..dst_h {
        // The bottom line is the last *source* line, already column-padded.
        let (head, tail) = data.split_at_mut(y * dst_w);
        let Some(source) = head.get((src_h - 1) * dst_w..(src_h - 1) * dst_w + dst_w) else {
            continue;
        };
        if let Some(row) = tail.get_mut(..dst_w) {
            row.copy_from_slice(source);
        }
    }
}

/// The two tables, natural order, checked against B.2.4.1's range.
fn quantisation_tables(quantisation: &JpegQuantisation) -> Result<Quantisers, JpegEncodeError> {
    let (luma, chroma) = match quantisation {
        JpegQuantisation::Preset(preset) => preset.tables(),
        JpegQuantisation::Tables {
            luminance,
            chrominance,
        } => (*luminance, *chrominance),
    };
    for (index, &value) in luma.iter().enumerate() {
        if value == 0 {
            return Err(JpegEncodeError::ZeroQuantiser {
                chrominance: false,
                index,
            });
        }
    }
    for (index, &value) in chroma.iter().enumerate() {
        if value == 0 {
            return Err(JpegEncodeError::ZeroQuantiser {
                chrominance: true,
                index,
            });
        }
    }
    Ok([luma, chroma])
}

fn marker(out: &mut Vec<u8>, code: u8, body: &[u8]) {
    out.push(0xFF);
    out.push(code);
    let length = body.len() + 2;
    out.push((length >> 8) as u8);
    out.push((length & 0xFF) as u8);
    out.extend_from_slice(body);
}

/// B.2.4.1's DQT: `Pq = 0`, `Tq`, then 64 elements **in zig-zag order**.
fn dqt(out: &mut Vec<u8>, destination: u8, table: &[u8; 64]) {
    let mut body = Vec::with_capacity(65);
    body.push(destination & 0x0F);
    for &natural in ZIGZAG.iter() {
        body.push(table.get(natural).copied().unwrap_or(1));
    }
    marker(out, 0xDB, &body);
}

/// B.2.4.2's DHT: `Tc`/`Th`, then BITS, then HUFFVAL — which for Annex K's
/// tables is K.3.3's published byte list verbatim.
fn dht(out: &mut Vec<u8>, class: u8, destination: u8, spec: &HuffSpec<'_>) {
    let mut body = Vec::with_capacity(1 + 16 + spec.values.len());
    body.push(((class & 0x0F) << 4) | (destination & 0x0F));
    body.extend_from_slice(&spec.bits);
    body.extend_from_slice(spec.values);
    marker(out, 0xC4, &body);
}

/// Writes one complete JPEG interchange datastream.
///
/// # Errors
/// Any [`JpegEncodeError`]; all of them are a caller describing its own buffer
/// or its own intent wrongly, and none can arise from the pixels.
pub fn jpeg_encode(
    source: &JpegSource<'_>,
    options: &JpegOptions,
) -> Result<Vec<u8>, JpegEncodeError> {
    let (width, height) = (source.width, source.height);
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(JpegEncodeError::BadDimensions { width, height });
    }
    if options.sampling == JpegSampling::FourTwoZero && source.colour == JpegSourceColour::Gray {
        return Err(JpegEncodeError::SubsampledGrayscale);
    }

    // In `u64` throughout and compared before anything is converted, for
    // `png_encode`'s reason: on a 32-bit target `width x components` overflows
    // a `usize` while still being a width B.2.2 permits.
    let row_bytes = u64::from(width) * u64::from(source.colour.components());
    if (source.stride as u64) < row_bytes {
        return Err(JpegEncodeError::ShortStride {
            stride: source.stride,
            row_bytes,
        });
    }
    let need = (source.stride as u64)
        .saturating_mul(u64::from(height) - 1)
        .saturating_add(row_bytes);
    if (source.data.len() as u64) < need {
        return Err(JpegEncodeError::ShortData {
            have: source.data.len(),
            need,
        });
    }

    let quantisers = quantisation_tables(&options.quantisation)?;

    let mcu = match options.sampling {
        JpegSampling::FourFourFour => 8usize,
        JpegSampling::FourTwoZero => 16usize,
    };
    let (src_w, src_h) = (width as usize, height as usize);
    let grid = Grid {
        mcus: (src_w.div_ceil(mcu), src_h.div_ceil(mcu)),
        restart_interval: usize::from(options.restart_interval),
    };
    let planes = build_planes(
        source,
        options,
        grid.mcus.0 * mcu,
        grid.mcus.1 * mcu,
        src_w,
        src_h,
    );
    let components: Vec<Component> = planes.iter().map(|plane| plane.component).collect();

    let mut out = Vec::new();
    out.extend_from_slice(&[0xFF, 0xD8]); // SOI

    // T.871 clause 10.1's APP0, written only where it says something: a
    // three-component frame whose components are that Recommendation's YCbCr.
    // Version 1.01, no density units, no thumbnail.
    if source.colour == JpegSourceColour::Rgb {
        marker(
            &mut out,
            0xE0,
            &[
                b'J', b'F', b'I', b'F', 0x00, // identifier
                0x01, 0x01, // version 1.01
                0x00, // units: none, the ratio only
                0x00, 0x01, 0x00, 0x01, // 1 : 1
                0x00, 0x00, // no thumbnail
            ],
        );
    }
    for (destination, table) in (0u8..).zip(&quantisers) {
        if uses(&components, destination) {
            dqt(&mut out, destination, table);
        }
    }
    let code = match options.process {
        JpegProcess::Baseline => 0xC0,
        JpegProcess::Progressive => 0xC2,
    };
    frame_header(&mut out, code, (width, height), &components);

    let mut out = match (options.process, options.huffman) {
        (JpegProcess::Progressive, huffman) => {
            let mut blocks = Kept::of(planes, &quantisers);
            progressive::segments(out, &components, &mut blocks, grid, huffman)
        }
        (JpegProcess::Baseline, JpegHuffman::AnnexK) => {
            let mut blocks = Passing {
                planes: &planes,
                quantisers: &quantisers,
            };
            sequential_segments(out, &components, &mut blocks, grid, &ANNEX_K_TABLES)
        }
        (JpegProcess::Baseline, JpegHuffman::Optimised) => {
            let mut blocks = Kept::of(planes, &quantisers);
            let mut counts = Counts::new();
            sequential_scan(&components, &mut blocks, grid, &mut counts);
            let built = counts.tables();
            sequential_segments(out, &components, &mut blocks, grid, &built.specs())
        }
    };
    out.extend_from_slice(&[0xFF, 0xD9]); // EOI
    Ok(out)
}

/// Whether any of `components` takes its tables from `destination`.
fn uses(components: &[Component], destination: u8) -> bool {
    components.iter().any(|c| c.table == destination)
}

/// A sequential frame from its Huffman tables on: the tables, the restart
/// interval, and the one scan coded with them.
fn sequential_segments(
    mut out: Vec<u8>,
    components: &[Component],
    blocks: &mut impl Blocks,
    grid: Grid,
    tables: &Tables<'_>,
) -> Vec<u8> {
    define_tables(&mut out, components, tables);
    restart_definition(&mut out, grid.restart_interval);
    // The whole spectrum and no successive approximation -- which is what
    // makes it baseline.
    let parts: Vec<(u8, u8, u8)> = components
        .iter()
        .map(|c| (c.id, c.table, c.table))
        .collect();
    scan_header(&mut out, &parts, (0, 63), (0, 0));
    let mut segment = Segment::after(out, tables);
    sequential_scan(components, blocks, grid, &mut segment);
    segment.finish()
}

/// The DHT segments of every table of `tables` that `components` are coded
/// with.
fn define_tables(out: &mut Vec<u8>, components: &[Component], tables: &Tables<'_>) {
    for (destination, pair) in (0u8..).zip(tables.dc.iter().zip(&tables.ac)) {
        if !uses(components, destination) {
            continue;
        }
        for (class, spec) in [(0, pair.0), (1, pair.1)] {
            if !spec.values.is_empty() {
                dht(out, class, destination, spec);
            }
        }
    }
}

/// B.2.2's frame header, under the SOF marker `code`.
fn frame_header(out: &mut Vec<u8>, code: u8, size: (u32, u32), components: &[Component]) {
    let (width, height) = size;
    let mut body = Vec::with_capacity(6 + 3 * components.len());
    body.push(8); // P
    body.push((height >> 8) as u8);
    body.push((height & 0xFF) as u8);
    body.push((width >> 8) as u8);
    body.push((width & 0xFF) as u8);
    body.push(components.len() as u8);
    for component in components {
        body.push(component.id);
        body.push(((component.h as u8) << 4) | (component.v as u8));
        body.push(component.table);
    }
    marker(out, code, &body);
}

/// B.2.4.4's DRI, where there is an interval to define.
fn restart_definition(out: &mut Vec<u8>, interval: usize) {
    if interval != 0 {
        marker(out, 0xDD, &[(interval >> 8) as u8, (interval & 0xFF) as u8]);
    }
}

/// B.2.3's scan header: each component's identifier with the DC and the AC
/// destination it takes its tables from, the band from `Ss` to `Se`, and the
/// bit positions `Ah` and `Al`.
fn scan_header(
    out: &mut Vec<u8>,
    parts: &[(u8, u8, u8)],
    (start, end): (u8, u8),
    (high, low): (u8, u8),
) {
    let mut body = Vec::with_capacity(4 + 2 * parts.len());
    body.push(parts.len() as u8);
    for &(id, dc, ac) in parts {
        body.push(id);
        body.push((dc << 4) | ac);
    }
    body.extend_from_slice(&[start, end, (high << 4) | low]);
    marker(out, 0xDA, &body);
}

/// F.1.2's coding of one block: the DC difference, then the AC coefficients in
/// zig-zag order as run/size pairs.
fn encode_block(sink: &mut impl Sink, coefficients: &[i32; 64], diff: i32, table: u8) {
    let size = category(diff);
    sink.dc(table, size);
    if size != 0 {
        sink.bits(magnitude_bits(diff, size), size);
    }

    let mut run = 0u8;
    for &value in &coefficients[1..] {
        if value == 0 {
            run += 1;
            continue;
        }
        // F.1.2.2.1: X'F0' is ZRL, sixteen zeros with no coefficient after it.
        while run > 15 {
            sink.ac(table, 0xF0);
            run -= 16;
        }
        let size = category(value);
        sink.ac(table, (run << 4) | (size & 0x0F));
        sink.bits(magnitude_bits(value, size), size);
        run = 0;
    }
    // F.1.2.2.1: EOB, when every remaining coefficient is zero.
    if run > 0 {
        sink.ac(table, 0x00);
    }
}

/// The component planes, colour-transformed, padded by A.2.4 and subsampled if
/// the caller asked.
fn build_planes(
    source: &JpegSource<'_>,
    options: &JpegOptions,
    padded_w: usize,
    padded_h: usize,
    src_w: usize,
    src_h: usize,
) -> Vec<Plane> {
    let stride = source.stride;
    // Component 1 is luminance and takes the first tables, the others the
    // second.
    let plane = |id: u8, factor: usize, width: usize, data: Vec<u8>| {
        // A.1.1: a component has its factors' share of the frame's samples,
        // rounded up, which here is all of them or half.
        let share = padded_w / width;
        Plane {
            component: Component {
                id,
                h: factor,
                v: factor,
                table: u8::from(id != 1),
                across: width / 8,
                own: (
                    src_w.div_ceil(share).div_ceil(8),
                    src_h.div_ceil(share).div_ceil(8),
                ),
            },
            data,
        }
    };
    match source.colour {
        JpegSourceColour::Gray => {
            let mut data = vec![0u8; padded_w * padded_h];
            for y in 0..src_h {
                for x in 0..src_w {
                    let value = source.data.get(y * stride + x).copied().unwrap_or(0);
                    if let Some(slot) = data.get_mut(y * padded_w + x) {
                        *slot = value;
                    }
                }
            }
            pad_plane(&mut data, padded_w, padded_h, src_w, src_h);
            vec![plane(1, 1, padded_w, data)]
        }
        JpegSourceColour::Rgb => {
            let mut luma = vec![0u8; padded_w * padded_h];
            let mut cb = vec![0u8; padded_w * padded_h];
            let mut cr = vec![0u8; padded_w * padded_h];
            for y in 0..src_h {
                for x in 0..src_w {
                    let at = y * stride + x * 3;
                    let (y0, cb0, cr0) = rgb_to_ycbcr(
                        source.data.get(at).copied().unwrap_or(0),
                        source.data.get(at + 1).copied().unwrap_or(0),
                        source.data.get(at + 2).copied().unwrap_or(0),
                    );
                    let at = y * padded_w + x;
                    if let Some(slot) = luma.get_mut(at) {
                        *slot = y0;
                    }
                    if let Some(slot) = cb.get_mut(at) {
                        *slot = cb0;
                    }
                    if let Some(slot) = cr.get_mut(at) {
                        *slot = cr0;
                    }
                }
            }
            // Padded *before* subsampling, so the box filter never averages a
            // written sample with an unwritten zero.
            for plane in [&mut luma, &mut cb, &mut cr] {
                pad_plane(plane, padded_w, padded_h, src_w, src_h);
            }

            match options.sampling {
                JpegSampling::FourFourFour => vec![
                    plane(1, 1, padded_w, luma),
                    plane(2, 1, padded_w, cb),
                    plane(3, 1, padded_w, cr),
                ],
                JpegSampling::FourTwoZero => {
                    let (half_w, half_h) = (padded_w / 2, padded_h / 2);
                    let shrink = |plane: &[u8]| {
                        let mut out = vec![0u8; half_w * half_h];
                        for y in 0..half_h {
                            for x in 0..half_w {
                                // T.871 clause 9 puts a subsampled sample at the
                                // centre of the samples it covers; the average of
                                // the four is the sample at that centre.
                                let mut sum = 0u32;
                                for dy in 0..2usize {
                                    for dx in 0..2usize {
                                        sum += u32::from(
                                            plane
                                                .get((y * 2 + dy) * padded_w + x * 2 + dx)
                                                .copied()
                                                .unwrap_or(128),
                                        );
                                    }
                                }
                                if let Some(slot) = out.get_mut(y * half_w + x) {
                                    *slot = ((sum + 2) / 4) as u8;
                                }
                            }
                        }
                        out
                    };
                    vec![
                        plane(1, 2, padded_w, luma),
                        plane(2, 1, half_w, shrink(&cb)),
                        plane(3, 1, half_w, shrink(&cr)),
                    ]
                }
            }
        }
    }
}
