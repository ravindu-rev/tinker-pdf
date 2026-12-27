//! Text shaping: face bytes and glyph indices in, substituted glyphs and
//! integer positions out, through a face's OpenType Layout tables or, for a
//! face built for Apple's layout, its AAT tables, or, for a face whose layout
//! is a Graphite description, its Graphite passes.
//!
//! Design documentation: `docs/design/shaping.md`. Its first milestone is
//! here: the `GDEF`, `GSUB` and `GPOS` tables of ISO/IEC 14496-22, and the
//! machinery that executes a lookup list against a [`Buffer`]. Its second to
//! fifth are built on it: the default, Arabic and USE shapers ([`Shaper`]),
//! which map text to glyphs and decide which features run, and UAX #9
//! ([`bidi`]). [`aat`] reads Apple Advanced Typography's tables from Apple's
//! *TrueType Reference Manual*, and a face carrying a `morx` or a `kerx` and
//! no `GSUB` or `GPOS` is shaped through its chain and kerned by its `kerx`
//! (*AAT shaping*); [`graphite`] reads a Graphite description's tables and
//! runs its passes, and a face carrying a `Silf` and no `morx` is shaped
//! through them wherever its OpenType Layout tables declare nothing for the
//! run's script (*Graphite shaping*); and the standard's `JSTF`, a face's
//! justification suggestions, is read by [`jstf`] and justifies a shaped run
//! through [`Shaper::justify`], which elongates a joining run by kashida
//! where the face's priorities leave width, and [`Shaper::justify_within`],
//! which justifies the part of a run a context was shaped beside
//! (*Justification*).
//!
//! **The eleventh leaf.** Ruling 8's August 2026 amendment makes the test of
//! a leaf the definition rather than the list: *a leaf is any crate that takes
//! bytes and plain parameters and returns bytes and values, whatever the list
//! says.* Nothing below knows what a PDF, a page, a content stream or a CSS
//! property is. What arrives is a face's table bytes and some glyph indices;
//! what leaves is glyph indices and six integers each.
//!
//! # Integer, and denied at compile time
//!
//! `#![deny(clippy::float_arithmetic)]` is at the top of this file because
//! `docs/design/shaping.md` puts it there, and the reason is ruling 4. Every
//! number in this crate is a font design unit — the `FWORD`s the tables carry,
//! widened to `i32` — so a run shaped on linux, windows, macos and wasm is the
//! same run. Scaling to points is `units * size / upem`, which happens in the
//! consumer: one multiply and one divide, both correctly rounded by IEEE 754
//! and therefore identical everywhere, which is the side of ruling 4's line
//! the rule explicitly allows.
//!
//! The lint is not decoration. A shaper that accumulated advances in `f32`
//! would agree with itself on every machine anybody tested it on and diverge
//! on one nobody did, and the divergence would be a line of Arabic that
//! wrapped one word earlier.
//!
//! # Never panicking is the load-bearing property
//!
//! A `GSUB` table is a graph of 16-bit offsets, read from a file this engine
//! did not write. Offsets point anywhere, counts lie, lookups name each other
//! in cycles, and one substitution can turn five glyphs into five thousand.
//! Ruling 1 says none of that may panic, and three things discharge it:
//! [`read::Bytes`] makes every read a bounds check, [`limits::Limits`] bounds
//! the three ways execution can run away, and `fuzz/fuzz_targets/shape.rs`
//! drives arbitrary bytes as a face against arbitrary glyph runs.
//!
//! What a malformed table produces instead is a [`Warning`] naming the lookup
//! it came from — ruling 10's shape — and a buffer left as it stood.
//!
//! # Worked example
//!
//! ```
//! # // A face of four glyphs, 500 units wide each. Its `GSUB` joins 1 and 2 into 3, by
//! # // `liga`; its `GPOS` draws a 2 that follows a 3 fifty units closer, by `kern`.
//! # let bytes = |words: &[u16]| Vec::from_iter(words.iter().flat_map(|word| word.to_be_bytes()));
//! # let layout = |feature: [u16; 2], kind: u16, subtable: [u16; 12]| {
//! #     let scripts = [1, 0x6C61, 0x746E, 8, 4, 0, 0, 0xFFFF, 1, 0];
//! #     let features = [1, feature[0], feature[1], 8, 0, 1, 0];
//! #     let lookups = [1, 4, kind, 0, 1, 8];
//! #     bytes(&[&[1, 0, 10, 30, 44][..], &scripts, &features, &lookups, &subtable].concat())
//! # };
//! # let tables: [(&[u8; 4], Vec<u8>); 4] = [
//! #     (b"GPOS", layout([0x6B65, 0x726E], 2, [1, 18, 4, 0, 1, 12, 1, 2, 0xFFCE, 1, 1, 3])),
//! #     (b"GSUB", layout([0x6C69, 0x6761], 4, [1, 18, 1, 8, 1, 4, 3, 2, 2, 1, 1, 1])),
//! #     (b"hhea", bytes(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1])),
//! #     (b"hmtx", bytes(&[500, 0, 0, 0, 0])),
//! # ];
//! # let (mut face_bytes, mut data) = (bytes(&[1, 0, 4, 0, 0, 0]), vec![0; 0]);
//! # for (tag, table) in &tables {
//! #     let (at, length) = ((12 + 16 * tables.len() + data.len()) as u32, table.len() as u32);
//! #     face_bytes.extend([**tag, [0; 4], at.to_be_bytes(), length.to_be_bytes()].concat());
//! #     data.extend(table);
//! # }
//! # face_bytes.extend(data);
//! use tinker_pdf_font::Sfnt;
//! use tinker_pdf_shape::{Buffer, Layout, Limits, MarkWidths, Tag};
//!
//! let face = Sfnt::parse(&face_bytes).ok_or("it is a face")?;
//! let layout = Layout::parse(&face);
//!
//! let mut buffer = Buffer::from_glyphs(&[1, 2, 2]);
//! for at in 0..buffer.len() {
//!     let glyph = buffer.glyph_mut(at).ok_or("it is there")?;
//!     glyph.x_advance = i32::from(face.advance(glyph.glyph).unwrap_or(0));
//! }
//!
//! let limits = Limits::for_glyphs(buffer.len());
//! if let Some(gsub) = layout.gsub() {
//!     let lookups = gsub.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"liga")]);
//!     layout.substitute(&mut buffer, &lookups, limits);
//! }
//! if let Some(gpos) = layout.gpos() {
//!     let lookups = gpos.lookups_for(Tag::new(b"latn"), None, &[Tag::new(b"kern")]);
//!     layout.position(&mut buffer, &lookups, limits, MarkWidths::default());
//! }
//! // The face's ligature of 1 and 2, drawn closer to the 2 after it.
//! let drawn = buffer.glyphs().iter().map(|glyph| (glyph.glyph, glyph.x_advance));
//! assert_eq!(drawn.collect::<Vec<_>>(), [(3, 450), (2, 500)]);
//! # Ok::<(), &str>(())
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(clippy::float_arithmetic)]

pub mod aat;
mod apply;
mod arabic;
pub mod bidi;
pub mod buffer;
pub mod common;
pub mod gdef;
mod gpos;
pub mod graphite;
mod gsub;
mod indic;
pub mod jstf;
mod kashida;
pub mod limits;
pub mod read;
pub mod shape;
mod sort;
#[cfg(test)]
mod trace;
pub mod unicode;
mod universal;
pub mod variation;

