//! The extended kerning table, `kerx`: a face's kerning as AAT carries it.
//!
//! Apple's *TrueType Reference Manual*, *The 'kerx' table*
//! (`docs/design/shaping.md`, *AAT shaping*, *`kerx`*).
//!
//! # The table
//!
//! "The 'kerx' Table": a `uint16` version, "currently 2, 3, or 4", an unused
//! word and `nTables`, then the subtables, each a `length` ("including this
//! header"), a `coverage` and a `tupleCount` before its body. Version 3's
//! glyph coverage arrays after the last subtable are an optimisation by which
//! a subtable "may be skipped", and are not read. The coverage:
//!
//! | Mask | Name | Read as |
//! | --- | --- | --- |
//! | `0x80000000` | `vertical` | kerning for vertical text: run in no line, refused by name in an upright run (FT-07b's) |
//! | `0x40000000` | `crossStream` | the values move glyphs across the line: "If adjustment values are positive, the text will be moved up" |
//! | `0x20000000` | `variation` | "Set if table has variation kerning values", which `tupleCount` says how to read |
//! | `0x10000000` | `processDirection` | formats 1 and 4: "If clear, process the glyphs forwards ... If [set], process them from last to first" |
//! | `0x000000FF` | `formatMask` | the format: 0, 1, 2, 4 and 6 are defined |
//!
//! A subtable whose `tupleCount` is above 0 in a version-4 table holds
//! "tupleCount-dimensional vectors of kerning values" for a variable face,
//! read at the run's instance (*Variation vectors* below); "The subtable's
//! tupleCount will be ignored if the 'kerx' table version is less than 4".
//! "Since the adjustments made by these tables are additive", the subtables
//! run in order, over the run in layout order as `morx`'s do: a right-to-left
//! run is reversed for them and back after.
//!
//! # Values, and the three pair formats
//!
//! A value is in font units: "If this value is greater than zero, the glyphs
//! are moved apart", so it is added to the advance of its pair's left glyph;
//! in a cross-stream subtable it is added to the right glyph's `y_offset`,
//! that glyph alone, this engine's reading where the chapter does not say
//! whether a shift carries to the glyphs after it.
//!
//! - **Format 0**, "an ordered list of kerning pairs": `nPairs` and three
//!   search fields, then the pairs, each a left glyph, a right glyph and an
//!   `sint16` value, ordered by "an unsigned 32-bit number" the two glyphs
//!   make, and bisected by it; the sentinel the table may end with names
//!   glyph `0xFFFF`, which no run holds.
//! - **Format 2**, "a simple two-dimensional, byte offset-based array":
//!   `rowWidth` and the offsets "from beginning of this subtable" of the
//!   left-hand and right-hand class tables, lookup tables whose "Values are
//!   16-bit unsigned offsets and default to zero for glyphs not covered", and
//!   of the kerning array. The class values are the cell's byte offsets in
//!   the array, a row's pre-multiplied by its width, and "The array can be
//!   indexed by completing the left-hand and right-hand class mappings,
//!   adding the class values to the address of the kerning array, and
//!   fetching the kerning value to which the new address points" — row and
//!   column 0, where an uncovered glyph's zero lands, holding no kerning.
//! - **Format 6**, "a simple, index-based two-dimensional array": `flags`,
//!   whose bit 0 `valuesAreLong` makes the class tables' values and the
//!   array's four bytes rather than two, `rowCount`, `columnCount` and the
//!   offsets of the row and column index tables and the kerning array. The
//!   row index is "pre-multiplied by columnCount", and the two indices
//!   summed are "the index of the kerning value for the pair", within the
//!   `rowCount × columnCount` cells.
//!
//! A cell a subtable's values point past is named as malformed and kerns
//! nothing.
//!
//! # Contextual kerning, format 1
//!
//! "A state table for contextual kerning of up to eight glyphs": an
//! extended state table and a `uint32` `valueTable`, "Offset in bytes from
//! the beginning of the state table to the beginning of the kerning value
//! array", its entries "three words in length", a new state, flags and an
//! index into the value array, `0xFFFF` meaning "no kerning is to be
//! performed". `push` (`0x8000`) pushes "the position of the current glyph in
//! the glyph array ... onto a stack of up to eight glyphs, called the kerning
//! stack", `dontAdvance` (`0x4000`) holds the position, and `reset`
//! (`0x2000`) will "reset the kerning data (clear the stack)". The value list
//! the index starts holds "FUnit kerning values. Each pops one glyph from the
//! kerning stack and applies the kerning value to it. The end of the list is
//! marked by the value 0xFFFF." A value moves its glyph as a pair's value
//! moves the pair's left glyph: its advance, or across the line its
//! `y_offset`. The machine walks the run in layout order, backward where the
//! coverage sets `processDirection`, on the driver every AAT machine runs on
//! ([`StateTable::run`]), and runs only over a run holding a glyph its class
//! table names, as a `morx` machine does.
//!
//! The chapter gives the three actions of one entry no order. This engine
//! clears the stack, then pushes the current glyph, then pops the values
//! against it, so an entry that starts a new context both resets and pushes,
//! and one that kerns pops what the context pushed. At the end of text the
//! current glyph is the last one the walk met, as it is for every machine on
//! the driver, and the stack lives for one run of the subtable. A push onto a
//! full stack is refused and named ([`Warning::KerningStackFull`]), and a
//! value with no glyph to pop ends its list, named
//! ([`Warning::KerningStackEmpty`]); a value list is so bounded by the stack's
//! eight glyphs, and the machine by [`Limits::max_transitions`].
//!
//! # Attachment, format 4
//!
//! "A state table for control point/anchor point positioning": an extended
//! state table and a `uint32` of flags, whose top two bits are the action
//! type and whose low twenty-four are "the offset in bytes from the beginning
//! of the state table to the beginning of the control point table"; its
//! entries are three words, a new state, flags, and "either 0xFFFF (for no
//! action) or the index of the action to perform". `mark` (`0x8000`) saves
//! "the position of the current glyph in the glyph array ... This glyph is
//! called the marked glyph", and `dontAdvance` (`0x4000`) holds the position.
//! An action is of the type the flags give, its two points read from:
//!
//! | Type | The action | A point |
//! | --- | --- | --- |
//! | 0 | `markControlPoint`, `currControlPoint` | the glyph's TrueType point of that number |
//! | 1 | `markAnchorPoint`, `currAnchorPoint` | the glyph's `ankr` point of that number ([`super::Ankr`]); on a face with no `ankr` its TrueType point, "If the font has an 'ankr' (anchor point) table, it is used to define the anchor points. Otherwise, the "anchor points" are the points defined by the 'glyf' (glyph data) table" |
//! | 2 | `markX`, `markY`, `currX`, `currY` | the coordinates the action states, in font units |
//!
//! "The current glyph is positioned so that the two control/anchor points
//! overlap": its offset becomes the marked glyph's point less its own, in
//! font units, whatever offset it had, and it is attached to the marked
//! glyph, so that [`Buffer::propagate_attachments`] — run once every subtable
//! has, as `GPOS` runs it after its lookups — adds the marked glyph's own
//! offset and the advances the pen crosses between the two, as it places a
//! `GPOS` mark on its base. Both axes are placed, whatever the subtable's
//! `crossStream` bit. A glyph's TrueType points are
//! `tinker_pdf_font::glyf::points`', in point-number order — at an instance
//! `glyf::points_at`'s (*Variation vectors* below) — read once a glyph a
//! run. A face with no `glyf` — a CFF face, whose outlines number no points
//! — has none, and a control-point action on it, or an anchor-point action on
//! it with no `ankr`, is refused by name ([`Warning::NoControlPoints`]), as
//! it is on a table read without its face. A point its glyph does not hold —
//! a number past its points, a glyph whose points cannot be numbered, or a
//! glyph `ankr` gives no entry or not that many points — attaches nothing,
//! named ([`Warning::AttachmentPointMissing`]); an `ankr` this crate cannot
//! read is named ([`Warning::TableNotRun`]) where an action asks it for a
//! point; and an action the control point table does not hold, or an action
//! type the chapter does not define, is named as malformed.
//!
//! The chapter gives one entry's action and mark no order. This engine acts,
//! then marks, as `morx`'s contextual subtable sets its mark "after the
//! substitutions are made", so an entry that does both attaches the current
//! glyph to the glyph marked before it and then marks it in its place. An
//! action with no glyph marked yet, or whose marked glyph is the current one,
//! has nothing to attach to and attaches nothing. The machine walks the run
//! as format 1's does, and "The value of the tupleCount field does not affect
//! the interpretation of a type 4 'kerx' subtable", so a version-4 subtable
//! whose `tupleCount` is above 0 runs as any other of its format.
//!
//! # Variation vectors
//!
//! The chapter's *Variation Font Support*: in a subtable of vectors "the
//! glyph pair is associated with a tupleCount-dimensional vector of two-byte
//! FUnit values. These are used in connection with the global tuple
//! coordinates defined in the font's 'gvar' table. The first value in the
//! vector is the default kerning value for the glyph pair. The remaining
//! values are deltas associated with one of the global coordinates", and
//! "Any delta not explicitly present is set equal to 0". Where each format
//! holds its vectors:
//!
//! | Format | Where a value would be | A vector |
//! | --- | --- | --- |
//! | 0 | a pair's value | "offsets from the beginning of the subtable to a tupleCount-dimensional vector" |
//! | 2 | a kerning array cell | the same |
//! | 6 | a kerning array cell, two bytes or four as `valuesAreLong` says | "offsets from the beginning of the kerningVectors table", which `kerningVectorOffset`, after `kerningArrayOffset`, places from the subtable's start |
//! | 1 | the value list | "a list of tupleCount-dimensional vectors of FUnit kerning values. Each pops one glyph from the kerning stack and applies the kerning vector to it. The end of the list is marked by the single value 0xFFFF" |
//!
//! An offset of zero in formats 0 and 2 would name the subtable's own header,
//! and names no vector, as a zero `Offset16` is absent in OpenType Layout
//! ([`Bytes::offset16`]): this engine's reading, where the chapter does not
//! say. A run shaped at an instance ([`Kerx::at`]) kerns by each vector's
//! default plus each delta times the scalar of `gvar`'s shared tuple of its
//! place — "The calculation of the scalar is exactly analogous to the
//! calculations done for the 'gvar' table itself": the tuple is a peak, its
//! region the one a peak implies ([`RegionAxis::from_peak`]) and its scalar
//! the numeric model's ([`region_scalar`]) — summed in 16.16 and rounded
//! once, a half rounding toward +∞, as every varied value in this crate is.
//! A run at no instance, a face of no axes or with no `gvar`, and one whose
//! `gvar` the variation reader refuses ([`Warning::VariationDataRefused`])
//! kern by the defaults alone, and a delta past `gvar`'s shared tuples adds
//! nothing. A vector is read for its default and the deltas the shared tuples
//! have a place for; one of those past the subtable is named as malformed and
//! kerns nothing.
//!
//! An attachment subtable is read as it is at any instance, and "the 'gvar'
//! contain appropriate information to reposition the control points used in
//! kerning": at an instance a glyph's TrueType points are
//! `tinker_pdf_font::glyf::points_at`'s, its stored points moved by `gvar`
//! there and rounded as the static instance there stores them, so an
//! attachment at an instance lands where the static instance's does. A
//! glyph whose points `gvar` refuses takes its stored points, named
//! ([`Warning::VariationDataRefused`]); `ankr`'s anchors and an action's
//! coordinates do not vary.
//!
//! # Bounds
//!
//! The subtables of one table read and run are held to
//! [`Limits::max_subtables`] ([`Warning::SubtableBudgetExceeded`]); a
//! subtable shorter than its header or running past the table ends the walk
//! ([`Warning::MalformedAatSubtable`]), its length being the only way to the
//! next. A pair format costs one lookup a pair of the run, and every read is
//! `read::Bytes`', so a truncated table or an offset past its end answers
//! nothing and never panics (ruling 1). An attachment machine reads at most
//! two glyphs' points a transition, each glyph's once a run while the points
//! kept stay under [`POINTS_KEPT`] and again past it, so the ceiling changes
//! how fast a face is kerned and never what it is kerned to; each read is
//! held to `glyf::points`' own bounds.
//!
//! At an instance two readers read the face's variation data, each under its
//! own allowance of [`Limits::max_variation_reads`]: the vectors' — each
//! shared tuple's axis evaluated once a run, and each delta a vector is read
//! for, counting one — and the control points', each glyph's point deltas
//! `gvar` decodes counting as FT-05 counts them. Past its allowance a reader
//! stops where it stands — a vector kerns by its default, a glyph takes its
//! stored points — and names its table once
//! ([`Warning::VariationBudgetExceeded`], `kerx` and `gvar`).

