//! Graphite: a face whose layout is a Graphite description.
//!
//! `docs/design/shaping.md`, *Graphite shaping*, is the reading of the
//! Graphite Table Format (the GTF) this follows, and `THIRDPARTY.md` names
//! every document read. The tables are SIL's: `Silf` for the rules, `Glat`
//! and `Gloc` for the glyph attributes the rules read, `Feat` for the
//! features a caller sets and `Sill` for each language's settings.
//!
//! What is here so far is the reading of the tables — a face's view
//! ([`Tables`]), with its compressed tables decoded once ([`decompress`]);
//! its glyph attributes ([`Attributes`]); and its features and languages
//! ([`Features`], [`Languages`]), and the value each feature takes for a run
//! ([`FeatureValues`], which `Shaper::graphite_features` makes from a
//! shaper's settings, features and language); its rules ([`Silf`]): each
//! description's header, pseudo-glyph map and class map, and each pass's
//! machine finding the rules that match at a scan position ([`Pass`]); and
//! the stack machine their code runs on ([`machine`]): every block checked
//! before it runs, and a constraint's computing instructions run against a
//! stream ([`Reads`]) to decide whether its rule fires; and the slot stream
//! ([`Slots`]) a rule's action rewrites, putting glyphs, inserting,
//! deleting, copying and associating slots and setting their attributes;
//! and the passes that run them ([`pass`]): the line-break and substitution
//! passes in the description's order and direction, each position's first
//! rule whose constraint holds fired, under each pass's own loop ceiling,
//! with the bidi pass's mirroring placed where the description names it;
//! and the positioning that resolves what the positioning passes set into
//! each glyph's advance and offset ([`position::place`]). [`shape_run`]
//! takes a run through all of it, and `Shaper::shape` runs it for every run
//! of a face that carries a `Silf` and no `morx` whose script the face's
//! OpenType Layout tables declare nothing for, each refusal reaching the
//! run's warnings as `crate::Warning::Graphite`. [`justify_run`] takes a run
//! of a justified line through it with the justification routine and the
//! justification passes between the substitutions and the positions, and
//! `Shaper::justify` answers a line's slack with it.
//!
//! # Every count is a bound, and every bound refuses by name
//!
//! A description is read from a file this engine did not write: offsets point
//! anywhere and counts lie. Every read goes through [`crate::read::Bytes`],
//! every size a table states is held to a ceiling in [`crate::Limits`] before
//! anything is spent on it, and what is refused is a [`Refusal`] naming the
//! table, glyph or number it touched (rulings 1 and 10).

use std::borrow::Cow;
use std::ops::Range;

use tinker_pdf_font::Sfnt;

use crate::buffer::ShapedGlyph;
use crate::common::Tag;
use crate::limits::Limits;
use crate::read::Bytes;

mod collision;
pub mod feat;
pub mod glat;
mod justify;
mod lz4;
pub mod machine;
pub mod pass;
pub mod position;
pub mod silf;
pub mod slot;

pub use feat::{Feature, FeatureValues, Features, Languages, Setting};
pub use glat::{Attributes, GlatVersion, Octabox, Subbox};
pub use justify::{share_line, Stretch};
pub use machine::{
    Block, Bounds, Budget, Fault, Frame, JustifyAttribute, JustifyMode, Metric, Op, ProcessState,
    Program, Reads, Site, SlotAttribute, JUSTIFY_LEVELS,
};
pub use silf::{
    Candidate, ClassKind, ClassMap, Description, JustificationLevel, Matched, Pass, Silf,
};
pub use slot::{Acted, Slot, Slots, Source};

/// `Silf`, a Graphite description's rules.
pub const SILF: Tag = Tag::new(b"Silf");
/// `Glat`, its glyph attributes.
pub const GLAT: Tag = Tag::new(b"Glat");
/// `Gloc`, where each glyph's attributes start in `Glat`.
pub const GLOC: Tag = Tag::new(b"Gloc");
/// `Feat`, its features.
pub const FEAT: Tag = Tag::new(b"Feat");
/// `Sill`, its languages' feature settings.
pub const SILL: Tag = Tag::new(b"Sill");