pub use buffer::{Buffer, Direction, Insertion, ShapedGlyph};
pub use common::{
    ClassDef, Condition, ConditionSet, Coverage, Device, Feature, FeatureList,
    FeatureSubstitutions, FeatureVariations, LangSys, Lookup, LookupList, Script, ScriptList, Tag,
};
pub use gdef::{AttachList, Caret, Gdef, GlyphClass, LigCaretList};
pub use jstf::{
    Change, ExtenderGlyphs, Jstf, JstfLangSys, JstfMax, JstfModList, JstfPriority, JstfScript, Mode,
};
pub use limits::Limits;
pub use shape::{ColumnMetrics, Justified, Orientation, Plans, ShapedRun, Shaper, VerticalMetrics};
pub use variation::Deltas;

use std::sync::Arc;

use apply::{LookupIndex, Runner};
use common::Selected;
use read::Bytes;
use tinker_pdf_font::variation::{DesignSpace, VariationError};
use tinker_pdf_font::Sfnt;

/// Which of the two layout tables something came from.
///
/// Carried by every [`Warning`], because "lookup 12 was malformed" is not an
/// actionable sentence in a face that has a lookup 12 in each table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    /// `GSUB`, the substitution table.
    Gsub,
    /// `GPOS`, the positioning table.
    Gpos,
}

impl Table {
    /// The table's tag, as a face's table directory spells it.
    #[must_use]
    pub const fn tag(self) -> Tag {
        match self {
            Table::Gsub => Tag::new(b"GSUB"),
            Table::Gpos => Tag::new(b"GPOS"),
        }
    }
}

impl core::fmt::Display for Table {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Table::Gsub => "GSUB",
            Table::Gpos => "GPOS",
        })
    }
}