use std::collections::BTreeMap;

use tinker_pdf_font::variation::gvar::Gvar;
use tinker_pdf_font::variation::{region_scalar, Fixed, Location, RegionAxis};
use tinker_pdf_font::{glyf, Sfnt};

use super::ankr::{Ankr, ANKR};
use super::lookup::{Lookup, LookupError};
use super::state::{Cursor, Entry, StateTable, Traversal};
use super::Site;
use crate::buffer::{Buffer, Direction};
use crate::common::Tag;
use crate::limits::Limits;
use crate::read::Bytes;
use crate::Warning;

/// `kerx`, as the face's table directory spells it.
pub const KERX: Tag = Tag::new(b"kerx");

/// The coverage bit of a subtable of vertical kerning values.
pub const KERX_VERTICAL: u32 = 0x8000_0000;
/// The coverage bit of a subtable of cross-stream values.
pub const CROSS_STREAM: u32 = 0x4000_0000;
/// The coverage bit of a subtable of variation kerning values.
pub const KERX_VARIATION: u32 = 0x2000_0000;
/// The coverage bit of a state-machine subtable processed last to first.
pub const PROCESS_DIRECTION: u32 = 0x1000_0000;
/// The coverage byte holding the subtable's format.
const FORMAT: u32 = 0x0000_00FF;

/// The bytes of the table's header.
const TABLE_HEADER: usize = 8;
/// The bytes of a subtable's header.
const SUBTABLE_HEADER: usize = 12;
/// The bytes of format 0's header after the subtable's: `nPairs` and the
/// three search fields.
const PAIRS_HEADER: usize = 16;
/// The bytes of one format 0 pair.
const PAIR: usize = 6;
/// Format 6's `valuesAreLong`.
const VALUES_ARE_LONG: u32 = 0x0000_0001;
/// Where format 6's `kerningVectorOffset` sits, after `kerningArrayOffset`:
/// "only present if the tupleCount for this subtable is 1 or more".
const KERNING_VECTORS: usize = SUBTABLE_HEADER + 20;
/// `gvar`, whose shared tuples a vector's deltas are scaled by and whose
/// deltas move an attachment's control points.
const GVAR: Tag = Tag::new(b"gvar");

/// The kerning stack's depth: "a stack of up to eight glyphs".
pub const KERNING_STACK: usize = 8;
/// The bytes of a format 1 entry: new state, flags and the value index.
const CONTEXTUAL_ENTRY: usize = 6;
/// Where format 1's `valueTable` offset sits, after the `STXHeader`.
const VALUE_TABLE: usize = 16;
/// Format 1's flag pushing the current glyph on the kerning stack.
const PUSH: u16 = 0x8000;
/// Format 1's flag clearing the kerning stack.
const RESET: u16 = 0x2000;
/// The value index naming no list.
const NO_VALUES: u16 = 0xFFFF;
/// The value ending a list.
const END_OF_VALUES: u16 = 0xFFFF;

/// The bytes of a format 4 entry: new state, flags and the action index.
const ATTACHMENT_ENTRY: usize = 6;
/// Where format 4's `flags` sit, after the `STXHeader`.
const ATTACHMENT_FLAGS: usize = 16;
/// Format 4's flag remembering the current glyph as the marked one.
const MARK: u16 = 0x8000;
/// The action index naming no action.
const NO_ACTION: u16 = 0xFFFF;
/// Format 4's flags: the control point table's offset from the state table's
/// start, below the action type's two bits and six unused ones.
const ACTION_OFFSET: u32 = 0x00FF_FFFF;
/// `glyf`, the table a TrueType face's points are stored in.
const GLYF: u32 = u32::from_be_bytes(*b"glyf");

/// The most TrueType points an attachment machine keeps read for one run of
/// a table: eight mebibytes of them. Past it a glyph's points are read again
/// each time an action asks for one, so the ceiling bounds what is held and
/// never changes what is attached.
pub const POINTS_KEPT: usize = 1 << 20;

/// A `kerx` table.
#[derive(Clone, Copy, Debug)]
pub struct Kerx<'a> {
    data: Bytes<'a>,
    version: u16,
    count: u32,
    /// The face a format 4 subtable reads its glyphs' points from: their
    /// TrueType points and its `ankr`; and, at an instance, whose `gvar`
    /// gives the vectors' scalars and moves those points. See
    /// [`Kerx::with_face`].
    face: Option<&'a Sfnt<'a>>,
    /// The instance the table kerns at: the normalised coordinates, and how
    /// many axes the face's design space has. See [`Kerx::at`].
    instance: Option<(&'a [i16], usize)>,
}