/// Something a Graphite table asked for that this crate refused to do.
///
/// Each names what it touched — the table, the glyph — because "a Graphite
/// table was malformed" is not a sentence anybody can act on (ruling 10).
/// Copyable and comparable, so a list of them is kept free of repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A table's version is one the design does not read
    /// (`docs/design/shaping.md`, *Graphite scope*).
    UnknownVersion {
        /// The table.
        table: Tag,
        /// The version it states, as its 32-bit field.
        version: u32,
    },
    /// A table is compressed by a scheme other than the GTF's 0 and 1.
    UnknownCompression {
        /// The table.
        table: Tag,
        /// The scheme its header's top five bits name.
        scheme: u8,
    },
    /// A compressed table states a decoded size past
    /// [`Limits::max_table_bytes`]; nothing of it was decoded.
    TableTooLarge {
        /// The table.
        table: Tag,
        /// The size it states, in bytes.
        size: u32,
    },
    /// A compressed table's block is one the LZ4 Block Format calls
    /// corrupted, ends inside a sequence, or decodes to a size other than
    /// the one it states, or what it decodes to is not the table again —
    /// its version and a scheme of 0.
    CompressionMalformed {
        /// The table.
        table: Tag,
    },
    /// A table too short to hold its own header, or whose header contradicts
    /// itself.
    TableMalformed {
        /// The table.
        table: Tag,
    },
    /// A glyph's attributes cannot be read: the glyph is past `Gloc`'s
    /// offsets, its block ends before it starts or past `Glat`'s end, or a
    /// run reaches past the block.
    GlyphUnreadable {
        /// The glyph.
        glyph: u16,
    },
    /// A glyph's block holds more than [`Limits::max_attribute_runs`] runs.
    TooManyAttributeRuns {
        /// The glyph.
        glyph: u16,
    },
    /// A caller's setting, a caller's turned-on feature or a language's
    /// `Sill` setting names a feature the face's `Feat` does not declare; it
    /// was ignored.
    UndeclaredFeature {
        /// The id named: four characters, or a number.
        feature: u32,
    },
    /// A caller's value for a feature is not one of the values the feature
    /// declares; it was ignored, and the feature kept the value it had.
    UndeclaredSetting {
        /// The feature's id.
        feature: u32,
        /// The value asked for.
        value: u32,
    },
    /// A description states more passes than [`Limits::max_passes`]; the
    /// passes past the ceiling do not run.
    TooManyPasses {
        /// The passes it states.
        passes: u8,
    },
    /// A pass that cannot be read whole: its block past the description, its
    /// arrays past its block, a range naming a column it has not, or counts
    /// the GTF's order of states cannot hold. It does not run.
    PassMalformed {
        /// The pass.
        pass: u8,
    },
    /// A pass's machine took, or would take, a transition its table cannot
    /// give — to a state past its states, or from a row past its table. The
    /// walk ended there, and the rules it had found stand.
    TransitionPastTable {
        /// The pass.
        pass: u8,
        /// The state the transition was taken from.
        state: u16,
    },
    /// A pass's rule map names a rule past the pass's rule count; it was not
    /// a candidate.
    RuleOutOfRange {
        /// The pass.
        pass: u8,
        /// The rule named.
        rule: u16,
    },
    /// A pass's machine would read more slots than
    /// [`Limits::max_context_length`] at one position; the walk ended there.
    RuleContextTooLong {
        /// The pass.
        pass: u8,
    },
    /// A position of a pass gathered more rules than
    /// [`Limits::max_rule_candidates`]; the rest were not tried.
    TooManyCandidates {
        /// The pass.
        pass: u8,
    },
    /// A block of a pass's code refused: by its check, so that it never
    /// runs and its rule never fires, or where it ran and could not go on —
    /// a division the machine cannot do, a slot offset outside the stream —
    /// so that it ended there (`machine::check`, `machine::Fault`).
    CodeRefused {
        /// The pass.
        pass: u8,
        /// Which of its blocks.
        block: machine::Block,
        /// The byte offset of the instruction refused in the block.
        at: u16,
        /// Why.
        fault: machine::Fault,
    },
    /// The run spent [`Limits::max_instructions`]; the rest of its code did
    /// not run.
    TooManyInstructions,
    /// Collision avoidance found no place inside a slot's rectangle that
    /// clears the ink in its way: the slot keeps its place.
    CollisionUnresolved {
        /// The slot's glyph.
        glyph: u16,
    },
    /// The run compared [`Limits::max_collision_work`] slot pairs: the
    /// slots collision avoidance had not yet fixed or kerned keep their
    /// places.
    CollisionWorkExceeded,
    /// A slot's attachment chain comes back to itself: every slot of the
    /// cycle is placed where its pen puts it, attached to nothing.
    AttachmentCycle {
        /// The glyph of the slot the cycle was found at.
        glyph: u16,
    },
    /// A slot's attachment chain is deeper than
    /// [`Limits::max_attachment_depth`]: the slot past the ceiling is placed
    /// where its pen puts it, attached to nothing.
    AttachmentTooDeep {
        /// The glyph of that slot.
        glyph: u16,
    },
    /// Code read a glyph's box, and the face gives none: no `glyf`, or a
    /// glyph past `loca`.
    GlyphBoundsUnavailable {
        /// The glyph, the real one a pseudo-glyph stands for.
        glyph: u16,
    },
}