/// Something a face asked for that this crate refused to do.
///
/// Ruling 10: every leniency action names the object it touched, so that "it
/// shaped" and "it shaped cleanly" are different sentences. A warning here is
/// never fatal — the run continues with the offending lookup skipped, per
/// ruling 2 — and each distinct one is recorded once however often it fires,
/// because a hostile face can make one refusal happen a hundred thousand
/// times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    /// A lookup of a type this crate does not implement.
    ///
    /// Every type ISO/IEC 14496-22 defines is implemented, so in practice
    /// this is a face using a type from a later revision, or a byte of
    /// garbage where a type should be.
    UnknownLookupType {
        /// Which table the lookup came from.
        table: Table,
        /// Its index in that table's lookup list.
        lookup: u16,
        /// The type it claimed to be.
        kind: u16,
    },
    /// A subtable whose header could not be read.
    MalformedSubtable {
        /// Which table the lookup came from.
        table: Table,
        /// Its index in that table's lookup list.
        lookup: u16,
        /// Which of the lookup's subtables.
        subtable: u16,
    },
    /// An extension subtable pointed at another extension subtable, which
    /// 14496-22 forbids in as many words.
    ///
    /// Followed anyway, under [`Limits::max_extension_depth`], because a rule
    /// a conforming font obeys is not a defence against one that does not.
    ExtensionChained {
        /// Which table the lookup came from.
        table: Table,
        /// Its index in that table's lookup list.
        lookup: u16,
    },
    /// Extension indirections exceeded [`Limits::max_extension_depth`], which
    /// is what a subtable pointing at itself produces.
    ExtensionTooDeep {
        /// Which table the lookup came from.
        table: Table,
        /// Its index in that table's lookup list.
        lookup: u16,
    },
    /// A contextual lookup named a lookup that named a lookup, past
    /// [`Limits::max_nesting_depth`].
    NestingTooDeep {
        /// Which table the lookup came from.
        table: Table,
        /// The lookup that was not run.
        lookup: u16,
    },
    /// A rule named a lookup index the lookup list does not have.
    MissingLookup {
        /// Which table the reference came from.
        table: Table,
        /// The index named.
        lookup: u16,
    },
    /// A rule's input sequence was longer than
    /// [`Limits::max_context_length`], so it was refused rather than
    /// truncated — a truncated match is a different rule silently applied.
    ContextTooLong {
        /// Which table the rule came from.
        table: Table,
    },
    /// [`Limits::max_operations`] was reached; the rest of the lookup list
    /// did not run.
    OperationBudgetExceeded {
        /// Which table was running.
        table: Table,
    },
    /// [`Limits::max_glyphs`] would have been exceeded by a substitution, so
    /// the substitution did not happen — or by a dotted circle the shaper
    /// puts under a broken cluster's mark before `GSUB` runs, named under
    /// `GSUB`, whose buffer it is, so that cluster and the run's later broken
    /// ones went without.
    GlyphBudgetExceeded {
        /// Which table was running.
        table: Table,
    },
    /// A glyph of an upright run had no vertical metrics of its own — the
    /// face carries no `vhea` and `vmtx`, or its `vmtx` ends before the
    /// glyph's entry, or no box to take an origin from — so its advance or
    /// its origin was synthesized: one em down, the origin `880/1000` of an
    /// em above the baseline (`docs/design/shaping.md`, *Vertical shaping*).
    ///
    /// Recorded once per run, however many glyphs it covers: the fact worth
    /// saying is that the column was set on a synthesis, and the face is the
    /// object it touched.
    VerticalMetricsSynthesized,
    /// A layout table of the face's that this crate does not run, so the run
    /// was shaped without it: where it is the face's only one, by `cmap` and
    /// `hmtx` alone.
    ///
    /// `table` names the table that was not run. A face with no readable
    /// `GSUB` or `GPOS` is named by each AAT table it carries that this crate
    /// does not run (`docs/design/shaping.md`, *AAT shaping*): `mort`, the
    /// predecessor table the design names a non-goal, where the face carries
    /// no `morx` or `Silf`; a `morx`
    /// this crate cannot read — a version other than 2 or 3, or a header cut
    /// short — whose run is not substituted; and a `kerx` it cannot read — a
    /// version other than 2, 3 or 4, or a header cut short — whose run is not
    /// kerned. Recorded once per run, whatever the run holds, because the
    /// fact is the face's and the run is what it touched. An `ankr` this crate
    /// cannot read — a version other than 0, or a header or lookup table that
    /// cannot be read — is named where a `kerx` attachment action asks it for
    /// a point, and that action attaches nothing; and a `trak` it cannot read —
    /// a version other than 1.0, a format other than 0, or data that runs past
    /// the table — is named in a run shaped at a size, which is not tracked.
    TableNotRun {
        /// The table, as the face's table directory spells it.
        table: Tag,
    },
    /// Something a run's Graphite description asked for that this crate
    /// refused to do (`docs/design/shaping.md`, *Graphite shaping*): a table
    /// it cannot read, a pass, a rule's code, an attachment or a ceiling, as
    /// [`graphite::Refusal`] names it. Each is recorded once a run.
    Graphite {
        /// What was refused.
        refusal: graphite::Refusal,
    },
    /// An AAT state machine took [`Limits::max_transitions`] transitions in
    /// one subtable without finishing its run, so it stopped where it stood
    /// and the run is as it left it.
    ///
    /// What a machine whose entries hold their position with `dontAdvance`
    /// and never let go produces; text-rendering-tests `MORX-24` and
    /// `MORX-36` are two (`docs/design/shaping.md`, *Warnings and
    /// ceilings*).
    TransitionBudgetExceeded {
        /// The subtable whose machine stopped.
        site: aat::Site,
    },
    /// An AAT subtable whose header could not be read, or whose machine
    /// needed a state, an entry or a class column its tables do not hold, so
    /// the subtable did not run, or stopped where that was asked; or one
    /// whose entry named a list, a cell or an action its tables do not hold,
    /// so that entry did nothing and the machine went on.
    MalformedAatSubtable {
        /// The subtable.
        site: aat::Site,
    },
    /// An AAT lookup table of a format the manual does not define, so it
    /// answered nothing for any glyph.
    UnknownLookupFormat {
        /// The subtable holding the lookup table.
        site: aat::Site,
        /// The format it claimed.
        format: u16,
    },
    /// An AAT subtable of a type or format this crate does not run, so it was
    /// skipped and the table went on: a `morx` subtable of type 3, reserved,
    /// or above 5, unknown; and a `kerx` subtable of a format the chapter does
    /// not define — 3, 5, 7 and above. `kind` is the coverage's low byte
    /// either way.
    SubtableTypeNotRun {
        /// The subtable.
        site: aat::Site,
        /// The type its coverage's low byte claimed.
        kind: u8,
    },
    /// A `morx` chain whose header or feature entries could not be read, or
    /// whose length runs past its table, so neither it nor any chain after
    /// it ran: a chain's length is the only way to the next.
    MalformedChain {
        /// The table.
        table: Tag,
        /// The chain, counting from zero.
        chain: u32,
    },
    /// An AAT table's chains and subtables reached
    /// [`Limits::max_subtables`], so the rest of them were not read.
    SubtableBudgetExceeded {
        /// The table.
        table: Tag,
    },
    /// A `morx` chain's feature entries passed
    /// [`Limits::max_feature_entries`], so the ones past it were not read
    /// and set no flag.
    FeatureEntryBudgetExceeded {
        /// The table.
        table: Tag,
        /// The chain, counting from zero.
        chain: u32,
    },
    /// A contextual subtable's entry named a substitution table the
    /// subtable does not hold — its offset past the array of offsets, which
    /// ends where the first table begins, or past the subtable — so the glyph
    /// it would have substituted stands.
    SubstitutionTableMissing {
        /// The subtable.
        site: aat::Site,
        /// The index the entry named.
        index: u16,
    },
    /// An OpenType feature tag a caller asked for that no AAT feature
    /// answers (`docs/design/shaping.md`, *The mapping*), so it asked a
    /// `morx` chain for nothing.
    FeatureNotInAat {
        /// The tag.
        tag: Tag,
    },
    /// A ligature subtable's action reached past the glyphs the component
    /// stack keeps — the sixteen pushed last, the `mort` chapter's depth,
    /// [`aat::COMPONENT_STACK`] — to one dropped for them, so its action list
    /// ended there, the glyphs it had made standing.
    ComponentStackFull {
        /// The subtable.
        site: aat::Site,
    },
    /// A ligature subtable's action popped a component stack nothing more had
    /// been pushed on, so its action list ended there, the glyphs it had made
    /// standing.
    ComponentStackEmpty {
        /// The subtable.
        site: aat::Site,
    },
    /// An insertion subtable's insertion would have taken the run past
    /// [`Limits::max_glyphs`], so it was not made — refused rather than
    /// grown, as [`Warning::GlyphBudgetExceeded`] refuses a `GSUB` multiple
    /// substitution — and the machine went on.
    InsertionBudgetExceeded {
        /// The subtable.
        site: aat::Site,
    },
    /// A `kerx` subtable of vertical kerning values met in an upright run,
    /// so it was not run: vertical `kerx` is ROADMAP row FT-07b's, and
    /// refused by name until it is (ruling 3). Along a line such a subtable
    /// is not for the run, and names nothing.
    VerticalKerningNotRun {
        /// The subtable.
        site: aat::Site,
    },
    /// A contextual kerning subtable's entry pushed a glyph on a full
    /// kerning stack — the chapter's "up to eight glyphs",
    /// [`aat::KERNING_STACK`] — so the glyph was not pushed and the machine
    /// went on.
    KerningStackFull {
        /// The subtable.
        site: aat::Site,
    },
    /// A contextual kerning subtable's value found no glyph on the kerning
    /// stack to pop, so its value list ended there, the glyphs it had kerned
    /// standing.
    KerningStackEmpty {
        /// The subtable.
        site: aat::Site,
    },
    /// A face's `trak` holds tracking for vertical text, met in an upright run
    /// shaped at a size, so the run was not tracked: vertical `trak` is
    /// ROADMAP row FT-07b's, and refused by name until it is (ruling 3).
    /// Horizontal tracking is not for a column, and names nothing there.
    VerticalTrackingNotRun,
    /// A `kerx` attachment subtable's action named a glyph's control points —
    /// by number, or as its anchor points on a face with no `ankr` — on a
    /// face that stores none: a face with no `glyf`, a CFF face's outlines
    /// numbering no points, or a table read without its face. The current
    /// glyph was not attached and the machine went on (ruling 3's refusal by
    /// name, `docs/design/shaping.md`, *`kerx`*).
    NoControlPoints {
        /// The subtable.
        site: aat::Site,
    },
    /// A `kerx` attachment subtable's action named a point its glyph does not
    /// hold — a control point past the glyph's points or of a glyph whose
    /// points cannot be numbered, or an anchor point of a glyph `ankr` gives
    /// no entry or not that many points — so the current glyph was not
    /// attached and the machine went on.
    AttachmentPointMissing {
        /// The subtable.
        site: aat::Site,
    },
    /// A `GSUB` or `GPOS` of version 1.1 whose `FeatureVariations` this
    /// crate does not read — a major version other than 1, or an offset or a
    /// header past the table — so the run resolved the table's features
    /// through its feature list as written (`docs/design/shaping.md`,
    /// *Variation-aware shaping*). Recorded once a run.
    FeatureVariationsNotRead {
        /// The table.
        table: Table,
    },
    /// A `FeatureVariations` record this crate could not read at the run's
    /// position, so its condition set failed and the next record was tested,
    /// as the specification has it: a condition of a format other than 1,
    /// the one the edition defines; a condition on an axis the face does not
    /// have, whose record the chapter has "ignored"; a condition set or a
    /// condition past the table; or a matching record whose substitution
    /// table is of a major version other than 1, whose records are not in
    /// ascending order of feature index, or which names an alternate feature
    /// table past it. The first such record of a run's selection, once.
    VariationRecordRefused {
        /// The table.
        table: Table,
        /// The record, counting from zero.
        record: u32,
    },
    /// Variation data the variation reader refused (`tinker_pdf_font::
    /// variation`), with the reader's own reason, so the run left alone what
    /// it would have moved: an `fvar` or `avar` whose design space the
    /// reader refuses, named where the face's `GSUB` or `GPOS` carries a
    /// `FeatureVariations` or its `GDEF` an item variation store, or the run
    /// was given coordinates — the face is then shaped as one that does not
    /// vary; `GDEF`'s item variation store, refused or of another axis
    /// count than the face's, or a delta set a value names past it — an
    /// outer index past its subtables, an inner one past a subtable's rows —
    /// whose values then keep the table's own; and a run's advances at an
    /// instance, from an `HVAR` refused, its store, its advance map or a
    /// delta set past them, or a `gvar` refused or a glyph's phantom points
    /// it refuses, whose advances are then `hmtx`'s; an upright run's metrics
    /// there, from a `VVAR` or a `gvar` refused the same ways, whose heights
    /// and origins are then the face's own; and a `kerx` at an instance, from
    /// a `gvar` refused, whose vectors then kern by their defaults, or a
    /// glyph's points it refuses, which an attachment then reads as stored.
    /// The first refusal of a run for each table, once.
    VariationDataRefused {
        /// The table whose data was refused, as the face's table directory
        /// spells it.
        table: Tag,
        /// Why.
        error: VariationError,
    },
    /// A reader of a table's variation data reached
    /// [`Limits::max_variation_reads`], so it stopped where it stood: a
    /// `FeatureVariations` selection selected no record, and the table's
    /// features resolved through its feature list as written; `GDEF`'s,
    /// `HVAR`'s or `VVAR`'s item variation store, whose regions or rows a run
    /// read past it, added nothing more; `gvar`'s phantom points, whose
    /// decoded point deltas a run's metrics read past it, moved no more
    /// advances and no more vertical origins, which were then the face's own;
    /// `kerx`'s vectors, whose shared tuples' axes and deltas a run read past
    /// it, which then kerned by their defaults; and the control points `gvar`
    /// moves for a `kerx` attachment, whose decoded point deltas a run read
    /// past it, which were then read as stored. Recorded once a run for each
    /// table.
    VariationBudgetExceeded {
        /// The table, as the face's table directory spells it.
        table: Tag,
    },
    /// A justify call ([`Shaper::justify`]) met a language system of more
    /// `JSTF` priorities than [`Limits::max_jstf_priorities`], so the ones
    /// past the ceiling were not tried (`docs/design/shaping.md`,
    /// *Justification*, *Bounds*). Recorded once a call.
    JstfPriorityBudgetExceeded,
    /// A `JstfMax` lookup a justify call did not run: a contextual
    /// positioning lookup — type 7 or 8, once an extension is followed —
    /// which the `JSTF` chapter excludes from a `JstfMax`, one whose type is
    /// none of `GPOS`'s, or one whose offset is NULL or whose header is not
    /// in the table. The priority's other `JstfMax` lookups run. Named by
    /// the priority, counting from zero in its language system, and the
    /// lookup's index in that priority's `JstfMax`; a lookup that runs is
    /// named by the lookup runner's own warnings, `table` `GPOS`, by the same
    /// index.
    JstfMaxLookupNotRun {
        /// The priority.
        priority: u16,
        /// The lookup's index in the priority's `JstfMax`.
        lookup: u16,
    },
    /// A justify call's kashida would have taken the run past
    /// [`Limits::max_glyphs`], so the extender glyph was not inserted, nor
    /// any after it (`docs/design/shaping.md`, *Kashida: opportunities and
    /// their ranking*). Names the extender and the cluster it would have
    /// carried, once a call.
    KashidaBudgetExceeded {
        /// The extender glyph refused.
        glyph: u16,
        /// The cluster it would have carried.
        cluster: u32,
    },
}