impl<'a> Kerx<'a> {
    /// Reads a `kerx` header: `None` for a version other than 2, 3 or 4, or a
    /// header that cannot be read.
    ///
    /// The table is read without its face, so an attachment subtable's
    /// control-point and anchor-point actions find no points
    /// ([`Warning::NoControlPoints`]) until [`Kerx::with_face`] names it, and
    /// at no instance, so a vector kerns by its default until [`Kerx::at`]
    /// names one.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<Kerx<'a>> {
        let data = Bytes::new(bytes);
        let version = data.u16(0)?;
        if !(2..=4).contains(&version) {
            return None;
        }
        let count = data.u32(4)?;
        Some(Kerx {
            data,
            version,
            count,
            face: None,
            instance: None,
        })
    }

    /// The same table, its attachment subtables reading their glyphs' points
    /// from `face`: the TrueType points its `glyf` stores, and the anchor
    /// points of its `ankr` (*Attachment, format 4* in the module
    /// documentation); and at an instance, its `gvar` read there.
    #[must_use]
    pub const fn with_face(mut self, face: &'a Sfnt<'a>) -> Kerx<'a> {
        self.face = Some(face);
        self
    }

    /// The same table, kerning at an instance of its face (*Variation
    /// vectors* in the module documentation): `coordinates` are 2.14, one an
    /// axis in `fvar`'s order, after `avar` — the coordinates
    /// `Shaper::with_coordinates` takes — in a design space of `axes` axes,
    /// and an axis past the end of the slice is at its default. At an
    /// instance a vector kerns by its default and its deltas scaled by the
    /// shared tuples of the face's `gvar`, and an attachment's control points
    /// are its glyphs' points as that `gvar` moves them, which needs the face
    /// [`Kerx::with_face`] names. `None`, or no axes, is the face as it
    /// stands: each vector's default, each glyph's stored points.
    #[must_use]
    pub const fn at(mut self, coordinates: Option<&'a [i16]>, axes: usize) -> Kerx<'a> {
        self.instance = match coordinates {
            Some(coordinates) if axes > 0 => Some((coordinates, axes)),
            _ => None,
        };
        self
    }

    /// The table's version, 2, 3 or 4.
    #[must_use]
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// `nTables`, as the table states it.
    #[must_use]
    pub const fn subtable_count(&self) -> u32 {
        self.count
    }

    /// The subtables, in table order, read as far as the table holds them and
    /// `limits` allows, and what was refused on the way: past
    /// [`Limits::max_subtables`] nothing more is read
    /// ([`Warning::SubtableBudgetExceeded`]), and a subtable shorter than its
    /// header or running past the table ends the walk
    /// ([`Warning::MalformedAatSubtable`]).
    #[must_use]
    pub fn subtables(&self, limits: &Limits) -> (Vec<KerxSubtable<'a>>, Vec<Warning>) {
        let mut subtables: Vec<KerxSubtable<'a>> = Vec::new();
        let mut warnings: Vec<Warning> = Vec::new();
        let mut at = TABLE_HEADER;
        for index in 0..self.count {
            if index >= limits.max_subtables {
                warnings.push(Warning::SubtableBudgetExceeded { table: KERX });
                break;
            }
            let Some(subtable) = self.subtable_at(index, at) else {
                warnings.push(Warning::MalformedAatSubtable { site: site(index) });
                break;
            };
            at = match at.checked_add(subtable.bytes.len()) {
                Some(next) => next,
                None => break,
            };
            subtables.push(subtable);
        }
        (subtables, warnings)
    }

    /// The subtable whose header is at `at`: `None` where its header cannot
    /// be read, it is shorter than its header, or it runs past the table.
    fn subtable_at(&self, index: u32, at: usize) -> Option<KerxSubtable<'a>> {
        let header = self.data.at(at)?;
        let length = usize::try_from(header.u32(0)?).ok()?;
        let coverage = header.u32(4)?;
        let tuple_count = header.u32(8)?;
        if length < SUBTABLE_HEADER {
            return None;
        }
        Some(KerxSubtable {
            index,
            coverage,
            tuple_count,
            bytes: header.as_slice().get(..length)?,
        })
    }

    /// Kerns `buffer` by the table's subtables, as the module documentation
    /// says, and names what it refused, each warning once.
    ///
    /// The run's direction is the buffer's: a right-to-left run is reversed
    /// into layout order for the subtables and back after them, and a
    /// top-to-bottom one is vertical text, which no subtable runs over —
    /// a vertical one is refused by name there, and a horizontal one is not
    /// for it. The attachments format 4 records are resolved once every
    /// subtable has run, the run back in its own order
    /// ([`Buffer::propagate_attachments`]). At the instance [`Kerx::at`]
    /// names, a subtable of vectors kerns by them there, and an attachment's
    /// control points are the ones `gvar` moves there.
    pub fn run(&self, buffer: &mut Buffer, limits: &Limits) -> Vec<Warning> {
        let direction = buffer.direction();
        let rtl = direction == Direction::RightToLeft;
        let vertical = direction.is_vertical();
        let (subtables, mut warnings) = self.subtables(limits);
        let instance = if vertical {
            None
        } else {
            self.instance(&subtables, &mut warnings)
        };
        let along = |subtable: &&KerxSubtable<'a>| subtable.coverage & KERX_VERTICAL == 0;
        let holds_vectors = subtables
            .iter()
            .filter(along)
            .any(|subtable| self.width(subtable).is_some());
        let mut vectors = match &instance {
            Some(instance) if holds_vectors => Vectors::at(instance, limits, &mut warnings),
            _ => Vectors::none(limits),
        };
        let attaches = subtables
            .iter()
            .filter(along)
            .any(|subtable| subtable.format() == 4);
        let mut points = GlyphPoints::new(
            self.face,
            instance.filter(|_| attaches).map(|instance| Moved {
                gvar: instance.gvar,
                location: instance.location,
                left: limits.max_variation_reads,
                refused: false,
                spent: false,
            }),
        );
        if rtl {
            buffer.reverse();
        }
        for subtable in &subtables {
            let site = site(subtable.index);
            if subtable.coverage & KERX_VERTICAL != 0 {
                if vertical {
                    warnings.push(Warning::VerticalKerningNotRun { site });
                }
                continue;
            }
            if vertical {
                continue;
            }
            let cross = subtable.coverage & CROSS_STREAM != 0;
            let mut values = Values {
                width: self.width(subtable),
                vectors: &mut vectors,
            };
            let outcome = match subtable.format() {
                0 => Pairs::parse(subtable.bytes, values.width.is_some())
                    .map(|table| {
                        kern_pairs(&table, buffer, cross, site, &mut values, &mut warnings)
                    })
                    .map_err(|refused| refused.warning(site)),
                1 => kern_contextually(subtable, buffer, limits, site, &mut values, &mut warnings),
                2 => ClassArray::parse(subtable.bytes, values.width.is_some())
                    .map(|table| {
                        kern_pairs(&table, buffer, cross, site, &mut values, &mut warnings)
                    })
                    .map_err(|refused| refused.warning(site)),
                4 => attach(subtable, buffer, limits, site, &mut points, &mut warnings),
                6 => IndexArray::parse(subtable.bytes, values.width.is_some())
                    .map(|table| {
                        kern_pairs(&table, buffer, cross, site, &mut values, &mut warnings)
                    })
                    .map_err(|refused| refused.warning(site)),
                kind => Err(Refused::Format(kind).warning(site)),
            };
            if let Err(warning) = outcome {
                warnings.push(warning);
            }
        }
        if rtl {
            buffer.reverse();
        }
        buffer.propagate_attachments();
        warnings.append(&mut points.warnings);
        dedup(warnings)
    }

    /// How many values a vector of `subtable` holds, its `tupleCount`, where
    /// it is a subtable of vectors: of a version-4 table, its `tupleCount`
    /// above 0, and of any format but 4 — "The value of the tupleCount field
    /// does not affect the interpretation of a type 4 'kerx' subtable", and
    /// "The subtable's tupleCount will be ignored if the 'kerx' table version
    /// is less than 4".
    fn width(&self, subtable: &KerxSubtable<'_>) -> Option<u32> {
        (self.version >= 4 && subtable.tuple_count > 0 && subtable.format() != 4)
            .then_some(subtable.tuple_count)
    }

    /// The instance a run along a line kerns at, where one of `subtables`
    /// reads the face's `gvar` there — a subtable of vectors, whose deltas
    /// its shared tuples scale, or an attachment, whose control points it
    /// moves: the `gvar` read for the face's axes and the coordinates as a
    /// location. `None` at no instance, for a table read without its face
    /// or a face carrying no `gvar`, which kern by the defaults, and for a
    /// `gvar` the variation reader refuses, which is named.
    fn instance(
        &self,
        subtables: &[KerxSubtable<'a>],
        warnings: &mut Vec<Warning>,
    ) -> Option<Instance<'a>> {
        let (coordinates, axes) = self.instance?;
        let reads = subtables.iter().any(|subtable| {
            subtable.coverage & KERX_VERTICAL == 0
                && (subtable.format() == 4 || self.width(subtable).is_some())
        });
        if !reads {
            return None;
        }
        let table = self.face?.table(GVAR.0)?;
        // `fvar`'s axes are under `MAX_AXES`, inside sixteen bits; a static
        // instance's coordinates are too.
        let count = u16::try_from(axes).unwrap_or(u16::MAX);
        match Gvar::parse(table, count) {
            Ok(gvar) => Some(Instance {
                gvar,
                location: Location::new(coordinates.to_vec()),
                axes,
            }),
            Err(error) => {
                warnings.push(Warning::VariationDataRefused { table: GVAR, error });
                None
            }
        }
    }
}

/// The instance a run kerns at: the face's `gvar`, read for its axes, and
/// the location.
struct Instance<'a> {
    gvar: Gvar<'a>,
    location: Location,
    axes: usize,
}

/// What a run reads a table's vectors with (*Variation vectors* in the
/// module documentation): each of `gvar`'s shared tuples' scalars at the
/// run's instance, and what is left of the allowance the vectors are read
/// under.
struct Vectors {
    /// Each shared tuple's scalar, in `gvar`'s order: none at no instance,
    /// for a face with no `gvar` this crate reads, and where the scalars
    /// would pass the allowance.
    scalars: Vec<Fixed>,
    /// What is left of [`Limits::max_variation_reads`].
    left: u32,
    /// Whether the allowance ran out, which is named once.
    spent: bool,
}

impl Vectors {
    /// No instance: every vector kerns by its default.
    const fn none(limits: &Limits) -> Vectors {
        Vectors {
            scalars: Vec::new(),
            left: limits.max_variation_reads,
            spent: false,
        }
    }