impl core::fmt::Display for Refusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Refusal::UnknownVersion { table, version } => {
                let (major, minor) = (version >> 16, version & 0xFFFF);
                write!(
                    f,
                    "`{table}` is of version {major}.{minor}, which is not read"
                )
            }
            Refusal::UnknownCompression { table, scheme } => {
                write!(
                    f,
                    "`{table}` is compressed by scheme {scheme}, which is not read"
                )
            }
            Refusal::TableTooLarge { table, size } => {
                write!(f, "`{table}` unpacks to {size} bytes, more than is allowed")
            }
            Refusal::CompressionMalformed { table } => {
                write!(f, "`{table}` does not unpack to the table it says")
            }
            Refusal::TableMalformed { table } => {
                write!(f, "`{table}` is cut short or contradicts itself")
            }
            Refusal::GlyphUnreadable { glyph } => {
                write!(f, "the attributes of glyph {glyph} do not read")
            }
            Refusal::TooManyAttributeRuns { glyph } => {
                write!(f, "glyph {glyph} has more runs of attributes than are read")
            }
            Refusal::UndeclaredFeature { feature } => {
                write!(f, "the face declares no feature {feature:#x}")
            }
            Refusal::UndeclaredSetting { feature, value } => {
                write!(f, "feature {feature:#x} of the face has no setting {value}")
            }
            Refusal::TooManyPasses { passes } => {
                write!(f, "the description has {passes} passes, more than are run")
            }
            Refusal::PassMalformed { pass } => write!(f, "pass {pass} does not read"),
            Refusal::TransitionPastTable { pass, state } => {
                write!(
                    f,
                    "pass {pass} goes from state {state} to one that it does not have"
                )
            }
            Refusal::RuleOutOfRange { pass, rule } => {
                write!(f, "pass {pass} names rule {rule}, which it does not have")
            }
            Refusal::RuleContextTooLong { pass } => {
                write!(
                    f,
                    "pass {pass} looks at more slots at one place than are allowed"
                )
            }
            Refusal::TooManyCandidates { pass } => {
                write!(f, "pass {pass} has more rules for one place than are tried")
            }
            Refusal::CodeRefused {
                pass,
                block,
                at,
                fault,
            } => write!(f, "pass {pass}: {block} is refused at byte {at}: {fault}"),
            Refusal::TooManyInstructions => {
                f.write_str("the run's code takes more instructions than are run")
            }
            Refusal::CollisionUnresolved { glyph } => {
                write!(
                    f,
                    "glyph {glyph} has no place that is clear of the ink round it"
                )
            }
            Refusal::CollisionWorkExceeded => {
                f.write_str("the run has more collisions than are looked at")
            }
            Refusal::AttachmentCycle { glyph } => {
                write!(f, "glyph {glyph} is attached to itself by way of others")
            }
            Refusal::AttachmentTooDeep { glyph } => {
                write!(f, "glyph {glyph} is attached deeper than is followed")
            }
            Refusal::GlyphBoundsUnavailable { glyph } => {
                write!(f, "the face has no box for glyph {glyph}")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// The table `table` as it reads uncompressed: the bytes themselves where it
/// is stored plain, and the bytes its LZ4 block decodes to where it is
/// compressed.
///
/// Only `Silf` from version 5 and `Glat` from version 3 can be compressed;
/// any other table, and either of these at an earlier version, is its bytes
/// as they stand. A compressed table is its version, a word whose top five
/// bits are the scheme and whose low twenty-seven are the decoded size, and
/// the scheme's data; scheme 0 is the table as it stands. Scheme 1's block
/// must decode to exactly the size stated, at most
/// [`Limits::max_table_bytes`], and to the table again: the same version,
/// and a scheme of 0 in the same word.
///
/// # Errors
///
/// [`Refusal::TableMalformed`] for a table too short for the header its
/// version gives it; [`Refusal::UnknownCompression`] for a scheme other than
/// 0 and 1; [`Refusal::TableTooLarge`] for a stated size past the ceiling;
/// and [`Refusal::CompressionMalformed`] for a block that does not decode to
/// the table.
pub fn decompress<'a>(
    table: Tag,
    bytes: &'a [u8],
    limits: &Limits,
) -> Result<Cow<'a, [u8]>, Refusal> {
    let data = Bytes::new(bytes);
    let version = data.u32(0).ok_or(Refusal::TableMalformed { table })?;
    let compressible =
        (table == SILF && version >> 16 >= 5) || (table == GLAT && version >> 16 >= 3);
    if !compressible {
        return Ok(Cow::Borrowed(bytes));
    }
    let word = data.u32(4).ok_or(Refusal::TableMalformed { table })?;
    let scheme = scheme_of(word);
    match scheme {
        0 => Ok(Cow::Borrowed(bytes)),
        1 => {
            let size = word & 0x07FF_FFFF;
            let wanted = usize::try_from(size).unwrap_or(usize::MAX);
            if wanted > limits.max_table_bytes {
                return Err(Refusal::TableTooLarge { table, size });
            }
            let block = bytes.get(8..).ok_or(Refusal::TableMalformed { table })?;
            let decoded =
                lz4::decode(block, wanted).ok_or(Refusal::CompressionMalformed { table })?;
            // "The uncompressed form is the complete table including the
            // version number but with the scheme always set to 0."
            let again = Bytes::new(&decoded);
            if again.u32(0) != Some(version) || again.u32(4).map(scheme_of) != Some(0) {
                return Err(Refusal::CompressionMalformed { table });
            }
            Ok(Cow::Owned(decoded))
        }
        other => Err(Refusal::UnknownCompression {
            table,
            scheme: other,
        }),
    }
}