/// What positioning does with the advance a mark glyph arrived with.
///
/// # Why this is a parameter rather than a rule
///
/// A face has to write *something* in `hmtx` for every glyph, and for a
/// combining accent it usually writes the same advance as everything else —
/// the aots fixtures are an honest example, with one horizontal metric of
/// 1500 units covering all hundred glyphs. A mark drawn with that advance
/// pushes the pen along and the word comes apart, so a shaper zeroes it.
///
/// It is a parameter and not a rule because it is not the same answer for
/// every script. A combining mark in Latin, Arabic and Hebrew is
/// non-spacing; a Hangul jamo classified as a mark is not; and an Indic
/// shaper handles the question inside its own reordering rather than here.
/// `docs/design/shaping.md` puts the per-script answer in milestones 2, 4 and
/// 5, so this milestone exposes the mechanism and takes the caller's word.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkWidths {
    /// Zero the advance of every glyph `GDEF` calls a mark, before
    /// attachment is resolved. What a default, Arabic or Hebrew shaper wants.
    #[default]
    ZeroByGdef,
    /// Leave every advance exactly as the caller supplied it.
    AsSupplied,
}

/// A `GSUB` or `GPOS` table.
///
/// The two have the same header — three offsets and, from version 1.1, a
/// fourth — and differ only in what a lookup means, so one type reads both
/// and [`Table`] says which one this is.
#[derive(Clone, Copy, Debug)]
pub struct LayoutTable<'a> {
    data: Bytes<'a>,
    which: Table,
    /// The `FeatureVariations` record the table resolves its features
    /// through: the one [`LayoutTable::at`] selected, `None` for a table not
    /// placed or placed where none is selected.
    variation: Option<Selected<'a>>,
}

impl<'a> LayoutTable<'a> {
    /// Reads a layout table.
    ///
    /// `None` for a major version other than 1, which is the only one that
    /// exists; a face claiming version 2 is claiming a format nobody has
    /// written down, and reading it as though it were version 1 would be
    /// guessing.
    #[must_use]
    pub fn parse(bytes: &'a [u8], which: Table) -> Option<Self> {
        let data = Bytes::new(bytes);
        if data.u16(0)? != 1 {
            return None;
        }
        Some(Self {
            data,
            which,
            variation: None,
        })
    }

    /// Which of the two tables this is.
    #[must_use]
    pub const fn table(&self) -> Table {
        self.which
    }

    /// Where the table's bytes are, and how many: what [`Plans`] tells one
    /// face's tables from another's by.
    pub(crate) fn key(&self) -> (usize, usize) {
        let bytes = self.data.as_slice();
        (bytes.as_ptr() as usize, bytes.len())
    }

    /// The table's minor version: 0, or 1 where it carries feature
    /// variations.
    #[must_use]
    pub fn minor_version(&self) -> u16 {
        self.data.u16(2).unwrap_or(0)
    }