    /// The scalars of `instance`'s shared tuples, each read as a peak whose
    /// region is the one it implies and evaluated by the numeric model, each
    /// axis of each tuple charged one; past the allowance there are none, and
    /// the allowance is named ([`Warning::VariationBudgetExceeded`]).
    fn at(instance: &Instance<'_>, limits: &Limits, warnings: &mut Vec<Warning>) -> Vectors {
        let mut out = Vectors::none(limits);
        let shared = instance.gvar.shared_tuples();
        let axes = u32::try_from(instance.axes).unwrap_or(u32::MAX);
        if !out.charge(u32::from(shared.len()).saturating_mul(axes), warnings) {
            return out;
        }
        out.scalars = (0..shared.len())
            .map(|index| {
                shared.get(index).map_or(Fixed::ZERO, |peak| {
                    let region: Vec<RegionAxis> = peak
                        .iter()
                        .map(|peak| RegionAxis::from_peak(*peak))
                        .collect();
                    region_scalar(&region, &instance.location)
                })
            })
            .collect();
        out
    }

    /// Spends `cost` of what is left, naming the allowance once where it is
    /// not there.
    fn charge(&mut self, cost: u32, warnings: &mut Vec<Warning>) -> bool {
        if self.spent {
            return false;
        }
        if let Some(rest) = self.left.checked_sub(cost) {
            self.left = rest;
            return true;
        }
        self.left = 0;
        self.spent = true;
        warnings.push(Warning::VariationBudgetExceeded { table: KERX });
        false
    }

    /// What `vector`, a vector of `width` values, kerns by: its default plus
    /// each delta the shared tuples have a place for times that tuple's
    /// scalar, summed in 16.16 and rounded once, a half rounding toward +∞,
    /// and held to the `i32` range; its default alone where the allowance
    /// has run out. `None` where a value it is read for lies past the
    /// subtable.
    fn value(&mut self, vector: Bytes<'_>, width: u32, warnings: &mut Vec<Warning>) -> Option<i32> {
        let default = vector.i16(0)?;
        let deltas = usize::try_from(width.saturating_sub(1))
            .unwrap_or(usize::MAX)
            .min(self.scalars.len());
        let mut sum = Fixed::from_int(i32::from(default));
        // Fewer deltas than shared tuples, so under sixteen bits.
        let cost = u32::try_from(deltas).unwrap_or(u32::MAX);
        if deltas > 0 && self.charge(cost, warnings) {
            for (place, scalar) in self.scalars.iter().take(deltas).enumerate() {
                let delta = place
                    .checked_add(1)
                    .and_then(|value| value.checked_mul(2))
                    .and_then(|at| vector.i16(at))?;
                sum = sum.saturating_add(scalar.scaled(i32::from(delta)));
            }
        }
        let rounded = sum.round();
        Some(i32::try_from(rounded).unwrap_or(if rounded < 0 { i32::MIN } else { i32::MAX }))
    }
}

/// How one subtable's cells and value lists are read: as values, or, in a
/// subtable of vectors, as vectors of `width` values each, read at the run's
/// instance by `vectors`.
struct Values<'v> {
    /// The values a vector holds, the subtable's `tupleCount`, where it is a
    /// subtable of vectors.
    width: Option<u32>,
    vectors: &'v mut Vectors,
}

/// Where in `kerx` subtable `index` stands: chain 0, a table without chains.
const fn site(index: u32) -> Site {
    Site {
        table: KERX,
        chain: 0,
        subtable: index,
    }
}

/// Each warning once, in the order first recorded.
fn dedup(warnings: Vec<Warning>) -> Vec<Warning> {
    let mut out: Vec<Warning> = Vec::with_capacity(warnings.len());
    for warning in warnings {
        if !out.contains(&warning) {
            out.push(warning);
        }
    }
    out
}

/// Records `warning` unless it is recorded already: a refusal a machine meets
/// at every transition is held once, not once a transition.
fn note(warnings: &mut Vec<Warning>, warning: Warning) {
    if !warnings.contains(&warning) {
        warnings.push(warning);
    }
}

/// One subtable of a `kerx` table.
#[derive(Clone, Copy, Debug)]
pub struct KerxSubtable<'a> {
    index: u32,
    /// `coverage`: its orientation, cross-stream, variation and direction
    /// bits, and its format.
    pub coverage: u32,
    /// `tupleCount`.
    pub tuple_count: u32,
    /// The whole subtable, its header included: the offsets of formats 2 and
    /// 6 are "from beginning of this subtable".
    bytes: &'a [u8],
}

impl<'a> KerxSubtable<'a> {
    /// Which subtable of its table this is, counting from zero.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Its format, the low byte of its coverage.
    #[must_use]
    pub const fn format(&self) -> u8 {
        // The mask keeps the low byte, which fits.
        #[allow(clippy::cast_possible_truncation)]
        let format = (self.coverage & FORMAT) as u8;
        format
    }

    /// The whole subtable, its header included.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

/// Why a subtable did not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    /// Its header or tables cannot be read.
    Malformed,
    /// A lookup table of a format the manual does not define.
    Lookup(u16),
    /// A format this crate does not run.
    Format(u8),
}

impl Refused {
    /// The warning a subtable at `site` records.
    const fn warning(self, site: Site) -> Warning {
        match self {
            Refused::Malformed => Warning::MalformedAatSubtable { site },
            Refused::Lookup(format) => Warning::UnknownLookupFormat { site, format },
            Refused::Format(kind) => Warning::SubtableTypeNotRun { site, kind },
        }
    }
}

impl From<LookupError> for Refused {
    fn from(error: LookupError) -> Refused {
        match error {
            LookupError::Format(format) => Refused::Lookup(format),
            LookupError::Malformed => Refused::Malformed,
        }
    }
}

/// What a pair format's table says of one pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell<'a> {
    /// No kerning: the table does not hold the pair, or names no vector for
    /// it.
    Absent,
    /// The value, in font units.
    Value(i32),
    /// In a subtable of vectors, the pair's vector: the bytes from its first
    /// value on.
    Vector(Bytes<'a>),
    /// The table's values point past it.
    Malformed,
}

/// A pair format: the cell for a left glyph and a right one.
trait PairTable {
    fn cell(&self, left: u16, right: u16) -> Cell<'_>;
}

/// The cell a subtable of vectors holds where a value would be: the vector
/// `offset` bytes into `base`, the bytes a format measures its offsets from;
/// none where the offset is zero and the base the subtable, whose own header
/// an offset of zero would name; malformed past the subtable.
fn vector_at(base: Bytes<'_>, offset: u32, subtable: bool) -> Cell<'_> {
    if offset == 0 && subtable {
        return Cell::Absent;
    }
    usize::try_from(offset)
        .ok()
        .and_then(|offset| base.at(offset))
        .map_or(Cell::Malformed, Cell::Vector)
}

/// Kerns each pair of neighbours of `buffer`, in layout order, by `table`: the
/// left glyph's advance, or the right glyph's `y_offset` across the line, by
/// the pair's value, or its vector's at the run's instance.
fn kern_pairs<T: PairTable>(
    table: &T,
    buffer: &mut Buffer,
    cross: bool,
    site: Site,
    values: &mut Values<'_>,
    warnings: &mut Vec<Warning>,
) {
    for at in 1..buffer.len() {
        let (Some(left), Some(right)) = (buffer.glyph_id(at - 1), buffer.glyph_id(at)) else {
            continue;
        };
        let value = match table.cell(left, right) {
            Cell::Absent => continue,
            Cell::Value(value) => value,
            Cell::Vector(vector) => {
                let width = values.width.unwrap_or(1);
                match values.vectors.value(vector, width, warnings) {
                    Some(value) => value,
                    None => {
                        note(warnings, Warning::MalformedAatSubtable { site });
                        continue;
                    }
                }
            }
            Cell::Malformed => {
                note(warnings, Warning::MalformedAatSubtable { site });
                continue;
            }
        };
        if value == 0 {
            continue;
        }
        let (moved, field) = if cross { (at, true) } else { (at - 1, false) };
        if let Some(glyph) = buffer.glyph_mut(moved) {
            if field {
                glyph.y_offset = glyph.y_offset.saturating_add(value);
            } else {
                glyph.x_advance = glyph.x_advance.saturating_add(value);
            }
        }
    }
}

/// A format 0 subtable's ordered pairs.
struct Pairs<'a> {
    pairs: Bytes<'a>,
    count: usize,
    /// In a subtable of vectors, the subtable, which a pair's offset is
    /// measured from.
    vectors: Option<Bytes<'a>>,
}