/// A compression header word's scheme: its top five bits.
fn scheme_of(word: u32) -> u8 {
    // Five bits: at most 31, inside `u8` by construction.
    u8::try_from(word >> 27).unwrap_or(u8::MAX)
}

/// A face's Graphite tables, each decoded once where it is compressed.
///
/// Made from a face that carries a `Silf`; a face without one has no
/// description, whatever else it carries. Each table is held as it reads
/// uncompressed ([`decompress`]); one that could not be decoded is held as
/// absent, and its refusal kept ([`Tables::refusals`]), so that a face whose
/// `Glat` is broken still has a `Feat` to answer.
#[derive(Clone, Debug)]
pub struct Tables<'a> {
    silf: Cow<'a, [u8]>,
    glat: Option<Cow<'a, [u8]>>,
    gloc: Option<&'a [u8]>,
    feat: Option<&'a [u8]>,
    sill: Option<&'a [u8]>,
    refusals: Vec<Refusal>,
}

impl<'a> Tables<'a> {
    /// The Graphite tables of `face`, or `None` where it carries no `Silf`.
    #[must_use]
    pub fn parse(face: &Sfnt<'a>, limits: &Limits) -> Option<Tables<'a>> {
        let table = |tag: Tag| face.table(tag.0);
        Tables::from_tables(
            table(SILF),
            table(GLAT),
            table(GLOC),
            table(FEAT),
            table(SILL),
            limits,
        )
    }

    /// The same, from table bytes a caller already has: a test that writes
    /// one table by hand, or the fuzz target, which drives each table without
    /// a directory in front of it.
    #[must_use]
    pub fn from_tables(
        silf: Option<&'a [u8]>,
        glat: Option<&'a [u8]>,
        gloc: Option<&'a [u8]>,
        feat: Option<&'a [u8]>,
        sill: Option<&'a [u8]>,
        limits: &Limits,
    ) -> Option<Tables<'a>> {
        let mut refusals = Vec::new();
        let mut decoded = |table: Tag, bytes: Option<&'a [u8]>| -> Option<Cow<'a, [u8]>> {
            match decompress(table, bytes?, limits) {
                Ok(bytes) => Some(bytes),
                Err(refusal) => {
                    refusals.push(refusal);
                    None
                }
            }
        };
        let silf = decoded(SILF, silf);
        let glat = decoded(GLAT, glat);
        // A `Silf` that could not be decoded still makes the face a Graphite
        // description: it is held empty, and its refusal says why.
        let silf = match (silf, refusals.iter().any(is_silf)) {
            (Some(silf), _) => silf,
            (None, true) => Cow::Borrowed(&[][..]),
            (None, false) => return None,
        };
        Some(Tables {
            silf,
            glat,
            gloc,
            feat,
            sill,
            refusals,
        })
    }

    /// `Silf` as it reads uncompressed; empty where it could not be decoded.
    #[must_use]
    pub fn silf(&self) -> &[u8] {
        &self.silf
    }

    /// `Glat` as it reads uncompressed, where the face carries one that could
    /// be decoded.
    #[must_use]
    pub fn glat(&self) -> Option<&[u8]> {
        self.glat.as_deref()
    }