    /// The scripts the face declares.
    #[must_use]
    pub fn scripts(&self) -> ScriptList<'a> {
        ScriptList::new(self.data.offset16(4).unwrap_or(Bytes::new(&[])))
    }

    /// The features the face carries.
    #[must_use]
    pub fn features(&self) -> FeatureList<'a> {
        FeatureList::new(self.data.offset16(6).unwrap_or(Bytes::new(&[])))
    }

    /// The lookups the face carries.
    #[must_use]
    pub fn lookups(&self) -> LookupList<'a> {
        LookupList::new(self.data.offset16(8).unwrap_or(Bytes::new(&[])))
    }

    /// The feature variations table, in a variable face at version 1.1;
    /// `None` for a NULL offset, and for one past the table.
    #[must_use]
    pub fn feature_variations(&self) -> Option<FeatureVariations<'a>> {
        if self.minor_version() < 1 {
            return None;
        }
        self.data.offset32(10).map(FeatureVariations::new)
    }

    /// The table placed at a position in its face's design space
    /// (`docs/design/shaping.md`, *Variation-aware shaping*): its features
    /// resolved through the `FeatureVariations` record the position selects,
    /// and what selecting it refused.
    ///
    /// `coordinates` are 2.14, one an axis in `fvar`'s order, the default's
    /// zero past them, and `axes` the face's axis count: a face with none
    /// does not vary, its variation data "ignored" as the `fvar` chapter
    /// says, and its table comes back unplaced. A table of version 1.0, or
    /// one whose offset is NULL, selects nothing; one whose table this crate
    /// cannot read is named ([`Warning::FeatureVariationsNotRead`]), as is
    /// the first record it refuses ([`Warning::VariationRecordRefused`]) and
    /// an allowance spent ([`Warning::VariationBudgetExceeded`]), under
    /// [`Limits::max_variation_reads`].
    #[must_use]
    pub fn at(&self, coordinates: &[i16], axes: usize, limits: &Limits) -> (Self, Vec<Warning>) {
        let mut placed = Self {
            variation: None,
            ..*self
        };
        let mut warnings = Vec::new();
        if axes == 0 || self.minor_version() < 1 {
            return (placed, warnings);
        }
        let variations = match self.data.u32(10) {
            Some(0) => return (placed, warnings),
            Some(offset) => usize::try_from(offset)
                .ok()
                .and_then(|at| self.data.at(at))
                .map(FeatureVariations::new),
            None => None,
        };
        let Some(variations) = variations else {
            warnings.push(Warning::FeatureVariationsNotRead { table: self.which });
            return (placed, warnings);
        };
        let mut left = limits.max_variation_reads;
        let selection = variations.select(coordinates, axes, &mut left);
        if selection.not_read {
            warnings.push(Warning::FeatureVariationsNotRead { table: self.which });
        }
        if let Some(record) = selection.refused {
            warnings.push(Warning::VariationRecordRefused {
                table: self.which,
                record,
            });
        }
        if selection.spent {
            warnings.push(Warning::VariationBudgetExceeded {
                table: self.which.tag(),
            });
        }
        placed.variation = selection.selected;
        (placed, warnings)
    }

    /// The `FeatureVariations` record the table resolves its features
    /// through, by its index, where [`LayoutTable::at`] selected one.
    #[must_use]
    pub fn variation_record(&self) -> Option<u32> {
        self.variation.map(|selected| selected.record)
    }

    /// Feature `index` as the table resolves it: the alternate feature table
    /// the selected record's substitutions name for it, or the feature list's
    /// own (chapter 2, 'FeatureTableSubstitution table'). Every place this
    /// crate resolves a feature asks this.
    #[must_use]
    pub fn feature(&self, index: u16) -> Option<Feature<'a>> {
        if let Some(Selected {
            substitutions: Some(substitutions),
            ..
        }) = self.variation
        {
            if let Some(alternate) = substitutions.find(index) {
                return Some(alternate);
            }
        }
        self.features().get(usize::from(index))
    }

    /// The lookups `rvrn` runs, the registry's required variation alternates
    /// (`docs/design/shaping.md`, *`rvrn`*): those of each feature tagged
    /// `rvrn` that the run's language system names — `DFLT`'s where the face
    /// declares no `script`, the default language system where it declares
    /// no `language` — resolved through the selected record, its required
    /// feature not among them; and where that language system names none,
    /// those of the first feature record tagged `rvrn` in the feature list,
    /// the record the registry asks a face to put first for language-
    /// independent results. In lookup-list order, each once, every one
    /// reaching every glyph.
    #[must_use]
    pub fn rvrn_lookups(&self, script: Tag, language: Option<Tag>) -> Vec<(u16, u32)> {
        let rvrn = Tag::new(b"rvrn");
        let list = self.features();
        let scripts = self.scripts();
        let mut indices: Vec<u16> = Vec::new();
        if let Some(lang) = scripts
            .find(script)
            .or_else(|| scripts.find(Tag::DEFAULT_SCRIPT))
            .and_then(|found| found.lang_sys(language))
        {
            for n in 0..lang.len() {
                if let Some(index) = lang.feature(n) {
                    if list.tag(usize::from(index)) == Some(rvrn) {
                        indices.push(index);
                    }
                }
            }
        }
        if indices.is_empty() {
            if let Some(index) = (0..list.len()).find(|index| list.tag(*index) == Some(rvrn)) {
                indices.extend(u16::try_from(index).ok());
            }
        }
        let mut lookups: Vec<(u16, u32)> = Vec::new();
        for index in indices {
            let Some(feature) = self.feature(index) else {
                continue;
            };
            for n in 0..feature.len() {
                if let Some(lookup) = feature.lookup(n) {
                    lookups.push((lookup, Buffer::GLOBAL));
                }
            }
        }
        crate::sort::ascending(&mut lookups);
        lookups.dedup();
        lookups
    }

    /// Which lookups to run for a script, a language and a set of features.
    ///
    /// # Sorted, and deduplicated, and both matter
    ///
    /// The specification says lookups are applied "in the order they appear
    /// in the lookup list", not in the order the features naming them appear
    /// — so this returns indices in ascending order whatever order the
    /// feature tags arrived in. And a lookup named by two of the requested
    /// features runs **once**: `liga` and `clig` routinely share one, and
    /// running it twice would ligate the ligature.
    ///
    /// The language system's *required* feature is always included, whether
    /// or not the caller asked for it, because that is what "required" means:
    /// a face that puts its Arabic joining behind a required feature is
    /// entitled to have it run.
    ///
    /// A script the face does not declare falls back to `DFLT`, and a
    /// language it does not declare falls back to the script's default
    /// language system. Both fallbacks are the specification's own and not
    /// leniencies: a face lists a script or a language only where it needs
    /// different behavior there.
    #[must_use]
    pub fn lookups_for(&self, script: Tag, language: Option<Tag>, features: &[Tag]) -> Vec<u16> {
        let wanted: Vec<(Tag, u32)> = features.iter().map(|tag| (*tag, !0)).collect();
        self.lookups_for_masked(script, language, &wanted)
            .into_iter()
            .map(|(lookup, _)| lookup)
            .collect()
    }

    /// The same, with each requested feature carrying the mask of the glyphs
    /// it is turned on at.
    ///
    /// # Two features naming one lookup
    ///
    /// The masks are **or-ed**, not concatenated: a lookup `liga` and `clig`
    /// share runs once, over the union of the glyphs either feature reaches.
    /// That is the same deduplication [`LayoutTable::lookups_for`] documents,
    /// carried through the extra field — running the shared lookup twice with
    /// two masks would ligate the ligature, which is the bug the dedup exists
    /// to stop.
    ///
    /// The language system's required feature is included with
    /// [`Buffer::GLOBAL`], because "required" is a statement about the run and
    /// not about a position in it.
    #[must_use]
    pub fn lookups_for_masked(
        &self,
        script: Tag,
        language: Option<Tag>,
        features: &[(Tag, u32)],
    ) -> Vec<(u16, u32)> {
        let scripts = self.scripts();
        let Some(script) = scripts
            .find(script)
            .or_else(|| scripts.find(Tag::DEFAULT_SCRIPT))
        else {
            return Vec::new();
        };
        let Some(lang) = script.lang_sys(language) else {
            return Vec::new();
        };
        let list = self.features();
        let mut wanted: Vec<(u16, u32)> = Vec::new();
        if let Some(required) = lang.required_feature() {
            wanted.push((required, Buffer::GLOBAL));
        }
        for n in 0..lang.len() {
            let Some(index) = lang.feature(n) else {
                continue;
            };
            let Some(tag) = list.tag(usize::from(index)) else {
                continue;
            };
            for (wanted_tag, mask) in features {
                if *wanted_tag == tag {
                    wanted.push((index, *mask));
                }
            }
        }
        let mut lookups: Vec<(u16, u32)> = Vec::new();
        for (index, mask) in wanted {
            let Some(feature) = self.feature(index) else {
                continue;
            };
            for n in 0..feature.len() {
                if let Some(lookup) = feature.lookup(n) {
                    lookups.push((lookup, mask));
                }
            }
        }
        crate::sort::ascending(&mut lookups);
        let mut merged: Vec<(u16, u32)> = Vec::new();
        for (lookup, mask) in lookups {
            match merged.last_mut() {
                Some(last) if last.0 == lookup => last.1 |= mask,
                _ => merged.push((lookup, mask)),
            }
        }
        merged
    }
}