impl<'a> Pairs<'a> {
    /// Reads the pairs after the subtable's header, as many as `nPairs`
    /// says and the subtable holds, each value an offset to its vector where
    /// the subtable holds `vectors`.
    fn parse(subtable: &'a [u8], vectors: bool) -> Result<Pairs<'a>, Refused> {
        let whole = Bytes::new(subtable);
        let body = whole.at(SUBTABLE_HEADER).ok_or(Refused::Malformed)?;
        let claimed = usize::try_from(body.u32(0).ok_or(Refused::Malformed)?)
            .map_err(|_| Refused::Malformed)?;
        let pairs = body.at(PAIRS_HEADER).ok_or(Refused::Malformed)?;
        let room = pairs.len() / PAIR;
        Ok(Pairs {
            pairs,
            count: claimed.min(room),
            vectors: vectors.then_some(whole),
        })
    }

    /// The 32-bit key of pair `n`: its left glyph above its right.
    fn key(&self, n: usize) -> Option<u32> {
        let at = n.checked_mul(PAIR)?;
        let left = u32::from(self.pairs.u16(at)?);
        let right = u32::from(self.pairs.u16(at.checked_add(2)?)?);
        Some((left << 16) | right)
    }
}

impl PairTable for Pairs<'_> {
    fn cell(&self, left: u16, right: u16) -> Cell<'_> {
        let wanted = (u32::from(left) << 16) | u32::from(right);
        let (mut low, mut high) = (0usize, self.count);
        while low < high {
            let middle = low + (high - low) / 2;
            match self.key(middle) {
                Some(key) if key < wanted => low = middle + 1,
                Some(_) => high = middle,
                None => return Cell::Malformed,
            }
        }
        if low >= self.count || self.key(low) != Some(wanted) {
            return Cell::Absent;
        }
        let Some(value) = low
            .checked_mul(PAIR)
            .and_then(|at| at.checked_add(4))
            .and_then(|at| self.pairs.u16(at))
        else {
            return Cell::Malformed;
        };
        match self.vectors {
            Some(subtable) => vector_at(subtable, u32::from(value), true),
            None => Cell::Value(i32::from(i16::from_be_bytes(value.to_be_bytes()))),
        }
    }
}

/// A format 2 subtable's class tables and byte-offset kerning array.
struct ClassArray<'a> {
    subtable: Bytes<'a>,
    left: Lookup<'a>,
    right: Lookup<'a>,
    array: usize,
    /// Whether each cell is an offset from the subtable's start to a vector.
    vectors: bool,
}

impl<'a> ClassArray<'a> {
    /// Reads the header after the subtable's: `rowWidth`, and the offsets of
    /// the two class tables and the array from the subtable's start; each
    /// cell an offset to its vector where the subtable holds `vectors`.
    fn parse(subtable: &'a [u8], vectors: bool) -> Result<ClassArray<'a>, Refused> {
        let data = Bytes::new(subtable);
        let offset = |at: usize| -> Result<usize, Refused> {
            data.u32(at)
                .and_then(|offset| usize::try_from(offset).ok())
                .ok_or(Refused::Malformed)
        };
        let lookup = |at: usize| -> Result<Lookup<'a>, Refused> {
            let table = data.at(offset(at)?).ok_or(Refused::Malformed)?;
            Ok(Lookup::parse(table.as_slice())?)
        };
        // `rowWidth`, at 12, is read for the header's sake: the class values
        // are byte offsets, so the cell needs no multiplying.
        offset(SUBTABLE_HEADER)?;
        Ok(ClassArray {
            subtable: data,
            left: lookup(SUBTABLE_HEADER + 4)?,
            right: lookup(SUBTABLE_HEADER + 8)?,
            array: offset(SUBTABLE_HEADER + 12)?,
            vectors,
        })
    }
}

impl PairTable for ClassArray<'_> {
    fn cell(&self, left: u16, right: u16) -> Cell<'_> {
        let row = usize::from(self.left.value16(left).unwrap_or(0));
        let column = usize::from(self.right.value16(right).unwrap_or(0));
        let at = self
            .array
            .checked_add(row)
            .and_then(|at| at.checked_add(column));
        let Some(value) = at.and_then(|at| self.subtable.u16(at)) else {
            return Cell::Malformed;
        };
        if self.vectors {
            vector_at(self.subtable, u32::from(value), true)
        } else {
            Cell::Value(i32::from(i16::from_be_bytes(value.to_be_bytes())))
        }
    }
}

/// A format 6 subtable's index tables and kerning array.
struct IndexArray<'a> {
    rows: Lookup<'a>,
    columns: Lookup<'a>,
    array: Bytes<'a>,
    cells: u64,
    long: bool,
    /// In a subtable of vectors, the kerning vectors, which each cell's
    /// offset is measured from.
    vectors: Option<Bytes<'a>>,
}

impl<'a> IndexArray<'a> {
    /// Reads the header after the subtable's: `flags`, `rowCount`,
    /// `columnCount`, and the offsets of the two index tables and the array
    /// from the subtable's start; and, where the subtable holds `vectors`,
    /// the offset of the kerning vectors after them, each cell an offset
    /// into them.
    fn parse(subtable: &'a [u8], vectors: bool) -> Result<IndexArray<'a>, Refused> {
        let data = Bytes::new(subtable);
        let flags = data.u32(SUBTABLE_HEADER).ok_or(Refused::Malformed)?;
        let rows = data.u16(SUBTABLE_HEADER + 4).ok_or(Refused::Malformed)?;
        let columns = data.u16(SUBTABLE_HEADER + 6).ok_or(Refused::Malformed)?;
        let long = flags & VALUES_ARE_LONG != 0;
        let size = if long { 4 } else { 2 };
        let section = |at: usize| -> Result<Bytes<'a>, Refused> {
            data.u32(at)
                .and_then(|offset| usize::try_from(offset).ok())
                .and_then(|offset| data.at(offset))
                .ok_or(Refused::Malformed)
        };
        let lookup = |at: usize| -> Result<Lookup<'a>, Refused> {
            Ok(Lookup::parse_sized(section(at)?.as_slice(), size)?)
        };
        Ok(IndexArray {
            rows: lookup(SUBTABLE_HEADER + 8)?,
            columns: lookup(SUBTABLE_HEADER + 12)?,
            array: section(SUBTABLE_HEADER + 16)?,
            cells: u64::from(rows) * u64::from(columns),
            long,
            vectors: if vectors {
                Some(section(KERNING_VECTORS)?)
            } else {
                None
            },
        })
    }
}

impl PairTable for IndexArray<'_> {
    fn cell(&self, left: u16, right: u16) -> Cell<'_> {
        let row = self.rows.value(left).unwrap_or(0);
        let column = self.columns.value(right).unwrap_or(0);
        let Some(index) = row.checked_add(column).filter(|index| *index < self.cells) else {
            return Cell::Malformed;
        };
        let Ok(index) = usize::try_from(index) else {
            return Cell::Malformed;
        };
        // The cell's bits, two bytes or four: a signed value, or in a
        // subtable of vectors an unsigned offset.
        let bits = if self.long {
            index.checked_mul(4).and_then(|at| self.array.u32(at))
        } else {
            index
                .checked_mul(2)
                .and_then(|at| self.array.u16(at))
                .map(u32::from)
        };
        let Some(bits) = bits else {
            return Cell::Malformed;
        };
        match self.vectors {
            Some(vectors) => vector_at(vectors, bits, false),
            None if self.long => Cell::Value(i32::from_be_bytes(bits.to_be_bytes())),
            None => {
                // Two bytes were read, so the high half is zero.
                let short = u16::try_from(bits).unwrap_or(0);
                Cell::Value(i32::from(i16::from_be_bytes(short.to_be_bytes())))
            }
        }
    }
}

/// Runs a format 1 subtable, contextual kerning, over `buffer`; see the
/// module documentation. A push or a value list the subtable cannot serve is
/// recorded in `warnings` and the machine goes on.
///
/// # Errors
///
/// The state table's, where it cannot be read, [`Warning::MalformedAatSubtable`]
/// where the subtable holds no `valueTable` offset, or one past its end, and
/// the driver's: the machine stopped at its ceiling, or at a state, entry or
/// class its tables do not hold, the run as it left it.
fn kern_contextually(
    subtable: &KerxSubtable<'_>,
    buffer: &mut Buffer,
    limits: &Limits,
    site: Site,
    values: &mut Values<'_>,
    warnings: &mut Vec<Warning>,
) -> Result<(), Warning> {
    let body = subtable
        .bytes
        .get(SUBTABLE_HEADER..)
        .ok_or(Warning::MalformedAatSubtable { site })?;
    let table = StateTable::parse(body, CONTEXTUAL_ENTRY).map_err(|error| error.warning(site))?;
    // As a `morx` machine does, one runs only over a run holding a glyph its
    // class table names: the chapter's coverage bitfields, which "are only
    // used for type 1 and 4 'kerx' subtables", let a subtable none of whose
    // glyphs a run uses be skipped, and the class table is what says which.
    if !table.reaches(buffer) {
        return Ok(());
    }
    let data = Bytes::new(body);
    let table_of_values = data
        .u32(VALUE_TABLE)
        .and_then(|offset| usize::try_from(offset).ok())
        .and_then(|offset| data.at(offset))
        .ok_or(Warning::MalformedAatSubtable { site })?;
    let cross = subtable.coverage & CROSS_STREAM != 0;
    let traversal = if subtable.coverage & PROCESS_DIRECTION != 0 {
        Traversal::Backward
    } else {
        Traversal::Forward
    };
    let mut stack: Vec<usize> = Vec::with_capacity(KERNING_STACK);
    let mut act =
        |buffer: &mut Buffer, entry: &Entry<'_>, cursor: &mut Cursor| -> Result<(), Warning> {
            if entry.flags & RESET != 0 {
                stack.clear();
            }
            if entry.flags & PUSH != 0 {
                if let Some(at) = cursor.glyph {
                    if stack.len() >= KERNING_STACK {
                        note(warnings, Warning::KerningStackFull { site });
                    } else {
                        stack.push(at);
                    }
                }
            }
            let first = entry.field(0).unwrap_or(NO_VALUES);
            if first != NO_VALUES {
                let list = List {
                    table: table_of_values,
                    first,
                    cross,
                    site,
                };
                pop_values(&list, &mut stack, buffer, values, warnings);
            }
            Ok(())
        };
    table.run(buffer, traversal, limits, site, &mut act)
}