    /// `Gloc`, where the face carries one.
    #[must_use]
    pub const fn gloc(&self) -> Option<&'a [u8]> {
        self.gloc
    }

    /// `Feat`, where the face carries one.
    #[must_use]
    pub const fn feat(&self) -> Option<&'a [u8]> {
        self.feat
    }

    /// `Sill`, where the face carries one.
    #[must_use]
    pub const fn sill(&self) -> Option<&'a [u8]> {
        self.sill
    }

    /// The refusals decoding the tables met, each once, in the order met.
    #[must_use]
    pub fn refusals(&self) -> &[Refusal] {
        &self.refusals
    }

    /// The face's features, read from its `Feat`; `None` where it carries
    /// none.
    ///
    /// # Errors
    ///
    /// The refusal [`Features::parse`] gives for a table it cannot read.
    pub fn features(&self) -> Option<Result<Features<'a>, Refusal>> {
        self.feat.map(Features::parse)
    }

    /// The face's languages, read from its `Sill`; `None` where it carries
    /// none.
    ///
    /// # Errors
    ///
    /// The refusal [`Languages::parse`] gives for a table it cannot read.
    pub fn languages(&self) -> Option<Result<Languages<'a>, Refusal>> {
        self.sill.map(Languages::parse)
    }

    /// The face's glyph attributes, read from its `Gloc` and `Glat`.
    ///
    /// `None` where the face carries neither or one could not be decoded.
    ///
    /// # Errors
    ///
    /// The refusal [`Attributes::parse`] gives for tables it cannot read.
    pub fn attributes(&self, limits: &Limits) -> Option<Result<Attributes<'_>, Refusal>> {
        let gloc = self.gloc?;
        let glat = self.glat()?;
        Some(Attributes::parse(gloc, glat, limits))
    }
}

/// A run as a Graphite description is given it.
#[derive(Clone, Copy, Debug)]
pub struct Request<'r> {
    /// The run's OpenType script tags, most preferred first: the run takes
    /// the first description whose own hold one of them, and the first
    /// description where none does.
    pub scripts: &'r [Tag],
    /// The run's text as the shaper's `cmap` maps it: each glyph, the
    /// character it was mapped from and that character's byte offset in the
    /// paragraph, in logical order.
    pub mapped: &'r [(u16, char, u32)],
    /// The value each of the face's features has for the run, in `Feat`'s
    /// order.
    pub values: &'r FeatureValues,
    /// Whether the run goes right to left.
    pub right_to_left: bool,
    /// The ceilings it is held to.
    pub limits: &'r Limits,
}

/// A run shaped through `face`'s Graphite description
/// (`docs/design/shaping.md`, *Graphite design*), and what it refused, each
/// once, in the order met.
///
/// Each character the description's pseudo-glyph map names starts as the
/// map's glyph, whatever `cmap` gave it, and every slot carries the run's
/// feature values. The substitution passes run, then the positioning passes,
/// in the run's direction, and the stream comes out as [`position::place`]
/// lays it out: one glyph a slot in logical order, a pseudo-glyph's real
/// one, its cluster the first character it stands for, with its advance and
/// its offset from the pen.
///
/// A face whose `Silf` cannot be read, or holds no description, is shaped
/// as one with no layout tables is — each glyph `cmap`'s, with its `hmtx`
/// advance — and says why.
#[must_use]
pub fn shape_run(face: &Sfnt<'_>, run: &Request<'_>) -> (Vec<ShapedGlyph>, Vec<Refusal>) {
    match Tables::parse(face, run.limits) {
        Some(tables) => shape_tables(face, &tables, run),
        None => (unshaped(face, run.mapped), Vec::new()),
    }
}

/// `mapped` as a face with no layout tables shapes it: each glyph with its
/// `hmtx` advance.
fn unshaped(face: &Sfnt<'_>, mapped: &[(u16, char, u32)]) -> Vec<ShapedGlyph> {
    mapped
        .iter()
        .map(|(glyph, _, cluster)| ShapedGlyph {
            glyph: *glyph,
            cluster: *cluster,
            x_advance: i32::from(face.advance(*glyph).unwrap_or(0)),
            ..ShapedGlyph::default()
        })
        .collect()
}

/// [`shape_run`] through `tables`, which a caller holds: the face's own, or,
/// as the `shape` fuzz target drives them, tables read from bytes with no
/// directory in front of them ([`Tables::from_tables`]). `face` gives the
/// glyphs' advances and boxes.
#[must_use]
pub fn shape_tables(
    face: &Sfnt<'_>,
    tables: &Tables<'_>,
    run: &Request<'_>,
) -> (Vec<ShapedGlyph>, Vec<Refusal>) {
    let mut refusals = Vec::new();
    let mut shaped = None;
    let mode = JustifyMode::Normal;
    over_stream(face, tables, run, mode, &mut refusals, &mut |slots, met| {
        let mut budget = machine::Budget::new(run.limits);
        let rtl = run.right_to_left;
        met.extend(pass::substitute(slots, rtl, run.limits, &mut budget));
        met.extend(pass::position(slots, rtl, run.limits, &mut budget));
        let (glyphs, cut) = position::place(slots, rtl);
        met.extend(cut);
        shaped = Some(glyphs);
    });
    let glyphs = shaped.unwrap_or_else(|| unshaped(face, run.mapped));
    (glyphs, refusals)
}