/// A face's OpenType Layout tables, together.
///
/// The three are held as one because they are read as one: a lookup flag in
/// `GSUB` is meaningless without `GDEF`'s glyph classes, and a mark
/// attachment in `GPOS` is meaningless without the ligature components
/// `GSUB` recorded. `JSTF` rides beside them, because its suggestions are
/// indices into the other two's lookup lists.
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout<'a> {
    gdef: Option<Gdef<'a>>,
    gsub: Option<LayoutTable<'a>>,
    gpos: Option<LayoutTable<'a>>,
    jstf: Option<Jstf<'a>>,
    /// What the face's `fvar` says of its design space.
    space: Space,
    /// Where [`Layout::at`] placed the layout: the coordinates it was given,
    /// `None` for the face as it stands.
    coordinates: Option<&'a [i16]>,
}

/// What a face's `fvar` says of its design space, as the variation reader
/// reads it (`docs/design/shaping.md`, *The coordinates, and the axes they
/// are read on*).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Space {
    /// No `fvar`: a face that does not vary, unless coordinates are given,
    /// which then name its axes — a static instance's case.
    #[default]
    Unstated,
    /// The axes `fvar` names; none is a face that does not vary.
    Axes(u16),
    /// An `fvar` or `avar` the reader refuses: a face that does not vary,
    /// named where that matters.
    Refused(VariationError),
}

/// `fvar`, as the table directory spells it.
const FVAR: u32 = u32::from_be_bytes(*b"fvar");

/// `GDEF`, as the table directory spells it.
const GDEF: u32 = u32::from_be_bytes(*b"GDEF");
/// `GSUB`.
const GSUB: u32 = u32::from_be_bytes(*b"GSUB");
/// `GPOS`.
const GPOS: u32 = u32::from_be_bytes(*b"GPOS");
/// `JSTF`.
const JSTF: u32 = u32::from_be_bytes(*b"JSTF");

impl<'a> Layout<'a> {
    /// Reads whichever of the three tables a face carries.
    ///
    /// This is the only place `tinker-pdf-font` is used, and it is the whole
    /// reason for the dependency: `Sfnt` already disbelieves every offset and
    /// length in a table directory, and a second reader of the same twelve
    /// bytes in this workspace would be a second place for the same bug to
    /// live. A face with none of the three yields an empty [`Layout`] rather
    /// than an error — most faces in circulation have none, and "this face
    /// has no layout tables" is a fact about the face, not a failure.
    ///
    /// The face's design space is read with them, by the variation crate's
    /// one reader of `fvar` (`DesignSpace::read`): how many axes the face has
    /// is what its variation data is read against.
    #[must_use]
    pub fn parse(sfnt: &Sfnt<'a>) -> Self {
        let space = match DesignSpace::read(sfnt) {
            Ok(_) if sfnt.table(FVAR).is_none() => Space::Unstated,
            // `MAX_AXES` keeps the count inside sixteen bits.
            Ok(space) => Space::Axes(u16::try_from(space.axis_count()).unwrap_or(u16::MAX)),
            Err(error) => Space::Refused(error),
        };
        Self {
            gdef: sfnt.table(GDEF).and_then(Gdef::parse),
            gsub: sfnt
                .table(GSUB)
                .and_then(|bytes| LayoutTable::parse(bytes, Table::Gsub)),
            gpos: sfnt
                .table(GPOS)
                .and_then(|bytes| LayoutTable::parse(bytes, Table::Gpos)),
            jstf: sfnt.table(JSTF).and_then(Jstf::parse),
            space,
            coordinates: None,
        }
    }

    /// The same, from table bytes a caller already has.
    ///
    /// For a consumer whose tables did not arrive in an sfnt — a `WOFF`
    /// decompressor, a test that assembles one table by hand, or the fuzz
    /// target, which drives each table independently so that a malformed
    /// `GSUB` is reached without a valid directory in front of it.
    #[must_use]
    pub fn from_tables(
        gdef: Option<&'a [u8]>,
        gsub: Option<&'a [u8]>,
        gpos: Option<&'a [u8]>,
    ) -> Self {
        Self {
            gdef: gdef.and_then(Gdef::parse),
            gsub: gsub.and_then(|bytes| LayoutTable::parse(bytes, Table::Gsub)),
            gpos: gpos.and_then(|bytes| LayoutTable::parse(bytes, Table::Gpos)),
            jstf: None,
            space: Space::Unstated,
            coordinates: None,
        }
    }

    /// The same layout, read as a face whose `fvar` names `axes` axes: what
    /// [`Layout::from_tables`] has no directory to read, for a caller that
    /// knows the face's design space.
    #[must_use]
    pub const fn with_axes(mut self, axes: u16) -> Self {
        self.space = Space::Axes(axes);
        self
    }

    /// How many axes the layout's variation data is read against: its face's
    /// `fvar`'s; for a face with no `fvar`, as many as the coordinates
    /// [`Layout::at`] placed it at; none for a face whose `fvar` has none or
    /// is refused, which does not vary.
    #[must_use]
    pub fn axes(&self) -> usize {
        self.axes_at(self.coordinates)
    }

    /// [`Layout::axes`], were the layout placed at `coordinates`.
    pub(crate) fn axes_at(&self, coordinates: Option<&[i16]>) -> usize {
        match self.space {
            Space::Axes(axes) => usize::from(axes),
            Space::Unstated => coordinates.map_or(0, <[i16]>::len),
            Space::Refused(_) => 0,
        }
    }

    /// Whether the layout's face varies: whether [`Layout::axes`] counts any.
    #[must_use]
    pub fn is_variable(&self) -> bool {
        self.axes() > 0
    }

