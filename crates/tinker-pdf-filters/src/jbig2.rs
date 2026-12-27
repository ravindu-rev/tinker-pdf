//! JBIG2 (ITU-T T.88): the generic-region, symbol and halftone lineages.
//!
//! Feature documentation: `docs/features/filters.md`; the symbol and text
//! lineage's design is `docs/design/jbig2-symbol-text.md`.
//!
//! JBIG2 is largely separate codecs sharing one container. The **generic
//! region** lineage codes a bilevel bitmap pixel by pixel, either with the MQ
//! arithmetic coder against a template of already-decoded neighbours (6.2.5)
//! or with the same MMR coding a G4 fax uses (6.2.6). That is what a scanner
//! emits. The **symbol dictionary plus text region** lineage builds a
//! dictionary of glyph bitmaps and then places them, and that is what an OCR
//! pipeline emits. The **halftone** lineage stamps the patterns of a pattern
//! dictionary over a grid. This module decodes all three, with clause 6.3's
//! refinement beside them, and **refuses by name** what it does not decode: a
//! generic region at Amendment 2's extended template, and every reference that
//! does not resolve ([`Jbig2Refusal`]).
//!
//! # Colour
//!
//! Amendment 3 puts a region in a colour of a palette. ISO 32000-1 7.4.7 has the
//! filter's image be one bit a pixel, so a PDF has no room for that, and
//! [`decode`] leaves a coloured region's shape, black on what was there, and
//! says that its colours are gone. [`decode_coloured`] gives the same page with
//! them, for a caller whose page is not a PDF's (`colour.rs`).
//!
//! # The refusal is the feature
//!
//! The tempting shape is to skip segments this build does not understand and
//! return whatever page came out. A file whose only region refused would then
//! decode its page information segment, find no region, and hand back a
//! **blank white page reported as success** — indistinguishable from a
//! correct decode of a blank scan, and strictly worse than the grey
//! placeholder, which at least says something is missing.
//!
//! So [`decode`] returns [`FilterError::Unsupported`] when no region was
//! composited onto the page, and the caller draws the placeholder. Ruling 2
//! degrades; it does not invent content.
//!
//! # A stand-alone file
//!
//! `file.rs` frames an embedded stream and its globals as Annex D's
//! sequential organisation ([`stand_alone`]): D.4's header in front, the
//! segments unchanged, and the end-of-page and end-of-file segments a PDF
//! stream leaves out after them, so a file reads as its stream does.
//!
//! # Polarity
//!
//! JBIG2 is 1 = black (6.2.2). A 1-bit DeviceGray image is 0 = black. This
//! module returns **JBIG2's own sense**, unconverted, exactly as
//! [`crate::T6Rows`] does — the inversion belongs at the PDF boundary where
//! `/ImageMask` and `/Decode` are also read, not buried in a decoder that
//! would then be guessing which convention its caller wanted.
//!
//! # Allocation
//!
//! Region width and height are attacker-controlled 32-bit values, and a
//! 300 dpi A4 page is 8.7 megabytes at one byte per pixel. Every allocation
//! here goes through [`packed_size`], a checked multiply against the output
//! ceiling, **before** the allocation happens — the pattern `ccitt.rs`
//! already uses. A region declaring 2^32 pixels is refused rather than
//! attempted (ruling 1).

use std::collections::{BTreeMap, BTreeSet};

use colour::{Ink, InstanceColours, Painted, Palette, Tints};

use crate::mq::{MqContexts, MqDecoder, MqRun};
use crate::{Capability, FilterError, Warning};

mod colour;
mod embedded;
mod encode;
mod encode_symbols;
mod file;

pub use colour::{Jbig2Colour, Jbig2ColourSpace, Jbig2Coloured};
pub use embedded::{embedded, Jbig2Embedded, Jbig2FilePage, Jbig2PagesError};
pub use encode::{
    generic_encode, generic_region_segment, Jbig2EncodeError, Jbig2GenericSource, Jbig2Raster,
};
pub use encode_symbols::{
    page, symbol_dictionary_segment, text_region_segment, Jbig2Instance, Jbig2Page,
    Jbig2PageCoding, Jbig2SymbolDictionarySource, Jbig2TextRegionSource,
};
pub use file::{stand_alone, Jbig2FileError};

/// Segment types (T.88 7.3, Table 34) this decoder distinguishes by name.
mod kind {
    pub const SYMBOL_DICTIONARY: u8 = 0;
    pub const INTERMEDIATE_TEXT_REGION: u8 = 4;
    pub const IMMEDIATE_TEXT_REGION: u8 = 6;
    pub const IMMEDIATE_LOSSLESS_TEXT_REGION: u8 = 7;
    pub const PATTERN_DICTIONARY: u8 = 16;
    pub const INTERMEDIATE_HALFTONE_REGION: u8 = 20;
    pub const IMMEDIATE_HALFTONE_REGION: u8 = 22;
    pub const IMMEDIATE_LOSSLESS_HALFTONE_REGION: u8 = 23;
    pub const INTERMEDIATE_GENERIC_REGION: u8 = 36;
    pub const IMMEDIATE_GENERIC_REGION: u8 = 38;
    pub const IMMEDIATE_LOSSLESS_GENERIC_REGION: u8 = 39;
    pub const INTERMEDIATE_REFINEMENT_REGION: u8 = 40;
    pub const IMMEDIATE_REFINEMENT_REGION: u8 = 42;
    pub const IMMEDIATE_LOSSLESS_REFINEMENT_REGION: u8 = 43;
    pub const PAGE_INFORMATION: u8 = 48;
    pub const END_OF_PAGE: u8 = 49;
    pub const END_OF_STRIPE: u8 = 50;
    pub const END_OF_FILE: u8 = 51;
    pub const PROFILES: u8 = 52;
    pub const TABLES: u8 = 53;
    pub const COLOUR_PALETTE: u8 = 54;
    pub const EXTENSION: u8 = 62;
}

/// The eight bytes a standalone JBIG2 file opens with (T.88 D.4.1).
///
/// A PDF stream is the *embedded* organisation (D.3) and carries none of
/// this — but producers that pasted a whole file into a stream exist, and
/// skipping a header that is there costs four lines.
const FILE_HEADER: [u8; 8] = [0x97, 0x4A, 0x42, 0x32, 0x0D, 0x0A, 0x1A, 0x0A];

/// What the stream tier knows about a JBIG2 image that the coded bytes do
/// not carry (ISO 32000-1 7.4.7).
#[derive(Clone, Copy, Debug)]
pub struct Jbig2Params<'a> {
    /// The `/JBIG2Globals` stream's bytes, already run through its own filter
    /// chain, or empty. Its segments — a shared symbol dictionary, usually —
    /// are visible to every image that names it.
    pub globals: &'a [u8],
    /// The image's declared width in pixels.
    pub width: u32,
    /// The image's declared height in pixels.
    pub height: u32,
    /// **The pixels this decode's work is measured against**, or `None` for
    /// the pixels its output ceiling holds.
    ///
    /// One decode spends at most [`MAX_JBIG2_WORK_MULTIPLE`] times this, and
    /// never more than that multiple of the output ceiling either: it can only
    /// tighten the budget. It exists because an output ceiling is often one
    /// figure for every stream a caller will ever decode rather than a
    /// statement about this one — 128 MiB for any image at all, say — and a
    /// budget sixteen times *that* is minutes of decoding that no page asked
    /// for. A caller that knows what this image is for says so here.
    pub work_ceiling: Option<u64>,
}

/// What one decode is held to: each hardening cap of this decoder's, as a value
/// that a caller may set ([`decode_within`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jbig2Limits {
    /// Symbols that one dictionary takes in, and makes. See [`MAX_JBIG2_SYMBOLS`].
    pub max_symbols: u32,
    /// Pixels that the symbols of one dictionary decode to. See
    /// [`MAX_JBIG2_SYMBOL_PIXELS`].
    pub max_symbol_pixels: u64,
    /// How many times as wide, or as high, as its page one symbol is. See
    /// [`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE`].
    pub max_symbol_page_multiple: u32,
    /// Symbols placed by one text region. See [`MAX_JBIG2_TEXT_INSTANCES`].
    pub max_text_instances: u32,
    /// Lines of one custom code table. See [`MAX_JBIG2_TABLE_LINES`].
    pub max_table_lines: usize,
    /// Work of one decode, as a multiple of the pixels that its ceiling holds. See
    /// [`MAX_JBIG2_WORK_MULTIPLE`].
    pub max_work_multiple: u64,
}

impl Jbig2Limits {
    /// The caps themselves.
    pub const DEFAULT: Jbig2Limits = Jbig2Limits {
        max_symbols: MAX_JBIG2_SYMBOLS,
        max_symbol_pixels: MAX_JBIG2_SYMBOL_PIXELS,
        max_symbol_page_multiple: MAX_JBIG2_SYMBOL_PAGE_MULTIPLE,
        max_text_instances: MAX_JBIG2_TEXT_INSTANCES,
        max_table_lines: MAX_JBIG2_TABLE_LINES,
        max_work_multiple: MAX_JBIG2_WORK_MULTIPLE,
    };
}

impl Default for Jbig2Limits {
    fn default() -> Jbig2Limits {
        Jbig2Limits::DEFAULT
    }
}

/// **What one stream's symbol dictionaries asked for, in pixels.**
///
/// The measurement `MAX_JBIG2_SYMBOL_PIXELS` never had. That cap is a *pixel*
/// budget and the three figures `crates/tinker-pdf/tests/jbig2_census.rs`
/// could take off a segment header — `SDNUMNEWSYMS`, `SDNUMEXSYMS`,
/// `SBNUMINSTANCES` — are every one of them counts, so none of them is its
/// yardstick. A symbol's width and height are not in any header: 6.5.5
/// accumulates both from `IADH` and `IADW` deltas *inside* the arithmetic
/// coder, so nothing short of decoding the dictionary can say how large its
/// symbols are. This is that decode's own tally, and
/// [`decode_measured`] is how a census reads it.
///
/// Every figure is **what the dictionary asked for**, which includes the
/// symbol that tripped a cap: a dictionary refused at its 546th symbol is
/// recorded as having asked for 546, because the question a bound is chosen
/// against is what the file wanted rather than what it got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Jbig2SymbolExtent {
    /// The widest single symbol any dictionary in the stream asked for.
    pub widest: u32,
    /// The tallest single symbol.
    pub tallest: u32,
    /// The most pixels any *one* symbol occupies — which is a third symbol
    /// again, since the widest need not be the tallest.
    pub largest_pixels: u64,
    /// The width and height of that symbol, so a census can name it.
    pub largest: (u32, u32),
    /// The most pixels any one dictionary asked for in total — the quantity
    /// [`MAX_JBIG2_SYMBOL_PIXELS`] bounds.
    pub total_pixels: u64,
    /// How many symbols were asked for, over every dictionary in the stream.
    pub symbols: u64,
    /// How many symbol dictionary segments were decoded to the end.
    pub dictionaries: u32,
    /// The work the whole decode asked for, in
    /// [`MAX_JBIG2_WORK_MULTIPLE`]'s units — one pixel or one arithmetic
    /// decision — the charge that was refused included.
    ///
    /// Not a symbol figure, and the one field here that is about every
    /// segment rather than the dictionaries: it is in this struct because
    /// [`decode_measured`] is the one entry point a census reads, and a census
    /// is what that cap's corpus row is owed by. Divided by eight times the
    /// image's packed size, it is the multiple the cap is charged in.
    pub work: u64,
    /// How many elements the decode was charged [`JBIG2_ELEMENT_COST`] for —
    /// the patterns sliced out and the symbols imported, exported, gathered
    /// or copied — the refused charge's included. Each is a `Bitmap` of its
    /// own, so this is what a decode of one-pixel elements stops at.
    pub elements: u64,
}

impl Jbig2SymbolExtent {
    /// One symbol's dimensions, as 6.5.5 has just accumulated them.
    fn record(&mut self, width: u32, height: u32, spent: u64) {
        self.widest = self.widest.max(width);
        self.tallest = self.tallest.max(height);
        let pixels = u64::from(width) * u64::from(height);
        if pixels > self.largest_pixels {
            self.largest_pixels = pixels;
            self.largest = (width, height);
        }
        self.total_pixels = self.total_pixels.max(spent);
        self.symbols += 1;
    }
}

/// A parsed segment header (T.88 7.2) and the data block that follows it.
///
/// The number and the referred-to list are both kept now. They were both
/// dropped while the generic-region lineage was all this decoded, because
/// nothing followed a reference — but 7.4.3 makes a text region's symbol list
/// *the concatenation of its referred-to dictionaries' exports, in reference
/// order*, and custom tables are reached the same way. Neither is unbounded:
/// the referred-to numbers already had to fit inside this header for it to be
/// a header at all.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Segment<'a> {
    /// 7.2.2, and 7.2.5's input: it decides how wide the referred-to numbers
    /// in this same header are.
    number: u32,
    /// 7.2.3, the low six bits of the header flags.
    kind: u8,
    /// 7.2.4 and 7.2.5, in the order the header gives them, which is the
    /// order 7.4.3 concatenates their exports in.
    referred: Vec<u32>,
    /// 7.2.6.
    page: u32,
    /// 7.2.7 through 7.2.8: the segment's own data.
    data: &'a [u8],
    /// 7.2.7: the header declared an unknown data length, so the extent above
    /// was found by scanning for the row terminator rather than read.
    ///
    /// The consequence is not the length but the *height*: a segment whose
    /// length is unknown carries a region whose height is unknown too, and the
    /// real row count is the four bytes after the terminator.
    unknown_length: bool,
}

/// A big-endian cursor that runs out rather than panicking.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, at: 0 }
    }

    fn done(&self) -> bool {
        self.at >= self.data.len()
    }

    fn u8(&mut self) -> Option<u8> {
        let b = self.data.get(self.at).copied()?;
        self.at += 1;
        Some(b)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from(self.u8()?) << 8 | u16::from(self.u8()?))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from(self.u16()?) << 16 | u32::from(self.u16()?))
    }

    fn skip(&mut self, n: usize) -> Option<()> {
        self.at = self.at.checked_add(n).filter(|a| *a <= self.data.len())?;
        Some(())
    }

    /// A signed byte. The AT pixel coordinates of 7.4.6.2 are the only place
    /// this codec has one, and they are routinely negative.
    fn i8(&mut self) -> Option<i8> {
        self.u8().map(|b| b as i8)
    }

    /// Everything from the cursor on: a region segment's coded data, which
    /// runs to the end of the segment rather than carrying its own length.
    fn rest(&self) -> &'a [u8] {
        self.data.get(self.at..).unwrap_or(&[])
    }

    /// The next `n` bytes, or everything left when the segment claims more
    /// than the stream holds — which is the truncation case, reported by the
    /// caller rather than swallowed here.
    fn take(&mut self, n: usize) -> (&'a [u8], bool) {
        let end = self.at.saturating_add(n).min(self.data.len());
        let whole = end == self.at.saturating_add(n);
        let slice = self.data.get(self.at..end).unwrap_or(&[]);
        self.at = end;
        (slice, whole)
    }
}

/// Records a leniency once. Same contract as the rest of the crate: one entry
/// per condition per decode, not one per occurrence.
fn note(refusals: &mut Vec<Jbig2Refusal>, refusal: Jbig2Refusal) {
    if !refusals.contains(&refusal) {
        refusals.push(refusal);
    }
}

/// The same contract for the outward sink: one entry per condition per decode.
///
/// Two refusals can map to one [`Warning`] -- a cap and a malformed dimension
/// are both `Jbig2SymbolLimitHit` -- so the deduplication has to happen again
/// after the mapping, or a caller would see the same warning twice and the
/// crate's stated contract would be broken by an internal distinction.
fn note_warning(warnings: &mut Vec<Warning>, warning: Warning) {
    if !warnings.contains(&warning) {
        warnings.push(warning);
    }
}

/// Why a JBIG2 stream, segment or region was refused.
///
/// The public surface of a refusal is [`FilterError::Unsupported`] plus one
/// [`Warning`], because that is the whole degradation contract (ruling 2) and
/// a caller draws the same placeholder for all of it. This type is the
/// *reason* underneath, in the shape [`crate::JxrRefusal`] already uses: a
/// closed list a test can assert against, so "every refusal this decoder
/// performs is named" is checkable rather than claimed.
///
/// It exists because the JBIG2 `Warning` variants are too coarse to schedule
/// against. [`Warning::Jbig2SegmentSkipped`] alone covers a file whose
/// headers never end, an unknown segment data length, a segment type nobody has
/// implemented, and a region whose callee already refused for a reason of its
/// own — four different sentences to show a human, and four different answers
/// to the question that decides a roadmap row: is this a capability this
/// build lacks, or a file that is broken?
///
/// The mapping in [`Jbig2Refusal::warning`] is what keeps the outward
/// behaviour unchanged by this type existing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jbig2Refusal {
    // --- file organisation and segment headers (clause 7.2, Annex D) ---
    /// A file in D.2's random-access organisation, every header and then every
    /// segment's data, whose headers stop short of the end-of-file segment's.
    /// D.2 makes that one the last because nothing else says where the headers
    /// end, so there is no telling where the first segment's data begins.
    UnendedHeaders,
    /// 7.2.7's unknown data length (`0xFFFFFFFF`). Legal only for an
    /// immediate generic region, and finding the end means scanning for a row
    /// terminator that depends on the region's own coding, so nothing after
    /// this segment can be located.
    UnknownDataLength,
    /// A segment type that neither T.88 nor its amendments have (7.3), so there
    /// is no telling what it holds. The type number is carried.
    UnhandledSegmentType(u8),
    /// Amendment 2's EXTTEMPLATE (7.4.6.2, bit 4): a generic region at template
    /// 0 with twelve adaptive pixels where 7.4.6.3 gives four. This build has
    /// no template that reads them, and the four it has would read the coded
    /// data from sixteen bytes too early, so the region is refused rather than
    /// drawn as noise.
    ExtendedTemplate,
    /// Amendment 3's COLEXTFLAG (7.4.1.5, bit 3): a region drawn in a colour
    /// of a palette. One bit a pixel cannot say which, so the region is drawn
    /// as its shape — what it paints is black, and what the amendment calls
    /// transparent leaves the page as it was — and this says its colours are
    /// gone. [`decode_coloured`] keeps them, and says this only of a region that
    /// is not drawn but waits to be refined, of one whose data has no known end
    /// to find its colour at, and past what its output ceiling or a list of
    /// 65 535 colours holds.
    ColourExtension,
    /// 7.4.8: the page information segment's size disagrees with the size the
    /// caller asked for. Recorded rather than repaired — the region segments
    /// carry their own placement — and also what a stream pasted in from
    /// another file looks like.
    PageSizeDisagrees,

    // --- coding variants, named apart from a segment this build does not decode ---
    /// 7.4.2.1.1: the `SDHUFFDH` selector chose its reserved value, 2.
    HuffmanDhSelector,
    /// 7.4.2.1.1: the `SDHUFFDW` selector chose its reserved value, 2.
    ///
    /// Bits 6 and 7, `SDHUFFBMSIZE` and `SDHUFFAGGINST`, have no refusal of
    /// their own: each is one bit, B.1 or the next custom table, so neither
    /// has a value this build does not read, and a custom table the segment
    /// does not refer to is [`Jbig2Refusal::CustomTableMissing`].
    HuffmanDwSelector,
    /// 7.4.2: a dictionary consuming a retained bitmap-coding context that
    /// no segment it refers to left behind.
    ///
    /// The contexts themselves decode now. What is left is the file saying it
    /// takes adaptive state from a segment that never retained any -- and
    /// state that does not exist cannot be started from zero instead, because
    /// the encoder's arithmetic decisions were made against it. A dictionary
    /// decoded from the initial state would come out as noise that looks like
    /// a picture.
    RetainedContextMissing,
    /// 7.4.2: a retained context of the wrong shape for the dictionary
    /// consuming it.
    ///
    /// The array is indexed by a template's pixel neighbourhood, so its length
    /// is `1 << template_bits(SDTEMPLATE)`. A dictionary at template 0 taking
    /// a template 2 dictionary's contexts is reading 65 536 states out of
    /// 1 024, which is a file contradicting itself rather than a capability.
    RetainedContextMismatch,
    /// 7.4.3.1.2: a text region's `SBHUFFFS` selector, or one of a refining
    /// region's `SBHUFFRDW` to `SBHUFFRDY` selectors, chose its reserved value,
    /// 2, or a refinement selector's custom table was not there to take
    /// ([`Jbig2Refusal::CustomTableMissing`] is recorded before it).
    TextTableSelector,
    /// 6.4.11 over the Huffman road with no refinement tables selected.
    RefinementTablesAbsent,
    /// 7.4.3: a text region whose referred-to dictionary is absent or was
    /// refused. Refused *whole*, because the numbering is shared and drawing
    /// it renumbered produces a page that looks like text and says something
    /// else.
    DanglingReference,

    // --- hardening caps: this build's number, rather than the file's fault ---
    /// [`MAX_JBIG2_SYMBOLS`] would be spent by `SDNUMNEWSYMS`/`SDNUMEXSYMS`.
    SymbolCountCap,
    /// [`MAX_JBIG2_SYMBOL_PIXELS`] would be spent by one dictionary.
    SymbolPixelCap,
    /// One symbol spans the page it will be composited onto more than
    /// [`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE`] times, in width or in height.
    ///
    /// The one refusal here that reads two things at once: the symbol 6.5.5
    /// has just sized, and the page 7.4.7 says it will be drawn onto. T.88
    /// permits the combination, so this is this build's number and not the
    /// file's fault — which is why it sits with the caps and not with the
    /// contradictions below.
    SymbolLargerThanPage,
    /// 6.5.8.2's `REFAGGNINST` past [`MAX_JBIG2_TEXT_INSTANCES`].
    AggregateInstanceCap,
    /// The decode as a whole spent [`MAX_JBIG2_WORK_MULTIPLE`] times what the
    /// caller's output ceiling holds, and stopped there.
    ///
    /// Recorded once, at the segment the budget ran out in; nothing after it
    /// is decoded. Like [`Jbig2Refusal::RegionTooLarge`] it is the caller's
    /// ceiling speaking rather than the file, and it has its own warning,
    /// [`Warning::Jbig2BudgetSpent`], because nothing it refused was large.
    WorkCap,
    /// 6.5.10's export-run loop ran longer than [`MAX_JBIG2_SYMBOLS`] turns.
    ExportRunGuard,
    /// 7.4.3.1.4's `SBNUMINSTANCES` past [`MAX_JBIG2_TEXT_INSTANCES`].
    TextInstanceCap,
    /// A region or page above the caller's output ceiling.
    RegionTooLarge,

    // --- the file contradicts itself: broken, rather than unsupported ---
    /// A symbol's accumulated height is zero, negative or past `u32::MAX`.
    SymbolHeightOutOfRange,
    /// A symbol's accumulated width is zero, negative or past `u32::MAX`.
    SymbolWidthOutOfRange,
    /// 6.4.11's deltas size a refined instance to nothing or past `u32::MAX`.
    RefinedSizeOutOfRange,
    /// A dictionary produced more symbols than `SDNUMNEWSYMS` promised. The
    /// header is what sized everything downstream.
    MoreSymbolsThanDeclared,
    /// A text region placed more instances than `SBNUMINSTANCES` promised.
    MoreInstancesThanDeclared,
    /// 6.5.10's export runs did not select `SDNUMEXSYMS` symbols. A text
    /// region indexes against that count, so a disagreement is not a smaller
    /// dictionary — it renumbers every symbol after the gap.
    ExportCountMismatch,
    /// A symbol identifier that no symbol in the pool answers to.
    SymbolIndexOutOfRange,
    /// 6.5.8.2.1's fixed-width symbol code could not be built for the pool.
    SymbolCodeUnbuildable,
    /// A selector asked for clause 7.4.13's custom table and the segment
    /// referred to fewer Tables segments than its selectors need.
    ///
    /// 7.4.2.1.6 and 7.4.3.1.6 hand the referred-to tables out by *position*,
    /// so a segment one short does not lose the last selector's table -- every
    /// selector after the gap takes the wrong one, which decodes to a
    /// plausible wrong picture. Refused whole, for `DanglingReference`'s
    /// reason.
    CustomTableMissing,

    // --- data that would not decode as what it claims to be ---
    /// 6.5.9's collective bitmap yielded not one T.6 row, so it is not MMR
    /// data and the height class has no symbols in it.
    CollectiveBitmapNotMmr,
    /// 6.2.6: a generic region's MMR data yielded not one row. Compositing
    /// the blank bitmap that was just sized would count as a region and turn
    /// the refusal into a blank page reported as success.
    GenericRegionNotMmr,
    /// A text region with instances to place and no symbols behind them.
    TextRegionWithoutSymbols,
    /// A pattern dictionary whose patterns are zero wide or zero high.
    PatternDictionaryEmpty,
    /// A halftone region with no pattern dictionary behind it. Every cell of
    /// the grid names a pattern, so there is nothing to stamp.
    HalftoneWithoutPatterns,
    /// A colour palette segment whose header is none that Amendment 3's
    /// 7.4.16.1 has, or which has fewer colours than that says. The regions that
    /// refer to it are refused with it: an id past it would name another
    /// colour.
    ColourPaletteMismatch,
    /// A coloured text region whose colour section is not Amendment 3's 6.4.12:
    /// not where its length has it be, not a T.45 codestream of one component of
    /// one byte, or not of a colour for each instance.
    ColourSectionMismatch,
    /// A coloured region with an id past the thirty-two colours there are and
    /// those of the palettes it refers to.
    ColourIndexOutOfRange,
    /// The data ended inside something that was still being read.
    Truncated,

    // --- a callee refused, and the caller has nothing to add ---
    /// A symbol dictionary segment refused; the reason is the refusal
    /// recorded before this one.
    SymbolDictionaryRefused,
    /// A text region segment refused; the reason is the refusal before it.
    TextRegionRefused,
    /// A generic region segment refused; the reason is the refusal before it.
    GenericRegionRefused,
    /// A refinement region segment refused; likewise.
    RefinementRegionRefused,
    /// A pattern dictionary segment refused; likewise.
    PatternDictionaryRefused,
    /// A halftone region segment refused; likewise.
    HalftoneRegionRefused,

    /// No region was composited onto the page: the whole-stream refusal.
    NoRegion,
}

impl Jbig2Refusal {
    /// The one typed leniency record this refusal leaves behind (ruling 10).
    ///
    /// Coarser than the refusal itself on purpose: [`Warning`] is a closed set
    /// recorded at most once per decode, and a variant per condition would
    /// make it neither. The grouping is the one this decoder has always
    /// reported, so adding this type moved no corpus number. The one change
    /// since is [`Jbig2Refusal::WorkCap`]'s, which reported
    /// [`Warning::Jbig2RegionTooLarge`] for a decode that had refused nothing
    /// for its size and now reports [`Warning::Jbig2BudgetSpent`]; no corpus
    /// image spends its budget, so that moved none either.
    #[must_use]
    pub const fn warning(self) -> Warning {
        match self {
            Self::UnendedHeaders
            | Self::UnknownDataLength
            | Self::UnhandledSegmentType(_)
            | Self::ExtendedTemplate
            | Self::ColourExtension
            | Self::PageSizeDisagrees
            | Self::CollectiveBitmapNotMmr
            | Self::GenericRegionNotMmr
            | Self::TextRegionWithoutSymbols
            | Self::PatternDictionaryEmpty
            | Self::HalftoneWithoutPatterns
            | Self::ColourPaletteMismatch
            | Self::ColourSectionMismatch
            | Self::ColourIndexOutOfRange
            | Self::SymbolDictionaryRefused
            | Self::TextRegionRefused
            | Self::GenericRegionRefused
            | Self::RefinementRegionRefused
            | Self::PatternDictionaryRefused
            | Self::HalftoneRegionRefused
            | Self::NoRegion => Warning::Jbig2SegmentSkipped,

            Self::HuffmanDhSelector
            | Self::HuffmanDwSelector
            | Self::RetainedContextMissing
            | Self::RetainedContextMismatch
            | Self::TextTableSelector
            | Self::RefinementTablesAbsent
            | Self::DanglingReference
            | Self::CustomTableMissing => Warning::Jbig2VariantSkipped,

            Self::SymbolCountCap
            | Self::SymbolPixelCap
            | Self::SymbolLargerThanPage
            | Self::AggregateInstanceCap
            | Self::ExportRunGuard
            | Self::TextInstanceCap
            | Self::SymbolHeightOutOfRange
            | Self::SymbolWidthOutOfRange
            | Self::RefinedSizeOutOfRange
            | Self::MoreSymbolsThanDeclared
            | Self::MoreInstancesThanDeclared
            | Self::ExportCountMismatch
            | Self::SymbolIndexOutOfRange
            | Self::SymbolCodeUnbuildable => Warning::Jbig2SymbolLimitHit,

            Self::RegionTooLarge => Warning::Jbig2RegionTooLarge,
            Self::WorkCap => Warning::Jbig2BudgetSpent,
            Self::Truncated => Warning::TruncatedInput,
        }
    }

    /// Whether this refusal says the *file* is inconsistent, rather than that
    /// this build is short of a capability.
    ///
    /// The distinction the coarse warning throws away, and the one that
    /// decides whether a corpus file is a roadmap row or a bug report.
    #[must_use]
    pub const fn is_malformed(self) -> bool {
        matches!(
            self,
            Self::UnendedHeaders
                | Self::SymbolHeightOutOfRange
                | Self::SymbolWidthOutOfRange
                | Self::RefinedSizeOutOfRange
                | Self::MoreSymbolsThanDeclared
                | Self::MoreInstancesThanDeclared
                | Self::ExportCountMismatch
                | Self::SymbolIndexOutOfRange
                | Self::SymbolCodeUnbuildable
                | Self::CustomTableMissing
                | Self::RetainedContextMissing
                | Self::RetainedContextMismatch
                | Self::CollectiveBitmapNotMmr
                | Self::GenericRegionNotMmr
                | Self::TextRegionWithoutSymbols
                | Self::PatternDictionaryEmpty
                | Self::HalftoneWithoutPatterns
                | Self::ColourPaletteMismatch
                | Self::ColourSectionMismatch
                | Self::ColourIndexOutOfRange
                | Self::Truncated
        )
    }
}

/// Splits a stream into segments (T.88 7.2), in the order they appear.
///
/// Annex D has three organisations, and they differ in where a segment's data
/// stands. In D.3's *embedded* one, the only one a PDF may use, it follows the
/// segment's own header, and in D.1's *sequential* file it does too, behind a
/// file header; in D.2's *random-access* file it follows every header there
/// is. A whole file pasted into a stream is read whichever it is, and what
/// comes out is the same list.
fn segments<'a>(data: &'a [u8], warnings: &mut Vec<Jbig2Refusal>) -> Vec<Segment<'a>> {
    let mut reader = Reader::new(data);
    if data.starts_with(&FILE_HEADER) {
        let _ = reader.skip(FILE_HEADER.len());
        let flags = reader.u8().unwrap_or(0);
        // D.4.2 bit 1: 0 means the number of pages is known and follows as
        // four bytes (D.4.3).
        if flags & 2 == 0 {
            let _ = reader.skip(4);
        }
        // Bit 0: 1 is sequential, 0 is random access.
        if flags & 1 == 0 {
            return random_access(&mut reader, warnings);
        }
    }

    let mut out = Vec::new();
    // A header is eleven bytes at the very least, so this cannot spin: every
    // turn either consumes bytes or breaks.
    while !reader.done() {
        let before = reader.at;
        let Some(segment) = read_segment(&mut reader, warnings) else {
            break;
        };
        if reader.at <= before {
            break;
        }
        out.push(segment);
    }
    out
}

/// The segments of a file in D.2's random-access organisation, read from after
/// its file header: every header to the end-of-file segment's, which D.2 makes
/// the last, and then every segment's data in the headers' order.
///
/// Data cut short ends the list at the segment it was cut in, as it ends a
/// sequential file's: the headers after it are of segments whose data is gone.
fn random_access<'a>(
    reader: &mut Reader<'a>,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Vec<Segment<'a>> {
    // A header is eleven bytes at the very least, so the input bounds the list.
    let mut headers = Vec::new();
    loop {
        let Some(header) = read_header(reader) else {
            note(warnings, Jbig2Refusal::UnendedHeaders);
            return Vec::new();
        };
        let last = header.kind == kind::END_OF_FILE;
        headers.push(header);
        if last {
            break;
        }
    }
    let mut out = Vec::with_capacity(headers.len());
    for header in headers {
        let Some((segment, whole)) = header.take(reader, warnings) else {
            break;
        };
        out.push(segment);
        if !whole {
            break;
        }
    }
    out
}

/// One segment's header (T.88 7.2), its data still to be taken: the two are
/// the parts 7.2.1 names, and the file's organisation says which follows which.
struct SegmentHeader {
    number: u32,
    kind: u8,
    referred: Vec<u32>,
    page: u32,
    /// 7.2.7: the data's length, or `u32::MAX` where it is not known.
    length: u32,
}

/// One segment header (T.88 7.2).
fn read_header(reader: &mut Reader<'_>) -> Option<SegmentHeader> {
    let number = reader.u32()?;
    let flags = reader.u8()?;
    // 7.2.3 bit 6: the page association field is four bytes rather than one.
    let long_page = flags & 0x40 != 0;

    // 7.2.4: the top three bits of the next byte are the count of referred-to
    // segments — unless they are all set, in which case the whole four bytes
    // are the count and a run of retain flags follows.
    let first = reader.u8()?;
    let count = if first >> 5 == 7 {
        reader.at -= 1;
        let long = reader.u32()? & 0x1FFF_FFFF;
        // ceil((count + 1) / 8) bytes of retain flags. `count` is
        // attacker-controlled, so the skip is checked against the data.
        let retain = (long as usize).checked_add(1)?.div_ceil(8);
        reader.skip(retain)?;
        long
    } else {
        u32::from(first >> 5)
    };

    // 7.2.5: how wide each referred-to segment number is, decided by *this*
    // segment's number rather than by the values being referred to.
    let width = if number <= 256 {
        1
    } else if number <= 65536 {
        2
    } else {
        4
    };
    // A count is up to 2^29, and the referred-to numbers are the only thing
    // between here and the data, so the whole run has to fit in what is left
    // or the header is not a header — which is also what bounds the vector
    // below without a cap of its own.
    let referred_bytes = (count as usize).checked_mul(width)?;
    let start = reader.at;
    reader.skip(referred_bytes)?;
    let mut referred = Vec::with_capacity(count as usize);
    for index in 0..count as usize {
        let at = start + index * width;
        let bytes = reader.data.get(at..at + width)?;
        referred.push(match width {
            1 => u32::from(bytes[0]),
            2 => u32::from(u16::from_be_bytes([bytes[0], bytes[1]])),
            _ => u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        });
    }

    let page = if long_page {
        reader.u32()?
    } else {
        u32::from(reader.u8()?)
    };

    Some(SegmentHeader {
        number,
        kind: flags & 0x3F,
        referred,
        page,
        length: reader.u32()?,
    })
}

impl SegmentHeader {
    /// The segment, its data taken from where `reader` stands, and whether all
    /// of it was there.
    ///
    /// `None` is 7.2.7's unknown length where nothing says what it is: the
    /// next segment cannot be found, so the stream ends there.
    fn take<'a>(
        self,
        reader: &mut Reader<'a>,
        warnings: &mut Vec<Jbig2Refusal>,
    ) -> Option<(Segment<'a>, bool)> {
        let unknown_length = self.length == u32::MAX;
        let length = if unknown_length {
            // 7.2.7: an unknown data length is legal only for an immediate
            // generic region, and its end is found by scanning for the row
            // terminator the region's own coding uses. Any other segment type
            // saying this is a header nothing after it can be located from, so
            // the stream ends there rather than being guessed at.
            let extent = match self.kind {
                kind::IMMEDIATE_GENERIC_REGION | kind::IMMEDIATE_LOSSLESS_GENERIC_REGION => {
                    unknown_length_extent(reader.rest())
                }
                _ => None,
            };
            let Some(extent) = extent else {
                note(warnings, Jbig2Refusal::UnknownDataLength);
                return None;
            };
            extent
        } else {
            self.length as usize
        };
        let (data, whole) = reader.take(length);
        if !whole {
            note(warnings, Jbig2Refusal::Truncated);
        }
        let segment = Segment {
            number: self.number,
            kind: self.kind,
            referred: self.referred,
            page: self.page,
            data,
            unknown_length,
        };
        Some((segment, whole))
    }
}

/// One segment header and the data right after it, as D.1's sequential and
/// D.3's embedded organisation lay them (T.88 7.2).
fn read_segment<'a>(
    reader: &mut Reader<'a>,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<Segment<'a>> {
    let header = read_header(reader)?;
    let (segment, _) = header.take(reader, warnings)?;
    Some(segment)
}

/// **7.2.7: where a segment of unknown data length ends.**
///
/// The clause gives the layout rather than a length: the region segment
/// information field, the generic region flags, the adaptive pixels if the
/// region is not MMR, then the coded data, then a two-byte terminator, then
/// four bytes of row count. So the end is found by searching for the
/// terminator — `FF AC` for the arithmetic coder and `00 00` for MMR — and
/// taking six bytes more.
///
/// The search starts *after* the adaptive pixels rather than at the top of the
/// segment, because a nominal AT pair of `(-1, -2)` is the bytes `FF FE` and a
/// template-0 region carries four of them, or Amendment 2's twelve: beginning
/// at zero would find a terminator inside the header of a perfectly ordinary
/// region.
///
/// Returns the whole segment's length, including the row count, so the caller
/// can hand the slice on unchanged.
fn unknown_length_extent(data: &[u8]) -> Option<usize> {
    // 17 bytes of region information, then the flags byte.
    let flags = *data.get(17)?;
    let mmr = flags & 0x01 != 0;
    let template = (flags >> 1) & 0x03;
    let mut at = 18;
    if !mmr {
        at += match template {
            0 if extended_template(flags) => 24,
            0 => 8,
            _ => 2,
        };
    }
    let terminator: [u8; 2] = if mmr { [0x00, 0x00] } else { [0xFF, 0xAC] };
    let mut cursor = at;
    while cursor + 2 <= data.len() {
        if data[cursor..cursor + 2] == terminator {
            // The terminator, then 7.2.7's four bytes of row count.
            return cursor.checked_add(6);
        }
        cursor += 1;
    }
    None
}

/// # Annex A
///
/// The items below are the integer decoders the symbol dictionary and the
/// text region read their fields through, and the tests round-trip each of
/// them on its own as well: a decoder whose arithmetic is only exercised
/// through the thing that consumes it cannot be told apart from a consumer
/// that compensates for it.
///
/// How many contexts A.2's integer decoder keeps.
///
/// Nine bits of `PREV`, and `PREV` is held to that width by the folding in
/// [`decode_int`] rather than by the array's length — the array is sized to
/// match it so the fold is the only thing deciding, and an index can never be
/// the thing that is wrong.
const INT_CONTEXTS: usize = 512;

/// **A.2: the integer arithmetic decoding procedure.**
///
/// Reads a sign, then a prefix that says how many magnitude bits follow and
/// what to add to them. `None` is OOB — the out-of-band value A.2 spells as a
/// negative zero, which is how a symbol dictionary's height class says it has
/// ended and how a text region says a strip has.
///
/// # Why `PREV` folds rather than grows
///
/// The context for each bit is the value decoded so far, so `PREV` doubles per
/// bit and would run past the array after nine of them. A.2 folds it back
/// instead: once it reaches 256 the top bit is pinned and the rest rotate
/// under it, so the last eight bits decoded pick the context and the value
/// keeps its place in the tree. A build that let it grow would index out of
/// the array on the tenth bit of a 32-bit magnitude — which is every large
/// coordinate in a real text region, not an edge case.
fn decode_int(coder: &mut MqDecoder<'_>, cx: &mut MqContexts) -> Option<i32> {
    let mut prev = 1usize;
    let bit = |coder: &mut MqDecoder<'_>, cx: &mut MqContexts, prev: &mut usize| -> u32 {
        let d = u32::from(coder.decode_at(cx, *prev));
        // A.2 step 2: nine bits wide, top bit pinned once it is reached.
        *prev = if *prev < 256 {
            (*prev << 1) | d as usize
        } else {
            (((*prev << 1) | d as usize) & 511) | 256
        };
        d
    };

    let sign = bit(coder, cx, &mut prev);
    // The prefix is unary-ish: each 1 buys a wider field and a larger offset.
    let (width, offset) = if bit(coder, cx, &mut prev) == 0 {
        (2, 0i64)
    } else if bit(coder, cx, &mut prev) == 0 {
        (4, 4)
    } else if bit(coder, cx, &mut prev) == 0 {
        (6, 20)
    } else if bit(coder, cx, &mut prev) == 0 {
        (8, 84)
    } else if bit(coder, cx, &mut prev) == 0 {
        (12, 340)
    } else {
        (32, 4436)
    };

    let mut value = 0i64;
    for _ in 0..width {
        value = (value << 1) | i64::from(bit(coder, cx, &mut prev));
    }
    value += offset;

    // A.2 step 4: a negative zero is not a value, it is the end of something.
    if sign == 1 && value == 0 {
        return None;
    }
    let value = if sign == 1 { -value } else { value };
    // 32 magnitude bits plus the offset exceed `i32` by design; the callers
    // are coordinates and counts that a region's own bounds reject anyway, so
    // saturating here keeps the arithmetic downstream in one type.
    Some(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

/// **A.3: the IAID decoding procedure**, which reads a symbol's index.
///
/// Unlike A.2 this is a plain fixed-width read down a context *tree*: the
/// contexts are the prefix decoded so far, so the array is twice as wide as
/// the code length and `PREV` never needs folding. `code_len` is
/// `SBSYMCODELEN`, and it is the caller's to derive from the symbol count.
fn decode_iaid(coder: &mut MqDecoder<'_>, cx: &mut MqContexts, code_len: u32) -> u32 {
    let mut prev = 1usize;
    for _ in 0..code_len.min(31) {
        let d = usize::from(coder.decode_at(cx, prev));
        prev = (prev << 1) | d;
    }
    (prev as u32).wrapping_sub(1 << code_len.min(31))
}

/// How many contexts [`decode_iaid`] needs for a given code length.
fn iaid_contexts(code_len: u32) -> usize {
    1usize << (code_len.min(31) + 1)
}

/// 7.4.1.5's external combination operators, over one pixel.
///
/// Shared by [`Bitmap::composite`] and the clipped placement a text region
/// needs, so the two cannot come to disagree about what XNOR means.
fn combine(destination: u32, source: u32, op: u8) -> u32 {
    match op {
        1 => source & destination,
        2 => source ^ destination,
        3 => !(source ^ destination) & 1,
        4 => source,
        // 0 is OR, and so is anything 7.4.1.5 leaves undefined: a region drawn
        // with an operator nobody defined should still appear rather than
        // erase what is under it.
        _ => source | destination,
    }
}

// ---- Annex B: Huffman coding -----------------------------------------------
//
// The other half of T.88's symbol lineage. Where the arithmetic variant reads
// decisions from the MQ coder, this one reads *prefix codes* out of the
// bitstream, and the standard publishes fifteen tables of them.
//
// **Where these numbers come from, stated plainly.** All fifteen are
// transcribed from Tables B.1 to B.15 of ITU-T Rec. T.88 (02/2000), which is
// published free of charge and which this repository could not reach until
// September 2026 -- the earlier attempt was refused, and the tables were
// *reconstructed* instead, from Annex H's datastream and from the corpus.
// Eleven of the fifteen survived that transcription unchanged, which is the
// measure of how far reconstruction got. Four did not:
//
// - **B.7** had eleven lines where the standard has fifteen. Its whole
//   positive side was one line where the standard splits it into six, so a
//   value above zero read the wrong number of offset bits.
// - **B.12** had ten lines where the standard has thirteen, and started at 0
//   where the standard starts at 1.
// - **B.10** had the right lines and five wrong prefix lengths, in the run
//   from 134 upwards.
// - **B.15** had eleven lines where the standard has thirteen, split
//   differently either side of zero.
//
// The first three were *known* wrong before the standard arrived, by a
// property that needs no copy of it: B.3 assigns canonical codes from prefix
// lengths alone, so a table decodes every input if and only if its lengths
// satisfy Kraft's equality, and those three summed to 0.640, 0.945 and 0.921
// of one. **B.15 summed to exactly one and was wrong anyway**, which is the
// lesson worth keeping: a necessary condition is not a sufficient one, and no
// invariant this repository could state would have found it.
//
// What holds them now, beside the transcription: `annex_b_tables_are_complete_
// prefix_codes` re-checks Kraft's equality, `the_codes_b3_assigns_are_the_ones_
// the_standard_prints` checks the assignment against the bit strings the
// standard prints in its own Encoding column, `annex_h_codes_the_same_symbols_
// two_ways` requires the standard's datastream to decode identically through
// both roads, and `jbig2_lineages.rs` requires every corpus file selecting one
// of them to draw the same picture as the files that do not. A single wrong
// prefix length desynchronises the reader and yields noise rather than a
// glyph, so there is no outcome where a wrong table produces a plausible
// picture.

/// A bit reader, most significant bit first, over a segment's data.
///
/// Separate from [`Reader`], which is byte-oriented: a Huffman-coded segment
/// interleaves bit-aligned prefix codes with byte-aligned bitmaps, and the two
/// readers meet at [`BitReader::align`].
struct BitReader<'a> {
    bytes: &'a [u8],
    /// The next bit to read, counted from the start of `bytes`.
    at: usize,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> BitReader<'a> {
        BitReader { bytes, at: 0 }
    }

    /// One bit, or `None` past the end.
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.bytes.get(self.at / 8)?;
        let shift = 7 - (self.at % 8);
        self.at += 1;
        Some(u32::from((byte >> shift) & 1))
    }

    /// `n` bits, most significant first. `n` above 32 is a caller error and
    /// answers `None` rather than wrapping.
    fn bits(&mut self, n: u32) -> Option<u32> {
        if n > 32 {
            return None;
        }
        let mut value = 0u32;
        for _ in 0..n {
            value = (value << 1) | self.bit()?;
        }
        Some(value)
    }

    /// Moves to the next byte boundary, which is where a collective bitmap
    /// starts (6.5.9) and where 7.4.3.1.7's symbol codes stop.
    fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }

    /// How many whole bytes have been consumed, for handing the rest to a
    /// byte-oriented decoder.
    const fn byte_position(&self) -> usize {
        self.at.div_ceil(8)
    }

    /// Continue reading at `byte`, which 6.4.11 needs after a refinement:
    /// its arithmetic sub-stream is `BMSIZE` bytes that the bit reader must
    /// step over rather than decode.
    fn seek_byte(&mut self, byte: usize) -> Option<()> {
        self.at = byte.checked_mul(8)?;
        (byte <= self.bytes.len()).then_some(())
    }
}

/// What one line of an Annex B table says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HuffLine {
    /// The number of bits in this line's prefix code. Zero means the line is
    /// not present in the table at all, which is how B.3's and B.5's optional
    /// lines are spelled.
    prefix_len: u8,
    /// How many bits of offset follow the prefix. 32 marks the two open-ended
    /// lines, which is why this is not a range in the ordinary sense.
    range_len: u8,
    /// The value the offset is added to — or, for [`LineKind::Lower`],
    /// subtracted from.
    range_low: i32,
    kind: LineKind,
}

/// Which of B.2's three shapes a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineKind {
    /// `range_low + offset`.
    Normal,
    /// `range_low - offset`: the open-ended line running downwards.
    Lower,
    /// Out of band, which carries no offset at all and ends a run.
    Oob,
}

impl HuffLine {
    const fn normal(prefix_len: u8, range_len: u8, range_low: i32) -> HuffLine {
        HuffLine {
            prefix_len,
            range_len,
            range_low,
            kind: LineKind::Normal,
        }
    }

    const fn lower(prefix_len: u8, range_low: i32) -> HuffLine {
        HuffLine {
            prefix_len,
            range_len: 32,
            range_low,
            kind: LineKind::Lower,
        }
    }

    const fn oob(prefix_len: u8) -> HuffLine {
        HuffLine {
            prefix_len,
            range_len: 0,
            range_low: 0,
            kind: LineKind::Oob,
        }
    }
}

/// One decoded value, or the out-of-band marker that ends a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HuffValue {
    Value(i32),
    Oob,
}

/// An Annex B table with its prefix codes assigned.
///
/// `Clone` because clause 7.4.13's tables are owned by the page and handed to
/// whichever selector asks for one, and two selectors of one segment may name
/// the same referred-to table.
#[derive(Clone)]
struct HuffTable {
    lines: Vec<HuffLine>,
    /// The prefix code of each line, in the same order. Wider than any prefix
    /// [`HuffTable::decode`] reads, so that a code B.3's procedure pushes past
    /// 32 bits — an over-subscribed table's — is kept as the number it is.
    codes: Vec<u64>,
}

/// The longest prefix [`HuffTable::decode`] reads.
///
/// Annex B's own tables need nine bits at most; 32 is the width the decode
/// loop and its `code` are built at.
const MAX_PREFIX_BITS: u8 = 32;

impl HuffTable {
    /// B.3's assignment procedure: canonical codes, shortest first, in table
    /// order within a length.
    ///
    /// The same construction every canonical prefix code uses, and it is
    /// written out rather than borrowed from `inflate.rs` because that one
    /// speaks RFC 1951's conventions and this one speaks B.3's — the two agree
    /// today and a shared helper would be a place for them to stop agreeing.
    ///
    /// **Assigned in 64 bits, and only up to [`MAX_PREFIX_BITS`].** A custom
    /// table's prefix lengths are the file's (7.4.13 gives them up to eight
    /// bits each), and so are a text region's symbol code lengths
    /// (7.4.3.1.7). A complete code whose longest prefix is 32 bits ends B.3's
    /// sum at exactly 2^32, which overflowed the `u32` this used to add in,
    /// and an over-subscribed one gets there sooner. In 64 bits neither can:
    /// the sum is at most the number of lines times 2^32. A line longer than
    /// [`decode`](Self::decode) reads can never be matched, and B.3 assigns
    /// the longer lengths after the shorter ones, so leaving it out of the
    /// assignment changes no code a shorter line receives; it keeps its place
    /// in the table and is never chosen, as it was never chosen before.
    fn new(lines: Vec<HuffLine>) -> HuffTable {
        let assigned = |line: &HuffLine| (1..=MAX_PREFIX_BITS).contains(&line.prefix_len);
        let max = lines
            .iter()
            .filter(|line| assigned(line))
            .map(|l| l.prefix_len)
            .max()
            .unwrap_or(0);
        let mut counts = vec![0u64; usize::from(max) + 1];
        for line in lines.iter().filter(|line| assigned(line)) {
            counts[usize::from(line.prefix_len)] += 1;
        }
        let mut first = vec![0u64; usize::from(max) + 2];
        for len in 1..=usize::from(max) {
            first[len + 1] = (first[len] + counts[len]) << 1;
        }
        let mut next = first.clone();
        let mut codes = Vec::with_capacity(lines.len());
        for line in &lines {
            if !assigned(line) {
                codes.push(0);
                continue;
            }
            let len = usize::from(line.prefix_len);
            codes.push(next[len]);
            next[len] += 1;
        }
        HuffTable { lines, codes }
    }

    /// Reads one value, growing a candidate prefix a bit at a time.
    ///
    /// Linear in the table's length per bit, which for tables of at most
    /// twenty lines is cheaper than the structure a faster search would need.
    ///
    /// **The offset is added in 64 bits.** A range line may carry 32 bits of
    /// offset (B.1's last line does, and so does every lower and upper range
    /// line), and an offset of 2^31 or more read as an `i32` is negative:
    /// B.1's 65 808 plus `0xFFFF_FFFF` came out as 65 807, and B.3's lower
    /// line as -256. A value outside 32 bits is not a value any field here
    /// holds, so it ends the read like a truncation does.
    fn decode(&self, reader: &mut BitReader<'_>) -> Option<HuffValue> {
        let mut code = 0u32;
        let mut len = 0u8;
        while len < MAX_PREFIX_BITS {
            code = (code << 1) | reader.bit()?;
            len += 1;
            for (line, assigned) in self.lines.iter().zip(&self.codes) {
                if line.prefix_len != len || *assigned != u64::from(code) {
                    continue;
                }
                let low = i64::from(line.range_low);
                return Some(match line.kind {
                    LineKind::Oob => HuffValue::Oob,
                    LineKind::Lower => {
                        let offset = reader.bits(u32::from(line.range_len))?;
                        HuffValue::Value(i32::try_from(low - i64::from(offset)).ok()?)
                    }
                    LineKind::Normal => {
                        let offset = reader.bits(u32::from(line.range_len))?;
                        HuffValue::Value(i32::try_from(low + i64::from(offset)).ok()?)
                    }
                });
            }
        }
        None
    }

    /// The value, refusing the out-of-band marker a caller did not expect.
    fn value(&self, reader: &mut BitReader<'_>) -> Option<i32> {
        match self.decode(reader)? {
            HuffValue::Value(v) => Some(v),
            HuffValue::Oob => None,
        }
    }
}

/// Table B.1, which counts sizes: bitmap sizes, aggregate instance counts and
/// the export runs of 6.5.10.
fn table_b1() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(1, 4, 0),
        HuffLine::normal(2, 8, 16),
        HuffLine::normal(3, 16, 272),
        HuffLine::normal(3, 32, 65_808),
    ])
}

/// Table B.2, the symbol-width deltas, which needs an out-of-band value to end
/// a height class.
fn table_b2() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(1, 0, 0),
        HuffLine::normal(2, 0, 1),
        HuffLine::normal(3, 0, 2),
        HuffLine::normal(4, 3, 3),
        HuffLine::normal(5, 6, 11),
        HuffLine::normal(6, 32, 75),
        HuffLine::oob(6),
    ])
}

/// Table B.3, the symbol-width deltas over a range that runs both ways.
fn table_b3() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(8, 8, -256),
        HuffLine::normal(1, 0, 0),
        HuffLine::normal(2, 0, 1),
        HuffLine::normal(3, 0, 2),
        HuffLine::normal(4, 3, 3),
        HuffLine::normal(5, 6, 11),
        HuffLine::lower(8, -257),
        HuffLine::normal(7, 32, 75),
        HuffLine::oob(6),
    ])
}

/// Table B.4, the height-class deltas.
fn table_b4() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(1, 0, 1),
        HuffLine::normal(2, 0, 2),
        HuffLine::normal(3, 0, 3),
        HuffLine::normal(4, 3, 4),
        HuffLine::normal(5, 6, 12),
        HuffLine::normal(5, 32, 76),
    ])
}

/// Table B.5, the height-class deltas over a range that runs both ways.
fn table_b5() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(7, 8, -255),
        HuffLine::normal(1, 0, 1),
        HuffLine::normal(2, 0, 2),
        HuffLine::normal(3, 0, 3),
        HuffLine::normal(4, 3, 4),
        HuffLine::normal(5, 6, 12),
        HuffLine::lower(7, -256),
        HuffLine::normal(6, 32, 76),
    ])
}

/// Table B.6, a text region's first-symbol coordinate, which runs both ways.
fn table_b6() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(5, 10, -2048),
        HuffLine::normal(4, 9, -1024),
        HuffLine::normal(4, 8, -512),
        HuffLine::normal(4, 7, -256),
        HuffLine::normal(5, 6, -128),
        HuffLine::normal(5, 5, -64),
        HuffLine::normal(4, 5, -32),
        HuffLine::normal(2, 7, 0),
        HuffLine::normal(3, 7, 128),
        HuffLine::normal(3, 8, 256),
        HuffLine::normal(4, 9, 512),
        HuffLine::normal(4, 10, 1024),
        HuffLine::lower(6, -2049),
        HuffLine::normal(6, 32, 2048),
    ])
}

/// Table B.7, a text region's first-symbol coordinate over a wider range.
fn table_b7() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(4, 9, -1024),
        HuffLine::normal(3, 8, -512),
        HuffLine::normal(4, 7, -256),
        HuffLine::normal(5, 6, -128),
        HuffLine::normal(5, 5, -64),
        HuffLine::normal(4, 5, -32),
        HuffLine::normal(4, 5, 0),
        HuffLine::normal(5, 5, 32),
        HuffLine::normal(5, 6, 64),
        HuffLine::normal(4, 7, 128),
        HuffLine::normal(3, 8, 256),
        HuffLine::normal(3, 9, 512),
        HuffLine::normal(3, 10, 1024),
        HuffLine::lower(5, -1025),
        HuffLine::normal(5, 32, 2048),
    ])
}

/// Table B.8, the gap between symbols along a strip.
fn table_b8() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(8, 3, -15),
        HuffLine::normal(9, 1, -7),
        HuffLine::normal(8, 1, -5),
        HuffLine::normal(9, 0, -3),
        HuffLine::normal(7, 0, -2),
        HuffLine::normal(4, 0, -1),
        HuffLine::normal(2, 1, 0),
        HuffLine::normal(5, 0, 2),
        HuffLine::normal(6, 0, 3),
        HuffLine::normal(3, 4, 4),
        HuffLine::normal(6, 1, 20),
        HuffLine::normal(4, 4, 22),
        HuffLine::normal(4, 5, 38),
        HuffLine::normal(5, 6, 70),
        HuffLine::normal(5, 7, 134),
        HuffLine::normal(6, 7, 262),
        HuffLine::normal(7, 8, 390),
        HuffLine::normal(6, 10, 646),
        HuffLine::lower(9, -16),
        HuffLine::normal(9, 32, 1670),
        HuffLine::oob(2),
    ])
}

/// Table B.9, the gap between symbols at twice B.8's resolution.
fn table_b9() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(8, 4, -31),
        HuffLine::normal(9, 2, -15),
        HuffLine::normal(8, 2, -11),
        HuffLine::normal(9, 1, -7),
        HuffLine::normal(7, 1, -5),
        HuffLine::normal(4, 1, -3),
        HuffLine::normal(3, 1, -1),
        HuffLine::normal(3, 1, 1),
        HuffLine::normal(5, 1, 3),
        HuffLine::normal(6, 1, 5),
        HuffLine::normal(3, 5, 7),
        HuffLine::normal(6, 2, 39),
        HuffLine::normal(4, 5, 43),
        HuffLine::normal(4, 6, 75),
        HuffLine::normal(5, 7, 139),
        HuffLine::normal(5, 8, 267),
        HuffLine::normal(6, 8, 523),
        HuffLine::normal(7, 9, 779),
        HuffLine::normal(6, 11, 1291),
        HuffLine::lower(9, -32),
        HuffLine::normal(9, 32, 3339),
        HuffLine::oob(2),
    ])
}

/// Table B.10, the gap between symbols over the widest range.
fn table_b10() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(7, 4, -21),
        HuffLine::normal(8, 0, -5),
        HuffLine::normal(7, 0, -4),
        HuffLine::normal(5, 0, -3),
        HuffLine::normal(2, 2, -2),
        HuffLine::normal(5, 0, 2),
        HuffLine::normal(6, 0, 3),
        HuffLine::normal(7, 0, 4),
        HuffLine::normal(8, 0, 5),
        HuffLine::normal(2, 6, 6),
        HuffLine::normal(5, 5, 70),
        HuffLine::normal(6, 5, 102),
        HuffLine::normal(6, 6, 134),
        HuffLine::normal(6, 7, 198),
        HuffLine::normal(6, 8, 326),
        HuffLine::normal(6, 9, 582),
        HuffLine::normal(6, 10, 1094),
        HuffLine::normal(7, 11, 2118),
        HuffLine::lower(8, -22),
        HuffLine::normal(8, 32, 4166),
        HuffLine::oob(2),
    ])
}

/// Table B.11, a strip's vertical coordinate at the finest resolution.
fn table_b11() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(1, 0, 1),
        HuffLine::normal(2, 1, 2),
        HuffLine::normal(4, 0, 4),
        HuffLine::normal(4, 1, 5),
        HuffLine::normal(5, 1, 7),
        HuffLine::normal(5, 2, 9),
        HuffLine::normal(6, 2, 13),
        HuffLine::normal(7, 2, 17),
        HuffLine::normal(7, 3, 21),
        HuffLine::normal(7, 4, 29),
        HuffLine::normal(7, 5, 45),
        HuffLine::normal(7, 6, 77),
        HuffLine::normal(7, 32, 141),
    ])
}

/// Table B.12, a strip's vertical coordinate.
fn table_b12() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(1, 0, 1),
        HuffLine::normal(2, 0, 2),
        HuffLine::normal(3, 1, 3),
        HuffLine::normal(5, 0, 5),
        HuffLine::normal(5, 1, 6),
        HuffLine::normal(6, 1, 8),
        HuffLine::normal(7, 0, 10),
        HuffLine::normal(7, 1, 11),
        HuffLine::normal(7, 2, 13),
        HuffLine::normal(7, 3, 17),
        HuffLine::normal(7, 4, 25),
        HuffLine::normal(8, 5, 41),
        HuffLine::normal(8, 32, 73),
    ])
}

/// **7.4.2's retained bitmap-coding contexts**: the adaptive state one symbol
/// dictionary leaves behind for another to start from.
///
/// A symbol dictionary's flags carry two bits (7.4.2.1.1): one says this
/// dictionary *consumes* a context, the other says it *retains* one. A file
/// that codes a page as a run of dictionaries can then let the second start
/// where the first finished, which is worth a few per cent on a scan and is
/// why real encoders emit it.
///
/// Both arrays are kept even when the retaining dictionary did not aggregate,
/// because whether the *consumer* aggregates is not knowable here. A consumer
/// whose refinement array is a different length gets a fresh one: the states
/// it wants were never touched, so the initial state is not a degradation but
/// the only thing they can be.
#[derive(Clone)]
struct RetainedContexts {
    /// 6.5.8.1's generic contexts, `1 << template_bits(SDTEMPLATE)` of them.
    generic: MqContexts,
    /// 6.5.8.2's refinement contexts, sized by `SDRTEMPLATE`.
    refine: MqContexts,
}

/// A.1's integer decoders and 6.3's refinement states, as one bundle.
///
/// 6.5.8.2 is why this is a struct rather than a pile of locals: a symbol
/// dictionary that aggregates runs 6.4's text region procedure **over its own
/// decoder**, so every one of these has to survive from the dictionary into
/// the text region and back out to the next symbol. Handing them over as a
/// bundle is what makes that sharing hard to get wrong.
struct ArithContexts {
    iadh: MqContexts,
    iadw: MqContexts,
    iaex: MqContexts,
    iaai: MqContexts,
    iadt: MqContexts,
    iafs: MqContexts,
    iads: MqContexts,
    iait: MqContexts,
    iari: MqContexts,
    iardw: MqContexts,
    iardh: MqContexts,
    iardx: MqContexts,
    iardy: MqContexts,
    iaid: MqContexts,
}

impl ArithContexts {
    fn new(code_len: u32) -> ArithContexts {
        ArithContexts {
            iadh: MqContexts::new(INT_CONTEXTS),
            iadw: MqContexts::new(INT_CONTEXTS),
            iaex: MqContexts::new(INT_CONTEXTS),
            iaai: MqContexts::new(INT_CONTEXTS),
            iadt: MqContexts::new(INT_CONTEXTS),
            iafs: MqContexts::new(INT_CONTEXTS),
            iads: MqContexts::new(INT_CONTEXTS),
            iait: MqContexts::new(INT_CONTEXTS),
            iari: MqContexts::new(INT_CONTEXTS),
            iardw: MqContexts::new(INT_CONTEXTS),
            iardh: MqContexts::new(INT_CONTEXTS),
            iardx: MqContexts::new(INT_CONTEXTS),
            iardy: MqContexts::new(INT_CONTEXTS),
            iaid: MqContexts::new(iaid_contexts(code_len)),
        }
    }
}

/// The most symbols one dictionary may export or decode.
///
/// `SDNUMNEWSYMS` and `SDNUMEXSYMS` are 32-bit and attacker-controlled, and
/// each new symbol is an allocation.
///
/// | | Symbols |
/// | --- | --- |
/// | The most any fixture in this repository spends | 3 |
/// | The most any file in the corpus spends | 2 478 |
/// | A 200-page bilevel scan sharing one global dictionary | 20 000 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **100 000 (estimate)** |
///
/// **The third figure is arithmetic and the ledger says so.** A corpus holds
/// the documents it happens to hold, and a cap calibrated on its worst would
/// refuse the next longer scan, so the number here is argued instead: a
/// 300 dpi A4 text page reduces to a few hundred distinct
/// glyph bitmaps, and 200 pages of them saturate a shared dictionary in the
/// low tens of thousands. That is the same currency
/// `crates/tinker-pdf/tests/bounds_ledger.rs`'s comic and fixed-document
/// yardsticks are already in — *arithmetic about a plausible file, written
/// down so it can be argued with* — and the word **estimate** is in the
/// published figure so a reader cannot mistake it for the other kind.
///
/// The second row is a measurement and was **11** until tier 0's production
/// corpus arrived with real OCR JBIG2; the figure above it is that corpus's,
/// re-measured 26 September 2026 by `crates/tinker-pdf/tests/jbig2_census.rs`
/// over 118 JBIG2-bearing files. It corroborates the estimate from below — a
/// real scanned document asks for a fortieth of this cap — which is the
/// direction that makes an estimate safe rather than the one that makes it
/// wrong.
///
/// Reachable: `SDNUMNEWSYMS` is a 32-bit field at 7.4.2.1.5, read straight off
/// the segment header, so **twelve bytes of dictionary data** may ask for
/// 4 294 967 295 symbols — which
/// `a_dictionary_declaring_more_symbols_than_the_cap_is_refused_by_name`
/// builds.
pub const MAX_JBIG2_SYMBOLS: u32 = 100_000;

/// The most pixels one dictionary's symbols may occupy in total.
///
/// A per-symbol bound is not a work bound once the count branches: ten thousand
/// symbols of a thousand pixels each is a bitmap nobody asked for, and every
/// one of them is individually reasonable.
///
/// | | Pixels |
/// | --- | --- |
/// | The most any fixture in this repository spends | 72 — Annex H's two six-by-six symbols |
/// | The most any file in the corpus spends | 1 568 118 |
/// | A 200-page bilevel scan sharing one global dictionary | 25 000 000 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **67 108 864 (estimate)** |
///
/// The third figure is [`MAX_JBIG2_SYMBOLS`]'s estimate carried through: 20 000
/// glyph bitmaps at a 25 x 50 box, which is roughly what a 10-point glyph
/// occupies at 300 dpi. The margin over it is 2.7x — the same order as
/// [`crate::MAX_PNG_SAMPLES`]'s over a comic page, and the same `1 << 26`.
///
/// **The second row arrived on 26 September 2026 and was blank before it**, and
/// the blank is worth a sentence because of how long it lasted. A symbol's
/// width and height are nowhere in a segment header — 6.5.5 accumulates both
/// inside the arithmetic coder — so `crates/tinker-pdf/tests/jbig2_census.rs`,
/// which shares no code with this decoder on purpose, could count symbols and
/// could not measure one. It carried a `max_symbol_pixels` field that nothing
/// assigned, and printed `not measured` rather than the zero that field held.
/// It now decodes instead, through [`decode_measured`], and the figure is the
/// largest total any one dictionary in five corpora spends: **1 568 118**, in
/// `safedocs/0000337.pdf`. This cap clears it by **42.8x** and the estimate
/// above it by 16x, so the arithmetic was not wrong — a real scan spends a
/// fortieth of it, exactly as [`MAX_JBIG2_SYMBOLS`]'s does.
///
/// It is also why this cap is **not** lowered to bound the time a dictionary
/// spends, which [`MAX_JBIG2_WORK_MULTIPLE`] and
/// [`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE`] bound instead: the 25 000 000 is what a
/// plausible 200-page scan sharing one dictionary asks for, the corpus's own
/// worst is a 46-page one, and a cap set below the estimate on the strength
/// of a smaller document is the failure `no_bound_refuses_a_real_book` exists
/// to catch.
///
/// Reachable: a symbol's width and height each accumulate from Annex B deltas
/// whose tables carry 32-bit ranges, and each is refused only above
/// `u32::MAX`, so **one** symbol may ask for 18 446 744 065 119 617 025 pixels
/// before a second is read — which
/// `a_dictionary_past_the_symbol_pixel_cap_is_refused_before_it_allocates`
/// builds, in two.
pub const MAX_JBIG2_SYMBOL_PIXELS: u64 = 1 << 26;

/// **The most times one symbol may span the page it will be drawn onto.**
///
/// The three caps above bound counts and totals. This one bounds a *single
/// symbol*, and it is the only bound in this crate that is a property of the
/// symbol and its page **together** — 7.4.7 makes the image dictionary's
/// `/Width` and `/Height` the page an embedded stream's regions are composited
/// onto, and a symbol wider or taller than that is drawable only by clipping.
///
/// | | Multiples of the page |
/// | --- | --- |
/// | The most any fixture in this repository spends | 1 |
/// | The most any file in the corpus spends | 1 |
/// | A 200-page bilevel scan sharing one global dictionary | 1 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **4** |
///
/// **Measured rather than argued, which is the difference between this row and
/// the three above it.** `crates/tinker-pdf/tests/jbig2_census.rs` decodes
/// every symbol of every JBIG2 image in the five fetched corpora and reports
/// the smallest whole multiple of each image's own page that admits all of its
/// symbols. Over 118 JBIG2-bearing files it is **1**: not one symbol in the
/// corpus — synthetic fixture or real OCR scan — is wider or taller than the
/// page it is drawn onto. The margin here is therefore **4x the worst real
/// document**, which is the same order as
/// [`MAX_JBIG2_SYMBOL_PIXELS`]'s 2.7x over its own yardstick and
/// [`crate::MAX_PNG_SAMPLES`]'s over a comic page.
///
/// **T.88 does not forbid a symbol larger than its page**, so this is a bound
/// this build chooses rather than one the format states — which under ruling 3
/// is exactly why it needed the measurement first.
///
/// Charged **per dimension** rather than per area, deliberately. A symbol one
/// row tall and a page's worth of pixels wide has the page's *area* and none
/// of its shape, and clipping it to the page loses all but one row of it; an
/// area bound admits that symbol and a per-dimension bound does not. The seed
/// `fuzz/corpus/jbig2/symbol-dictionary-spends-the-pixel-budget` is that
/// symbol, 246 988 by 1 against a page of 1 by 1.
///
/// Reachable: a symbol's width accumulates from Annex B deltas to `u32::MAX`
/// while the page may be one pixel wide, so **one** symbol may span the page
/// 4 294 967 295 times — which
/// `a_symbol_larger_than_its_page_is_refused_at_the_first_symbol` builds.
pub const MAX_JBIG2_SYMBOL_PAGE_MULTIPLE: u32 = 4;

/// **What a symbol dictionary is decoded against.**
///
/// Three things that used to be two loose parameters and a field nobody
/// carried: the caller's output ceiling, the page geometry every symbol in
/// this dictionary will be composited onto, and the tally
/// [`Jbig2SymbolExtent`] hands a census. They travel together because the
/// second exists for the first time here — a dictionary decoded without
/// knowing its page cannot tell a glyph from a symbol a quarter of a million
/// pixels wide on a one-pixel page.
struct SymbolPage {
    /// [`Jbig2Params::width`]: the page's own width, which is the authority
    /// for an embedded stream (ISO 32000-1 7.4.7) and not the page
    /// information segment's.
    width: u32,
    /// [`Jbig2Params::height`], likewise.
    height: u32,
    /// The caller's output ceiling, unchanged.
    ceiling: usize,
    /// What this stream's dictionaries have asked for so far. Carried by value
    /// because [`Jbig2SymbolExtent`] is `Copy` and a borrow of one field of
    /// [`Page`] cannot live across a call that already holds references into
    /// another.
    extent: Jbig2SymbolExtent,
    /// What the whole decode has left to spend, carried in and out by value
    /// for `extent`'s reason.
    work: Work,
}

impl SymbolPage {
    fn new(
        width: u32,
        height: u32,
        ceiling: usize,
        extent: Jbig2SymbolExtent,
        work: Work,
    ) -> SymbolPage {
        SymbolPage {
            width,
            height,
            ceiling,
            extent,
            work,
        }
    }

    /// Whether one symbol spans this page more often than the decode is let
    /// ([`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE`]), in either dimension.
    ///
    /// `max(1)` on each side because a page of no pixels would refuse every
    /// symbol there is, and a page of *one* pixel is a real thing a caller
    /// asks for — the fuzz target's first knob bit chooses it.
    ///
    /// Computed in `u64` because the allowance is a product of two 32-bit
    /// numbers and the point of the check is to be reached by the large ones.
    fn oversized(&self, width: u32, height: u32) -> bool {
        let multiple = u64::from(self.work.limits.max_symbol_page_multiple);
        u64::from(width) > u64::from(self.width.max(1)) * multiple
            || u64::from(height) > u64::from(self.height.max(1)) * multiple
    }
}

/// **The most work one decode may spend, as a multiple of the pixels its
/// caller's ceiling holds** — the output ceiling's, or the smaller
/// [`Jbig2Params::work_ceiling`] a caller that knows the image names.
///
/// Every other bound in this decoder is on *one* thing — a region, a symbol, a
/// dictionary's symbols, a region's instances — and none of them is on the
/// decode. They multiply: a stream of `n` dictionaries may spend
/// [`MAX_JBIG2_SYMBOL_PIXELS`] `n` times, `n` regions may each be as large as
/// the ceiling, a text region may composite a symbol sixteen times the page's
/// area [`MAX_JBIG2_TEXT_INSTANCES`] times, and a halftone grid as large as the
/// ceiling may stamp a pattern as large as the ceiling in every cell. This is
/// the one bound on the product, and it is set against the one number a caller
/// gives about how much it wants: the ceiling every bitmap here is already
/// refused against.
///
/// | | Multiples of the ceiling |
/// | --- | --- |
/// | The most any fixture in this repository spends | 13 |
/// | The most any file in the corpus spends | not measured |
/// | A 200-page bilevel scan sharing one global dictionary | 7 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **16 (estimate)** |
///
/// **The unit is one pixel or one decision, and it is counted rather than
/// estimated.** A decode is charged, before the work where the work's size is
/// known and from [`MqDecoder::take_decisions`] where it is not:
///
/// - every arithmetic decision a symbol dictionary or a text region makes,
///   integers and symbol identifiers included — an adaptive coder decides tens
///   of thousands of pixels per byte once its contexts are skewed, and none at
///   all per byte past a marker, so its decisions are the only honest count;
/// - every bitmap a segment produces — a generic, refinement, text or halftone
///   region, a pattern dictionary's or a Huffman height class's collective
///   bitmap, a halftone's grey-scale planes — at its area;
/// - every placement a text region or a halftone region composites, at the
///   placed bitmap's area;
/// - every bitmap one segment copies out of another's — a dictionary's
///   imports, a text region's symbols, a halftone's patterns, a refinement's
///   intermediate reference — at its packed bytes, and at least one each,
///   because a referred-to list may name the same dictionary a thousand times;
/// - every element, on top of its pixels, at [`JBIG2_ELEMENT_COST`]: each
///   pattern a pattern dictionary slices out, and each symbol a dictionary
///   imports or exports, a text region gathers or a halftone's patterns copy;
/// - every page information segment that paints the page black, at the
///   page's packed bytes.
///
/// What is **not** charged is work bounded by something that is: compositing a
/// region onto the page, the window a refinement reads, the pixels a slice or
/// an export reads, the Gray-code passes over planes, and the symbols a
/// dictionary decodes and does not export, which are dropped with it and
/// never more than [`MAX_JBIG2_SYMBOLS`].
///
/// **The third row is arithmetic and the published figure says so.** The page
/// is 300 dpi A4, 8 699 840 pixels, decoded at a ceiling of exactly its own
/// packed size — the tightest a caller can pass and still get the page, so
/// the multiple is the largest a real caller can see. Its global dictionary
/// costs 25.4 million — the 25 000 000 pixels [`MAX_JBIG2_SYMBOL_PIXELS`]'s own
/// ledger estimates for this scan, and the integers that size its 20 000
/// symbols — exporting those symbols 1.3 million, copying them into the
/// page's text region 5.3 million more, the region itself 8.7 million, its
/// 5 000 placements of a 25 x 50 glyph 6.3 million, and a generic region
/// beside it for the figures another 8.7 million: 55.6 million, which is 6.4
/// pages and rounds up to 7. The cap clears it by 2.3x, between
/// [`MAX_JBIG2_SYMBOL_PIXELS`]'s 2.7x and [`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE`]'s 4x
/// over theirs. It binds a caller that sized its ceiling to the page it
/// expects — the `jbig2` fuzz target's 64 KiB, for one, which is 8 388 608
/// units.
///
/// **The engine names a work ceiling, because its output ceiling says
/// nothing about one image.** It decodes every stream under
/// `MAX_DECODED_STREAM`, 128 MiB, and sixteen times the 2^30 pixels that holds
/// was 17 179 869 184 units on the render path: sixteen copies of a 117-byte
/// dictionary spun past its marker, 2 078 bytes, decoded for 7.6 to 10.2 s in
/// release and nothing refused them. The engine now passes the image's own
/// `/Width` x `/Height` plus 8 388 608 pixels, so that one shared dictionary
/// as large as [`MAX_JBIG2_SYMBOL_PIXELS`] admits is twice covered on the
/// smallest image that names it (`jbig2_work_ceiling` in
/// `crates/tinker-pdf/src/resources.rs` has the argument). The scan above
/// spends 3.3 of those multiples; the same 2 078 bytes stop at 134 251 481
/// units in 1.3 s.
///
/// **The second row is owed rather than zero.** `crates/tinker-pdf/tests/jbig2_census.rs`
/// reports each image's work as a multiple of its own packed page through
/// [`Jbig2SymbolExtent::work`], and the fetched corpora were not in the
/// container this bound was written in. The first row is every committed seed
/// this cap does not stop, at the 64 KiB its fuzz target decodes under:
/// `symbol-dictionary-template-0-custom-at` is the most, 6 734 896 units of
/// 524 288, which is 12.8 and rounds up to 13.
///
/// **Why a ceiling and not the page.** A dictionary in `/JBIG2Globals` is
/// decoded whole by every image that names it, and an image may be a small
/// mask on a large page whose glyphs a shared dictionary holds for two hundred
/// pages — so a bound on the page's area alone would refuse a document by the
/// shape of its producer. A ceiling is the caller's own statement of scale:
/// the output ceiling, which every bitmap in this decoder already answers to,
/// or a work ceiling whose caller has put a floor for that dictionary in it.
///
/// Reachable: the fuzz seed `symbol-dictionary-spun-past-its-marker` is 257
/// bytes whose dictionary makes 51 687 155 arithmetic decisions — 51 532 206
/// pixels across 38 730 symbols and the integers that size them, all but 945
/// of the decisions made after its coder reached a marker and was feeding
/// itself 1-bits — on a 37 x 56 page under a 64 KiB ceiling: **98.6 times**
/// what that ceiling holds. One dictionary may ask for 128 times it, and a
/// stream holds as many dictionaries as its bytes have room for, which
/// `the_decode_stops_at_the_work_budget_however_the_work_is_split` builds in
/// five shapes.
pub const MAX_JBIG2_WORK_MULTIPLE: u64 = 16;

/// **What one element costs on top of its pixels**, in
/// [`MAX_JBIG2_WORK_MULTIPLE`]'s units.
///
/// An element is a bitmap the decoder keeps a `Bitmap` of its own for: a
/// pattern a pattern dictionary slices out (6.7.5 step 4), and a symbol a
/// dictionary imports or exports, a text region gathers or a halftone's
/// patterns copy. Its pixels are charged already, but a one-pixel element is
/// one unit for about seventy bytes on a 64-bit target: its `Bitmap`'s 40
/// bytes of fields and its pixels' own heap block. Charged that one unit,
/// the fuzz target's budget of 8 388 608 made as many one-pixel patterns,
/// about 600 MB. Charged this as well, an element costs about what it holds,
/// so the elements a decode makes are bounded by their count, whatever their
/// size.
///
/// A constant rather than `size_of::<Bitmap>()`, which is smaller on
/// `wasm32`, so a decode stops at the same element on every target
/// (ruling 4).
pub const JBIG2_ELEMENT_COST: u64 = 64;

/// What one decode has left to spend, in [`MAX_JBIG2_WORK_MULTIPLE`]'s units.
///
/// **Refusing is final.** A charge that does not fit spends everything that
/// was left, so every charge after it refuses too and the segment loop stops:
/// past the budget nothing more is decoded, which is the only reading of
/// "bounded" a caller can rely on. The page keeps whatever regions were
/// composited before it, which is ruling 2's bargain — the decode degrades to
/// what it had drawn, and the warning says why it stopped.
#[derive(Clone, Copy, Debug)]
struct Work {
    /// What the decode is held to besides.
    limits: Jbig2Limits,
    left: u64,
    /// What the decode has asked for, the refused charge included, which is
    /// the figure [`Jbig2SymbolExtent::work`] reports.
    asked: u64,
    /// The elements the decode has been charged for, the refused charge's
    /// included, which is the figure [`Jbig2SymbolExtent::elements`] reports.
    elements: u64,
    /// Whether a charge has been refused. Not the same as nothing being left:
    /// a decode that spends its budget exactly has refused nothing, and the
    /// segment after it — the first that asks for anything — is the one that
    /// says so.
    refused: bool,
}

impl Work {
    /// The budget for a decode under `ceiling` bytes of output.
    #[cfg(test)]
    fn new(ceiling: usize) -> Work {
        Work::within(ceiling, None, Jbig2Limits::DEFAULT)
    }

    /// The budget for a decode under `ceiling` bytes of output whose caller
    /// measures its work against `work_ceiling` pixels
    /// ([`Jbig2Params::work_ceiling`]): the smaller of the two, as many times as
    /// `limits` have it ([`MAX_JBIG2_WORK_MULTIPLE`]).
    fn within(ceiling: usize, work_ceiling: Option<u64>, limits: Jbig2Limits) -> Work {
        let pixels = (ceiling as u64).saturating_mul(8);
        let pixels = work_ceiling.map_or(pixels, |work| work.min(pixels));
        Work {
            left: pixels.saturating_mul(limits.max_work_multiple),
            limits,
            asked: 0,
            elements: 0,
            refused: false,
        }
    }

    /// Spends one element made out of pixels already charged: a pattern
    /// sliced out of its collective bitmap, or a symbol exported.
    fn element(&mut self) -> bool {
        self.elements = self.elements.saturating_add(1);
        self.spend(JBIG2_ELEMENT_COST)
    }

    /// Spends copying `elements` out of one segment's list into another's.
    fn copy(&mut self, elements: &[Bitmap]) -> bool {
        self.elements = self.elements.saturating_add(elements.len() as u64);
        self.spend(copy_cost(elements))
    }

    /// Spends `units` of work that is about to be done or was just done.
    fn spend(&mut self, units: u64) -> bool {
        self.asked = self.asked.saturating_add(units);
        match self.left.checked_sub(units) {
            Some(left) => {
                self.left = left;
                true
            }
            None => {
                self.left = 0;
                self.refused = true;
                false
            }
        }
    }

    /// Whether `units` of work that a coder is about to do would still fit,
    /// without spending them: the coder's own count spends them afterwards,
    /// through [`Work::settle`], so a symbol is checked before it is decoded
    /// and charged exactly once.
    fn affords(&mut self, units: u64) -> bool {
        if units <= self.left {
            return true;
        }
        self.asked = self.asked.saturating_add(units);
        self.left = 0;
        self.refused = true;
        false
    }

    /// Spends every decision `coder` has made since it was last settled.
    fn settle(&mut self, coder: &mut MqDecoder<'_>) -> bool {
        self.spend(coder.take_decisions())
    }

    /// Whether a charge was refused, which ends the decode.
    fn stopped(&self) -> bool {
        self.refused
    }
}

/// What copying `elements` out of one segment's list into another's costs:
/// each its packed bytes and [`JBIG2_ELEMENT_COST`].
fn copy_cost(elements: &[Bitmap]) -> u64 {
    elements
        .iter()
        .map(|bitmap| (bitmap.bits.len() as u64).saturating_add(JBIG2_ELEMENT_COST))
        .fold(0, u64::saturating_add)
}

/// What copying one region's bitmap costs: its packed bytes, and at least one,
/// since an empty-looking bitmap is still an allocation. A region is not an
/// element, so it carries no [`JBIG2_ELEMENT_COST`].
fn region_copy_cost(region: &Bitmap) -> u64 {
    (region.bits.len() as u64).max(1)
}

/// What a bitmap of these dimensions costs to produce, one unit a pixel.
fn area(width: u32, height: u32) -> u64 {
    u64::from(width) * u64::from(height)
}

/// **Clause 6.5.9: a symbol dictionary, Huffman-coded.**
///
/// The shape of the loop is 6.5.5's — height classes, each a run of widths —
/// but the symbols are not coded individually. Each class arrives as one
/// *collective bitmap* as wide as its symbols laid side by side, and the
/// symbols are cut out of it afterwards. That is why this is a separate
/// function rather than a branch inside the arithmetic one: only the outer
/// loop is shared, and sharing it would mean threading two decoders through
/// every line of it.
fn symbol_dictionary_huffman(
    flags: u16,
    reader: &mut Reader<'_>,
    imported: &[Bitmap],
    custom: &mut CustomTables<'_>,
    page: &mut SymbolPage,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<Vec<Bitmap>> {
    let ceiling = page.ceiling;
    // 7.4.2.1.1 bits 2 to 7 pick the tables, and 7.4.2.1.6 says a selector
    // asking for a custom one takes the next referred-to Tables segment in
    // reference order -- so these four are read in the clause's own order and
    // the cursor is only advanced by the ones that ask.
    let dh = match (flags >> 2) & 0x0003 {
        0 => table_b4(),
        1 => table_b5(),
        3 => custom.take(warnings)?,
        _ => {
            note(warnings, Jbig2Refusal::HuffmanDhSelector);
            return None;
        }
    };
    let dw = match (flags >> 4) & 0x0003 {
        0 => table_b2(),
        1 => table_b3(),
        3 => custom.take(warnings)?,
        _ => {
            note(warnings, Jbig2Refusal::HuffmanDwSelector);
            return None;
        }
    };
    // Bit 6 is `SDHUFFBMSIZE` and bit 7 `SDHUFFAGGINST`, each one bit: B.1 or
    // the next custom table. The export runs of 6.5.10 are always B.1, which
    // is why `sizes` stays separate from both.
    let bm_size = if (flags >> 6) & 0x0001 == 0 {
        table_b1()
    } else {
        custom.take(warnings)?
    };
    let agg_inst = if (flags >> 7) & 0x0001 == 0 {
        table_b1()
    } else {
        custom.take(warnings)?
    };
    let sizes = table_b1();
    let refagg = flags & 0x0002 != 0;
    let rtemplate = ((flags >> 12) & 0x0001) as u8;
    // 6.5.8.2.2's own tables when the dictionary aggregates. Unlike a text
    // region's, these are fixed by the clause rather than selected: the
    // reference offsets come through B.15 and the count through B.1.
    let offsets = table_b15();

    // 7.4.2.1.3: the refinement AT pair sits between the flags and the two
    // counts. 7.4.2.1.2's generic AT does not exist on this road — a Huffman
    // dictionary codes no generic region — so this is the first thing read.
    let mut refine_at = NOMINAL_REFINE_AT;
    if refagg && rtemplate == 0 {
        for slot in &mut refine_at {
            let (Some(dx), Some(dy)) = (reader.i8(), reader.i8()) else {
                note(warnings, Jbig2Refusal::Truncated);
                return None;
            };
            *slot = (dx, dy);
        }
    }
    let template = refine_template(rtemplate, refine_at);

    let num_ex = reader.u32()?;
    let num_new = reader.u32()?;
    let limits = page.work.limits;
    if num_new > limits.max_symbols || num_ex > limits.max_symbols {
        note(warnings, Jbig2Refusal::SymbolCountCap);
        return None;
    }

    // 6.5.8.2.3, and `max(1)` because this road reads the symbol's identity as
    // a plain field of that many bits: a zero-width field would read nothing
    // and leave every reference pointing at symbol zero.
    let code_len = symbol_code_length(imported.len().checked_add(num_new as usize)?).max(1);

    let rest = reader.rest();
    let mut bits = BitReader::new(rest);
    // 6.5: imported and new share one index space, as on the arithmetic road,
    // because 6.5.8.2 refines against both.
    let base = imported.len();
    if !page.work.copy(imported) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    let mut pool: Vec<Bitmap> = imported.to_vec();
    // **One set of 6.3 states for the whole dictionary.** 6.5.8.1 says a
    // dictionary carries its adaptive states from one symbol to the next, and
    // that is as true of refinement as of the generic procedure — the coder
    // restarts at each byte-aligned sub-stream because the stream does, but
    // the statistics do not. Resetting these decodes the first refined symbol
    // correctly and every one after it as noise, which reads exactly like a
    // wrong context template and is why it took a corpus picture to find.
    let mut refine_contexts = MqContexts::new(if refagg { 1 << template.bits() } else { 0 });
    let mut spent: u64 = 0;
    let mut height: i64 = 0;

    while ((pool.len() - base) as u32) < num_new {
        height = height.checked_add(i64::from(dh.value(&mut bits)?))?;
        if height <= 0 || height > i64::from(u32::MAX) {
            note(warnings, Jbig2Refusal::SymbolHeightOutOfRange);
            return None;
        }

        // The widths of this class, and nothing else: the pixels come later.
        let mut widths: Vec<u32> = Vec::new();
        let mut width: i64 = 0;
        let mut total: i64 = 0;
        // Out of band ends the height class, which is why this is a
        // `while let` over the value rather than a loop with a break.
        while let HuffValue::Value(delta) = dw.decode(&mut bits)? {
            width = width.checked_add(i64::from(delta))?;
            if width <= 0 || width > i64::from(u32::MAX) {
                note(warnings, Jbig2Refusal::SymbolWidthOutOfRange);
                return None;
            }
            if ((pool.len() - base) + widths.len()) as u64 >= u64::from(num_new) {
                note(warnings, Jbig2Refusal::MoreSymbolsThanDeclared);
                return None;
            }
            total = total.checked_add(width)?;
            spent = spent.checked_add((width as u64).checked_mul(height as u64)?)?;
            page.extent.record(width as u32, height as u32, spent);
            // Before the total, because this one is about *this* symbol and
            // says so: a dictionary whose first symbol is larger than the page
            // is refused at that symbol rather than after spending the budget.
            if page.oversized(width as u32, height as u32) {
                note(warnings, Jbig2Refusal::SymbolLargerThanPage);
                return None;
            }
            if spent > limits.max_symbol_pixels {
                note(warnings, Jbig2Refusal::SymbolPixelCap);
                return None;
            }
            if !refagg {
                widths.push(width as u32);
                continue;
            }

            // 6.5.8.2 over Huffman: the symbol is refined one at a time rather
            // than sliced out of a collective bitmap, so this height class
            // never reaches 6.5.9's shared read below.
            let instances = agg_inst.value(&mut bits)?;
            if instances <= 0 || instances as u32 > limits.max_text_instances {
                note(warnings, Jbig2Refusal::AggregateInstanceCap);
                return None;
            }
            let Some(mut symbol) = Bitmap::new(width as u32, height as u32, ceiling) else {
                note(warnings, Jbig2Refusal::RegionTooLarge);
                return None;
            };
            // The refinement below is arithmetic even on this road, so it is
            // charged by its own coder once it has run; this only asks whether
            // a symbol this size could still be afforded.
            if !page.work.affords(area(width as u32, height as u32)) {
                note(warnings, Jbig2Refusal::WorkCap);
                return None;
            }

            if instances == 1 {
                // 6.5.8.2.2: one instance, and the three values it needs come
                // straight off this reader — the identity as a plain field of
                // `SBSYMCODELEN` bits, the offsets through B.15.
                let id = bits.bits(code_len)? as usize;
                let rdx = offsets.value(&mut bits)?;
                let rdy = offsets.value(&mut bits)?;
                let bmsize = bm_size.value(&mut bits)?;
                if bmsize < 0 {
                    return None;
                }
                bits.align();
                let start = bits.byte_position();
                let end = start.checked_add(bmsize as usize)?;
                let Some(bytes) = rest.get(start..end) else {
                    note(warnings, Jbig2Refusal::Truncated);
                    return None;
                };
                let Some(reference) = pool.get(id) else {
                    note(warnings, Jbig2Refusal::SymbolIndexOutOfRange);
                    return None;
                };
                // 6.5.8.2.2's offset is RDX and RDY themselves; see the
                // arithmetic road's copy of this for what settled it.
                let (dx, dy) = (i64::from(rdx), i64::from(rdy));
                let mut coder = MqDecoder::new(bytes);
                decode_refinement_into(
                    &mut coder,
                    &mut refine_contexts,
                    &template,
                    false,
                    reference,
                    (i32::try_from(dx).ok()?, i32::try_from(dy).ok()?),
                    &mut symbol,
                );
                if !page.work.settle(&mut coder) {
                    note(warnings, Jbig2Refusal::WorkCap);
                    return None;
                }
                bits.seek_byte(end)?;
            } else {
                // 6.5.8.2.1: more than one instance and the symbol is a text
                // region in its own right, read over this same bit reader.
                // The tables are fixed by the clause rather than selected,
                // which is why none of them comes from the segment header.
                let Some(codes) = flat_code(code_len, pool.len().max(1)) else {
                    note(warnings, Jbig2Refusal::SymbolCodeUnbuildable);
                    return None;
                };
                let tables = TextTables {
                    refine: Some(RefineTables {
                        rdw: table_b15(),
                        rdh: table_b15(),
                        rdx: table_b15(),
                        rdy: table_b15(),
                        rsize: table_b1(),
                    }),
                    fs: table_b6(),
                    ds: table_b8(),
                    dt: table_b11(),
                };
                let params = TextParams {
                    symbols: &pool,
                    instances: instances as u32,
                    strips: 1,
                    log_strips: 0,
                    corner: corner::TOPLEFT,
                    // 6.5.8.2.1 fixes every one of the aggregate's
                    // parameters; TRANSPOSED is one of them, and it is 0.
                    transposed: false,
                    comb_op: 0,
                    ds_offset: 0,
                    refine: Some(refine_template(rtemplate, refine_at)),
                    code_len,
                };
                let mut inner = Some((
                    tables,
                    codes,
                    BitReader {
                        bytes: rest,
                        at: bits.at,
                    },
                ));
                // The arithmetic decoder and its contexts are unreachable on
                // this road — every read below goes through the tables — so
                // they are empty rather than meaningful.
                let mut coder = MqDecoder::new(&[]);
                let mut cx = ArithContexts::new(code_len);
                let drawn = text_region_procedure(
                    &params,
                    &mut Arith {
                        coder: &mut coder,
                        ints: &mut cx,
                        refine: &mut refine_contexts,
                    },
                    &mut inner,
                    ceiling,
                    &mut page.work,
                    &mut symbol,
                    warnings,
                );
                let (_, _, reader) = inner?;
                bits.at = reader.at;
                drawn?;
            }
            pool.push(symbol);
        }
        if widths.is_empty() {
            continue;
        }

        // 6.5.9: the collective bitmap. `BMSIZE` of zero means it is stored
        // uncompressed, one row of `total` bits padded to a byte; anything
        // else is that many bytes of MMR, which is the same T.6 decoder a fax
        // and a generic region already use.
        let bmsize = bm_size.value(&mut bits)?;
        if bmsize < 0 {
            return None;
        }
        bits.align();
        let start = bits.byte_position();
        let Some(mut collective) = Bitmap::new(total as u32, height as u32, ceiling) else {
            note(warnings, Jbig2Refusal::RegionTooLarge);
            return None;
        };
        // One unit a pixel whichever way it is stored: MMR codes a blank row
        // in a bit and still fills it. The slicing below visits each pixel
        // once more, which is the constant factor the cap leaves uncharged.
        if !page.work.spend(area(total as u32, height as u32)) {
            note(warnings, Jbig2Refusal::WorkCap);
            return None;
        }
        if bmsize == 0 {
            let stride = (total as usize).div_ceil(8);
            let needed = stride.checked_mul(height as usize)?;
            let raw = rest.get(start..start.checked_add(needed)?)?;
            for y in 0..height as usize {
                for x in 0..total as usize {
                    let byte = *raw.get(y * stride + x / 8)?;
                    let bit = (byte >> (7 - (x % 8))) & 1;
                    collective.set(x as u32, y as u32, u32::from(bit));
                }
            }
            bits.at = (start + needed) * 8;
        } else {
            let end = start.checked_add(bmsize as usize)?;
            let raw = rest.get(start..end)?;
            if !decode_mmr(raw, &mut collective, warnings) {
                note(warnings, Jbig2Refusal::CollectiveBitmapNotMmr);
                return None;
            }
            bits.at = end * 8;
        }

        // And cut the class out of it, left to right.
        let mut x = 0u32;
        for w in widths {
            let Some(mut symbol) = Bitmap::new(w, height as u32, ceiling) else {
                note(warnings, Jbig2Refusal::RegionTooLarge);
                return None;
            };
            for row in 0..height as u32 {
                for col in 0..w {
                    symbol.set(col, row, collective.get((x + col) as i32, row as i32));
                }
            }
            x = x.checked_add(w)?;
            pool.push(symbol);
        }
    }

    // 6.5.10's export runs, over Table B.1, exactly as the arithmetic variant
    // reads them over IAEX.
    let total = pool.len();
    let mut exported = Vec::new();
    let mut index = 0usize;
    let mut exporting = false;
    let mut guard = 0u32;
    while index < total {
        guard += 1;
        if guard > limits.max_symbols {
            note(warnings, Jbig2Refusal::ExportRunGuard);
            return None;
        }
        let run = sizes.value(&mut bits)?;
        if run < 0 {
            return None;
        }
        let run = run as usize;
        if exporting {
            for offset in 0..run {
                let at = index.checked_add(offset)?;
                if at >= total {
                    break;
                }
                if !page.work.element() {
                    note(warnings, Jbig2Refusal::WorkCap);
                    return None;
                }
                exported.push(pool.get(at)?.clone());
            }
        }
        index = index.checked_add(run)?;
        exporting = !exporting;
    }

    if exported.len() as u32 != num_ex {
        note(warnings, Jbig2Refusal::ExportCountMismatch);
        return None;
    }
    Some(exported)
}

/// **Clause 6.5: a symbol dictionary**, arithmetic, without refinement.
///
/// Returns the symbols the dictionary *exports* (6.5.10), which is a selection
/// over its imported symbols followed by its new ones — not the new ones alone.
/// A dictionary that re-exports what it imported is ordinary, and a text region
/// numbers its symbols across the whole exported run.
///
/// `None` is the refusal, and the caller turns it into the named warning.
///
/// `consumed` is 7.4.2's retained bitmap-coding context, from whichever
/// referred-to segment left one; `retained` is where this dictionary leaves
/// its own if its flags say it does. Both are `None` for a dictionary that
/// neither takes nor gives, which is every dictionary in every fixture this
/// file builds.
fn symbol_dictionary(
    segment: &Segment<'_>,
    imported: &[Bitmap],
    tables: &[&HuffTable],
    consumed: Option<&RetainedContexts>,
    retained: &mut Option<RetainedContexts>,
    page: &mut SymbolPage,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<Vec<Bitmap>> {
    let ceiling = page.ceiling;
    let mut custom = CustomTables::new(tables);
    let mut reader = Reader::new(segment.data);
    // 7.4.2.1.1.
    let flags = reader.u16()?;
    let huff = flags & 0x0001 != 0;
    let refagg = flags & 0x0002 != 0;
    // 7.4.2.1.1 bits 8 and 9. Both are meaningless on the Huffman road --
    // there are no arithmetic contexts to hand over -- so they are read here
    // and acted on below, after the road has been chosen.
    let context_used = flags & 0x0100 != 0;
    let context_retained = flags & 0x0200 != 0;
    let template = ((flags >> 10) & 0x0003) as u8;
    let rtemplate = ((flags >> 12) & 0x0001) as u8;

    if huff {
        // 6.5.9: the Huffman variant does not code symbols one at a time. A
        // whole height class arrives as one *collective* bitmap and the
        // symbols are sliced out of it by the widths just read, so it is a
        // different loop rather than a different decoder inside the same one.
        return symbol_dictionary_huffman(
            flags,
            &mut reader,
            imported,
            &mut custom,
            page,
            warnings,
        );
    }

    // 7.4.2.1.2: four AT pairs for template 0, one for the others. Reading the
    // wrong number puts the coded data at the wrong offset, so this decodes as
    // noise rather than as a slightly wrong picture.
    let mut at = NOMINAL_AT[template as usize];
    let pairs = if template == 0 { 4 } else { 1 };
    for slot in at.iter_mut().take(pairs) {
        let (Some(dx), Some(dy)) = (reader.i8(), reader.i8()) else {
            note(warnings, Jbig2Refusal::Truncated);
            return None;
        };
        *slot = (i32::from(dx), i32::from(dy));
    }

    // 7.4.2.1.3: and the refinement pair after them, present only for an
    // aggregating dictionary at template 0. One more offset that has to be
    // right before the coded data begins.
    let mut refine_at = NOMINAL_REFINE_AT;
    if refagg && rtemplate == 0 {
        for slot in &mut refine_at {
            let (Some(dx), Some(dy)) = (reader.i8(), reader.i8()) else {
                note(warnings, Jbig2Refusal::Truncated);
                return None;
            };
            *slot = (dx, dy);
        }
    }

    // 7.4.2.1.4 and 7.4.2.1.5.
    let num_ex = reader.u32()?;
    let num_new = reader.u32()?;
    let limits = page.work.limits;
    if num_new > limits.max_symbols || num_ex > limits.max_symbols {
        note(warnings, Jbig2Refusal::SymbolCountCap);
        return None;
    }

    let mut coder = MqDecoder::new(reader.rest());
    let mut generic = MqContexts::new(1 << template_bits(template));
    // 6.5.8.2.3: the symbol code is as wide as the *whole* dictionary needs —
    // imported and new together — and not as wide as the symbols decoded so
    // far. One bit too few decodes the first aggregate symbol correctly and
    // every value after it as noise, which is a failure that looks like a
    // wrong refinement template rather than like a wrong count.
    let code_len = symbol_code_length(imported.len().checked_add(num_new as usize)?);
    let refine_layout = refagg.then(|| refine_template(rtemplate, refine_at));
    let refine_bits = refine_layout.as_ref().map_or(0, RefineTemplate::bits);
    let mut cx = ArithContexts::new(code_len);
    let mut refine_contexts = MqContexts::new(refine_states(refine_bits));

    if context_used {
        // 7.4.2: start from what another dictionary left rather than from
        // E.3.6's initial state. Cloned, never aliased -- a segment that
        // retains may be consumed by several later ones, and each has to see
        // the state as it was left rather than as the previous consumer
        // finished with it.
        let Some(kept) = consumed else {
            note(warnings, Jbig2Refusal::RetainedContextMissing);
            return None;
        };
        if kept.generic.len() != generic.len() {
            note(warnings, Jbig2Refusal::RetainedContextMismatch);
            return None;
        }
        generic = kept.generic.clone();
        // The refinement half only carries when both dictionaries refined at
        // the same template; see [`RetainedContexts`] for why a mismatch is
        // the initial state rather than a refusal.
        if kept.refine.len() == refine_contexts.len() {
            refine_contexts = kept.refine.clone();
        }
    }

    // 6.5: imported and new symbols share one index space, so they share one
    // vector. `pool[..base]` is what came in and the rest is what this
    // dictionary decoded, which is also the order 6.5.10 exports in — and it
    // is the array 6.5.8.2 refines against, which is why it has to be one.
    let base = imported.len();
    if !page.work.copy(imported) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    let mut pool: Vec<Bitmap> = imported.to_vec();
    let mut spent: u64 = 0;
    // 6.5.5: symbols arrive in height classes, each taller than the last.
    let mut height: i64 = 0;
    while ((pool.len() - base) as u32) < num_new {
        // **Charged a class at a time as well as a symbol at a time**, because
        // a class may hold no symbols: a height delta and an immediate OOB
        // width are a few decisions that place nothing, and nothing in 6.5.5
        // stops a coder that has settled into that pair from repeating it.
        if !page.work.settle(&mut coder) {
            note(warnings, Jbig2Refusal::WorkCap);
            return None;
        }
        let delta = decode_int(&mut coder, &mut cx.iadh)?;
        height = height.checked_add(i64::from(delta))?;
        if height <= 0 || height > i64::from(u32::MAX) {
            note(warnings, Jbig2Refusal::SymbolHeightOutOfRange);
            return None;
        }

        // Within a class the widths accumulate too, and OOB ends the class.
        let mut width: i64 = 0;
        // The `None` here is OOB — a value the format defines to end the
        // height class — rather than the reader running out of anything.
        while let Some(delta) = decode_int(&mut coder, &mut cx.iadw) {
            width = width.checked_add(i64::from(delta))?;
            if width <= 0 || width > i64::from(u32::MAX) {
                note(warnings, Jbig2Refusal::SymbolWidthOutOfRange);
                return None;
            }
            if ((pool.len() - base) as u32) >= num_new {
                // More symbols than the header promised. The header is what
                // sized everything downstream, so this is a broken stream
                // rather than a longer dictionary.
                note(warnings, Jbig2Refusal::MoreSymbolsThanDeclared);
                return None;
            }

            spent = spent.checked_add((width as u64).checked_mul(height as u64)?)?;
            page.extent.record(width as u32, height as u32, spent);
            // The per-symbol bound, before the running total and before the
            // allocation: on this road every symbol's pixels are decoded one
            // decision at a time, so the symbol refused here is the one whose
            // work has not been spent yet.
            if page.oversized(width as u32, height as u32) {
                note(warnings, Jbig2Refusal::SymbolLargerThanPage);
                return None;
            }
            if spent > limits.max_symbol_pixels {
                note(warnings, Jbig2Refusal::SymbolPixelCap);
                return None;
            }
            // **The decode's budget, after the dictionary's own and before the
            // symbol is decoded.** What the coder has decided since the last
            // symbol is spent; this symbol's pixels are only asked about,
            // because the coder will count them itself when it decides them.
            // This is what stops a dictionary whose coder ran past its marker
            // and is deciding symbols out of the 1-bits E.3.4 feeds it: 257
            // bytes asked for 38 730 of them, 51 532 206 pixels, on a page of
            // 37 by 56, and every cap before this one let them through.
            if !page.work.settle(&mut coder)
                || !page.work.affords(area(width as u32, height as u32))
            {
                note(warnings, Jbig2Refusal::WorkCap);
                return None;
            }
            let Some(mut symbol) = Bitmap::new(width as u32, height as u32, ceiling) else {
                note(warnings, Jbig2Refusal::RegionTooLarge);
                return None;
            };

            if refagg {
                // 6.5.8.2: the symbol is built out of symbols already known
                // rather than coded from nothing.
                let instances = decode_int(&mut coder, &mut cx.iaai)?;
                if instances <= 0 || instances as u32 > limits.max_text_instances {
                    note(warnings, Jbig2Refusal::AggregateInstanceCap);
                    return None;
                }
                if instances == 1 {
                    // 6.5.8.2.2: a single instance is a plain refinement, and
                    // its three values come straight off the dictionary's own
                    // decoders rather than through 6.4's strip loop.
                    let id = decode_iaid(&mut coder, &mut cx.iaid, code_len) as usize;
                    let rdx = decode_int(&mut coder, &mut cx.iardx)?;
                    let rdy = decode_int(&mut coder, &mut cx.iardy)?;
                    let Some(reference) = pool.get(id) else {
                        note(warnings, Jbig2Refusal::SymbolIndexOutOfRange);
                        return None;
                    };
                    // **6.5.8.2.2's reference offset is RDX and RDY, and not
                    // 6.4.11's.** The text region's road splits the size
                    // difference between the two edges and adds the coded
                    // offset on top -- `refinement_offset` -- because a symbol
                    // placed in a strip is being *centred* on the instance it
                    // refines. Here there is no instance and no strip: the
                    // dictionary is building a symbol out of another symbol,
                    // and the offset is the whole of what was coded.
                    //
                    // The two readings agree whenever the refined symbol is
                    // its reference's size, which is every fixture in this
                    // repository and every pdf.js file that reaches this road
                    // -- the difference is one pixel per unit of size
                    // difference, so it is invisible until a real encoder
                    // refines something into a different shape.
                    // `safedocs/0000337.pdf` is that encoder: 46 pages of OCR
                    // whose first refined symbol is 13 by 22 against a 10 by
                    // 23 reference. Under the centred reading its first symbol
                    // came out one column over and the dictionary lost step
                    // inside its first height class, which then presented as
                    // an out-of-range width, an impossible refinement size, a
                    // symbol index past the pool and an aggregate instance
                    // count over the cap -- five names for one displacement.
                    let dx = i64::from(rdx);
                    let dy = i64::from(rdy);
                    decode_refinement_into(
                        &mut coder,
                        &mut refine_contexts,
                        refine_layout.as_ref()?,
                        false,
                        reference,
                        (i32::try_from(dx).ok()?, i32::try_from(dy).ok()?),
                        &mut symbol,
                    );
                } else {
                    // 6.5.8.2.1: more than one and the symbol is a text region
                    // in its own right — one strip tall, top-left cornered,
                    // OR-composited, over this same decoder.
                    let params = TextParams {
                        symbols: &pool,
                        instances: instances as u32,
                        strips: 1,
                        log_strips: 0,
                        corner: corner::TOPLEFT,
                        // 6.5.8.2.1 fixes every one of the aggregate's
                        // parameters; TRANSPOSED is one of them, and it is 0.
                        transposed: false,
                        comb_op: 0,
                        ds_offset: 0,
                        refine: Some(refine_template(rtemplate, refine_at)),
                        code_len,
                    };
                    text_region_procedure(
                        &params,
                        &mut Arith {
                            coder: &mut coder,
                            ints: &mut cx,
                            refine: &mut refine_contexts,
                        },
                        &mut None,
                        ceiling,
                        &mut page.work,
                        &mut symbol,
                        warnings,
                    )?;
                }
            } else {
                // 6.5.8.1: the generic procedure, over the dictionary's own
                // coder and context set. TPGDON is off for a symbol — 6.5.8.1
                // says so, and a symbol is too short for it to pay anyway.
                decode_generic_into(
                    &mut coder,
                    &mut generic,
                    template,
                    false,
                    &at,
                    None,
                    &mut symbol,
                );
            }
            pool.push(symbol);
        }
    }

    // 6.5.10: the export flags are run lengths over the pool — the imported
    // symbols followed by the new ones — alternating between runs that are not
    // exported and runs that are, starting with the former.
    //
    // **Settled every turn, and stopped at the Huffman road's guard.** A run of
    // zero is legal and makes no progress, and a coder whose IAEX contexts
    // have settled on zero decides one in four decisions from almost no bytes:
    // settled once after the loop, 1 702 bytes made 400 million decisions
    // against a budget of 8 388 608 before the budget heard of one of them.
    let total = pool.len();
    let mut exported = Vec::new();
    let mut index = 0usize;
    let mut exporting = false;
    let mut guard = 0u32;
    while index < total {
        if !page.work.settle(&mut coder) {
            note(warnings, Jbig2Refusal::WorkCap);
            return None;
        }
        guard += 1;
        if guard > limits.max_symbols {
            note(warnings, Jbig2Refusal::ExportRunGuard);
            return None;
        }
        let run = decode_int(&mut coder, &mut cx.iaex)?;
        if run < 0 {
            return None;
        }
        let run = run as usize;
        if exporting {
            for offset in 0..run {
                let at = index.checked_add(offset)?;
                if at >= total {
                    break;
                }
                if !page.work.element() {
                    note(warnings, Jbig2Refusal::WorkCap);
                    return None;
                }
                exported.push(pool.get(at)?.clone());
            }
        }
        index = index.checked_add(run)?;
        exporting = !exporting;
        if run == 0 && index == 0 && exported.is_empty() && !exporting {
            // A pair of zero-length runs makes no progress and would spin.
            break;
        }
    }

    // The last export run's decisions, which no turn after it settled.
    if !page.work.settle(&mut coder) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    if exported.len() as u32 != num_ex {
        // The count the header promised is what a text region will index
        // against, so a disagreement is not a smaller dictionary.
        note(warnings, Jbig2Refusal::ExportCountMismatch);
        return None;
    }
    if context_retained {
        // 7.4.2, and only on a dictionary that decoded: a refused one left its
        // contexts somewhere between two symbols, and a later dictionary
        // starting from there would decode noise rather than fail.
        *retained = Some(RetainedContexts {
            generic,
            refine: refine_contexts,
        });
    }
    Some(exported)
}

/// The most symbol instances one text region may place.
///
/// `SBNUMINSTANCES` is 32-bit and each instance is a composite over the region,
/// so the count is work rather than memory and a per-instance bound would not
/// bound it.
///
/// | | Instances |
/// | --- | --- |
/// | The most any fixture in this repository spends | 5 |
/// | The most any file in the corpus spends | 4 440 |
/// | One page of a 200-page bilevel scan | 5 000 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **4 194 304 (estimate)** |
///
/// The third figure is per **region**, which is what this cap is: `spent` here
/// is one text region's own and a page carries one or a few. A dense 300 dpi A4
/// text page sets a few thousand characters, so the estimate is a page's worth
/// and not a document's — [`MAX_JBIG2_SYMBOLS`] carries the argument, and the
/// word **estimate** is in the published figure for its reason.
///
/// The second row was **9** until tier 0's production corpus arrived, and the
/// figure there now is `safedocs/0000425.pdf`'s, re-measured 26 September 2026
/// over 118 JBIG2-bearing files. It is the one row in this set that lands
/// *above* the estimate as it was first written — 4 440 real placements against
/// a page's argued 4 000 — which is the yardstick being low rather than the cap
/// being wrong, so the yardstick moved to 5 000 and `SCAN_TEXT_INSTANCES` in
/// `crates/tinker-pdf/tests/bounds_ledger.rs` says why. This cap clears the
/// real figure by 944x either way.
///
/// Reachable: `SBNUMINSTANCES` is a 32-bit field at 7.4.3.1.4, checked before a
/// symbol is placed, so **twenty-three bytes of region data** may ask for
/// 4 294 967 295 placements — which
/// `a_text_region_declaring_more_instances_than_the_cap_is_refused_by_name`
/// builds.
pub const MAX_JBIG2_TEXT_INSTANCES: u32 = 1 << 22;

/// The tables a Huffman text region reads its coordinates through (7.4.3.1.2).
struct RefineTables {
    rdw: HuffTable,
    rdh: HuffTable,
    rdx: HuffTable,
    rdy: HuffTable,
    rsize: HuffTable,
}

struct TextTables {
    /// 7.4.3.1.2's four refinement tables and its size table, present only for
    /// a region that refines.
    refine: Option<RefineTables>,
    fs: HuffTable,
    ds: HuffTable,
    dt: HuffTable,
}

impl TextTables {
    /// Picks them from the selector field: a standard table by its number, or
    /// the next of clause 7.4.13's custom tables the region refers to. A
    /// selector's reserved value, and a custom table the region does not
    /// refer to, refuse by name.
    fn select(
        selectors: u16,
        refine: bool,
        custom: &mut CustomTables<'_>,
        warnings: &mut Vec<Jbig2Refusal>,
    ) -> Option<TextTables> {
        let refuse = |warnings: &mut Vec<Jbig2Refusal>| {
            note(warnings, Jbig2Refusal::TextTableSelector);
            None
        };
        // 7.4.3.1.2 lists the selectors in this order and 7.4.13 hands out the
        // referred-to Tables segments in it, so the reads below are ordered by
        // the clause rather than by convenience: moving one moves which table
        // every selector after it gets.
        let fs = match selectors & 0x0003 {
            0 => table_b6(),
            1 => table_b7(),
            3 => custom.take(warnings)?,
            _ => return refuse(warnings),
        };
        let ds = match (selectors >> 2) & 0x0003 {
            0 => table_b8(),
            1 => table_b9(),
            2 => table_b10(),
            _ => custom.take(warnings)?,
        };
        let dt = match (selectors >> 4) & 0x0003 {
            0 => table_b11(),
            1 => table_b12(),
            2 => table_b13(),
            _ => custom.take(warnings)?,
        };
        // 7.4.3.1.2's bits 6 to 14, read only by a refining region. Value 2 is
        // reserved and stays refused; 3 is a custom table.
        let refine = if refine {
            let table = |shift: u32,
                         custom: &mut CustomTables<'_>,
                         warnings: &mut Vec<Jbig2Refusal>|
             -> Option<HuffTable> {
                match (selectors >> shift) & 0x0003 {
                    0 => Some(table_b14()),
                    1 => Some(table_b15()),
                    3 => custom.take(warnings),
                    _ => None,
                }
            };
            let (Some(rdw), Some(rdh), Some(rdx), Some(rdy)) = (
                table(6, custom, warnings),
                table(8, custom, warnings),
                table(10, custom, warnings),
                table(12, custom, warnings),
            ) else {
                return refuse(warnings);
            };
            let rsize = if (selectors >> 14) & 0x0001 == 0 {
                table_b1()
            } else {
                custom.take(warnings)?
            };
            Some(RefineTables {
                rdw,
                rdh,
                rdx,
                rdy,
                rsize,
            })
        } else {
            None
        };
        Some(TextTables { refine, fs, ds, dt })
    }
}

/// 7.4.3.1.7: the symbol-ID code lengths, themselves run-length coded.
///
/// Thirty-five four-bit lengths build a *runcode* table; that table then reads
/// one length per symbol, with three of its values meaning "repeat" rather
/// than naming a length. A table of codes for reading a table of codes, which
/// is what makes this the fiddliest field in the format.
fn symbol_id_codes(bits: &mut BitReader<'_>, symbols: usize) -> Option<HuffTable> {
    let mut runcodes = Vec::with_capacity(35);
    for index in 0..35u8 {
        let length = bits.bits(4)? as u8;
        runcodes.push(HuffLine::normal(length, 0, i32::from(index)));
    }
    let runcode = HuffTable::new(runcodes);

    let mut lengths: Vec<u8> = Vec::with_capacity(symbols);
    let mut previous = 0u8;
    while lengths.len() < symbols {
        let code = runcode.value(bits)?;
        match code {
            0..=31 => {
                previous = code as u8;
                lengths.push(previous);
            }
            32 => {
                // Repeat the last length, three to six times.
                let repeat = 3 + bits.bits(2)?;
                for _ in 0..repeat {
                    if lengths.len() >= symbols {
                        break;
                    }
                    lengths.push(previous);
                }
            }
            33 => {
                let repeat = 3 + bits.bits(3)?;
                for _ in 0..repeat {
                    if lengths.len() >= symbols {
                        break;
                    }
                    lengths.push(0);
                }
            }
            34 => {
                let repeat = 11 + bits.bits(7)?;
                for _ in 0..repeat {
                    if lengths.len() >= symbols {
                        break;
                    }
                    lengths.push(0);
                }
            }
            _ => return None,
        }
    }

    // 7.4.3.1.7: the region's own data starts on the next byte boundary.
    bits.align();
    Some(HuffTable::new(
        lengths
            .into_iter()
            .enumerate()
            .map(|(index, length)| HuffLine::normal(length, 0, index as i32))
            .collect(),
    ))
}

/// 7.4.3.1.1's REFCORNER values.
mod corner {
    pub const BOTTOMLEFT: u8 = 0;
    pub const TOPLEFT: u8 = 1;
    pub const BOTTOMRIGHT: u8 = 2;
    pub const TOPRIGHT: u8 = 3;

    /// Whether the coordinate names the symbol's left edge.
    ///
    /// Transposed placement branches on left-versus-right where the ordinary
    /// one branches on top-versus-bottom, so both need the pair named.
    pub const fn is_left(corner: u8) -> bool {
        !matches!(corner, BOTTOMRIGHT | TOPRIGHT)
    }

    /// Whether the coordinate names the symbol's top edge.
    pub const fn is_top(corner: u8) -> bool {
        !matches!(corner, BOTTOMLEFT | BOTTOMRIGHT)
    }
}

/// A fixed-width code of `width` bits over `count` values.
///
/// 6.5.8.2.1's symbol identities are a plain field rather than a table, and
/// B.3's canonical assignment turns equal prefix lengths into exactly the
/// consecutive codes 0, 1, 2, ... — so a flat table *is* that field, and the
/// aggregate can go through the same 6.4 procedure everything else uses
/// instead of a second reader with its own conventions.
fn flat_code(width: u32, count: usize) -> Option<HuffTable> {
    let width = u8::try_from(width).ok()?;
    let span = 1usize.checked_shl(u32::from(width))?;
    if count > span {
        return None;
    }
    Some(HuffTable::new(
        (0..span)
            .map(|value| HuffLine::normal(width, 0, i32::try_from(value).unwrap_or(0)))
            .collect(),
    ))
}

/// **Table B.14**, the narrow table for a refinement's size and position
/// deltas (`SBHUFFRDW` and its three siblings).
///
/// Five values and nothing else: a refinement that moves a symbol by more than
/// two pixels in any direction is coded through B.15 instead.
///
/// # It is reconstruction, and it is pinned rather than adjudicated
///
/// Like every table here it is reconstructed rather than transcribed, and
/// unlike B.1 to B.13 **nothing outside this repository bears on it**: the two
/// corpus files that reach it code every delta as zero, so the corpus
/// exercises the one-bit code for 0 and no other line.
///
/// Every other line is exercised by
/// `a_huffman_text_region_refines_through_b14_with_non_zero_deltas`, which
/// codes one picture two ways — refined through all four of this table's
/// three-bit lines, and placed plainly over the arithmetic road — and requires
/// 0 pixels different. That fixture writes its deltas through the test
/// module's **own** copy of this table, generated from the shape the clause
/// states rather than called out of here, because an encoder that shared this
/// function would move with it and prove nothing. So a wrong prefix length now
/// fails a test; it does not follow that the right one is known.
///
/// The one internal check that does hold: the code is complete — the five
/// prefix lengths sum to exactly 1 under Kraft — so no bit pattern is left
/// unassigned or claimed twice.
fn table_b14() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(3, 0, -2),
        HuffLine::normal(3, 0, -1),
        HuffLine::normal(1, 0, 0),
        HuffLine::normal(3, 0, 1),
        HuffLine::normal(3, 0, 2),
    ])
}

/// **Table B.15**, the wide table for the same four deltas.
///
/// Symmetric about zero, each step out doubling the range it covers and
/// costing one more bit, with a lower range and an upper range at the ends.
/// Complete under Kraft.
///
/// Reconstruction, and pinned the same way [`table_b14`] is:
/// `a_huffman_dictionary_refines_at_every_non_zero_line_of_b15` refines through
/// every line of it but the code for zero — which is the one line the corpus
/// does reach — and compares each refined symbol against the same picture coded
/// plainly. 6.5.8.2.2 fixes this table by the clause rather than by a selector,
/// which is why the dictionary road reads it without one.
fn table_b15() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(7, 4, -24),
        HuffLine::normal(6, 2, -8),
        HuffLine::normal(5, 1, -4),
        HuffLine::normal(4, 0, -2),
        HuffLine::normal(3, 0, -1),
        HuffLine::normal(1, 0, 0),
        HuffLine::normal(3, 0, 1),
        HuffLine::normal(4, 0, 2),
        HuffLine::normal(5, 1, 3),
        HuffLine::normal(6, 2, 5),
        HuffLine::normal(7, 4, 9),
        HuffLine::lower(7, -25),
        HuffLine::normal(7, 32, 25),
    ])
}

/// The most lines one clause 7.4.13 code table may declare.
///
/// A custom table's lines are read from a bitstream until the running range low
/// reaches `HTHIGH`, and both bounds are 32-bit fields the file chooses. A
/// table declaring `HTLOW = i32::MIN`, `HTHIGH = i32::MAX` and a range length
/// of zero asks for four billion lines out of nine bytes of header — so the
/// loop is bounded before it allocates, the `packed_size` pattern of every
/// other count in this module.
///
/// | | Lines |
/// | --- | --- |
/// | The widest of Annex B's own fifteen (B.9, B.10) | 22 |
/// | The most any fixture in this repository spends | 22 |
/// | The most any file in the corpus spends | 22 |
/// | A 200-page bilevel scan | 22 |
/// | A 300-page reflowable book | 0 |
/// | **This cap** | **4 096** |
///
/// The yardsticks are not a measurement of custom tables and say so: a code
/// table's size is a property of the *format* rather than of the document, and
/// Annex B's own fifteen are the population — the standard's widest has 22
/// lines, and a custom table exists to be narrower and more specific than a
/// standard one, not wider. So the cap is 186 times the widest table anybody
/// has published, which is the same order of headroom the three rows beside it
/// carry. A comic and a book spend zero for their reason: no CBZ or EPUB path
/// decodes JBIG2 at all.
///
/// Reachable: `HTLOW` and `HTHIGH` are 32-bit fields at 7.4.13, and a range
/// length of zero advances the running low by one, so **nine bytes of header**
/// may ask for 4 294 967 295 lines — which
/// `a_custom_table_declaring_more_lines_than_the_cap_is_refused` builds.
pub const MAX_JBIG2_TABLE_LINES: usize = 4096;

/// **Clause 7.4.13: a code table the file brought with it.**
///
/// Annex B's fifteen are built into this module; a Tables segment carries a
/// sixteenth, written out as an explicit list of ranges. The shape is a header
/// of three fields and then a bitstream of prefix and range lengths:
///
/// - one flags byte: `HTOOB` in bit 0, `HTPS − 1` in bits 1 to 3, `HTRS − 1`
///   in bits 4 to 6, where `HTPS` and `HTRS` are how many bits each prefix
///   length and each range length occupy;
/// - `HTLOW` and `HTHIGH`, the bounds of the ranges the table names;
/// - then a line per range, walking `HTLOW` upwards by `2^RANGELEN` until
///   `HTHIGH` is reached, and finally the lower range, the upper range and —
///   if `HTOOB` — the out-of-band line.
///
/// The result goes through [`HuffTable::new`] exactly as Annex B's do, because
/// B.3's canonical assignment is the same procedure for a custom table as for
/// a standard one. That is the whole reason [`HuffLine`] is general enough to
/// hold one without a second representation: a table from a segment and a
/// table from a constant are the same thing by the time anybody decodes with
/// it.
fn custom_table(data: &[u8], most: usize) -> Option<HuffTable> {
    let mut reader = Reader::new(data);
    let flags = reader.u8()?;
    let has_oob = flags & 0x01 != 0;
    let prefix_size = u32::from((flags >> 1) & 0x07) + 1;
    let range_size = u32::from((flags >> 4) & 0x07) + 1;
    let low = reader.u32()? as i32;
    let high = reader.u32()? as i32;
    // An empty or inverted span names no ranges at all, so the lower and upper
    // lines would meet with nothing between them. Refused rather than read as
    // a table of two lines, because it is a header that cannot describe one.
    if high <= low {
        return None;
    }

    let mut bits = BitReader::new(reader.rest());
    let mut lines = Vec::new();
    let mut current = i64::from(low);
    let top = i64::from(high);
    while current < top {
        if lines.len() >= most {
            return None;
        }
        let prefix_len = u8::try_from(bits.bits(prefix_size)?).ok()?;
        let range_len = u8::try_from(bits.bits(range_size)?).ok()?;
        lines.push(HuffLine::normal(
            prefix_len,
            range_len,
            i32::try_from(current).ok()?,
        ));
        // `1 << 62` is already past every 32-bit span, so the shift is clamped
        // rather than checked: a range length of 200 is a table that covers
        // everything left in one line, not an overflow.
        current = current.checked_add(1i64 << u32::from(range_len).min(62))?;
    }

    // B.5's three trailing lines, in the order the clause writes them.
    let lower = u8::try_from(bits.bits(prefix_size)?).ok()?;
    lines.push(HuffLine::lower(lower, low.checked_sub(1)?));
    let upper = u8::try_from(bits.bits(prefix_size)?).ok()?;
    lines.push(HuffLine::normal(upper, 32, high));
    if has_oob {
        let oob = u8::try_from(bits.bits(prefix_size)?).ok()?;
        lines.push(HuffLine::oob(oob));
    }
    Some(HuffTable::new(lines))
}

/// How many custom tables a run of selectors will consume, and which.
///
/// 7.4.2.1.6 and 7.4.3.1.6 both say the same thing in different words: a
/// segment's referred-to Tables segments are handed out **in reference order**
/// to the selectors that ask for one, in the fixed order the clause lists the
/// selectors. So the reader is a cursor over the referred tables rather than a
/// lookup, and a selector that does not ask for a custom table does not
/// advance it.
struct CustomTables<'a> {
    tables: &'a [&'a HuffTable],
    next: usize,
}

impl<'a> CustomTables<'a> {
    const fn new(tables: &'a [&'a HuffTable]) -> CustomTables<'a> {
        CustomTables { tables, next: 0 }
    }

    /// The next referred-to table, or `None` if the segment referred to fewer
    /// than its selectors ask for — which is a file that cannot be decoded
    /// rather than one this build declines.
    fn take(&mut self, warnings: &mut Vec<Jbig2Refusal>) -> Option<HuffTable> {
        let Some(table) = self.tables.get(self.next) else {
            note(warnings, Jbig2Refusal::CustomTableMissing);
            return None;
        };
        self.next += 1;
        Some((*table).clone())
    }
}

/// Table B.13, a strip's vertical coordinate at the coarsest resolution.
fn table_b13() -> HuffTable {
    HuffTable::new(vec![
        HuffLine::normal(1, 0, 1),
        HuffLine::normal(3, 0, 2),
        HuffLine::normal(4, 0, 3),
        HuffLine::normal(5, 0, 4),
        HuffLine::normal(4, 1, 5),
        HuffLine::normal(3, 3, 7),
        HuffLine::normal(6, 1, 15),
        HuffLine::normal(6, 2, 17),
        HuffLine::normal(6, 3, 21),
        HuffLine::normal(6, 4, 29),
        HuffLine::normal(6, 5, 45),
        HuffLine::normal(7, 6, 77),
        HuffLine::normal(7, 32, 141),
    ])
}

/// **Clause 6.4: a text region**, arithmetic, without refinement.
///
/// Symbols arrive in *strips*: a vertical coordinate shared by a run of them,
/// then along each strip a horizontal coordinate that accumulates, ended by the
/// out-of-band value. Both coordinates are deltas all the way down, so a single
/// misread leaves everything after it displaced rather than absent — which is
/// why the corpus census measured which of these knobs real files use before
/// any of this was written. Fifty-five of the corpus's fifty-eight text regions
/// use more than one strip.
///
/// # Where a symbol goes
///
/// `REFCORNER` names which corner of the symbol its coordinate refers to, and
/// the useful consequence is that **the horizontal placement does not depend on
/// it**. 6.4.5 advances the running coordinate past the symbol's width *before*
/// drawing for the two right-hand corners and *after* drawing for the two
/// left-hand ones, so the symbol's left edge is the value the coordinate held on
/// entry either way, and it ends at the symbol's far edge either way. The corner
/// decides only whether the other coordinate names the top of the symbol or its
/// bottom.
/// The parameters 6.4's procedure runs on, once its caller has worked out
/// where they come from.
///
/// A text region segment reads them from its header; an aggregate symbol
/// (6.5.8.2.1) has them fixed by the clause instead. Naming them in one place
/// is what lets the strip loop below be 6.4.5 exactly once.
struct TextParams<'a> {
    symbols: &'a [Bitmap],
    instances: u32,
    strips: i64,
    log_strips: u32,
    corner: u8,
    /// 6.4.5's `TRANSPOSED`: the strip runs down the region rather than
    /// across it, so `S` is the vertical coordinate and `T` the horizontal.
    transposed: bool,
    comb_op: u8,
    ds_offset: i32,
    refine: Option<RefineTemplate<'a>>,
    code_len: u32,
}

/// The arithmetic side of 6.4: the coder, A.1's integer states, and 6.3's.
///
/// Three parameters that are never meaningful apart — and 6.5.8's dictionary
/// hands all three to the text region procedure so an aggregate symbol shares
/// them, which is the whole reason they travel together.
struct Arith<'a, 'd> {
    coder: &'a mut MqDecoder<'d>,
    ints: &'a mut ArithContexts,
    /// 6.3's adaptive states. Separate from `ints` because 6.4.11's Huffman
    /// road restarts the *coder* at each byte-aligned sub-stream without
    /// restarting these.
    refine: &'a mut MqContexts,
}

/// The Huffman road's state: the coordinate tables, the symbol-ID code, and
/// the bit reader all three share.
type TextHuffman<'a> = Option<(TextTables, HuffTable, BitReader<'a>)>;

/// What a text region's instances are drawn into: SBREG, and where a region has
/// colours the colour of each of its pixels.
trait Canvas {
    /// How often the pixels of an instance are gone over.
    const PASSES: u64;

    /// Draws the next instance's bitmap at (`x`, `y`).
    fn instance(&mut self, symbol: &Bitmap, x: i64, y: i64, op: u8);
}

impl Canvas for Bitmap {
    const PASSES: u64 = 1;

    fn instance(&mut self, symbol: &Bitmap, x: i64, y: i64, op: u8) {
        composite_signed(self, symbol, x, y, op);
    }
}

impl Canvas for (&mut Bitmap, &mut Painted<'_>) {
    const PASSES: u64 = 2;

    fn instance(&mut self, symbol: &Bitmap, x: i64, y: i64, op: u8) {
        composite_signed(self.0, symbol, x, y, op);
        self.1.instance(symbol, x, y);
    }
}

/// **T.88 6.4: the text region decoding procedure**, over a coder, contexts
/// and output bitmap the caller owns.
///
/// Split out of [`text_region`] because 6.5.8.2.1 runs exactly this inside a
/// symbol dictionary: an aggregate symbol *is* a text region, decoded over the
/// dictionary's own arithmetic decoder onto a bitmap the size of the symbol.
/// Sharing the decoder is not an optimisation — the adaptive state a symbol
/// leaves behind is the state the next one is coded against, so a second
/// decoder here would decode the first aggregate correctly and then noise.
fn text_region_procedure<C: Canvas>(
    params: &TextParams<'_>,
    arith: &mut Arith<'_, '_>,
    huffman: &mut TextHuffman<'_>,
    ceiling: usize,
    work: &mut Work,
    region: &mut C,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<()> {
    // The two roads, each closing over its own reader. Everything below asks
    // these rather than either decoder, so the strip loop is 6.4.5 once.
    macro_rules! read_dt {
        () => {
            match huffman.as_mut() {
                Some((tables, _, bits)) => tables.dt.value(bits)?,
                None => decode_int(arith.coder, &mut arith.ints.iadt)?,
            }
        };
    }
    macro_rules! read_fs {
        () => {
            match huffman.as_mut() {
                Some((tables, _, bits)) => tables.fs.value(bits)?,
                None => decode_int(arith.coder, &mut arith.ints.iafs)?,
            }
        };
    }

    // 6.4.5 step 1: the first strip coordinate is the negative of what is
    // coded, which is what lets a region's first strip begin above its origin.
    let mut strip_t = -i64::from(read_dt!()) * params.strips;
    let mut first_s: i64 = 0;
    let mut placed = 0u32;

    while placed < params.instances {
        let delta = read_dt!();
        strip_t = strip_t.checked_add(i64::from(delta).checked_mul(params.strips)?)?;

        // A strip's first symbol is placed relative to the previous strip's
        // first, not to the previous symbol.
        first_s = first_s.checked_add(i64::from(read_fs!()))?;
        let mut cur_s = first_s;
        let mut first = true;

        loop {
            // **An instance is charged before it is placed**: what the coder
            // decided to reach it — the strip's coordinates, the gap, the
            // identifier, a refinement's pixels — and then the placement
            // itself, below. `SBNUMINSTANCES` is checked against
            // [`MAX_JBIG2_TEXT_INSTANCES`] up front, but four million
            // placements of a symbol sixteen times the page's area is work no
            // count bounds; on the Huffman road the coder is an empty one and
            // this spends nothing.
            if !work.settle(arith.coder) {
                note(warnings, Jbig2Refusal::WorkCap);
                return None;
            }
            if !first {
                // OOB ends the strip. Anything else is the gap to the next
                // symbol, measured from the far edge of the last one.
                let gap = match huffman.as_mut() {
                    Some((tables, _, bits)) => match tables.ds.decode(bits)? {
                        HuffValue::Value(gap) => gap,
                        HuffValue::Oob => break,
                    },
                    None => match decode_int(arith.coder, &mut arith.ints.iads) {
                        Some(gap) => gap,
                        None => break,
                    },
                };
                cur_s = cur_s
                    .checked_add(i64::from(gap))?
                    .checked_add(i64::from(params.ds_offset))?;
            }
            first = false;
            if placed >= params.instances {
                // More instances than the header promised, which is what sized
                // the work; a longer region is a broken stream.
                note(warnings, Jbig2Refusal::MoreInstancesThanDeclared);
                return None;
            }

            let cur_t = if params.strips == 1 {
                0
            } else {
                match huffman.as_mut() {
                    // 6.4.5: with Huffman the strip offset is a plain field of
                    // `log2(SBSTRIPS)` bits, not a table lookup — the only
                    // coordinate in the region that is read the same way twice.
                    Some((_, _, bits)) => i64::from(bits.bits(params.log_strips)?),
                    None => i64::from(decode_int(arith.coder, &mut arith.ints.iait)?),
                }
            };
            let t = strip_t.checked_add(cur_t)?;
            let id = match huffman.as_mut() {
                Some((_, codes, bits)) => codes.value(bits)?.max(0) as usize,
                None => decode_iaid(arith.coder, &mut arith.ints.iaid, params.code_len) as usize,
            };
            // A code the dictionary does not define is a damaged stream rather
            // than a reason to stop: the last symbol stands in, which keeps the
            // strip's coordinates advancing by a plausible width.
            let symbol = params.symbols.get(id).or_else(|| params.symbols.last())?;

            // 6.4.11: with SBREFINE an instance may be a refinement of the
            // symbol rather than the symbol itself, sized by its own deltas.
            let refined;
            let symbol = if let Some(template) = params.refine.as_ref() {
                // The bytes the Huffman road's refinements live in, taken
                // before the reader is borrowed again below.
                let source = huffman.as_ref().map(|(_, _, bits)| bits.bytes);
                let ri = match huffman.as_mut() {
                    // 6.4.11: over Huffman "is this instance refined" is one
                    // plain bit rather than a table lookup — the only field in
                    // the region read that way.
                    Some((_, _, bits)) => i32::try_from(bits.bit()?).ok()?,
                    None => decode_int(arith.coder, &mut arith.ints.iari)?,
                };
                if ri == 0 {
                    symbol
                } else {
                    // Where a Huffman refinement's arithmetic sub-stream
                    // begins and ends, once its size has been read.
                    let mut window = None;
                    let (rdw, rdh, rdx, rdy) = match huffman.as_mut() {
                        Some((tables, _, bits)) => {
                            let Some(tables) = tables.refine.as_ref() else {
                                note(warnings, Jbig2Refusal::RefinementTablesAbsent);
                                return None;
                            };
                            let rdw = tables.rdw.value(bits)?;
                            let rdh = tables.rdh.value(bits)?;
                            let rdx = tables.rdx.value(bits)?;
                            let rdy = tables.rdy.value(bits)?;
                            // 6.4.11: the refinement is arithmetic even here.
                            // `BMSIZE` is coded ahead of it and the sub-stream
                            // is byte-aligned, precisely so a decoder can step
                            // over one without decoding it.
                            let size = usize::try_from(tables.rsize.value(bits)?).ok()?;
                            bits.align();
                            let start = bits.byte_position();
                            window = Some((start, start.checked_add(size)?));
                            (rdw, rdh, rdx, rdy)
                        }
                        None => (
                            decode_int(arith.coder, &mut arith.ints.iardw)?,
                            decode_int(arith.coder, &mut arith.ints.iardh)?,
                            decode_int(arith.coder, &mut arith.ints.iardx)?,
                            decode_int(arith.coder, &mut arith.ints.iardy)?,
                        ),
                    };
                    let width = i64::from(symbol.width).checked_add(i64::from(rdw))?;
                    let height = i64::from(symbol.height).checked_add(i64::from(rdh))?;
                    if width <= 0 || height <= 0 || width > i64::from(u32::MAX) {
                        note(warnings, Jbig2Refusal::RefinedSizeOutOfRange);
                        return None;
                    }
                    if height > i64::from(u32::MAX) {
                        note(warnings, Jbig2Refusal::RefinedSizeOutOfRange);
                        return None;
                    }
                    let Some(mut target) = Bitmap::new(width as u32, height as u32, ceiling) else {
                        note(warnings, Jbig2Refusal::RegionTooLarge);
                        return None;
                    };
                    if !work.affords(area(width as u32, height as u32)) {
                        note(warnings, Jbig2Refusal::WorkCap);
                        return None;
                    }
                    let dx = refinement_offset(width, symbol.width, rdx);
                    let dy = refinement_offset(height, symbol.height, rdy);
                    let offset = (i32::try_from(dx).ok()?, i32::try_from(dy).ok()?);
                    match window {
                        Some((start, end)) => {
                            // A fresh coder and a fresh context set, because
                            // the sub-stream is self-contained: nothing before
                            // it was coded against the same states, and the
                            // reader resumes after it rather than inside it.
                            let Some(bytes) = source.and_then(|all| all.get(start..end)) else {
                                note(warnings, Jbig2Refusal::Truncated);
                                return None;
                            };
                            let mut sub = MqDecoder::new(bytes);
                            decode_refinement_into(
                                &mut sub,
                                arith.refine,
                                template,
                                false,
                                symbol,
                                offset,
                                &mut target,
                            );
                            if !work.settle(&mut sub) {
                                note(warnings, Jbig2Refusal::WorkCap);
                                return None;
                            }
                            if let Some((_, _, bits)) = huffman.as_mut() {
                                bits.seek_byte(end)?;
                            }
                        }
                        None => decode_refinement_into(
                            arith.coder,
                            arith.refine,
                            template,
                            false,
                            symbol,
                            offset,
                            &mut target,
                        ),
                    }
                    refined = target;
                    &refined
                }
            } else {
                symbol
            };

            let width = i64::from(symbol.width);
            let height = i64::from(symbol.height);
            // 6.4.5 steps 3 c) iii to xi. The running coordinate advances past
            // the symbol *before* drawing for two of the four corners and
            // *after* it for the other two, and which two depends on
            // `TRANSPOSED` -- the right-hand pair when the strip runs across
            // the region, the bottom pair when it runs down. Either way the
            // edge `CURS` named on entry is where that side of the symbol
            // lands, so the coordinate the strip advances is corner-
            // independent and only the *other* one branches. That is the
            // whole difference between the two modes, and it is why one
            // `composite_signed` serves both.
            let (x, y, advance) = if params.transposed {
                let x = if corner::is_left(params.corner) {
                    t
                } else {
                    t.checked_sub(width - 1)?
                };
                (x, cur_s, height)
            } else {
                let y = if corner::is_top(params.corner) {
                    t
                } else {
                    t.checked_sub(height - 1)?
                };
                (cur_s, y, width)
            };
            // The placed bitmap's whole area, which is what the clipped loop in
            // `composite_signed` may visit, not the part that lands.
            if !work.spend(area(symbol.width, symbol.height).saturating_mul(C::PASSES)) {
                note(warnings, Jbig2Refusal::WorkCap);
                return None;
            }
            region.instance(symbol, x, y, params.comb_op);

            cur_s = cur_s.checked_add(advance - 1)?;
            placed += 1;
        }
    }

    Some(())
}

/// One text region segment (T.88 7.4.3), decoded onto its own bitmap: its place,
/// the bitmap, and where the region has colours that are to be `kept` the colour
/// of what each instance painted.
fn text_region<'a>(
    segment: &Segment<'a>,
    symbols: &[Bitmap],
    tables: &[&HuffTable],
    ceiling: usize,
    work: &mut Work,
    kept: bool,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<(RegionInfo, Bitmap, Option<Painted<'a>>)> {
    let mut custom = CustomTables::new(tables);
    let mut reader = Reader::new(segment.data);
    let info = RegionInfo::read(&mut reader)?;
    // Amendment 3's 6.4.12: a coloured region's data ends in its colours, which
    // are none of the coder's.
    let section = match info.coloured {
        true => colour::colour_section(segment.data),
        false => None,
    };
    if let Some((start, _)) = section.filter(|(start, _)| *start >= reader.at) {
        reader.data = segment.data.get(..start)?;
    }
    // 7.4.3.1.1.
    let flags = reader.u16()?;
    let huff = flags & 0x0001 != 0;
    let refine = flags & 0x0002 != 0;
    let log_strips = u32::from((flags >> 2) & 0x0003);
    let corner = ((flags >> 4) & 0x0003) as u8;
    let transposed = flags & 0x0040 != 0;
    // Amendment 3 makes a coloured region's operator REPLACE, which the field's
    // two bits cannot spell, over symbols whose background is transparent:
    // [`RegionInfo::op`]'s OR, one symbol over the last.
    let comb_op = if info.coloured {
        0
    } else {
        ((flags >> 7) & 0x0003) as u8
    };
    let default_pixel = flags & 0x0200 != 0;
    // Bits 10 to 14 are a signed five-bit field.
    let ds_offset = {
        let raw = i32::from((flags >> 10) & 0x001F);
        if raw > 15 {
            raw - 32
        } else {
            raw
        }
    };
    let rtemplate = ((flags >> 15) & 0x0001) as u8;

    // 7.4.3.1.2 sits *before* 7.4.3.1.4, and reading them the other way round
    // makes the instance count the two flag bytes followed by half of itself.
    let selectors = if huff { Some(reader.u16()?) } else { None };

    // 7.4.3.1.3 sits between them: the refinement AT pair, present only for a
    // refining region at template 0.
    let mut rat = NOMINAL_REFINE_AT;
    if refine && rtemplate == 0 {
        for slot in &mut rat {
            let (Some(dx), Some(dy)) = (reader.i8(), reader.i8()) else {
                note(warnings, Jbig2Refusal::Truncated);
                return None;
            };
            *slot = (dx, dy);
        }
    }

    // 7.4.3.1.4.
    let instances = reader.u32()?;
    if instances > work.limits.max_text_instances {
        note(warnings, Jbig2Refusal::TextInstanceCap);
        return None;
    }
    if symbols.is_empty() && instances > 0 {
        // Every instance names a symbol, and with no dictionary behind it
        // there is nothing for one to name.
        //
        // **`instances > 0` is the whole of the condition.** 6.4 does not
        // require a text region to place anything: `SBNUMINSTANCES` is a count
        // like any other and zero is a legal value, at which point the region
        // is its own default pixel value over its own extent and 6.4.5's strip
        // loop never runs. `bitmap-symbol-empty.pdf` is exactly that -- a
        // dictionary that exports nothing and a region that asks for nothing
        // -- and refusing it reported a whole page as undecodable over a
        // region that had already said it would draw nothing.
        note(warnings, Jbig2Refusal::TextRegionWithoutSymbols);
        return None;
    }

    let code_len = symbol_code_length(symbols.len());
    let strips = 1i64 << log_strips;

    let Some(mut region) = Bitmap::new(info.width, info.height, ceiling) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    };
    if !work.spend(area(info.width, info.height)) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    // "The background colour of the segment of which COLEXTFLAG is 1 is regarded
    // as transparent" (Amendment 3, 6.4.5's NOTE 3ter).
    if default_pixel && !info.coloured {
        region.fill_black();
    }
    let mut painted = None;
    if info.coloured && kept {
        let colours = section.and_then(|(_, ids)| InstanceColours::read(ids, instances));
        let Some(colours) = colours else {
            note(warnings, Jbig2Refusal::ColourSectionMismatch);
            return None;
        };
        painted = Painted::new((info.width, info.height), colours, ceiling);
        if painted.is_none() {
            note(warnings, Jbig2Refusal::RegionTooLarge);
        } else if !work.spend(area(info.width, info.height)) {
            note(warnings, Jbig2Refusal::WorkCap);
            return None;
        }
    }

    // 7.4.3.1.2: a Huffman region names its tables in a second flags field,
    // then carries the symbol-ID code lengths of 7.4.3.1.7 before its data.
    let mut huffman = None;
    if let Some(selectors) = selectors {
        let tables = TextTables::select(selectors, refine, &mut custom, warnings)?;
        let mut bits = BitReader::new(reader.rest());
        let Some(symbol_codes) = symbol_id_codes(&mut bits, symbols.len()) else {
            note(warnings, Jbig2Refusal::Truncated);
            return None;
        };
        huffman = Some((tables, symbol_codes, bits));
    }

    let template = refine.then(|| refine_template(rtemplate, rat));
    let refine_bits = template.as_ref().map_or(0, RefineTemplate::bits);

    let mut coder = MqDecoder::new(reader.rest());
    let mut cx = ArithContexts::new(code_len);
    let mut refine_contexts = MqContexts::new(refine_states(refine_bits));
    let params = TextParams {
        symbols,
        instances,
        strips,
        log_strips,
        corner,
        transposed,
        comb_op,
        ds_offset,
        refine: template,
        code_len,
    };
    let mut arith = Arith {
        coder: &mut coder,
        ints: &mut cx,
        refine: &mut refine_contexts,
    };
    let (arith, huffman) = (&mut arith, &mut huffman);
    match &mut painted {
        Some(painted) => {
            let canvas = &mut (&mut region, painted);
            text_region_procedure(&params, arith, huffman, ceiling, work, canvas, warnings)?;
        }
        None => {
            let canvas = &mut region;
            text_region_procedure(&params, arith, huffman, ceiling, work, canvas, warnings)?;
        }
    }
    // The decisions after the last placement, which no placement settled.
    if !work.settle(&mut coder) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }

    Some((info, region, painted))
}

/// 6.4.5's symbol code width: as many bits as the symbol count needs.
fn symbol_code_length(count: usize) -> u32 {
    let mut bits = 0u32;
    while bits < 31 && (1usize << bits) < count {
        bits += 1;
    }
    bits
}

/// [`Bitmap::composite`] at a coordinate that may be negative.
///
/// A symbol placed above or left of the region's origin is ordinary — 6.4.5's
/// first strip coordinate is explicitly the negative of what is coded — and the
/// part that falls outside is clipped rather than refused.
fn composite_signed(into: &mut Bitmap, source: &Bitmap, x: i64, y: i64, op: u8) {
    if x >= i64::from(into.width) || y >= i64::from(into.height) {
        return;
    }
    if x >= 0 && y >= 0 {
        into.composite(source, x as u32, y as u32, op);
        return;
    }
    // The clipped case, pixel by pixel: `Bitmap::composite` takes an unsigned
    // origin, and shifting the source instead would need a second bitmap.
    for row in 0..source.height {
        let Some(ty) = y.checked_add(i64::from(row)) else {
            continue;
        };
        if ty < 0 || ty >= i64::from(into.height) {
            continue;
        }
        for col in 0..source.width {
            let Some(tx) = x.checked_add(i64::from(col)) else {
                continue;
            };
            if tx < 0 || tx >= i64::from(into.width) {
                continue;
            }
            let value = source.get(col as i32, row as i32);
            let existing = into.get(tx as i32, ty as i32);
            into.set(tx as u32, ty as u32, combine(existing, value, op));
        }
    }
}

/// Whether a segment type is one this build decodes.
///
/// Everything else is skipped **and recorded**, which is what keeps the
/// refusal honest: the skip is not silent, and it is not sufficient on its
/// own — a page that ends with no region on it refuses regardless.
/// **Clause 6.7: a pattern dictionary (segment type 16).**
///
/// A halftone region does not code pixels. It codes, per cell of a grid, which
/// *pattern* to stamp there — and this is where the patterns come from. The
/// dictionary is one bitmap with every pattern side by side, `GRAYMAX + 1` of
/// them each `HDPW` wide, decoded by the ordinary generic procedure and then
/// sliced.
///
/// 6.7.5 fixes the adaptive pixels rather than reading them, and the first is
/// `(-HDPW, 0)`: one whole pattern to the left, so the context of a pixel sees
/// the same pixel of the previous pattern. That is the one place in this
/// module where an adaptive offset does not fit a signed byte, and it is why
/// the generic template's `at` is a coordinate pair rather than the two bytes
/// 7.4.6.3 reads them from.
///
/// No cap of its own: the collective bitmap is `(GRAYMAX + 1) × HDPW` by
/// `HDPH`, and `Bitmap::new` refuses it against the caller's ceiling before a
/// byte is allocated — which is the same guard every other region here has.
fn pattern_dictionary(
    segment: &Segment<'_>,
    ceiling: usize,
    work: &mut Work,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<Vec<Bitmap>> {
    let mut reader = Reader::new(segment.data);
    // 7.4.5.1.1: bit 0 is HDMMR, bits 1 and 2 the template.
    let Some(flags) = reader.u8() else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let mmr = flags & 0x01 != 0;
    let template = (flags >> 1) & 0x03;
    let (Some(width), Some(height), Some(graymax)) = (reader.u8(), reader.u8(), reader.u32())
    else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let (width, height) = (u32::from(width), u32::from(height));
    if width == 0 || height == 0 {
        note(warnings, Jbig2Refusal::PatternDictionaryEmpty);
        return None;
    }
    let count = graymax.checked_add(1)?;
    let Some(collective_width) = count.checked_mul(width) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    };

    let Some(mut collective) = Bitmap::new(collective_width, height, ceiling) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    };
    if !work.spend(area(collective_width, height)) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    if mmr {
        if !decode_mmr(reader.rest(), &mut collective, warnings) {
            note(warnings, Jbig2Refusal::CollectiveBitmapNotMmr);
            return None;
        }
    } else {
        // 6.7.5's fixed adaptive pixels.
        let at = [(-(width as i32), 0), (-3, -1), (2, -2), (-2, -2)];
        decode_arithmetic(reader.rest(), template, false, &at, None, &mut collective);
    }

    // 6.7.5 step 4: pattern `i` is the columns `[i × HDPW, (i + 1) × HDPW)`.
    // Each is an element, charged before it is made: GRAYMAX may ask for
    // half a million one-pixel patterns from a collective bitmap of 64 KiB.
    let mut patterns = Vec::new();
    for index in 0..count {
        if !work.element() {
            note(warnings, Jbig2Refusal::WorkCap);
            return None;
        }
        let mut pattern = Bitmap::new(width, height, ceiling)?;
        let left = index.checked_mul(width)?;
        for y in 0..height {
            for x in 0..width {
                pattern.set(x, y, collective.get((left + x) as i32, y as i32));
            }
        }
        patterns.push(pattern);
    }
    Some(patterns)
}

/// How Annex C's bitplanes are coded: the three parameters 6.6 hands down and
/// that are never meaningful apart.
struct GreyCoding<'a> {
    mmr: bool,
    template: u8,
    /// 6.6.5.1's `HSKIP`, when the region asked for one.
    skip: Option<&'a Bitmap>,
}

/// **Annex C: a grey-scale image, as Gray-coded bitplanes.**
///
/// The value at each cell is not coded directly. `GSBPP` bitplanes are, most
/// significant first, and each plane after the first is exclusive-ored with the
/// one above it — a Gray code, so that neighbouring values differ in one plane
/// and the generic decoder's context sees a smooth picture rather than the
/// carries of ordinary binary.
///
/// Every plane goes through the same coder and the same adaptive state, which
/// is 6.5.8.1's rule met again in a different clause: restarting between planes
/// decodes the first correctly and the rest as noise.
fn grey_scale_image(
    data: &[u8],
    coding: GreyCoding<'_>,
    planes: u32,
    width: u32,
    height: u32,
    ceiling: usize,
) -> Option<Vec<u32>> {
    let GreyCoding {
        mmr,
        template,
        skip,
    } = coding;
    if planes == 0 {
        // One pattern, so every cell names it and no plane is coded at all.
        return Some(vec![0; (width as usize).checked_mul(height as usize)?]);
    }
    // C.5's adaptive pixels, fixed by the clause like 6.7.5's.
    let at = [
        (if template <= 1 { 3 } else { 2 }, -1),
        (-3, -1),
        (2, -2),
        (-2, -2),
    ];

    let mut decoded: Vec<Bitmap> = Vec::with_capacity(planes as usize);
    if mmr {
        // C.5: one MMR stream carries every plane in turn, each ended by
        // T.6's EOFB. `T6Rows` reads rows rather than a whole bitmap, so the
        // planes are pulled from one reader and the terminator stepped over
        // between them.
        let mut at_bit = 0usize;
        for _ in 0..planes {
            let mut plane = Bitmap::new(width, height, ceiling)?;
            let mut rows = crate::T6Rows::new(data, at_bit, width);
            let stride = plane.stride;
            for y in 0..height {
                let start = (y as usize) * stride;
                let Some(row) = plane.bits.get_mut(start..start + stride) else {
                    break;
                };
                if !rows.next_row(row) {
                    break;
                }
            }
            at_bit = skip_eofb(data, rows.bit_position());
            decoded.push(plane);
        }
    } else {
        let mut coder = MqDecoder::new(data);
        let mut contexts = MqContexts::new(1 << template_bits(template));
        for _ in 0..planes {
            let mut plane = Bitmap::new(width, height, ceiling)?;
            decode_generic_into(
                &mut coder,
                &mut contexts,
                template,
                false,
                &at,
                skip,
                &mut plane,
            );
            decoded.push(plane);
        }
    }

    // C.5 step 3: each plane below the top is the exclusive-or of what was
    // decoded and the plane above it, and the value is their weighted sum.
    for index in 1..decoded.len() {
        for y in 0..height {
            for x in 0..width {
                let above = decoded[index - 1].get(x as i32, y as i32);
                let here = decoded[index].get(x as i32, y as i32);
                decoded[index].set(x, y, here ^ above);
            }
        }
    }
    let mut values = vec![0u32; (width as usize).checked_mul(height as usize)?];
    for (index, plane) in decoded.iter().enumerate() {
        // The first plane decoded is the most significant.
        let shift = (planes as usize).checked_sub(index + 1)? as u32;
        for y in 0..height {
            for x in 0..width {
                let at = (y as usize) * (width as usize) + x as usize;
                values[at] |= plane.get(x as i32, y as i32) << shift;
            }
        }
    }
    Some(values)
}

/// T.6's end-of-facsimile-block, if one sits at `from`, stepped over.
///
/// Twenty-four bits, `000000000001` twice. A plane that ended exactly on it
/// leaves the next plane starting after it; a stream that does not carry one
/// is left where it was, because Annex C's own note allows an encoder to omit
/// the terminator after the last plane.
fn skip_eofb(data: &[u8], from: usize) -> usize {
    let bit = |at: usize| -> u32 {
        data.get(at / 8)
            .copied()
            .map_or(0, |byte| u32::from(byte >> (7 - (at % 8))) & 1)
    };
    if from + 24 > data.len() * 8 {
        return from;
    }
    for offset in 0..24 {
        let expected = u32::from(offset == 11 || offset == 23);
        if bit(from + offset) != expected {
            return from;
        }
    }
    // 6.2.6: MMR data is byte aligned, so the plane after the terminator
    // begins on the next byte rather than on the next bit.
    (from + 24).div_ceil(8) * 8
}

/// **Clause 6.6: a halftone region (segment types 20, 22 and 23).**
///
/// The third lineage, after generic regions and symbol/text. A halftone region
/// codes a *grid* of grey values and stamps a pattern from its dictionary at
/// each cell, which is how a scanner's dithered photograph is coded compactly:
/// the picture is a lattice of known shapes, and only which shape goes where
/// has to be sent.
///
/// The grid is not axis-aligned. `HRX` and `HRY` are a vector in 8.8 fixed
/// point, so the lattice can be rotated and sheared, and the two coordinates
/// below are 6.6.5.2's own expressions rather than a simplification of them.
fn halftone_region(
    segment: &Segment<'_>,
    patterns: &[Bitmap],
    ceiling: usize,
    work: &mut Work,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<(RegionInfo, Bitmap)> {
    let mut reader = Reader::new(segment.data);
    let Some(info) = RegionInfo::read(&mut reader) else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    // 7.4.5.1.1: HMMR, HTEMPLATE, HENABLESKIP, HCOMBOP, HDEFPIXEL.
    let Some(flags) = reader.u8() else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let mmr = flags & 0x01 != 0;
    let template = (flags >> 1) & 0x03;
    let enable_skip = flags & 0x08 != 0;
    let comb_op = (flags >> 4) & 0x07;
    let default_pixel = flags & 0x80 != 0;

    let (Some(grid_width), Some(grid_height), Some(grid_x), Some(grid_y)) =
        (reader.u32(), reader.u32(), reader.u32(), reader.u32())
    else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let (Some(step_x), Some(step_y)) = (reader.u16(), reader.u16()) else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let (grid_x, grid_y) = (grid_x as i32, grid_y as i32);

    if patterns.is_empty() {
        note(warnings, Jbig2Refusal::HalftoneWithoutPatterns);
        return None;
    }
    let Some(mut region) = Bitmap::new(info.width, info.height, ceiling) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    };
    if default_pixel {
        region.fill_black();
    }
    // The grid is bounded by the same ceiling the region is: one grey value
    // per cell, and a cell is at least one pattern's worth of compositing.
    if Bitmap::new(grid_width, grid_height, ceiling).is_none() {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    }
    // The region, and then Annex C's planes: one generic decode of the grid
    // each, and one walk of the grid when there is no plane to decode at all.
    // The planes' Gray-code and weighting passes visit the same cells again
    // and are the constant factor the cap leaves uncharged.
    let planes = bits_for(patterns.len());
    let grid = area(grid_width, grid_height).saturating_mul(u64::from(planes.max(1)));
    if !work.spend(area(info.width, info.height)) || !work.spend(grid) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }

    // 6.6.5.2's placement, shared by the skip computation and the drawing so
    // the two cannot disagree about where a cell lands.
    let pattern_width = i64::from(patterns[0].width);
    let pattern_height = i64::from(patterns[0].height);
    let place = |m: u32, n: u32| -> (i64, i64) {
        let (m, n) = (i64::from(m), i64::from(n));
        let x = i64::from(grid_x) + m * i64::from(step_y) + n * i64::from(step_x);
        let y = i64::from(grid_y) + m * i64::from(step_x) - n * i64::from(step_y);
        (x >> 8, y >> 8)
    };

    // 6.6.5.1: a cell whose pattern would fall entirely outside the region is
    // not coded at all, which is what makes a skewed grid cheap at its corners.
    let skip = if enable_skip {
        let mut map = Bitmap::new(grid_width, grid_height, ceiling)?;
        for m in 0..grid_height {
            for n in 0..grid_width {
                let (x, y) = place(m, n);
                let outside = x + pattern_width <= 0
                    || x >= i64::from(region.width)
                    || y + pattern_height <= 0
                    || y >= i64::from(region.height);
                if outside {
                    map.set(n, m, 1);
                }
            }
        }
        Some(map)
    } else {
        None
    };

    // 6.6.5: as many planes as the pattern count needs, counted above.
    let values = grey_scale_image(
        reader.rest(),
        GreyCoding {
            mmr,
            template,
            skip: skip.as_ref(),
        },
        planes,
        grid_width,
        grid_height,
        ceiling,
    )?;

    for m in 0..grid_height {
        for n in 0..grid_width {
            if skip
                .as_ref()
                .is_some_and(|map| map.get(n as i32, m as i32) == 1)
            {
                continue;
            }
            let at = (m as usize) * (grid_width as usize) + n as usize;
            let value = *values.get(at)? as usize;
            // C.5's values are bounded by the plane count rather than by the
            // dictionary, so a grid may name a pattern that does not exist.
            // The last one is the standard's own answer for that.
            let pattern = patterns.get(value).unwrap_or(patterns.last()?);
            let (x, y) = place(m, n);
            // A grid as large as the ceiling stamping a pattern as large as
            // the ceiling in every cell is the product no other bound here
            // sees, so every stamp is charged its pattern's area.
            if !work.spend(area(pattern.width, pattern.height)) {
                note(warnings, Jbig2Refusal::WorkCap);
                return None;
            }
            composite_signed(&mut region, pattern, x, y, comb_op);
        }
    }

    Some((info, region))
}

/// How many bits a count needs, which is 6.6.5's `HBPP`.
fn bits_for(count: usize) -> u32 {
    let mut bits = 0u32;
    while bits < 32 && (1usize << bits) < count {
        bits += 1;
    }
    bits
}

fn understood(kind: u8) -> bool {
    matches!(
        kind,
        kind::SYMBOL_DICTIONARY
            | kind::INTERMEDIATE_TEXT_REGION
            | kind::IMMEDIATE_TEXT_REGION
            | kind::IMMEDIATE_LOSSLESS_TEXT_REGION
            | kind::IMMEDIATE_GENERIC_REGION
            | kind::IMMEDIATE_LOSSLESS_GENERIC_REGION
            | kind::IMMEDIATE_REFINEMENT_REGION
            | kind::IMMEDIATE_LOSSLESS_REFINEMENT_REGION
            | kind::INTERMEDIATE_GENERIC_REGION
            | kind::INTERMEDIATE_REFINEMENT_REGION
            | kind::PAGE_INFORMATION
            | kind::END_OF_PAGE
            | kind::END_OF_STRIPE
            | kind::END_OF_FILE
            | kind::PROFILES
            | kind::TABLES
            | kind::PATTERN_DICTIONARY
            | kind::INTERMEDIATE_HALFTONE_REGION
            | kind::IMMEDIATE_HALFTONE_REGION
            | kind::IMMEDIATE_LOSSLESS_HALFTONE_REGION
            | kind::COLOUR_PALETTE
            | kind::EXTENSION
    )
}

/// Bytes a packed 1-bpp bitmap of these dimensions occupies, or `None` if it
/// would exceed `ceiling`.
///
/// **Checked before the allocation, not after it.** `width` and `height` come
/// straight off the wire, so `width.div_ceil(8) * height` overflows a 32-bit
/// `usize` for perfectly ordinary-looking garbage and allocates a hundred
/// gigabytes on a 64-bit one. Ruling 1 wants the arithmetic bounded, and the
/// only way to bound it is to do it in `usize` with `checked_mul` before
/// anything reserves memory.
fn packed_size(width: u32, height: u32, ceiling: usize) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    let stride = (width as usize).div_ceil(8);
    let bytes = stride.checked_mul(height as usize)?;
    (bytes <= ceiling).then_some(bytes)
}

/// A bilevel bitmap: packed one bit per pixel, most significant bit first,
/// **1 = black** (T.88 6.2.2).
///
/// The page is one of these and every region decodes into another, which is
/// what makes 6.2.2's composition a single operation rather than a special
/// case per caller.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bitmap {
    bits: Vec<u8>,
    width: u32,
    height: u32,
    stride: usize,
}

impl Bitmap {
    /// An all-white bitmap, or `None` if it would exceed `ceiling` — the
    /// checked multiply of [`packed_size`], before any allocation.
    /// Paints every pixel black (1 in JBIG2's sense, 6.2.2).
    ///
    /// 7.4.3.1.1's default pixel value: a text region may start from a black
    /// page and knock symbols out of it.
    fn fill_black(&mut self) {
        self.bits.iter_mut().for_each(|byte| *byte = 0xFF);
    }

    fn new(width: u32, height: u32, ceiling: usize) -> Option<Bitmap> {
        let bytes = packed_size(width, height, ceiling)?;
        Some(Bitmap {
            bits: vec![0u8; bytes],
            width,
            height,
            stride: (width as usize).div_ceil(8),
        })
    }

    /// The pixel at `(x, y)`, or 0 outside.
    ///
    /// 6.2.5.2: a template reaches above the first row and to either side of
    /// every row, and every pixel it reaches outside the region is 0. That
    /// rule is why this takes signed coordinates and answers rather than
    /// refusing — the out-of-range case is the *common* one on row zero, not
    /// an error.
    fn get(&self, x: i32, y: i32) -> u32 {
        #[cfg(test)]
        tests::READS.with(|reads| reads.set(reads.get() + 1));
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return 0;
        }
        let at = (y as usize) * self.stride + (x as usize >> 3);
        let byte = self.bits.get(at).copied().unwrap_or(0);
        u32::from((byte >> (7 - (x as usize & 7))) & 1)
    }

    /// [`Bitmap::get`] at a coordinate worked out in 64 bits.
    ///
    /// For a reader whose offset is a *decoded* 32-bit value: 6.3.5.3's
    /// `GRREFERENCEDX` and `DY` come out of Annex A, which [`decode_int`] clamps
    /// to `i32`, so a pixel shifted by one can sit anywhere in 33 bits.
    /// Anything outside 32 is outside the bitmap too, and reads 0 like every
    /// other pixel off its edge.
    fn get_wide(&self, x: i64, y: i64) -> u32 {
        match (i32::try_from(x), i32::try_from(y)) {
            (Ok(x), Ok(y)) => self.get(x, y),
            _ => 0,
        }
    }

    fn set(&mut self, x: u32, y: u32, value: u32) {
        let at = (y as usize) * self.stride + (x as usize >> 3);
        let mask = 0x80u8 >> (x as usize & 7);
        if let Some(byte) = self.bits.get_mut(at) {
            if value & 1 != 0 {
                *byte |= mask;
            } else {
                *byte &= !mask;
            }
        }
    }

    /// Byte `index` of row `y`: eight pixels of [`Bitmap::get`] in one read,
    /// the leftmost in bit 7, or 0 for a row or a byte outside the bitmap.
    ///
    /// The bits past the width are cleared, because 6.2.5.2 reads every pixel
    /// outside the region as 0 and the last byte's padding is not the
    /// region's: a width that is not a multiple of eight ends on a partial
    /// byte.
    fn row_byte(&self, y: i32, index: usize) -> u32 {
        let Ok(row) = usize::try_from(y) else {
            return 0;
        };
        if row >= self.height as usize || index >= self.stride {
            return 0;
        }
        #[cfg(test)]
        tests::LOADS.with(|loads| loads.set(loads.get() + 1));
        let byte = self
            .bits
            .get(row * self.stride + index)
            .copied()
            .unwrap_or(0);
        // `index < stride` puts at least one of the byte's pixels inside, so
        // at most seven are past the width.
        let past = (8 * (index + 1)).saturating_sub(self.width as usize);
        u32::from(byte) & (0xFF << past)
    }

    /// `count` pixels of row `y` from column `x`, the first in bit
    /// `count - 1`, read as one word: 0 for every pixel outside the bitmap,
    /// as [`Bitmap::get_wide`] answers, padding included. In 64 bits for
    /// `get_wide`'s reason. `count` is at most 57, so the bytes it spans fit.
    fn row_bits(&self, y: i64, x: i64, count: u32) -> u64 {
        let Ok(row) = usize::try_from(y) else {
            return 0;
        };
        let end = x + i64::from(count);
        let from = x.max(0);
        let to = end.min(i64::from(self.width));
        if row >= self.height as usize || from >= to {
            return 0;
        }
        #[cfg(test)]
        tests::WORDS.with(|words| words.set(words.get() + 1));
        // Both are inside the row: `0 <= from < to <= width`.
        let (first, last) = ((from >> 3) as usize, ((to - 1) >> 3) as usize);
        let base = row * self.stride;
        let mut bits = 0u64;
        for index in first..=last {
            let byte = self.bits.get(base + index).copied().unwrap_or(0);
            let past = (8 * (index + 1)).saturating_sub(self.width as usize);
            bits = (bits << 8) | u64::from(byte & (0xFFu8 << past));
        }
        // Column `c` is bit `low - c` of `bits`; it belongs at `end - 1 - c`.
        let low = (last as i64 + 1) * 8 - 1;
        let placed = if low >= end - 1 {
            bits >> (low - (end - 1))
        } else {
            bits << (end - 1 - low)
        };
        placed & ((1u64 << count) - 1)
    }

    /// Writes the pixels `mask` names, from `values`, into the 32 pixels of
    /// row `y` from column `x`, a multiple of eight: the pixel at `x` in bit
    /// 31, the others keeping what they held. One write for a run of
    /// [`Bitmap::set`]s.
    fn store_bits(&mut self, x: u32, y: u32, values: u32, mask: u32) {
        #[cfg(test)]
        tests::STORES.with(|stores| stores.set(stores.get() + 1));
        let base = (y as usize) * self.stride;
        let first = (x as usize) >> 3;
        for (offset, (value, keep)) in values
            .to_be_bytes()
            .into_iter()
            .zip(mask.to_be_bytes())
            .enumerate()
        {
            let index = first + offset;
            if keep == 0 || index >= self.stride {
                continue;
            }
            if let Some(byte) = self.bits.get_mut(base + index) {
                *byte = (*byte & !keep) | (value & keep);
            }
        }
    }

    /// Writes the pixels row `y` has decided since its last store — the low
    /// bits of `gathered`, the pixel at `x` in bit 0 — into the byte holding
    /// `x`, from that byte's first pixel to `x`: one write for eight
    /// [`Bitmap::set`]s.
    ///
    /// The bits after `x` keep what they held, so a partial byte at the end
    /// of a row leaves its padding as a pixel-at-a-time write would.
    fn store_byte(&mut self, x: u32, y: u32, gathered: u32) {
        #[cfg(test)]
        tests::STORES.with(|stores| stores.set(stores.get() + 1));
        let count = (x & 7) + 1;
        let mask = (0xFF00u32 >> count) as u8;
        let value = ((gathered << (8 - count)) & 0xFF) as u8;
        let at = (y as usize) * self.stride + (x as usize >> 3);
        if let Some(byte) = self.bits.get_mut(at) {
            *byte = (*byte & !mask) | (value & mask);
        }
    }

    /// Copies row `from` over row `to`. TPGDON's whole purpose (6.2.5.7).
    fn copy_row(&mut self, from: u32, to: u32) {
        let (Some(f), Some(t)) = (
            (from as usize).checked_mul(self.stride),
            (to as usize).checked_mul(self.stride),
        ) else {
            return;
        };
        if f + self.stride <= self.bits.len() && t + self.stride <= self.bits.len() {
            self.bits.copy_within(f..f + self.stride, t);
        }
    }

    /// Composites `source` at `(x, y)` under one of 7.4.1.5's external
    /// combination operators, clipped to this bitmap.
    ///
    /// A region whose placement puts it partly off the page is not an error —
    /// a striped page composites regions that overhang by design — so the
    /// clip is silent.
    /// The rectangle at `(x, y)`, lifted out as its own bitmap.
    ///
    /// 6.3.2's reference for a refinement region that refers to no
    /// intermediate one: whatever the page already holds under the region's
    /// own box. Anything outside the page reads 0, which is what [`Bitmap::get`]
    /// already answers, so a region hanging off an edge is ordinary.
    fn window(&self, x: u32, y: u32, width: u32, height: u32, ceiling: usize) -> Option<Bitmap> {
        let mut out = Bitmap::new(width, height, ceiling)?;
        for row in 0..height {
            for col in 0..width {
                let (Ok(sx), Ok(sy)) = (
                    i32::try_from(u64::from(x) + u64::from(col)),
                    i32::try_from(u64::from(y) + u64::from(row)),
                ) else {
                    continue;
                };
                out.set(col, row, self.get(sx, sy));
            }
        }
        Some(out)
    }

    fn composite(&mut self, source: &Bitmap, x: u32, y: u32, op: u8) {
        for sy in 0..source.height {
            let Some(dy) = y.checked_add(sy) else { return };
            if dy >= self.height {
                return;
            }
            for sx in 0..source.width {
                let Some(dx) = x.checked_add(sx) else { break };
                if dx >= self.width {
                    break;
                }
                let s = source.get(sx as i32, sy as i32);
                let d = self.get(dx as i32, dy as i32);
                self.set(dx, dy, combine(d, s, op));
            }
        }
    }
}

/// A region segment information field (T.88 7.4.1): seventeen bytes that
/// every region segment, of every kind, opens with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RegionInfo {
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    /// 7.4.1.5, the low three bits of the flags: OR, AND, XOR, XNOR, REPLACE.
    ///
    /// OR for a coloured region, whose operator is REPLACE with a background
    /// Amendment 3 makes transparent: only what the region paints replaces
    /// anything, and on a one-bit page that is black.
    op: u8,
    /// Amendment 3's COLEXTFLAG, bit 3 of the same flags.
    coloured: bool,
}

impl RegionInfo {
    fn read(reader: &mut Reader<'_>) -> Option<RegionInfo> {
        let (width, height) = (reader.u32()?, reader.u32()?);
        let (x, y) = (reader.u32()?, reader.u32()?);
        let flags = reader.u8()?;
        let coloured = flags & 0x08 != 0;
        Some(RegionInfo {
            width,
            height,
            x,
            y,
            op: if coloured { 0 } else { flags & 0x07 },
            coloured,
        })
    }

    /// Appends the field. Big-endian throughout, which is the one thing about
    /// it that is invisible when it is wrong on a square region: a reader of a
    /// byte-swapped width *equal to* a byte-swapped height decodes a
    /// transposed picture and says nothing.
    fn write(&self, out: &mut Vec<u8>) {
        for field in [self.width, self.height, self.x, self.y] {
            out.extend_from_slice(&field.to_be_bytes());
        }
        out.push((u8::from(self.coloured) << 3) | (self.op & 0x07));
    }
}

/// Whether a segment is a region in a colour: a generic or a text one, the two
/// that may be, with Amendment 3's COLEXTFLAG.
fn is_coloured(segment: &Segment<'_>) -> bool {
    let may_be = matches!(
        segment.kind,
        kind::INTERMEDIATE_GENERIC_REGION
            | kind::IMMEDIATE_GENERIC_REGION
            | kind::IMMEDIATE_LOSSLESS_GENERIC_REGION
            | kind::INTERMEDIATE_TEXT_REGION
            | kind::IMMEDIATE_TEXT_REGION
            | kind::IMMEDIATE_LOSSLESS_TEXT_REGION
    );
    let info = RegionInfo::read(&mut Reader::new(segment.data));
    may_be && info.is_some_and(|info| info.coloured)
}

/// Amendment 2's EXTTEMPLATE: bit 4 of 7.4.6.2's generic region flags, which
/// means something only at template 0 on the arithmetic road.
const fn extended_template(flags: u8) -> bool {
    flags & 0x17 == 0x10
}

/// The nominal AT pixel positions of T.88 6.2.5.3, per template.
///
/// A file that uses these still writes them into the segment, so this is not
/// a default the wire format leans on — it is the answer to "what did the
/// figure in the standard show", and having it here is what lets a test say
/// that a custom AT pixel actually changed something.
const NOMINAL_AT: [[(i32, i32); 4]; 4] = [
    [(3, -1), (-3, -1), (2, -2), (-2, -2)],
    [(3, -1), (0, 0), (0, 0), (0, 0)],
    [(2, -1), (0, 0), (0, 0), (0, 0)],
    [(2, -1), (0, 0), (0, 0), (0, 0)],
];

/// How many bits of context a template forms, which is how many adaptive
/// states the region needs (T.88 6.2.5.7, Figures 8 to 11).
const fn template_bits(template: u8) -> usize {
    match template {
        0 => 16,
        1 => 13,
        _ => 10,
    }
}

/// T.88 6.2.5.7's pseudo-context for the typical-prediction decision.
///
/// These are **fixed by the standard**, not chosen: the SLTP bit shares the
/// context array with real neighbourhoods, so an encoder and a decoder have
/// to agree on which slot it uses.
///
/// Getting one wrong is quieter than it sounds, and the quiet is the danger.
/// A wrong slot that no neighbourhood in a particular picture happens to
/// reach behaves identically to the right one — every context starts in the
/// same state, so an unused slot is an unused slot. Changing template 0's to
/// `0x9B24` decodes Annex H.1 perfectly. It only breaks on a file whose
/// pixels reach the aliased neighbourhood, which is why the value is asserted
/// against the standard directly rather than inferred from a picture.
const fn tpgdon_context(template: u8) -> usize {
    match template {
        0 => 0x9B25,
        1 => 0x0795,
        2 => 0x00E5,
        _ => 0x0195,
    }
}

/// The destination layer's fixed positions, 6.3.5.3 template 0.
///
/// All are causal — the pixel being decoded is not written yet, so a position
/// at or after it would read a zero that carries no information and would put
/// this decoder out of step with any encoder.
///
/// **These four constants are now checked against T.88's own Figures 12 and
/// 13**, read in September 2026 once the standard could be fetched. Both
/// figures match position for position: Figure 12's left group is `RA₁` at
/// (−1, −1) and these three; its right group is `RA₂` at (−1, −1) and
/// [`REFINE_0_THERE`]'s eight, thirteen in all. Figure 13's left group is
/// [`REFINE_1_HERE`]'s four and its right group is [`REFINE_1_THERE`]'s six
/// in a plus shape, ten in all, and it has no adaptive pixels.
///
/// That is worth stating because Annex H page 3 cannot hold them on its own:
/// its dictionary refines one 6 by 6 symbol, thirty-six coded decisions, which
/// is not enough to separate candidate templates
/// (`docs/design/jbig2-symbol-text.md`, *What the evidence can adjudicate*).
/// The corpus coding one picture ten ways is what can, and it agrees with the
/// figures.
const REFINE_0_HERE: [(i8, i8); 3] = [(0, -1), (1, -1), (-1, 0)];

/// The reference layer's fixed positions for template 0: its whole
/// three-by-three neighbourhood bar the corner the adaptive pixel occupies.
const REFINE_0_THERE: [(i8, i8); 8] = [
    (0, -1),
    (1, -1),
    (-1, 0),
    (0, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// Template 1's destination positions. It has no adaptive pixels, which is
/// why 7.4.3.1.3's `SBRAT` is absent whenever `SBRTEMPLATE` is one.
const REFINE_1_HERE: [(i8, i8); 4] = [(-1, -1), (0, -1), (1, -1), (-1, 0)];

/// Template 1's reference positions.
const REFINE_1_THERE: [(i8, i8); 6] = [(0, -1), (-1, 0), (0, 0), (1, 0), (0, 1), (1, 1)];

/// 6.3.5.6's TPGRON pseudo-context for each template, **in this file's own
/// bit order** — see [`RolledRefinement`] for why that is not the
/// standard's, and `docs/design/jbig2-symbol-text.md` for how these two
/// numbers were determined rather than transcribed.
const TPGRON_0: usize = 0x0010;
const TPGRON_1: usize = 0x0008;

/// 6.3.5.3's nominal adaptive positions: `at[0]` in the destination layer,
/// `at[1]` in the reference.
const NOMINAL_REFINE_AT: [(i8, i8); 2] = [(-1, -1), (-1, -1)];

/// The layout a refinement template names, as data: the destination-layer
/// positions, the reference-layer positions, and whether two of them are
/// adaptive.
struct RefineTemplate<'a> {
    here: &'a [(i8, i8)],
    there: &'a [(i8, i8)],
    at: Option<[(i8, i8); 2]>,
    /// 6.3.5.6's TPGRON pseudo-context: the slot the typical-prediction
    /// decision shares the context array with.
    typical: usize,
}

impl RefineTemplate<'_> {
    /// How many context bits the layout forms, which is how many adaptive
    /// states 6.3 needs.
    fn bits(&self) -> usize {
        self.here.len() + self.there.len() + usize::from(self.at.is_some()) * 2
    }
}

/// Where one bit of a refinement context is read from, worked out once a call
/// rather than once a pixel.
#[derive(Clone, Copy, Debug)]
enum Tap {
    /// The target's row above, at a column offset of -1, 0 or 1: the bit of
    /// [`RolledRefinement::above`] at this shift.
    Above(u32),
    /// The target pixel just decided, at `(-1, 0)`.
    Left,
    /// The reference's row -1, 0 or +1 about the shifted pixel, at a column
    /// offset of -1, 0 or 1: the bit of that row's window at this shift.
    Reference(usize, u32),
    /// A target position outside the windows — an adaptive pixel the segment
    /// moved somewhere the fixed set does not reach — read where it is.
    Here(i32, i32),
    /// A reference position outside the windows, likewise.
    There(i32, i32),
}

impl Tap {
    fn here((ox, oy): (i8, i8)) -> Tap {
        match (ox, oy) {
            (-1..=1, -1) => Tap::Above((1 - ox) as u32),
            (-1, 0) => Tap::Left,
            _ => Tap::Here(i32::from(ox), i32::from(oy)),
        }
    }

    fn there((ox, oy): (i8, i8)) -> Tap {
        match (ox, oy) {
            (-1..=1, -1..=1) => Tap::Reference((oy + 1) as usize, (1 - ox) as u32),
            _ => Tap::There(i32::from(ox), i32::from(oy)),
        }
    }
}

/// **T.88 6.3.5.3's refinement context, carried along the row.**
///
/// Two layers at once: what has already been decoded of the target, and the
/// reference the target is a refinement *of*, shifted by the offset the caller
/// decoded. Template 0 forms thirteen bits, two of them adaptive (7.4.2.1.3's
/// `SDRAT`, 7.4.3.1.3's `SBRAT`); template 1 forms ten and has none.
///
/// [`RolledContext`]'s argument, over two layers. Every fixed position of
/// either template lies in the target's row above, the target pixel just
/// decided, or the reference's three-by-three neighbourhood of the shifted
/// pixel — so each of those is a window, one new pixel enters each of the four
/// rows per pixel, and the context is read out of the windows bit by bit. That
/// is four bounds-checked reads a pixel where there were thirteen at template
/// 0 and ten at 1. A refinement region as large as the ceiling was the
/// dearest thing the `jbig2` fuzz target could spend its work budget on.
///
/// 6.3.5.6's typical row does not move the windows a pixel at a time at all:
/// [`decode_typical_row`] reads the rows a word at a time and sets the windows
/// from those words at each pixel it codes.
///
/// The layout stays data, a [`RefineTemplate`]. The two the standard draws are
/// recognised once a call and read out of the windows with fixed shifts —
/// template 0's two adaptive pixels apart, which may sit anywhere — and any
/// other order of positions is resolved into a [`Tap`] each, read one at a
/// time: the same bits, without a branch per position per pixel, which under
/// the fuzz target's instrumentation is a hook call each.
///
/// # The bit order here is not the standard's, and that is sound
///
/// A context index is a label for an adaptive state slot and nothing more:
/// [`MqDecoder::decode_at`] reads and writes `state[cx]`, every slot begins in
/// the same state, and the A and C registers are global. Relabel every context
/// through any bijection and each slot is still reached by exactly the same
/// neighbourhoods in the same order, so the decision sequence is bit-for-bit
/// unchanged. **Only the set of positions has to be right**, which is what
/// lets this file hold a refinement decoder verified against Annex H rather
/// than transcribed from two figures.
///
/// The one place that freedom stops is 6.3.5.6's TPGRON pseudo-context, which
/// is a bare number in the standard's own ordering and does not survive a
/// relabelling. [`TPGRON_0`] and [`TPGRON_1`] are its slots in this file's
/// order, determined against the corpus's TPGRON fixtures rather than
/// transcribed (`docs/design/jbig2-symbol-text.md`).
struct RolledRefinement {
    /// Which of the readings below the template is.
    layout: Layout,
    /// Template 0's adaptive pair, the target's then the reference's.
    adaptive: [Tap; 2],
    /// Any other layout's positions in context order: the adaptive pair, then
    /// the target's, then the reference's. Empty for the two standard ones.
    taps: Vec<Tap>,
    /// The target's row above, columns `x - 1 ..= x + 1`, the leftmost in
    /// bit 2.
    above: u32,
    /// The target pixel at `(x - 1, y)`.
    left: u32,
    /// The reference's rows `y - dy - 1`, `y - dy` and `y - dy + 1`, columns
    /// `x - dx - 1 ..= x - dx + 1`, each leftmost in bit 2.
    reference: [u32; 3],
}

/// Which reading of the windows a refinement template takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// Figure 12's positions in this file's order, with an adaptive pair.
    Zero,
    /// Figure 13's, with none.
    One,
    /// Anything else: a [`Tap`] a position.
    Taps,
}

impl RolledRefinement {
    fn new(template: &RefineTemplate<'_>) -> RolledRefinement {
        let layout = match template.at {
            Some(_) if template.here == REFINE_0_HERE && template.there == REFINE_0_THERE => {
                Layout::Zero
            }
            None if template.here == REFINE_1_HERE && template.there == REFINE_1_THERE => {
                Layout::One
            }
            _ => Layout::Taps,
        };
        let adaptive = template.at.map_or([Tap::Left, Tap::Left], |at| {
            [Tap::here(at[0]), Tap::there(at[1])]
        });
        let mut taps = Vec::new();
        if layout == Layout::Taps {
            taps.reserve(template.bits());
            if template.at.is_some() {
                taps.extend(adaptive);
            }
            taps.extend(template.here.iter().copied().map(Tap::here));
            taps.extend(template.there.iter().copied().map(Tap::there));
        }
        RolledRefinement {
            layout,
            adaptive,
            taps,
            above: 0,
            left: 0,
            reference: [0; 3],
        }
    }

    /// One position's bit, out of the windows where it lies in one.
    fn read(
        &self,
        tap: Tap,
        into: &Bitmap,
        reference: &Bitmap,
        (dx, dy): (i32, i32),
        x: i32,
        y: i32,
    ) -> u32 {
        match tap {
            Tap::Above(shift) => (self.above >> shift) & 1,
            Tap::Left => self.left,
            Tap::Reference(row, shift) => self
                .reference
                .get(row)
                .map_or(0, |window| (window >> shift) & 1),
            Tap::Here(ox, oy) => {
                into.get_wide(i64::from(x) + i64::from(ox), i64::from(y) + i64::from(oy))
            }
            Tap::There(ox, oy) => reference.get_wide(
                i64::from(x) - i64::from(dx) + i64::from(ox),
                i64::from(y) - i64::from(dy) + i64::from(oy),
            ),
        }
    }

    /// The windows for pixel 0 of row `y`. The reference's coordinates are in
    /// 64 bits for [`Bitmap::get_wide`]'s reason.
    fn start(&mut self, into: &Bitmap, reference: &Bitmap, (dx, dy): (i32, i32), y: i32) {
        self.above = (-1..=1).fold(0, |bits, ox| (bits << 1) | into.get(ox, y - 1));
        self.left = 0;
        let (rx, ry) = (-i64::from(dx), i64::from(y) - i64::from(dy));
        for (row, window) in (-1i64..=1).zip(self.reference.iter_mut()) {
            *window = (-1..=1).fold(0, |bits, ox| {
                (bits << 1) | reference.get_wide(rx + ox, ry + row)
            });
        }
    }

    /// The context of pixel `(x, y)`.
    fn context(
        &self,
        into: &Bitmap,
        reference: &Bitmap,
        (dx, dy): (i32, i32),
        x: i32,
        y: i32,
    ) -> usize {
        let [up, middle, down] = self.reference;
        let value = match self.layout {
            // The adaptive pair, then (0,-1) (1,-1) (-1,0) of the target, then
            // (0,-1) (1,-1), the middle row and the bottom row of the
            // reference: REFINE_0_HERE and REFINE_0_THERE, bit for bit.
            Layout::Zero => {
                let [target_at, reference_at] = self.adaptive;
                (self.read(target_at, into, reference, (dx, dy), x, y) << 12)
                    | (self.read(reference_at, into, reference, (dx, dy), x, y) << 11)
                    | ((self.above & 3) << 9)
                    | (self.left << 8)
                    | ((up & 3) << 6)
                    | (middle << 3)
                    | down
            }
            // The target's row above and (-1,0), then (0,-1), the middle row,
            // and (0,1) (1,1) of the reference: REFINE_1_HERE and
            // REFINE_1_THERE.
            Layout::One => {
                (self.above << 7)
                    | (self.left << 6)
                    | (((up >> 1) & 1) << 5)
                    | (middle << 2)
                    | (down & 3)
            }
            Layout::Taps => self.taps.iter().fold(0u32, |value, &tap| {
                (value << 1) | self.read(tap, into, reference, (dx, dy), x, y)
            }),
        };
        value as usize
    }

    /// 6.3.5.6's test of a pixel in a typical row: the value its reference's
    /// whole three-by-three neighbourhood agrees on, if it does. The test a
    /// pixel at a time, which [`decode_typical_row`]'s, 32 pixels at once, is
    /// held to.
    #[cfg(test)]
    fn uniform(&self) -> Option<u32> {
        match self.reference {
            [0, 0, 0] => Some(0),
            [7, 7, 7] => Some(1),
            _ => None,
        }
    }

    /// The windows for pixel `i` of a word whose rows [`decode_typical_row`]
    /// read: `above` is the target's row above and `rows` the reference's
    /// three, each holding the columns from the one before pixel 0's, that
    /// one in bit 33; `left` is the target pixel just decided.
    fn place(&mut self, above: u64, rows: &[u64; 3], i: u32, left: u32) {
        let window = |word: u64| ((word >> (31 - i)) & 7) as u32;
        self.above = window(above);
        self.left = left;
        for (slot, &row) in self.reference.iter_mut().zip(rows) {
            *slot = window(row);
        }
    }

    /// Moves the windows from `x` to `x + 1`, with `pixel` the value just
    /// given to `(x, y)`.
    fn advance(
        &mut self,
        into: &Bitmap,
        reference: &Bitmap,
        (dx, dy): (i32, i32),
        x: i32,
        y: i32,
        pixel: u32,
    ) {
        self.above = ((self.above << 1) | into.get_wide(i64::from(x) + 2, i64::from(y) - 1)) & 7;
        self.left = pixel & 1;
        let (rx, ry) = (
            i64::from(x) + 2 - i64::from(dx),
            i64::from(y) - i64::from(dy),
        );
        for (row, window) in (-1i64..=1).zip(self.reference.iter_mut()) {
            *window = ((*window << 1) | reference.get_wide(rx, ry + row)) & 7;
        }
    }
}

/// **T.88 6.3.5.3's refinement context, transcribed position by position** —
/// what the decoder read until October 2026, kept as what [`RolledRefinement`]
/// and the tests' encoder are held to. See [`RolledRefinement`] for the bit
/// order.
#[cfg(test)]
fn refinement_context(
    into: &Bitmap,
    reference: &Bitmap,
    dx: i32,
    dy: i32,
    template: &RefineTemplate<'_>,
    x: i32,
    y: i32,
) -> usize {
    // The reference is read at the target pixel shifted by the offset the
    // caller decoded, which is what makes a refinement a *difference* rather
    // than a second picture. In 64 bits, because that offset is decoded and
    // `0 - i32::MIN` is not a 32-bit number.
    let there = |ox: i8, oy: i8| {
        reference.get_wide(
            i64::from(x) - i64::from(dx) + i64::from(ox),
            i64::from(y) - i64::from(dy) + i64::from(oy),
        )
    };
    let mut value = 0u32;
    if let Some(at) = template.at {
        value = into.get(x + i32::from(at[0].0), y + i32::from(at[0].1));
        value = (value << 1) | there(at[1].0, at[1].1);
    }
    for (ox, oy) in template.here {
        value = (value << 1) | into.get(x + i32::from(*ox), y + i32::from(*oy));
    }
    for (ox, oy) in template.there {
        value = (value << 1) | there(*ox, *oy);
    }
    value as usize
}

/// **Clause 6.3: a generic refinement region**, over a coder the caller owns.
///
/// Decodes `into` as a refinement of `reference` shifted by `(dx, dy)`. The
/// coder and context set are the caller's because 6.5.8.2 runs this inside a
/// symbol dictionary, where the adaptive state has to survive from one symbol
/// to the next.
///
/// With TPGRON (6.3.5.6) on, each row first decides whether it is typical,
/// against [`RefineTemplate::typical`]'s slot; a typical row is
/// [`decode_typical_row`]'s.
fn decode_refinement_into(
    coder: &mut MqDecoder<'_>,
    contexts: &mut MqContexts,
    template: &RefineTemplate<'_>,
    tpgron: bool,
    reference: &Bitmap,
    // 6.3.5.3's GRREFERENCEDX/DY, as one value because they are never
    // meaningful apart.
    (dx, dy): (i32, i32),
    into: &mut Bitmap,
) {
    let mut rolled = RolledRefinement::new(template);
    let mut ltp = 0u8;
    for y in 0..into.height {
        // The coder's registers held in locals for the row, and written back
        // when it ends.
        let mut run = coder.run();
        if tpgron {
            // 6.3.5.6: one decision per row toggling "this row is typical",
            // which is the refinement analogue of TPGDON and is why refining a
            // picture that barely changed costs almost nothing.
            ltp ^= run.decode_at(contexts, template.typical);
        }
        if ltp == 1 {
            decode_typical_row(
                &mut run,
                contexts,
                &mut rolled,
                reference,
                (dx, dy),
                y,
                into,
            );
            continue;
        }
        let sy = y as i32;
        rolled.start(into, reference, (dx, dy), sy);
        for x in 0..into.width {
            let sx = x as i32;
            let cx = rolled.context(into, reference, (dx, dy), sx, sy);
            let pixel = u32::from(run.decode_at(contexts, cx));
            into.set(x, y, pixel);
            rolled.advance(into, reference, (dx, dy), sx, sy, pixel);
        }
    }
}

/// **6.3.5.6's typical row, 32 pixels at a time.**
///
/// In a typical row a pixel whose reference's whole three-by-three
/// neighbourhood agrees is not coded: it is that value, which is the
/// reference's own pixel at its centre. So the test runs over a word of 32
/// pixels at once — the reference's three rows about the word are each read
/// as one word, ANDed and ORed together and with their one-pixel shifts, and
/// a bit stands where all nine pixels are 1 or all nine are 0 — and a run of
/// such pixels is written from the reference's centre row in one masked
/// store, three loads for the word however long the run. Only the others
/// reach a decision, in raster order, the run before each stored before its
/// context is formed, so the row being decoded reads as it does a pixel at a
/// time.
///
/// Each pixel that is coded has its windows set from the words
/// ([`RolledRefinement::place`]) rather than carried from the pixel before,
/// so they are back in step at the end of every skipped run; the target's row
/// above is read as a word only once a word has such a pixel.
fn decode_typical_row(
    coder: &mut MqRun<'_, '_>,
    contexts: &mut MqContexts,
    rolled: &mut RolledRefinement,
    reference: &Bitmap,
    (dx, dy): (i32, i32),
    y: u32,
    into: &mut Bitmap,
) {
    let sy = y as i32;
    let centre = i64::from(sy) - i64::from(dy);
    let mut left = 0u32;
    for word in 0..into.width.div_ceil(32) {
        let start = word * 32;
        let limit = (into.width - start).min(32);
        // Each word holds the reference's columns from one left of pixel 0's
        // neighbourhood centre to one right of pixel 31's: 34 bits, the
        // first in bit 33, so pixel `i`'s three are bits `33 - i` to `31 - i`.
        let first = i64::from(start) - i64::from(dx) - 1;
        let rows = [centre - 1, centre, centre + 1].map(|r| reference.row_bits(r, first, 34));
        let all = rows[0] & rows[1] & rows[2];
        let any = rows[0] | rows[1] | rows[2];
        let black = all & (all >> 1) & (all >> 2);
        let white = !(any | (any >> 1) | (any >> 2));
        // Pixel `i` in bit `31 - i`, as the bitmap packs them.
        let uniform = ((black | white) & 0xFFFF_FFFF) as u32;
        let values = ((rows[1] >> 1) & 0xFFFF_FFFF) as u32;
        let mut above = None;
        let mut i = 0u32;
        while i < limit {
            let run = (uniform << i).leading_ones().min(limit - i);
            if run > 0 {
                let mask = (u32::MAX >> i) & !u32::MAX.checked_shr(i + run).unwrap_or(0);
                into.store_bits(start, y, values, mask);
                left = (values >> (32 - i - run)) & 1;
                i += run;
                continue;
            }
            let row_above = *above
                .get_or_insert_with(|| into.row_bits(i64::from(sy) - 1, i64::from(start) - 1, 34));
            rolled.place(row_above, &rows, i, left);
            let x = start + i;
            let cx = rolled.context(into, reference, (dx, dy), x as i32, sy);
            let pixel = u32::from(coder.decode_at(contexts, cx));
            into.set(x, y, pixel);
            left = pixel;
            i += 1;
        }
    }
}

/// How many adaptive states a refinement of that width needs, and none at all
/// for the many dictionaries and regions that never refine — 6.3's set is
/// thousands of states and allocating it unread is pure weight.
const fn refine_states(bits: usize) -> usize {
    if bits == 0 {
        0
    } else {
        1 << bits
    }
}

/// The layout `SDRTEMPLATE` or `SBRTEMPLATE` selects, with the adaptive pair
/// the header carried.
fn refine_template(rtemplate: u8, at: [(i8, i8); 2]) -> RefineTemplate<'static> {
    if rtemplate == 0 {
        RefineTemplate {
            here: &REFINE_0_HERE,
            there: &REFINE_0_THERE,
            at: Some(at),
            typical: TPGRON_0,
        }
    } else {
        RefineTemplate {
            here: &REFINE_1_HERE,
            there: &REFINE_1_THERE,
            at: None,
            typical: TPGRON_1,
        }
    }
}

/// **6.4.11's reference offset, and 6.4.11's alone**: the size difference is
/// split evenly and the coded offset added.
///
/// `div_euclid` rather than `/`, because the difference is signed and the split
/// has to floor: −1 halves to −1, not to 0. Annex H page 3 refuses to decode
/// under either alternative — the coded offset alone, or a truncating `/2`.
///
/// **It used to be 6.5.8.2.2's too, and that was wrong.** A text region is
/// *centring* a refined bitmap on the instance it replaces, so the size
/// difference is shared between the two edges. A symbol dictionary refining
/// one symbol into another is doing no such thing: there is no instance and no
/// strip, and 6.5.8.2.2's offset is `RDX` and `RDY` as coded. The two agree
/// whenever the refined symbol is its reference's size, which is every fixture
/// in this repository and every pdf.js file that reaches the road —
/// `safedocs/0000337.pdf` is the first thing in reach that refines a symbol
/// into a different shape, and it is 46 pages of it.
fn refinement_offset(target: i64, reference: u32, coded: i32) -> i64 {
    (target - i64::from(reference)).div_euclid(2) + i64::from(coded)
}

/// **6.2.5.7's context, carried along the row rather than gathered again at
/// every pixel.**
///
/// Reading every pixel of a template afresh is sixteen bounds-checked reads a
/// pixel at template 0, thirteen at 1 and ten at 2 and 3. But a template's
/// *fixed* pixels are runs along at most three rows, and moving one pixel to
/// the right shifts each run by one: so each run is kept as a window and the
/// row being decoded enters through the pixel just decided.
///
/// **The rows above are read a byte at a time.** A window is a slice of its
/// row's bits, so each row above is held as three of its bytes about the
/// pixel's ([`RowAbove`]) and the window is shifted out of them: one load per
/// eight pixels per row above, where a pixel at a time was one bounds-checked
/// [`Bitmap::get`] per pixel per row.
///
/// **The adaptive pixels at their nominal places are window bits too.** Every
/// figure puts them on the same two rows, just past the fixed run — template
/// 0's at `(3,-1)`, `(-3,-1)`, `(2,-2)` and `(-2,-2)` — so a segment that
/// leaves them there (`NOMINAL_AT`, which is what an encoder writes unless it
/// has a reason) widens the windows by those columns and reads nothing else.
/// Anywhere else, and 7.4.6.3 allows a signed byte on either axis, they are
/// read where the segment put them through [`Bitmap::get`] — including on the
/// current row to the right, where the pixel is not decided yet and reads as
/// what the bitmap holds.
///
/// The bit order is the figures' reading order, and the encoder forms its
/// contexts here too. The tests' `context` is the figures transcribed a pixel
/// at a time, and `the_rolled_context_is_the_transcribed_one_at_every_pixel`
/// holds this to it.
struct RolledContext {
    template: u8,
    /// Whether the adaptive pixels are at the figure's own places and in the
    /// windows, rather than read one at a time.
    nominal: bool,
    /// The row two above, and its window. Template 3 reads only one row
    /// above, so it has none.
    two: Option<RowAbove>,
    /// The row above.
    one: RowAbove,
    /// The row being decoded: the pixels already decided to the left.
    here: u32,
    here_mask: u32,
}

/// One row above the pixel being decided, as [`RolledContext`] reads it.
///
/// `bits` holds three of the row's bytes — the one before the pixel's, the
/// pixel's own and the one after — so in byte `k`, the pixel's, column
/// `8k + j` is bit `15 - j`, and a window reaching at most three columns past
/// the pixel on either side never leaves them. Columns off either end of the
/// row read 0, and so does every column of a row above the first, as 6.2.5.2
/// has them.
#[derive(Clone, Copy, Debug)]
struct RowAbove {
    bits: u32,
    /// The row's offset from the one being decoded: -1 or -2.
    dy: i32,
    /// The window's rightmost column, as an offset from the pixel.
    right: i32,
    mask: u32,
}

impl RowAbove {
    /// The row `dy` above row `y`, at pixel 0, its window over the columns
    /// `left..=right` about the pixel.
    fn start(bitmap: &Bitmap, y: i32, dy: i32, (left, right): (i32, i32)) -> RowAbove {
        let row = y + dy;
        RowAbove {
            bits: (bitmap.row_byte(row, 0) << 8) | bitmap.row_byte(row, 1),
            dy,
            right,
            mask: (1u32 << (right - left + 1)) - 1,
        }
    }

    /// The window about pixel `x`, its leftmost column in its top bit.
    fn window(&self, x: i32) -> u32 {
        (self.bits >> (15 - (x & 7) - self.right)) & self.mask
    }

    /// Moves from pixel `x` of row `y` to `x + 1`: where that crosses into
    /// the next byte, the byte after it is loaded.
    fn advance(&mut self, bitmap: &Bitmap, x: i32, y: i32) {
        let next = x + 1;
        if next & 7 == 0 {
            let byte = usize::try_from(next >> 3)
                .map_or(0, |index| bitmap.row_byte(y + self.dy, index + 1));
            self.bits = (self.bits << 8) | byte;
        }
    }
}

impl RolledContext {
    /// The windows for pixel 0 of row `y`.
    fn start(bitmap: &Bitmap, template: u8, at: &[(i32, i32); 4], y: i32) -> RolledContext {
        // Templates 1 to 3 use only the first adaptive pixel, so only that one
        // decides whether the layout is the figure's.
        let used = if template == 0 { 4 } else { 1 };
        let nominal = NOMINAL_AT
            .get(usize::from(template).min(3))
            .is_some_and(|figure| figure[..used] == at[..used]);
        // Figures 3 to 6: the leftmost and rightmost offsets each template
        // reads two rows up and one row up, and how many decided pixels it
        // reads to the left on its own row — the nominal adaptive pixels'
        // columns included when they are where the figure draws them.
        let (two, one, here) = match (template, nominal) {
            (0, true) => (Some((-2, 2)), (-3, 3), 4),
            (0, false) => (Some((-1, 1)), (-2, 2), 4),
            (1, true) => (Some((-1, 2)), (-2, 3), 3),
            (1, false) => (Some((-1, 2)), (-2, 2), 3),
            (2, true) => (Some((-1, 1)), (-2, 2), 2),
            (2, false) => (Some((-1, 1)), (-2, 1), 2),
            (_, true) => (None, (-3, 2), 4),
            (_, false) => (None, (-3, 1), 4),
        };
        RolledContext {
            template,
            nominal,
            two: two.map(|run| RowAbove::start(bitmap, y, -2, run)),
            one: RowAbove::start(bitmap, y, -1, one),
            here: 0,
            here_mask: (1u32 << here) - 1,
        }
    }

    /// The context of pixel `(x, y)`.
    fn at(&self, bitmap: &Bitmap, at: &[(i32, i32); 4], x: i32, y: i32) -> usize {
        let two = self.two.map_or(0, |row| row.window(x));
        let one = self.one.window(x);
        if self.nominal {
            // Each window is the figure's run with its adaptive pixels at
            // either end, already in the order the figure numbers them.
            let value = match self.template {
                0 => (two << 11) | (one << 4) | self.here,
                1 => (two << 9) | (one << 3) | self.here,
                2 => (two << 7) | (one << 2) | self.here,
                _ => (one << 4) | self.here,
            };
            return value as usize;
        }
        let a = |i: usize| bitmap.get(x + at[i].0, y + at[i].1);
        let value = match self.template {
            0 => {
                (a(3) << 15)
                    | (two << 12)
                    | (a(2) << 11)
                    | (a(1) << 10)
                    | (one << 5)
                    | (a(0) << 4)
                    | self.here
            }
            1 => (two << 9) | (one << 4) | (a(0) << 3) | self.here,
            2 => (two << 7) | (one << 3) | (a(0) << 2) | self.here,
            _ => (one << 5) | (a(0) << 4) | self.here,
        };
        value as usize
    }

    /// Moves the windows from `x` to `x + 1`, with `pixel` the value just
    /// given to `(x, y)`.
    fn advance(&mut self, bitmap: &Bitmap, x: i32, y: i32, pixel: u32) {
        if let Some(two) = self.two.as_mut() {
            two.advance(bitmap, x, y);
        }
        self.one.advance(bitmap, x, y);
        self.here = ((self.here << 1) | (pixel & 1)) & self.here_mask;
    }
}

/// Decodes a generic region's pixels with the MQ coder (T.88 6.2.5.7).
///
/// The decision order is the standard's: every pixel of every row in raster
/// order, each against the context its already-decoded neighbours form. The
/// coder never runs out — past the end of the data it reads `0xFF`, which
/// E.3.4 treats as a marker — so a truncated region fills with whatever the
/// terminated coder yields rather than stopping short of its own height.
fn decode_arithmetic(
    data: &[u8],
    template: u8,
    tpgdon: bool,
    at: &[(i32, i32); 4],
    skip: Option<&Bitmap>,
    into: &mut Bitmap,
) {
    let mut coder = MqDecoder::new(data);
    let mut contexts = MqContexts::new(1 << template_bits(template));
    decode_generic_into(&mut coder, &mut contexts, template, tpgdon, at, skip, into);
}

/// 6.2.5.7's row loop, over a coder and a context set the **caller** owns.
///
/// A region is one bitmap and can keep both to itself, which is what
/// [`decode_arithmetic`] does. A symbol dictionary cannot: 6.5.8.1 decodes
/// every symbol in the dictionary from one coder with one adaptive context set
/// carried across all of them, so the state that makes symbol two cheap is the
/// state symbol one left behind. Restarting either per symbol decodes the
/// first one correctly and then noise.
///
/// **Decided pixels are stored a byte at a time where nothing reads them
/// sooner.** With the adaptive pixels at their nominal places the context
/// reads the row being decoded only through [`RolledContext`]'s own bits, so
/// a row's pixels are gathered and each byte written once
/// ([`Bitmap::store_byte`]), the last byte of a row when the row ends — before
/// the next row's windows or TPGDON's [`Bitmap::copy_row`] read it. An
/// adaptive pixel anywhere else may read the row being decoded through
/// [`Bitmap::get`], so that layout writes each pixel as it is decided.
fn decode_generic_into(
    coder: &mut MqDecoder<'_>,
    contexts: &mut MqContexts,
    template: u8,
    tpgdon: bool,
    at: &[(i32, i32); 4],
    skip: Option<&Bitmap>,
    into: &mut Bitmap,
) {
    let mut ltp = 0u8;

    for y in 0..into.height {
        // The coder's registers held in locals for the row, and written back
        // when it ends.
        let mut run = coder.run();
        if tpgdon {
            // 6.2.5.7: one decision per row against a context the standard
            // fixes, toggling "this row is the same as the last one".
            ltp ^= run.decode_at(contexts, tpgdon_context(template));
            if ltp == 1 {
                if y > 0 {
                    into.copy_row(y - 1, y);
                }
                continue;
            }
        }
        let mut rolled = RolledContext::start(into, template, at, y as i32);
        let gathering = rolled.nominal;
        let mut gathered = 0u32;
        for x in 0..into.width {
            // 6.2.5.7's USESKIP: a pixel the caller has already decided is
            // outside anything is not coded at all, so it is set to zero and
            // the coder is not asked. Halftone's 6.6.5.1 is the only caller
            // that supplies one.
            let pixel = if skip.is_some_and(|map| map.get(x as i32, y as i32) == 1) {
                0
            } else {
                let cx = rolled.at(into, at, x as i32, y as i32);
                u32::from(run.decode_at(contexts, cx))
            };
            if gathering {
                gathered = (gathered << 1) | pixel;
                if x & 7 == 7 || x + 1 == into.width {
                    into.store_byte(x, y, gathered);
                    gathered = 0;
                }
            } else {
                into.set(x, y, pixel);
            }
            rolled.advance(into, x as i32, y as i32, pixel);
        }
    }
}

/// One generic region segment (T.88 7.4.6), decoded onto its own bitmap: its
/// place, the bitmap, and for a coloured region that has one the palette id of
/// what it paints.
///
/// `None` means nothing was drawn and the caller must not count a region —
/// which is the whole refusal contract, so it is a return value rather than a
/// flag somebody could forget to read.
fn generic_region(
    segment: &Segment<'_>,
    ceiling: usize,
    work: &mut Work,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<(RegionInfo, Bitmap, Option<u32>)> {
    let mut reader = Reader::new(segment.data);
    let Some(info) = RegionInfo::read(&mut reader) else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    // 7.4.6.2. Bit 0 selects MMR, bits 1-2 the template, bit 3 TPGDON.
    let Some(flags) = reader.u8() else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let mmr = flags & 0x01 != 0;
    let template = (flags >> 1) & 0x03;
    let tpgdon = flags & 0x08 != 0;
    if extended_template(flags) {
        note(warnings, Jbig2Refusal::ExtendedTemplate);
        return None;
    }

    // 7.4.6.3: the AT pixels are in the segment whenever it is not MMR —
    // four pairs for template 0, one for the others. Reading the wrong number
    // of them puts the coded data at the wrong offset, so a file with custom
    // AT pixels would decode as noise rather than as a slightly wrong
    // picture.
    let mut at = NOMINAL_AT[template as usize];
    if !mmr {
        let pairs = if template == 0 { 4 } else { 1 };
        for slot in at.iter_mut().take(pairs) {
            let (Some(dx), Some(dy)) = (reader.i8(), reader.i8()) else {
                note(warnings, Jbig2Refusal::Truncated);
                return None;
            };
            *slot = (i32::from(dx), i32::from(dy));
        }
    }

    // Amendment 3's 6.2.7: GBFGCOLID ends a coloured region's data. It is found
    // by "the segment data length recorded in the segment header", which 7.2.7's
    // region has none of.
    let mut foreground = None;
    if info.coloured && !segment.unknown_length {
        let own = segment.data.split_last_chunk::<4>();
        if let Some((data, id)) = own.filter(|(data, _)| data.len() >= reader.at) {
            reader.data = data;
            foreground = Some(u32::from_be_bytes(*id));
        }
    }

    // 7.2.7: a region whose segment length was unknown carries an unknown
    // height too, and the real row count is the last four bytes of the
    // segment. Reading it here rather than in `RegionInfo::read` keeps that
    // structure a plain seventeen-byte field, which is what every other region
    // type has.
    let mut info = info;
    if segment.unknown_length {
        let tail = segment.data.len().checked_sub(4)?;
        let rows = u32::from_be_bytes(segment.data.get(tail..)?.try_into().ok()?);
        info.height = rows;
    }

    let Some(mut bitmap) = Bitmap::new(info.width, info.height, ceiling) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    };
    // One decision a pixel on the arithmetic road, and on the MMR road a
    // region's rows cost what its width does whether or not they change.
    if !work.spend(area(info.width, info.height)) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    if mmr {
        if !decode_mmr(reader.rest(), &mut bitmap, warnings) {
            // Not one row came out, so this is not T.6 data and there is no
            // region here. Compositing the blank bitmap that was just sized
            // would count as a region and turn the refusal into a blank page
            // reported as success.
            note(warnings, Jbig2Refusal::GenericRegionNotMmr);
            return None;
        }
    } else {
        decode_arithmetic(reader.rest(), template, tpgdon, &at, None, &mut bitmap);
    }
    Some((info, bitmap, foreground))
}

/// Decodes a generic region's pixels with MMR (T.88 6.2.6).
///
/// 6.2.6 is one sentence of substance: the region is coded exactly as a T.6
/// image of its own width, against an imaginary all-white line above its
/// first row. That is [`T6Rows`], which gap 16 left behind for this — so
/// there is one implementation of the T.6 mode codes in this crate and one
/// set of tests over them, and a change to either has to keep a fax and a
/// JBIG2 region both correct.
///
/// The polarity is already right and that is not a coincidence:
/// [`T6Rows`] packs **1 for black**, which is JBIG2's sense (6.2.2) rather
/// than PDF's, precisely so this caller has nothing to convert.
///
/// Returns whether any row decoded at all.
fn decode_mmr(data: &[u8], into: &mut Bitmap, warnings: &mut Vec<Jbig2Refusal>) -> bool {
    let mut rows = crate::T6Rows::new(data, 0, into.width);
    let stride = into.stride;
    let mut decoded = 0u32;
    for y in 0..into.height {
        let start = (y as usize) * stride;
        let Some(row) = into.bits.get_mut(start..start + stride) else {
            break;
        };
        if !rows.next_row(row) {
            break;
        }
        decoded += 1;
    }
    if decoded < into.height {
        // A region whose coding ran out part way is still a region: the rows
        // that decoded are on the page and the rest stay white, which is the
        // same bargain the fax path strikes. Only "not one row" is a refusal.
        note(warnings, Jbig2Refusal::Truncated);
    }
    decoded > 0
}

/// Decodes an embedded JBIG2 stream into packed one-bit-per-pixel rows.
///
/// Rows are `params.width.div_ceil(8)` bytes each, most significant bit
/// first, **1 for black** — JBIG2's own sense (6.2.2), which the caller
/// inverts for PDF's.
///
/// `warnings` is a sink rather than a return value because the refusal below
/// is an `Err`, and ruling 10 wants what was skipped to survive it: "no
/// region, because the file is a symbol dictionary" and "no region, because
/// the stream was truncated" are different failures and the caller cannot
/// tell them apart from the error alone.
///
/// # Errors
/// [`FilterError::Unsupported`] when no region was composited onto the page.
/// That is the whole degradation contract for this codec: the caller draws
/// the neutral placeholder (ruling 2) rather than being handed a blank page
/// that reads as a successful decode of a blank scan.
pub fn decode(
    data: &[u8],
    params: &Jbig2Params<'_>,
    max_output: usize,
    warnings: &mut Vec<Warning>,
) -> Result<Vec<u8>, FilterError> {
    decode_within(data, params, max_output, &Jbig2Limits::DEFAULT, warnings)
}

/// [`decode`], held to `limits` in place of this decoder's own caps.
///
/// # Errors
/// As [`decode`].
pub fn decode_within(
    data: &[u8],
    params: &Jbig2Params<'_>,
    max_output: usize,
    limits: &Jbig2Limits,
    warnings: &mut Vec<Warning>,
) -> Result<Vec<u8>, FilterError> {
    let mut refusals = Vec::new();
    let (page, _) = decode_page(data, params, max_output, limits, None, &mut refusals);
    let out = page.map(|page| page.bitmap.bits);
    for refusal in refusals {
        note_warning(warnings, refusal.warning());
    }
    out
}

/// [`decode`], with the precise reason for every refusal it performed.
///
/// The same decode; the difference is the sink. [`decode`] maps each
/// [`Jbig2Refusal`] to the one [`Warning`] its clause group reports, which is
/// what a renderer acts on; this hands back the refusals themselves, which is
/// what a corpus census needs to say *which* capability a file is waiting on.
/// Without it a measurement can only report that four files were refused for
/// something, which is the coarseness `Jbig2Refusal` exists to undo.
///
/// # Errors
/// As [`decode`]: [`FilterError::Unsupported`] when no region was composited.
pub fn decode_attributed(
    data: &[u8],
    params: &Jbig2Params<'_>,
    max_output: usize,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Result<Vec<u8>, FilterError> {
    decode_measured(data, params, max_output, warnings).0
}

/// [`decode_attributed`], with what its symbol dictionaries asked for.
///
/// The same decode again; the difference is that the tally 6.5.5 accumulates
/// on the way past comes back instead of being dropped. It exists because a
/// symbol's width and height are **not in any segment header** — both come out
/// of the arithmetic coder — so a census that walks headers can count symbols
/// and cannot measure one, which is the hole
/// `crates/tinker-pdf/tests/jbig2_census.rs` printed as `not measured` until
/// this existed.
///
/// A decode that refuses still reports what it had asked for by then, because
/// that is the honest figure for a bound to be chosen against.
///
/// # Errors
/// As [`decode`]: [`FilterError::Unsupported`] when no region was composited.
pub fn decode_measured(
    data: &[u8],
    params: &Jbig2Params<'_>,
    max_output: usize,
    warnings: &mut Vec<Jbig2Refusal>,
) -> (Result<Vec<u8>, FilterError>, Jbig2SymbolExtent) {
    let limits = &Jbig2Limits::DEFAULT;
    let (page, extent) = decode_page(data, params, max_output, limits, None, warnings);
    (page.map(|page| page.bitmap.bits), extent)
}

/// [`decode_attributed`], with the colours of the page's regions (T.88 Amendment
/// 3), which one bit a pixel has no room for.
///
/// The rows are the same ones, black where a region paints whatever its colour,
/// but for a region whose colours cannot be read, which is refused here and is a
/// shape there. Beside them is which colour each pixel is in, until a region of
/// black and white changes it. `max_output` covers the rows and the two bytes a
/// pixel that this takes.
///
/// # Errors
/// As [`decode`]: [`FilterError::Unsupported`] when no region was composited.
pub fn decode_coloured(
    data: &[u8],
    params: &Jbig2Params<'_>,
    max_output: usize,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Result<Jbig2Coloured, FilterError> {
    let tints = Some(Tints::default());
    let limits = &Jbig2Limits::DEFAULT;
    let page = decode_page(data, params, max_output, limits, tints, warnings).0?;
    let Tints {
        indices, colours, ..
    } = page.tints.unwrap_or_default();
    Ok(Jbig2Coloured {
        rows: page.bitmap.bits,
        indices,
        colours,
    })
}

/// Every segment of a stream, onto one page. `tints` is where the page's colours
/// go, or `None` for a caller that has no use for them.
fn decode_page(
    data: &[u8],
    params: &Jbig2Params<'_>,
    max_output: usize,
    limits: &Jbig2Limits,
    tints: Option<Tints>,
    warnings: &mut Vec<Jbig2Refusal>,
) -> (Result<Page, FilterError>, Jbig2SymbolExtent) {
    let Some(bitmap) = Bitmap::new(params.width, params.height, max_output) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return (
            Err(FilterError::Unsupported(Capability::Jbig2)),
            Jbig2SymbolExtent::default(),
        );
    };
    let mut page = Page {
        intermediate: BTreeMap::new(),
        symbols: BTreeMap::new(),
        retained: BTreeMap::new(),
        tables: BTreeMap::new(),
        patterns: BTreeMap::new(),
        palettes: BTreeMap::new(),
        tints,
        declared_content: false,
        seen: BTreeSet::new(),
        refused: BTreeSet::new(),
        bitmap,
        number: None,
        regions: 0,
        extent: Jbig2SymbolExtent::default(),
        work: Work::within(max_output, params.work_ceiling, *limits),
    };

    // D.3: the globals stream's segments are read first and are visible to
    // the page's own, which is how a shared symbol dictionary reaches every
    // image that names it. They are ordinary segments in every other way.
    let globals = segments(params.globals, warnings);
    let own = segments(data, warnings);
    for segment in globals.iter().chain(own.iter()) {
        if page.work.stopped() {
            // [`MAX_JBIG2_WORK_MULTIPLE`]: the segment that ran the budget out
            // recorded why, and nothing after it is decoded. The page keeps
            // what was composited before it.
            break;
        }
        if declares_content(segment.kind) {
            page.declared_content = true;
        }
        if !understood(segment.kind) {
            note(warnings, Jbig2Refusal::UnhandledSegmentType(segment.kind));
            continue;
        }
        if !page.owns(segment) {
            continue;
        }
        page.seen.insert(segment.number);
        match segment.kind {
            kind::PAGE_INFORMATION => page.begin(segment, warnings),
            kind::IMMEDIATE_GENERIC_REGION | kind::IMMEDIATE_LOSSLESS_GENERIC_REGION => {
                page.draw_generic(segment, max_output, warnings);
            }
            kind::INTERMEDIATE_GENERIC_REGION => page.keep_generic(segment, max_output, warnings),
            kind::INTERMEDIATE_REFINEMENT_REGION => {
                page.draw_refinement(segment, max_output, true, warnings);
            }
            kind::IMMEDIATE_REFINEMENT_REGION | kind::IMMEDIATE_LOSSLESS_REFINEMENT_REGION => {
                page.draw_refinement(segment, max_output, false, warnings);
            }
            kind::SYMBOL_DICTIONARY => page.read_symbols(segment, max_output, warnings),
            kind::TABLES => page.read_table(segment),
            kind::PATTERN_DICTIONARY => page.read_patterns(segment, max_output, warnings),
            kind::COLOUR_PALETTE => page.read_palette(segment, warnings),
            kind::INTERMEDIATE_HALFTONE_REGION => {
                page.draw_halftone(segment, max_output, true, warnings);
            }
            kind::IMMEDIATE_HALFTONE_REGION | kind::IMMEDIATE_LOSSLESS_HALFTONE_REGION => {
                page.draw_halftone(segment, max_output, false, warnings);
            }
            kind::INTERMEDIATE_TEXT_REGION => {
                page.draw_text(segment, max_output, true, warnings);
            }
            kind::IMMEDIATE_TEXT_REGION | kind::IMMEDIATE_LOSSLESS_TEXT_REGION => {
                page.draw_text(segment, max_output, false, warnings);
            }
            _ => {}
        }
    }
    page.extent.work = page.work.asked;
    page.extent.elements = page.work.elements;

    if page.regions == 0 {
        // The refusal. Not polish, and not a fallback: see the module note.
        //
        // **What it is aimed at, exactly.** The note's argument is about a
        // stream that carries content this build could not draw — a symbol
        // dictionary and a text region, once — which would otherwise decode its
        // page information segment, find no region it understood, and hand back
        // a blank white page reported as success.
        //
        // A stream that carries *no content segment at all* is a different
        // thing. Its page information segment declares the size and the default
        // pixel value, and that is the whole of what the file says the page is:
        // 7.4.8.5's default pixel is the page, and a producer that emits one
        // page information segment and nothing else has told us the page is
        // blank rather than failed to tell us anything. `safedocs/0000231.pdf`
        // is that file — a 240-page scan whose last page is empty, whose other
        // 240 pages decode, and which was refused whole for its blank one.
        //
        // So the refusal needs both halves: nothing was drawn, *and* either
        // something was offered that this build did not draw, or the page never
        // declared itself. A refusal recorded anywhere in the stream is the
        // first half; `page.number` being unset is the second.
        if page.declared_content || page.number.is_none() || !warnings.is_empty() {
            note(warnings, Jbig2Refusal::NoRegion);
            return (
                Err(FilterError::Unsupported(Capability::Jbig2)),
                page.extent,
            );
        }
    }
    let extent = page.extent;
    (Ok(page), extent)
}

/// Whether a segment of this type is the page's *content* rather than its
/// framing.
///
/// The page information segment, the end-of-page, end-of-stripe and end-of-file
/// markers, the profiles segment and the extension segment all describe a page
/// without putting anything on it. Everything else is something a producer put
/// there and expects to see drawn — which is what makes the difference between
/// a blank page and a page this build failed to draw.
const fn declares_content(kind: u8) -> bool {
    !matches!(
        kind,
        kind::PAGE_INFORMATION
            | kind::END_OF_PAGE
            | kind::END_OF_STRIPE
            | kind::END_OF_FILE
            | kind::PROFILES
            | kind::EXTENSION
    )
}

/// **One generic refinement region segment (T.88 7.4.7)**, decoded against a
/// reference the caller supplies.
///
/// The reference is 6.3.2's: with no intermediate region referred to, it is
/// what the page already holds under this region's own box. A refinement
/// region improves a picture that is already there rather than drawing a new
/// one, which is why it is the one region type that reads the page back.
fn refinement_region(
    segment: &Segment<'_>,
    reference: &Bitmap,
    ceiling: usize,
    work: &mut Work,
    warnings: &mut Vec<Jbig2Refusal>,
) -> Option<(RegionInfo, Bitmap)> {
    let mut reader = Reader::new(segment.data);
    let Some(info) = RegionInfo::read(&mut reader) else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    // 7.4.7.2. Bit 0 selects the template, bit 1 TPGRON.
    let Some(flags) = reader.u8() else {
        note(warnings, Jbig2Refusal::Truncated);
        return None;
    };
    let rtemplate = flags & 0x01;
    let tpgron = flags & 0x02 != 0;
    // 7.4.7.3: the adaptive pair, at template 0 only.
    let mut at = NOMINAL_REFINE_AT;
    if rtemplate == 0 {
        for slot in &mut at {
            let (Some(dx), Some(dy)) = (reader.i8(), reader.i8()) else {
                note(warnings, Jbig2Refusal::Truncated);
                return None;
            };
            *slot = (dx, dy);
        }
    }
    let template = refine_template(rtemplate, at);
    let Some(mut region) = Bitmap::new(info.width, info.height, ceiling) else {
        note(warnings, Jbig2Refusal::RegionTooLarge);
        return None;
    };
    if !work.spend(area(info.width, info.height)) {
        note(warnings, Jbig2Refusal::WorkCap);
        return None;
    }
    let mut coder = MqDecoder::new(reader.rest());
    let mut contexts = MqContexts::new(1 << template.bits());
    // 6.3.5.3: the region and its reference are the same size and in the same
    // place, so the offset between them is zero.
    decode_refinement_into(
        &mut coder,
        &mut contexts,
        &template,
        tpgron,
        reference,
        (0, 0),
        &mut region,
    );
    Some((info, region))
}

/// The page bitmap regions are composited onto, and what the page
/// information segment said about it.
struct Page {
    /// Packed 1-bpp rows, most significant bit first, 1 = black.
    bitmap: Bitmap,
    /// 7.4.6.1's auxiliary buffers: what each *intermediate* region decoded
    /// to, by segment number.
    ///
    /// An intermediate region is not drawn. It waits for the segment that
    /// refers to it — in practice a refinement region, which takes it as the
    /// reference 6.3.2 asks for — and that is the whole reason the two exist
    /// as separate segment types.
    intermediate: BTreeMap<u32, Bitmap>,
    /// What each symbol dictionary exported, by its segment number (7.4.2).
    ///
    /// A `BTreeMap` rather than a hash map because a text region's symbol list
    /// is the concatenation of its referred-to dictionaries' exports *in
    /// reference order*, and anything that iterates has to do so the same way
    /// on every target (ruling 4).
    symbols: BTreeMap<u32, Vec<Bitmap>>,
    /// 7.4.2's retained bitmap-coding contexts, by the segment number that
    /// retained them.
    ///
    /// A `BTreeMap` for `symbols`' reason: which retained context a consuming
    /// dictionary takes is decided by walking its referred-to list, and
    /// anything that iterates has to do so the same way on every target
    /// (ruling 4).
    retained: BTreeMap<u32, RetainedContexts>,
    /// What each Tables segment (7.4.13) declared, by its segment number.
    ///
    /// A `BTreeMap` for `symbols`' reason: the tables a segment refers to are
    /// handed to its selectors *in reference order*, so anything that iterates
    /// has to do so the same way on every target (ruling 4).
    tables: BTreeMap<u32, HuffTable>,
    /// What each pattern dictionary (6.7) declared, by its segment number.
    ///
    /// A halftone region's patterns are its referred-to dictionaries', in
    /// reference order, for the same reason a text region's symbols are: the
    /// grey values index across the concatenation.
    patterns: BTreeMap<u32, Vec<Bitmap>>,
    /// What each colour palette (Amendment 3, 7.4.16) declared, by its segment
    /// number: kept where the page's colours are, and a region's are its
    /// referred-to palettes' in reference order.
    palettes: BTreeMap<u32, Palette>,
    /// The colours on the page, for a caller that asked for them.
    tints: Option<Tints>,
    /// Whether any segment offered content rather than framing.
    ///
    /// See the refusal at the end of [`decode`]: a page that was offered
    /// something and drew nothing is a failure, and a page that was offered
    /// nothing is blank.
    declared_content: bool,
    /// Every segment number this stream has offered, whatever its type.
    ///
    /// A text region refers to its dictionaries *and* to its custom tables, and
    /// the two have to be told apart: a table contributes no symbols and is not
    /// a gap, while a dictionary that is absent or refused is. A number that
    /// was never seen at all is the second case — T.88 Annex H.1's page 2 is
    /// exactly that, referring to a dictionary that belongs to page 1.
    seen: BTreeSet<u32>,
    /// Symbol dictionaries that were offered and refused, by segment number.
    ///
    /// A text region numbers its symbols across the *concatenation* of every
    /// dictionary it refers to (7.4.3), so one missing dictionary does not cost
    /// its own symbols — it renumbers all of them, and every instance after the
    /// gap draws the wrong glyph at the right place. That is worse than drawing
    /// nothing and it looks like a working decoder, so a region that refers to
    /// one of these is refused whole.
    refused: BTreeSet<u32>,
    /// The page association of the page information segment, once one has
    /// been seen. A multi-page JBIG2 file pasted into a PDF stream carries
    /// segments for pages this image is not, and compositing those would
    /// draw another page's content onto this one.
    number: Option<u32>,
    /// How many regions were composited. Zero is the refusal.
    regions: usize,
    /// What this stream's symbol dictionaries asked for, in pixels.
    ///
    /// Always accumulated rather than switched on: it is five integers and a
    /// `max` per symbol, and a measurement that only the measuring entry point
    /// collects is a measurement of a different decode.
    extent: Jbig2SymbolExtent,
    /// What the decode has left to spend ([`MAX_JBIG2_WORK_MULTIPLE`]).
    work: Work,
}

impl Page {
    /// A page information segment (T.88 7.4.8).
    ///
    /// The page's own declared dimensions are read and *not* believed over
    /// the caller's: ISO 32000-1 7.4.7 makes the image dictionary's `/Width`
    /// and `/Height` the authority for an embedded stream, and a striped page
    /// writes `0xFFFFFFFF` for its height precisely because it does not yet
    /// know. What is taken from here is the default pixel value, which
    /// decides whether the page starts black.
    fn begin(&mut self, segment: &Segment<'_>, warnings: &mut Vec<Jbig2Refusal>) {
        let mut reader = Reader::new(segment.data);
        let (Some(width), Some(height)) = (reader.u32(), reader.u32()) else {
            note(warnings, Jbig2Refusal::Truncated);
            return;
        };
        let _ = (reader.u32(), reader.u32()); // x and y resolution
        let Some(flags) = reader.u8() else {
            note(warnings, Jbig2Refusal::Truncated);
            return;
        };
        self.number = Some(segment.page);
        if width != self.bitmap.width || (height != u32::MAX && height != self.bitmap.height) {
            // Not fatal and not repaired: the region segments carry their own
            // placement, so a page that disagrees with the dictionary still
            // composites at the coordinates it names. Worth recording,
            // because it is also what a stream pasted from another file looks
            // like.
            note(warnings, Jbig2Refusal::PageSizeDisagrees);
        }
        // 7.4.8.5 bit 2: the value every pixel starts at. A scan of a mostly
        // black page is coded as black-by-default with white regions on it,
        // and ignoring this bit renders it as its own negative. Bit 7 has the
        // page hold coloured regions, and then its background is "transparent
        // irrespective of the value of bit 2" (Amendment 3).
        if flags & 0x84 == 0x04 {
            // Charged, because nothing stops a stream repeating this segment
            // and the page is as large as the ceiling allows.
            if !self.work.spend((self.bitmap.bits.len() as u64).max(1)) {
                note(warnings, Jbig2Refusal::WorkCap);
                return;
            }
            self.bitmap.bits.fill(0xFF);
            if let Some(tints) = &mut self.tints {
                tints.indices.fill(0);
            }
        }
    }

    /// Decodes a generic region segment and composites it (T.88 7.4.6).
    ///
    /// `regions` only moves when a bitmap actually arrived. A region that was
    /// refused — too large, truncated, or coded a way this build does not
    /// decode — leaves the count alone, so a file whose only region could not
    /// be decoded still reaches the refusal instead of returning the blank
    /// page it was composited onto.
    fn draw_generic(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        let Some((info, region, id)) = generic_region(segment, ceiling, &mut self.work, warnings)
        else {
            return;
        };
        if info.coloured {
            let ink = id.map(Ink::One);
            if !self.draw_coloured(segment, &info, &region, ink, ceiling, warnings) {
                note(warnings, Jbig2Refusal::GenericRegionRefused);
                return;
            }
        } else {
            self.composite(&region, &info);
        }
        self.regions += 1;
    }

    /// Composites a region of black and white where it says, under its own
    /// operator (7.4.1.5).
    fn composite(&mut self, region: &Bitmap, info: &RegionInfo) {
        self.bitmap.composite(region, info.x, info.y, info.op);
        if let Some(tints) = &mut self.tints {
            tints.cover(&self.bitmap, region, (info.x, info.y), info.op);
        }
    }

    /// Composites a coloured region (Amendment 3): its shape, black where it
    /// paints and nothing where it does not, and where the page keeps colours
    /// `ink`'s, `None` for a region that has lost them. Returns whether the
    /// region was drawn, which one of a colour that is not there is not.
    fn draw_coloured(
        &mut self,
        segment: &Segment<'_>,
        info: &RegionInfo,
        region: &Bitmap,
        ink: Option<Ink<'_>>,
        ceiling: usize,
        warnings: &mut Vec<Jbig2Refusal>,
    ) -> bool {
        let (Some(tints), Some(ink)) = (&mut self.tints, ink) else {
            // Black, and so no longer in the colour of what it covers.
            note(warnings, Jbig2Refusal::ColourExtension);
            self.composite(region, info);
            return true;
        };
        // A palette that is not there, or that was refused, has every id past it
        // be another colour.
        let gone = |number: &u32| self.refused.contains(number) || !self.seen.contains(number);
        if segment.referred.iter().any(gone) {
            note(warnings, Jbig2Refusal::DanglingReference);
            return false;
        }
        let palettes: Vec<&Palette> = segment
            .referred
            .iter()
            .filter_map(|number| self.palettes.get(number))
            .collect();
        let count = colour::colour_count(&palettes);
        let ids = ink.ids();
        if ids.iter().any(|&id| id as usize >= count) {
            note(warnings, Jbig2Refusal::ColourIndexOutOfRange);
            return false;
        }
        // The region's pixels, what finding its colours goes over, and the page's
        // own pixels where this is its first such region.
        let mut spent = area(info.width, info.height);
        spent = spent.saturating_add(colour::search_cost(ids.len(), &palettes));
        if tints.indices.is_empty() {
            spent = spent.saturating_add(area(self.bitmap.width, self.bitmap.height));
        }
        if !self.work.spend(spent) {
            note(warnings, Jbig2Refusal::WorkCap);
            return false;
        }
        let at = (info.x, info.y);
        self.bitmap.composite(region, at.0, at.1, info.op);
        let room = ceiling.saturating_sub(self.bitmap.bits.len());
        if !tints.make(&self.bitmap, room) {
            note(warnings, Jbig2Refusal::RegionTooLarge);
            note(warnings, Jbig2Refusal::ColourExtension);
            return true;
        }
        let mut places = BTreeMap::new();
        for id in ids {
            let place = tints.place(id as usize, &palettes);
            if place.is_none() {
                note(warnings, Jbig2Refusal::ColourExtension);
            }
            places.insert(id, place.unwrap_or(0));
        }
        tints.paint(&self.bitmap, region, at, &ink, |id| {
            places.get(&id).copied().unwrap_or(0)
        });
        true
    }

    /// 7.4.7: decodes a generic refinement region and composites it.
    ///
    /// Unlike every other region, this one reads the page before it writes
    /// it: 6.3.2 makes the reference whatever is already under the region's
    /// box, so the window is lifted out first and the refinement decoded
    /// against it.
    fn draw_refinement(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        intermediate: bool,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        let Some(box_) = RegionInfo::read(&mut Reader::new(segment.data)) else {
            note(warnings, Jbig2Refusal::Truncated);
            return;
        };
        // 6.3.2: the reference is a referred-to intermediate region if there
        // is one, and otherwise whatever the page already holds under this
        // region's own box.
        let referred = segment
            .referred
            .iter()
            .find_map(|number| self.intermediate.get(number));
        // A copy, and charged as one: any number of refinements may refer to
        // the same intermediate region.
        if let Some(bitmap) = referred {
            if !self.work.spend(region_copy_cost(bitmap)) {
                note(warnings, Jbig2Refusal::WorkCap);
                return;
            }
        }
        let referred = referred.cloned();
        let reference = match referred {
            Some(bitmap) => bitmap,
            None => {
                let Some(window) =
                    self.bitmap
                        .window(box_.x, box_.y, box_.width, box_.height, ceiling)
                else {
                    note(warnings, Jbig2Refusal::RegionTooLarge);
                    return;
                };
                window
            }
        };
        let Some((info, region)) =
            refinement_region(segment, &reference, ceiling, &mut self.work, warnings)
        else {
            note(warnings, Jbig2Refusal::RefinementRegionRefused);
            return;
        };
        if intermediate {
            // 7.4.6.1: it waits to be referred to rather than being drawn, and
            // it is not a region for the purpose of the refusal.
            self.intermediate.insert(segment.number, region);
            return;
        }
        self.composite(&region, &info);
        self.regions += 1;
    }

    /// 7.4.6 for an *intermediate* generic region: decoded and kept, not drawn.
    fn keep_generic(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        let Some((info, region, _)) = generic_region(segment, ceiling, &mut self.work, warnings)
        else {
            note(warnings, Jbig2Refusal::GenericRegionRefused);
            return;
        };
        // What refines it is black and white (7.4.7).
        if info.coloured {
            note(warnings, Jbig2Refusal::ColourExtension);
        }
        self.intermediate.insert(segment.number, region);
    }

    /// 7.4.2: decodes a symbol dictionary and keeps what it exported.
    ///
    /// Nothing draws yet — a dictionary is not a region and does not count as
    /// one, so a file of dictionaries alone still refuses. The text region that
    /// reads these is the next milestone.
    ///
    /// Its imports are the concatenation of the dictionaries it refers to, in
    /// reference order (7.4.2). A reference this file has not seen is not an
    /// error here: it leaves the import list short, the export count then
    /// disagrees with the header, and the dictionary refuses by name rather
    /// than exporting symbols numbered against a list that was never built.
    fn read_symbols(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        let mut imported = Vec::new();
        for number in &segment.referred {
            if let Some(exports) = self.symbols.get(number) {
                // Per reference rather than per dictionary: a referred-to list
                // may name one dictionary as often as its header has room for.
                if !self.work.copy(exports) {
                    note(warnings, Jbig2Refusal::WorkCap);
                    self.refused.insert(segment.number);
                    note(warnings, Jbig2Refusal::SymbolDictionaryRefused);
                    return;
                }
                imported.extend(exports.iter().cloned());
            }
        }
        let tables = self.referred_tables(segment);
        // 7.4.2: the context this dictionary consumes is the one the *last*
        // segment it refers to retained. The referred-to list is in reference
        // order and a dictionary may refer to several, only some of which
        // retained; taking the last is what `bitmap-symbol-context-reuse.pdf`
        // adjudicates -- three of its segments consume and two retain.
        let consumed = segment
            .referred
            .iter()
            .rev()
            .find_map(|number| self.retained.get(number));
        let mut retained = None;
        // The page geometry the same call was given, threaded to the one place
        // that can tell a glyph from a symbol larger than the page it is drawn
        // onto. `self.bitmap` carries the caller's width and height and not the
        // page information segment's, which [`Page::begin`] deliberately does
        // not believe over them.
        //
        // Copied out and put back rather than borrowed in place: `tables` holds
        // references into `self.tables` for the length of the call, so nothing
        // else about `self` can be borrowed mutably across it.
        let mut geometry = SymbolPage::new(
            self.bitmap.width,
            self.bitmap.height,
            ceiling,
            self.extent,
            self.work,
        );
        let decoded = symbol_dictionary(
            segment,
            &imported,
            &tables,
            consumed,
            &mut retained,
            &mut geometry,
            warnings,
        );
        self.extent = geometry.extent;
        self.work = geometry.work;
        match decoded {
            Some(exported) => {
                self.extent.dictionaries += 1;
                self.symbols.insert(segment.number, exported);
                if let Some(kept) = retained {
                    self.retained.insert(segment.number, kept);
                }
            }
            None => {
                self.refused.insert(segment.number);
                note(warnings, Jbig2Refusal::SymbolDictionaryRefused);
            }
        }
    }

    /// 7.4.3: decodes a text region and composites it.
    ///
    /// Its symbols are the concatenation of the dictionaries it refers to, in
    /// reference order (7.4.3) — the same rule a dictionary uses for its own
    /// imports, and the reason both keep the referred-to list rather than the
    /// set of it. The instance codes in the region are indices into that
    /// concatenation, so a dictionary that was refused shortens the list and
    /// every symbol after it would be the wrong one: a region whose referred-to
    /// dictionaries did not all arrive is refused rather than drawn wrong.
    ///
    /// Like [`Page::draw_generic`], `regions` moves only when a bitmap actually
    /// arrived, so a file whose only text region refused still reaches the
    /// refusal instead of returning the blank page it was composited onto.
    fn draw_text(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        intermediate: bool,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        let dangling = |number: &u32| {
            !self.symbols.contains_key(number)
                && (self.refused.contains(number) || !self.seen.contains(number))
        };
        if segment.referred.iter().any(dangling) {
            // T.88 Annex H.1's own page 2 shows why: its arithmetic text
            // region refers to page 1's *Huffman* dictionary as well as its
            // own, so without that dictionary the numbering is short by its
            // exports and every instance after them would draw the wrong
            // symbol. Named rather than attempted.
            note(warnings, Jbig2Refusal::DanglingReference);
            return;
        }
        let mut symbols = Vec::new();
        for number in &segment.referred {
            // A referred-to segment that is not a dictionary at all is
            // ordinary — a text region refers to its custom tables the same
            // way — and contributes nothing to the numbering.
            if let Some(exports) = self.symbols.get(number) {
                if !self.work.copy(exports) {
                    note(warnings, Jbig2Refusal::WorkCap);
                    note(warnings, Jbig2Refusal::TextRegionRefused);
                    return;
                }
                symbols.extend(exports.iter().cloned());
            }
        }
        let tables = self.referred_tables(segment);
        let mut work = self.work;
        // An intermediate region's colours have nowhere to go.
        let kept = self.tints.is_some() && !intermediate;
        let drawn = text_region(
            segment, &symbols, &tables, ceiling, &mut work, kept, warnings,
        );
        self.work = work;
        let Some((info, region, painted)) = drawn else {
            note(warnings, Jbig2Refusal::TextRegionRefused);
            return;
        };
        if intermediate {
            if info.coloured {
                note(warnings, Jbig2Refusal::ColourExtension);
            }
            // 7.4.6.1: an intermediate region is *not* drawn. It waits for the
            // segment that refers to it — here a refinement region, which takes
            // it as 6.3.2's reference — and compositing it as well would draw
            // the picture twice, once unrefined.
            self.intermediate.insert(segment.number, region);
            return;
        }
        if info.coloured {
            let ink = painted.as_ref().map(Painted::ink);
            if !self.draw_coloured(segment, &info, &region, ink, ceiling, warnings) {
                note(warnings, Jbig2Refusal::TextRegionRefused);
                return;
            }
        } else {
            self.composite(&region, &info);
        }
        self.regions += 1;
    }

    /// **Amendment 3's 7.4.16: a colour palette**, kept for the regions that
    /// refer to it where the page keeps colours.
    fn read_palette(&mut self, segment: &Segment<'_>, warnings: &mut Vec<Jbig2Refusal>) {
        if self.tints.is_none() {
            return;
        }
        match Palette::read(segment.data) {
            Some(palette) => {
                self.palettes.insert(segment.number, palette);
            }
            None => {
                self.refused.insert(segment.number);
                note(warnings, Jbig2Refusal::ColourPaletteMismatch);
            }
        }
    }

    /// Whether a segment's page association names this page.
    ///
    /// Page 0 is the association D.3 gives a segment that belongs to no
    /// particular page — what a `/JBIG2Globals` stream carries — so it always
    /// matches; and until a page information segment has been seen there is
    /// nothing for a segment to disagree with.
    /// **Clause 7.4.13: a Tables segment**, kept for whoever refers to it.
    ///
    /// A table that will not parse is simply not stored. That is not a silent
    /// loss: the segment referring to it asks for one by position, gets `None`
    /// from the cursor, and refuses -- so a malformed table costs the region
    /// that wanted it and nothing else, which is the same bargain a refused
    /// symbol dictionary strikes.
    fn read_table(&mut self, segment: &Segment<'_>) {
        if let Some(table) = custom_table(segment.data, self.work.limits.max_table_lines) {
            self.tables.insert(segment.number, table);
        }
    }

    /// **6.7: a pattern dictionary**, kept for the regions that refer to it.
    fn read_patterns(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        match pattern_dictionary(segment, ceiling, &mut self.work, warnings) {
            Some(patterns) => {
                self.patterns.insert(segment.number, patterns);
            }
            None => {
                self.refused.insert(segment.number);
                note(warnings, Jbig2Refusal::PatternDictionaryRefused);
            }
        }
    }

    /// **6.6: a halftone region**, stamped from its referred-to dictionaries.
    ///
    /// The dangling check is 7.4.3's, met a second time: the grey values index
    /// across the concatenation of every dictionary the region refers to, so a
    /// missing one does not cost its own patterns -- it renumbers all of them
    /// and every cell stamps a different shape in the right place.
    fn draw_halftone(
        &mut self,
        segment: &Segment<'_>,
        ceiling: usize,
        intermediate: bool,
        warnings: &mut Vec<Jbig2Refusal>,
    ) {
        let dangling = |number: &u32| {
            !self.patterns.contains_key(number)
                && (self.refused.contains(number) || !self.seen.contains(number))
        };
        if segment.referred.iter().any(dangling) {
            note(warnings, Jbig2Refusal::DanglingReference);
            return;
        }
        let mut patterns = Vec::new();
        for number in &segment.referred {
            if let Some(declared) = self.patterns.get(number) {
                if !self.work.copy(declared) {
                    note(warnings, Jbig2Refusal::WorkCap);
                    note(warnings, Jbig2Refusal::HalftoneRegionRefused);
                    return;
                }
                patterns.extend(declared.iter().cloned());
            }
        }
        let Some((info, region)) =
            halftone_region(segment, &patterns, ceiling, &mut self.work, warnings)
        else {
            note(warnings, Jbig2Refusal::HalftoneRegionRefused);
            return;
        };
        if intermediate {
            // 7.4.6.1, as for every other region kind: it waits to be referred
            // to rather than being drawn.
            self.intermediate.insert(segment.number, region);
            return;
        }
        self.composite(&region, &info);
        self.regions += 1;
    }

    /// The custom tables this segment refers to, **in reference order**.
    ///
    /// 7.4.2.1.6 and 7.4.3.1.6 both hand them out by position rather than by
    /// number, so the order of `segment.referred` is load-bearing and is the
    /// reason `read_segment` keeps that list at all.
    fn referred_tables(&self, segment: &Segment<'_>) -> Vec<&HuffTable> {
        segment
            .referred
            .iter()
            .filter_map(|number| self.tables.get(number))
            .collect()
    }

    fn owns(&self, segment: &Segment<'_>) -> bool {
        segment.page == 0 || self.number.is_none_or(|n| n == segment.page)
    }
}

/// Declared here and not inside `tests`, whose directory a `#[path]` would
/// start from and which does not exist.
#[cfg(test)]
#[path = "../tests/jbig2_support/annex_h.rs"]
mod annex_h;

#[cfg(test)]
mod tests {

    /// A page every symbol in these tests fits comfortably inside.
    ///
    /// [`symbol_dictionary`] charges each symbol against the page it will be
    /// composited onto, and almost every test here is about something else —
    /// a template, a refinement offset, an export run, one of the other three
    /// caps. `65 536` on each side is larger than any fixture in this file and
    /// larger than the 8 193-wide symbol the pixel-budget test builds, so a
    /// test that fails does so for the reason it was written for. The tests
    /// that *are* about the page-relative bound name their own page.
    pub(super) fn test_page(ceiling: usize) -> SymbolPage {
        SymbolPage::new(
            1 << 16,
            1 << 16,
            ceiling,
            Jbig2SymbolExtent::default(),
            Work::new(ceiling),
        )
    }

    /// **B.3's code assignment is canonical**, checked against a table small
    /// enough to write the answer out by hand.
    ///
    /// B.1's four lines have prefix lengths 1, 2, 3, 3, so the codes are 0,
    /// 10, 110 and 111 — shortest first, and in table order within a length.
    /// This is the one piece of Annex B that is a construction rather than a
    /// datum, so it is worth pinning separately from the tables it is applied
    /// to: if the assignment is wrong every table is wrong the same way, and
    /// the page-level check could not say which.
    #[test]
    fn annex_b_assigns_canonical_prefix_codes() {
        let table = table_b1();
        assert_eq!(table.codes, vec![0b0, 0b10, 0b110, 0b111]);

        // And a table carrying an out-of-band line still assigns in order:
        // B.2's seven lines are 1, 2, 3, 4, 5, 6, 6.
        let b2 = table_b2();
        assert_eq!(
            b2.codes,
            vec![0b0, 0b10, 0b110, 0b1110, 0b11110, 0b111110, 0b111111]
        );
    }

    /// A value reads its prefix and then its offset.
    ///
    /// B.1 line 1 is a two-bit prefix `10` and eight bits of offset over a low
    /// of 16, so `10` followed by `00000101` is 21.
    #[test]
    fn a_huffman_line_adds_its_offset_to_its_low() {
        let table = table_b1();
        let bytes = [0b1000_0001, 0b0100_0000];
        let mut reader = BitReader::new(&bytes);
        assert_eq!(table.decode(&mut reader), Some(HuffValue::Value(16 + 5)));
    }

    /// And the out-of-band line carries no offset at all.
    #[test]
    fn the_out_of_band_line_ends_a_run() {
        let table = table_b2();
        let bytes = [0b1111_1100];
        let mut reader = BitReader::new(&bytes);
        assert_eq!(table.decode(&mut reader), Some(HuffValue::Oob));
    }
    use super::*;
    use crate::mq::encoder::MqEncoder;

    std::thread_local! {
        /// Every [`Bitmap::get`] this thread has made, so a test can say how
        /// many reads a decoded pixel costs — a property of the code rather
        /// than of the machine, which is what a clock is.
        pub(super) static READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// Every byte [`Bitmap::row_byte`] has read, likewise.
        pub(super) static LOADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// Every [`Bitmap::store_byte`] and [`Bitmap::store_bits`], likewise.
        pub(super) static STORES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// Every word [`Bitmap::row_bits`] has read, likewise.
        pub(super) static WORDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    /// A deterministic picture with no structure to lean on: a linear
    /// congruential generator's top bits, so a context that reads the wrong
    /// pixel reads a different value about half the time.
    fn noise(width: u32, height: u32, seed: u64) -> Bitmap {
        let mut bitmap = Bitmap::new(width, height, 1 << 20).expect("a test bitmap");
        let mut state = seed;
        for y in 0..height {
            for x in 0..width {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                bitmap.set(x, y, (state >> 63) as u32);
            }
        }
        bitmap
    }

    /// A.2's ranges, as `(first magnitude, field width, offset)`.
    ///
    /// Written from the clause rather than from [`decode_int`], because a
    /// round trip against a table copied out of the decoder proves the two
    /// copies agree and nothing else.
    const INT_RANGES: [(i64, u32, i64); 6] = [
        (0, 2, 0),
        (4, 4, 4),
        (20, 6, 20),
        (84, 8, 84),
        (340, 12, 340),
        (4436, 32, 4436),
    ];

    /// The encoder's side of A.2, for the round trip below.
    fn encode_int(encoder: &mut MqEncoder, prev: &mut usize, value: Option<i32>) {
        let bit = |encoder: &mut MqEncoder, prev: &mut usize, d: u8| {
            encoder.encode_at(*prev, d);
            *prev = if *prev < 256 {
                (*prev << 1) | usize::from(d)
            } else {
                (((*prev << 1) | usize::from(d)) & 511) | 256
            };
        };

        // OOB is the negative zero: sign set, magnitude nothing.
        let (sign, magnitude) = match value {
            None => (1u8, 0i64),
            Some(v) => (u8::from(v < 0), i64::from(v).abs()),
        };
        bit(encoder, prev, sign);

        let which = INT_RANGES
            .iter()
            .rposition(|(first, _, _)| magnitude >= *first)
            .unwrap_or(0);
        for step in 0..which {
            let _ = step;
            bit(encoder, prev, 1);
        }
        if which < INT_RANGES.len() - 1 {
            bit(encoder, prev, 0);
        }

        let (_, width, offset) = INT_RANGES[which];
        let field = magnitude - offset;
        for index in (0..width).rev() {
            bit(encoder, prev, ((field >> index) & 1) as u8);
        }
    }

    /// **Every range of A.2 round-trips, and so does the value that is not a
    /// value.**
    ///
    /// The magnitudes are the first and last of each of the six fields and one
    /// in the middle, so a build that got an offset or a width wrong fails at
    /// the boundary rather than somewhere in the interior where two mistakes
    /// can cancel. Both signs, because the sign is decoded first and shares the
    /// context tree with everything after it.
    ///
    /// `None` is OOB — the negative zero that ends a height class (6.5.7) and a
    /// text region's strip (6.4.5). It is in the same sequence as the ordinary
    /// values on purpose: OOB must not disturb the contexts for what follows
    /// it, and a test that decoded it alone could not tell.
    #[test]
    fn every_integer_range_and_oob_round_trips() {
        let mut values: Vec<Option<i32>> = vec![None];
        for (first, width, offset) in INT_RANGES {
            let last = offset + (1i64 << width) - 1;
            for magnitude in [first, first + 1, (first + last) / 2, last.min(1 << 30)] {
                values.push(Some(magnitude as i32));
                if magnitude != 0 {
                    values.push(Some(-(magnitude as i32)));
                }
                values.push(None);
            }
        }

        let mut encoder = MqEncoder::new(INT_CONTEXTS);
        for value in &values {
            let mut prev = 1usize;
            encode_int(&mut encoder, &mut prev, *value);
        }
        let bytes = encoder.flush();

        let mut coder = MqDecoder::new(&bytes);
        let mut cx = MqContexts::new(INT_CONTEXTS);
        for (index, want) in values.iter().enumerate() {
            let got = decode_int(&mut coder, &mut cx);
            assert_eq!(
                got, *want,
                "value {index} of the sequence: A.2 decoded {got:?} where {want:?} was encoded"
            );
        }
    }

    /// **A.3 reads back the symbol index it was given**, at every code length a
    /// dictionary can ask for.
    ///
    /// The lengths bracket the byte boundaries and the single-symbol case,
    /// where `SBSYMCODELEN` is zero and the procedure must read nothing at all
    /// and answer nothing — a loop written with the wrong bound reads one bit
    /// there and desynchronises everything after it.
    #[test]
    fn the_symbol_index_procedure_round_trips_at_every_code_length() {
        for code_len in [0u32, 1, 2, 7, 8, 9, 15, 16] {
            let count = 1u32 << code_len;
            let ids: Vec<u32> = (0..count.min(64)).chain([count - 1]).collect();

            let mut encoder = MqEncoder::new(iaid_contexts(code_len));
            for id in &ids {
                let mut prev = 1usize;
                for index in (0..code_len).rev() {
                    let d = ((id >> index) & 1) as u8;
                    encoder.encode_at(prev, d);
                    prev = (prev << 1) | usize::from(d);
                }
            }
            let bytes = encoder.flush();

            let mut coder = MqDecoder::new(&bytes);
            let mut cx = MqContexts::new(iaid_contexts(code_len));
            for want in &ids {
                let got = decode_iaid(&mut coder, &mut cx, code_len);
                assert_eq!(got, *want, "code length {code_len}");
            }
        }
    }

    pub(super) use super::annex_h::ANNEX_H;

    /// Where each of Annex H.1's pages begins and ends inside [`ANNEX_H`],
    /// derived by walking clause 7.2's headers.
    ///
    /// Slicing the file this way rather than transcribing three shorter
    /// fixtures keeps one authoritative copy of the annex: a sub-stream that
    /// disagreed with the whole would be a transcription error nothing could
    /// catch.
    ///
    /// The first thirteen bytes are D.4's file header and page count, which
    /// the embedded organisation a PDF uses (D.3) does not carry.
    /// Segment 0: the symbol dictionary both pages' text regions refer to.
    ///
    /// It is declared on page 0, which is T.88's way of saying shared, and
    /// ISO 32000-1 7.4.7 carries exactly this in .
    pub(super) const SHARED_DICTIONARY: std::ops::Range<usize> = 13..48;

    pub(super) const PAGE_1: std::ops::Range<usize> = 13..400;
    pub(super) const PAGE_2: std::ops::Range<usize> = 400..682;

    /// Page 3, the refinement page. Segment 16 — the dictionary its own
    /// dictionary refines against — sits inside this range rather than before
    /// it, because it is declared on page 0 and the annex puts it where it is
    /// first needed.
    pub(super) const PAGE_3: std::ops::Range<usize> = 682..860;

    /// **The picture T.88 Annex H.1 publishes for its generic region.**
    ///
    /// Fifty-four by forty-four, a frame two pixels thick, drawn at (4, 11)
    /// on both of the annex's first two pages. `#` is a 1, which is black
    /// (6.2.2).
    #[rustfmt::skip]
    const ANNEX_H_REGION: [&str; 44] = [
        "######################################################",
        "######################################################",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "##..................................................##",
        "######################################################",
        "######################################################",
    ];

    /// Packed rows as one string per row, `#` for black.
    ///
    /// Every bitmap assertion in this file goes through this rather than
    /// comparing byte vectors, because the failure of a wrong template is a
    /// *picture* — a frame that lost its right edge, a page that went to
    /// noise on row three — and a hex diff of 448 bytes says none of that.
    fn picture(bits: &[u8], width: u32, height: u32) -> Vec<String> {
        let stride = (width as usize).div_ceil(8);
        (0..height as usize)
            .map(|y| {
                (0..width as usize)
                    .map(|x| {
                        let byte = bits.get(y * stride + (x >> 3)).copied().unwrap_or(0);
                        if (byte >> (7 - (x & 7))) & 1 == 1 {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// The 54 by 44 window Annex H.1 places its generic region in, lifted
    /// back off the 64 by 56 page it was composited onto.
    fn region_window(page: &[String]) -> Vec<String> {
        page[11..55]
            .iter()
            .map(|row| row[4..58].to_string())
            .collect()
    }

    /// The generic region of one of Annex H's pages, decoded **on its own**.
    ///
    /// This used to be a window cut out of the finished page, and that was a
    /// dependence on the rest of the page being skipped rather than a property
    /// of the region. It held until the halftone lineage landed and drew a grey
    /// ramp inside the frame -- at which point three tests failed and the
    /// picture they were pinning had not changed at all.
    ///
    /// The same trap this file has already recorded twice: a whole-page
    /// comparison that passes because both sides are blank, and a fixture that
    /// agrees with five different templates. Comparing the segment the annex
    /// publishes a bitmap *for* is what the assertion always meant.
    fn annex_h_generic_region(page: &[u8]) -> Vec<String> {
        let mut warnings = Vec::new();
        let segments = segments(page, &mut warnings);
        let segment = segments
            .iter()
            .find(|segment| {
                matches!(
                    segment.kind,
                    kind::IMMEDIATE_GENERIC_REGION | kind::IMMEDIATE_LOSSLESS_GENERIC_REGION
                )
            })
            .expect("the page carries a generic region");
        let (_, bitmap, _) =
            generic_region(segment, 1 << 20, &mut Work::new(1 << 20), &mut warnings)
                .expect("the region decodes");
        picture(&bitmap.bits, bitmap.width, bitmap.height)
    }

    /// A picture with something in it for every template to get wrong.
    ///
    /// Forty by twenty-four, and deliberately awkward: a diagonal, solid
    /// blocks, two checkerboards at opposite phases, a run of identical rows
    /// for typical prediction to collapse, and ink hard against both edges so
    /// the out-of-region rule of 6.2.5.2 is doing work on every row rather
    /// than only on the first.
    #[rustfmt::skip]
    const SPECIMEN: [&str; 24] = [
        "........................................",
        ".#......................................",
        "..#.....................................",
        "...#....................................",
        "....#...................................",
        ".....#..................................",
        "......########..........................",
        "......########..........................",
        "......########..........................",
        "..............#.........................",
        "...............#........................",
        "....#.#.#.#.#.#.#.#.#.#.................",
        "...#.#.#.#.#.#.#.#.#.#.#................",
        "........................................",
        "........................................",
        "..............................##########",
        "..............................##########",
        "#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.#.",
        "########################################",
        "........................................",
        "...###...###...###...###...###...###....",
        "..#...#.#...#.#...#.#...#.#...#.#...#...",
        "...###...###...###...###...###...###....",
        "........................................",
    ];

    /// AT positions nowhere near 6.2.5.3's nominal ones, and all causal —
    /// above the current row, or to its left on it — so a round-trip is
    /// legal.
    ///
    /// Distance from the nominal set is the point. A decoder that read the
    /// AT bytes but ignored them, or never read them at all, forms different
    /// contexts from the encoder here and the picture does not come back.
    const CUSTOM_AT: [(i32, i32); 4] = [(-5, 0), (4, -1), (-4, -2), (5, -2)];

    fn bitmap_from(rows: &[&str]) -> Bitmap {
        let height = rows.len() as u32;
        let width = rows.first().map_or(0, |row| row.len()) as u32;
        let mut bitmap = Bitmap::new(width, height, 1 << 20).expect("a test picture fits");
        for (y, row) in rows.iter().enumerate() {
            for (x, cell) in row.chars().enumerate() {
                bitmap.set(x as u32, y as u32, u32::from(cell == '#'));
            }
        }
        bitmap
    }

    /// The exact inverse of [`decode_arithmetic`], through the encoder Annex
    /// H.2 pins.
    ///
    /// Contexts come off the *source* rather than off a partially rebuilt
    /// bitmap, which is the same thing: every template reads only pixels
    /// above the current row or left of it on it, so by the time a decoder
    /// forms a context it holds exactly these values.
    /// Encodes a symbol dictionary segment's data part (7.4.2 and 6.5), the
    /// arithmetic variant, exporting every new symbol.
    ///
    /// The mirror of [`symbol_dictionary`], written from the clause: height
    /// classes in ascending order, widths accumulating inside each, OOB to end
    /// a class, and 6.5.10's alternating export runs. One coder and one
    /// generic context set across the whole dictionary, which is the thing the
    /// round trip is really checking.
    fn symbol_dictionary_data(classes: &[&[&[&str]]], template: u8) -> Vec<u8> {
        let count: usize = classes.iter().map(|class| class.len()).sum();
        symbol_dictionary_with_exports(
            classes,
            template,
            &[Some(0), Some(count as i32)],
            count as u32,
        )
    }

    /// The same, with 6.5.10's export runs and the promised count given
    /// explicitly, so a test can select across imported symbols or promise a
    /// count the data does not keep.
    fn symbol_dictionary_with_exports(
        classes: &[&[&[&str]]],
        template: u8,
        runs: &[Option<i32>],
        num_ex: u32,
    ) -> Vec<u8> {
        let at = NOMINAL_AT[template as usize];
        let count: usize = classes.iter().map(|class| class.len()).sum();

        let mut data = Vec::new();
        // 7.4.2.1.1: arithmetic, no refinement, this template.
        data.extend_from_slice(&(u16::from(template) << 10).to_be_bytes());
        for (dx, dy) in at.iter().take(if template == 0 { 4 } else { 1 }) {
            data.push(*dx as u8);
            data.push(*dy as u8);
        }
        data.extend_from_slice(&num_ex.to_be_bytes()); // SDNUMEXSYMS
        data.extend_from_slice(&(count as u32).to_be_bytes()); // SDNUMNEWSYMS

        // The decoder keeps one `MqContexts` array per procedure; the encoder
        // has a single array, so the procedures are laid out end to end in it
        // and each is given a base. Context states are per index either way,
        // and the coder's own registers are shared either way, which is what
        // makes the two arrangements the same stream.
        let generic_len = 1usize << template_bits(template);
        let mut encoder = MqEncoder::new(generic_len + INT_CONTEXTS * 3);
        let mut height = 0i64;
        let mut prevs = [1usize; 3]; // IADH, IADW, IAEX.
        let iadh = generic_len;
        let iadw = iadh + INT_CONTEXTS;
        let iaex = iadw + INT_CONTEXTS;

        for class in classes {
            let class_height = class
                .first()
                .map(|rows| rows.len() as i64)
                .unwrap_or_default();
            encode_int_at(
                &mut encoder,
                iadh,
                &mut prevs[0],
                Some((class_height - height) as i32),
            );
            height = class_height;

            let mut width = 0i64;
            for rows in *class {
                let symbol = bitmap_from(rows);
                encode_int_at(
                    &mut encoder,
                    iadw,
                    &mut prevs[1],
                    Some((i64::from(symbol.width) - width) as i32),
                );
                width = i64::from(symbol.width);
                for y in 0..symbol.height {
                    for x in 0..symbol.width {
                        let cx = context(&symbol, template, &at, x as i32, y as i32);
                        encoder.encode_at(cx, symbol.get(x as i32, y as i32) as u8);
                    }
                }
            }
            // OOB ends the height class.
            encode_int_at(&mut encoder, iadw, &mut prevs[1], None);
        }

        // 6.5.10: alternating runs, the first of them not exported.
        for run in runs {
            encode_int_at(&mut encoder, iaex, &mut prevs[2], *run);
        }

        data.extend(encoder.flush());
        data
    }

    /// The encoder's side of 6.3, written the way [`crate::jbig2_generic_encode`]
    /// is: contexts come off the finished target rather than off a half-built
    /// one.
    ///
    /// That is the same thing here because every *destination-layer* position
    /// either template names — `REFINE_0_HERE`, `REFINE_1_HERE` and
    /// `NOMINAL_REFINE_AT[0]` — is causal, so a decoder holds exactly these
    /// values by the time it forms the context. The reference layer is fully
    /// known to both sides from the start.
    fn encode_refinement(
        encoder: &mut MqEncoder,
        base: usize,
        template: &RefineTemplate<'_>,
        reference: &Bitmap,
        (dx, dy): (i32, i32),
        source: &Bitmap,
    ) {
        for y in 0..source.height {
            for x in 0..source.width {
                let cx =
                    refinement_context(source, reference, dx, dy, template, x as i32, y as i32);
                encoder.encode_at(base + cx, source.get(x as i32, y as i32) as u8);
            }
        }
    }

    /// **6.4.11's** reference offset, written from the clause rather than
    /// called out of the decoder.
    ///
    /// It was 6.5.8.2.2's as well until `safedocs/0000337.pdf` said otherwise;
    /// the dictionary encoders below now place a refined symbol at its coded
    /// offset, and this stays for the text region's road.
    ///
    /// [`refinement_offset`] is what is under test; an encoder that called it
    /// would move with it under injection and the round trip would prove that
    /// two copies of one mistake agree. This is the same shape of separation
    /// [`INT_RANGES`] keeps from [`decode_int`], and it is what makes the
    /// fixture below tell three arithmetics apart.
    fn split_offset(target: u32, reference: u32, coded: i32) -> i32 {
        let difference = i64::from(target) - i64::from(reference);
        // Floor division: -1 halves to -1, not to 0.
        let half = if difference >= 0 {
            difference / 2
        } else {
            -((-difference + 1) / 2)
        };
        (half + i64::from(coded)) as i32
    }

    /// One new symbol of a refining dictionary, for
    /// [`symbol_dictionary_refining`].
    struct Refined<'a> {
        /// Which symbol of the pool it refines — imported symbols first.
        id: u32,
        /// 6.5.8.2.2's `RDX` and `RDY`, coded through IARDX and IARDY.
        rdx: i32,
        rdy: i32,
        /// The picture the refinement decodes to. Its width and height are
        /// the height class's, **not** the reference's: 6.5.8.2.2 has no
        /// `RDW` or `RDH`, so a symbol that is not its reference's size is
        /// spelled by the class rather than by a delta.
        rows: &'a [&'a str],
    }

    /// Encodes an **arithmetic refining** symbol dictionary (7.4.2.1 with
    /// `SDREFAGG` set), every new symbol of which is one instance of 6.5.8.2.2.
    ///
    /// The mirror of the `refagg` arm of [`symbol_dictionary`]. Each symbol is
    /// given its own height class, because on this road the class is what
    /// carries the symbol's size, and a size that differs from the reference's
    /// is the whole point of the fixture that uses this.
    ///
    /// One `MqEncoder` array with a base per procedure, as
    /// [`symbol_dictionary_with_exports`] lays one out — and **one refinement
    /// base for the whole dictionary**, which is 6.5.8.1's rule and the reason
    /// more than one refined symbol is worth coding here.
    fn symbol_dictionary_refining(imported: &[Bitmap], symbols: &[Refined<'_>]) -> Vec<u8> {
        let num_new = symbols.len();
        let mut data = Vec::new();
        // 7.4.2.1.1: arithmetic, SDREFAGG, generic template 0, refinement
        // template 0.
        data.extend_from_slice(&0x0002u16.to_be_bytes());
        // 7.4.2.1.2's generic AT pairs are read on the arithmetic road whether
        // or not a generic region is ever coded, so they are here even though
        // every symbol below is refined.
        for (dx, dy) in NOMINAL_AT[0] {
            data.push(dx as u8);
            data.push(dy as u8);
        }
        // 7.4.2.1.3's refinement pair, present because SDREFAGG is set and
        // SDRTEMPLATE is zero.
        for (dx, dy) in NOMINAL_REFINE_AT {
            data.push(dx as u8);
            data.push(dy as u8);
        }
        data.extend_from_slice(&(num_new as u32).to_be_bytes()); // SDNUMEXSYMS
        data.extend_from_slice(&(num_new as u32).to_be_bytes()); // SDNUMNEWSYMS

        // 6.5.8.2.3: as wide as the whole dictionary needs, imported included.
        let code_len = symbol_code_length(imported.len() + num_new);
        let template = refine_template(0, NOMINAL_REFINE_AT);
        let (iadh, iadw, iaai, iardx, iardy, iaex) = (
            0,
            INT_CONTEXTS,
            INT_CONTEXTS * 2,
            INT_CONTEXTS * 3,
            INT_CONTEXTS * 4,
            INT_CONTEXTS * 5,
        );
        let iaid = INT_CONTEXTS * 6;
        let refine = iaid + iaid_contexts(code_len);
        let mut encoder = MqEncoder::new(refine + (1usize << template.bits()));
        let mut prevs = [1usize; 6];

        let mut pool: Vec<Bitmap> = imported.to_vec();
        let mut height = 0i64;
        for symbol in symbols {
            let target = bitmap_from(symbol.rows);
            let delta = i64::from(target.height) - height;
            encode_int_at(&mut encoder, iadh, &mut prevs[0], Some(delta as i32));
            height = i64::from(target.height);
            // A class of one, so the first width delta is the whole width.
            encode_int_at(&mut encoder, iadw, &mut prevs[1], Some(target.width as i32));
            // 6.5.8.2: one instance, which is 6.5.8.2.2's plain refinement.
            encode_int_at(&mut encoder, iaai, &mut prevs[2], Some(1));
            let mut prev = 1usize;
            for bit in (0..code_len).rev() {
                let d = ((symbol.id >> bit) & 1) as u8;
                encoder.encode_at(iaid + prev, d);
                prev = (prev << 1) | usize::from(d);
            }
            encode_int_at(&mut encoder, iardx, &mut prevs[3], Some(symbol.rdx));
            encode_int_at(&mut encoder, iardy, &mut prevs[4], Some(symbol.rdy));

            let reference = pool.get(symbol.id as usize).expect("the reference exists");
            // 6.5.8.2.2: the coded offset is the whole of it, unlike 6.4.11's.
            let (dx, dy) = (symbol.rdx, symbol.rdy);
            encode_refinement(
                &mut encoder,
                refine,
                &template,
                reference,
                (dx, dy),
                &target,
            );
            // OOB ends the height class.
            encode_int_at(&mut encoder, iadw, &mut prevs[1], None);
            pool.push(target);
        }

        // 6.5.10: skip the imported symbols, export every new one.
        encode_int_at(
            &mut encoder,
            iaex,
            &mut prevs[5],
            Some(imported.len() as i32),
        );
        encode_int_at(&mut encoder, iaex, &mut prevs[5], Some(num_new as i32));

        data.extend(encoder.flush());
        data
    }

    /// A segment built in memory rather than parsed out of a stream, for the
    /// dictionary tests that call [`symbol_dictionary`] directly.
    pub(super) fn dictionary_segment<'a>(
        number: u32,
        referred: &[u32],
        data: &'a [u8],
    ) -> Segment<'a> {
        Segment {
            number,
            kind: kind::SYMBOL_DICTIONARY,
            referred: referred.to_vec(),
            page: 1,
            data,
            unknown_length: false,
        }
    }

    /// A six-by-six letter with ink on both edges of neither axis, so a
    /// reference read one column out is a different picture on every row.
    #[rustfmt::skip]
    const REFERENCE_LETTER: [&str; 6] = [
        "####..",
        "#...#.",
        "#...#.",
        "####..",
        "#..#..",
        "#...#.",
    ];

    /// [`REFERENCE_LETTER`] moved one column right inside an eight-wide frame:
    /// the picture 6.5.8.2.2's offset predicts exactly when the size
    /// difference is split before `RDX` is added.
    #[rustfmt::skip]
    const WIDER_BY_TWO: [&str; 6] = [
        ".####...",
        ".#...#..",
        ".#...#..",
        ".####...",
        ".#..#...",
        ".#...#..",
    ];

    /// [`REFERENCE_LETTER`] with its first column cut away and a blank row
    /// under it: five wide against a six-wide reference, so the size
    /// difference is **odd and negative** and the two ways of halving it —
    /// `div_euclid(2)` and `/2` — disagree.
    #[rustfmt::skip]
    const NARROWER_BY_ONE: [&str; 7] = [
        "###..",
        "...#.",
        "...#.",
        "###..",
        "..#..",
        "...#.",
        ".....",
    ];

    /// **6.5.8.2.2's reference offset is `RDX` and `RDY`, and this fixture
    /// used to say otherwise.**
    ///
    /// Two readings of the clause were live: the one [`refinement_offset`]
    /// implements for 6.4.11 — *split the size difference, then add `RDX`* —
    /// and `RDX` alone. They coincide whenever the refined symbol is its
    /// reference's size, which is true of Annex H's refining dictionary and of
    /// every pdf.js file that reaches this road, so nothing in the tree could
    /// tell them apart and this fixture was built to.
    ///
    /// It was built under the wrong one. The encoder above and the decoder
    /// share a reading by construction, so a round trip can prove a reading is
    /// *load-bearing* and never that it is T.88's, and the old comment here
    /// said exactly that and then let the fixture stand as the pin anyway.
    ///
    /// **What settled it is a document.** `safedocs/0000337.pdf` is 46 pages of
    /// real OCR whose first refined symbol is 13 by 22 against a 10 by 23
    /// reference. Under the centred reading it came out one column over, the
    /// dictionary lost step inside its first height class, and every page of
    /// the file refused — presenting as an out-of-range width, an impossible
    /// refinement size, a symbol index past the pool, more symbols than
    /// declared and an aggregate instance count over the cap, five names for
    /// one displacement. Under `RDX` alone all 46 decode.
    ///
    /// So what this test is *for* has changed with it. It is no longer the
    /// adjudicator; it is the guard that keeps 6.4.11's arithmetic from
    /// leaking back into 6.5.8.2.2, and it can do that because `RDX` and `RDY`
    /// are both zero here while the sizes differ — one symbol eight wide
    /// against a six-wide reference, one five wide. Under the centred reading
    /// the references would sit at +1 and −1; under a truncating `/2` at +1
    /// and 0. Three arithmetics, three reference positions, and the one this
    /// asserts is the one a real encoder emits.
    ///
    /// **The assertion is the picture and it has to be.** A refinement whose
    /// reference sits one column out desynchronises the MQ decoder within a
    /// row or two and everything after it is noise, which is the symptom
    /// `docs/design/jbig2-symbol-text.md` records three separate defects
    /// producing. A count, a size or a warning would not distinguish them.
    ///
    /// Two refined symbols in a row rather than one, because 6.5.8.1's shared
    /// refinement states have nothing to carry across a dictionary that
    /// refines once.
    #[test]
    fn a_refined_symbol_that_is_not_its_reference_s_size_pins_6_5_8_2_2() {
        let class: [&[&str]; 1] = [&REFERENCE_LETTER];
        let classes: [&[&[&str]]; 1] = [&class];
        let base = symbol_dictionary_data(&classes, 0);
        let imported = symbol_dictionary(
            &dictionary_segment(1, &[], &base),
            &[],
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut Vec::new(),
        )
        .expect("the reference dictionary decodes");
        assert_eq!(bitmap_rows(&imported[0]), REFERENCE_LETTER);

        let refining = symbol_dictionary_refining(
            &imported,
            &[
                Refined {
                    id: 0,
                    rdx: 0,
                    rdy: 0,
                    rows: &WIDER_BY_TWO,
                },
                Refined {
                    id: 0,
                    rdx: 0,
                    rdy: 0,
                    rows: &NARROWER_BY_ONE,
                },
            ],
        );
        let mut warnings = Vec::new();
        let exported = symbol_dictionary(
            &dictionary_segment(2, &[1], &refining),
            &imported,
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut warnings,
        )
        .expect("the refining dictionary decodes");

        assert_eq!(exported.len(), 2, "both new symbols, and neither import");
        assert_eq!(bitmap_rows(&exported[0]), WIDER_BY_TWO);
        assert_eq!(bitmap_rows(&exported[1]), NARROWER_BY_ONE);
        assert!(warnings.is_empty(), "the dictionary warned: {warnings:?}");
    }

    /// One symbol instance for [`text_region_segment`].
    struct Instance {
        /// Which exported symbol, by index.
        id: u32,
        /// The gap from the previous instance's far edge, or `None` for the
        /// first in a strip — which takes 6.4.5's `FIRSTS` delta instead.
        gap: Option<i32>,
        /// The coordinate within the strip, ignored when there is one strip.
        t: i32,
    }

    /// A text region segment (7.4.3) over an arithmetic coder, laid out the way
    /// [`symbol_dictionary_with_exports`] lays a dictionary out: one context
    /// array with a base per procedure, which is the same stream the decoder's
    /// array-per-procedure reads.
    ///
    /// `strips` is `SBSTRIPS`, and each strip is `(first_s_delta, instances)`.
    fn text_region_segment(
        width: u32,
        height: u32,
        corner: u8,
        strips: u32,
        symbols: usize,
        strip_t: &[i32],
        strip_rows: &[(i32, Vec<Instance>)],
    ) -> Vec<u8> {
        let log_strips = strips.trailing_zeros();
        let instances: u32 = strip_rows.iter().map(|(_, run)| run.len() as u32).sum();

        let mut data = Vec::new();
        // 7.4.1: the region segment information field.
        data.extend_from_slice(&width.to_be_bytes());
        data.extend_from_slice(&height.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes()); // x
        data.extend_from_slice(&0u32.to_be_bytes()); // y
        data.push(0); // external combination operator: OR
                      // 7.4.3.1.1: arithmetic, no refinement, no transposition, OR, and no
                      // SBDSOFFSET — every knob this milestone does not implement is off, and
                      // the ones it does are exercised by the fixtures rather than defaulted.
        let flags = ((log_strips as u16) << 2) | (u16::from(corner) << 4);
        data.extend_from_slice(&flags.to_be_bytes());
        data.extend_from_slice(&instances.to_be_bytes());

        let code_len = symbol_code_length(symbols);
        let id_len = iaid_contexts(code_len);
        let mut encoder = MqEncoder::new(INT_CONTEXTS * 4 + id_len);
        let (iadt, iafs, iads, iait) = (0, INT_CONTEXTS, INT_CONTEXTS * 2, INT_CONTEXTS * 3);
        let iaid = INT_CONTEXTS * 4;
        let mut prevs = [1usize; 4];

        // 6.4.5 step 1: the initial strip coordinate, negated by the decoder.
        encode_int_at(&mut encoder, iadt, &mut prevs[0], Some(0));
        for (index, (first_s, run)) in strip_rows.iter().enumerate() {
            let delta = strip_t.get(index).copied().unwrap_or(0);
            encode_int_at(&mut encoder, iadt, &mut prevs[0], Some(delta));
            encode_int_at(&mut encoder, iafs, &mut prevs[1], Some(*first_s));
            for instance in run {
                if let Some(gap) = instance.gap {
                    encode_int_at(&mut encoder, iads, &mut prevs[2], Some(gap));
                }
                if strips > 1 {
                    encode_int_at(&mut encoder, iait, &mut prevs[3], Some(instance.t));
                }
                // A.3: the symbol code is a fixed-width tree walk rather than
                // one of Annex A's integer procedures.
                let mut prev = 1usize;
                for bit in (0..code_len).rev() {
                    let d = ((instance.id >> bit) & 1) as u8;
                    encoder.encode_at(iaid + prev, d);
                    prev = (prev << 1) | usize::from(d);
                }
            }
            // OOB ends the strip.
            encode_int_at(&mut encoder, iads, &mut prevs[2], None);
        }

        data.extend(encoder.flush());
        data
    }

    /// **Milestone 4.** A text region places the symbols a dictionary exported,
    /// at the coordinates 6.4.5 computes, across two strips.
    ///
    /// The fixture is a round trip against an encoder written from the same
    /// clause, so what it proves is that the *plumbing* holds: the strip
    /// coordinate accumulating, the out-of-band value ending a strip rather
    /// than the region, the gap being measured from the previous symbol's far
    /// edge rather than its origin, the symbol code being as wide as the count
    /// needs, and the region landing where its segment says. It cannot prove
    /// the placement convention itself — both sides share one reading of the
    /// clause. The placements T.88 Annex H.1 prints can, and
    /// `tests/jbig2_annex_h.rs` holds the encoder to them.
    #[test]
    fn a_text_region_places_its_symbols_where_6_4_5_computes() {
        // Two symbols, two and three wide, both two high.
        let dictionary = symbol_dictionary_data(&[&[&["##", "##"], &["###", "###"]]], 0);
        let region = text_region_segment(
            12,
            6,
            corner::TOPLEFT,
            1,
            2,
            &[0, 3],
            &[
                (
                    0,
                    vec![
                        Instance {
                            id: 0,
                            gap: None,
                            t: 0,
                        },
                        // The first symbol is two wide, so the running
                        // coordinate stands at 1 and a gap of 3 puts this one
                        // at 4 — which is what "from the far edge" means.
                        Instance {
                            id: 1,
                            gap: Some(3),
                            t: 0,
                        },
                    ],
                ),
                (
                    1,
                    vec![Instance {
                        id: 0,
                        gap: None,
                        t: 0,
                    }],
                ),
            ],
        );

        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(12, 6, 0));
        stream.extend(header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary));
        stream.extend(header_referring(
            2,
            kind::IMMEDIATE_TEXT_REGION,
            1,
            &[1],
            &region,
        ));

        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 12,
            height: 6,
            work_ceiling: None,
        };
        let bits = decode(&stream, &params, 1 << 20, &mut warnings)
            .expect("an arithmetic text region is decoded");
        assert_eq!(
            picture(&bits, 12, 6),
            [
                "##..###.....",
                "##..###.....",
                "............",
                ".##.........",
                ".##.........",
                "............",
            ],
            "warnings: {warnings:?}"
        );
    }

    /// A text region whose dictionary refused is refused **whole**, by name.
    ///
    /// 7.4.3 numbers a region's symbols across the concatenation of every
    /// dictionary it refers to, so a missing one does not cost its own symbols
    /// — it renumbers all of them, and every instance after the gap draws the
    /// wrong symbol at the right place. A decoder that carried on would produce
    /// a page that looks like text and says something else.
    ///
    /// **T.88 Annex H.1's page 2 is exactly this case** where the segments of
    /// page 0 are not given with it: its arithmetic text region (segment 10)
    /// refers to segments 0 and 9, and segment 0 is the dictionary the annex's
    /// first two pages share.
    #[test]
    fn a_text_region_whose_dictionary_refused_is_refused_by_name() {
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let bits = decode(&ANNEX_H[PAGE_2], &params, 1 << 20, &mut warnings)
            .expect("the page's generic region still decodes");

        assert!(
            warnings.contains(&Warning::Jbig2VariantSkipped),
            "the text region refers to a dictionary that is not here and must say so: \
             {warnings:?}"
        );
        // And it drew nothing: the text region sits in the page's top rows,
        // above the generic region this build does decode.
        let page = picture(&bits, 64, 56);
        assert!(
            page[0..11].iter().all(|row| !row.contains('#')),
            "a refused text region put ink on the page"
        );
    }

    /// [`encode_int`] against a context array that begins at `base`.
    fn encode_int_at(encoder: &mut MqEncoder, base: usize, prev: &mut usize, value: Option<i32>) {
        *prev = 1;
        let bit = |encoder: &mut MqEncoder, prev: &mut usize, d: u8| {
            encoder.encode_at(base + *prev, d);
            *prev = if *prev < 256 {
                (*prev << 1) | usize::from(d)
            } else {
                (((*prev << 1) | usize::from(d)) & 511) | 256
            };
        };
        let (sign, magnitude) = match value {
            None => (1u8, 0i64),
            Some(v) => (u8::from(v < 0), i64::from(v).abs()),
        };
        bit(encoder, prev, sign);
        let which = INT_RANGES
            .iter()
            .rposition(|(first, _, _)| magnitude >= *first)
            .unwrap_or(0);
        for _ in 0..which {
            bit(encoder, prev, 1);
        }
        if which < INT_RANGES.len() - 1 {
            bit(encoder, prev, 0);
        }
        let (_, width, offset) = INT_RANGES[which];
        let field = magnitude - offset;
        for index in (0..width).rev() {
            bit(encoder, prev, ((field >> index) & 1) as u8);
        }
    }

    /// **A symbol dictionary decodes back the symbols it was built from**,
    /// pixel for pixel, across several height classes.
    ///
    /// Clause 6.5's shape is two nested accumulations — heights across classes,
    /// widths inside one — ended by an out-of-band value, and every symbol
    /// after the first is decoded from adaptive state the ones before it left
    /// behind (6.5.8.1). So the interesting failures are all *downstream*: a
    /// build that restarts the contexts per symbol, or loses the width
    /// accumulator, or reads OOB as a width, decodes symbol one correctly and
    /// then noise. Three classes with several symbols each is the smallest
    /// fixture where all three of those show.
    ///
    /// The symbols are asymmetric on both axes on purpose: a transposed
    /// width and height, or a row and column swapped in the context, survives
    /// any square fixture.
    #[test]
    fn a_symbol_dictionary_round_trips_its_symbols() {
        let short: [&[&str]; 2] = [&["#..#", ".##.", "#..#"], &["####", "#...", "#..#"]];
        let tall: [&[&str]; 3] = [
            &["#.", "##", "#.", "..", "#."],
            &["#####", ".#...", ".#...", ".#...", "..###"],
            &["#", "#", "#", "#", "."],
        ];
        let taller: [&[&str]; 1] = [&[
            "#..#..#", "......#", "#######", ".#...#.", "#.....#", "##...##", "....#..",
        ]];
        let classes: [&[&[&str]]; 3] = [&short, &tall, &taller];

        for template in 0..4u8 {
            let data = symbol_dictionary_data(&classes, template);
            let segment = Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::SYMBOL_DICTIONARY,
                page: 1,
                data: &data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            let exported = symbol_dictionary(
                &segment,
                &[],
                &[],
                None,
                &mut None,
                &mut test_page(1 << 20),
                &mut warnings,
            )
            .unwrap_or_else(|| panic!("template {template} did not decode: {warnings:?}"));

            let expected: Vec<&[&str]> = classes.iter().flat_map(|c| c.iter().copied()).collect();
            assert_eq!(exported.len(), expected.len(), "template {template}");
            for (index, rows) in expected.iter().enumerate() {
                let want = bitmap_from(rows);
                let got = &exported[index];
                assert_eq!(
                    (got.width, got.height),
                    (want.width, want.height),
                    "template {template}, symbol {index}: dimensions"
                );
                for y in 0..want.height {
                    for x in 0..want.width {
                        assert_eq!(
                            got.get(x as i32, y as i32),
                            want.get(x as i32, y as i32),
                            "template {template}, symbol {index}, pixel ({x}, {y})"
                        );
                    }
                }
            }
        }
    }

    /// **A dictionary exports what 6.5.10's runs select, out of its imported
    /// symbols as well as its new ones.**
    ///
    /// The export flags run over the imported symbols *followed by* the new
    /// ones, so a dictionary can re-export what it was given, drop what it
    /// decoded, or interleave the two — and a text region numbers its symbols
    /// across whatever comes out. A build that exported only the new symbols
    /// passes every single-dictionary fixture and then puts the wrong glyph on
    /// every page of a document whose dictionaries chain.
    #[test]
    fn export_runs_select_across_imported_and_new_symbols() {
        let new_symbols: [&[&str]; 2] = [&["##", ".#"], &["#.", "##"]];
        let classes: [&[&[&str]]; 1] = [&new_symbols];
        let imported = [bitmap_from(&["#"]), bitmap_from(&[".."])];

        // Skip one, take two, skip one: the second imported symbol and the
        // first new one.
        let runs = [Some(1), Some(2), Some(1)];
        let data = symbol_dictionary_with_exports(&classes, 0, &runs, 2);

        let segment = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::SYMBOL_DICTIONARY,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        let exported = symbol_dictionary(
            &segment,
            &imported,
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut warnings,
        )
        .unwrap_or_else(|| panic!("it did not decode: {warnings:?}"));

        assert_eq!(exported.len(), 2, "two symbols were selected");
        assert_eq!(
            (exported[0].width, exported[0].height),
            (2, 1),
            "the first export is the second *imported* symbol, not a new one"
        );
        assert_eq!(
            (exported[1].width, exported[1].height),
            (2, 2),
            "the second export is the first new symbol"
        );
    }

    /// **A retained context of the wrong shape is refused, not quietly
    /// dropped.**
    ///
    /// 7.4.2 lets a dictionary start from the adaptive state another left
    /// behind, and the array is indexed by a template's pixel neighbourhood --
    /// 65 536 states at template 0, 8 192 at template 1, 1 024 at 2 and 3. So
    /// a consumer at one template and a retainer at another have nothing to
    /// hand over.
    ///
    /// The tempting reading is to notice the mismatch and start fresh, which
    /// costs nothing and produces a picture. It is the wrong one twice over:
    /// the encoder made its decisions against *some* model and the initial
    /// state is not it, so the symbols come out wrong; and a decoder that
    /// degrades silently here leaves no record (ruling 10). Refused by name.
    ///
    /// This was a row reading zero in both columns of the counted table --
    /// removing the check broke no test -- which is what that table is for.
    #[test]
    fn a_retained_context_of_the_wrong_shape_is_refused_by_name() {
        // Template 1: 8 192 contexts, and one AT pair rather than four.
        let mut data = Vec::new();
        data.extend_from_slice(&(0x0100u16 | (1 << 10)).to_be_bytes());
        data.extend_from_slice(&[2, -1i8 as u8]);
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(&1u32.to_be_bytes());
        let segment = dictionary_segment(2, &[1], &data);

        // A template 0 dictionary's contexts: sixteen bits, not thirteen.
        let kept = RetainedContexts {
            generic: MqContexts::new(1 << template_bits(0)),
            refine: MqContexts::new(refine_states(0)),
        };
        let mut warnings = Vec::new();
        assert!(symbol_dictionary(
            &segment,
            &[],
            &[],
            Some(&kept),
            &mut None,
            &mut test_page(1 << 20),
            &mut warnings
        )
        .is_none());
        assert_eq!(warnings, vec![Jbig2Refusal::RetainedContextMismatch]);

        // The same dictionary against a context of its own shape gets past
        // this check, so the refusal above is the shape and not the road.
        let matching = RetainedContexts {
            generic: MqContexts::new(1 << template_bits(1)),
            refine: MqContexts::new(refine_states(0)),
        };
        let mut warnings = Vec::new();
        let _ = symbol_dictionary(
            &segment,
            &[],
            &[],
            Some(&matching),
            &mut None,
            &mut test_page(1 << 20),
            &mut warnings,
        );
        assert!(
            !warnings.contains(&Jbig2Refusal::RetainedContextMismatch),
            "{warnings:?}"
        );
    }

    /// **A dictionary whose reference does not resolve refuses by its own
    /// name**, rather than as a segment this build does not decode.
    ///
    /// `Jbig2SegmentSkipped` means a segment this build does not decode;
    /// `Jbig2VariantSkipped` means a reference that does not resolve, in a
    /// segment it does. Folding the two together would make a broken
    /// reference look like a capability nobody built.
    #[test]
    fn the_variants_this_build_does_not_decode_refuse_by_their_own_name() {
        // Both rows are a reference that does not resolve. Every coding
        // variant of the symbol lineage decodes: SDHUFF, SDREFAGG, both
        // refinement templates, SDHUFF together with SDREFAGG, clause 7.4.13's
        // custom tables and 7.4.2's retained bitmap-coding contexts. So
        // `0x0100` refuses here because this segment refers to nothing that
        // retained a context, and `0x000D` because it refers to no Tables
        // segment while 7.4.2.1.6 hands them out by position -- one short
        // renumbers every selector after the gap.
        for (flags, expected) in [
            (0x0100u16, Jbig2Refusal::RetainedContextMissing),
            (0x000D, Jbig2Refusal::CustomTableMissing),
        ] {
            let mut data = Vec::new();
            data.extend_from_slice(&flags.to_be_bytes());
            data.extend_from_slice(&[0; 8]); // AT, template 0.
            data.extend_from_slice(&1u32.to_be_bytes());
            data.extend_from_slice(&1u32.to_be_bytes());
            let segment = Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::SYMBOL_DICTIONARY,
                page: 1,
                data: &data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            assert!(
                symbol_dictionary(
                    &segment,
                    &[],
                    &[],
                    None,
                    &mut None,
                    &mut test_page(1 << 20),
                    &mut warnings
                )
                .is_none(),
                "flags {flags:#06x} decoded"
            );
            assert_eq!(
                warnings,
                vec![expected],
                "flags {flags:#06x} refused under the wrong name"
            );
            assert_eq!(
                expected.warning(),
                Warning::Jbig2VariantSkipped,
                "flags {flags:#06x} reports the wrong warning outwardly"
            );
        }
    }

    /// **`SDHUFFBMSIZE` and `SDHUFFAGGINST` have no value this build does not
    /// read.** 7.4.2.1.1 gives each one bit: 0 is Table B.1 and 1 the next
    /// custom table the dictionary refers to. So a set bit takes the custom
    /// road, and a dictionary that refers to no Tables segment is refused for
    /// the missing table, by that name, and for nothing about the selector.
    #[test]
    fn the_size_and_instance_selectors_take_a_custom_table_and_refuse_only_its_absence() {
        // SDHUFF with SDHUFFBMSIZE (bit 6), then with SDHUFFAGGINST (bit 7);
        // the height and width selectors stay on B.4 and B.2.
        for flags in [0x0041u16, 0x0081] {
            let mut data = Vec::new();
            data.extend_from_slice(&flags.to_be_bytes());
            data.extend_from_slice(&1u32.to_be_bytes());
            data.extend_from_slice(&1u32.to_be_bytes());
            let segment = Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::SYMBOL_DICTIONARY,
                page: 1,
                data: &data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            assert!(
                symbol_dictionary(
                    &segment,
                    &[],
                    &[],
                    None,
                    &mut None,
                    &mut test_page(1 << 20),
                    &mut warnings
                )
                .is_none(),
                "flags {flags:#06x} decoded without the table it asks for"
            );
            assert_eq!(
                warnings,
                vec![Jbig2Refusal::CustomTableMissing],
                "flags {flags:#06x} refused under the wrong name"
            );
        }
    }

    /// **A dictionary promising more symbols than it holds is refused**, not
    /// truncated.
    ///
    /// `SDNUMEXSYMS` is what a text region indexes against, so a dictionary
    /// that comes up short would silently renumber every symbol after the gap.
    #[test]
    fn a_dictionary_that_does_not_keep_its_promised_count_is_refused() {
        let new_symbols: [&[&str]; 1] = [&["#"]];
        let classes: [&[&[&str]]; 1] = [&new_symbols];
        // One symbol encoded, two exports promised.
        let data = symbol_dictionary_with_exports(&classes, 0, &[Some(0), Some(1)], 2);
        let segment = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::SYMBOL_DICTIONARY,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        assert!(symbol_dictionary(
            &segment,
            &[],
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut warnings
        )
        .is_none());
        assert!(
            warnings.contains(&Jbig2Refusal::ExportCountMismatch),
            "{warnings:?}"
        );
    }

    /// A symbol dictionary segment carrying nothing but a header.
    ///
    /// Template 1 rather than 0 so 7.4.2.1.2 asks for one AT pair instead of
    /// four, which is what makes the whole thing twelve bytes: two of flags,
    /// two of AT, and the two 32-bit counts the caps are read from.
    fn dictionary_header(num_ex: u32, num_new: u32) -> Vec<u8> {
        let mut data = Vec::new();
        // 7.4.2.1.1: arithmetic, no refinement, no retained context, template 1.
        data.extend_from_slice(&(1u16 << 10).to_be_bytes());
        data.extend_from_slice(&[2, -1i8 as u8]); // the nominal AT pair
        data.extend_from_slice(&num_ex.to_be_bytes());
        data.extend_from_slice(&num_new.to_be_bytes());
        data
    }

    /// **[`MAX_JBIG2_SYMBOLS`] fires, and it fires off the header.**
    ///
    /// The test `crates/tinker-pdf/tests/bounds_ledger.rs` names as proving
    /// this cap. `SDNUMNEWSYMS` and `SDNUMEXSYMS` are 32-bit fields at
    /// 7.4.2.1.4 and 7.4.2.1.5 and nothing behind them is read first, so a
    /// twelve-byte segment reaches the refusal — which is the point: the
    /// allocation the cap exists to prevent is one `Vec` per symbol, and a
    /// build that sized it from the count before checking would have asked for
    /// four billion of them here.
    ///
    /// Both fields are charged, not just the new one, because 6.5.10's export
    /// runs are counted against `SDNUMEXSYMS` and a dictionary may export more
    /// than it decoded — it re-exports what it imported.
    ///
    /// No clock. The assertion is the named warning.
    #[test]
    fn a_dictionary_declaring_more_symbols_than_the_cap_is_refused_by_name() {
        for (num_ex, num_new) in [
            (2, MAX_JBIG2_SYMBOLS + 1),
            (MAX_JBIG2_SYMBOLS + 1, 2),
            (u32::MAX, u32::MAX),
        ] {
            let data = dictionary_header(num_ex, num_new);
            assert_eq!(data.len(), 12, "the whole segment is twelve bytes");
            let segment = Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::SYMBOL_DICTIONARY,
                page: 1,
                data: &data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            assert!(
                symbol_dictionary(
                    &segment,
                    &[],
                    &[],
                    None,
                    &mut None,
                    &mut test_page(1 << 20),
                    &mut warnings
                )
                .is_none(),
                "{num_ex}/{num_new} was not refused"
            );
            assert!(
                warnings.contains(&Jbig2Refusal::SymbolCountCap),
                "{num_ex}/{num_new}: {warnings:?}"
            );
        }
    }

    /// **[`MAX_JBIG2_SYMBOL_PIXELS`] fires, before a bitmap is allocated.**
    ///
    /// The test `crates/tinker-pdf/tests/bounds_ledger.rs` names as proving
    /// this cap, and it is the interesting one of the three: the count caps
    /// read a field, and this one accumulates.
    ///
    /// The Huffman road (6.5.9) is where it is easiest to say so in bytes.
    /// Table B.4's last line carries a 32-bit range over a low of 76 and B.2's
    /// carries one over 75, so two Annex B codes state a height class 8 192
    /// tall holding one symbol 8 193 wide — 67 117 056 pixels, past the cap by
    /// eight thousand — in a segment small enough to read. **Nothing is
    /// allocated**: on this road the widths are collected first and the
    /// collective bitmap is read afterwards, so the charge lands before
    /// `Bitmap::new` is reached at all, which is what "a permit is what has
    /// been promised" means here.
    ///
    /// The symbol is well under [`MAX_JBIG2_SYMBOLS`] and each of its
    /// dimensions is well under `u32::MAX`, so what refuses it is this cap and
    /// not one of the two standing beside it. The pair one step below the cap
    /// proves the other direction.
    ///
    /// No clock. The assertion is the named warning.
    #[test]
    fn a_dictionary_past_the_symbol_pixel_cap_is_refused_before_it_allocates() {
        // A Huffman dictionary: DH over B.4, DW over B.2, no refinement, no
        // custom tables. 7.4.2.1.2's AT pair does not exist on this road.
        let dictionary = |height: i32, width: i32| {
            let mut data = Vec::new();
            data.extend_from_slice(&1u16.to_be_bytes());
            data.extend_from_slice(&4u32.to_be_bytes()); // SDNUMEXSYMS
            data.extend_from_slice(&4u32.to_be_bytes()); // SDNUMNEWSYMS
            let mut writer = BitWriter::new();
            write_huff(&mut writer, &table_b4(), height);
            write_huff(&mut writer, &table_b2(), width);
            write_huff_oob(&mut writer, &table_b2());
            data.extend(writer.finish());
            data
        };
        let refused = |data: &[u8]| {
            let segment = Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::SYMBOL_DICTIONARY,
                page: 1,
                data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            let out = symbol_dictionary(
                &segment,
                &[],
                &[],
                None,
                &mut None,
                &mut test_page(1 << 20),
                &mut warnings,
            );
            (
                out.is_none() && warnings.contains(&Jbig2Refusal::SymbolPixelCap),
                warnings,
            )
        };

        // 8 192 x 8 193 is 67 117 056, which is 8 192 past the cap.
        let over = dictionary(8_192, 8_193);
        assert!(
            u64::from(8_192u32) * u64::from(8_193u32) > MAX_JBIG2_SYMBOL_PIXELS,
            "the fixture has to be over the cap to prove anything"
        );
        let (fired, warnings) = refused(&over);
        assert!(
            fired,
            "a symbol past the pixel cap was not refused: {warnings:?}"
        );

        // And one pixel column narrower is 67 108 864 exactly, which is the cap
        // and not past it — so the dictionary gets as far as reading a
        // collective bitmap that is not there, and refuses for that instead.
        let at = dictionary(8_192, 8_192);
        assert_eq!(
            u64::from(8_192u32) * u64::from(8_192u32),
            MAX_JBIG2_SYMBOL_PIXELS,
            "8 192 squared is the cap, which is what makes this the boundary"
        );
        let segment = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::SYMBOL_DICTIONARY,
            page: 1,
            data: &at,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        assert!(
            symbol_dictionary(
                &segment,
                &[],
                &[],
                None,
                &mut None,
                &mut test_page(1 << 20),
                &mut warnings
            )
            .is_none(),
            "a truncated collective bitmap is still not a dictionary"
        );
        assert!(
            !warnings
                .iter()
                .any(|r| r.warning() == Warning::Jbig2SymbolLimitHit),
            "exactly at the cap is admitted, and this warning says it was not: \
             {warnings:?}"
        );
    }

    /// **[`MAX_JBIG2_SYMBOL_PAGE_MULTIPLE`] fires, at the first symbol.**
    ///
    /// The test `crates/tinker-pdf/tests/bounds_ledger.rs` names as proving
    /// this cap, and it is the only one of the four that reads the *page*: the
    /// other three could be checked with no idea what the symbols were for.
    ///
    /// The Huffman road again, for the pixel budget's reason — two Annex B
    /// codes state a height class and a width, so the whole segment is small
    /// enough to read — and with the same property: on this road the widths of
    /// a class are collected before its collective bitmap is read, so the
    /// charge lands before `Bitmap::new` is reached and **nothing is
    /// allocated**.
    ///
    /// Both dimensions are exercised, and the two symbols are chosen so that
    /// **an area bound would admit both of them** — which is what makes this
    /// test say something about the per-dimension choice rather than only about
    /// the constant. Against a page of 8 by 8 the per-dimension allowance is 32
    /// each way and the area allowance would be 1 024; 512 by 1 and 1 by 512
    /// are 512 pixels each, so an area bound lets them through and this one
    /// does not. 67 108 864 pixels is far away in both cases, so the total
    /// budget is not what refuses them either — asserted, not assumed.
    ///
    /// **And the other direction**, which is the half that keeps this a bound
    /// rather than a refusal of the format: 32 by 8 is exactly four times the
    /// page's width and one times its height, so it is admitted, and the
    /// dictionary then goes on to refuse for the collective bitmap that is not
    /// there. The absence of `Jbig2SymbolLimitHit` is what says so.
    ///
    /// No clock. The assertion is the named warning — which matters more here
    /// than anywhere else in this file, because what this cap stops is a
    /// decode that spends its time rather than its memory: the seed
    /// `fuzz/corpus/jbig2/symbol-dictionary-spends-the-pixel-budget`, 105
    /// bytes whose first symbol is 69 pixels wide on a page one pixel wide.
    #[test]
    fn a_symbol_larger_than_its_page_is_refused_at_the_first_symbol() {
        // A Huffman dictionary: DH over B.4, DW over B.2, no refinement, no
        // custom tables — the shape the pixel-budget test above builds.
        let dictionary = |height: i32, width: i32| {
            let mut data = Vec::new();
            data.extend_from_slice(&1u16.to_be_bytes());
            data.extend_from_slice(&4u32.to_be_bytes()); // SDNUMEXSYMS
            data.extend_from_slice(&4u32.to_be_bytes()); // SDNUMNEWSYMS
            let mut writer = BitWriter::new();
            write_huff(&mut writer, &table_b4(), height);
            write_huff(&mut writer, &table_b2(), width);
            write_huff_oob(&mut writer, &table_b2());
            data.extend(writer.finish());
            data
        };
        let decode = |data: &[u8], page: u32| {
            let segment = Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::SYMBOL_DICTIONARY,
                page: 1,
                data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            let mut geometry = SymbolPage::new(
                page,
                page,
                1 << 20,
                Jbig2SymbolExtent::default(),
                Work::new(1 << 20),
            );
            let out = symbol_dictionary(
                &segment,
                &[],
                &[],
                None,
                &mut None,
                &mut geometry,
                &mut warnings,
            );
            (out, warnings, geometry.extent)
        };

        assert_eq!(
            MAX_JBIG2_SYMBOL_PAGE_MULTIPLE, 4,
            "the allowances written into this test are four times a side"
        );

        // Too wide, and too tall, against a page of 8 by 8 — and each of them
        // inside the area an area bound would have allowed.
        for (height, width) in [(1, 512), (512, 1)] {
            assert!(
                u64::from(width as u32) * u64::from(height as u32)
                    < 8 * 8 * u64::from(MAX_JBIG2_SYMBOL_PAGE_MULTIPLE)
                        * u64::from(MAX_JBIG2_SYMBOL_PAGE_MULTIPLE),
                "{width} by {height} is outside the area allowance too, so it                  would not tell a per-dimension bound from an area one"
            );
            let (out, warnings, extent) = decode(&dictionary(height, width), 8);
            assert!(
                out.is_none(),
                "{width} by {height} against a page of 8 by 8 decoded"
            );
            assert!(
                warnings.contains(&Jbig2Refusal::SymbolLargerThanPage),
                "{width} by {height}: {warnings:?}"
            );
            assert!(
                !warnings.contains(&Jbig2Refusal::SymbolPixelCap),
                "{width} by {height} is {} pixels, nowhere near the total \
                 budget, and the total budget is what refused it: {warnings:?}",
                u64::from(width as u32) * u64::from(height as u32)
            );
            // **At the first symbol**, which is the whole point: the fuzz seed
            // this cap closes spent 67 219 222 pixels across 546 symbols
            // before the total budget noticed.
            assert_eq!(
                extent.symbols, 1,
                "{width} by {height} was refused after more than one symbol"
            );
            // And outwardly it is the cap warning rather than a variant or a
            // truncation, because a caller acts on `Warning` and not on this.
            assert_eq!(
                Jbig2Refusal::SymbolLargerThanPage.warning(),
                Warning::Jbig2SymbolLimitHit,
                "the refusal reports the wrong warning outwardly"
            );
            assert!(
                !Jbig2Refusal::SymbolLargerThanPage.is_malformed(),
                "this is this build's number rather than the file's fault"
            );
        }

        // Four times the width and once the height is the allowance itself, so
        // it is admitted and the dictionary refuses for the collective bitmap
        // that is not there instead.
        let (out, warnings, extent) = decode(&dictionary(8, 32), 8);
        assert!(
            out.is_none(),
            "a truncated collective bitmap is still not a dictionary"
        );
        assert!(
            !warnings
                .iter()
                .any(|r| r.warning() == Warning::Jbig2SymbolLimitHit),
            "exactly at the allowance is admitted, and this warning says it \
             was not: {warnings:?}"
        );
        assert_eq!(
            (extent.widest, extent.tallest),
            (32, 8),
            "the symbol was measured before it was judged"
        );
    }

    /// **A text region that places nothing is blank, not broken.**
    ///
    /// The two halves of one condition, side by side, because they were one
    /// check and should not have been. `SBNUMINSTANCES` is a count like any
    /// other and zero is legal (6.4): the region is its own default pixel
    /// value over its own extent and 6.4.5's strip loop never runs. What is
    /// broken is instances with no symbols behind them, and that is the other
    /// row.
    ///
    /// `bitmap-symbol-empty.pdf` is the first row, and refusing it reported a
    /// whole page as undecodable over a region that had said it would draw
    /// nothing.
    #[test]
    fn a_text_region_with_no_symbols_refuses_only_if_it_places_one() {
        let region = |instances: u32| {
            let mut data = Vec::new();
            // 7.4.1: the region segment information field.
            data.extend_from_slice(&8u32.to_be_bytes()); // width
            data.extend_from_slice(&8u32.to_be_bytes()); // height
            data.extend_from_slice(&0u32.to_be_bytes()); // x
            data.extend_from_slice(&0u32.to_be_bytes()); // y
            data.push(0); // external combination operator: OR
                          // 7.4.3.1.1: arithmetic, one strip, TOPLEFT, OR, no offset.
            data.extend_from_slice(&0u16.to_be_bytes());
            data.extend_from_slice(&instances.to_be_bytes());
            // 6.4.5 step 1 still reads STRIPT off the coder, so there has to
            // be something for the decoder to read even when nothing is
            // placed. A zero byte is a valid MQ stream prefix.
            data.extend_from_slice(&[0u8; 4]);
            data
        };

        let data = region(0);
        let segment = Segment {
            number: 2,
            referred: Vec::new(),
            kind: kind::IMMEDIATE_TEXT_REGION,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        let (info, bitmap, _) = text_region(
            &segment,
            &[],
            &[],
            1 << 20,
            &mut Work::new(1 << 20),
            false,
            &mut warnings,
        )
        .unwrap_or_else(|| panic!("a region placing nothing refused: {warnings:?}"));
        assert_eq!((info.width, info.height), (8, 8));
        assert!(
            bitmap.bits.iter().all(|byte| *byte == 0),
            "a region that placed nothing is not blank"
        );
        assert!(warnings.is_empty(), "{warnings:?}");

        let data = region(1);
        let segment = Segment {
            number: 2,
            referred: Vec::new(),
            kind: kind::IMMEDIATE_TEXT_REGION,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        assert!(text_region(
            &segment,
            &[],
            &[],
            1 << 20,
            &mut Work::new(1 << 20),
            false,
            &mut warnings
        )
        .is_none());
        assert_eq!(warnings, vec![Jbig2Refusal::TextRegionWithoutSymbols]);
    }

    /// **[`MAX_JBIG2_TEXT_INSTANCES`] fires, and it fires off the header.**
    ///
    /// The test `crates/tinker-pdf/tests/bounds_ledger.rs` names as proving
    /// this cap. `SBNUMINSTANCES` is a 32-bit field at 7.4.3.1.4 and the check
    /// sits **before** 6.4.5's placement loop and before the region bitmap is
    /// made, so twenty-three bytes reach it: seventeen of region information,
    /// two of flags, four of count.
    ///
    /// It also sits before the empty-dictionary check below it, which is why
    /// this fixture can refer to no dictionary at all and still prove the cap
    /// rather than proving `Jbig2SegmentSkipped`.
    ///
    /// No clock. The assertion is the named warning.
    #[test]
    fn a_text_region_declaring_more_instances_than_the_cap_is_refused_by_name() {
        let region = |instances: u32| {
            let mut data = Vec::new();
            // 7.4.1: the region segment information field.
            data.extend_from_slice(&64u32.to_be_bytes()); // width
            data.extend_from_slice(&64u32.to_be_bytes()); // height
            data.extend_from_slice(&0u32.to_be_bytes()); // x
            data.extend_from_slice(&0u32.to_be_bytes()); // y
            data.push(0); // external combination operator: OR
                          // 7.4.3.1.1: arithmetic, one strip, TOPLEFT, OR, no offset.
            data.extend_from_slice(&0u16.to_be_bytes());
            data.extend_from_slice(&instances.to_be_bytes());
            data
        };

        for instances in [MAX_JBIG2_TEXT_INSTANCES + 1, u32::MAX] {
            let data = region(instances);
            assert_eq!(data.len(), 23, "the whole segment is twenty-three bytes");
            let segment = Segment {
                number: 2,
                referred: Vec::new(),
                kind: kind::IMMEDIATE_TEXT_REGION,
                page: 1,
                data: &data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            assert!(
                text_region(
                    &segment,
                    &[],
                    &[],
                    1 << 20,
                    &mut Work::new(1 << 20),
                    false,
                    &mut warnings
                )
                .is_none(),
                "{instances} was not refused"
            );
            assert!(
                warnings.contains(&Jbig2Refusal::TextInstanceCap),
                "{instances}: {warnings:?}"
            );
        }

        // And the cap itself is admitted to the check below it, so the
        // constant is the boundary rather than one under it: with no
        // dictionary behind it this region is skipped, by that check's own
        // name and not this one's.
        let data = region(MAX_JBIG2_TEXT_INSTANCES);
        let segment = Segment {
            number: 2,
            referred: Vec::new(),
            kind: kind::IMMEDIATE_TEXT_REGION,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        assert!(text_region(
            &segment,
            &[],
            &[],
            1 << 20,
            &mut Work::new(1 << 20),
            false,
            &mut warnings
        )
        .is_none());
        assert_eq!(
            warnings,
            vec![Jbig2Refusal::TextRegionWithoutSymbols],
            "exactly at the cap is admitted"
        );
    }

    /// **A refinement offset at the edge of 32 bits reads outside the
    /// reference rather than overflowing.**
    ///
    /// 6.5.8.2.2's `RDX` and `RDY` come straight out of Annex A, and
    /// [`decode_int`] clamps a 32-bit magnitude plus its offset to `i32` — so a
    /// dictionary may hand [`decode_refinement_into`] an offset of `i32::MIN`,
    /// and the reference's column was `x - dx`: `0 - i32::MIN`, which panicked
    /// in any build with overflow checks (ruling 1) and wrapped to the wrong
    /// column in any build without them.
    ///
    /// Every offset here puts the whole reference out of reach, so every
    /// reference pixel the template reads is 0 — which is exactly what an
    /// offset of a thousand pixels gives, decision for decision. Both
    /// templates, and with TPGRON on so its uniformity check is reached too.
    #[test]
    fn a_refinement_offset_at_the_edge_of_32_bits_reads_outside_the_reference() {
        let reference = bitmap_from(&["##.#", ".##.", "#..#", "####"]);
        // Two codings, so that both readers of the reference are reached: any
        // bytes for the context, and for TPGRON a stream whose first decision
        // says the first row is typical, so its uniformity check runs.
        let arbitrary = [0x4F, 0xE7, 0x8D, 0x68, 0x1B, 0xA5, 0x3C, 0x91];
        let decode_at = |template: &RefineTemplate<'_>, tpgron: bool, offset: (i32, i32)| {
            let coded = if tpgron {
                let mut encoder = MqEncoder::new(1 << template.bits());
                encoder.encode_at(template.typical, 1);
                encoder.flush()
            } else {
                arbitrary.to_vec()
            };
            let mut coder = MqDecoder::new(&coded);
            let mut contexts = MqContexts::new(1 << template.bits());
            let mut into = Bitmap::new(6, 5, 1 << 10).expect("bitmap");
            decode_refinement_into(
                &mut coder,
                &mut contexts,
                template,
                tpgron,
                &reference,
                offset,
                &mut into,
            );
            bitmap_rows(&into)
        };
        for rtemplate in [0, 1] {
            let template = refine_template(rtemplate, NOMINAL_REFINE_AT);
            for tpgron in [false, true] {
                let far = decode_at(&template, tpgron, (1_000, 1_000));
                for offset in [
                    (i32::MIN, 0),
                    (i32::MAX, 0),
                    (0, i32::MIN),
                    (0, i32::MAX),
                    (i32::MIN, i32::MAX),
                ] {
                    assert_eq!(
                        decode_at(&template, tpgron, offset),
                        far,
                        "template {rtemplate}, TPGRON {tpgron}, offset {offset:?}: \
                         the reference was read somewhere other than nowhere"
                    );
                }
            }
        }
    }

    /// The context value for the pixel at `(x, y)` (T.88 6.2.5.7, Figures 8-11).
    ///
    /// **Transcribed from the figures, bit by bit.** The templates are pictures
    /// in the standard and the numbering is the reading order of those pictures,
    /// so there is nothing to derive: the current row's nearest neighbour is bit
    /// 0 and the count runs leftwards, then outwards through the rows above, with
    /// each AT pixel in the slot its nominal position would have occupied.
    ///
    /// Every template is written out rather than folded into a loop. A loop over
    /// a table of offsets would be shorter and would make the four layouts look
    /// interchangeable, which is exactly the thing that is not true about them.
    fn context(bitmap: &Bitmap, template: u8, at: &[(i32, i32); 4], x: i32, y: i32) -> usize {
        let p = |dx: i32, dy: i32| bitmap.get(x + dx, y + dy);
        let a = |i: usize| bitmap.get(x + at[i].0, y + at[i].1);
        let value = match template {
            0 => {
                (a(3) << 15)
                    | (p(-1, -2) << 14)
                    | (p(0, -2) << 13)
                    | (p(1, -2) << 12)
                    | (a(2) << 11)
                    | (a(1) << 10)
                    | (p(-2, -1) << 9)
                    | (p(-1, -1) << 8)
                    | (p(0, -1) << 7)
                    | (p(1, -1) << 6)
                    | (p(2, -1) << 5)
                    | (a(0) << 4)
                    | (p(-4, 0) << 3)
                    | (p(-3, 0) << 2)
                    | (p(-2, 0) << 1)
                    | p(-1, 0)
            }
            1 => {
                (p(-1, -2) << 12)
                    | (p(0, -2) << 11)
                    | (p(1, -2) << 10)
                    | (p(2, -2) << 9)
                    | (p(-2, -1) << 8)
                    | (p(-1, -1) << 7)
                    | (p(0, -1) << 6)
                    | (p(1, -1) << 5)
                    | (p(2, -1) << 4)
                    | (a(0) << 3)
                    | (p(-3, 0) << 2)
                    | (p(-2, 0) << 1)
                    | p(-1, 0)
            }
            2 => {
                (p(-1, -2) << 9)
                    | (p(0, -2) << 8)
                    | (p(1, -2) << 7)
                    | (p(-2, -1) << 6)
                    | (p(-1, -1) << 5)
                    | (p(0, -1) << 4)
                    | (p(1, -1) << 3)
                    | (a(0) << 2)
                    | (p(-2, 0) << 1)
                    | p(-1, 0)
            }
            // Template 3 is the only one that reads a single row above (Figure
            // 11), which is what makes it the cheap template for a striped page.
            _ => {
                (p(-3, -1) << 9)
                    | (p(-2, -1) << 8)
                    | (p(-1, -1) << 7)
                    | (p(0, -1) << 6)
                    | (p(1, -1) << 5)
                    | (a(0) << 4)
                    | (p(-4, 0) << 3)
                    | (p(-3, 0) << 2)
                    | (p(-2, 0) << 1)
                    | p(-1, 0)
            }
        };
        value as usize
    }

    /// **The rolled generic context is [`context`], at every pixel.**
    ///
    /// [`RolledContext`] replaces the transcription on the decode path, so
    /// this is the proof that it reads the same positions in the same order:
    /// every pixel of noise pictures, at every template, with the nominal
    /// adaptive pixels, the custom ones a fixture uses, and positions no
    /// figure draws — on the current row to the right, below, and far outside
    /// the windows. The pictures are fully populated, which is the hard case:
    /// a decoder's not-yet-decided pixels are zero, and here every one of them
    /// is a real value both readers must agree on.
    #[test]
    fn the_rolled_context_is_the_transcribed_one_at_every_pixel() {
        let layouts: Vec<[(i32, i32); 4]> = vec![
            NOMINAL_AT[0],
            NOMINAL_AT[1],
            NOMINAL_AT[2],
            // Template 1's adaptive pixel where the figure draws it and the
            // other three somewhere else: still the figure's, since only the
            // first is read.
            [(3, -1), (5, 5), (-7, 0), (1, 1)],
            CUSTOM_AT,
            [(2, 0), (0, 1), (-128, -128), (127, -1)],
            [(-1, 0), (1, -1), (0, -2), (-3, -1)],
        ];
        for template in 0..4u8 {
            for (seed, at) in layouts.iter().enumerate() {
                for (width, height) in [(1, 1), (3, 2), (9, 7), (40, 13)] {
                    let picture = noise(width, height, seed as u64 + u64::from(width));
                    for y in 0..height as i32 {
                        let mut rolled = RolledContext::start(&picture, template, at, y);
                        for x in 0..width as i32 {
                            assert_eq!(
                                rolled.at(&picture, at, x, y),
                                context(&picture, template, at, x, y),
                                "template {template}, adaptive pixels {at:?}, \
                                 {width} x {height}, pixel ({x}, {y})"
                            );
                            rolled.advance(&picture, x, y, picture.get(x, y));
                        }
                    }
                }
            }
        }
    }

    /// [`decode_generic_into`]'s row loop read and written a pixel at a time:
    /// [`context`]'s transcription at every pixel, and each decided pixel
    /// written alone through [`Bitmap::set`].
    fn decode_generic_a_pixel_at_a_time(
        coder: &mut MqDecoder<'_>,
        contexts: &mut MqContexts,
        template: u8,
        tpgdon: bool,
        at: &[(i32, i32); 4],
        skip: Option<&Bitmap>,
        into: &mut Bitmap,
    ) {
        let mut ltp = 0u8;
        for y in 0..into.height {
            if tpgdon {
                ltp ^= coder.decode_at(contexts, tpgdon_context(template));
                if ltp == 1 {
                    if y > 0 {
                        into.copy_row(y - 1, y);
                    }
                    continue;
                }
            }
            for x in 0..into.width {
                let pixel = if skip.is_some_and(|map| map.get(x as i32, y as i32) == 1) {
                    0
                } else {
                    let cx = context(into, template, at, x as i32, y as i32);
                    u32::from(coder.decode_at(contexts, cx))
                };
                into.set(x, y, pixel);
            }
        }
    }

    /// **A generic region read and written a byte at a time is the
    /// transcription read and written a pixel at a time.**
    ///
    /// The same coded bytes through [`decode_generic_into`] and through
    /// [`decode_generic_a_pixel_at_a_time`], at every template, with the
    /// nominal adaptive pixels and with ones that read the row being decoded
    /// on either side, the row below and far outside the windows; at every
    /// width from 1 to 17, so every partial last byte is met, and wider; with
    /// TPGDON and USESKIP each on and off; into a fresh bitmap and into one
    /// whose every byte, padding included, already holds noise, so a store
    /// that wrote past its pixels or before the row was decided shows. Both
    /// must give the same bytes and leave every adaptive state where the other
    /// left it: a decision taken in another context moves a state even where
    /// it decides the same pixel.
    #[test]
    fn a_region_decoded_a_byte_at_a_time_is_the_transcription_a_pixel_at_a_time() {
        let coded: Vec<u8> = (0..160u32)
            .map(|i| (i.wrapping_mul(0x9E37_79B9) >> 24) as u8)
            .collect();
        let height = 6;
        for template in 0..4u8 {
            let layouts = [
                NOMINAL_AT[usize::from(template)],
                CUSTOM_AT,
                [(2, 0), (0, 1), (-128, -128), (127, -1)],
            ];
            for at in layouts {
                for width in (1..=17).chain([40, 64]) {
                    for (tpgdon, skipping, filled) in
                        (0..8).map(|i| (i & 1 != 0, i & 2 != 0, i & 4 != 0))
                    {
                        let skip = skipping.then(|| noise(width, height, 3));
                        let mut start = Bitmap::new(width, height, 1 << 20).expect("bitmap");
                        if filled {
                            for (index, byte) in start.bits.iter_mut().enumerate() {
                                *byte = ((index as u32 + 1).wrapping_mul(0x85EB_CA6B) >> 24) as u8;
                            }
                        }
                        let (mut ours, mut theirs) = (start.clone(), start);
                        let states = 1 << template_bits(template);
                        let (mut our_coder, mut their_coder) =
                            (MqDecoder::new(&coded), MqDecoder::new(&coded));
                        let (mut our_contexts, mut their_contexts) =
                            (MqContexts::new(states), MqContexts::new(states));
                        decode_generic_into(
                            &mut our_coder,
                            &mut our_contexts,
                            template,
                            tpgdon,
                            &at,
                            skip.as_ref(),
                            &mut ours,
                        );
                        decode_generic_a_pixel_at_a_time(
                            &mut their_coder,
                            &mut their_contexts,
                            template,
                            tpgdon,
                            &at,
                            skip.as_ref(),
                            &mut theirs,
                        );
                        let case = format!(
                            "template {template}, adaptive pixels {at:?}, width {width}, \
                             TPGDON {tpgdon}, USESKIP {skipping}, filled {filled}"
                        );
                        assert_eq!(ours.bits, theirs.bits, "{case}: the bytes differ");
                        assert_eq!(
                            our_coder.take_decisions(),
                            their_coder.take_decisions(),
                            "{case}: the decision counts differ"
                        );
                        assert!(
                            (0..states)
                                .all(|cx| our_contexts.state(cx) == their_contexts.state(cx)),
                            "{case}: an adaptive state differs"
                        );
                    }
                }
            }
        }
    }

    /// **The rolled refinement context is [`refinement_context`], at every
    /// pixel, and its typical-row test is 6.3.5.6's.**
    ///
    /// Both templates, the relabelled order
    /// `a_relabelled_refinement_template_decodes_identically` uses, adaptive
    /// pixels at their nominal places and at places outside every window,
    /// and reference offsets that overlap the target, miss it, and sit at
    /// either end of 32 bits.
    #[test]
    fn the_rolled_refinement_context_is_the_transcribed_one_at_every_pixel() {
        let reversed_here: Vec<(i8, i8)> = REFINE_0_HERE.iter().rev().copied().collect();
        let reversed_there: Vec<(i8, i8)> = REFINE_0_THERE.iter().rev().copied().collect();
        let mut templates = vec![
            refine_template(0, NOMINAL_REFINE_AT),
            refine_template(0, [(-2, -1), (2, 2)]),
            refine_template(0, [(3, -2), (-128, 127)]),
            refine_template(1, NOMINAL_REFINE_AT),
        ];
        templates.push(RefineTemplate {
            here: &reversed_here,
            there: &reversed_there,
            at: Some(NOMINAL_REFINE_AT),
            typical: TPGRON_0,
        });
        let offsets = [
            (0, 0),
            (1, -1),
            (-2, 3),
            (7, 0),
            (40, 40),
            (i32::MIN, i32::MAX),
        ];
        for (index, template) in templates.iter().enumerate() {
            for (seed, &(dx, dy)) in offsets.iter().enumerate() {
                let target = noise(11, 9, 101 + seed as u64);
                let reference = noise(10, 12, 202 + index as u64);
                for y in 0..9 {
                    let mut rolled = RolledRefinement::new(template);
                    rolled.start(&target, &reference, (dx, dy), y);
                    for x in 0..11 {
                        assert_eq!(
                            rolled.context(&target, &reference, (dx, dy), x, y),
                            refinement_context(&target, &reference, dx, dy, template, x, y),
                            "template {index}, offset ({dx}, {dy}), pixel ({x}, {y})"
                        );
                        let (rx, ry) = (i64::from(x) - i64::from(dx), i64::from(y) - i64::from(dy));
                        let centre = reference.get_wide(rx, ry);
                        let agrees = (-1..=1).all(|oy| {
                            (-1..=1).all(|ox| reference.get_wide(rx + ox, ry + oy) == centre)
                        });
                        assert_eq!(
                            rolled.uniform(),
                            agrees.then_some(centre),
                            "template {index}, offset ({dx}, {dy}), pixel ({x}, {y})"
                        );
                        rolled.advance(&target, &reference, (dx, dy), x, y, target.get(x, y));
                    }
                }
            }
        }
    }

    /// **A row read as a word is its pixels read one at a time**: every
    /// column from far left of the bitmap to far right of it, every row from
    /// the one above the first to the one below the last, at word widths of
    /// one pixel, a byte, the 34 a typical row reads and the most the call
    /// takes, over widths that end on a partial byte and padding that holds
    /// noise.
    #[test]
    fn a_row_read_as_bits_is_its_pixels_read_one_at_a_time() {
        for width in (1..=20).chain([31, 33, 64]) {
            let height = 3;
            let mut bitmap = Bitmap::new(width, height, 1 << 20).expect("bitmap");
            for (index, byte) in bitmap.bits.iter_mut().enumerate() {
                *byte = ((index as u32 + 3).wrapping_mul(0x9E37_79B9) >> 24) as u8;
            }
            for y in -1..=i64::from(height) {
                for x in -70..i64::from(width) + 70 {
                    for count in [1u32, 8, 34, 57] {
                        let expected = (0..i64::from(count)).fold(0u64, |bits, at| {
                            (bits << 1) | u64::from(bitmap.get_wide(x + at, y))
                        });
                        assert_eq!(
                            bitmap.row_bits(y, x, count),
                            expected,
                            "width {width}, row {y}, column {x}, {count} pixels"
                        );
                    }
                }
            }
        }
    }

    /// [`decode_refinement_into`] with every row decoded a pixel at a time:
    /// the windows carried from pixel to pixel, 6.3.5.6's test asked of each
    /// pixel of a typical row through [`RolledRefinement::uniform`], and each
    /// pixel written alone. Returns the typical rows it met, and the pixels
    /// of those rows the test decided and the ones it coded, so a test can say
    /// that it reached them.
    fn decode_refinement_a_pixel_at_a_time(
        coder: &mut MqDecoder<'_>,
        contexts: &mut MqContexts,
        template: &RefineTemplate<'_>,
        tpgron: bool,
        reference: &Bitmap,
        (dx, dy): (i32, i32),
        into: &mut Bitmap,
    ) -> (u32, u64, u64) {
        let mut rolled = RolledRefinement::new(template);
        let mut ltp = 0u8;
        let (mut rows, mut decided, mut asked) = (0u32, 0u64, 0u64);
        for y in 0..into.height {
            if tpgron {
                ltp ^= coder.decode_at(contexts, template.typical);
            }
            rows += u32::from(ltp);
            let sy = y as i32;
            rolled.start(into, reference, (dx, dy), sy);
            for x in 0..into.width {
                let sx = x as i32;
                let typical = if ltp == 1 { rolled.uniform() } else { None };
                let pixel = if let Some(value) = typical {
                    decided += 1;
                    value
                } else {
                    asked += u64::from(ltp);
                    let cx = rolled.context(into, reference, (dx, dy), sx, sy);
                    u32::from(coder.decode_at(contexts, cx))
                };
                into.set(x, y, pixel);
                rolled.advance(into, reference, (dx, dy), sx, sy, pixel);
            }
        }
        (rows, decided, asked)
    }

    /// A reference with runs to skip and edges to code: white, black and
    /// [`noise`] in patches nine pixels wide and four tall, staggered by row
    /// band, so a typical row meets uniform neighbourhoods and the pixels on
    /// their boundaries both.
    fn patches(width: u32, height: u32, seed: u64) -> Bitmap {
        let speckled = noise(width, height, seed);
        let mut bitmap = Bitmap::new(width, height, 1 << 20).expect("a test bitmap");
        for y in 0..height {
            for x in 0..width {
                let value = match (u64::from(x / 9 + y / 4) + seed) % 3 {
                    0 => 0,
                    1 => 1,
                    _ => speckled.get(x as i32, y as i32),
                };
                bitmap.set(x, y, value);
            }
        }
        bitmap
    }

    /// **A typical row decoded a word at a time is the one decoded a pixel
    /// at a time.**
    ///
    /// With TPGRON on, the same coded bytes through [`decode_refinement_into`]
    /// and [`decode_refinement_a_pixel_at_a_time`]: both templates, the
    /// relabelled order, and adaptive pixels at their nominal places, on the
    /// row being decoded to either side of the pixel and far outside every
    /// window; reference offsets putting the reference's columns at either
    /// end of a 32-bit word, and offsets at either end of 32 bits; references
    /// of noise and of patches, wider and narrower than the target; targets
    /// either side of a word wide, fresh and already holding noise, so a run
    /// stored before its pixels were reached shows in the context of the
    /// pixel that reads past it. Both must give the same bytes and leave the
    /// coder where the other left it, every adaptive state included — and
    /// across the cases the typical rows must have pixels both decided by the
    /// test and coded, or the comparison proved nothing.
    #[test]
    fn typical_rows_decode_identically_a_word_at_a_time() {
        let reversed_here: Vec<(i8, i8)> = REFINE_0_HERE.iter().rev().copied().collect();
        let reversed_there: Vec<(i8, i8)> = REFINE_0_THERE.iter().rev().copied().collect();
        let mut templates = vec![
            refine_template(0, NOMINAL_REFINE_AT),
            refine_template(0, [(-3, 0), (2, 2)]),
            refine_template(0, [(2, 0), (-128, 127)]),
            refine_template(1, NOMINAL_REFINE_AT),
        ];
        templates.push(RefineTemplate {
            here: &reversed_here,
            there: &reversed_there,
            at: Some(NOMINAL_REFINE_AT),
            typical: TPGRON_0,
        });
        let offsets = [
            (0, 0),
            (1, -1),
            (-1, 2),
            (31, 0),
            (-31, 1),
            (32, -2),
            (-32, 0),
            (33, 1),
            (-33, -1),
            (i32::MIN, i32::MAX),
            (i32::MAX, i32::MIN),
        ];
        let coded: Vec<u8> = (0..400u32)
            .map(|i| ((i + 7).wrapping_mul(0x2545_F491) >> 24) as u8)
            .collect();
        let height = 12;
        let (mut typical_rows, mut decided, mut asked) = (0u32, 0u64, 0u64);
        for (index, template) in templates.iter().enumerate() {
            let states = refine_states(template.bits());
            for (seed, &offset) in offsets.iter().enumerate() {
                for width in [1u32, 31, 32, 33, 64, 70] {
                    let references = [
                        ("noise", noise(width + 5, height + 2, 11 + seed as u64)),
                        ("patches", patches(width + 3, height + 3, seed as u64)),
                        (
                            "narrow patches",
                            patches(width.div_ceil(2), 9, 3 + seed as u64),
                        ),
                    ];
                    for (kind, reference) in &references {
                        for filled in [false, true] {
                            let mut start = Bitmap::new(width, height, 1 << 20).expect("bitmap");
                            if filled {
                                for (at, byte) in start.bits.iter_mut().enumerate() {
                                    *byte = ((at as u32 + 1).wrapping_mul(0x85EB_CA6B) >> 24) as u8;
                                }
                            }
                            let (mut ours, mut theirs) = (start.clone(), start);
                            let (mut our_coder, mut their_coder) =
                                (MqDecoder::new(&coded), MqDecoder::new(&coded));
                            let (mut our_contexts, mut their_contexts) =
                                (MqContexts::new(states), MqContexts::new(states));
                            decode_refinement_into(
                                &mut our_coder,
                                &mut our_contexts,
                                template,
                                true,
                                reference,
                                offset,
                                &mut ours,
                            );
                            let (rows, by_test, by_coder) = decode_refinement_a_pixel_at_a_time(
                                &mut their_coder,
                                &mut their_contexts,
                                template,
                                true,
                                reference,
                                offset,
                                &mut theirs,
                            );
                            let case = format!(
                                "template {index}, offset {offset:?}, width {width}, \
                                 {kind} reference, filled {filled}"
                            );
                            assert_eq!(ours.bits, theirs.bits, "{case}: the pixels differ");
                            assert_eq!(
                                our_coder.take_decisions(),
                                their_coder.take_decisions(),
                                "{case}: the decision counts differ"
                            );
                            assert_eq!(
                                our_coder.position(),
                                their_coder.position(),
                                "{case}: the coders stopped apart"
                            );
                            assert!(
                                (0..states)
                                    .all(|cx| our_contexts.state(cx) == their_contexts.state(cx)),
                                "{case}: an adaptive state differs"
                            );
                            typical_rows += rows;
                            decided += by_test;
                            asked += by_coder;
                        }
                    }
                }
            }
        }
        assert!(
            typical_rows > 0 && decided > 0 && asked > 0,
            "the cases met {typical_rows} typical rows, {decided} pixels in them \
             decided by the test and {asked} coded"
        );
    }

    /// **A typical row reads its reference a word at a time.**
    ///
    /// A target whose every row is typical, over a reference that is uniform
    /// under every pixel — white, and black under offsets that move its
    /// columns off the words' — decides every pixel by 6.3.5.6's test, so
    /// the coder makes the rows' TPGRON decisions and no other, and reads the
    /// reference as three words for each 32 pixels and nothing a pixel at a
    /// time: counted through [`READS`] and [`WORDS`].
    #[test]
    fn a_typical_row_reads_its_reference_a_word_at_a_time() {
        let (width, height) = (200u32, 6u32);
        let words_a_row = u64::from(width.div_ceil(32));
        for template in [
            refine_template(0, NOMINAL_REFINE_AT),
            refine_template(1, NOMINAL_REFINE_AT),
        ] {
            let states = refine_states(template.bits());
            for (black, offset) in [(false, (0, 0)), (true, (-37, -3)), (true, (-5, -2))] {
                // Every neighbourhood the offsets reach lies inside.
                let mut reference = Bitmap::new(width + 80, height + 8, 1 << 20).expect("bitmap");
                if black {
                    reference.fill_black();
                }
                // The first row turns typical prediction on and the rest
                // leave it on.
                let mut encoder = MqEncoder::new(states);
                encoder.encode_at(template.typical, 1);
                for _ in 1..height {
                    encoder.encode_at(template.typical, 0);
                }
                let coded = encoder.flush();
                let mut into = Bitmap::new(width, height, 1 << 20).expect("bitmap");
                let mut coder = MqDecoder::new(&coded);
                let mut contexts = MqContexts::new(states);
                READS.with(|reads| reads.set(0));
                WORDS.with(|words| words.set(0));
                decode_refinement_into(
                    &mut coder,
                    &mut contexts,
                    &template,
                    true,
                    &reference,
                    offset,
                    &mut into,
                );
                let reads = READS.with(std::cell::Cell::get);
                let words = WORDS.with(std::cell::Cell::get);
                let case = format!("template with {} bits, offset {offset:?}", template.bits());
                assert_eq!(
                    coder.take_decisions(),
                    u64::from(height),
                    "{case}: a pixel was coded"
                );
                let value = if black { 0xFF } else { 0 };
                assert!(
                    into.bits.iter().all(|&byte| byte == value),
                    "{case}: the target is not its reference"
                );
                assert_eq!(reads, 0, "{case}: {reads} pixels were read one at a time");
                assert!(
                    words <= 3 * words_a_row * u64::from(height),
                    "{case}: {words} words read for {height} rows of {words_a_row} words, \
                     more than three a word"
                );
            }
        }
    }

    /// **What a decoded pixel costs, counted in reads, loads and stores.**
    ///
    /// The `jbig2` fuzz target's slow unit was a symbol dictionary spending
    /// its work budget at template 0, and its dearest shape a refinement
    /// region as large as the ceiling: sixteen and thirteen bounds-checked
    /// reads a pixel, each instrumented under the sanitizers. The rolled
    /// generic context reads its rows above a byte at a time — one load per
    /// eight pixels per row, with template 0's nominal adaptive pixels folded
    /// into the windows — and stores what it decides a byte at a time, so a
    /// nominal generic region reads no pixel alone at all; a refinement reads
    /// four a pixel. Counted through [`READS`], [`LOADS`] and [`STORES`], so a
    /// change that went back to gathering every pixel afresh fails here by its
    /// cause on any machine, where a clock would pass on a fast one.
    #[test]
    fn a_decoded_pixel_costs_the_reads_its_rolled_context_needs() {
        let (width, height) = (64u32, 32u32);
        let pixels = u64::from(width * height);
        let coded = [0x4F, 0xE7, 0x8D, 0x68, 0x1B, 0xA5, 0x3C, 0x91, 0x07, 0xF2];
        let counted = || {
            (
                READS.with(std::cell::Cell::get),
                LOADS.with(std::cell::Cell::get),
                STORES.with(std::cell::Cell::get),
            )
        };
        let reset = || {
            READS.with(|reads| reads.set(0));
            LOADS.with(|loads| loads.set(0));
            STORES.with(|stores| stores.set(0));
        };

        let mut generic = Bitmap::new(width, height, 1 << 20).expect("bitmap");
        reset();
        decode_arithmetic(&coded, 0, false, &NOMINAL_AT[0], None, &mut generic);
        let (generic_reads, generic_loads, generic_stores) = counted();

        // And with the adaptive pixels somewhere else, which is the shape of
        // the slow unit's dictionary — each of the four is then a read.
        let mut custom = Bitmap::new(width, height, 1 << 20).expect("bitmap");
        reset();
        decode_arithmetic(&coded, 0, false, &CUSTOM_AT, None, &mut custom);
        let (custom_reads, custom_loads, _) = counted();

        let reference = noise(width, height, 7);
        let template = refine_template(0, NOMINAL_REFINE_AT);
        let mut refined = Bitmap::new(width, height, 1 << 20).expect("bitmap");
        let mut coder = MqDecoder::new(&coded);
        let mut contexts = MqContexts::new(1 << template.bits());
        READS.with(|reads| reads.set(0));
        decode_refinement_into(
            &mut coder,
            &mut contexts,
            &template,
            false,
            &reference,
            (0, 0),
            &mut refined,
        );
        let refinement_reads = READS.with(std::cell::Cell::get);

        // Template 0 reads two rows above, each a load per eight of its
        // pixels, and a decided row is a store per eight of its pixels.
        let bytes = pixels / 8;
        assert_eq!(
            generic_reads, 0,
            "template 0 with its nominal adaptive pixels read {generic_reads} pixels \
             one at a time; the transcription reads sixteen a pixel"
        );
        assert!(
            generic_loads <= 2 * bytes,
            "template 0 loaded {generic_loads} bytes of its rows above for {pixels} \
             pixels, more than one per eight pixels of its two rows"
        );
        assert!(
            generic_stores <= bytes,
            "template 0 stored {generic_stores} times for {pixels} decided pixels, \
             more than one per eight"
        );
        assert!(
            custom_reads <= 4 * pixels,
            "template 0 with its adaptive pixels moved read {custom_reads} times \
             for {pixels} pixels, which is {} a pixel; its four adaptive pixels are \
             four, and the transcription reads sixteen",
            custom_reads / pixels
        );
        assert!(
            custom_loads <= 2 * bytes,
            "template 0 with its adaptive pixels moved loaded {custom_loads} bytes \
             of its rows above for {pixels} pixels, more than one per eight pixels \
             of its two rows"
        );
        assert!(
            refinement_reads <= 4 * pixels + 12 * u64::from(height),
            "a refinement read {refinement_reads} times for {pixels} pixels, which \
             is {} a pixel; the transcription reads thirteen",
            refinement_reads / pixels
        );
    }

    /// [`header`], with 7.2.4's *long* referred-to form, so one segment can
    /// name another as many times as a test needs.
    fn header_referring_long(
        number: u32,
        kind: u8,
        page: u8,
        refers: &[u32],
        data: &[u8],
    ) -> Vec<u8> {
        assert!(number <= 256, "one-byte referred-to numbers only");
        let mut out = Vec::new();
        out.extend_from_slice(&number.to_be_bytes());
        out.push(kind & 0x3F);
        // Three set bits and a 29-bit count, then a retain bit for this
        // segment and each it refers to, rounded up to bytes.
        out.extend_from_slice(&((7u32 << 29) | refers.len() as u32).to_be_bytes());
        out.extend(std::iter::repeat_n(0u8, (refers.len() + 1).div_ceil(8)));
        out.extend(refers.iter().map(|&referred| referred as u8));
        out.push(page);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    /// **[`MAX_JBIG2_WORK_MULTIPLE`] fires, whichever way the work is split.**
    ///
    /// The test `crates/tinker-pdf/tests/bounds_ledger.rs` names for the cap.
    /// Each shape below is work that every *other* bound in this decoder
    /// admits, because each of them bounds one item and the shape multiplies
    /// items: forty dictionaries each well inside [`MAX_JBIG2_SYMBOL_PIXELS`],
    /// forty regions each inside the ceiling, two thousand placements inside
    /// [`MAX_JBIG2_TEXT_INSTANCES`], one dictionary referred to three hundred
    /// times, and four thousand halftone cells each stamping a pattern. Under
    /// a ceiling of 256 or 512 bytes the budget is 32 768 or 65 536 units, and
    /// every shape asks for several times that.
    ///
    /// **Proved by cause and by count, not by a clock**: the refusal is named,
    /// and what the decode spent is at most the budget and one item over it —
    /// the item whose charge was refused. Without the budget every shape
    /// decodes to the end and the first assertion fails; each is small enough
    /// that it does so in milliseconds rather than hanging.
    #[test]
    fn the_decode_stops_at_the_work_budget_however_the_work_is_split() {
        let symbol = [
            "#.#.#.#.", ".#.#.#.#", "#.#.#.#.", ".#.#.#.#", "#.#.#.#.", ".#.#.#.#", "#.#.#.#.",
            ".#.#.#.#",
        ];
        let run = |stream: &[u8], size: (u32, u32), ceiling: usize| {
            let params = Jbig2Params {
                globals: &[],
                width: size.0,
                height: size.1,
                work_ceiling: None,
            };
            let mut refusals = Vec::new();
            let (out, extent) = decode_measured(stream, &params, ceiling, &mut refusals);
            (out, extent, refusals)
        };
        let budget = |ceiling: usize| ceiling as u64 * 8 * MAX_JBIG2_WORK_MULTIPLE;
        // **Stopped at the budget, and not before it**: the refusal is named,
        // and what the decode asked for is past the budget by no more than the
        // one charge that was refused. The lower bound is what holds the
        // budget's *size* — a budget eight times too small refuses every shape
        // here too, and only this says it refused them early.
        let at_budget = |shape: &str,
                         extent: &Jbig2SymbolExtent,
                         refusals: &[Jbig2Refusal],
                         ceiling: usize,
                         item: u64| {
            assert!(
                refusals.contains(&Jbig2Refusal::WorkCap),
                "{shape}: spent {} units under a budget of {} and was not stopped: {refusals:?}",
                extent.work,
                budget(ceiling)
            );
            assert!(
                extent.work > budget(ceiling) && extent.work <= budget(ceiling) + item,
                "{shape}: stopped after asking for {} units, and the budget is {}",
                extent.work,
                budget(ceiling)
            );
        };

        // Forty dictionaries of sixteen 8 x 8 symbols: 1 024 pixels each.
        let class: Vec<&[&str]> = vec![&symbol[..]; 16];
        let dictionary = symbol_dictionary_data(&[&class[..]], 0);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(16, 16, 0));
        for number in 1..=40 {
            stream.extend(header(number, kind::SYMBOL_DICTIONARY, 1, &dictionary));
        }
        let (_, extent, refusals) = run(&stream, (16, 16), 256);
        at_budget("forty dictionaries", &extent, &refusals, 256, 256);
        assert!(extent.dictionaries < 40);

        // Forty generic regions, each exactly the ceiling: 2 048 pixels each.
        let rows = vec!["#".repeat(64); 32];
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let region = generic_region_data(&rows, 0, false, NOMINAL_AT[0]);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(64, 32, 0));
        for number in 1..=40 {
            stream.extend(header(number, kind::IMMEDIATE_GENERIC_REGION, 1, &region));
        }
        let (out, extent, refusals) = run(&stream, (64, 32), 256);
        at_budget("forty regions", &extent, &refusals, 256, 2_048);
        // Ruling 2: the regions composited before the budget ran out are the
        // page, and a page is what comes back.
        assert!(out.is_ok(), "the decode refused rather than degrading");

        // Two thousand placements of one 8 x 8 symbol, every one on the last.
        let dictionary = symbol_dictionary_data(&[&[&symbol[..]]], 0);
        let mut placements = vec![Instance {
            id: 0,
            gap: None,
            t: 0,
        }];
        placements.extend((1..2_000).map(|_| Instance {
            id: 0,
            gap: Some(-7),
            t: 0,
        }));
        let text = text_region_segment(64, 32, corner::TOPLEFT, 1, 1, &[0], &[(0, placements)]);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(64, 32, 0));
        stream.extend(header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary));
        stream.extend(header_referring(
            2,
            kind::IMMEDIATE_TEXT_REGION,
            1,
            &[1],
            &text,
        ));
        let (_, extent, refusals) = run(&stream, (64, 32), 256);
        at_budget("two thousand placements", &extent, &refusals, 256, 128);

        // One dictionary of sixteen symbols, referred to three hundred times
        // by a region that places nothing: every reference is a copy.
        let dictionary = symbol_dictionary_data(&[&class[..]], 0);
        let empty = text_region_segment(8, 8, corner::TOPLEFT, 1, 4_800, &[], &[]);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(16, 16, 0));
        stream.extend(header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary));
        stream.extend(header_referring_long(
            2,
            kind::IMMEDIATE_TEXT_REGION,
            1,
            &[1; 300],
            &empty,
        ));
        let (_, extent, refusals) = run(&stream, (16, 16), 256);
        at_budget(
            "three hundred references",
            &extent,
            &refusals,
            256,
            16 * (8 + JBIG2_ELEMENT_COST),
        );

        // A 64 x 64 halftone grid stamping one 16 x 16 pattern in every cell,
        // all of them at the origin: 4 096 stamps of 256 pixels.
        let mut patterns = vec![0u8, 16, 16];
        patterns.extend_from_slice(&0u32.to_be_bytes()); // GRAYMAX: one pattern
        let mut halftone = Vec::new();
        for field in [64u32, 64, 0, 0] {
            halftone.extend_from_slice(&field.to_be_bytes()); // the region's box
        }
        halftone.push(0); // external combination operator
        halftone.push(0); // arithmetic, template 0, no skip, OR, white
        for field in [64u32, 64, 0, 0] {
            halftone.extend_from_slice(&field.to_be_bytes()); // HGW, HGH, HGX, HGY
        }
        halftone.extend_from_slice(&[0, 0, 0, 0]); // HRX, HRY: every cell at once
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(64, 64, 0));
        stream.extend(header(1, kind::PATTERN_DICTIONARY, 1, &patterns));
        stream.extend(header_referring(
            2,
            kind::IMMEDIATE_HALFTONE_REGION,
            1,
            &[1],
            &halftone,
        ));
        let (_, extent, refusals) = run(&stream, (64, 64), 512);
        at_budget("four thousand stamps", &extent, &refusals, 512, 256);

        // **And the other direction**: what the format is for still decodes at
        // the tightest ceiling a caller can pass, exactly its own packed page.
        // Annex H's whole file — a dictionary, a text region and a generic
        // region on a page of 64 by 56 — under 448 bytes.
        let (out, extent, refusals) = run(&ANNEX_H, (64, 56), 8 * 56);
        assert!(
            out.is_ok() && !refusals.contains(&Jbig2Refusal::WorkCap),
            "Annex H's first page was refused at its own page's ceiling: {refusals:?}"
        );
        assert!(extent.work < budget(8 * 56), "{}", extent.work);
    }

    /// **6.5.10's export runs are charged as they are decoded, and stop where
    /// the Huffman road's stop.**
    ///
    /// A dictionary of two symbols whose export runs are one, then two hundred
    /// thousand runs of zero, then one: legal, since nothing in 6.5.10 forbids
    /// a run of nothing, and each zero is four decisions out of contexts that
    /// soon decide almost nothing but zero. The loop used to be charged once,
    /// after it ended, and the arithmetic road had no turn guard, so the fuzz
    /// build spent 21 seconds on 1 702 bytes of this before the budget heard of
    /// any of it.
    ///
    /// Two halves, each for one of the two fixes:
    /// - under a ceiling of 1 KiB the budget is 131 072 units, which the runs
    ///   pass at about the 33 000th: the refusal is named, and the decode
    ///   asked for no more than one integer's 38 decisions past it;
    /// - under a ceiling the runs cannot reach, [`MAX_JBIG2_SYMBOLS`] turns
    ///   end the loop, as `ExportRunGuard` ends the Huffman road's.
    ///
    /// Without the per-turn charge the first half reads 800 000 units (or
    /// stops at the guard and names no budget at all), and without the guard
    /// the second half decodes all two hundred thousand runs and exports the
    /// second symbol. Either way in a fraction of a second, not a hang.
    #[test]
    fn export_runs_of_nothing_are_charged_as_they_are_decoded() {
        let symbol = ["#.", ".#"];
        let class: Vec<&[&str]> = vec![&symbol[..]; 2];
        let mut runs = vec![Some(1)];
        runs.extend(std::iter::repeat_n(Some(0), 200_000));
        runs.push(Some(1));
        let dictionary = symbol_dictionary_with_exports(&[&class[..]], 0, &runs, 1);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 8, 0));
        stream.extend(header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary));
        let params = Jbig2Params {
            globals: &[],
            width: 8,
            height: 8,
            work_ceiling: None,
        };

        let ceiling = 1 << 10;
        let budget = ceiling as u64 * 8 * MAX_JBIG2_WORK_MULTIPLE;
        let mut refusals = Vec::new();
        let (_, extent) = decode_measured(&stream, &params, ceiling, &mut refusals);
        assert!(
            refusals.contains(&Jbig2Refusal::WorkCap),
            "the runs spent {} units under a budget of {budget}: {refusals:?}",
            extent.work
        );
        assert!(
            extent.work > budget && extent.work <= budget + 38,
            "stopped after asking for {} units, and the budget is {budget}",
            extent.work
        );

        let mut refusals = Vec::new();
        let (_, extent) = decode_measured(&stream, &params, 1 << 24, &mut refusals);
        assert!(
            refusals.contains(&Jbig2Refusal::ExportRunGuard),
            "two hundred thousand runs decoded to the end: {refusals:?}"
        );
        assert!(
            !refusals.contains(&Jbig2Refusal::WorkCap),
            "the guard, and not the budget, ended these: {refusals:?}"
        );
        // Every turn up to the guard is charged, and no turn past it is made.
        let turns = u64::from(MAX_JBIG2_SYMBOLS);
        assert!(
            extent.work >= 4 * turns && extent.work <= 38 * (turns + 1) + 1_000,
            "{} units for {turns} turns",
            extent.work
        );
    }

    /// One generic region's segment data, from the promoted encoder.
    ///
    /// This used to be a test-only `encode_arithmetic` beside a hand-written
    /// 7.4.6 header, and both are now [`crate::jbig2_generic_region_segment`]
    /// — which is the promotion the roadmap's image-encoder row asked for.
    /// The fixtures below are therefore held to the *shipped* encoder, so a
    /// defect in it cannot pass by agreeing with a second copy that only tests
    /// could reach.
    fn generic_region_data(
        rows: &[&str],
        template: u8,
        tpgdon: bool,
        at: [(i32, i32); 4],
    ) -> Vec<u8> {
        let source = bitmap_from(rows);
        crate::jbig2_generic_region_segment(
            &crate::Jbig2GenericSource {
                width: source.width,
                height: source.height,
                template,
                tpgdon,
                at: at.map(|(x, y)| (x as i8, y as i8)),
                stride: source.stride,
                data: &source.bits,
            },
            0,
            0,
            0,
        )
        .expect("a test picture is a region")
    }

    /// A one-page embedded stream carrying one generic region at the origin.
    fn generic_region_stream(
        rows: &[&str],
        template: u8,
        tpgdon: bool,
        at: [(i32, i32); 4],
    ) -> Vec<u8> {
        let source = bitmap_from(rows);
        let data = generic_region_data(rows, template, tpgdon, at);
        let info = page_info(source.width, source.height, 0);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &info);
        stream.extend(header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &data));
        stream
    }

    fn round_trip(rows: &[&str], template: u8, tpgdon: bool, at: [(i32, i32); 4]) -> Vec<String> {
        let stream = generic_region_stream(rows, template, tpgdon, at);
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: rows.first().map_or(0, |row| row.len()) as u32,
            height: rows.len() as u32,
            work_ceiling: None,
        };
        let bits = decode(&stream, &params, 1 << 20, &mut warnings).expect("a region was decoded");
        assert!(warnings.is_empty(), "a clean stream warned: {warnings:?}");
        picture(&bits, params.width, params.height)
    }

    /// The exact inverse of [`BitReader`]: most significant bit first, and the
    /// same meeting point with byte-aligned data at [`BitWriter::align`].
    ///
    /// It exists for the reason [`MqEncoder`] does. A Huffman-coded segment is
    /// prefix codes and plain fields interleaved at the bit level, so a fixture
    /// written as literal bytes would be unreadable and unmaintainable, and
    /// there is no fixture at all for the parts of Annex B nothing in the
    /// corpus reaches.
    struct BitWriter {
        bytes: Vec<u8>,
        /// Bits written, counted from the start — [`BitReader::at`]'s twin.
        at: usize,
    }

    impl BitWriter {
        fn new() -> BitWriter {
            BitWriter {
                bytes: Vec::new(),
                at: 0,
            }
        }

        fn bit(&mut self, value: u32) {
            if self.at % 8 == 0 {
                self.bytes.push(0);
            }
            if value & 1 == 1 {
                let shift = 7 - (self.at % 8);
                if let Some(byte) = self.bytes.get_mut(self.at / 8) {
                    *byte |= 1 << shift;
                }
            }
            self.at += 1;
        }

        /// `n` bits of `value`, most significant first. `n` of zero writes
        /// nothing, which is what a range length of zero means.
        fn bits(&mut self, value: u32, n: u32) {
            for index in (0..n).rev() {
                self.bit(value >> index);
            }
        }

        /// [`BitReader::align`]'s partner: pads to the next byte boundary.
        fn align(&mut self) {
            while self.at % 8 != 0 {
                self.bit(0);
            }
        }

        /// A byte-aligned run, which is how 6.4.11's arithmetic sub-stream and
        /// 6.5.9's collective bitmap are carried inside a bit stream.
        fn extend(&mut self, bytes: &[u8]) {
            self.align();
            self.bytes.extend_from_slice(bytes);
            self.at += bytes.len() * 8;
        }

        fn finish(self) -> Vec<u8> {
            self.bytes
        }
    }

    /// Writes `value` through `table`, the inverse of [`HuffTable::decode`].
    ///
    /// The first line whose range covers the value. Every table in Annex B
    /// puts its two open-ended lines last and the ranges above them are
    /// disjoint, so "first" is also "only" everywhere it matters.
    fn write_huff(writer: &mut BitWriter, table: &HuffTable, value: i32) {
        for (line, code) in table.lines.iter().zip(&table.codes) {
            if line.prefix_len == 0 {
                continue;
            }
            let offset = match line.kind {
                LineKind::Oob => continue,
                LineKind::Normal => i64::from(value) - i64::from(line.range_low),
                LineKind::Lower => i64::from(line.range_low) - i64::from(value),
            };
            let span = 1i64 << u32::from(line.range_len).min(32);
            if offset < 0 || offset >= span {
                continue;
            }
            let code = u32::try_from(*code).expect("an Annex B code is under 32 bits");
            writer.bits(code, u32::from(line.prefix_len));
            writer.bits(offset as u32, u32::from(line.range_len));
            return;
        }
        panic!("no line of this Annex B table covers {value}");
    }

    /// The out-of-band code, which ends a height class (6.5.7) or a strip
    /// (6.4.5) and carries no offset.
    fn write_huff_oob(writer: &mut BitWriter, table: &HuffTable) {
        for (line, code) in table.lines.iter().zip(&table.codes) {
            if line.kind == LineKind::Oob && line.prefix_len > 0 {
                let code = u32::try_from(*code).expect("an Annex B code is under 32 bits");
                writer.bits(code, u32::from(line.prefix_len));
                return;
            }
        }
        panic!("this Annex B table has no out-of-band line");
    }

    /// **Table B.14, generated from the shape its clause describes** rather
    /// than called out of [`table_b14`].
    ///
    /// Five values, −2 through 2, the code for zero one bit and the other four
    /// three bits — which is the only assignment of five lengths over those
    /// five values that is complete under Kraft.
    ///
    /// It is written here for the reason [`INT_RANGES`] and [`split_offset`]
    /// are: an encoder that called `table_b14` would move with it under
    /// injection, and the round trip would prove that two copies of one
    /// mistake agree. With this separation a wrong prefix length in either
    /// table desynchronises the reader and the fixtures fail; without it,
    /// nothing in the tree notices.
    ///
    /// It does not make the reconstruction *right*. Nothing in this repository
    /// can: it makes it load-bearing, so it cannot change without a fixture
    /// **B.14 and B.15 for the encoder side, which are now the decoder's own.**
    ///
    /// These were generated here from a rule -- one bit for zero, then a
    /// prefix bit per doubling either side of it -- so that a round trip could
    /// not prove two copies of one mistake agree. The rule was wrong for B.15,
    /// which the standard splits differently and closes at plus or minus 24
    /// rather than 31, and nothing noticed until Tables B.1 to B.15 were
    /// transcribed from T.88 itself.
    ///
    /// So the separation is retired rather than repaired. It bought
    /// independence from the *decoder*, and what these fixtures need is
    /// independence from the *standard*, which no second copy written in this
    /// repository can give. What checks the tables now is T.88's own printed
    /// Encoding column -- see `the_codes_b3_assigns_are_the_ones_the_standard_
    /// prints` -- and what these fixtures check is the refinement path that
    /// reads them.
    fn writer_b14() -> HuffTable {
        table_b14()
    }

    fn writer_b15() -> HuffTable {
        table_b15()
    }

    /// 7.4.3.1.7's symbol-ID code lengths, for a region whose symbols each take
    /// a one-bit code.
    ///
    /// Thirty-five four-bit runcode lengths, then one runcode per symbol.
    /// Runcodes 0 and 1 are both given a length of one bit so the runcode table
    /// is itself complete under Kraft, and runcode 1 — "the next symbol's code
    /// is one bit" — is then written once per symbol.
    ///
    /// It does **not** align afterwards: the clause does, and so does
    /// [`symbol_id_codes`], so the caller aligns and the two stay visibly
    /// paired.
    fn write_symbol_id_codes(writer: &mut BitWriter, symbols: usize) {
        for index in 0..35u32 {
            writer.bits(u32::from(index <= 1), 4);
        }
        for _ in 0..symbols {
            writer.bit(1);
        }
    }

    /// A segment header (T.88 7.2) in its short form: no referred-to
    /// segments, one-byte page association.
    pub(super) fn header(number: u32, kind: u8, page: u8, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&number.to_be_bytes());
        out.push(kind & 0x3F);
        out.push(0); // no referred-to segments, no retain flags
        out.push(page);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    /// [`header`], for a segment that refers to others (7.2.4, 7.2.5).
    ///
    /// The referred-to numbers are one byte each here, which 7.2.5 allows for
    /// any segment numbered 256 or below — every fixture in this file is.
    fn header_referring(number: u32, kind: u8, page: u8, refers: &[u32], data: &[u8]) -> Vec<u8> {
        assert!(number <= 256 && refers.len() <= 4, "the short forms only");
        let mut out = Vec::new();
        out.extend_from_slice(&number.to_be_bytes());
        out.push(kind & 0x3F);
        out.push((refers.len() as u8) << 5);
        for referred in refers {
            out.push(*referred as u8);
        }
        out.push(page);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    /// A page information segment's nineteen bytes (T.88 7.4.8).
    pub(super) fn page_info(width: u32, height: u32, flags: u8) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&width.to_be_bytes());
        out.extend_from_slice(&height.to_be_bytes());
        out.extend_from_slice(&0u32.to_be_bytes()); // x resolution
        out.extend_from_slice(&0u32.to_be_bytes()); // y resolution
        out.push(flags);
        out.extend_from_slice(&0u16.to_be_bytes()); // striping
        out
    }

    #[test]
    fn segments_enumerate_in_order() {
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &[1, 2, 3]);
        stream.extend(header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &[4, 5]));
        stream.extend(header(2, kind::END_OF_PAGE, 1, &[]));

        let mut warnings = Vec::new();
        let parsed = segments(&stream, &mut warnings);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].kind, kind::PAGE_INFORMATION);
        assert_eq!(parsed[0].page, 1);
        assert_eq!(parsed[0].data, &[1, 2, 3]);
        assert_eq!(parsed[1].kind, kind::IMMEDIATE_GENERIC_REGION);
        assert_eq!(parsed[1].data, &[4, 5]);
        assert_eq!(parsed[2].data, &[] as &[u8]);
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_whole_file_pasted_into_a_stream_still_parses() {
        // D.4: file header, sequential organisation, number of pages known.
        let mut stream = FILE_HEADER.to_vec();
        stream.push(0b01); // sequential, page count present
        stream.extend_from_slice(&1u32.to_be_bytes());
        stream.extend(header(0, kind::PAGE_INFORMATION, 1, &[9]));

        let mut warnings = Vec::new();
        let parsed = segments(&stream, &mut warnings);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].data, &[9]);
    }

    /// One segment's two parts as they stand in a stream, and its page.
    pub(super) struct Part {
        pub(super) page: u32,
        pub(super) header: Vec<u8>,
        pub(super) data: Vec<u8>,
    }

    /// The parts of a run of segments with each header beside its data, walked
    /// by clause 7.2 here rather than through [`read_header`]; `unknown` is how
    /// long the data of a segment that does not say is.
    pub(super) fn parts(run: &[u8], unknown: usize) -> Vec<Part> {
        let be32 = |at: usize| u32::from_be_bytes(run[at..at + 4].try_into().expect("four bytes"));
        let mut out = Vec::new();
        let mut at = 0;
        while at < run.len() {
            let start = at;
            let number = be32(at);
            let flags = run[at + 4];
            at += 5;
            let mut count = usize::from(run[at] >> 5);
            if count == 7 {
                count = (be32(at) & 0x1FFF_FFFF) as usize;
                at += 4 + (count + 1).div_ceil(8);
            } else {
                at += 1;
            }
            at += count
                * match number {
                    0..=256 => 1,
                    257..=65536 => 2,
                    _ => 4,
                };
            let page = if flags & 0x40 != 0 {
                at += 4;
                be32(at - 4)
            } else {
                at += 1;
                u32::from(run[at - 1])
            };
            let length = match be32(at) {
                u32::MAX => unknown,
                stated => stated as usize,
            };
            at += 4;
            out.push(Part {
                page,
                header: run[start..at].to_vec(),
                data: run[at..at + length].to_vec(),
            });
            at += length;
        }
        out
    }

    /// D.4's file header: the identification string, the flags, and the page
    /// count where it is `known`.
    pub(super) fn file_header(random: bool, known: bool) -> Vec<u8> {
        let mut out = FILE_HEADER.to_vec();
        out.push(u8::from(!random) | u8::from(!known) << 1);
        if known {
            out.extend_from_slice(&1u32.to_be_bytes());
        }
        out
    }

    /// D.1's sequential file of `parts`.
    pub(super) fn sequential(parts: &[Part], known: bool) -> Vec<u8> {
        let mut out = file_header(false, known);
        for part in parts {
            out.extend_from_slice(&part.header);
            out.extend_from_slice(&part.data);
        }
        out
    }

    /// D.2's random-access file of `parts`, and how many bytes stand before
    /// the first segment's data.
    pub(super) fn random_access_file(parts: &[Part], known: bool) -> (Vec<u8>, usize) {
        let mut out = file_header(true, known);
        out.extend(parts.iter().flat_map(|part| part.header.iter().copied()));
        let headers = out.len();
        out.extend(parts.iter().flat_map(|part| part.data.iter().copied()));
        (out, headers)
    }

    /// [`segments`], and what it noted.
    fn read(stream: &[u8]) -> (Vec<Segment<'_>>, Vec<Jbig2Refusal>) {
        let mut refusals = Vec::new();
        let read = segments(stream, &mut refusals);
        (read, refusals)
    }

    /// **A random-access file decodes as its sequential twin** (D.2, FI-16.2):
    /// the standard's own file, Annex H.1, put in D.2's order, is the same
    /// segments, and a file of each of its three pages, with the segments they
    /// share, is the same page. Neither order says anything about it.
    #[test]
    fn a_random_access_file_decodes_as_its_sequential_twin() {
        let annex = parts(&ANNEX_H[13..], 0);
        assert_eq!(annex.len(), 21, "Annex H.1's twenty-one segments");
        assert_eq!(sequential(&annex, true)[13..], ANNEX_H[13..]);
        for known in [false, true] {
            let twin = sequential(&annex, known);
            let (file, _) = random_access_file(&annex, known);
            assert_ne!(file, twin, "the two orders are one order");
            let expected = read(&twin);
            assert_eq!(expected.0.len(), 21);
            assert_eq!(expected.1, []);
            assert_eq!(read(&file), expected);
        }

        for (page, width, height) in [(1u32, 64u32, 56u32), (2, 64, 56), (3, 37, 8)] {
            // The end-of-file segment is of page 0, as the shared ones are.
            let mut own = parts(&ANNEX_H[13..], 0);
            own.retain(|part| part.page == page || part.page == 0);
            let (file, _) = random_access_file(&own, true);
            let (rows, refusals) = rows_of(&file, (width, height));
            assert_eq!(refusals, [], "page {page}");
            assert_eq!(
                (rows, refusals),
                rows_of(&sequential(&own, true), (width, height)),
                "page {page}"
            );
        }
    }

    /// 7.2.7's unknown data length, in a file whose data stands apart from its
    /// headers: the region's end is looked for where its own data begins, after
    /// the data of the segments before it, and the next segment's is found
    /// after that.
    #[test]
    fn a_random_access_file_finds_an_unknown_length_in_its_turn() {
        let first = bitmap_from(&["#.#.", ".##.", "#..#"]);
        let second = bitmap_from(&["..##", "#...", ".#.#"]);
        let mut open = replacing(&first, 0, 0);
        open.extend_from_slice(&3u32.to_be_bytes());
        let mut run = header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 3, 0));
        let mut region = header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &open);
        region[7..11].copy_from_slice(&u32::MAX.to_be_bytes());
        run.extend(region);
        run.extend(header(
            2,
            kind::IMMEDIATE_LOSSLESS_GENERIC_REGION,
            1,
            &replacing(&second, 4, 0),
        ));
        run.extend(header(3, kind::END_OF_FILE, 0, &[]));

        let own = parts(&run, open.len());
        let (file, _) = random_access_file(&own, true);
        let (read_back, refusals) = read(&file);
        assert_eq!(refusals, []);
        assert_eq!(read_back[1].data, open);
        assert!(read_back[1].unknown_length);
        assert_eq!((read_back, refusals), read(&sequential(&own, true)));
        let (rows, refusals) = rows_of(&file, (8, 3));
        assert_eq!(rows, ["#.#...##", ".##.#...", "#..#.#.#"]);
        assert_eq!(refusals, []);
    }

    /// Data cut short at every byte is the sequential twin cut at the same
    /// one: the segments before it whole, the one it is cut in with what there
    /// was, nothing after it, and [`Jbig2Refusal::Truncated`].
    #[test]
    fn a_random_access_file_cut_short_is_its_twin_cut_short() {
        let annex = parts(&ANNEX_H[13..], 0);
        let (file, headers) = random_access_file(&annex, true);
        for cut in headers..file.len() {
            let mut twin = file_header(false, true);
            let mut left = cut - headers;
            for part in &annex {
                twin.extend_from_slice(&part.header);
                let have = left.min(part.data.len());
                twin.extend_from_slice(&part.data[..have]);
                if have < part.data.len() {
                    break;
                }
                left -= have;
            }
            let (read_back, refusals) = read(&file[..cut]);
            assert_eq!(refusals, [Jbig2Refusal::Truncated], "cut at {cut}");
            assert_eq!((read_back, refusals), read(&twin), "cut at {cut}");
        }
    }

    /// D.2: "the last segment must be an end of file segment; otherwise, it is
    /// impossible for the decoder to determine when it has read the last
    /// segment header". Headers that stop short of one, cut anywhere or written
    /// without it, are refused by name, and none of the data is read as a
    /// header's.
    #[test]
    fn a_random_access_file_with_no_end_is_refused_by_name() {
        let mut annex = parts(&ANNEX_H[13..], 0);
        let (file, headers) = random_access_file(&annex, true);
        for cut in FILE_HEADER.len()..headers {
            assert_eq!(
                read(&file[..cut]),
                (Vec::new(), vec![Jbig2Refusal::UnendedHeaders]),
                "cut at {cut}"
            );
        }
        annex.pop();
        let (file, _) = random_access_file(&annex, true);
        assert_eq!(
            read(&file),
            (Vec::new(), vec![Jbig2Refusal::UnendedHeaders])
        );
        assert!(Jbig2Refusal::UnendedHeaders.is_malformed());
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let mut warnings = Vec::new();
        assert_eq!(
            decode(&file, &params, 1 << 20, &mut warnings),
            Err(FilterError::Unsupported(Capability::Jbig2))
        );
        assert_eq!(warnings, [Warning::Jbig2SegmentSkipped]);
    }

    #[test]
    fn long_form_referred_to_count_skips_its_retain_flags() {
        // 7.2.4 long form: 0b111 in the top three bits, count in the low 29,
        // then ceil((count + 1) / 8) retain bytes, then `count` one-byte
        // referred-to numbers.
        let mut stream = Vec::new();
        stream.extend_from_slice(&7u32.to_be_bytes()); // segment number 7
        stream.push(kind::IMMEDIATE_GENERIC_REGION);
        stream.extend_from_slice(&(0xE000_0000u32 | 9).to_be_bytes());
        stream.extend_from_slice(&[0u8; 2]); // ceil(10 / 8) retain bytes
        stream.extend_from_slice(&[0u8; 9]); // nine one-byte referred numbers
        stream.push(1); // page
        stream.extend_from_slice(&2u32.to_be_bytes());
        stream.extend_from_slice(&[0xAB, 0xCD]);

        let mut warnings = Vec::new();
        let parsed = segments(&stream, &mut warnings);
        assert_eq!(parsed.len(), 1, "the header's own length arithmetic is off");
        assert_eq!(parsed[0].data, &[0xAB, 0xCD]);
    }

    #[test]
    fn referred_to_numbers_widen_with_the_segment_number() {
        // 7.2.5: a segment numbered above 65536 refers with four-byte
        // numbers. Reading them as one byte each would put the page
        // association nine bytes early and invent a segment.
        let mut stream = Vec::new();
        stream.extend_from_slice(&70_000u32.to_be_bytes());
        stream.push(0x40 | kind::IMMEDIATE_GENERIC_REGION); // four-byte page
        stream.push(2 << 5); // two referred-to segments
        stream.extend_from_slice(&[0u8; 8]);
        stream.extend_from_slice(&1u32.to_be_bytes());
        stream.extend_from_slice(&1u32.to_be_bytes());
        stream.push(0x5A);

        let mut warnings = Vec::new();
        let parsed = segments(&stream, &mut warnings);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].page, 1);
        assert_eq!(
            parsed[0].data,
            &[0x5A],
            "the referred-to run was read at the wrong width, so the page \
             association and the length came from the middle of it"
        );
    }

    #[test]
    fn a_segment_claiming_more_than_the_stream_holds_is_truncated_and_named() {
        let mut stream = header(0, kind::IMMEDIATE_GENERIC_REGION, 1, &[1, 2, 3]);
        // Rewrite the length to claim far more than follows.
        let at = stream.len() - 4 - 3;
        stream[at..at + 4].copy_from_slice(&999u32.to_be_bytes());

        let mut warnings = Vec::new();
        let parsed = segments(&stream, &mut warnings);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].data, &[1, 2, 3]);
        assert_eq!(warnings, vec![Jbig2Refusal::Truncated]);
    }

    #[test]
    fn an_unknown_data_length_ends_the_stream_rather_than_guessing() {
        let mut stream = header(0, kind::IMMEDIATE_GENERIC_REGION, 1, &[1]);
        let at = stream.len() - 5;
        stream[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());

        let mut warnings = Vec::new();
        assert!(segments(&stream, &mut warnings).is_empty());
        assert_eq!(warnings, vec![Jbig2Refusal::UnknownDataLength]);
    }

    /// The data of a generic region segment coding `source` at (`x`, `y`) with
    /// REPLACE, for the tests that rewrite its flags.
    fn replacing(source: &Bitmap, x: u32, y: u32) -> Vec<u8> {
        generic_region_segment(
            &Jbig2GenericSource {
                width: source.width,
                height: source.height,
                template: 0,
                tpgdon: false,
                at: [(3, -1), (-3, -1), (2, -2), (-2, -2)],
                stride: source.stride,
                data: &source.bits,
            },
            x,
            y,
            4,
        )
        .expect("the region encodes")
    }

    /// [`decode_attributed`] of a page of one segment stream, as rows.
    fn rows_of(stream: &[u8], (width, height): (u32, u32)) -> (Vec<String>, Vec<Jbig2Refusal>) {
        let mut refusals = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width,
            height,
            work_ceiling: None,
        };
        let page = decode_attributed(stream, &params, 1 << 20, &mut refusals)
            .unwrap_or_else(|error| panic!("{error:?}: {refusals:?}"));
        (picture(&page, width, height), refusals)
    }

    /// **Amendment 2's extended template is refused by name, and the region
    /// after it still draws**: its twelve adaptive pixels are twenty-four bytes
    /// where template 0 has eight, so the coded data read after eight would be
    /// noise on the page. At an unknown data length (7.2.7) the region's end is
    /// looked for past all twenty-four, one pair of which here is the row
    /// terminator's two bytes.
    #[test]
    fn an_extended_template_is_refused_and_the_next_region_draws() {
        let plain = bitmap_from(&["#.#.", ".##.", "#..#"]);
        for unknown_length in [false, true] {
            // The plain region's segment, with sixteen more adaptive bytes and
            // bit 4 set: 7.4.6.2 and 7.4.6.3 as the amendment writes them.
            let mut extended = replacing(&plain, 0, 0);
            extended[17] |= 0x10;
            let pairs: [i8; 16] = [1, -2, 2, -1, -3, 0, -1, -84, 2, -2, 3, -1, -2, -2, -3, -1];
            let more = pairs.map(|value| value as u8);
            assert_eq!(more[6..8], [0xFF, 0xAC], "the pair that ends a region");
            extended.splice(26..26, more);
            if unknown_length {
                extended.extend_from_slice(&3u32.to_be_bytes());
            }
            let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 3, 0));
            let mut region = header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &extended);
            if unknown_length {
                region[7..11].copy_from_slice(&u32::MAX.to_be_bytes());
            }
            stream.extend(region);
            stream.extend(header(
                2,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &replacing(&plain, 4, 0),
            ));

            let (page, refusals) = rows_of(&stream, (8, 3));
            assert_eq!(page, ["....#.#.", ".....##.", "....#..#"]);
            assert_eq!(refusals, [Jbig2Refusal::ExtendedTemplate]);
        }
        assert!(!Jbig2Refusal::ExtendedTemplate.is_malformed());
    }

    /// **A coloured region (Amendment 3) is drawn as its shape and named.** Its
    /// operator is REPLACE and its background transparent, so what lies under
    /// the pixels it does not paint stays: a plain region that replaces wipes
    /// them. A text region's own operator is REPLACE too, which its flags' two
    /// bits cannot spell, so whatever they hold a symbol paints over the last.
    #[test]
    fn a_coloured_region_is_drawn_as_its_shape_and_named() {
        let page = header(0, kind::PAGE_INFORMATION, 1, &page_info(4, 3, 0));
        let under = header(
            1,
            kind::IMMEDIATE_GENERIC_REGION,
            1,
            &replacing(&bitmap_from(&["####", "....", "...."]), 0, 0),
        );
        let over = bitmap_from(&["#...", ".##.", "...#"]);
        for (coloured, expected) in [
            (false, ["#...", ".##.", "...#"]),
            (true, ["####", ".##.", "...#"]),
        ] {
            let mut region = replacing(&over, 0, 0);
            if coloured {
                region[16] |= 0x08;
                // 6.2.7's GBFGCOLID, the palette's fifth colour, ends the data.
                region.extend_from_slice(&4u32.to_be_bytes());
            }
            let mut stream = [page.clone(), under.clone()].concat();
            stream.extend(header(2, kind::IMMEDIATE_GENERIC_REGION, 1, &region));
            let (rows, refusals) = rows_of(&stream, (4, 3));
            assert_eq!(rows, expected);
            let named: &[Jbig2Refusal] = if coloured {
                &[Jbig2Refusal::ColourExtension]
            } else {
                &[]
            };
            assert_eq!(refusals, named);
        }

        // One symbol placed twice, a column apart, over the black row; the
        // colour section (6.4.12) is one run of the palette's fifth colour, and
        // its length.
        let dictionary = symbol_dictionary_data(&[&[&["##", "#."]]], 0);
        let placed = |gap: Option<i32>| Instance { id: 0, gap, t: 0 };
        let strips = [(0, vec![placed(None), placed(Some(0))])];
        for operator in 0..4u16 {
            let mut region = text_region_segment(4, 2, corner::TOPLEFT, 1, 1, &[0], &strips);
            region[16] = 0x08 | 4;
            let flags = u16::from_be_bytes([region[17], region[18]]) | operator << 7;
            region[17..19].copy_from_slice(&flags.to_be_bytes());
            region.extend_from_slice(&[1, 1, 0, 0, 0, 2, 2, 4, 0, 0, 0, 12]);
            let mut stream = [page.clone(), under.clone()].concat();
            stream.extend(header(2, kind::SYMBOL_DICTIONARY, 1, &dictionary));
            stream.extend(header_referring(
                3,
                kind::IMMEDIATE_TEXT_REGION,
                1,
                &[2],
                &region,
            ));
            let (rows, refusals) = rows_of(&stream, (4, 3));
            assert_eq!(rows, ["####", "##..", "...."], "operator {operator}");
            assert_eq!(refusals, [Jbig2Refusal::ColourExtension]);
        }
        assert!(!Jbig2Refusal::ColourExtension.is_malformed());
    }

    /// [`decode_coloured`] of a page of one segment stream: a letter for each
    /// pixel, `.` for white, `#` for black and `a`, `b` and on for the places in
    /// the list of colours, and the list.
    fn tinted(
        stream: &[u8],
        (width, height): (u32, u32),
        ceiling: usize,
    ) -> (Vec<String>, Vec<Jbig2Colour>, Vec<Jbig2Refusal>) {
        let mut refusals = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width,
            height,
            work_ceiling: None,
        };
        let page = decode_coloured(stream, &params, ceiling, &mut refusals)
            .unwrap_or_else(|error| panic!("{error:?}: {refusals:?}"));
        let pixels = (width * height) as usize;
        assert!(page.indices.is_empty() || page.indices.len() == pixels);
        let mut rows = picture(&page.rows, width, height);
        for (at, &index) in page.indices.iter().enumerate() {
            let (x, y) = (at % width as usize, at / width as usize);
            if index != 0 {
                assert_eq!(&rows[y][x..=x], "#", "a colour is on a painted pixel");
                let letter = char::from(b'a' + index as u8 - 1);
                rows[y].replace_range(x..=x, &letter.to_string());
            }
        }
        (rows, page.colours, refusals)
    }

    /// Default colour `id` of Amendment 3, by its three bytes.
    fn rgb(components: [u8; 3]) -> Jbig2Colour {
        Jbig2Colour {
            space: Jbig2ColourSpace::Rgb,
            component_bytes: 1,
            components: components.to_vec(),
        }
    }

    /// The data of a coloured generic region (6.2.7): `source` at (`x`, `y`), and
    /// at its end the palette id of what it paints.
    fn tinting(source: &[&str], x: u32, y: u32, id: u32) -> Vec<u8> {
        let mut data = replacing(&bitmap_from(source), x, y);
        data[16] |= 0x08;
        data.extend_from_slice(&id.to_be_bytes());
        data
    }

    /// **A coloured generic region is one colour** (Amendment 3, 6.2.7): the
    /// thirty-two there are and then those of the palettes it refers to, in
    /// reference order; what it does not paint is transparent; and what it paints
    /// covers what was there, whatever colour that was.
    #[test]
    fn a_coloured_generic_region_is_its_shape_in_one_colour() {
        let page = header(0, kind::PAGE_INFORMATION, 1, &page_info(5, 3, 0));
        // Two palettes of sRGB and of Adobe RGB, two colours and one.
        let first = [2, 3, 1, 0, 0, 0, 2, 1, 2, 3, 4, 5, 6];
        let second = [4, 3, 1, 0, 0, 0, 1, 7, 8, 9];
        let stream = [
            page,
            header(1, kind::COLOUR_PALETTE, 1, &first),
            header(2, kind::COLOUR_PALETTE, 1, &second),
            header(
                3,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &replacing(&bitmap_from(&["#####", ".....", "....."]), 0, 0),
            ),
            header(
                4,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &tinting(&["##", ".#"], 1, 0, 4),
            ),
            header_referring(
                5,
                kind::IMMEDIATE_LOSSLESS_GENERIC_REGION,
                1,
                &[1, 2],
                &tinting(&["##", "##"], 2, 1, 34),
            ),
            header_referring(
                6,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &[2, 1],
                &tinting(&["#.#"], 2, 2, 34),
            ),
            // Partly off the page.
            header(
                7,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &tinting(&["###"], 4, 0, 4),
            ),
        ]
        .concat();
        let (rows, colours, refusals) = tinted(&stream, (5, 3), 1 << 20);
        assert_eq!(rows, ["#aa#a", "..bb.", "..cbc"]);
        let of = |space, components: [u8; 3]| Jbig2Colour {
            space,
            component_bytes: 1,
            components: components.to_vec(),
        };
        let expect = [
            rgb([255, 0, 0]),
            of(Jbig2ColourSpace::AdobeRgb, [7, 8, 9]),
            // The last of three when the other palette comes first.
            of(Jbig2ColourSpace::Srgb, [4, 5, 6]),
        ];
        assert_eq!(colours, expect);
        assert_eq!(refusals, []);

        // One bit a pixel has the shapes, and says that is all it has.
        let (rows, refusals) = rows_of(&stream, (5, 3));
        assert_eq!(rows, ["#####", "..##.", "..###"]);
        assert_eq!(refusals, [Jbig2Refusal::ColourExtension]);
    }

    /// **A coloured text region has a colour an instance** (Amendment 3, 6.4.12),
    /// run-length coded at the end of its data, and an instance covers what the
    /// ones before it painted. The section is no part of what the coder reads.
    #[test]
    fn a_coloured_text_region_gives_each_instance_its_own() {
        let page = header(0, kind::PAGE_INFORMATION, 1, &page_info(6, 2, 0));
        let dictionary = symbol_dictionary_data(&[&[&["##", "#."]]], 0);
        // Four instances a column apart, each over the end of the last.
        let placed = |gap: Option<i32>| Instance { id: 0, gap, t: 0 };
        let four = || {
            let gaps = [None, Some(0), Some(0), Some(1)];
            [(0, gaps.map(placed).into_iter().collect::<Vec<_>>())]
        };
        let region = |section: &[u8]| {
            let mut data = text_region_segment(6, 2, corner::TOPLEFT, 1, 1, &[0], &four());
            data[16] = 0x08 | 4;
            data.extend_from_slice(section);
            data.extend_from_slice(&(section.len() as u32 + 4).to_be_bytes());
            data
        };
        let stream = |data: &[u8]| {
            let symbols = header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary);
            let palette = [0, 3, 1, 0, 0, 0, 1, 9, 9, 9];
            let palette = header(2, kind::COLOUR_PALETTE, 1, &palette);
            let region = header_referring(3, kind::IMMEDIATE_TEXT_REGION, 1, &[1, 2], data);
            [page.clone(), symbols, palette, region].concat()
        };
        // Blue twice, the palette's own colour, and blue again; the second run of
        // none, and the third the long way.
        let section = [1, 1, 0, 0, 0, 4, 2, 6, 0, 0, 0, 3, 0, 0, 1, 32, 1, 6];
        let own = stream(&region(&section));
        let (rows, colours, refusals) = tinted(&own, (6, 2), 1 << 20);
        assert_eq!(rows, ["aabbaa", "aab.a."]);
        assert_eq!(colours, [rgb([0, 0, 255]), rgb([9, 9, 9])]);
        assert_eq!(refusals, []);
        let (rows, refusals) = rows_of(&own, (6, 2));
        assert_eq!(rows, ["######", "###.#."]);
        assert_eq!(refusals, [Jbig2Refusal::ColourExtension]);

        // A section that is not 6.4.12's refuses the region where the colours are
        // wanted, and leaves its shape where they are not.
        let long = {
            let mut data = region(&section);
            let end = data.len() - 4;
            data[end..].copy_from_slice(&9999u32.to_be_bytes());
            data
        };
        for (what, data, refusal) in [
            (
                "three values for four",
                region(&[1, 1, 0, 0, 0, 3, 3, 6]),
                Jbig2Refusal::ColourSectionMismatch,
            ),
            (
                "runs of three",
                region(&[1, 1, 0, 0, 0, 4, 3, 6]),
                Jbig2Refusal::ColourSectionMismatch,
            ),
            (
                "runs of five",
                region(&[1, 1, 0, 0, 0, 4, 5, 6]),
                Jbig2Refusal::ColourSectionMismatch,
            ),
            (
                "three components",
                region(&[3, 1, 0, 0, 0, 4, 4, 6, 6, 6]),
                Jbig2Refusal::ColourSectionMismatch,
            ),
            (
                "two bytes a component",
                region(&[1, 2, 0, 0, 0, 4, 4, 0, 6]),
                Jbig2Refusal::ColourSectionMismatch,
            ),
            ("nothing", region(&[]), Jbig2Refusal::ColourSectionMismatch),
            (
                "longer than the data",
                long,
                Jbig2Refusal::ColourSectionMismatch,
            ),
            (
                "an id past the colours",
                region(&[1, 1, 0, 0, 0, 4, 3, 6, 1, 33]),
                Jbig2Refusal::ColourIndexOutOfRange,
            ),
        ] {
            let mut refusals = Vec::new();
            let params = Jbig2Params {
                globals: &[],
                width: 6,
                height: 2,
                work_ceiling: None,
            };
            let refused = decode_coloured(&stream(&data), &params, 1 << 20, &mut refusals);
            assert!(refused.is_err(), "{what}");
            assert_eq!(
                refusals[..2],
                [refusal, Jbig2Refusal::TextRegionRefused],
                "{what}"
            );
            assert!(refusal.is_malformed());
            let (rows, refusals) = rows_of(&stream(&data), (6, 2));
            assert_eq!(rows, ["######", "###.#."], "{what}");
            assert_eq!(refusals, [Jbig2Refusal::ColourExtension], "{what}");
        }
    }

    /// **A region of black and white takes the colour off what it changes**, and
    /// off what it paints black again: a pixel keeps its colour only where the
    /// operator leaves the page as it was.
    #[test]
    fn a_plain_region_takes_the_colour_off_what_it_changes() {
        for (op, expect) in [
            (0u8, ["#aa.", "#aa."]), // OR: black on the first column
            (1, ["a...", "a..."]),   // AND: all but the first column goes white
            (2, [".aa.", ".aa."]),   // XOR: the first column turns over
            (3, ["a..#", "a..#"]),   // XNOR: and here all the others do
            (4, ["#...", "#..."]),   // REPLACE
        ] {
            let mut plain = replacing(&bitmap_from(&["#...", "#..."]), 0, 0);
            plain[16] = op;
            let stream = [
                header(0, kind::PAGE_INFORMATION, 1, &page_info(4, 2, 0)),
                header(
                    1,
                    kind::IMMEDIATE_GENERIC_REGION,
                    1,
                    &tinting(&["###.", "###."], 0, 0, 5),
                ),
                header(2, kind::IMMEDIATE_GENERIC_REGION, 1, &plain),
            ]
            .concat();
            let (rows, _, refusals) = tinted(&stream, (4, 2), 1 << 20);
            assert_eq!(rows, expect, "operator {op}");
            assert_eq!(refusals, []);
        }
    }

    /// **The background of a page that may hold such regions is transparent**,
    /// "irrespective of the value of bit 2" (7.4.8.5, bit 7), and so is a coloured
    /// text region's, whatever its default pixel.
    #[test]
    fn a_coloured_page_and_a_coloured_region_have_no_background() {
        for (flags, expect) in [(0x04, "a###"), (0x84, "a..."), (0x80, "a...")] {
            let stream = [
                header(0, kind::PAGE_INFORMATION, 1, &page_info(4, 1, flags)),
                header(
                    1,
                    kind::IMMEDIATE_GENERIC_REGION,
                    1,
                    &tinting(&["#.."], 0, 0, 4),
                ),
            ]
            .concat();
            assert_eq!(tinted(&stream, (4, 1), 1 << 20).0, [expect], "{flags:#x}");
            let shape = expect.replace('a', "#");
            assert_eq!(rows_of(&stream, (4, 1)).0, [shape], "{flags:#x}");
        }

        let dictionary = symbol_dictionary_data(&[&[&["#"]]], 0);
        let one = [(
            1,
            vec![Instance {
                id: 0,
                gap: None,
                t: 0,
            }],
        )];
        let mut region = text_region_segment(4, 1, corner::TOPLEFT, 1, 1, &[0], &one);
        region[16] = 0x08;
        // SBDEFPIXEL, bit 9 of the two bytes of flags.
        region[17] |= 0x02;
        region.extend_from_slice(&[1, 1, 0, 0, 0, 1, 1, 6, 0, 0, 0, 12]);
        let stream = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(4, 1, 0)),
            header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary),
            header_referring(2, kind::IMMEDIATE_TEXT_REGION, 1, &[1], &region),
        ]
        .concat();
        assert_eq!(tinted(&stream, (4, 1), 1 << 20).0, [".a.."]);
        assert_eq!(rows_of(&stream, (4, 1)).0, [".#.."]);
    }

    /// A palette that cannot be read, or that is not there, refuses the region
    /// that refers to it: an id past it would be another colour. A region that
    /// refers to neither draws, and so does every shape in one bit a pixel.
    #[test]
    fn a_region_is_refused_with_the_palette_it_refers_to() {
        let params = Jbig2Params {
            globals: &[],
            width: 3,
            height: 1,
            work_ceiling: None,
        };
        let stream = |palette: &[u8], refers: u32| {
            [
                header(0, kind::PAGE_INFORMATION, 1, &page_info(3, 1, 0)),
                header(1, kind::COLOUR_PALETTE, 1, palette),
                header(
                    2,
                    kind::IMMEDIATE_GENERIC_REGION,
                    1,
                    &tinting(&["#"], 2, 0, 4),
                ),
                header_referring(
                    3,
                    kind::IMMEDIATE_GENERIC_REGION,
                    1,
                    &[refers],
                    &tinting(&["##"], 0, 0, 32),
                ),
            ]
            .concat()
        };
        let good = [0, 3, 1, 0, 0, 0, 1, 1, 2, 3];
        let bad = [0, 3, 1, 0, 0, 0, 2, 1, 2, 3];
        assert_eq!(tinted(&stream(&good, 1), (3, 1), 1 << 20).0, ["bba"]);
        let dangling = [
            Jbig2Refusal::DanglingReference,
            Jbig2Refusal::GenericRegionRefused,
        ];
        for (palette, refers, expect) in [
            (
                &bad[..],
                1u32,
                [&[Jbig2Refusal::ColourPaletteMismatch][..], &dangling].concat(),
            ),
            (&good, 9, dangling.to_vec()),
        ] {
            let stream = stream(palette, refers);
            let (rows, _, refusals) = tinted(&stream, (3, 1), 1 << 20);
            assert_eq!(rows, ["..a"], "the region before it");
            assert_eq!(refusals, expect);
            assert_eq!(rows_of(&stream, (3, 1)).0, ["###"]);
        }
        // An id that no palette has, of a region that refers to none.
        let past = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(3, 1, 0)),
            header(
                1,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &tinting(&["#"], 0, 0, 32),
            ),
        ]
        .concat();
        let mut refusals = Vec::new();
        assert!(decode_coloured(&past, &params, 1 << 20, &mut refusals).is_err());
        assert_eq!(refusals[0], Jbig2Refusal::ColourIndexOutOfRange);
    }

    /// The colours are inside the output ceiling with the rows, two bytes a pixel
    /// beside a bit: at one byte fewer the region is its shape, and says so. So
    /// is the byte a pixel that a text region takes while it is drawn. And they
    /// are inside the decode's budget, which a coloured region spends more of.
    #[test]
    fn the_colours_of_a_page_are_inside_its_ceiling() {
        let stream = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 2, 0)),
            header(
                1,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &tinting(&["##"], 0, 0, 4),
            ),
        ]
        .concat();
        // Two rows of a byte, and sixteen pixels of two.
        let (rows, colours, refusals) = tinted(&stream, (8, 2), 34);
        assert_eq!((&rows[0][..], colours.len()), ("aa......", 1));
        assert_eq!(refusals, []);
        let (rows, colours, refusals) = tinted(&stream, (8, 2), 33);
        assert_eq!((&rows[0][..], colours.len()), ("##......", 0));
        let expect = [Jbig2Refusal::RegionTooLarge, Jbig2Refusal::ColourExtension];
        assert_eq!(refusals, expect);

        // Four rows of a byte each and thirty-two pixels.
        let one = [(
            3,
            vec![Instance {
                id: 0,
                gap: None,
                t: 0,
            }],
        )];
        let mut region = text_region_segment(8, 4, corner::TOPLEFT, 1, 1, &[0], &one);
        region[16] = 0x08;
        region.extend_from_slice(&[1, 1, 0, 0, 0, 1, 1, 6, 0, 0, 0, 12]);
        let dictionary = symbol_dictionary_data(&[&[&["#"]]], 0);
        let stream = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 4, 0)),
            header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary),
            header_referring(2, kind::IMMEDIATE_TEXT_REGION, 1, &[1], &region),
        ]
        .concat();
        assert_eq!(tinted(&stream, (8, 4), 4 + 64).0[0], "...a....");
        for ceiling in [31, 4 + 63] {
            let (rows, _, refusals) = tinted(&stream, (8, 4), ceiling);
            assert_eq!(rows[0], "...#....");
            assert_eq!(refusals, expect);
        }

        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 64,
            work_ceiling: Some(64 * 64),
        };
        let row = "#".repeat(64);
        let region = tinting(&[&row[..]; 64], 0, 0, 4);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(64, 64, 0));
        for number in 1..=12 {
            stream.extend(header(number, kind::IMMEDIATE_GENERIC_REGION, 1, &region));
        }
        let spent = |coloured: bool| {
            let mut refusals = Vec::new();
            match coloured {
                true => drop(decode_coloured(&stream, &params, 1 << 20, &mut refusals)),
                false => drop(decode_attributed(&stream, &params, 1 << 20, &mut refusals)),
            }
            refusals.contains(&Jbig2Refusal::WorkCap)
        };
        // Sixteen times the page's pixels, of which twelve regions of its size
        // take twelve, and twice that where each is gone over again.
        assert_eq!(MAX_JBIG2_WORK_MULTIPLE, 16);
        assert!(!spent(false) && spent(true));
    }

    /// Neither a region that waits to be refined, which 7.4.7 does in black and
    /// white, nor one of an unknown length, whose colour 6.2.7 finds by the length
    /// its header has, keeps its colour, and each says so.
    #[test]
    fn a_region_that_cannot_keep_its_colour_says_so() {
        let waiting = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(3, 1, 0)),
            header(
                1,
                kind::INTERMEDIATE_GENERIC_REGION,
                1,
                &tinting(&["###"], 0, 0, 4),
            ),
            header(
                2,
                kind::IMMEDIATE_GENERIC_REGION,
                1,
                &replacing(&bitmap_from(&["#.."]), 0, 0),
            ),
        ]
        .concat();
        let (rows, colours, refusals) = tinted(&waiting, (3, 1), 1 << 20);
        assert_eq!((rows, colours), (vec!["#..".to_owned()], vec![]));
        assert_eq!(refusals, [Jbig2Refusal::ColourExtension]);

        // 7.2.7: the region ends in its own row count, and its header has no
        // length.
        let mut endless = replacing(&bitmap_from(&["#.#"]), 0, 0);
        endless[16] |= 0x08;
        endless.extend_from_slice(&1u32.to_be_bytes());
        let mut endless = header(2, kind::IMMEDIATE_GENERIC_REGION, 1, &endless);
        endless[7..11].copy_from_slice(&u32::MAX.to_be_bytes());
        let page = header(0, kind::PAGE_INFORMATION, 1, &page_info(3, 1, 0));
        let red = tinting(&["###"], 0, 0, 4);
        let red = header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &red);
        // What it paints is in no colour that is known, that of what it covers
        // least of all.
        for (under, expect) in [(&[][..], "#.#"), (&red, "#a#")] {
            let stream = [&page[..], under, &endless].concat();
            let (rows, _, refusals) = tinted(&stream, (3, 1), 1 << 20);
            assert_eq!(rows, [expect]);
            assert_eq!(refusals, [Jbig2Refusal::ColourExtension]);
        }
    }

    /// The two streams of `fuzz/corpus/jbig2` that have colours, for a page of
    /// eight by eight: generic regions over each other and over a black one, with
    /// two palettes; and a text region of four instances.
    fn coloured_seeds() -> [(&'static str, Vec<u8>); 2] {
        let page = header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 8, 0x80));
        let first = [2, 3, 1, 0, 0, 0, 2, 1, 2, 3, 4, 5, 6];
        let second = [4, 3, 2, 0, 0, 0, 1, 0, 7, 0, 8, 0, 9];
        let block = ["######", "######", "##..##", "##..##"];
        let generic = kind::IMMEDIATE_GENERIC_REGION;
        let regions = [
            page.clone(),
            header(1, kind::COLOUR_PALETTE, 1, &first),
            header(2, kind::COLOUR_PALETTE, 1, &second),
            header(3, generic, 1, &replacing(&bitmap_from(&block), 0, 0)),
            header(4, generic, 1, &tinting(&block, 2, 1, 16)),
            header_referring(5, generic, 1, &[1, 2], &tinting(&["####"; 3], 1, 4, 34)),
            header_referring(6, generic, 1, &[2, 1], &tinting(&["##"; 6], 5, 2, 34)),
        ];
        let dictionary = symbol_dictionary_data(&[&[&["##", "#."]]], 0);
        let gaps = [None, Some(0), Some(0), Some(1)];
        let placed = gaps.map(|gap| Instance { id: 0, gap, t: 0 });
        let strips = [(0, placed.into_iter().collect::<Vec<_>>())];
        let mut text = text_region_segment(8, 2, corner::TOPLEFT, 1, 1, &[0], &strips);
        text[16] = 0x08 | 4;
        text.extend_from_slice(&[1, 1, 0, 0, 0, 4, 2, 6, 0, 0, 2, 32, 0, 0, 0, 16]);
        let text = [
            page,
            header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary),
            header(2, kind::COLOUR_PALETTE, 1, &first),
            header_referring(3, kind::IMMEDIATE_TEXT_REGION, 1, &[1, 2], &text),
        ];
        // The target's first byte: a page of eight by eight, and no globals.
        let seed = |segments: &[Vec<u8>]| [&[0b0101][..], &segments.concat()].concat();
        [
            ("coloured-generic-regions", seed(&regions)),
            ("coloured-text-region", seed(&text)),
        ]
    }

    /// The seeds decode to the colours they are there for, with nothing refused,
    /// and the committed files are them.
    #[test]
    fn the_coloured_seeds_reach_their_colours() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/corpus/jbig2");
        for ((name, seed), count) in coloured_seeds().into_iter().zip([3, 2]) {
            let (_, colours, refusals) = tinted(&seed[1..], (8, 8), 1 << 16);
            assert_eq!((colours.len(), refusals), (count, vec![]), "{name}");
            let committed = std::fs::read(std::path::Path::new(dir).join(name));
            assert_eq!(committed.ok(), Some(seed), "{name}: run the writer below");
        }
    }

    #[test]
    #[ignore = "writes two files of fuzz/corpus/jbig2, which are committed"]
    fn write_the_coloured_seeds() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fuzz/corpus/jbig2");
        for (name, seed) in coloured_seeds() {
            std::fs::write(std::path::Path::new(dir).join(name), seed).expect("a seed is written");
        }
    }

    /// **A file of a coloured region says that it has one** (Amendment 3, D.4.2's
    /// bit 3), and one of none that it has not: `stand_alone` of the two seeds and
    /// of a page whose refinement region has the same bit set, which means nothing
    /// there. The file has the colours that the stream has.
    #[test]
    fn a_file_of_a_coloured_region_says_so_in_its_header() {
        let flags = |stream: &[u8]| {
            let file = super::stand_alone(stream, &[]).expect("a file");
            assert_eq!(file[..8], FILE_HEADER);
            (file[8], tinted(&file, (8, 8), 1 << 16).0)
        };
        for (name, seed) in coloured_seeds() {
            let (own, _, _) = tinted(&seed[1..], (8, 8), 1 << 16);
            assert_eq!(flags(&seed[1..]), (0x09, own), "{name}");
        }
        let plain = replacing(&bitmap_from(&["#"]), 0, 0);
        let mut refining = plain.clone();
        refining[16] |= 0x08;
        let stream = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 8, 0)),
            header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &plain),
            header(2, kind::IMMEDIATE_REFINEMENT_REGION, 1, &refining),
        ]
        .concat();
        assert_eq!(flags(&stream).0, 0x01);
    }

    /// A page without a coloured region is its rows, and nothing beside them; and
    /// a segment type that T.88 has no name for is named by its number.
    #[test]
    fn a_page_of_black_and_white_has_no_colours() {
        let region = replacing(&bitmap_from(&["#.#"]), 0, 0);
        let stream = [
            header(0, kind::PAGE_INFORMATION, 1, &page_info(3, 1, 0)),
            header(1, 55, 1, &[1, 2, 3]),
            header(2, kind::IMMEDIATE_GENERIC_REGION, 1, &region),
        ]
        .concat();
        let params = Jbig2Params {
            globals: &[],
            width: 3,
            height: 1,
            work_ceiling: None,
        };
        let mut refusals = Vec::new();
        let page = decode_coloured(&stream, &params, 1 << 20, &mut refusals).expect("a page");
        assert_eq!(page.rows, [0b1010_0000]);
        assert!(page.indices.is_empty() && page.colours.is_empty());
        assert_eq!(refusals, [Jbig2Refusal::UnhandledSegmentType(55)]);
    }

    /// A file whose only dictionary is too short to read refuses, and says so,
    /// rather than drawing the page its text region could not place.
    #[test]
    fn a_symbol_dictionary_file_refuses_and_says_so() {
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(64, 56, 0));
        stream.extend(header(1, kind::SYMBOL_DICTIONARY, 1, &[0u8; 4]));
        stream.extend(header(2, kind::IMMEDIATE_TEXT_REGION, 1, &[0u8; 4]));

        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let out = decode(&stream, &params, 1 << 20, &mut warnings);
        assert_eq!(out, Err(FilterError::Unsupported(Capability::Jbig2)));
        assert!(warnings.contains(&Warning::Jbig2SegmentSkipped));
    }

    /// A globals stream's segments are read, and read *first*.
    #[test]
    fn globals_segments_are_enumerated_before_the_stream_s_own() {
        let globals = header(0, kind::SYMBOL_DICTIONARY, 0, &[0u8; 4]);
        let stream = header(1, kind::PAGE_INFORMATION, 1, &page_info(8, 8, 0));

        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &globals,
            width: 8,
            height: 8,
            work_ceiling: None,
        };
        assert_eq!(
            decode(&stream, &params, 1 << 20, &mut warnings),
            Err(FilterError::Unsupported(Capability::Jbig2))
        );
        assert_eq!(
            warnings,
            vec![Warning::TruncatedInput, Warning::Jbig2SegmentSkipped],
            "the globals' symbol dictionary has to be seen, or a file whose \
             whole payload is shared would refuse without saying why"
        );
        // `TruncatedInput` is the stronger form of what this always
        // asserted. The four bytes here stand in for a dictionary, and
        // while nothing decoded one they were skipped unread; now that
        // clause 6.5 runs, the same bytes are read far enough to be short
        // of an AT pixel. A segment cannot be found truncated without
        // having been reached, so the enumeration order this test is named
        // for is what put it there.
    }

    /// 7.4.8.5 bit 2: a page that starts black.
    ///
    /// The refusal hides the page from a caller, so the bitmap is checked
    /// through the one thing that survives it — a region composited onto it
    /// arrives in the next milestone, so for now the fill is checked where it
    /// happens.
    #[test]
    fn the_page_default_pixel_value_starts_the_page_black() {
        let mut page = Page {
            intermediate: BTreeMap::new(),
            symbols: BTreeMap::new(),
            retained: BTreeMap::new(),
            tables: BTreeMap::new(),
            patterns: BTreeMap::new(),
            palettes: BTreeMap::new(),
            tints: None,
            declared_content: false,
            seen: BTreeSet::new(),
            refused: BTreeSet::new(),
            bitmap: Bitmap::new(8, 8, 64).expect("eight by eight"),
            number: None,
            regions: 0,
            extent: Jbig2SymbolExtent::default(),
            work: Work::new(64),
        };
        let data = page_info(8, 8, 0x04);
        let segment = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::PAGE_INFORMATION,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let mut warnings = Vec::new();
        page.begin(&segment, &mut warnings);
        assert_eq!(page.bitmap.bits, vec![0xFF; 8], "1 is black (6.2.2)");
        assert_eq!(page.number, Some(1));
        assert!(warnings.is_empty());
    }

    #[test]
    fn a_segment_for_another_page_is_not_composited_onto_this_one() {
        let data = page_info(8, 8, 0);
        let mut page = Page {
            intermediate: BTreeMap::new(),
            symbols: BTreeMap::new(),
            retained: BTreeMap::new(),
            tables: BTreeMap::new(),
            patterns: BTreeMap::new(),
            palettes: BTreeMap::new(),
            tints: None,
            declared_content: false,
            seen: BTreeSet::new(),
            refused: BTreeSet::new(),
            bitmap: Bitmap::new(8, 8, 64).expect("eight by eight"),
            number: None,
            regions: 0,
            extent: Jbig2SymbolExtent::default(),
            work: Work::new(64),
        };
        let mut warnings = Vec::new();
        page.begin(
            &Segment {
                number: 1,
                referred: Vec::new(),
                kind: kind::PAGE_INFORMATION,
                page: 1,
                data: &data,
                unknown_length: false,
            },
            &mut warnings,
        );
        let elsewhere = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::IMMEDIATE_GENERIC_REGION,
            page: 2,
            data: &[],
            unknown_length: false,
        };
        let globalish = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::IMMEDIATE_GENERIC_REGION,
            page: 0,
            data: &[],
            unknown_length: false,
        };
        assert!(!page.owns(&elsewhere));
        assert!(page.owns(&globalish));
    }

    #[test]
    fn a_region_declaring_four_billion_pixels_is_refused_before_allocating() {
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: u32::MAX,
            height: u32::MAX,
            work_ceiling: None,
        };
        let out = decode(&[], &params, 1 << 20, &mut warnings);
        assert_eq!(out, Err(FilterError::Unsupported(Capability::Jbig2)));
        assert_eq!(warnings, vec![Warning::Jbig2RegionTooLarge]);
    }

    /// **A decode that runs its work budget out says so by name.**
    ///
    /// [`Jbig2Refusal::WorkCap`] used to reach a caller as
    /// [`Warning::Jbig2RegionTooLarge`], which is what a caller reads for a
    /// region its ceiling cannot hold, and nothing here is large: a page of
    /// eight by eight painted black 1 025 times under a ceiling of 64 bytes,
    /// eight units a painting with 8 192 to spend.
    #[test]
    fn a_spent_work_budget_is_its_own_warning() {
        let info = page_info(8, 8, 0x04);
        let stream: Vec<u8> = (0..1_025u32)
            .flat_map(|number| header(number, kind::PAGE_INFORMATION, 1, &info))
            .collect();
        let params = Jbig2Params {
            globals: &[],
            width: 8,
            height: 8,
            work_ceiling: None,
        };
        let mut warnings = Vec::new();
        let out = decode(&stream, &params, 64, &mut warnings);
        assert_eq!(out, Err(FilterError::Unsupported(Capability::Jbig2)));
        assert!(
            warnings.contains(&Warning::Jbig2BudgetSpent),
            "{warnings:?}"
        );
        assert!(
            !warnings.contains(&Warning::Jbig2RegionTooLarge),
            "nothing was too large: {warnings:?}"
        );
        assert_eq!(Warning::Jbig2BudgetSpent.as_str(), "jbig2-budget-spent");
    }

    /// **[`Jbig2Params::work_ceiling`] tightens the budget and never loosens
    /// it.**
    ///
    /// The engine's output ceiling is 128 MiB for every image, so it names a
    /// work ceiling per image instead, and the decode spends
    /// [`MAX_JBIG2_WORK_MULTIPLE`] times the smaller of the two. Counted in
    /// paintings of an eight-by-eight page, eight units each:
    /// - a work ceiling of 64 pixels under a ceiling of 1 MiB is 1 024 units,
    ///   so 128 paintings decode and 129 are refused;
    /// - a work ceiling of 2^30 pixels under a ceiling of 64 bytes is still
    ///   the 8 192 units the ceiling holds, so 1 024 decode and 1 025 do not;
    /// - and `None` is the output ceiling's, as it always was.
    #[test]
    fn a_work_ceiling_tightens_the_budget_and_never_loosens_it() {
        let info = page_info(8, 8, 0x04);
        let paintings = |count: u32| -> Vec<u8> {
            (0..count)
                .flat_map(|number| header(number, kind::PAGE_INFORMATION, 1, &info))
                .collect()
        };
        let refused = |count: u32, ceiling: usize, work_ceiling: Option<u64>| {
            let params = Jbig2Params {
                globals: &[],
                width: 8,
                height: 8,
                work_ceiling,
            };
            let mut refusals = Vec::new();
            let _ = decode_measured(&paintings(count), &params, ceiling, &mut refusals);
            refusals.contains(&Jbig2Refusal::WorkCap)
        };
        for (ceiling, work_ceiling, fits) in [
            (1 << 20, Some(64), 128),
            (64, Some(1 << 30), 1_024),
            (64, None, 1_024),
        ] {
            assert!(
                !refused(fits, ceiling, work_ceiling),
                "{fits} paintings under {ceiling} bytes and {work_ceiling:?} were refused"
            );
            assert!(
                refused(fits + 1, ceiling, work_ceiling),
                "{} paintings under {ceiling} bytes and {work_ceiling:?} were not",
                fits + 1
            );
        }
    }

    /// Both halves of the bound, because they catch on different targets.
    ///
    /// `checked_mul` is what saves a 32-bit `usize` — wasm32 is a first-class
    /// target here — where `2^32 / 8 * 2^32` does not fit at all. On a 64-bit
    /// one it fits comfortably, as two exabytes, and only the ceiling refuses
    /// it. A test that asserted the multiply alone would pass on wasm and
    /// prove nothing on the machine most of this is built on.
    #[test]
    fn packed_size_refuses_what_it_cannot_multiply_or_cannot_afford() {
        assert_eq!(packed_size(8, 2, 1024), Some(2));
        assert_eq!(packed_size(9, 2, 1024), Some(4));
        assert_eq!(packed_size(0, 2, 1024), None);
        assert_eq!(packed_size(8, 0, 1024), None);
        assert_eq!(packed_size(64, 64, 100), None, "past the ceiling");
        assert_eq!(
            packed_size(u32::MAX, u32::MAX, 1 << 28),
            None,
            "2^32 by 2^32 must not reach an allocator on any target"
        );
        #[cfg(target_pointer_width = "32")]
        assert_eq!(packed_size(u32::MAX, u32::MAX, usize::MAX), None);
    }

    /// **The milestone.** T.88 Annex H.1's arithmetically coded generic
    /// region — template 0, TPGDON on, the nominal AT pixels written out in
    /// full — against the picture the annex publishes for it.
    ///
    /// Nine bytes of coded data for 2 376 pixels, which is what makes this
    /// worth having: almost every row runs through 6.2.5.7's
    /// typical-prediction path, so the picture only appears at all if the
    /// coder, the template's pixel *set*, the AT positions, TPGDON's row copy
    /// and the composition coordinates are all right at once.
    ///
    /// Measured, by injection, against what it does and does not catch:
    /// inverting the polarity, dropping a row of the Qe table and ignoring
    /// the TPGDON flag each fail it. Transposing two context bits and moving
    /// the pseudo-context to `0x9B24` do not — see
    /// [`Self::template_0_context_bits_match_the_figure`]. Knowing which is
    /// which is the difference between a fixture and a fixture one believes.
    #[test]
    fn annex_h_generic_region_decodes_to_its_published_bitmap() {
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let bits = decode(&ANNEX_H[PAGE_2], &params, 1 << 20, &mut warnings)
            .expect("the page carries a generic region, so it is not refused");

        let page = picture(&bits, 64, 56);
        assert_eq!(annex_h_generic_region(&ANNEX_H[PAGE_2]), ANNEX_H_REGION);

        // And nothing outside the region was touched. The halftone region on
        // this page now draws -- inside the frame, which is why the assertion
        // above is against the region's own decode -- but the text region is
        // still missing, because it refers to a dictionary that belongs to
        // page 1.
        assert!(
            page[0..11].iter().all(|row| !row.contains('#')),
            "a region composited above the coordinates its segment named"
        );
        assert!(
            page[11..55].iter().all(|row| !row[0..4].contains('#')),
            "a region composited left of the coordinates its segment named"
        );
        assert!(
            warnings.contains(&Warning::Jbig2VariantSkipped),
            "the text region on this page refers to page 1's dictionary and is \
             missing from it, and ruling 10 wants that recorded"
        );
    }

    /// The region segment data of whichever generic region a page of
    /// [`ANNEX_H`] carries, split into its 7.4.6 fields.
    ///
    /// Lifted out of the one authoritative copy of the annex rather than
    /// transcribed a second time, for the reason [`ANNEX_H`]'s own header
    /// gives: a sub-stream that disagreed with the whole would be a
    /// transcription error nothing could catch.
    fn annex_h_region_fields(page: &[u8]) -> (RegionInfo, u8, Vec<u8>) {
        let mut warnings = Vec::new();
        let segments = segments(page, &mut warnings);
        let segment = segments
            .iter()
            .find(|segment| {
                matches!(
                    segment.kind,
                    kind::IMMEDIATE_GENERIC_REGION | kind::IMMEDIATE_LOSSLESS_GENERIC_REGION
                )
            })
            .expect("the page carries a generic region");
        let mut reader = Reader::new(segment.data);
        let info = RegionInfo::read(&mut reader).expect("seventeen bytes of 7.4.1");
        let flags = reader.u8().expect("7.4.6.2's flags");
        (info, flags, reader.rest().to_vec())
    }

    /// **ITU-T T.6, adjudicated by ITU-T T.88.** Annex H.1's page 1 codes the
    /// frame as MMR — T.6 two-dimensional coding with none of 7.4.6's framing
    /// around it (T.88 6.2.6) — and segment 4 carries the 26 bytes it produced.
    /// The same annex publishes the picture as [`ANNEX_H_REGION`].
    ///
    /// **Both halves of this comparison are the standard's**, which is the
    /// whole point. A round trip through [`crate::ccitt_decode`] would say
    /// only that an encoder and a decoder written in the same room agree; this
    /// says the encoder emits the bits a body that is not this repository
    /// emitted for a bitmap that body also published. Every part of T.6 §2.2
    /// that the frame reaches is pinned at once: pass mode (the two black rows
    /// below the frame's interior), horizontal mode with its two run-length
    /// codes (the frame's first row and the first interior row), vertical mode
    /// V(0) (every repeated row), the imaginary all-white reference line of
    /// §2.2.1, and §2.2.5.1's rule that the first run on a line is measured
    /// from before the first element.
    ///
    /// What it does **not** pin is named rather than left implied: no run here
    /// is longer than 54 pixels, so not one make-up code of T.4 Table 3a or 3b
    /// is exercised by these bytes. Those are held by
    /// [`super::super::ccitt::tests::the_run_tables_are_itu_t_t_4_s_own`],
    /// which asserts every entry against the published tables directly, and by
    /// the long-run round trips beside it.
    ///
    /// EOFB is off because the annex's segment carries none: T.88 6.2.6 gives
    /// the row count in the region header, so the terminator has nothing to
    /// say. The trailing four zero bits of the last byte are §2.4.1.2's pad.
    #[test]
    fn annex_h_mmr_region_re_encodes_to_the_published_bytes() {
        let (info, flags, published) = annex_h_region_fields(&ANNEX_H[PAGE_1]);
        assert_eq!(flags & 0x01, 1, "page 1's generic region is the MMR one");
        assert_eq!((info.width, info.height), (54, 44));

        let source = bitmap_from(&ANNEX_H_REGION);
        let coded = crate::ccitt_g4_encode(&crate::CcittSource {
            columns: info.width,
            rows: info.height,
            // JBIG2's own sense, 6.2.2, which is what `bitmap_from` packs.
            black_is_1: true,
            stride: source.stride,
            end_of_block: false,
            data: &source.bits,
        })
        .expect("the annex's own dimensions describe an image");

        assert_eq!(
            coded, published,
            "T.88 Annex H.1 segment 4 did not re-encode; the G4 coder is not \
             T.6's and no round trip built on it means anything"
        );
    }

    /// **ITU-T T.88 Annex H.1 segment 11, from the other side.**
    ///
    /// The companion to [`Self::annex_h_generic_region_decodes_to_its_published_bitmap`]
    /// and the strongest thing available to this row: the annex publishes a
    /// bitmap *and* the nine bytes its own encoder produced for that bitmap at
    /// template 0 with TPGDON on and the nominal AT pixels. Encoding the
    /// published picture and comparing against the published bytes leaves an
    /// encoder nowhere to hide — the MQ registers, `BYTEOUT`'s carry and 0xFF
    /// stuffing, `FLUSH`'s trailing `FF AC`, *which* pixels template 0 reads,
    /// and 6.2.5.7's SLTP rule are all in them.
    ///
    /// That last one is worth naming, because it is the one place T.88 leaves
    /// an encoder a legitimate choice. TPGDON codes one decision a row saying
    /// whether this row repeats the last; an encoder is *permitted* to answer
    /// "no" on a row that does repeat and code its pixels out in full, and the
    /// result decodes to the same picture. It would not produce these bytes.
    /// So this test pins the canonical choice — toggle whenever typicality
    /// changes — and what makes that legitimate to assert is that the annex
    /// made it too, on this image, at this template.
    ///
    /// **What these bytes do not pin is the context numbering, and that was
    /// measured rather than argued.** Two injections on 15 September 2026,
    /// each run as `cargo test --no-fail-fast -p tinker-pdf-filters`:
    /// transposing template 0's context bits 8 and 7 — `p(-1, -1)` and
    /// `p(0, -1)` — and reading `p(-2, -2)` where Figure 8 draws `p(-2, -1)`.
    /// Both left these nine bytes unchanged, left
    /// [`Self::annex_h_generic_region_decodes_to_its_published_bitmap`]
    /// passing, and left every round trip in this module passing. Each fired
    /// exactly one test in the workspace:
    /// [`Self::template_context_bits_match_the_figures`].
    ///
    /// The first is general and the second is this picture's: `mq.rs` records
    /// that a context index is only a label into an array whose slots all
    /// start identical, so *any* bijection of the numbering is invisible to a
    /// coder — and a published bitstream is what a coder produced, so it
    /// cannot see one either. The second is narrower: the annex's frame
    /// repeats its rows, so the two neighbours hold the same bit everywhere
    /// TPGDON leaves a row to code at all.
    ///
    /// So the division of labour is worth stating plainly, because the
    /// temptation is to think one published datastream settles everything:
    /// **the annex's bytes adjudicate the coder, the SLTP rule and the pixel
    /// set; T.88's Figures 8 to 11 adjudicate the numbering**, transcribed in
    /// [`Self::template_context_bits_match_the_figures`], which says the same
    /// thing from the decoder's side and was right before this test existed.
    #[test]
    fn annex_h_generic_region_re_encodes_to_the_published_bytes() {
        let (info, flags, mut published) = annex_h_region_fields(&ANNEX_H[PAGE_2]);
        assert_eq!(flags, 0x08, "template 0, TPGDON on, not MMR");
        assert_eq!((info.width, info.height), (54, 44));

        // 7.4.6.3's four AT pairs precede the coded data at template 0, and
        // the annex writes the nominal positions out in full.
        let at: Vec<(i32, i32)> = published
            .drain(..8)
            .collect::<Vec<u8>>()
            .chunks(2)
            .map(|pair| (i32::from(pair[0] as i8), i32::from(pair[1] as i8)))
            .collect();
        assert_eq!(
            at, NOMINAL_AT[0],
            "the annex writes 6.2.5.3's own positions"
        );

        let source = bitmap_from(&ANNEX_H_REGION);
        let coded = crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
            width: info.width,
            height: info.height,
            template: 0,
            tpgdon: true,
            at: NOMINAL_AT[0].map(|(x, y)| (x as i8, y as i8)),
            stride: source.stride,
            data: &source.bits,
        })
        .expect("the annex's own parameters describe a region");

        assert_eq!(
            coded, published,
            "T.88 Annex H.1 segment 11 did not re-encode; template 0's pixel \
             set, the SLTP rule or the MQ coder is not the standard's"
        );
    }

    /// The region lands where 7.4.1 says, not at the origin.
    #[test]
    fn a_region_is_composited_at_the_coordinates_its_segment_names() {
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let bits = decode(&ANNEX_H[PAGE_2], &params, 1 << 20, &mut warnings).expect("decodes");
        let page = picture(&bits, 64, 56);
        assert_eq!(
            page[11], "....######################################################......",
            "the frame's first row starts at x = 4 and is 54 wide"
        );
        assert_eq!(page[10], ".".repeat(64), "row 10 is above the region");
        assert_eq!(page[55], ".".repeat(64), "row 55 is below it");
    }

    /// **Annex H codes the same two symbols both ways, and they come out
    /// identical.** This is the standard adjudicating the Huffman variant.
    ///
    /// Segment 2 carries them with `SDHUFF = 1` — height classes, a collective
    /// bitmap, and Tables B.1, B.2 and B.4 — and segment 9 carries them with
    /// `SDHUFF = 0`, through the MQ coder and Annex A's integer decoders. The
    /// two share no code below `Segment`, so agreeing on the exact pixels of a
    /// 'c' and an 'a' is not something a wrong prefix length can do by
    /// accident: a table off by one bit desynchronises the reader and produces
    /// noise, not a glyph.
    ///
    /// It matters because the tables in this module are **reconstructed**
    /// rather than transcribed from a copy of T.88, and this is what stands in
    /// for the transcription. What it covers is exactly the dictionary: B.1's
    /// sizes, B.2's width deltas, B.4's height deltas, 6.5.9's collective
    /// bitmap and 6.5.10's export runs. The text region's own three tables are
    /// **not** covered by it — see the note below.
    #[test]
    fn annex_h_codes_the_same_symbols_two_ways() {
        let all = segments(&ANNEX_H[13..682], &mut Vec::new());
        let decode_of = |number: u32| {
            let segment = all
                .iter()
                .find(|s| s.number == number)
                .expect("the segment");
            let mut warnings = Vec::new();
            let symbols = symbol_dictionary(
                segment,
                &[],
                &[],
                None,
                &mut None,
                &mut test_page(1 << 20),
                &mut warnings,
            )
            .expect("a symbol dictionary");
            assert!(warnings.is_empty(), "segment {number}: {warnings:?}");
            symbols
        };

        let huffman = decode_of(2);
        let arithmetic = decode_of(9);
        assert_eq!(huffman.len(), 2, "the annex puts two symbols in each");
        assert_eq!(
            huffman, arithmetic,
            "the Huffman and arithmetic symbol dictionaries disagree, which \
             means a reconstructed Annex B table is wrong"
        );

        // And they are glyphs rather than noise, said as a shape so a failure
        // shows what came out instead of a byte count.
        assert_eq!(
            (huffman[0].width, huffman[0].height),
            (6, 6),
            "the annex's symbols are six by six"
        );
    }

    /// **The generic region is coded both ways and both agree**, pixel for
    /// pixel, against the picture the annex publishes.
    ///
    /// One goes through [`T6Rows`] and the T.6 mode codes; the other through
    /// the MQ coder and template 0. For them to agree on the region by
    /// accident is not a thing that happens.
    ///
    /// # What this test used to claim, and why it stopped
    ///
    /// It compared the two pages *whole* — and passed, which looked like the
    /// strongest assertion in the file. It was not: both pages' text regions
    /// were being skipped, so the comparison was over the generic region and
    /// two identical expanses of white. The moment the Huffman variant landed
    /// and page 1's text began to draw, the pages stopped matching, because
    /// **Annex H's three pages do not draw the same text** — page 1 sets one
    /// arrangement of its symbols and page 2 another. Only the generic region
    /// is the same picture twice, and that is now all this claims.
    ///
    /// The cross-check the whole-page comparison was standing in for is
    /// `annex_h_codes_the_same_symbols_two_ways`, which is a real one.
    #[test]
    fn annex_h_codes_one_picture_twice_and_both_ways_agree() {
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let mut mmr_warnings = Vec::new();
        let mmr = decode(&ANNEX_H[PAGE_1], &params, 1 << 20, &mut mmr_warnings)
            .expect("page 1 carries an MMR generic region");
        // Page 2's text region refers to segment 0, which sits on page 0 and is
        // therefore shared: in a PDF it arrives through `/JBIG2Globals`, and
        // here it is the bytes before page 1 begins.
        let shared = Jbig2Params {
            globals: &ANNEX_H[SHARED_DICTIONARY],
            ..params
        };
        let mut arithmetic_warnings = Vec::new();
        let arithmetic = decode(&ANNEX_H[PAGE_2], &shared, 1 << 20, &mut arithmetic_warnings)
            .expect("page 2 carries an arithmetically coded one");

        let _ = (&mmr, &arithmetic);
        assert_eq!(
            annex_h_generic_region(&ANNEX_H[PAGE_1]),
            ANNEX_H_REGION,
            "the MMR region does not match the annex's published picture"
        );
        assert_eq!(
            annex_h_generic_region(&ANNEX_H[PAGE_2]),
            ANNEX_H_REGION,
            "the arithmetic region does not match the annex's published picture"
        );
        assert!(!mmr_warnings.contains(&Warning::TruncatedInput));
        assert!(!arithmetic_warnings.contains(&Warning::TruncatedInput));
    }

    /// The whole file, file header and all, the way a producer that pasted a
    /// standalone JBIG2 into a PDF stream would deliver it.
    ///
    /// D.4's sequential organisation puts page 1 first, so this is the MMR
    /// page again — reached this time through the eight-byte identifier and
    /// the page count rather than by slicing.
    #[test]
    fn the_whole_annex_h_file_decodes_its_first_page() {
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 64,
            height: 56,
            work_ceiling: None,
        };
        let bits = decode(&ANNEX_H, &params, 1 << 20, &mut warnings).expect("page 1 decodes");
        let page = picture(&bits, 64, 56);
        assert_eq!(annex_h_generic_region(&ANNEX_H[PAGE_1]), ANNEX_H_REGION);
        assert_eq!(
            region_window(&page)[0],
            ANNEX_H_REGION[0],
            "the frame's first row is on the page where 7.4.1 puts it"
        );
    }

    /// An MMR region whose data is not T.6 at all decodes no row, so it is
    /// not a region.
    ///
    /// The refusal's sharpest edge: a region that *was* recognised and *was*
    /// sized and produced nothing is the one case where counting it before
    /// decoding it hands back a plausible blank page.
    #[test]
    fn an_mmr_region_that_decodes_no_row_is_not_a_region() {
        let mut data = Vec::new();
        data.extend_from_slice(&16u32.to_be_bytes()); // width
        data.extend_from_slice(&16u32.to_be_bytes()); // height
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        data.push(0); // OR
        data.push(0x01); // MMR
        data.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);

        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(16, 16, 0));
        stream.extend(header(1, kind::IMMEDIATE_GENERIC_REGION, 1, &data));

        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: 16,
            height: 16,
            work_ceiling: None,
        };
        assert_eq!(
            decode(&stream, &params, 1 << 20, &mut warnings),
            Err(FilterError::Unsupported(Capability::Jbig2))
        );
        assert!(warnings.contains(&Warning::Jbig2SegmentSkipped));
    }

    /// 6.2.5.3's nominal AT positions, which Annex H.1 writes out explicitly
    /// and every other test here relies on.
    #[test]
    fn nominal_at_pixels_are_the_ones_the_standard_draws() {
        assert_eq!(NOMINAL_AT[0], [(3, -1), (-3, -1), (2, -2), (-2, -2)]);
        assert_eq!(NOMINAL_AT[1][0], (3, -1));
        assert_eq!(NOMINAL_AT[2][0], (2, -1));
        assert_eq!(NOMINAL_AT[3][0], (2, -1));
    }

    /// 6.2.5.7's pseudo-contexts, and that each fits the template it belongs
    /// to.
    ///
    /// The second half is what makes this more than a transcription check: a
    /// pseudo-context outside its own template's context array would index
    /// past the end, and [`MqDecoder::decode_at`] answers 0 there rather than
    /// panicking — so the failure would be a decoder that quietly never sees
    /// a typical row.
    #[test]
    fn tpgdon_pseudo_contexts_are_the_values_the_standard_fixes() {
        assert_eq!(tpgdon_context(0), 0x9B25);
        assert_eq!(tpgdon_context(1), 0x0795);
        assert_eq!(tpgdon_context(2), 0x00E5);
        assert_eq!(tpgdon_context(3), 0x0195);
        for template in 0..4u8 {
            assert!(
                tpgdon_context(template) < (1 << template_bits(template)),
                "template {template}'s pseudo-context is outside its own array"
            );
        }
    }

    /// T.88 Figures 8 to 11, transcribed pixel by pixel, for all four
    /// templates.
    ///
    /// **No datastream can replace this test, and finding that out is the
    /// reason it is written this way.** Relabelling the context bits is a
    /// bijection on the context array; every state starts identical, so an
    /// encoder's slot histories and a decoder's stay in step under any
    /// permutation. Transposing bits 0 and 1 was injected here: Annex H.1
    /// still decoded to its published picture byte for byte, and every
    /// round-trip below still passed. Only this assertion moved.
    ///
    /// **Re-measured 15 September 2026, now that the encoder is shipped and
    /// [`Self::annex_h_generic_region_re_encodes_to_the_published_bytes`]
    /// compares against the annex's own nine bytes from the other side.** The
    /// conclusion is unchanged and that is the finding: transposing bits 8 and
    /// 7, and reading `p(-2, -2)` where the figure draws `p(-2, -1)`, each
    /// still fired this test and nothing else in the workspace. A published
    /// bitstream is produced by a coder, so it is blind to a relabelling in
    /// exactly the way a round trip is.
    ///
    /// That does not make the order cosmetic, because 6.2.5.7's
    /// pseudo-context is a *literal* slot number. Once TPGDON is on, the SLTP
    /// decision shares the array with whichever neighbourhood the numbering
    /// puts at `0x9B25` -- so the numbering stops being a free choice and
    /// becomes part of what the encoder agreed to.
    ///
    /// It pins two things a permutation cannot hide as well: *which* pixels a
    /// template reads at all, and how many bits it forms. Either of those
    /// wrong destroys any picture at all.
    #[test]
    fn template_context_bits_match_the_figures() {
        // (dx, dy) of the neighbour, and the bit the figure puts it in. The
        // AT entries sit at their nominal positions, which is where the
        // figures draw them.
        let figures: [&[((i32, i32), u32)]; 4] = [
            &[
                ((-1, 0), 0),
                ((-2, 0), 1),
                ((-3, 0), 2),
                ((-4, 0), 3),
                ((3, -1), 4), // A1
                ((2, -1), 5),
                ((1, -1), 6),
                ((0, -1), 7),
                ((-1, -1), 8),
                ((-2, -1), 9),
                ((-3, -1), 10), // A2
                ((2, -2), 11),  // A3
                ((1, -2), 12),
                ((0, -2), 13),
                ((-1, -2), 14),
                ((-2, -2), 15), // A4
            ],
            &[
                ((-1, 0), 0),
                ((-2, 0), 1),
                ((-3, 0), 2),
                ((3, -1), 3), // A1
                ((2, -1), 4),
                ((1, -1), 5),
                ((0, -1), 6),
                ((-1, -1), 7),
                ((-2, -1), 8),
                ((2, -2), 9),
                ((1, -2), 10),
                ((0, -2), 11),
                ((-1, -2), 12),
            ],
            &[
                ((-1, 0), 0),
                ((-2, 0), 1),
                ((2, -1), 2), // A1
                ((1, -1), 3),
                ((0, -1), 4),
                ((-1, -1), 5),
                ((-2, -1), 6),
                ((1, -2), 7),
                ((0, -2), 8),
                ((-1, -2), 9),
            ],
            &[
                ((-1, 0), 0),
                ((-2, 0), 1),
                ((-3, 0), 2),
                ((-4, 0), 3),
                ((2, -1), 4), // A1
                ((1, -1), 5),
                ((0, -1), 6),
                ((-1, -1), 7),
                ((-2, -1), 8),
                ((-3, -1), 9),
            ],
        ];

        for (template, places) in figures.iter().enumerate() {
            let template = template as u8;
            let at = NOMINAL_AT[template as usize];
            assert_eq!(
                places.len(),
                template_bits(template),
                "template {template} forms {} context bits and its figure                  names {} pixels; one of the two is wrong",
                template_bits(template),
                places.len()
            );
            for ((dx, dy), bit) in places.iter().copied() {
                let mut bitmap = Bitmap::new(16, 16, 1 << 10).expect("small");
                bitmap.set((8 + dx) as u32, (8 + dy) as u32, 1);
                assert_eq!(
                    context(&bitmap, template, &at, 8, 8),
                    1 << bit,
                    "template {template}: the pixel at ({dx}, {dy}) belongs                      in bit {bit}"
                );
            }
        }
    }

    /// **The milestone.** Every template puts a hand-built picture back
    /// exactly as it went in, through the encoder Annex H.2 pins.
    #[test]
    fn every_template_round_trips_a_hand_built_region() {
        for template in 0..4u8 {
            assert_eq!(
                round_trip(&SPECIMEN, template, false, NOMINAL_AT[template as usize]),
                SPECIMEN,
                "template {template} did not survive a round-trip"
            );
        }
    }

    /// The same four with typical prediction on.
    ///
    /// [`SPECIMEN`] carries three runs of identical rows, so LTP toggles on
    /// and off several times rather than staying where it started. A decoder
    /// that read the SLTP bit and never acted on it, or acted on it once,
    /// gets a different picture rather than a slightly wrong one.
    #[test]
    fn every_template_round_trips_with_typical_prediction_on() {
        for template in 0..4u8 {
            assert_eq!(
                round_trip(&SPECIMEN, template, true, NOMINAL_AT[template as usize]),
                SPECIMEN,
                "template {template} did not survive TPGDON"
            );
        }
    }

    /// The AT pixels the segment names, rather than the ones 6.2.5.3
    /// nominates.
    ///
    /// This is the assertion that catches an AT pixel left at its default
    /// when the header said otherwise. The encoder used [`CUSTOM_AT`]; a
    /// decoder that fell back to [`NOMINAL_AT`], or read the pairs and threw
    /// them away, forms a different context for every pixel of every row and
    /// the picture does not come back at all.
    #[test]
    fn every_template_round_trips_with_the_at_pixels_the_segment_names() {
        for template in 0..4u8 {
            for tpgdon in [false, true] {
                assert_eq!(
                    round_trip(&SPECIMEN, template, tpgdon, CUSTOM_AT),
                    SPECIMEN,
                    "template {template} ignored its AT pixels (TPGDON {tpgdon})"
                );
            }
        }
    }

    /// **7.4.1 and 7.4.6.2, byte for byte**, on a region that is neither
    /// square nor at the origin.
    ///
    /// Every field of this header is a big-endian `u32` and every one of them
    /// has a wrong version that decodes *something*. A byte-swapped width on a
    /// 40 by 24 region is 671 088 640 and is refused loudly; a byte-swapped
    /// width on a **square** region is the same number the right one is, and a
    /// transposed picture comes back with no complaint at all. So the region
    /// here is deliberately oblong and deliberately displaced, and the bytes
    /// are asserted as bytes rather than only round-tripped.
    ///
    /// The AT count is asserted the same way and for the same reason: 7.4.6.3
    /// writes four pairs at template 0 and one at every other, and writing the
    /// wrong number puts the coded data six bytes out — which decodes as noise
    /// rather than as a slightly wrong picture, and is therefore easy to
    /// mistake for a coder defect.
    #[test]
    fn the_region_segment_header_is_the_fields_seven_four_one_names() {
        let source = bitmap_from(&SPECIMEN);
        let region = |template: u8, tpgdon: bool| {
            crate::jbig2_generic_region_segment(
                &crate::Jbig2GenericSource {
                    width: source.width,
                    height: source.height,
                    template,
                    tpgdon,
                    at: NOMINAL_AT[template as usize].map(|(x, y)| (x as i8, y as i8)),
                    stride: source.stride,
                    data: &source.bits,
                },
                5,
                7,
                // 7.4.1.5's REPLACE, and the high bits of the byte are not
                // part of the field.
                0xF4,
            )
            .expect("a specimen is a region")
        };

        let data = region(0, true);
        assert_eq!(
            &data[..18],
            &[
                0, 0, 0, 40, // width
                0, 0, 0, 24, // height
                0, 0, 0, 5, // x
                0, 0, 0, 7,    // y
                4,    // REPLACE, masked out of 0xF4
                0x08, // template 0, TPGDON on, MMR off
            ],
            "the seventeen bytes of 7.4.1 and the flags of 7.4.6.2"
        );
        assert_eq!(
            &data[18..26],
            &[3, 0xFF, 0xFD, 0xFF, 2, 0xFE, 0xFE, 0xFE],
            "template 0 writes four AT pairs"
        );

        // Template 2's flags are `template << 1` with TPGDON clear, and it
        // writes one pair.
        let data = region(2, false);
        assert_eq!(data[17], 0x04, "template 2, TPGDON off");
        assert_eq!(&data[18..20], &[2, 0xFF], "one AT pair at template 2");

        // And the whole thing is what this crate's own region reader consumes,
        // at the coordinates it named.
        let mut warnings = Vec::new();
        let data = region(0, true);
        let segment = Segment {
            number: 1,
            referred: Vec::new(),
            kind: kind::IMMEDIATE_GENERIC_REGION,
            page: 1,
            data: &data,
            unknown_length: false,
        };
        let (info, bitmap, _) =
            generic_region(&segment, 1 << 20, &mut Work::new(1 << 20), &mut warnings)
                .expect("the region decodes");
        assert_eq!(
            (info.width, info.height, info.x, info.y, info.op),
            (40, 24, 5, 7, 4)
        );
        assert_eq!(picture(&bitmap.bits, bitmap.width, bitmap.height), SPECIMEN);
    }

    /// A stride wider than a row is padding and is not read as pixels.
    ///
    /// The same test `png/encode.rs` and `ccitt.rs` each carry, and it has to
    /// be built rather than found for the same reason: [`Bitmap`] packs at
    /// exactly `width.div_ceil(8)`, so every buffer this crate makes has the
    /// stride equal to the row and a version that ignored the field would be
    /// invisible here forever.
    ///
    /// The padding bytes are `0xFF` — black in JBIG2's sense — so a version
    /// that read them would not merely shift the picture, it would fill it.
    #[test]
    fn a_padded_stride_is_not_read_as_pixels() {
        let rows = ["#..##...", "..####..", "###...##"];
        let packed: Vec<u8> = rows
            .iter()
            .map(|row| {
                row.chars()
                    .enumerate()
                    .fold(0u8, |byte, (x, c)| byte | (u8::from(c == '#') << (7 - x)))
            })
            .collect();
        let mut padded = Vec::new();
        for byte in &packed {
            padded.push(*byte);
            padded.extend_from_slice(&[0xFF, 0xFF]);
        }

        let base = crate::Jbig2GenericSource {
            width: 8,
            height: 3,
            template: 0,
            tpgdon: false,
            at: NOMINAL_AT[0].map(|(x, y)| (x as i8, y as i8)),
            stride: 1,
            data: &packed,
        };
        let tight = crate::jbig2_generic_encode(&base).expect("well formed");
        let loose = crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
            stride: 3,
            data: &padded,
            ..base
        })
        .expect("well formed");
        assert_eq!(tight, loose, "the two padding bytes a row are not pixels");
    }

    /// The bits past `width` in a row's last byte are outside the region, and
    /// 6.2.5.2 says every position outside it reads 0 — so two rasters that
    /// differ only there code identically, and a row of five pixels that ends
    /// in three set padding bits is not a row that repeats itself.
    ///
    /// The second half is what makes this more than tidiness: TPGDON's
    /// typicality test compares packed bytes, and dirty padding would make two
    /// identical rows look different and cost the compression TPGDON exists
    /// for — silently, because the picture would still be right.
    #[test]
    fn padding_bits_past_the_width_are_outside_the_region() {
        let clean = [0b1010_1000u8, 0b1010_1000];
        let dirty = [0b1010_1111u8, 0b1010_1001];
        let base = crate::Jbig2GenericSource {
            width: 5,
            height: 2,
            template: 0,
            tpgdon: true,
            at: NOMINAL_AT[0].map(|(x, y)| (x as i8, y as i8)),
            stride: 1,
            data: &clean,
        };
        assert_eq!(
            crate::jbig2_generic_encode(&base).expect("well formed"),
            crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                data: &dirty,
                ..base
            })
            .expect("well formed"),
        );
    }

    /// Every refusal, each on the input that earns it.
    #[test]
    fn a_region_that_is_not_an_image_is_refused_rather_than_coded() {
        let data = [0u8; 64];
        let base = crate::Jbig2GenericSource {
            width: 8,
            height: 2,
            template: 0,
            tpgdon: false,
            at: NOMINAL_AT[0].map(|(x, y)| (x as i8, y as i8)),
            stride: 1,
            data: &data,
        };
        assert_eq!(
            crate::jbig2_generic_encode(&crate::Jbig2GenericSource { width: 0, ..base }),
            Err(crate::Jbig2EncodeError::BadDimensions {
                width: 0,
                height: 2
            })
        );
        assert_eq!(
            crate::jbig2_generic_encode(&crate::Jbig2GenericSource { height: 0, ..base }),
            Err(crate::Jbig2EncodeError::BadDimensions {
                width: 8,
                height: 0
            })
        );
        assert_eq!(
            crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                template: 4,
                ..base
            }),
            Err(crate::Jbig2EncodeError::BadTemplate(4)),
            "there are four figures and no fifth"
        );
        for (width, height) in [(1 << 31, 1), (1, 1 << 31)] {
            assert_eq!(
                crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                    width,
                    height,
                    ..base
                }),
                Err(crate::Jbig2EncodeError::BadDimensions { width, height }),
                "no template reads past an `i32`"
            );
        }
        // Figure 7's field ends at the pixel being coded: the next one, that
        // one and the one below are not decoded when it is.
        for (x, y) in [(1, 0), (0, 0), (0, 1), (-128, 127)] {
            assert_eq!(
                crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                    at: [(3, -1), (-3, -1), (2, -2), (x, y)],
                    ..base
                }),
                Err(crate::Jbig2EncodeError::BadAdaptivePixel { x, y })
            );
            // Templates 1 to 3 have one adaptive pixel, so the others are not
            // read and are not refused.
            assert!(crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                template: 1,
                at: [(-1, 0), (x, y), (x, y), (x, y)],
                ..base
            })
            .is_ok());
        }
        assert_eq!(
            crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                width: 32,
                stride: 3,
                ..base
            }),
            Err(crate::Jbig2EncodeError::ShortStride {
                stride: 3,
                row_bytes: 4
            })
        );
        let short = [0u8; 1];
        assert_eq!(
            crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
                data: &short,
                ..base
            }),
            Err(crate::Jbig2EncodeError::ShortData { have: 1, need: 2 })
        );
        // A buffer that stops exactly at the last pixel is enough, and the
        // segment builder refuses exactly what the coder refuses.
        let exact = [0u8; 2];
        assert!(crate::jbig2_generic_encode(&crate::Jbig2GenericSource {
            data: &exact,
            ..base
        })
        .is_ok());
        assert_eq!(
            crate::jbig2_generic_region_segment(
                &crate::Jbig2GenericSource {
                    template: 4,
                    ..base
                },
                0,
                0,
                0
            ),
            Err(crate::Jbig2EncodeError::BadTemplate(4))
        );
    }

    /// **Typical prediction earns its bits.** With TPGDON on, a picture whose
    /// rows repeat codes to less than the same picture coded without it, and
    /// both decode to the same pixels.
    ///
    /// This is the property 6.2.5.7 exists for, and it is the one a wrong SLTP
    /// rule breaks without breaking the picture: an encoder that answered
    /// "this row is new" on every row would still round-trip — TPGDON would
    /// simply cost one decision a row and save nothing — so only a size
    /// comparison sees it. The direction it is asserted in matters: "smaller"
    /// is the claim, and a fixed byte count would pin the coder rather than
    /// the rule.
    #[test]
    fn typical_prediction_shortens_a_picture_whose_rows_repeat() {
        let rows: Vec<String> = (0..40)
            .map(|y| {
                if y < 4 {
                    "#.#.#.#.#.#.#.#.".to_string()
                } else {
                    "##....##....##..".to_string()
                }
            })
            .collect();
        let borrowed: Vec<&str> = rows.iter().map(String::as_str).collect();
        let with = generic_region_data(&borrowed, 0, true, NOMINAL_AT[0]);
        let without = generic_region_data(&borrowed, 0, false, NOMINAL_AT[0]);
        assert!(
            with.len() < without.len(),
            "typical prediction cost bytes instead of saving them: {} against {}",
            with.len(),
            without.len()
        );
        assert_eq!(round_trip(&borrowed, 0, true, NOMINAL_AT[0]), borrowed);
    }

    /// A region one row tall, and one a single column wide.
    ///
    /// Every template reads two rows up and as many as four columns either
    /// side, so almost every context here is 6.2.5.2's outside-the-region
    /// rule rather than real pixels. A one-column region is also what the
    /// last stripe of a striped page can degenerate to.
    #[test]
    fn a_region_at_the_edge_of_its_own_dimensions_round_trips() {
        assert_eq!(
            round_trip(&["#.#.#.#."], 0, false, NOMINAL_AT[0]),
            ["#.#.#.#."]
        );
        assert_eq!(
            round_trip(&["#", ".", "#", "#", "."], 2, true, NOMINAL_AT[2]),
            ["#", ".", "#", "#", "."]
        );
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut seed = 0x1234_5678u32;
        for _ in 0..2048 {
            let len = (seed % 96) as usize;
            let mut bytes = Vec::with_capacity(len);
            for _ in 0..len {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bytes.push((seed >> 16) as u8);
            }
            let mut warnings = Vec::new();
            let params = Jbig2Params {
                globals: &bytes,
                width: 32,
                height: 32,
                work_ceiling: None,
            };
            let _ = decode(&bytes, &params, 1 << 16, &mut warnings);
        }
    }

    /// **T.88 Annex H.1's page 3 decodes, and it decodes as text.**
    ///
    /// Page 3 is the annex's refinement page, and reaching this picture needs
    /// every part of clause 6.3 at once: 6.5.8.2.2's single refinement,
    /// 6.5.8.2.1's aggregate — a symbol that is itself a text region —
    /// 6.4.11's per-instance refinement inside the region that draws them, and
    /// both of 6.3.5.3's templates, since the dictionary codes at `SDRTEMPLATE`
    /// 0 and the region at `SBRTEMPLATE` 1.
    ///
    /// The assertion is the whole page rather than a count because the point
    /// is *legibility*: a refinement template wrong in one position leaves the
    /// arithmetic decoder in step for a while and then produces noise, and
    /// noise is what this test exists to tell apart from letters. The third
    /// glyph's descender is the useful detail — it is two rows below the
    /// baseline that everything else sits on, so a decoder that had merely
    /// stayed in step would not have put it there.
    #[test]
    fn annex_h_page_3_decodes_its_refined_text() {
        let params = Jbig2Params {
            globals: &[],
            width: 37,
            height: 8,
            work_ceiling: None,
        };
        let mut warnings = Vec::new();
        let bits = decode(&ANNEX_H[PAGE_3], &params, 1 << 20, &mut warnings)
            .expect("page 3 carries a refined text region");
        assert_eq!(
            picture(&bits, 37, 8),
            [
                ".####....####...####....####....####.",
                "#....#.......#..#...#.......#..#....#",
                "#........#####..#...#...#####..#.....",
                "#.......#....#..#...#..#....#..#.....",
                "#....#..#....#..####...#....#..#....#",
                ".####....#####..#.......#####...####.",
                "................#....................",
                "................#....................",
            ]
        );
        assert!(warnings.is_empty(), "page 3 warned: {warnings:?}");
    }

    /// **6.5.8.2's two roads, told apart by what they produce.**
    ///
    /// Annex H's page 3 dictionary imports one symbol and decodes two, and the
    /// two take different roads: `REFAGGNINST = 1` refines the imported letter
    /// into another letter, and `REFAGGNINST = 2` builds a symbol that is a
    /// whole text region — two instances placed side by side.
    ///
    /// Asserting the bitmaps rather than the count is what makes this evidence.
    /// The aggregate is the pair of the other two, in order and correctly
    /// spaced, which is a coincidence no desynchronised decoder produces.
    #[test]
    fn annex_h_page_3_refines_one_symbol_and_aggregates_another() {
        let all = segments(&ANNEX_H[13..], &mut Vec::new());
        let dictionary = |number: u32| {
            all.iter()
                .find(|segment| segment.number == number)
                .expect("segment")
        };
        let imported = symbol_dictionary(
            dictionary(16),
            &[],
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut Vec::new(),
        )
        .expect("the shared dictionary decodes");
        let mut warnings = Vec::new();
        let exported = symbol_dictionary(
            dictionary(17),
            &imported,
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut warnings,
        )
        .expect("the refining dictionary decodes");

        assert_eq!(exported.len(), 3, "one imported symbol and two new ones");
        // The import, untouched.
        assert_eq!(
            bitmap_rows(&exported[0]),
            [".####.", ".....#", ".#####", "#....#", "#....#", ".#####"]
        );
        // 6.5.8.2.2: a refinement of it, at `IARDX` = `IARDY` = 0.
        assert_eq!(
            bitmap_rows(&exported[1]),
            [".####.", "#....#", "#.....", "#.....", "#....#", ".####."]
        );
        // 6.5.8.2.1: an aggregate of the two above, which is why it is exactly
        // twice as wide plus the two columns between them.
        assert_eq!(
            bitmap_rows(&exported[2]),
            [
                ".####....####.",
                ".....#..#....#",
                ".#####..#.....",
                "#....#..#.....",
                "#....#..#....#",
                ".#####...####.",
            ]
        );
        assert!(warnings.is_empty(), "the dictionary warned: {warnings:?}");
    }

    /// **The refinement context's bit order is a free choice, and this proves
    /// it** — which is the argument [`refinement_context`] rests on.
    ///
    /// A context index only ever names an adaptive state slot: the decoder
    /// reads and writes `state[cx]`, every slot starts identical, and A and C
    /// are global. So relabelling every context through a bijection cannot
    /// change a single decision. Here the same thirteen positions are given to
    /// the decoder in two different orders over the same coded bytes, and the
    /// two bitmaps have to be identical.
    ///
    /// If this ever fails, the file's own bit order has stopped being a
    /// bijection — a position repeated or dropped — and the templates below
    /// are no longer the sets they claim to be.
    #[test]
    fn a_relabelled_refinement_template_decodes_identically() {
        let reference = bitmap_from(&[".####.", ".....#", ".#####", "#....#", "#....#", ".#####"]);
        // Any bytes will do: the claim is that two orders agree, not that
        // either decodes anything in particular.
        let coded: [u8; 24] = [
            0x4F, 0xE7, 0x8D, 0x68, 0x1B, 0xA5, 0x3C, 0x91, 0x07, 0xF2, 0x40, 0x8E, 0xD3, 0x66,
            0xAA, 0x19, 0x5C, 0xB0, 0x27, 0xE1, 0x74, 0x9F, 0x38, 0xC6,
        ];
        let straight = RefineTemplate {
            here: &REFINE_0_HERE,
            there: &REFINE_0_THERE,
            at: Some(NOMINAL_REFINE_AT),
            typical: TPGRON_0,
        };
        // The same set, read in the opposite order within each layer and with
        // the layers swapped over — a different index for every neighbourhood.
        let here: Vec<(i8, i8)> = REFINE_0_HERE.iter().rev().copied().collect();
        let there: Vec<(i8, i8)> = REFINE_0_THERE.iter().rev().copied().collect();
        let relabelled = RefineTemplate {
            here: &here,
            there: &there,
            at: Some(NOMINAL_REFINE_AT),
            typical: TPGRON_0,
        };
        assert_eq!(straight.bits(), relabelled.bits());

        let decode_with = |template: &RefineTemplate<'_>| {
            let mut coder = MqDecoder::new(&coded);
            let mut contexts = MqContexts::new(1 << template.bits());
            let mut into = Bitmap::new(6, 6, 1 << 20).expect("bitmap");
            decode_refinement_into(
                &mut coder,
                &mut contexts,
                template,
                false,
                &reference,
                (0, 0),
                &mut into,
            );
            bitmap_rows(&into)
        };
        assert_eq!(decode_with(&straight), decode_with(&relabelled));
    }

    /// 6.4.11's envelope, for [`huffman_text_region`].
    struct Refinement<'a> {
        /// The picture the instance decodes to, or `None` when `deltas` names
        /// a size that cannot exist — then nothing is coded past `BMSIZE`,
        /// because the decoder refuses before it reads the sub-stream.
        target: Option<&'a Bitmap>,
        /// `(RDW, RDH, RDX, RDY)`.
        deltas: [i32; 4],
        /// B.14 (0) or B.15 (1), for all four of them.
        table: u16,
    }

    /// A **Huffman** text region (7.4.3) placing one instance of the single
    /// symbol its dictionary exported, at `(s, t)`.
    ///
    /// 7.4.3.1.2's other selectors are fixed here: B.6 for `FS`, B.8 for `DS`,
    /// B.11 for `DT` and B.1 for the refinement size.
    ///
    /// **No standard `SBHUFFDT` table can code zero.** B.11, B.12 and B.13 all
    /// begin at 1, so 6.4.5 step 1's initial value is at least one and the
    /// first strip therefore begins at `-SBSTRIPS` or above. This fixture used
    /// to write a zero there and pick whichever table admitted it, which was a
    /// property of a mis-transcribed B.12 rather than of the standard.
    fn huffman_text_region(
        size: (u32, u32),
        (s, t): (i32, i32),
        symbol: &Bitmap,
        refined: Option<Refinement<'_>>,
    ) -> Vec<u8> {
        let mut data = Vec::new();
        // 7.4.1: the region segment information field.
        data.extend_from_slice(&size.0.to_be_bytes());
        data.extend_from_slice(&size.1.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        data.extend_from_slice(&0u32.to_be_bytes());
        data.push(0); // external combination operator: OR
                      // 7.4.3.1.1: SBHUFF, SBREFINE, one strip, TOPLEFT, OR, no
                      // SBDSOFFSET, refinement template 0.
        let flags =
            0x0001u16 | (u16::from(refined.is_some()) << 1) | (u16::from(corner::TOPLEFT) << 4);
        data.extend_from_slice(&flags.to_be_bytes());
        // 7.4.3.1.2's bits 0 to 14.
        let choice = refined.as_ref().map_or(0, |r| r.table);
        // FS, DS and DT all take selector 0 -- B.6, B.8 and B.11.
        let selectors = (choice << 6) | (choice << 8) | (choice << 10) | (choice << 12);
        data.extend_from_slice(&selectors.to_be_bytes());
        // 7.4.3.1.3: the refinement AT pair, present at template 0.
        if refined.is_some() {
            for (dx, dy) in NOMINAL_REFINE_AT {
                data.push(dx as u8);
                data.push(dy as u8);
            }
        }
        data.extend_from_slice(&1u32.to_be_bytes()); // SBNUMINSTANCES

        let mut bits = BitWriter::new();
        write_symbol_id_codes(&mut bits, 1);
        bits.align();

        let (dt, fs, ds) = (table_b11(), table_b6(), table_b8());
        // 6.4.5 steps 1 and 3b: the decoder negates the first value and adds
        // the second, both times SBSTRIPS, which is 1 here. So a 1 followed by
        // `t + 1` puts the strip at `t`, and 1 is the smallest either can be.
        write_huff(&mut bits, &dt, 1);
        write_huff(&mut bits, &dt, t + 1);
        write_huff(&mut bits, &fs, s);
        // The symbol's one-bit code, from the table written above.
        bits.bit(0);
        if let Some(refinement) = &refined {
            // 6.4.11: over Huffman "is this instance refined" is one plain bit.
            bits.bit(1);
            let table = if refinement.table == 0 {
                writer_b14()
            } else {
                writer_b15()
            };
            for delta in refinement.deltas {
                write_huff(&mut bits, &table, delta);
            }
            match refinement.target {
                Some(target) => {
                    assert_eq!(
                        (target.width as i32, target.height as i32),
                        (
                            symbol.width as i32 + refinement.deltas[0],
                            symbol.height as i32 + refinement.deltas[1]
                        ),
                        "RDW and RDH are what size the refined instance"
                    );
                    let layout = refine_template(0, NOMINAL_REFINE_AT);
                    let mut encoder = MqEncoder::new(1usize << layout.bits());
                    let dx = split_offset(target.width, symbol.width, refinement.deltas[2]);
                    let dy = split_offset(target.height, symbol.height, refinement.deltas[3]);
                    encode_refinement(&mut encoder, 0, &layout, symbol, (dx, dy), target);
                    let sub = encoder.flush();
                    // `BMSIZE`, then the sub-stream on the next byte boundary.
                    write_huff(&mut bits, &table_b1(), sub.len() as i32);
                    bits.extend(&sub);
                }
                // The decoder reads `BMSIZE` before it checks the size the
                // deltas name, and refuses there — so there is nothing after it
                // to code.
                None => write_huff(&mut bits, &table_b1(), 0),
            }
        }
        // OOB ends the strip, and the instance count ends the region.
        write_huff_oob(&mut bits, &ds);

        data.extend(bits.finish());
        data
    }

    /// A one-page stream: a dictionary exporting `symbol`, and `region`
    /// referring to it.
    fn text_region_page(size: (u32, u32), symbol: &[&str], region: &[u8]) -> Vec<u8> {
        let class: [&[&str]; 1] = [symbol];
        let classes: [&[&[&str]]; 1] = [&class];
        let dictionary = symbol_dictionary_data(&classes, 0);
        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(size.0, size.1, 0));
        stream.extend(header(1, kind::SYMBOL_DICTIONARY, 1, &dictionary));
        stream.extend(header_referring(
            2,
            kind::IMMEDIATE_TEXT_REGION,
            1,
            &[1],
            region,
        ));
        stream
    }

    /// Decodes a one-page stream, refusing to report a picture that warned.
    fn clean_page(stream: &[u8], size: (u32, u32)) -> Vec<String> {
        let mut warnings = Vec::new();
        let params = Jbig2Params {
            globals: &[],
            width: size.0,
            height: size.1,
            work_ceiling: None,
        };
        let bits = decode(stream, &params, 1 << 20, &mut warnings).expect("the page decodes");
        assert!(warnings.is_empty(), "a clean stream warned: {warnings:?}");
        picture(&bits, size.0, size.1)
    }

    /// How many pixels two pages disagree about.
    ///
    /// The budget is zero, for the reason `crates/tinker-pdf/tests/`'s
    /// `jbig2_refinement.rs` records: a refinement is *defined* as reproducing
    /// its reference where nothing was coded to change, so any non-zero count
    /// is a wrong picture rather than a close one.
    fn disagreements(a: &[String], b: &[String]) -> usize {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.chars().zip(y.chars()).filter(|(p, q)| p != q).count())
            .sum()
    }

    /// The reference letter both Huffman refinement fixtures start from.
    #[rustfmt::skip]
    const HUFF_SYMBOL: [&str; 6] = [
        ".####.",
        "#....#",
        "#.....",
        "#.....",
        "#....#",
        ".####.",
    ];

    /// Eight by seven — `RDW` of 2 and `RDH` of 1 against [`HUFF_SYMBOL`].
    #[rustfmt::skip]
    const HUFF_B14_TARGET: [&str; 7] = [
        "..#####.",
        ".#.....#",
        ".#......",
        ".######.",
        ".#......",
        ".#.....#",
        "..#####.",
    ];

    /// Ten by five — `RDW` of 4 and `RDH` of −1 against [`HUFF_SYMBOL`].
    #[rustfmt::skip]
    const HUFF_B15_TARGET: [&str; 5] = [
        ".########.",
        "#........#",
        "#.####...#",
        "#........#",
        ".########.",
    ];

    /// The same picture coded twice — refined through **B.14** with all four
    /// deltas non-zero, and placed plainly — at 0 pixels different.
    ///
    /// `(RDW, RDH, RDX, RDY)` is `(2, 1, -1, -2)`, which is every one of
    /// B.14's four three-bit lines: −2, −1, 1 and 2. Before this the table's
    /// one-bit code for zero was all any fixture read, and the four deltas were
    /// **refused** rather than decoded, so a wrong prefix length or range low
    /// anywhere else in it broke nothing.
    ///
    /// The comparison page is coded over the *arithmetic* road — a different
    /// dictionary, a different region, a different coder — so agreement is
    /// two roads meeting rather than one road agreeing with itself.
    ///
    /// The instance sits at (2, 3) rather than at the origin so that the bit
    /// reader is **not** on a byte boundary when `BMSIZE` has been read: the
    /// alignment 6.4.11 requires before the arithmetic sub-stream is a fact
    /// this fixture depends on, and a fixture that happened to land aligned
    /// would not notice it going.
    #[test]
    fn a_huffman_text_region_refines_through_b14_with_non_zero_deltas() {
        let symbol = bitmap_from(&HUFF_SYMBOL);
        let target = bitmap_from(&HUFF_B14_TARGET);
        let size = (14u32, 12u32);

        let refined = huffman_text_region(
            size,
            (2, 3),
            &symbol,
            Some(Refinement {
                target: Some(&target),
                deltas: [2, 1, -1, -2],
                table: 0,
            }),
        );
        let refined = clean_page(&text_region_page(size, &HUFF_SYMBOL, &refined), size);

        let plain = text_region_segment(
            size.0,
            size.1,
            corner::TOPLEFT,
            1,
            1,
            &[3],
            &[(
                2,
                vec![Instance {
                    id: 0,
                    gap: None,
                    t: 0,
                }],
            )],
        );
        let plain = clean_page(&text_region_page(size, &HUFF_B14_TARGET, &plain), size);

        assert_eq!(
            disagreements(&refined, &plain),
            0,
            "refined:\n{}\nplain:\n{}",
            refined.join("\n"),
            plain.join("\n")
        );
        assert_eq!(
            refined[3][2..10],
            *"..#####.",
            "the picture, not only a count"
        );
    }

    /// The same, through **B.15**, reaching lines that carry a range.
    ///
    /// `(RDW, RDH, RDX, RDY)` is `(4, -1, -2, 1)`. B.15's line for 4 is four
    /// prefix bits over a **two-bit range**, and the lines for −1, −2 and 1 are
    /// three prefix bits over a one-bit range — so this reads offsets inside a
    /// range as well as prefixes, which the zero code never does.
    #[test]
    fn a_huffman_text_region_refines_through_b15_with_non_zero_deltas() {
        let symbol = bitmap_from(&HUFF_SYMBOL);
        let target = bitmap_from(&HUFF_B15_TARGET);
        let size = (14u32, 12u32);

        let refined = huffman_text_region(
            size,
            (2, 3),
            &symbol,
            Some(Refinement {
                target: Some(&target),
                deltas: [4, -1, -2, 1],
                table: 1,
            }),
        );
        let refined = clean_page(&text_region_page(size, &HUFF_SYMBOL, &refined), size);

        let plain = text_region_segment(
            size.0,
            size.1,
            corner::TOPLEFT,
            1,
            1,
            &[3],
            &[(
                2,
                vec![Instance {
                    id: 0,
                    gap: None,
                    t: 0,
                }],
            )],
        );
        let plain = clean_page(&text_region_page(size, &HUFF_B15_TARGET, &plain), size);

        assert_eq!(
            disagreements(&refined, &plain),
            0,
            "refined:\n{}\nplain:\n{}",
            refined.join("\n"),
            plain.join("\n")
        );
        assert_eq!(
            refined[3][2..12],
            *".########.",
            "the picture, not only a count"
        );
    }

    /// Encodes a **Huffman refining** symbol dictionary (7.4.2.1 with `SDHUFF`
    /// and `SDREFAGG` both set) carrying one symbol, one instance of 6.5.8.2.2.
    ///
    /// 6.5.8.2.2 fixes this road's tables by the clause rather than by a
    /// selector: the offsets come through **B.15** and the count and size
    /// through B.1. The symbol's own size comes from the height class, so
    /// `RDX` and `RDY` are the only deltas there are.
    fn huffman_dictionary_refining(imported: &[Bitmap], symbol: &Refined<'_>) -> Vec<u8> {
        let mut data = Vec::new();
        // 7.4.2.1.1: SDHUFF and SDREFAGG, B.4 for DH, B.2 for DW, refinement
        // template 0.
        data.extend_from_slice(&0x0003u16.to_be_bytes());
        // 7.4.2.1.3's refinement AT pair. 7.4.2.1.2's generic pair is absent
        // on this road: a Huffman dictionary codes no generic region.
        for (dx, dy) in NOMINAL_REFINE_AT {
            data.push(dx as u8);
            data.push(dy as u8);
        }
        data.extend_from_slice(&1u32.to_be_bytes()); // SDNUMEXSYMS
        data.extend_from_slice(&1u32.to_be_bytes()); // SDNUMNEWSYMS

        let target = bitmap_from(symbol.rows);
        let mut bits = BitWriter::new();
        let (dh, dw, sizes, offsets) = (table_b4(), table_b2(), table_b1(), writer_b15());
        write_huff(&mut bits, &dh, target.height as i32);
        write_huff(&mut bits, &dw, target.width as i32);
        // 6.5.8.2: one instance, which is 6.5.8.2.2's plain refinement.
        write_huff(&mut bits, &sizes, 1);
        // 6.5.8.2.3, and `max(1)`: the identity is a plain field of that many
        // bits on this road, and a zero-width field would read nothing.
        let code_len = symbol_code_length(imported.len() + 1).max(1);
        bits.bits(symbol.id, code_len);
        // 6.5.8.2.2 fixes these two by the clause rather than by a selector.
        write_huff(&mut bits, &offsets, symbol.rdx);
        write_huff(&mut bits, &offsets, symbol.rdy);

        let reference = imported
            .get(symbol.id as usize)
            .expect("the reference exists");
        let layout = refine_template(0, NOMINAL_REFINE_AT);
        let mut encoder = MqEncoder::new(1usize << layout.bits());
        // 6.5.8.2.2: the coded offset is the whole of it, unlike 6.4.11's.
        encode_refinement(
            &mut encoder,
            0,
            &layout,
            reference,
            (symbol.rdx, symbol.rdy),
            &target,
        );
        let sub = encoder.flush();
        write_huff(&mut bits, &sizes, sub.len() as i32);
        bits.extend(&sub);

        // OOB ends the height class, and 6.5.10's runs follow over B.1.
        write_huff_oob(&mut bits, &dw);
        write_huff(&mut bits, &sizes, imported.len() as i32);
        write_huff(&mut bits, &sizes, 1);

        data.extend(bits.finish());
        data
    }

    /// The picture the Huffman dictionary fixture refines its reference into,
    /// and codes plainly beside it.
    #[rustfmt::skip]
    const HUFF_DICT_TARGET: [&str; 6] = [
        "#....#",
        "##..##",
        "#.##.#",
        "#.##.#",
        "##..##",
        "#....#",
    ];

    /// **A Huffman dictionary refines at a non-zero offset**, once for every
    /// line of B.15 but the one-bit code for zero, and reaches the same symbol
    /// a plain dictionary codes.
    ///
    /// Until this fixture existed the dictionary's Huffman road **refused** any
    /// non-zero `(RDX, RDY)` rather than read lines of B.15 nothing exercised.
    /// The offsets below walk the table outwards — a one-bit range, then two,
    /// three and four bits either side of zero, then the two open-ended lines
    /// at ±31 — so every line carries an offset inside a range as well as its
    /// prefix. An offset far enough out moves the reference off the symbol
    /// entirely, which is a legal refinement of nothing and still a picture.
    ///
    /// The refined symbol is its reference's size throughout, deliberately:
    /// what is under test here is the table, and 6.5.8.2.2's reference offset
    /// is pinned by its own fixture, where the sizes differ instead.
    ///
    /// One refined symbol per dictionary rather than several, because 6.5.8.2's
    /// Huffman road gives each symbol its own byte-aligned sub-stream over
    /// shared 6.3 states, and [`MqEncoder`] cannot carry states from one
    /// sub-stream to the next. That rule is held by the corpus instead:
    /// `crates/tinker-pdf/tests/jbig2_refinement.rs` holds
    /// `bitmap-symbol-symhuffrefine-textrefine.pdf`, whose dictionary refines
    /// several symbols over one set of 6.3 states, to the unrefined picture.
    #[test]
    fn a_huffman_dictionary_refines_at_every_non_zero_line_of_b15() {
        let class: [&[&str]; 1] = [&HUFF_SYMBOL];
        let classes: [&[&[&str]]; 1] = [&class];
        let imported = symbol_dictionary(
            &dictionary_segment(1, &[], &symbol_dictionary_data(&classes, 0)),
            &[],
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut Vec::new(),
        )
        .expect("the reference dictionary decodes");

        // The same picture coded plainly, so the claim below is two codings
        // meeting rather than one coding agreeing with a string.
        let plain_class: [&[&str]; 1] = [&HUFF_DICT_TARGET];
        let plain_classes: [&[&[&str]]; 1] = [&plain_class];
        let plain = symbol_dictionary(
            &dictionary_segment(3, &[], &symbol_dictionary_data(&plain_classes, 0)),
            &[],
            &[],
            None,
            &mut None,
            &mut test_page(1 << 20),
            &mut Vec::new(),
        )
        .expect("the plain dictionary decodes");

        // Each pair lands on a different line of B.15, outwards from the
        // centre and ending on the two that have no upper bound.
        for (rdx, rdy) in [(1, -2), (-5, 4), (-10, 9), (-25, 20), (-40, 50)] {
            let refining = huffman_dictionary_refining(
                &imported,
                &Refined {
                    id: 0,
                    rdx,
                    rdy,
                    rows: &HUFF_DICT_TARGET,
                },
            );
            let mut warnings = Vec::new();
            let exported = symbol_dictionary(
                &dictionary_segment(2, &[1], &refining),
                &imported,
                &[],
                None,
                &mut None,
                &mut test_page(1 << 20),
                &mut warnings,
            )
            .unwrap_or_else(|| panic!("({rdx}, {rdy}) did not decode: {warnings:?}"));
            assert!(warnings.is_empty(), "({rdx}, {rdy}) warned: {warnings:?}");
            assert_eq!(exported.len(), 1);
            assert_eq!(
                bitmap_rows(&exported[0]),
                bitmap_rows(&plain[0]),
                "({rdx}, {rdy}) refined to a different picture"
            );
        }
    }

    /// **What still refuses once the non-zero deltas are decoded.**
    ///
    /// Lifting a guard is only safe if the cases it happened to cover are
    /// still covered by something narrower. Two are asserted here: a selector
    /// of 3 asks for clause 7.4.13's custom table, and a region that refers to
    /// no Tables segment to take it from is refused by name; and a delta that
    /// sizes the refined instance to nothing is refused rather than allocated,
    /// because `RDW` and `RDH` are attacker-controlled and 7.4.3.1.2 does not
    /// bound them.
    #[test]
    fn a_refining_huffman_region_still_refuses_what_it_cannot_read() {
        let symbol = bitmap_from(&HUFF_SYMBOL);
        let target = bitmap_from(&HUFF_B14_TARGET);
        let size = (14u32, 12u32);
        let symbols = [bitmap_from(&HUFF_SYMBOL)];
        let refuse = |data: &[u8]| {
            let segment = Segment {
                number: 2,
                kind: kind::IMMEDIATE_TEXT_REGION,
                referred: vec![1],
                page: 1,
                data,
                unknown_length: false,
            };
            let mut warnings = Vec::new();
            assert!(
                text_region(
                    &segment,
                    &symbols,
                    &[],
                    1 << 20,
                    &mut Work::new(1 << 20),
                    false,
                    &mut warnings,
                )
                .is_none(),
                "the region decoded where it should have refused"
            );
            warnings
        };

        // 7.4.3.1.2: a selector of 3 for RDW asks for clause 7.4.13's custom
        // table, and this region refers to the dictionary alone. The selector
        // field starts 19 bytes into the segment, after the region
        // information and the flags; its low byte carries bits 0 to 7, and
        // RDW's are 6 and 7.
        let mut region = huffman_text_region(
            size,
            (2, 3),
            &symbol,
            Some(Refinement {
                target: Some(&target),
                deltas: [2, 1, -1, -2],
                table: 0,
            }),
        );
        if let Some(byte) = region.get_mut(20) {
            *byte |= 0xC0;
        }
        let refused = refuse(&region);
        assert!(
            refused.contains(&Jbig2Refusal::CustomTableMissing)
                && refused.contains(&Jbig2Refusal::TextTableSelector),
            "a custom table the region does not refer to is refused by name: \
             {refused:?}"
        );

        // And `RDH` of −8 against a six-high symbol, which sizes the instance
        // to nothing. B.15 codes it, 7.4.3.1.2 does not bound it, and the
        // decoder refuses rather than allocating what the deltas name.
        let region = huffman_text_region(
            size,
            (2, 3),
            &symbol,
            Some(Refinement {
                target: None,
                deltas: [0, -8, 0, 0],
                table: 1,
            }),
        );
        assert!(
            refuse(&region).contains(&Jbig2Refusal::RefinedSizeOutOfRange),
            "an impossible refinement size is refused by name"
        );
    }

    /// The rows of a bitmap, as `#` and `.`.
    fn bitmap_rows(bitmap: &Bitmap) -> Vec<String> {
        (0..bitmap.height)
            .map(|y| {
                (0..bitmap.width)
                    .map(|x| {
                        if bitmap.get(x as i32, y as i32) == 1 {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// **Every one of Annex B's fifteen tables is a complete prefix code.**
    ///
    /// This test used to be called
    /// `annex_b_tables_that_are_not_complete_prefix_codes_are_named` and it
    /// listed three. Both what it caught and what it missed are worth keeping.
    ///
    /// B.3 assigns canonical codes from the prefix lengths alone. Such a code
    /// decodes every bit pattern if and only if the lengths satisfy Kraft's
    /// equality, `sum(2^-len) == 1`. Below one, some patterns decode to
    /// nothing: [`HuffTable::decode`] returns `None`, the caller's `?` gives up,
    /// and the file is refused with no reason recorded. Above one, two lines
    /// share a code. While these tables were *reconstructed* -- this repository
    /// could not reach a copy of T.88 until September 2026 -- this was the one
    /// property checkable without one, and it found B.7, B.10 and B.12.
    ///
    /// **It did not find B.15, which was also wrong.** That table's eleven
    /// lines summed to exactly one and split the range either side of zero
    /// differently from the standard's thirteen. A necessary condition is not
    /// a sufficient one. The tables are transcribed now, and this stays as the
    /// cheap check that a later edit has not broken one.
    ///
    /// The sum is in units of `1 << 24`, so the comparison is exact integer
    /// arithmetic rather than a float with a tolerance.
    #[test]
    fn annex_b_tables_are_complete_prefix_codes() {
        const UNIT: u64 = 1 << 24;
        let mut short: Vec<(&str, u64)> = Vec::new();
        for (name, table) in annex_b_tables() {
            let sum: u64 = table
                .lines
                .iter()
                .filter(|line| line.prefix_len > 0)
                .map(|line| UNIT >> line.prefix_len)
                .sum();
            assert!(
                sum <= UNIT,
                "{name} is over-subscribed at {sum}/{UNIT}, so two lines share a \
                 code and every value after the collision is wrong"
            );
            if sum != UNIT {
                // Parts per million of one, so a reader sees how far off it is.
                short.push((name, sum * 1_000_000 / UNIT));
            }
        }
        assert!(
            short.is_empty(),
            "these tables do not decode every bit pattern: {short:?}"
        );
    }

    /// The fifteen, in order, for the two tests that walk all of them.
    fn annex_b_tables() -> [(&'static str, HuffTable); 15] {
        [
            ("B.1", table_b1()),
            ("B.2", table_b2()),
            ("B.3", table_b3()),
            ("B.4", table_b4()),
            ("B.5", table_b5()),
            ("B.6", table_b6()),
            ("B.7", table_b7()),
            ("B.8", table_b8()),
            ("B.9", table_b9()),
            ("B.10", table_b10()),
            ("B.11", table_b11()),
            ("B.12", table_b12()),
            ("B.13", table_b13()),
            ("B.14", table_b14()),
            ("B.15", table_b15()),
        ]
    }

    /// **The codes B.3 assigns are the ones T.88 prints beside each line.**
    ///
    /// Annex B gives every row an `Encoding` column -- the bit string itself,
    /// written out. That column is redundant with the prefix lengths *if* B.3's
    /// canonical assignment is right, and it is the only thing in the standard
    /// that says so independently. The four tables here exercise every shape
    /// the assignment has: B.7's fifteen lines interleave four lengths rather
    /// than arriving sorted, B.10 has two ranges and the out-of-band marker
    /// sharing the shortest length, B.12 runs from one bit to eight with no
    /// four-bit line at all, and B.15 is symmetric about zero.
    ///
    /// The lengths and the encodings come from the same printed table, and that
    /// is what makes the pair worth more than either: a transcription slip in
    /// one column would have to be matched by a consistent slip in the other.
    #[test]
    fn the_codes_b3_assigns_are_the_ones_the_standard_prints() {
        let expected: [(&str, &[(usize, &str)]); 4] = [
            (
                "B.7",
                &[
                    (0, "1000"),
                    (1, "000"),
                    (2, "1001"),
                    (3, "11010"),
                    (4, "11011"),
                    (5, "1010"),
                    (6, "1011"),
                    (7, "11100"),
                    (8, "11101"),
                    (9, "1100"),
                    (10, "001"),
                    (11, "010"),
                    (12, "011"),
                    (13, "11110"),
                    (14, "11111"),
                ],
            ),
            (
                "B.10",
                &[
                    (0, "1111010"),
                    (1, "11111100"),
                    (3, "11000"),
                    (4, "00"),
                    (9, "01"),
                    (12, "111000"),
                    (16, "111100"),
                    (17, "1111101"),
                    (18, "11111110"),
                    (19, "11111111"),
                    (20, "10"),
                ],
            ),
            (
                "B.12",
                &[
                    (0, "0"),
                    (1, "10"),
                    (2, "110"),
                    (3, "11100"),
                    (4, "11101"),
                    (5, "111100"),
                    (6, "1111010"),
                    (10, "1111110"),
                    (11, "11111110"),
                    (12, "11111111"),
                ],
            ),
            (
                "B.15",
                &[
                    (0, "1111100"),
                    (4, "100"),
                    (5, "0"),
                    (6, "101"),
                    (11, "1111110"),
                    (12, "1111111"),
                ],
            ),
        ];
        let tables = annex_b_tables();
        for (name, rows) in &expected {
            let (_, table) = tables
                .iter()
                .find(|(n, _)| n == name)
                .expect("the table is in the list");
            for (index, encoding) in *rows {
                let line = table.lines[*index];
                let code = table.codes[*index];
                let printed = format!("{code:0width$b}", width = usize::from(line.prefix_len));
                assert_eq!(
                    printed.as_str(),
                    *encoding,
                    "{name} line {index}: B.3 assigns {printed}, T.88 prints {encoding}"
                );
            }
        }
    }

    /// **6.4.5's four reference corners are Table 34's numbers**, and both
    /// placement predicates agree with them.
    ///
    /// The two-bit field is read straight out of the flags, so a constant that
    /// named the wrong number would place every symbol of that corner on the
    /// wrong edge -- and the corpus census found all four in use, so none of
    /// them is a branch nothing takes.
    #[test]
    fn the_four_reference_corners_are_table_34_s_numbers() {
        assert_eq!(
            [
                corner::BOTTOMLEFT,
                corner::TOPLEFT,
                corner::BOTTOMRIGHT,
                corner::TOPRIGHT
            ],
            [0, 1, 2, 3]
        );
        for (corner, left, top) in [
            (corner::BOTTOMLEFT, true, false),
            (corner::TOPLEFT, true, true),
            (corner::BOTTOMRIGHT, false, false),
            (corner::TOPRIGHT, false, true),
        ] {
            assert_eq!(corner::is_left(corner), left, "corner {corner}");
            assert_eq!(corner::is_top(corner), top, "corner {corner}");
        }
    }

    /// **A custom table asking for more lines than the cap is refused before
    /// it allocates.**
    ///
    /// `HTLOW` and `HTHIGH` are 32-bit fields and a range length of zero
    /// advances the running low by one, so nine bytes of header name four
    /// billion lines. The bit reader would run out long before that on a short
    /// segment, which is exactly why the guard cannot be left to it: the
    /// segment below is nine bytes of header and enough coded lines to prove
    /// the loop stops on the cap rather than on the data.
    #[test]
    fn a_custom_table_declaring_more_lines_than_the_cap_is_refused() {
        // HTPS = 1 bit, HTRS = 1 bit, no OOB: two bits per line, so the whole
        // cap is reachable inside a kilobyte of segment.
        let mut data = vec![0u8];
        data.extend_from_slice(&0i32.to_be_bytes());
        data.extend_from_slice(&i32::MAX.to_be_bytes());
        // Every line reads prefix length 0 and range length 0, so the running
        // low advances by one and the table never reaches `HTHIGH`.
        data.extend(std::iter::repeat_n(0u8, MAX_JBIG2_TABLE_LINES));
        assert!(
            custom_table(&data, MAX_JBIG2_TABLE_LINES).is_none(),
            "a table naming two billion ranges was read rather than refused"
        );

        // And the same header with a span the lines actually cover is a table,
        // so the refusal above is the cap rather than the shape.
        let mut small = vec![0u8];
        small.extend_from_slice(&0i32.to_be_bytes());
        small.extend_from_slice(&4i32.to_be_bytes());
        small.extend(std::iter::repeat_n(0u8, 8));
        assert!(
            custom_table(&small, MAX_JBIG2_TABLE_LINES).is_some(),
            "a four-value table was refused, so the cap is not what fired"
        );
    }

    /// A clause 7.4.13 table over `0..lengths.len()`, one value a line, with
    /// these prefix lengths, `HTPS` of six bits, no lower or upper range code
    /// and no out-of-band line.
    fn custom_table_data(lengths: &[u32]) -> Vec<u8> {
        let mut data = vec![5 << 1]; // HTOOB 0, HTPS 6, HTRS 1
        data.extend_from_slice(&0i32.to_be_bytes());
        data.extend_from_slice(&(lengths.len() as i32).to_be_bytes());
        let mut writer = BitWriter::new();
        for length in lengths {
            writer.bits(*length, 6); // PREFLEN
            writer.bits(0, 1); // RANGELEN: one value
        }
        writer.bits(0, 6); // the lower range line, never coded
        writer.bits(0, 6); // the upper range line, likewise
        data.extend(writer.finish());
        data
    }

    /// The value `table` reads off the front of `bits`, a string of `0` and `1`.
    fn read_value(table: &HuffTable, bits: &str) -> Option<i32> {
        let mut writer = BitWriter::new();
        for bit in bits.chars() {
            writer.bit(u32::from(bit == '1'));
        }
        let bytes = writer.finish();
        table.value(&mut BitReader::new(&bytes))
    }

    /// **B.3's code assignment holds a prefix of 32 bits, and one longer than
    /// the decoder reads.**
    ///
    /// The fuzz build found the first in 82 bytes: one Tables segment whose
    /// prefix lengths are 1 to 31 once each and then 32 twice. That code is
    /// complete, so B.3's running sum reaches exactly 2^32 after the last
    /// length, and it was added in a `u32` — "attempt to add with overflow",
    /// ruling 1, in any build with overflow checks, and a silent wrap in
    /// release. A table that goes on to 33 bits gets there one step later.
    /// Both are read here: through a whole decode, the way the fuzz input
    /// reached it, and through the table, whose two 32-bit codes are the last
    /// two 32-bit numbers and whose 33-bit lines are never chosen.
    #[test]
    fn a_prefix_of_32_bits_is_assigned_without_overflowing() {
        let mut lengths: Vec<u32> = (1..=31).collect();
        lengths.extend([32, 32]);
        let data = custom_table_data(&lengths);

        let mut stream = header(0, kind::PAGE_INFORMATION, 1, &page_info(8, 8, 0));
        stream.extend(header(1, kind::TABLES, 1, &data));
        let params = Jbig2Params {
            globals: &[],
            width: 8,
            height: 8,
            work_ceiling: None,
        };
        // A table draws nothing, so the page is the module's refusal and only
        // that: the table itself was read without complaint.
        let mut refusals = Vec::new();
        let _ = decode_measured(&stream, &params, 1 << 16, &mut refusals);
        assert_eq!(refusals, vec![Jbig2Refusal::NoRegion]);

        let table = custom_table(&data, MAX_JBIG2_TABLE_LINES).expect("a complete code is a table");
        assert_eq!(table.codes[30], (1 << 31) - 2, "thirty ones and a zero");
        assert_eq!(&table.codes[31..33], &[(1 << 32) - 2, (1 << 32) - 1]);
        assert_eq!(read_value(&table, &"1".repeat(32)), Some(32));
        assert_eq!(
            read_value(&table, &format!("{}0", "1".repeat(31))),
            Some(31)
        );

        // One step further: 32 once and 33 twice is complete too, and its
        // 33-bit lines are longer than any prefix the decoder reads.
        let mut lengths: Vec<u32> = (1..=32).collect();
        lengths.extend([33, 33]);
        let table =
            custom_table(&custom_table_data(&lengths), MAX_JBIG2_TABLE_LINES).expect("a table");
        assert_eq!(table.codes[31], (1 << 32) - 2);
        assert_eq!(
            read_value(&table, &format!("{}0", "1".repeat(31))),
            Some(31)
        );
        assert_eq!(
            read_value(&table, &"1".repeat(40)),
            None,
            "a 33-bit line was chosen by a 32-bit read"
        );

        // And lengths that would take even a 64-bit sum past its end: three
        // of one bit, one each of 2 to 62, two of 63. Only the lines the
        // decoder can read are assigned, and the one 32-bit line's code is
        // kept as the 34-bit number B.3 makes it rather than cut to 32.
        let mut lengths = vec![1u32, 1, 1];
        lengths.extend(2..=62);
        lengths.extend([63, 63]);
        let table =
            custom_table(&custom_table_data(&lengths), MAX_JBIG2_TABLE_LINES).expect("a table");
        assert_eq!(&table.codes[..3], &[0, 1, 2]);
        assert_eq!(table.codes[33], (1 << 33) - 2, "line 33 is the 32-bit one");
        assert_eq!(read_value(&table, "1"), Some(1));
    }

    /// **The same sum, reached through a text region's symbol code lengths.**
    ///
    /// 7.4.3.1.7's run-length code hands [`HuffTable::new`] one length of up to
    /// 31 bits per symbol, and nothing in the clause makes the lengths a
    /// complete code. Three symbols of one bit, then one each of 2 to 30, then
    /// two of 31, take B.3's sum to 2^32 at the last length: the same overflow
    /// as a custom table's, from a segment that is not a table at all. The
    /// over-subscribed codes are assigned past the width they will be read at,
    /// and are never read.
    #[test]
    fn over_subscribed_symbol_code_lengths_are_assigned_without_overflowing() {
        let mut lengths = vec![1u32, 1, 1];
        lengths.extend(2..=30);
        lengths.extend([31, 31]);
        // The runcode table: lengths 0 to 31 each coded in five bits, which
        // B.3 makes the five-bit number itself; 32 to 34 absent.
        let mut writer = BitWriter::new();
        for index in 0..35u32 {
            writer.bits(if index < 32 { 5 } else { 0 }, 4);
        }
        for length in &lengths {
            writer.bits(*length, 5);
        }
        let bytes = writer.finish();
        let table = symbol_id_codes(&mut BitReader::new(&bytes), lengths.len())
            .expect("the lengths are all read");
        assert_eq!(&table.codes[..2], &[0, 1]);
        assert_eq!(
            &table.codes[32..],
            &[(1 << 32) - 2, (1 << 32) - 1],
            "the two 31-bit codes are past 31 bits, not wrapped onto real ones"
        );
    }

    /// **A 32-bit offset is the number it is.**
    ///
    /// B.4 adds a line's offset to its range's low end (or, on a lower range
    /// line, subtracts it), and an offset may be 32 bits: B.1's last line
    /// carries one, as does every table's lower and upper range line. Read as
    /// an `i32`, an offset of 2^31 or more is negative, so B.1 decoded 65 808
    /// plus `0xFFFF_FFFF` as 65 807 and B.3's lower line, -257 minus the same,
    /// as -256 — a plausible wrong number rather than a refusal. A value past
    /// 32 bits now ends the read, and every value inside them reads as before.
    #[test]
    fn a_32_bit_offset_is_added_in_64_bits() {
        let b1 = table_b1();
        let last = |offset: u32| format!("111{offset:032b}");
        assert_eq!(read_value(&b1, &last(5)), Some(65_813));
        assert_eq!(
            read_value(&b1, &last(i32::MAX as u32 - 65_808)),
            Some(i32::MAX)
        );
        assert_eq!(read_value(&b1, &last(i32::MAX as u32 - 65_807)), None);
        assert_eq!(read_value(&b1, &last(u32::MAX)), None, "65 807, once");

        let b3 = table_b3();
        let lower = |offset: u32| format!("11111111{offset:032b}");
        assert_eq!(read_value(&b3, &lower(5)), Some(-262));
        assert_eq!(read_value(&b3, &lower(u32::MAX)), None, "-256, once");
    }

    /// **A page that declares itself and carries no content is blank, and a
    /// page that was offered content and drew none is refused.**
    ///
    /// The module note's refusal is aimed at the second: a stream whose symbol
    /// dictionary and text region this build could not draw would otherwise
    /// hand back a white page reported as success. It was aimed at the first as
    /// well, and should not have been -- 7.4.8.5's default pixel value *is* the
    /// page, so a producer that emits one page information segment and nothing
    /// else has said the page is blank rather than failed to say anything.
    ///
    /// `safedocs/0000231.pdf` is why this matters outside a fixture: a 240-page
    /// scan whose last page is empty, whose other 240 pages decode, and which
    /// was refused whole for the blank one.
    #[test]
    fn a_page_that_carries_no_content_segment_is_blank_rather_than_refused() {
        let params = Jbig2Params {
            globals: &[],
            width: 16,
            height: 16,
            work_ceiling: None,
        };

        // One page information segment, and nothing else.
        let blank = header(0, kind::PAGE_INFORMATION, 1, &page_info(16, 16, 0));
        let mut warnings = Vec::new();
        let bits = decode(&blank, &params, 1 << 20, &mut warnings)
            .expect("a declared blank page is what the file says it is");
        assert_eq!(bits, vec![0u8; 2 * 16], "the default pixel value is white");
        assert!(warnings.is_empty(), "and nothing was skipped: {warnings:?}");

        // The same page, plus a content segment this build cannot draw. Now
        // something *was* offered and nothing was drawn, which is the refusal.
        let mut offered = blank.clone();
        offered.extend(header(1, kind::COLOUR_PALETTE, 1, &[0; 4]));
        let mut warnings = Vec::new();
        assert_eq!(
            decode(&offered, &params, 1 << 20, &mut warnings),
            Err(FilterError::Unsupported(Capability::Jbig2)),
            "a page offered content it could not draw is not a blank page"
        );
        assert!(warnings.contains(&Warning::Jbig2SegmentSkipped));

        // And a stream with no page information segment at all says nothing,
        // so there is no default pixel value to hand back.
        let mut warnings = Vec::new();
        assert_eq!(
            decode(&[], &params, 1 << 20, &mut warnings),
            Err(FilterError::Unsupported(Capability::Jbig2)),
            "a stream that declares no page is not a blank page"
        );
    }
}