/// `run` shaped to be `width` font units wider than [`shape_run`] shapes it,
/// or narrower where `width` is negative, by the glyphs that stand for text
/// within `within`, and what was refused, each once, in the order met
/// (`docs/design/shaping.md`, *Justification*).
///
/// The substitution passes run in the GDL's justifying mode
/// ([`JustifyMode::Justify`]); the justification routine gives the slots
/// their parts of the width, at the justification level of `rank`
/// ([`Stretch::rank`]) or, where it is `None`, at the first that takes it;
/// and the justification passes, then the positioning passes, turn the parts
/// into glyphs and advances. A glyph a justification pass inserts is marked
/// [`ShapedGlyph::inserted`]. A description that states no level has its
/// white space widened up to a hundred times over, or narrowed to three
/// quarters.
///
/// `None` where nothing within the range can take any of the width. What the
/// passes made of the widths they were given is theirs to answer for, so how
/// much wider the run came out is the caller's to measure.
#[must_use]
pub fn justify_run(
    face: &Sfnt<'_>,
    run: &Request<'_>,
    width: i32,
    within: &Range<usize>,
    rank: Option<u8>,
) -> (Option<Vec<ShapedGlyph>>, Vec<Refusal>) {
    match Tables::parse(face, run.limits) {
        Some(tables) => justify_tables(face, &tables, run, width, within, rank),
        None => (None, Vec::new()),
    }
}

/// [`justify_run`] through `tables`, as [`shape_tables`] is [`shape_run`]
/// through them.
#[must_use]
pub fn justify_tables(
    face: &Sfnt<'_>,
    tables: &Tables<'_>,
    run: &Request<'_>,
    width: i32,
    within: &Range<usize>,
    rank: Option<u8>,
) -> (Option<Vec<ShapedGlyph>>, Vec<Refusal>) {
    let mut refusals = Vec::new();
    let mut justified = None;
    let mode = JustifyMode::Justify;
    over_stream(face, tables, run, mode, &mut refusals, &mut |slots, met| {
        let mut budget = machine::Budget::new(run.limits);
        let rtl = run.right_to_left;
        met.extend(pass::substitute(slots, rtl, run.limits, &mut budget));
        let Some(given) = justify::give(slots, run.mapped, width, within, rank, met) else {
            return;
        };
        met.extend(pass::justify(slots, rtl, run.limits, &mut budget));
        met.extend(pass::position(slots, rtl, run.limits, &mut budget));
        if given == justify::Given::WhiteSpace {
            justify::widen(slots);
        }
        let (glyphs, cut) = position::place(slots, rtl);
        met.extend(cut);
        justified = Some(glyphs);
    });
    (justified, refusals)
}

/// What the glyphs of `run` that stand for text within `within` can take of
/// a line that is widened, at each justification level of the description it
/// takes: what a line of several runs is shared over ([`share_line`]).
/// Nothing where the description states no level.
#[must_use]
pub fn stretches_run(face: &Sfnt<'_>, run: &Request<'_>, within: &Range<usize>) -> Vec<Stretch> {
    Tables::parse(face, run.limits)
        .map(|tables| stretches_tables(face, &tables, run, within))
        .unwrap_or_default()
}

/// [`stretches_run`] through `tables`, as [`shape_tables`] is [`shape_run`]
/// through them.
#[must_use]
pub fn stretches_tables(
    face: &Sfnt<'_>,
    tables: &Tables<'_>,
    run: &Request<'_>,
    within: &Range<usize>,
) -> Vec<Stretch> {
    let mut refusals = Vec::new();
    let mut found = Vec::new();
    let mode = JustifyMode::Justify;
    over_stream(face, tables, run, mode, &mut refusals, &mut |slots, met| {
        let mut budget = machine::Budget::new(run.limits);
        let rtl = run.right_to_left;
        met.extend(pass::substitute(slots, rtl, run.limits, &mut budget));
        found = justify::stretches(slots, within, met);
    });
    found
}

/// Whether the description a run of `scripts` takes in `face` states how a
/// line of it is justified: whether it has a justification level.
#[must_use]
pub fn states_levels(face: &Sfnt<'_>, scripts: &[Tag], limits: &Limits) -> bool {
    Tables::parse(face, limits)
        .and_then(|tables| {
            let silf = Silf::parse(tables.silf()).ok()?;
            let description = description_for(&silf, scripts)?.ok()?;
            Some(!description.levels.is_empty())
        })
        .unwrap_or(false)
}