/// A format 1 value list: the value table, the index of its first value in
/// it, and how its values move their glyphs.
struct List<'a> {
    /// The kerning value array, from its first value.
    table: Bytes<'a>,
    /// The index of the list's first value, in the array's 16-bit values.
    first: u16,
    /// Whether the values move their glyphs across the line.
    cross: bool,
    /// The subtable.
    site: Site,
}

/// Kerns the glyphs on `stack` by `list`: each value pops one glyph and is
/// added to its advance, or across the line to its `y_offset`, until the
/// list's `0xFFFF`. In a subtable of vectors each is a vector of `values`'
/// width, read at the run's instance, the end the single `0xFFFF`. A value
/// with no glyph to pop ends the list, named ([`Warning::KerningStackEmpty`]),
/// as does one the value table does not hold, named as malformed; a list is
/// bounded by the stack, its eight glyphs and the end.
fn pop_values(
    list: &List<'_>,
    stack: &mut Vec<usize>,
    buffer: &mut Buffer,
    values: &mut Values<'_>,
    warnings: &mut Vec<Warning>,
) {
    let malformed = Warning::MalformedAatSubtable { site: list.site };
    // A value is one 16-bit value of the array, and a vector its width of
    // them.
    let step = values
        .width
        .map_or(1, |width| usize::try_from(width).unwrap_or(usize::MAX));
    let mut index = usize::from(list.first);
    loop {
        let Some(raw) = index.checked_mul(2).and_then(|at| list.table.u16(at)) else {
            note(warnings, malformed);
            return;
        };
        if raw == END_OF_VALUES {
            return;
        }
        if stack.is_empty() {
            note(warnings, Warning::KerningStackEmpty { site: list.site });
            return;
        }
        let value = match values.width {
            None => Some(i32::from(i16::from_be_bytes(raw.to_be_bytes()))),
            Some(width) => index
                .checked_mul(2)
                .and_then(|at| list.table.at(at))
                .and_then(|vector| values.vectors.value(vector, width, warnings)),
        };
        let Some(value) = value else {
            note(warnings, malformed);
            return;
        };
        // The stack holds a glyph: it was asked above.
        let Some(at) = stack.pop() else {
            return;
        };
        if let Some(glyph) = buffer.glyph_mut(at) {
            if list.cross {
                glyph.y_offset = glyph.y_offset.saturating_add(value);
            } else {
                glyph.x_advance = glyph.x_advance.saturating_add(value);
            }
        }
        index = match index.checked_add(step) {
            Some(next) => next,
            None => return,
        };
    }
}

/// What a format 4 subtable's actions name: the action type the subtable's
/// flags give, the flags' top two bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionType {
    /// Type 0: a control point in the marked glyph and one in the current.
    ControlPoints,
    /// Type 1: an anchor point in each.
    AnchorPoints,
    /// Type 2: a point's coordinates in each.
    Coordinates,
}

impl ActionType {
    /// The type the subtable's `flags` give, or `None` for type 3, which the
    /// chapter does not define.
    const fn of(flags: u32) -> Option<ActionType> {
        match flags >> 30 {
            0 => Some(ActionType::ControlPoints),
            1 => Some(ActionType::AnchorPoints),
            2 => Some(ActionType::Coordinates),
            _ => None,
        }
    }

    /// The bytes of one action: two point numbers, or four coordinates.
    const fn size(self) -> usize {
        match self {
            ActionType::ControlPoints | ActionType::AnchorPoints => 4,
            ActionType::Coordinates => 8,
        }
    }
}

/// Runs a format 4 subtable, attachment, over `buffer`; see the module
/// documentation. An action that cannot be served is recorded in `warnings`
/// and the machine goes on.
///
/// # Errors
///
/// The state table's, where it cannot be read,
/// [`Warning::MalformedAatSubtable`] where the subtable holds no flags, an
/// action type the chapter does not define, or a control point table offset
/// past its end, and the driver's: the machine stopped at its ceiling, or at
/// a state, entry or class its tables do not hold, the run as it left it.
fn attach(
    subtable: &KerxSubtable<'_>,
    buffer: &mut Buffer,
    limits: &Limits,
    site: Site,
    points: &mut GlyphPoints<'_>,
    warnings: &mut Vec<Warning>,
) -> Result<(), Warning> {
    let malformed = Warning::MalformedAatSubtable { site };
    let body = subtable.bytes.get(SUBTABLE_HEADER..).ok_or(malformed)?;
    let table = StateTable::parse(body, ATTACHMENT_ENTRY).map_err(|error| error.warning(site))?;
    // As format 1 does: the coverage bitfields "are only used for type 1 and
    // 4 'kerx' subtables", and the class table is what says which glyphs
    // this one is written for.
    if !table.reaches(buffer) {
        return Ok(());
    }
    let data = Bytes::new(body);
    let flags = data.u32(ATTACHMENT_FLAGS).ok_or(malformed)?;
    let kind = ActionType::of(flags).ok_or(malformed)?;
    let actions = usize::try_from(flags & ACTION_OFFSET)
        .ok()
        .and_then(|offset| data.at(offset))
        .ok_or(malformed)?;
    let traversal = if subtable.coverage & PROCESS_DIRECTION != 0 {
        Traversal::Backward
    } else {
        Traversal::Forward
    };
    let mut marked: Option<usize> = None;
    let mut act =
        |buffer: &mut Buffer, entry: &Entry<'_>, cursor: &mut Cursor| -> Result<(), Warning> {
            let index = entry.field(0).unwrap_or(NO_ACTION);
            let pair = marked.zip(cursor.glyph).filter(|(mark, at)| mark != at);
            if let (true, Some((mark, at))) = (index != NO_ACTION, pair) {
                match place(kind, actions, index, buffer, mark, at, points, site) {
                    Ok([x, y]) => {
                        if let Some(glyph) = buffer.glyph_mut(at) {
                            glyph.x_offset = x;
                            glyph.y_offset = y;
                        }
                        buffer.attach(at, mark);
                    }
                    Err(warning) => note(warnings, warning),
                }
            }
            if entry.flags & MARK != 0 {
                marked = cursor.glyph;
            }
            Ok(())
        };
    table.run(buffer, traversal, limits, site, &mut act)
}

/// The offset action `index` of `kind` gives the glyph at `at` to put its
/// point on the point of the marked glyph at `mark`: the marked glyph's point
/// less its own.
///
/// # Errors
///
/// [`Warning::MalformedAatSubtable`] for an action the control point table
/// does not hold, and what [`GlyphPoints`] refuses for a point.
#[allow(clippy::too_many_arguments)]
fn place(
    kind: ActionType,
    actions: Bytes<'_>,
    index: u16,
    buffer: &Buffer,
    mark: usize,
    at: usize,
    points: &mut GlyphPoints<'_>,
    site: Site,
) -> Result<[i32; 2], Warning> {
    let malformed = Warning::MalformedAatSubtable { site };
    let action = usize::from(index)
        .checked_mul(kind.size())
        .and_then(|start| actions.at(start))
        .filter(|action| action.len() >= kind.size())
        .ok_or(malformed)?;
    let glyph = |at: usize| buffer.glyph(at).map(|g| g.glyph).ok_or(malformed);
    let (marked, current) = (glyph(mark)?, glyph(at)?);
    let [ours, theirs] = match kind {
        ActionType::Coordinates => {
            let word = |n: usize| action.i16(n * 2).map(i32::from).ok_or(malformed);
            [[word(2)?, word(3)?], [word(0)?, word(1)?]]
        }
        ActionType::ControlPoints | ActionType::AnchorPoints => {
            let number = |n: usize| action.u16(n * 2).ok_or(malformed);
            let anchors = kind == ActionType::AnchorPoints;
            let theirs = points.point(marked, number(0)?, anchors, site)?;
            let ours = points.point(current, number(1)?, anchors, site)?;
            [ours, theirs]
        }
    };
    Ok([
        theirs[0].saturating_sub(ours[0]),
        theirs[1].saturating_sub(ours[1]),
    ])
}

/// Where an attachment subtable's actions find their points, for one run of
/// a table: the face's TrueType points, each glyph's read once while the
/// points kept stay under [`POINTS_KEPT`] — at the run's instance, as `gvar`
/// moves them there — and its `ankr`, read once.
struct GlyphPoints<'a> {
    face: Option<&'a Sfnt<'a>>,
    /// Where the run is at an instance and the face carries a `gvar`, what
    /// moves its glyphs' TrueType points there.
    moved: Option<Moved<'a>>,
    /// Each glyph's points read so far, `None` where they cannot be numbered.
    outlines: BTreeMap<u16, Option<Vec<[i32; 2]>>>,
    /// How many points `outlines` holds.
    kept: usize,
    /// The face's `ankr`, once asked for: `None` where it carries none, and
    /// `Some(None)` where it carries one this crate cannot read.
    ankr: Option<Option<Option<Ankr<'a>>>>,
    /// What moving the points refused or ran out of, each once.
    warnings: Vec<Warning>,
}