    /// The coordinates [`Layout::at`] placed the layout at; `None` for the
    /// face as it stands.
    #[must_use]
    pub const fn coordinates(&self) -> Option<&'a [i16]> {
        self.coordinates
    }

    /// The layout placed at a position in its face's design space
    /// (`docs/design/shaping.md`, *Variation-aware shaping*): `GSUB` and
    /// `GPOS` each resolving their features through the record their
    /// `FeatureVariations` selects there ([`LayoutTable::at`]), and the
    /// coordinates kept; with what that refused.
    ///
    /// `coordinates` are 2.14, one an axis in `fvar`'s order, after `avar` —
    /// FT-05's `Location`'s — and `None` is the face as it stands: its
    /// feature variations selected at the default instance, every
    /// coordinate zero. A face that does not vary is placed with nothing
    /// selected. A face whose `fvar` the reader refuses does not vary, and is
    /// named ([`Warning::VariationDataRefused`]) where it carries variation
    /// data or coordinates were given.
    #[must_use]
    pub fn at(&self, coordinates: Option<&'a [i16]>, limits: &Limits) -> (Self, Vec<Warning>) {
        let mut placed = Self {
            coordinates,
            ..*self
        };
        let mut warnings = Vec::new();
        if let Space::Refused(error) = self.space {
            if coordinates.is_some() || self.carries_variations() {
                warnings.push(Warning::VariationDataRefused {
                    table: Tag(FVAR),
                    error,
                });
            }
        }
        let axes = placed.axes();
        let at = coordinates.unwrap_or(&[]);
        for table in [&mut placed.gsub, &mut placed.gpos].into_iter().flatten() {
            let (varied, refused) = table.at(at, axes, limits);
            *table = varied;
            warnings.extend(refused);
        }
        (placed, warnings)
    }

    /// Whether the face's layout tables carry variation data: a
    /// `FeatureVariations` offset in `GSUB` or `GPOS`, or an item variation
    /// store in `GDEF`.
    fn carries_variations(&self) -> bool {
        [self.gsub, self.gpos]
            .into_iter()
            .flatten()
            .any(|table| table.minor_version() >= 1 && table.data.u32(10).is_some_and(|at| at != 0))
            || self
                .gdef
                .is_some_and(|gdef| gdef.item_variation_store().is_some())
    }

    /// The same layout with a `JSTF` table read from bytes a caller already
    /// has — the third argument [`Layout::from_tables`] does not take, so
    /// that its callers keep their signature.
    #[must_use]
    pub fn with_jstf(mut self, jstf: Option<&'a [u8]>) -> Self {
        self.jstf = jstf.and_then(Jstf::parse);
        self
    }

    /// The face's `GDEF`, if it has one this crate could read.
    #[must_use]
    pub const fn gdef(&self) -> Option<&Gdef<'a>> {
        self.gdef.as_ref()
    }

    /// The face's `GSUB`.
    #[must_use]
    pub const fn gsub(&self) -> Option<&LayoutTable<'a>> {
        self.gsub.as_ref()
    }

    /// The face's `GPOS`.
    #[must_use]
    pub const fn gpos(&self) -> Option<&LayoutTable<'a>> {
        self.gpos.as_ref()
    }

    /// The face's `JSTF`, if it has one of the version this crate reads.
    #[must_use]
    pub const fn jstf(&self) -> Option<&Jstf<'a>> {
        self.jstf.as_ref()
    }

    /// Runs `lookups` from `GSUB` over the buffer.
    ///
    /// The indices come from [`LayoutTable::lookups_for`] and are applied in
    /// the order given; each is run over the whole buffer before the next
    /// starts, which is the specification's model and not an implementation
    /// choice — a face's second lookup is written expecting the first to have
    /// finished.
    pub fn substitute(&self, buffer: &mut Buffer, lookups: &[u16], limits: Limits) -> Vec<Warning> {
        let every: Vec<(u16, u32)> = lookups.iter().map(|index| (*index, !0)).collect();
        self.substitute_masked(buffer, &every, limits)
    }

    /// The same, with each lookup restricted to the glyphs its own feature
    /// was turned on at.
    ///
    /// The pairs come from [`LayoutTable::lookups_for_masked`] and the masks
    /// are matched against the ones [`Buffer::set_mask`] wrote. A lookup whose
    /// mask is `!0` is unrestricted, which is what [`Layout::substitute`]
    /// passes and what every caller that has never heard of a mask gets.
    ///
    /// This exists because Arabic needs it: `init`, `medi`, `fina` and `isol`
    /// are one substitution each in most faces and the *position* is the whole
    /// of what tells them apart.
    ///
    /// A rule's input is kept inside the cluster it starts in wherever the
    /// buffer carries clusters ([`Buffer::set_syllable`]); a buffer that sets
    /// none is restricted by nothing.
    pub fn substitute_masked(
        &self,
        buffer: &mut Buffer,
        lookups: &[(u16, u32)],
        limits: Limits,
    ) -> Vec<Warning> {
        self.substitute_planned(buffer, lookups, &[], limits, true)
    }

    /// [`Layout::substitute_masked`], passing the positions `covered` — one
    /// entry per lookup, from a [`Plans`] — says a lookup cannot apply at,
    /// with the stage's confinement: `confined` keeps a rule's input inside
    /// its cluster, and `false` is a stage the Universal Shaping Engine
    /// applies to the whole run (`docs/design/shaping.md`, *What a cluster
    /// confines*).
    pub(crate) fn substitute_planned(
        &self,
        buffer: &mut Buffer,
        lookups: &[(u16, u32)],
        covered: &[Option<Arc<LookupIndex>>],
        limits: Limits,
        confined: bool,
    ) -> Vec<Warning> {
        let Some(gsub) = self.gsub else {
            return Vec::new();
        };
        let mut runner = Runner::new(Table::Gsub, gsub.lookups(), self.gdef.as_ref(), limits)
            .with_index(covered)
            .with_confinement(confined);
        runner.run(buffer, lookups);
        runner.warnings
    }

    /// Runs `lookups` from `GSUB` over the buffer, each a lookup only of
    /// lookup type `kind` once its extension is followed, a lookup of another
    /// type passed over in silence: the registry's `rvrn`, whose "only single
    /// substitution (GSUB type 1) lookups are processed; any other lookup
    /// types are ignored" (`docs/design/shaping.md`, *`rvrn`*).
    pub(crate) fn substitute_kind(
        &self,
        buffer: &mut Buffer,
        lookups: &[(u16, u32)],
        limits: Limits,
        kind: u16,
    ) -> Vec<Warning> {
        let Some(gsub) = self.gsub else {
            return Vec::new();
        };
        let mut runner =
            Runner::new(Table::Gsub, gsub.lookups(), self.gdef.as_ref(), limits).with_kind(kind);
        runner.run(buffer, lookups);
        runner.warnings
    }

    /// Runs `lookups` from `GPOS` over the buffer, then finishes positioning.
    ///
    /// # The finish is two passes, in this order, and the order is load-bearing
    ///
    /// Attachment is resolved first: mark and cursive lookups record
    /// *relationships* rather than offsets, because the glyph a mark hangs on
    /// may still be moved by a lookup that has not run, and resolving turns
    /// each relationship into a number by walking the advances between the
    /// two glyphs. **Only then** does `marks` decide whether a glyph `GDEF`
    /// calls a mark keeps the advance its `hmtx` gave it.
    ///
    /// Zeroing first would break the second mark of every stack. Two accents
    /// over one base are two attachments to the same glyph, and the second
    /// one's correction is the advance of the base *plus the advance of the
    /// first accent* — because that is how far the pen had travelled by the
    /// time it was drawn. Zero the first accent's advance before the walk and
    /// the second accent lands exactly on top of it.
    ///
    /// A caller that ran the lookups and neither pass would get marks at the
    /// origin, which is why this is one function rather than three.
    pub fn position(
        &self,
        buffer: &mut Buffer,
        lookups: &[u16],
        limits: Limits,
        marks: MarkWidths,
    ) -> Vec<Warning> {
        let every: Vec<(u16, u32)> = lookups.iter().map(|index| (*index, !0)).collect();
        self.position_masked(buffer, &every, limits, marks)
    }

    /// The same, with each lookup restricted to the glyphs its own feature
    /// was turned on at. See [`Layout::substitute_masked`].
    pub fn position_masked(
        &self,
        buffer: &mut Buffer,
        lookups: &[(u16, u32)],
        limits: Limits,
        marks: MarkWidths,
    ) -> Vec<Warning> {
        self.position_planned(buffer, lookups, &[], limits, marks)
    }

    /// [`Layout::position_masked`], passing the positions `covered` says a
    /// lookup cannot apply at. See [`Layout::substitute_planned`].
    pub(crate) fn position_planned(
        &self,
        buffer: &mut Buffer,
        lookups: &[(u16, u32)],
        covered: &[Option<Arc<LookupIndex>>],
        limits: Limits,
        marks: MarkWidths,
    ) -> Vec<Warning> {
        if self.gpos.is_none() {
            return Vec::new();
        }
        let warnings = self.position_unfinished(buffer, lookups, covered, limits);
        finish_positioning(buffer, marks);
        warnings
    }

    /// [`Layout::position_planned`]'s lookups alone, the finish left to
    /// [`finish_positioning`]: what a justify call runs a priority's
    /// `JstfMax` lookups between (`docs/design/shaping.md`, *The justify
    /// call*), so that a mark still hangs on a base they widen.
    pub(crate) fn position_unfinished(
        &self,
        buffer: &mut Buffer,
        lookups: &[(u16, u32)],
        covered: &[Option<Arc<LookupIndex>>],
        limits: Limits,
    ) -> Vec<Warning> {
        let Some(gpos) = self.gpos else {
            return Vec::new();
        };
        let mut runner = Runner::new(Table::Gpos, gpos.lookups(), self.gdef.as_ref(), limits)
            .with_index(covered)
            .with_deltas(self.deltas(&limits));
        runner.run(buffer, lookups);
        let mut warnings = runner.warnings;
        warnings.extend(runner.deltas.take_warnings());
        warnings
    }

    /// Runs a `JstfMax`'s lookups over a positioned buffer whose attachments
    /// are not yet resolved, each value record at its full value and with
    /// its delta at the layout's instance, as a `GPOS` lookup's is: the
    /// lookups are read through `list`, the `JstfMax` table read as the
    /// lookup list it is laid out as (a count and `Offset16`s from it).
    pub(crate) fn position_by(
        &self,
        buffer: &mut Buffer,
        list: LookupList<'a>,
        lookups: &[(u16, u32)],
        limits: Limits,
    ) -> Vec<Warning> {
        let mut runner = Runner::new(Table::Gpos, list, self.gdef.as_ref(), limits)
            .with_deltas(self.deltas(&limits));
        runner.run(buffer, lookups);
        let mut warnings = runner.warnings;
        warnings.extend(runner.deltas.take_warnings());
        warnings
    }

    /// The deltas `GDEF`'s item variation store gives at the coordinates the
    /// layout was placed at ([`Layout::at`]): what each `VariationIndex`
    /// table adds to the value it is attached to (`docs/design/shaping.md`,
    /// *Deltas, in integers*). None for a layout placed with no coordinates,
    /// or never placed, and for a face that does not vary; positioning makes
    /// its own, and a consumer reading a ligature caret makes one here
    /// ([`Caret::at`]).
    #[must_use]
    pub fn deltas(&self, limits: &Limits) -> Deltas<'a> {
        Deltas::of_gdef(self.gdef.as_ref(), self.coordinates, self.axes(), limits)
    }

    /// Whether the lookups `features` name under `script` and `language`
    /// would substitute `glyphs` standing alone — make one glyph of the
    /// whole sequence, or another glyph of a sequence of one — answered on a
    /// buffer of the query's own, so that no caller's buffer changes.
    ///
    /// The question the OpenType Indic model asks of a face to find a
    /// syllable's base (`docs/design/shaping.md`, *The second cluster model*):
    /// whether a consonant has a below-base form is whether `blwf` and `locl`
    /// ligate a halant and that consonant with nothing else in context. A
    /// contextual rule is answered through the lookups it names, a rule whose
    /// context is not in the sequence answers no, and the language system's
    /// required feature is run only where it is among `features`. Bounded by
    /// `limits`, as a substitution is (ruling 1); a face with no `GSUB`
    /// substitutes nothing.
    #[must_use]
    pub fn would_substitute(
        &self,
        script: Tag,
        language: Option<Tag>,
        features: &[Tag],
        glyphs: &[u16],
        limits: Limits,
    ) -> bool {
        self.gsub.as_ref().is_some_and(|gsub| {
            apply::would_substitute(
                gsub,
                self.gdef.as_ref(),
                script,
                language,
                features,
                glyphs,
                limits,
            )
        })
    }

    /// Zeroes the advance of every glyph `GDEF` calls a mark, running no
    /// lookup at all.
    ///
    /// [`Layout::position`] does this at the end of positioning, and a face
    /// with no `GPOS` never reaches it — while still having combining marks in
    /// it, and an `hmtx` that gives each of them a real advance. See
    /// [`MarkWidths`] for why the answer is a caller's and not a rule's; this
    /// is the same decision for the face that has nothing to say about it.
    ///
    /// A face with no `GDEF` either is left exactly as it stands, because
    /// nothing has claimed any of its glyphs is a mark.
    pub fn zero_marks(&self, buffer: &mut Buffer) {
        let empty = LookupList::new(Bytes::new(&[]));
        let runner = Runner::new(Table::Gpos, empty, self.gdef.as_ref(), Limits::DEFAULT);
        runner.classify(buffer);
        buffer.zero_mark_advances();
    }
}