/// Hands `act` the slot stream `run` starts as, over `face` and `tables`,
/// its passes to be run for `mode`, and gathers what it and the reading of
/// the tables refuse in `refusals`, each once. `act` is not called where the
/// face's `Silf` cannot be read or holds no description, which is refused.
fn over_stream(
    face: &Sfnt<'_>,
    tables: &Tables<'_>,
    run: &Request<'_>,
    mode: JustifyMode,
    refusals: &mut Vec<Refusal>,
    act: &mut dyn FnMut(&mut Slots<'_>, &mut Vec<Refusal>),
) {
    for refusal in tables.refusals() {
        pass::refuse(refusals, *refusal);
    }
    let silf = match Silf::parse(tables.silf()) {
        Ok(silf) => silf,
        Err(refusal) => return pass::refuse(refusals, refusal),
    };
    let description = match description_for(&silf, run.scripts) {
        Some(Ok(description)) => description,
        Some(Err(refusal)) => return pass::refuse(refusals, refusal),
        None => return pass::refuse(refusals, Refusal::TableMalformed { table: SILF }),
    };
    let attributes = match tables.attributes(run.limits) {
        Some(Ok(attributes)) => Some(attributes),
        Some(Err(refusal)) => {
            pass::refuse(refusals, refusal);
            None
        }
        None => None,
    };
    let features = match tables.features() {
        Some(Ok(features)) => Some(features),
        Some(Err(refusal)) => {
            pass::refuse(refusals, refusal);
            None
        }
        None => None,
    };
    let source = Source {
        sfnt: face,
        attributes: attributes.as_ref(),
        description: &description,
        features: features.as_ref(),
    };
    let stream: Vec<(u16, u32, u32)> = run
        .mapped
        .iter()
        .map(|(glyph, character, cluster)| {
            let glyph = description.pseudo(u32::from(*character)).unwrap_or(*glyph);
            (glyph, *cluster, *cluster)
        })
        .collect();
    let mut slots = Slots::new(source, &stream, run.values.as_slice())
        .with_limits(run.limits)
        .with_mode(mode);
    let mut met = Vec::new();
    act(&mut slots, &mut met);
    for refusal in met {
        pass::refuse(refusals, refusal);
    }
}

/// The description a run of OpenType script tags `scripts` takes, most
/// preferred first: the first whose script tags hold one of them, and the
/// first description where none does; `None` for a table of none.
fn description_for<'a>(
    silf: &Silf<'a>,
    scripts: &[Tag],
) -> Option<Result<Description<'a>, Refusal>> {
    for script in scripts {
        for index in 0..silf.len() {
            if let Ok(description) = silf.description(index) {
                if description.script_tags.contains(script) {
                    return Some(Ok(description));
                }
            }
        }
    }
    (!silf.is_empty()).then(|| silf.description(0))
}

/// Whether `refusal` names `Silf`.
fn is_silf(refusal: &Refusal) -> bool {
    matches!(
        refusal,
        Refusal::UnknownCompression { table, .. }
            | Refusal::TableTooLarge { table, .. }
            | Refusal::CompressionMalformed { table }
            | Refusal::TableMalformed { table }
            | Refusal::UnknownVersion { table, .. }
            if *table == SILF
    )
}

#[cfg(test)]
mod tests {
    use super::{decompress, Refusal, Tables, GLAT, GLOC, SILF};
    use crate::limits::Limits;
    use std::borrow::Cow;

    /// A table compressed by scheme 1: its version, the scheme and size
    /// word, and `block`.
    fn compressed(version: u32, size: u32, block: &[u8]) -> Vec<u8> {
        let mut out = version.to_be_bytes().to_vec();
        out.extend(((1u32 << 27) | size).to_be_bytes());
        out.extend_from_slice(block);
        out
    }

    /// An LZ4 block of literals alone: the token's count and the bytes.
    fn literals(bytes: &[u8]) -> Vec<u8> {
        assert!(bytes.len() < 15, "a short block");
        let mut out = vec![u8::try_from(bytes.len()).expect("short") << 4];
        out.extend_from_slice(bytes);
        out
    }

    /// The table a test decodes: `Glat` 3, its word scheme 0 and octaboxes
    /// clear, and four bytes of entries.
    const PLAIN_GLAT: [u8; 12] = [0, 3, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2];

    #[test]
    fn a_plain_or_early_table_is_its_bytes() {
        let limits = Limits::DEFAULT;
        // Before version 3 a `Glat` has no compression word to read.
        let early = [0, 1, 0, 0, 7, 9];
        assert!(matches!(
            decompress(GLAT, &early, &limits),
            Ok(Cow::Borrowed(b)) if b == early
        ));
        // A version-3 table of scheme 0 is as it stands.
        assert!(matches!(
            decompress(GLAT, &PLAIN_GLAT, &limits),
            Ok(Cow::Borrowed(b)) if b == PLAIN_GLAT
        ));
        // `Gloc` is never compressed, whatever its second word says.
        let gloc = [0, 1, 0, 0, 0x08, 0, 0, 0];
        assert!(matches!(
            decompress(GLOC, &gloc, &limits),
            Ok(Cow::Borrowed(_))
        ));
        // A `Silf` before version 5 likewise.
        let silf = [0, 4, 0, 0, 0x08, 0, 0, 0];
        assert!(matches!(
            decompress(SILF, &silf, &limits),
            Ok(Cow::Borrowed(_))
        ));
    }