/// What moves a face's TrueType points at a run's instance: its `gvar` and
/// the location, and what is left of the allowance their point deltas are
/// read under.
struct Moved<'a> {
    gvar: Gvar<'a>,
    location: Location,
    /// What is left of [`Limits::max_variation_reads`].
    left: u32,
    /// Whether a refusal has been named.
    refused: bool,
    /// Whether the allowance ran out.
    spent: bool,
}

impl Moved<'_> {
    /// `glyph`'s points as `gvar` moves them at the location
    /// (`glyf::points_at`), charged the point deltas it decoded; its stored
    /// points where `gvar` refuses the glyph — named, the first of a run — or
    /// the allowance is spent, named once.
    fn points(
        &mut self,
        face: &Sfnt<'_>,
        glyph: u16,
        warnings: &mut Vec<Warning>,
    ) -> Option<Vec<[i32; 2]>> {
        if self.spent {
            return glyf::points(face, glyph);
        }
        let (points, work) = glyf::points_at_counted(face, glyph, Some(&self.gvar), &self.location);
        match u32::try_from(work)
            .ok()
            .and_then(|work| self.left.checked_sub(work))
        {
            Some(left) => self.left = left,
            None => {
                self.left = 0;
                self.spent = true;
                warnings.push(Warning::VariationBudgetExceeded { table: GVAR });
                return glyf::points(face, glyph);
            }
        }
        match points {
            Ok(points) => points,
            Err(error) => {
                if !self.refused {
                    self.refused = true;
                    warnings.push(Warning::VariationDataRefused { table: GVAR, error });
                }
                glyf::points(face, glyph)
            }
        }
    }
}

impl<'a> GlyphPoints<'a> {
    fn new(face: Option<&'a Sfnt<'a>>, moved: Option<Moved<'a>>) -> GlyphPoints<'a> {
        GlyphPoints {
            face,
            moved,
            outlines: BTreeMap::new(),
            kept: 0,
            ankr: None,
            warnings: Vec::new(),
        }
    }

    /// Point `number` of `glyph`, an anchor point where `anchors` is set and
    /// a control point otherwise; see the module documentation.
    ///
    /// # Errors
    ///
    /// [`Warning::TableNotRun`] naming `ankr` for an anchor point of a face
    /// whose `ankr` cannot be read, [`Warning::NoControlPoints`] for a
    /// TrueType point of a face with no `glyf` or no face at all, and
    /// [`Warning::AttachmentPointMissing`] for a point the glyph does not
    /// hold.
    fn point(
        &mut self,
        glyph: u16,
        number: u16,
        anchors: bool,
        site: Site,
    ) -> Result<[i32; 2], Warning> {
        let missing = Warning::AttachmentPointMissing { site };
        if anchors {
            match self.ankr() {
                Some(Some(ankr)) => return ankr.point(glyph, number).ok_or(missing),
                Some(None) => return Err(Warning::TableNotRun { table: ANKR }),
                None => {}
            }
        }
        let face = self
            .face
            .filter(|face| face.table(GLYF).is_some())
            .ok_or(Warning::NoControlPoints { site })?;
        let found = match self.outlines.get(&glyph) {
            Some(kept) => kept
                .as_ref()
                .and_then(|all| all.get(usize::from(number)))
                .copied(),
            None => {
                let read = match self.moved.as_mut() {
                    Some(moved) => moved.points(face, glyph, &mut self.warnings),
                    None => glyf::points(face, glyph),
                };
                let point = read
                    .as_ref()
                    .and_then(|all| all.get(usize::from(number)))
                    .copied();
                let size = read.as_ref().map_or(1, Vec::len);
                if self.kept.saturating_add(size) <= POINTS_KEPT {
                    self.kept += size;
                    self.outlines.insert(glyph, read);
                }
                point
            }
        };
        found.ok_or(missing)
    }

    /// The face's `ankr`, read the first time it is asked for.
    fn ankr(&mut self) -> Option<Option<Ankr<'a>>> {
        let face = self.face;
        *self
            .ankr
            .get_or_insert_with(|| face.and_then(|face| face.table(ANKR.0)).map(Ankr::parse))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        pop_values, vector_at, Cell, ClassArray, IndexArray, List, PairTable, Pairs, Refused,
        Values, Vectors,
    };
    use crate::buffer::Buffer;
    use crate::limits::Limits;
    use crate::read::Bytes;
    use crate::Warning;
    use tinker_pdf_font::variation::Fixed;