/// Positioning's finish, the two passes [`Layout::position`] ends with and in
/// its order: every attachment resolved, then each mark's advance zeroed
/// where `marks` says so.
pub(crate) fn finish_positioning(buffer: &mut Buffer, marks: MarkWidths) {
    buffer.propagate_attachments();
    if marks == MarkWidths::ZeroByGdef {
        buffer.zero_mark_advances();
    }
}

#[cfg(test)]
mod tests {
    use super::{Layout, Table, Warning};

    /// So that `?` hands each on as it does any other error, and each says what it is.
    #[test]
    fn what_a_call_refuses_with_is_a_std_error() {
        use crate::aat::{LookupError, StateError, Unreadable};
        use crate::graphite::{machine, Refusal, GLAT};

        let refused = Refusal::CodeRefused {
            pass: 2,
            block: machine::Block::Action(7),
            at: 12,
            fault: machine::Fault::DivisionByZero,
        };
        let says = "pass 2: the action of rule 7 is refused at byte 12: it divides by zero";
        assert_eq!(refused.to_string(), says);
        let table = Refusal::TableMalformed { table: GLAT };
        assert!(table.to_string().starts_with("`Glat` "));
        let all: [Box<dyn std::error::Error + Send + Sync>; 4] = [
            LookupError::Format(3).into(),
            StateError::Malformed.into(),
            Unreadable.into(),
            refused.into(),
        ];
        for error in &all {
            assert!(error.to_string().contains(' '), "{error:?}");
        }
    }

    #[test]
    fn a_face_with_no_layout_tables_is_empty_rather_than_an_error() {
        let layout = Layout::from_tables(None, None, None);
        assert!(layout.gdef().is_none());
        assert!(layout.gsub().is_none());
        assert!(layout.gpos().is_none());
        let mut buffer = crate::Buffer::from_glyphs(&[1, 2, 3]);
        assert!(layout
            .substitute(&mut buffer, &[0], crate::Limits::DEFAULT)
            .is_empty());
        assert_eq!(buffer.len(), 3);
    }

    #[test]
    fn a_version_this_crate_does_not_know_is_refused_rather_than_guessed() {
        let table = [0x00, 0x02, 0x00, 0x00, 0, 0, 0, 0, 0, 0];
        let layout = Layout::from_tables(None, Some(&table), None);
        assert!(layout.gsub().is_none());
    }

    #[test]
    fn a_warning_names_its_table() {
        let warning = Warning::MissingLookup {
            table: Table::Gpos,
            lookup: 7,
        };
        assert_eq!(Table::Gpos.to_string(), "GPOS");
        assert_eq!(
            warning,
            Warning::MissingLookup {
                table: Table::Gpos,
                lookup: 7
            }
        );
        assert_ne!(
            warning,
            Warning::MissingLookup {
                table: Table::Gsub,
                lookup: 7
            }
        );
    }
}