    #[test]
    fn a_compressed_table_decodes_to_the_table_again() {
        let limits = Limits::DEFAULT;
        let table = compressed(0x0003_0000, 12, &literals(&PLAIN_GLAT));
        let decoded = decompress(GLAT, &table, &limits).expect("it decodes");
        assert!(matches!(decoded, Cow::Owned(_)));
        assert_eq!(&*decoded, &PLAIN_GLAT[..]);
    }

    #[test]
    fn a_compressed_table_that_is_not_its_table_again_is_refused() {
        let limits = Limits::DEFAULT;
        // The block decodes to another version.
        let mut other = PLAIN_GLAT;
        other[1] = 4;
        let table = compressed(0x0003_0000, 12, &literals(&other));
        assert_eq!(
            decompress(GLAT, &table, &limits),
            Err(Refusal::CompressionMalformed { table: GLAT })
        );
        // The block decodes to a table that says it is compressed still.
        let mut still = PLAIN_GLAT;
        still[4] = 0x08;
        let table = compressed(0x0003_0000, 12, &literals(&still));
        assert_eq!(
            decompress(GLAT, &table, &limits),
            Err(Refusal::CompressionMalformed { table: GLAT })
        );
        // The block decodes short of the size stated.
        let table = compressed(0x0003_0000, 13, &literals(&PLAIN_GLAT));
        assert_eq!(
            decompress(GLAT, &table, &limits),
            Err(Refusal::CompressionMalformed { table: GLAT })
        );
    }

    #[test]
    fn a_stated_size_past_the_ceiling_is_refused_before_decoding() {
        let tight = Limits {
            max_table_bytes: 11,
            ..Limits::DEFAULT
        };
        let table = compressed(0x0003_0000, 12, &literals(&PLAIN_GLAT));
        assert_eq!(
            decompress(GLAT, &table, &tight),
            Err(Refusal::TableTooLarge {
                table: GLAT,
                size: 12
            })
        );
        // The largest size the word can state is refused under the default.
        let table = compressed(0x0005_0000, 0x07FF_FFFF, &[0]);
        assert_eq!(
            decompress(SILF, &table, &Limits::DEFAULT),
            Err(Refusal::TableTooLarge {
                table: SILF,
                size: 0x07FF_FFFF
            })
        );
    }

    #[test]
    fn an_unknown_scheme_and_a_short_header_are_refused() {
        let limits = Limits::DEFAULT;
        let mut table = PLAIN_GLAT.to_vec();
        table[4] = 2 << 3;
        assert_eq!(
            decompress(GLAT, &table, &limits),
            Err(Refusal::UnknownCompression {
                table: GLAT,
                scheme: 2
            })
        );
        assert_eq!(
            decompress(GLAT, &[0, 3, 0, 0, 0], &limits),
            Err(Refusal::TableMalformed { table: GLAT })
        );
        assert_eq!(
            decompress(SILF, &[0, 5], &limits),
            Err(Refusal::TableMalformed { table: SILF })
        );
    }

    #[test]
    fn a_face_with_no_silf_has_no_description() {
        let limits = Limits::DEFAULT;
        assert!(
            Tables::from_tables(None, Some(&PLAIN_GLAT[..]), None, None, None, &limits).is_none()
        );
        // A `Silf` that cannot be decoded still makes a description, held
        // empty, and says why.
        let broken = compressed(0x0005_0000, 64, &[0xF0]);
        let tables = Tables::from_tables(Some(&broken[..]), None, None, None, None, &limits)
            .expect("a description");
        assert!(tables.silf().is_empty());
        assert_eq!(
            tables.refusals(),
            &[Refusal::CompressionMalformed { table: SILF }]
        );
        // A `Glat` that cannot be decoded is held absent, and the rest stand.
        let silf = [0, 4, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0];
        let glat = compressed(0x0003_0000, 1 << 26, &[0]);
        let tables =
            Tables::from_tables(Some(&silf[..]), Some(&glat[..]), None, None, None, &limits)
                .expect("a description");
        assert_eq!(tables.silf(), &silf[..]);
        assert!(tables.glat().is_none());
        assert_eq!(
            tables.refusals(),
            &[Refusal::TableTooLarge {
                table: GLAT,
                size: 1 << 26
            }]
        );
    }
}