    fn u16s(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    fn u32s(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// A subtable header of `format` before `body`, its length the whole.
    fn subtable(format: u32, body: &[u8]) -> Vec<u8> {
        let length = u32::try_from(12 + body.len()).expect("small");
        let mut out = u32s(&[length, format, 0]);
        out.extend_from_slice(body);
        out
    }

    /// Pops `stack` by the value list starting at value `first` of `table`,
    /// read as values, at no instance.
    fn pop(
        table: Bytes<'_>,
        first: u16,
        cross: bool,
        stack: &mut Vec<usize>,
        buffer: &mut Buffer,
        warnings: &mut Vec<Warning>,
    ) {
        let mut vectors = Vectors::none(&Limits::DEFAULT);
        let mut values = Values {
            width: None,
            vectors: &mut vectors,
        };
        let list = List {
            table,
            first,
            cross,
            site: super::site(0),
        };
        pop_values(&list, stack, buffer, &mut values, warnings);
    }

    /// Vectors read at an instance whose shared tuples' scalars are
    /// `scalars`, in 16.16, under an allowance of `reads`.
    fn at_scalars(scalars: &[i64], reads: u32) -> Vectors {
        let limits = Limits {
            max_variation_reads: reads,
            ..Limits::DEFAULT
        };
        let mut vectors = Vectors::none(&limits);
        vectors.scalars = scalars.iter().map(|bits| Fixed::from_bits(*bits)).collect();
        vectors
    }

    /// Format 0 bisects its ordered pairs by the key the two glyphs make,
    /// a pair it does not hold answering nothing, and reads no more pairs
    /// than the subtable holds whatever `nPairs` claims.
    #[test]
    fn format_0_bisects_its_pairs() {
        let mut body = u32s(&[400, 12, 1, 6]);
        for (left, right, value) in [(1u16, 2u16, -10i16), (1, 5, 20), (3, 1, -30), (9, 9, 40)] {
            body.extend(u16s(&[left, right]));
            body.extend(value.to_be_bytes());
        }
        let bytes = subtable(0, &body);
        let table = Pairs::parse(&bytes, false).expect("readable");
        assert_eq!(table.count, 4, "the four pairs held, not the 400 claimed");
        assert_eq!(table.cell(1, 2), Cell::Value(-10));
        assert_eq!(table.cell(1, 5), Cell::Value(20));
        assert_eq!(table.cell(3, 1), Cell::Value(-30));
        assert_eq!(table.cell(9, 9), Cell::Value(40));
        for (left, right) in [(1u16, 3u16), (2, 1), (0, 0), (9, 10), (0xFFFF, 0xFFFF)] {
            assert_eq!(table.cell(left, right), Cell::Absent, "{left} {right}");
        }
        assert_eq!(
            Pairs::parse(&subtable(0, &[0, 0]), false).err(),
            Some(Refused::Malformed)
        );
    }

    /// Format 2 adds its two class values to the kerning array's address,
    /// a glyph neither class table covers taking 0, and a cell past the
    /// subtable is malformed.
    #[test]
    fn format_2_adds_its_class_offsets_to_the_array() {
        // Header after the subtable's: rowWidth 4, the left table at 28, the
        // right one at 44, the array at 60; offsets from the subtable start.
        let mut body = u32s(&[4, 28, 44, 60]);
        // The left table: format 8, glyph 5 in row 1 (offset 4).
        body.extend(u16s(&[8, 5, 1, 4]));
        body.extend([0u8; 8]);
        // The right table: format 8, glyph 6 in column 1 (offset 2), glyph 7
        // far past the array.
        body.extend(u16s(&[8, 6, 2, 2, 400]));
        body.extend([0u8; 6]);
        // The array: two rows of two, row 0 and column 0 zero.
        body.extend(u16s(&[0, 0, 0]));
        body.extend((-55i16).to_be_bytes());
        let bytes = subtable(2, &body);
        assert_eq!(bytes.len(), 68);
        let table = ClassArray::parse(&bytes, false).expect("readable");
        assert_eq!(table.cell(5, 6), Cell::Value(-55));
        assert_eq!(table.cell(5, 9), Cell::Value(0), "column 0");
        assert_eq!(table.cell(9, 6), Cell::Value(0), "row 0");
        assert_eq!(table.cell(5, 7), Cell::Malformed);
    }

    /// Format 6 sums a row index pre-multiplied by `columnCount` and a column
    /// index into the array, two-byte values or four where `valuesAreLong`
    /// is set, and an index past `rowCount × columnCount` is malformed.
    #[test]
    fn format_6_indexes_its_array_by_row_and_column() {
        for long in [false, true] {
            let size = if long { 4usize } else { 2 };
            let value = |v: i32| -> Vec<u8> {
                if long {
                    v.to_be_bytes().to_vec()
                } else {
                    i16::try_from(v).expect("small").to_be_bytes().to_vec()
                }
            };
            // The tables, each a format 8 lookup of `size`-byte values: rows
            // for glyph 3 (row 1, pre-multiplied: 2), columns for glyphs 4
            // and 5 (columns 1 and 2, the second past the two columns).
            let mut rows = u16s(&[8, 3, 1]);
            rows.extend(value(2));
            let mut columns = u16s(&[8, 4, 2]);
            columns.extend(value(1));
            columns.extend(value(5));
            let array: Vec<u8> = [0, 0, 0, -70].iter().flat_map(|v| value(*v)).collect();
            let header = 12 + 20;
            let rows_at = header;
            let columns_at = rows_at + rows.len();
            let array_at = columns_at + columns.len();
            let mut body = u32s(&[u32::from(long)]);
            body.extend(u16s(&[2, 2]));
            body.extend(u32s(&[
                u32::try_from(rows_at).expect("small"),
                u32::try_from(columns_at).expect("small"),
                u32::try_from(array_at).expect("small"),
            ]));
            body.extend(rows);
            body.extend(columns);
            body.extend(array);
            let bytes = subtable(6, &body);
            let table = IndexArray::parse(&bytes, false).expect("readable");
            assert_eq!(table.cell(3, 4), Cell::Value(-70), "size {size}");
            assert_eq!(table.cell(3, 9), Cell::Value(0), "size {size}");
            assert_eq!(table.cell(9, 4), Cell::Value(0), "size {size}");
            assert_eq!(table.cell(3, 5), Cell::Malformed, "size {size}");
        }
    }

    /// A format 1 value list pops the kerning stack's top first, one glyph a
    /// value, until the list's `0xFFFF`, into the advance or across the line
    /// into the `y_offset`; a value finding the stack empty, or a list the
    /// value table does not hold, ends the list, each named once.
    #[test]
    fn a_value_list_pops_the_stack_until_its_end() {
        let site = super::site(0);
        // Two lists: 10 and −20 from value 0, 7 and 8 from value 3.
        let table = u16s(&[10, 0xFFEC, 0xFFFF, 7, 8, 0xFFFF]);
        let values = Bytes::new(&table);
        let mut buffer = Buffer::from_glyphs(&[1, 2, 3]);
        let mut stack: Vec<usize> = vec![0, 1, 2];
        let mut warnings: Vec<Warning> = Vec::new();
        pop(values, 0, false, &mut stack, &mut buffer, &mut warnings);
        let advances: Vec<i32> = buffer.glyphs().iter().map(|g| g.x_advance).collect();
        assert_eq!(advances, vec![0, -20, 10], "the top popped first");
        assert_eq!(stack, vec![0], "the list's two values popped two");
        assert!(warnings.is_empty(), "{warnings:?}");
        // Across the line: 7 pops glyph 0, and 8 finds the stack empty.
        pop(values, 3, true, &mut stack, &mut buffer, &mut warnings);
        assert_eq!(buffer.glyphs()[0].y_offset, 7);
        assert_eq!(buffer.glyphs()[0].x_advance, 0);
        assert!(stack.is_empty());
        assert_eq!(warnings, vec![Warning::KerningStackEmpty { site }]);
        // A list starting past the value table, twice, named once; the glyph
        // on the stack is neither kerned nor popped.
        let mut held: Vec<usize> = vec![1];
        for _ in 0..2 {
            pop(values, 9, false, &mut held, &mut buffer, &mut warnings);
        }
        assert_eq!(held, vec![1]);
        assert_eq!(buffer.glyphs()[1].x_advance, -20);
        assert_eq!(
            warnings,
            vec![
                Warning::KerningStackEmpty { site },
                Warning::MalformedAatSubtable { site },
            ]
        );
    }

    /// A vector kerns by its default plus each delta times its shared tuple's
    /// scalar, summed in 16.16 and rounded once, a half toward +∞: 11.5 to
    /// 12 and −11.5 to −11. A delta past the shared tuples adds nothing and is
    /// not read, one the vector does not hold is zero, and a vector holding
    /// fewer values than it is read for is malformed; at no instance a vector
    /// is its default.
    #[test]
    fn a_vector_is_its_default_plus_its_scaled_deltas_rounded_once() {
        let mut warnings: Vec<Warning> = Vec::new();
        let words =
            |values: &[i16]| -> Vec<u8> { values.iter().flat_map(|v| v.to_be_bytes()).collect() };
        // Scalars of one half, one quarter and one.
        let mut vectors = at_scalars(&[32_768, 16_384, 65_536], 1_000);
        let mut value = |vector: &[i16], width: u32| {
            let bytes = words(vector);
            vectors.value(Bytes::new(&bytes), width, &mut warnings)
        };
        assert_eq!(
            value(&[100, 5, -10, 7], 4),
            Some(107),
            "100 + 2.5 − 2.5 + 7"
        );
        assert_eq!(
            value(&[100, 6, -10, 7], 4),
            Some(108),
            "100 + 3 − 2.5 + 7: 107.5"
        );
        assert_eq!(value(&[10, 3], 2), Some(12), "11.5");
        assert_eq!(value(&[-10, -3], 2), Some(-11), "−11.5");
        assert_eq!(
            value(&[10, 3], 1),
            Some(10),
            "a vector of its default alone"
        );
        assert_eq!(
            value(&[10, 3, 4, 1], 9),
            Some(14),
            "10 + 1.5 + 1 + 1, the five deltas past the tuples unread"
        );
        assert_eq!(value(&[10, 3], 3), None, "a second delta the vector lacks");
        assert_eq!(value(&[], 1), None, "no default");
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut none = Vectors::none(&Limits::DEFAULT);
        let bytes = words(&[-40, 9, 9]);
        assert_eq!(none.value(Bytes::new(&bytes), 3, &mut warnings), Some(-40));
        assert_eq!(
            none.value(Bytes::new(&bytes[..2]), 3, &mut warnings),
            Some(-40)
        );
    }

    /// The deltas a vector is read for are charged to the allowance: past it
    /// a vector is its default, and the allowance is named once.
    #[test]
    fn a_vector_past_the_allowance_is_its_default() {
        let mut warnings: Vec<Warning> = Vec::new();
        let mut vectors = at_scalars(&[65_536, 65_536], 3);
        let bytes: Vec<u8> = [10i16, 1, 2].iter().flat_map(|v| v.to_be_bytes()).collect();
        let vector = Bytes::new(&bytes);
        assert_eq!(vectors.value(vector, 3, &mut warnings), Some(13));
        for _ in 0..2 {
            assert_eq!(vectors.value(vector, 3, &mut warnings), Some(10));
        }
        assert_eq!(
            warnings,
            vec![Warning::VariationBudgetExceeded { table: super::KERX }]
        );
    }

    /// A cell of a subtable of vectors names the vector its offset reaches:
    /// from the subtable, where zero, which would name its header, names
    /// none; from format 6's kerning vectors, where zero is the first; and
    /// past the bytes, nothing a reader can use.
    #[test]
    fn a_cell_of_vectors_names_the_vector_its_offset_reaches() {
        let bytes = u16s(&[1, 2, 3, 4]);
        let base = Bytes::new(&bytes);
        assert_eq!(vector_at(base, 0, true), Cell::Absent);
        assert_eq!(vector_at(base, 0, false), Cell::Vector(base));
        assert_eq!(
            vector_at(base, 4, true),
            base.at(4).map_or(Cell::Malformed, Cell::Vector)
        );
        assert_eq!(vector_at(base, 8, true), Cell::Vector(Bytes::new(&[])));
        assert_eq!(vector_at(base, 9, false), Cell::Malformed);
        // Format 0's pair names its vector by an offset from the subtable's
        // start: here 34, past the header, the search fields and the pair.
        let mut body = u32s(&[1, 6, 0, 0]);
        body.extend(u16s(&[1, 2, 34, 77, 3]));
        let bytes = subtable(0, &body);
        let table = Pairs::parse(&bytes, true).expect("readable");
        match table.cell(1, 2) {
            Cell::Vector(vector) => assert_eq!((vector.u16(0), vector.u16(2)), (Some(77), Some(3))),
            other => panic!("not a vector: {other:?}"),
        }
        assert_eq!(table.cell(2, 1), Cell::Absent);
    }

    /// A value list of vectors pops one glyph a vector, each a vector's width
    /// of values on from the last, and ends at the single `0xFFFF`: two
    /// vectors of three, a default and two deltas at scalars of one and one
    /// half.
    #[test]
    fn a_value_list_of_vectors_steps_a_vector_at_a_time() {
        let table = u16s(&[10, 2, 4, 0xFFF6, 0xFFFE, 6, 0xFFFF]);
        let mut buffer = Buffer::from_glyphs(&[1, 2, 3]);
        let mut stack: Vec<usize> = vec![0, 1, 2];
        let mut warnings: Vec<Warning> = Vec::new();
        let mut vectors = at_scalars(&[65_536, 32_768], 1_000);
        let mut values = Values {
            width: Some(3),
            vectors: &mut vectors,
        };
        let list = List {
            table: Bytes::new(&table),
            first: 0,
            cross: false,
            site: super::site(0),
        };
        pop_values(&list, &mut stack, &mut buffer, &mut values, &mut warnings);
        let advances: Vec<i32> = buffer.glyphs().iter().map(|g| g.x_advance).collect();
        // 10 + 2 + 2 on the top, glyph 2; −10 − 2 + 3 on glyph 1.
        assert_eq!(advances, vec![0, -9, 14]);
        assert_eq!(stack, vec![0]);
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}
