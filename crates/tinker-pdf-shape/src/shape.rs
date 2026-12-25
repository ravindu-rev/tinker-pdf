//! The default shaper: text in, positioned glyphs out.
//!
//! Milestone 1 of `docs/design/shaping.md` built the machinery that executes a
//! lookup list against a [`Buffer`]; this is the layer that decides **which**
//! lookups run and **in what order**, maps the caller's text to glyphs through
//! the face's `cmap`, and keeps every glyph pointing back at the byte of text
//! it came from.
//!
//! # The pipeline, and where each stage is
//!
//! Per paragraph: [`crate::bidi::Paragraph::new`] resolves embedding levels,
//! [`itemize`] cuts the text into runs of one script at one level, and
//! [`Shaper::shape`] shapes one run. The caller breaks lines over the
//! *logical* text and calls [`crate::bidi::Paragraph::line`] per line.
//! [`Shaper::shape_text`] is the three-line version of the first three steps,
//! for a caller that has one paragraph and wants glyphs.
//!
//! # Logical order, in and out
//!
//! A run is shaped in logical order and comes back in logical order, whichever
//! way it reads. That is the specification's own model — `GSUB` and `GPOS`
//! rules are written over the text as typed — and it is what makes
//! [`ShapedGlyph::cluster`] monotonic, which milestone 7 needs to rebuild
//! `/ToUnicode` from a ligature. Turning logical order into visual order is
//! [`crate::bidi::reorder`]'s job and happens per line, after breaking.
//!
//! Milestone 2 recorded that no right-to-left run had a glyph-level fixture,
//! so the claim about one was that it was deterministic and that its levels
//! were right, not that its glyphs were. **Milestone 4 closed that**:
//! text-rendering-tests SHARAN-1 shapes six Nasta‘līq words of Urdu through
//! this function, and `tests/text_rendering.rs` checks every glyph and every
//! position against the fixture — after reordering the runs with
//! [`crate::bidi::reorder`] and walking a right-to-left run's glyphs
//! backwards, which is the two-step a consumer does and the only place
//! direction is read outside this crate.
//!
//! # Columns
//!
//! A vertical paragraph goes through [`itemize_vertical`] instead, which cuts
//! each run a third way, by how it stands in the column ([`Orientation`]).
//! An upright run is shaped top to bottom ([`Direction::TopToBottom`]) with
//! [`VERT`] in its plan and the face's vertical metrics; a sideways run is
//! shaped along a line, with [`VRTR`], and marked for its consumer to turn.
//! [`Shaper::shape_text_vertical`] is the three-line version.
//! `docs/design/shaping.md`, *Vertical shaping*, is the reading of the
//! OpenType feature registry, UAX #50 and CSS Writing Modes 3 this follows.
//!
//! # Joining scripts take a different plan
//!
//! A run whose text contains a character that cursively joins gets
//! [`JOINING_GSUB_STAGES`] rather than [`DEFAULT_GSUB_FEATURES`]: seven stages
//! instead of one, with the four joining features restricted to the glyphs
//! whose letters are in that form. Which run that is comes from the text and
//! not from a list of scripts; `crate::arabic` says why.
//!
//! # Integer, throughout
//!
//! Every number that leaves here is a font design unit, and
//! [`ShapedRun::units_per_em`] is beside them so a consumer can scale. The
//! crate denies `clippy::float_arithmetic`; the reason is ruling 4 and it is
//! written up in `lib.rs`.

use core::ops::Range;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tinker_pdf_font::Sfnt;

use crate::aat::{Feat, Kerx, Morx, Selection, Trak};
use crate::apply::LookupIndex;
use crate::arabic;
use crate::bidi::{BaseDirection, Level, Paragraph};
use crate::buffer::{Buffer, Direction, ShapedGlyph};
use crate::common::Tag;
use crate::graphite::{self, FeatureValues, Features, Languages, Refusal};
use crate::indic;
use crate::jstf::{self, JstfLangSys, JstfMax, LookupChanges, Mode};
use crate::kashida;
use crate::limits::Limits;
use crate::read::Bytes;
use crate::unicode::{self, Script};
use crate::universal;
use crate::variation::{Advances, Columns};
use crate::{Layout, LayoutTable, MarkWidths, Table, Warning};

/// The `GSUB` features the default shaper turns on, in the order they are
/// requested.
///
/// The order in this array does **not** decide the order they run in:
/// [`crate::LayoutTable::lookups_for`] sorts by lookup index, because
/// ISO/IEC 14496-22 says lookups are applied in the order they appear in the
/// lookup list and not in the order the features naming them do. The array is
/// written in the specification's own order anyway, so that reading it tells
/// the truth about intent.
///
/// # Which of these the fixtures adjudicate, and which they do not
///
/// `docs/design/shaping.md` names `ccmp` and `liga` for this milestone. Two
/// more are here because the conformance corpus *requires* them and would fail
/// without them, which is the strongest reason available under ruling 13:
///
/// - `calt` — text-rendering-tests **GSUB-1** puts its whole test behind it.
/// - `ccmp` — **GSUB-2**, the Ethiopic numerals, likewise.
/// - `rlig` — **GSUB-3**, the billion-laughs face.
///
/// `liga`, `clig` and `locl` are on because the OpenType feature registry
/// marks them applied by default in horizontal text, and **no fixture in this
/// corpus reaches any of them**. That is stated rather than implied: three of
/// the six entries below are evidence and three are the registry's word.
pub const DEFAULT_GSUB_FEATURES: &[Tag] = &[
    Tag::new(b"locl"),
    Tag::new(b"ccmp"),
    Tag::new(b"rlig"),
    Tag::new(b"liga"),
    Tag::new(b"clig"),
    Tag::new(b"calt"),
];

/// The `GPOS` features the default shaper turns on.
///
/// `kern`, `mark` and `mkmk` are the three `docs/design/shaping.md` names for
/// milestone 2 and all three are adjudicated: GPOS-1 and GPOS-2 are `kern`,
/// GPOS-3 is `mark`, GPOS-4 is `mkmk`. `curs` was milestone 4's subject and is
/// now adjudicated too — SHARAN-1 is nothing but cursive attachment, and it is
/// what settled which of the two readings of that lookup this crate follows;
/// see [`crate::gpos`]'s type 3.
///
/// `dist`, `abvm` and `blwm` are the registry's other default-on positioning
/// features in horizontal text. `abvm` and `blwm` are here for milestone 5 —
/// the Kannada faces of the `SHKNDA` sections put their mark positioning
/// behind `blwm` — and `dist` is reached by no fixture in this corpus at all.
/// Adding the two moved nothing: the twelve sections milestone 2 was graded on
/// use none of them, and their counts are unchanged.
pub const DEFAULT_GPOS_FEATURES: &[Tag] = &[
    Tag::new(b"abvm"),
    Tag::new(b"blwm"),
    Tag::new(b"kern"),
    Tag::new(b"dist"),
    Tag::new(b"curs"),
    Tag::new(b"mark"),
    Tag::new(b"mkmk"),
];

/// The `GSUB` features a run of a joining script turns on, **in stages**.
///
/// Each entry is one stage: every lookup the stage's features name is run over
/// the whole buffer before the next stage starts. That is not how
/// [`DEFAULT_GSUB_FEATURES`] works — there the lookups of every feature are
/// merged and sorted by lookup index, which is the specification's rule for a
/// single application — and the difference is load-bearing here.
///
/// # Why the four forms are four stages and not one
///
/// A Nasta‘līq face's `medi` lookup is written expecting `init` **not** to
/// have run yet, or the other way round; the two rewrite the same glyphs and
/// the face's designer chose an order. Merging them and sorting by lookup
/// index would apply whichever the face happened to lay out first, which is a
/// property of how the table was compiled rather than of what it means. So
/// each is its own stage, in the order the OpenType feature registry lists
/// them for Arabic: isolated, final, medial, initial.
///
/// # The masks
///
/// The four form features carry a per-glyph mask and the rest are global. A
/// glyph's mask says which single form [`crate::arabic::forms`] put it in, so
/// the `init` lookup reaches the first letter of a word and no other.
///
/// # Which of these a fixture adjudicates
///
/// SHARAN-1 — the corpus's one Arabic-script section, and milestone 4's whole
/// bar — uses `ccmp`, `isol`, `fina`, `medi`, `init` and `rlig`. Six of the
/// nine below are therefore evidence. `locl`, `rclt` and `mset` are the
/// registry's word: `locl` and `rclt` are applied by default in horizontal
/// text, `mset` is the legacy Arabic mark-positioning feature, and **no
/// fixture in this corpus reaches any of the three**.
///
/// `liga` and `clig` are deliberately absent rather than forgotten. A joining
/// script's ligatures are `rlig` — required ligatures, which lam-alef is —
/// and the discretionary ones are turned off, because a reader who typed
/// `ZWNJ` between two letters asked for them not to be joined and a `liga`
/// lookup would join them anyway.
pub const JOINING_GSUB_STAGES: &[&[Tag]] = &[
    &[Tag::new(b"ccmp"), Tag::new(b"locl")],
    &[Tag::new(b"isol")],
    &[Tag::new(b"fina")],
    &[Tag::new(b"medi")],
    &[Tag::new(b"init")],
    &[Tag::new(b"rlig"), Tag::new(b"rclt"), Tag::new(b"calt")],
    &[Tag::new(b"mset")],
];

/// The vertical alternates an upright run adds to its plan's last `GSUB`
/// stage: `vert`, which the OpenType feature registry has "active by default
/// in vertical writing mode".
///
/// The registry gives `vert` and `vrt2` to two kinds of layout engine: `vert`
/// (with [`VRTR`] for sideways runs) to one that turns its sideways runs
/// itself, which this crate's consumers do with [`Orientation::Sideways`], and
/// [`VRT2`] "in lieu of" both to one that depends on the face for pre-rotated
/// glyphs. See [`Shaper::with_settings`] for how a caller of the second kind
/// asks for it.
pub const VERT: Tag = Tag::new(b"vert");

/// `vrt2`, the vertical alternates with rotation: off by default.
///
/// The registry's `vert` is "a subset" of it and it "overrides" `vert`, and
/// the two are never applied together. So turned on through
/// [`Shaper::with_settings`], it takes [`VERT`]'s place in an upright run
/// where the face carries it for the run's script and language; where the
/// face does not, `vert` stays, because nothing overrides it. A sideways run
/// never takes it: its consumer turns it, and a pre-rotated glyph would be
/// turned twice.
pub const VRT2: Tag = Tag::new(b"vrt2");

/// `vrtr`, the vertical alternates for rotation, which a sideways run adds to
/// its plan's last stage: the registry has it "always active by default for
/// sideways runs in vertical writing mode".
pub const VRTR: Tag = Tag::new(b"vrtr");

/// The `GPOS` features an upright run turns on.
///
/// [`DEFAULT_GPOS_FEATURES`] with `vkrn` in place of `kern` — the OpenType
/// feature registry's `kern` "is not intended for use in vertical text
/// layout", and `vkrn` "should be active by default" in most of it — and
/// `valt`, which the registry has "active by default in vertical-setting
/// contexts". `abvm`, `blwm`, `dist`, `curs`, `mark` and `mkmk` are a line's,
/// none of them restricted to horizontal text.
///
/// The registry's other vertical positioning features are off: `vhal`,
/// `vpal` and `vapk`, which it has off by default, and `vchw`, which it turns
/// on only for a layout engine that does no CJK layout of its own — a leaf
/// crate cannot know that of its caller, and `chws` is off along a line for
/// the same reason. Each is turned on through [`Shaper::with_settings`], and
/// the interactions the registry states among them are applied there; see
/// `docs/design/shaping.md`, *Vertical shaping*.
///
/// # What a fixture adjudicates
///
/// Nothing yet: no face in either vendored corpus carries a vertical
/// feature, and every column test is a synthetic face whose expectations
/// the test computes from its own tables. H-64's person-written fixtures
/// (FT-07b.10) are what would.
pub const VERTICAL_GPOS_FEATURES: &[Tag] = &[
    Tag::new(b"abvm"),
    Tag::new(b"blwm"),
    VALT,
    VKRN,
    Tag::new(b"dist"),
    Tag::new(b"curs"),
    Tag::new(b"mark"),
    Tag::new(b"mkmk"),
];

/// `valt`, the alternate vertical metrics: on by default in a column.
const VALT: Tag = Tag::new(b"valt");
/// `vkrn`, vertical kerning: on by default in a column.
const VKRN: Tag = Tag::new(b"vkrn");
/// `vapk`, kerning for `vpal`'s proportional heights: off by default.
const VAPK: Tag = Tag::new(b"vapk");
/// `vhal`, the alternate half heights: off by default.
const VHAL: Tag = Tag::new(b"vhal");
/// `vpal`, the proportional heights: off by default.
const VPAL: Tag = Tag::new(b"vpal");
/// `vchw`, the contextual half-width spacing: off by default.
const VCHW: Tag = Tag::new(b"vchw");

/// What a glyph stands on in a column, in the face's design units.
///
/// The metrics an upright run gives each glyph before `GPOS` runs —
/// `y_advance` is `-advance` and the offsets are `(-origin_x, -origin_y)`, the
/// glyph's vertical origin at the pen — reported by
/// [`Shaper::vertical_metrics`] for a consumer that places glyphs by metrics
/// of its own and wants only what `GPOS` changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VerticalMetrics {
    /// The advance height: how far down the pen moves past the glyph.
    pub advance: i32,
    /// The vertical origin's x from the glyph's horizontal origin: half its
    /// advance width, rounded down.
    pub origin_x: i32,
    /// The vertical origin's y from the glyph's horizontal origin.
    pub origin_y: i32,
    /// Whether the face had no vertical metrics of its own for the glyph, so
    /// its advance or its origin was synthesized: one em down, the origin
    /// `880/1000` of an em above the baseline.
    pub synthesized: bool,
}

/// What every glyph of a face stands on in a column
/// ([`Shaper::column_metrics`]): one view of the face's vertical metrics, at
/// the shaper's instance, each glyph's read once however often it is asked.
#[derive(Clone, Debug)]
pub struct ColumnMetrics<'a> {
    columns: Columns<'a>,
}

impl ColumnMetrics<'_> {
    /// [`Shaper::vertical_metrics`] of `glyph`.
    #[must_use]
    pub fn of(&mut self, glyph: u16) -> VerticalMetrics {
        self.columns.of(glyph)
    }
}

/// How a run stands: along a line, or in a column, upright or sideways.
///
/// `docs/design/shaping.md`, *Vertical shaping*. [`itemize`] makes every run
/// of a line [`Orientation::Horizontal`]; [`itemize_vertical`] makes each run
/// of a column [`Orientation::Upright`] or [`Orientation::Sideways`] by UAX
/// #50's `Vertical_Orientation`, and a caller whose consumer draws every glyph
/// upright sets a run's orientation itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// Along a horizontal line, the way its level reads.
    #[default]
    Horizontal,
    /// Upright in a column: the orientation the code charts show, set top to
    /// bottom with the vertical plan and the face's vertical metrics.
    Upright,
    /// Sideways in a column: set along a line, by the plan and the metrics a
    /// line takes, and turned 90° clockwise by its consumer to stand in the
    /// column.
    Sideways,
}

/// One stretch of text in one script at one embedding level, standing one
/// way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The byte range of the paragraph's text this run covers.
    pub text: Range<usize>,
    /// The script UAX #24 gives it.
    pub script: Script,
    /// The embedding level UAX #9 gave it.
    pub level: Level,
    /// How it stands: along a line, or upright or sideways in a column.
    pub orientation: Orientation,
}

impl Run {
    /// Which way the run is set: top to bottom where it stands upright in a
    /// column, and otherwise from the parity of its level — a sideways run
    /// is shaped along a line, and reads as its level does there.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        match self.orientation {
            Orientation::Upright => Direction::TopToBottom,
            Orientation::Horizontal | Orientation::Sideways => self.level.direction(),
        }
    }
}

/// A shaped run: glyphs, positions, and what it took to get them.
#[derive(Clone, Debug)]
pub struct ShapedRun {
    glyphs: Vec<ShapedGlyph>,
    direction: Direction,
    orientation: Orientation,
    units_per_em: u16,
    text: Range<usize>,
    warnings: Vec<Warning>,
    /// The glyphs a cursive attachment (`GPOS` type 3) joined, as pairs of
    /// positions in [`ShapedRun::glyphs`], the lower first: a join a justify
    /// call's kashida does not elongate (`docs/design/shaping.md`,
    /// *Kashida*). Empty for a run no `curs` lookup joined.
    joined: Vec<(u32, u32)>,
}

impl ShapedRun {
    /// The glyphs, in logical order.
    #[must_use]
    pub fn glyphs(&self) -> &[ShapedGlyph] {
        &self.glyphs
    }

    /// Which way the run is set.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// How the run stands, as its [`Run`] said.
    ///
    /// [`Orientation::Sideways`] is the mark for rotation: the glyphs were
    /// shaped along a line, and the consumer turns the run 90° clockwise to
    /// stand it in its column, so its pen runs down the column and its
    /// glyphs' tops face the column's right.
    #[must_use]
    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    /// The face's units per em, which every number in [`ShapedRun::glyphs`]
    /// is measured in.
    ///
    /// A consumer scales by `units * size / units_per_em` — one multiply and
    /// one divide, both correctly rounded by IEEE 754 and therefore identical
    /// on every target, which is the side of ruling 4's line the rule allows.
    #[must_use]
    pub fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// The byte range of the original text this run covers.
    #[must_use]
    pub fn text(&self) -> Range<usize> {
        self.text.clone()
    }

    /// The run's length along its own axis: the sum of its glyphs'
    /// horizontal advances along a line, a sideways run's included, and down
    /// a column the sum of their vertical advances negated, since the pen
    /// moves down there.
    #[must_use]
    pub fn advance(&self) -> i32 {
        if self.direction.is_vertical() {
            return self
                .glyphs
                .iter()
                .fold(0i32, |sum, glyph| sum.saturating_sub(glyph.y_advance));
        }
        self.glyphs
            .iter()
            .fold(0i32, |sum, glyph| sum.saturating_add(glyph.x_advance))
    }

    /// [`ShapedRun::advance`] over the glyphs whose clusters fall `within`
    /// a range of the paragraph: every glyph's where it covers the run.
    fn advance_within(&self, within: &Range<usize>) -> i32 {
        let own = |glyph: &&ShapedGlyph| {
            usize::try_from(glyph.cluster).is_ok_and(|at| within.contains(&at))
        };
        if self.direction.is_vertical() {
            return self
                .glyphs
                .iter()
                .filter(own)
                .fold(0i32, |sum, glyph| sum.saturating_sub(glyph.y_advance));
        }
        self.glyphs
            .iter()
            .filter(own)
            .fold(0i32, |sum, glyph| sum.saturating_add(glyph.x_advance))
    }

    /// Everything the face asked for that this crate refused to do.
    ///
    /// Ruling 10: empty is not the same fact as "it shaped". A run that hit
    /// [`Limits::max_glyphs`] shaped, and says so here.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// Adds what a justify call refused to the run's warnings, each once.
    fn warn_all(&mut self, warnings: Vec<Warning>) {
        for warning in warnings {
            if !self.warnings.contains(&warning) {
                self.warnings.push(warning);
            }
        }
    }
}

/// A run as a justify call gave it back ([`Shaper::justify`]): its glyphs,
/// how many units of the width it was asked for it took, and what took them.
#[derive(Clone, Debug)]
pub struct Justified {
    run: ShapedRun,
    taken: i32,
    priority: Option<usize>,
    inserted: usize,
}

impl Justified {
    /// The justified run: the run as it was asked about where nothing took
    /// any of the width, and otherwise the run the taking priority shaped,
    /// with what the call refused among its warnings.
    #[must_use]
    pub fn run(&self) -> &ShapedRun {
        &self.run
    }

    /// The run, owned.
    #[must_use]
    pub fn into_run(self) -> ShapedRun {
        self.run
    }

    /// How many font units the run gained over the run it was asked about:
    /// between zero and the width asked for, with its sign — never past it.
    #[must_use]
    pub fn taken(&self) -> i32 {
        self.taken
    }

    /// Which of the language system's `JSTF` priorities took them, counting
    /// from zero; `None` where no priority took any.
    #[must_use]
    pub fn priority(&self) -> Option<usize> {
        self.priority
    }

    /// How many glyphs were inserted to take them, each marked
    /// [`ShapedGlyph::inserted`] in the run: kashida's extender glyphs, or
    /// those a Graphite face's justification passes put in.
    #[must_use]
    pub fn inserted(&self) -> usize {
        self.inserted
    }
}

/// A run as its face's Graphite passes are given it
/// ([`Shaper::graphite_run`]).
struct GraphiteRun {
    scripts: Vec<Tag>,
    mapped: Vec<(u16, char, u32)>,
    values: FeatureValues,
    right_to_left: bool,
    limits: Limits,
    /// What finding the feature values refused.
    refusals: Vec<Refusal>,
}

impl GraphiteRun {
    /// The run, as [`graphite::shape_run`] and [`graphite::justify_run`]
    /// take it.
    fn request(&self) -> graphite::Request<'_> {
        graphite::Request {
            scripts: &self.scripts,
            mapped: &self.mapped,
            values: &self.values,
            right_to_left: self.right_to_left,
            limits: &self.limits,
        }
    }

    /// The warnings of the run: what its feature values refused, and then
    /// `refused`, what its passes did.
    fn warnings(&self, refused: Vec<Refusal>) -> Vec<Warning> {
        self.refusals
            .iter()
            .copied()
            .chain(refused)
            .map(|refusal| Warning::Graphite { refusal })
            .collect()
    }
}

/// The OpenType script tags a Graphite description for `run`'s script is
/// found by, most preferred first.
fn graphite_scripts(run: &Run) -> Vec<Tag> {
    let mut scripts = run.script.opentype_tags();
    scripts.push(run.script.opentype_tag());
    scripts
}

/// A run shaped up to the end of its positioning lookups, the attachments
/// they recorded not yet resolved ([`Shaper::prepare`]).
struct Pending<'a> {
    buffer: Buffer,
    warnings: Vec<Warning>,
    /// How positioning finishes: `Some` where `GPOS` ran, whose attachments
    /// [`Pending::finish_with`] resolves and whose marks it zeroes as the
    /// plan says; `None` for a run whose positioning finished where it ran.
    marks: Option<MarkWidths>,
    direction: Direction,
    orientation: Orientation,
    units_per_em: u16,
    text: Range<usize>,
    /// The layout placed at the run's instance, whose `GDEF` and deltas a
    /// `JstfMax` lookup reads.
    layout: Layout<'a>,
    limits: Limits,
}

impl Pending<'_> {
    /// The run, its positioning finished.
    fn finish(mut self) -> ShapedRun {
        let buffer = core::mem::take(&mut self.buffer);
        let warnings = core::mem::take(&mut self.warnings);
        self.finish_with(buffer, warnings)
    }

    /// `buffer` — this run's, or one a `JstfMax` moved — its positioning
    /// finished as this run's is, with `warnings`.
    fn finish_with(&self, mut buffer: Buffer, warnings: Vec<Warning>) -> ShapedRun {
        // The cursive joins, read before the finish resolves them.
        let mut joined: Vec<(u32, u32)> = Vec::new();
        for at in 0..buffer.len() {
            let props = buffer.props(at);
            let Some(step) = props.attached_to.filter(|_| props.attached_cursively) else {
                continue;
            };
            let to = i64::try_from(at).unwrap_or(i64::MAX) + i64::from(step);
            let (Ok(from), Ok(to)) = (u32::try_from(at), u32::try_from(to)) else {
                continue;
            };
            if usize::try_from(to).is_ok_and(|to| to < buffer.len()) {
                joined.push((from.min(to), from.max(to)));
            }
        }
        if let Some(marks) = self.marks {
            crate::finish_positioning(&mut buffer, marks);
        }
        #[cfg(test)]
        crate::trace::stage("GPOS", &buffer);
        ShapedRun {
            glyphs: buffer.glyphs().to_vec(),
            direction: self.direction,
            orientation: self.orientation,
            units_per_em: self.units_per_em,
            text: self.text.clone(),
            warnings,
            joined,
        }
    }

    /// Whether glyph `at` keeps the advance it is given when positioning
    /// finishes: every glyph but one `GDEF` calls a mark, where the plan
    /// zeroes a mark's advance.
    fn keeps_its_advance(&self, at: usize) -> bool {
        self.marks != Some(MarkWidths::ZeroByGdef)
            || self.buffer.props(at).class != crate::gdef::GlyphClass::Mark
    }

    /// Whether glyph `at` stands for text `within` a range of the paragraph:
    /// every glyph, where the range covers the run.
    fn is_within(&self, at: usize, within: &Range<usize>) -> bool {
        self.buffer
            .glyph(at)
            .is_some_and(|glyph| usize::try_from(glyph.cluster).is_ok_and(|c| within.contains(&c)))
    }

    /// The advance of the run's glyphs `within` a range of the paragraph
    /// once positioning finishes: the advances of those that keep theirs,
    /// which is [`ShapedRun::advance`] along a line, read before the finish.
    fn advance_within(&self, within: &Range<usize>) -> i32 {
        (0..self.buffer.len())
            .filter(|at| self.keeps_its_advance(*at) && self.is_within(*at, within))
            .filter_map(|at| self.buffer.glyph(at))
            .fold(0i32, |sum, glyph| sum.saturating_add(glyph.x_advance))
    }

    /// The run with a priority's `JstfMax` lookups run over it, and what
    /// they add to its advance (`docs/design/shaping.md`, *The justify
    /// call*, step 3): each value record at its full value, at the run's
    /// instance, and where that is more than `left` — the width the run has
    /// still to take, of the width's sign — each glyph's adjustment scaled
    /// to it (`jstf::scale_to`). The buffer comes back with its
    /// positioning unfinished, as this run's is. `None` where the
    /// `JstfMax` runs nothing or adds nothing of `left`'s sign.
    ///
    /// Only the glyphs `within` a range of the paragraph are moved and
    /// counted: a glyph outside it — a context shaped beside the run and
    /// drawn by another — keeps the position it had.
    ///
    /// A contextual positioning lookup, which the chapter excludes from a
    /// `JstfMax`, and a lookup of no `GPOS` type are not run and are named
    /// ([`Warning::JstfMaxLookupNotRun`]), as is a NULL or unreadable
    /// offset.
    fn with_max(
        &self,
        max: &JstfMax<'_>,
        priority: usize,
        left: i32,
        within: &Range<usize>,
        warnings: &mut Vec<Warning>,
    ) -> Option<(Buffer, i32)> {
        let priority = u16::try_from(priority).unwrap_or(u16::MAX);
        let mut runnable: Vec<(u16, u32)> = Vec::new();
        for at in 0..max.len() {
            let lookup = u16::try_from(at).unwrap_or(u16::MAX);
            let refused = Warning::JstfMaxLookupNotRun { priority, lookup };
            let Some(found) = max.lookup(at) else {
                warnings.push(refused);
                continue;
            };
            match crate::apply::applied_kind(Table::Gpos, &found) {
                Some(kind) if matches!(kind, 0 | 7 | 8) || kind > 9 => warnings.push(refused),
                _ => runnable.push((lookup, Buffer::GLOBAL)),
            }
        }
        if runnable.is_empty() {
            return None;
        }
        let mut moved = self.buffer.clone();
        warnings.extend(
            self.layout
                .position_by(&mut moved, max.lookups(), &runnable, self.limits),
        );
        // A glyph outside the range is put back where it was.
        for at in (0..moved.len()).filter(|at| !self.is_within(*at, within)) {
            if let (Some(was), Some(now)) = (self.buffer.glyph(at), moved.glyph_mut(at)) {
                now.x_advance = was.x_advance;
                now.y_advance = was.y_advance;
                now.x_offset = was.x_offset;
                now.y_offset = was.y_offset;
            }
        }
        let mut adjustments: Vec<[i32; 4]> = self
            .buffer
            .glyphs()
            .iter()
            .zip(moved.glyphs())
            .map(|(was, now)| {
                [
                    now.x_advance.saturating_sub(was.x_advance),
                    now.y_advance.saturating_sub(was.y_advance),
                    now.x_offset.saturating_sub(was.x_offset),
                    now.y_offset.saturating_sub(was.y_offset),
                ]
            })
            .collect();
        let counted: Vec<bool> = (0..adjustments.len())
            .map(|at| self.keeps_its_advance(at) && self.is_within(at, within))
            .collect();
        let maximum = adjustments
            .iter()
            .zip(&counted)
            .filter(|(_, counted)| **counted)
            .fold(0i32, |sum, (adjustment, _)| {
                sum.saturating_add(adjustment[0])
            });
        if i64::from(maximum) * i64::from(left.signum()) <= 0 {
            return None;
        }
        if maximum.unsigned_abs() <= left.unsigned_abs() {
            return Some((moved, maximum));
        }
        jstf::scale_to(&mut adjustments, &counted, left, maximum);
        let mut scaled = self.buffer.clone();
        for (at, adjustment) in adjustments.iter().enumerate() {
            if let Some(glyph) = scaled.glyph_mut(at) {
                glyph.x_advance = glyph.x_advance.saturating_add(adjustment[0]);
                glyph.y_advance = glyph.y_advance.saturating_add(adjustment[1]);
                glyph.x_offset = glyph.x_offset.saturating_add(adjustment[2]);
                glyph.y_offset = glyph.y_offset.saturating_add(adjustment[3]);
            }
        }
        Some((scaled, left))
    }
}

/// A face's lookup plans and coverage indexes, built when first asked and
/// kept for every [`Shaper`] made over the face with [`Shaper::with_plans`].
///
/// `docs/design/shaping.md`, *Lookup plans and coverage indexes*. A **plan**
/// is the lookups one stage resolves for one `(table, script, language,
/// features)`, and an **index**, built with the first plan that names a
/// lookup, is the glyphs each of its subtables' coverage holds, so the
/// runner passes a position no subtable could apply at without resolving or
/// probing one. Both are kept here rather than in the [`Shaper`], which is
/// `Copy` and made afresh at every call site: a `Plans` holds no borrow, so
/// it sits beside the face's bytes in whatever owns them, and every shaper
/// made over the face borrows it.
///
/// It answers for the face it was first used with. It keeps the address and
/// length of that face's `GSUB` and `GPOS`, and starts again when a shaper
/// hands it other tables, so a `Plans` used with the wrong face costs time
/// and never output. What it holds and reads is bounded by
/// [`Limits::max_index_bytes`], past which a stage is resolved per run and a
/// lookup probed at every position, as with no `Plans` at all.
///
/// The store is behind a `Mutex`, so a `Plans` may be shared by shapers on
/// several threads; each entry is an `Arc`, handed out under the lock and
/// read outside it. A clone starts empty: what a `Plans` holds is a cache of
/// its face, not a value of its own.
#[derive(Debug, Default)]
pub struct Plans {
    store: Mutex<Store>,
}

impl Clone for Plans {
    fn clone(&self) -> Plans {
        Plans::new()
    }
}

impl Plans {
    /// An empty store, which builds as shapers ask.
    #[must_use]
    pub fn new() -> Plans {
        Plans::default()
    }

    /// How many plans have been built: one for each distinct `(table,
    /// script, language, features)` a stage has asked for, and again for
    /// each after the store started over for another face.
    #[must_use]
    pub fn plans_built(&self) -> u64 {
        self.lock().plans_built
    }

    /// How many lookups' indexes have been built — once per lookup a plan
    /// names, shared by every plan naming it — counting a lookup that turned
    /// out to have none.
    #[must_use]
    pub fn indexes_built(&self) -> u64 {
        self.lock().indexes_built
    }

    /// The store, whatever a thread that panicked holding it left: every
    /// entry is complete when it is inserted, so a store is never half
    /// written.
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The lookups one stage of `table` runs, with their indexes: the kept
    /// plan for the key, or one built now and kept, or — past
    /// [`Limits::max_index_bytes`] — resolved for this run alone.
    fn lookups(
        &self,
        layout: &Layout<'_>,
        table: &LayoutTable<'_>,
        script: Tag,
        language: Option<Tag>,
        features: Vec<(Tag, u32)>,
        limits: &Limits,
    ) -> Lookups {
        let mut store = self.lock();
        store.adopt(layout);
        let key = PlanKey {
            table: table.table(),
            record: table.variation_record(),
            script,
            language,
            features,
        };
        if let Some(kept) = store.plans.get(&key) {
            return Lookups::Kept(Arc::clone(kept));
        }
        let lookups = table.lookups_for_masked(script, language, &key.features);
        let cost = plan_cost(&key, &lookups);
        let left = limits.max_index_bytes.saturating_sub(store.spent);
        if cost > left {
            return Lookups::Fresh(lookups);
        }
        store.spent = store.spent.saturating_add(cost);
        store.plans_built = store.plans_built.saturating_add(1);
        let covered = lookups
            .iter()
            .map(|(lookup, _)| store.index(table, *lookup, limits))
            .collect();
        let plan = Arc::new(LookupPlan { lookups, covered });
        store.plans.insert(key, Arc::clone(&plan));
        Lookups::Kept(plan)
    }

    /// Every lookup index the store holds, by table and lookup, for the
    /// tests that ask which planned lookups have one.
    #[cfg(test)]
    pub(crate) fn indexes(&self) -> Vec<((Table, u16), bool)> {
        self.lock()
            .indexes
            .iter()
            .map(|(key, index)| (*key, index.is_some()))
            .collect()
    }
}

/// What a [`Plans`] holds, behind its lock.
#[derive(Debug, Default)]
struct Store {
    /// The address and length of the `GSUB` and `GPOS` the entries were
    /// built from; zero for a table the face has not.
    face: Option<[(usize, usize); 2]>,
    plans: BTreeMap<PlanKey, Arc<LookupPlan>>,
    /// Each lookup indexed, by table and lookup; `None` for one a probe must
    /// visit everywhere, or whose index the budget could not pay for.
    indexes: BTreeMap<(Table, u16), Option<Arc<LookupIndex>>>,
    /// The bytes charged against [`Limits::max_index_bytes`].
    spent: usize,
    plans_built: u64,
    indexes_built: u64,
}

impl Store {
    /// Takes the face `layout` was read from as the store's, starting again
    /// if the store's entries were built from another face's tables.
    fn adopt(&mut self, layout: &Layout<'_>) {
        let face = [
            layout.gsub().map_or((0, 0), LayoutTable::key),
            layout.gpos().map_or((0, 0), LayoutTable::key),
        ];
        if self.face != Some(face) {
            if self.face.is_some() {
                self.plans.clear();
                self.indexes.clear();
                self.spent = 0;
            }
            self.face = Some(face);
        }
    }

    /// The index of `lookup` in `table`, built if it is the first plan to
    /// name it. Whatever building it read is charged, built or not.
    fn index(
        &mut self,
        table: &LayoutTable<'_>,
        lookup: u16,
        limits: &Limits,
    ) -> Option<Arc<LookupIndex>> {
        let key = (table.table(), lookup);
        if let Some(kept) = self.indexes.get(&key) {
            return kept.clone();
        }
        self.indexes_built = self.indexes_built.saturating_add(1);
        let left = limits.max_index_bytes.saturating_sub(self.spent);
        let mut budget = left;
        let built = table
            .lookups()
            .get(usize::from(lookup))
            .and_then(|found| LookupIndex::build(table.table(), &found, &mut budget))
            .map(Arc::new);
        self.spent = self.spent.saturating_add(left.saturating_sub(budget));
        self.indexes.insert(key, built.clone());
        built
    }
}

/// What a plan is asked with: the stage's table, the `FeatureVariations`
/// record the table resolves its features through, and the script, language
/// and requested `(feature, mask)` pairs, in the order asked.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PlanKey {
    table: Table,
    record: Option<u32>,
    script: Tag,
    language: Option<Tag>,
    features: Vec<(Tag, u32)>,
}

/// What a plan costs against [`Limits::max_index_bytes`]: a fixed part, its
/// key's features, and for each lookup its pair, its index slot and the
/// store's entry for its index.
fn plan_cost(key: &PlanKey, lookups: &[(u16, u32)]) -> usize {
    64usize
        .saturating_add(key.features.len().saturating_mul(8))
        .saturating_add(lookups.len().saturating_mul(64))
}

/// One stage's lookups, and each one's index where it has one.
#[derive(Debug)]
pub(crate) struct LookupPlan {
    lookups: Vec<(u16, u32)>,
    covered: Vec<Option<Arc<LookupIndex>>>,
}

/// The lookups a stage runs: a kept plan, or resolved for one run.
pub(crate) enum Lookups {
    /// Resolved for this run alone, with no index.
    Fresh(Vec<(u16, u32)>),
    /// A [`Plans`] entry.
    Kept(Arc<LookupPlan>),
}

impl Lookups {
    /// The `(lookup, mask)` pairs, in the order they run.
    pub(crate) fn lookups(&self) -> &[(u16, u32)] {
        match self {
            Lookups::Fresh(lookups) => lookups,
            Lookups::Kept(plan) => &plan.lookups,
        }
    }

    /// Each lookup's index, by its place in [`Lookups::lookups`]; empty for
    /// a run with none.
    pub(crate) fn covered(&self) -> &[Option<Arc<LookupIndex>>] {
        match self {
            Lookups::Fresh(_) => &[],
            Lookups::Kept(plan) => &plan.covered,
        }
    }
}

/// One face, ready to shape runs.
#[derive(Clone, Copy, Debug)]
pub struct Shaper<'a> {
    face: &'a Sfnt<'a>,
    layout: Layout<'a>,
    language: Option<Tag>,
    limits: Option<Limits>,
    /// `None` is "whatever the run needs" — [`DEFAULT_GSUB_FEATURES`] in one
    /// stage, or [`JOINING_GSUB_STAGES`] where the run joins. `Some` is a
    /// caller who said exactly what they wanted, and is taken at their word.
    gsub_features: Option<&'a [Tag]>,
    gpos_features: Option<&'a [Tag]>,
    /// Features turned on or off **over** the plan, by a caller who wants
    /// the default plan with changes rather than a plan of their own. See
    /// [`Shaper::with_settings`].
    settings: &'a [(Tag, u32)],
    /// The face's kept lookup plans and coverage indexes, where the caller
    /// keeps them. See [`Shaper::with_plans`].
    plans: Option<&'a Plans>,
    /// Whether the face is a Graphite description: a `Silf`, and no `morx`.
    /// Its runs are shaped through its passes wherever its OpenType Layout
    /// tables declare nothing for the run's script. See
    /// [`Shaper::takes_graphite`].
    graphite: bool,
    /// The AAT tables the face's runs are shaped through, where it carries
    /// no OpenType Layout table to shape them through. See [`aat_tables`].
    aat: Option<AatTables<'a>>,
    /// The AAT tables the face's runs are shaped without, where it carries no
    /// OpenType Layout table either: for substitution, a `morx` this crate
    /// cannot read, or a `mort` where it has no `morx`; for kerning, a `kerx`
    /// it cannot read. See [`aat_not_run`].
    aat_not_run: [Option<Tag>; 2],
    /// The size the runs are set at, in points as a 16.16 integer, which a
    /// face shaped through its AAT tables is tracked at. See
    /// [`Shaper::with_size`].
    size: Option<i32>,
    /// The instance the runs are shaped at, as normalised coordinates; `None`
    /// for the face as it stands. See [`Shaper::with_coordinates`].
    coordinates: Option<&'a [i16]>,
}

/// The AAT tables a face's runs are shaped through (`docs/design/shaping.md`,
/// *AAT shaping*, *Precedence*): its `morx` for substitution and its `kerx`
/// for kerning, each where it has one this crate can read, its `trak` for
/// tracking, read where a run is shaped at a size, and its `feat`, which says
/// which features' settings exclude one another.
#[derive(Clone, Copy, Debug)]
struct AatTables<'a> {
    morx: Option<Morx<'a>>,
    kerx: Option<Kerx<'a>>,
    feat: Option<Feat<'a>>,
    trak: Option<&'a [u8]>,
}

/// `Silf`, the table a Graphite description's rules live in.
const SILF: u32 = u32::from_be_bytes(*b"Silf");
/// `morx`, the AAT table a face's substitutions live in.
const MORX: u32 = u32::from_be_bytes(*b"morx");
/// `mort`, the table `morx` extends, which a face may still carry alone.
const MORT: u32 = u32::from_be_bytes(*b"mort");
/// `feat`, the AAT feature name table.
const FEAT: u32 = u32::from_be_bytes(*b"feat");
/// `kerx`, the AAT table a face's kerning lives in.
const KERX: u32 = u32::from_be_bytes(*b"kerx");
/// `trak`, the AAT table a face's tracking lives in.
const TRAK: u32 = u32::from_be_bytes(*b"trak");
/// `kern`, the feature tag whose setting of 0 is `font-kerning: none`.
const KERN: Tag = Tag::new(b"kern");

/// Whether a face is a Graphite description its runs may be shaped through
/// (`docs/design/shaping.md`, *Graphite design*, *Precedence*): it carries a
/// `Silf`, and no `morx`, which takes the path *AAT shaping* sets for it.
/// Such a face is never shaped through its other AAT tables.
fn graphite_description(face: &Sfnt<'_>) -> bool {
    face.table(SILF).is_some() && face.table(MORX).is_none()
}

/// Whether `table`'s script list holds `script` under a tag
/// [`Shaper::script_tag`] asks for, or `DFLT`: whether any feature could
/// name a lookup there for a run of it.
fn declares(table: &LayoutTable<'_>, script: Script) -> bool {
    let scripts = table.scripts();
    script
        .opentype_tags()
        .into_iter()
        .chain([script.opentype_tag(), Tag::DEFAULT_SCRIPT])
        .any(|tag| scripts.find(tag).is_some())
}

/// The AAT tables a face's runs are shaped through (`docs/design/shaping.md`,
/// *AAT shaping*, *Precedence*): where the face carries no readable `GSUB` or
/// `GPOS`, its `morx` and its `kerx`, each where this crate can read it, its
/// `trak`, and its `feat` beside them; `None` where it can read neither and
/// carries no `trak`. A face carrying
/// either OpenType Layout table shapes through it as it always has, whatever
/// AAT tables it carries beside it — a face with `GSUB` and `kerx` and no
/// `GPOS` is not kerned by its `kerx`, which would change a face that
/// carries OpenType Layout. The `kerx` reads its attachment points from the
/// face ([`Kerx::with_face`]).
fn aat_tables<'a>(face: &'a Sfnt<'a>, layout: &Layout<'a>) -> Option<AatTables<'a>> {
    if layout.gsub().is_some() || layout.gpos().is_some() {
        return None;
    }
    let morx = face.table(MORX).and_then(Morx::parse);
    let kerx = face
        .table(KERX)
        .and_then(Kerx::parse)
        .map(|kerx| kerx.with_face(face));
    let trak = face.table(TRAK);
    (morx.is_some() || kerx.is_some() || trak.is_some()).then(|| AatTables {
        morx,
        kerx,
        feat: face.table(FEAT).and_then(Feat::parse),
        trak,
    })
}

/// The AAT tables a face's runs go without (`docs/design/shaping.md`, *AAT
/// shaping*, *Precedence*), where the face carries no readable `GSUB` or
/// `GPOS`: for substitution, a `morx` this crate cannot read — a version
/// other than 2 or 3, or a header cut short — or, where it carries no `morx`
/// and no Graphite description, its `mort`, the predecessor table the design
/// names a non-goal; and for kerning, a `kerx` it cannot read — a version
/// other than 2, 3 or 4, or a header cut short. A face carrying either
/// OpenType Layout table shapes through it as it always has, and is named
/// for none of them.
///
/// The manual has a face carrying both tables ignore its `mort` (*The 'mort'
/// table*, *Platform-specific Information*: "If a font has both a 'mort'
/// table and a 'morx' (extended metamorphosis) table, the 'mort' table is
/// ignored"), so such a face is shaped through its `morx` and named for
/// neither; and a `Silf` beside a `mort` is the Graphite description the face
/// is shaped through.
fn aat_not_run(face: &Sfnt<'_>, layout: &Layout<'_>) -> [Option<Tag>; 2] {
    if layout.gsub().is_some() || layout.gpos().is_some() {
        return [None, None];
    }
    let substitution = match face.table(MORX) {
        Some(bytes) => Morx::parse(bytes).is_none().then(|| Tag::new(b"morx")),
        None => {
            (face.table(MORT).is_some() && face.table(SILF).is_none()).then(|| Tag::new(b"mort"))
        }
    };
    let kerning = face
        .table(KERX)
        .is_some_and(|bytes| Kerx::parse(bytes).is_none())
        .then(|| Tag::new(b"kerx"));
    [substitution, kerning]
}

impl<'a> Shaper<'a> {
    /// Reads a face's layout tables, once, for however many runs follow.
    #[must_use]
    pub fn new(face: &'a Sfnt<'a>) -> Self {
        let layout = Layout::parse(face);
        let graphite = graphite_description(face);
        Self {
            face,
            layout,
            language: None,
            limits: None,
            gsub_features: None,
            gpos_features: None,
            settings: &[],
            plans: None,
            graphite,
            aat: if graphite {
                None
            } else {
                aat_tables(face, &layout)
            },
            aat_not_run: if graphite {
                [None, None]
            } else {
                aat_not_run(face, &layout)
            },
            size: None,
            coordinates: None,
        }
    }

    /// The instance the runs are shaped at (`docs/design/shaping.md`,
    /// *Variation-aware shaping*): `coordinates` are 2.14, one an axis in
    /// `fvar`'s order, after `avar` — the `Location` FT-05's
    /// `DesignSpace::location` gives for the instance it draws — and an axis
    /// past the end of the slice is at its default.
    ///
    /// At an instance `GSUB` and `GPOS` resolve their features through the
    /// records their `FeatureVariations` select there, `rvrn`'s alternates
    /// among them; values and anchors move by the deltas their
    /// `VariationIndex` tables name in `GDEF`'s store; and each glyph's
    /// advance is the instance's — `hmtx`'s plus `HVAR`'s delta, or a `glyf`
    /// face's phantom points as `gvar` moves them where it has no `HVAR` —
    /// rounded once, so a run takes the advances of the static instance
    /// FT-05 writes there. A face shaped through its AAT tables is kerned
    /// there by its `kerx` vectors, each default plus its deltas scaled by
    /// `gvar`'s shared tuples, and attached by its glyphs' control points as
    /// `gvar` moves them (`docs/design/shaping.md`, *Variation vectors*). A
    /// shaper given none shapes the face as it stands: values as written,
    /// `hmtx`'s advances, each `kerx` vector's default, and the records the
    /// default instance selects. A face with no `fvar` given coordinates is
    /// read as such a static instance, its layout tables' variation data
    /// applied at them; a face whose `fvar` has no axes, or one the reader
    /// refuses, does not vary at any. What reading the variation data
    /// refuses is named once a run ([`Warning::VariationDataRefused`],
    /// [`Warning::VariationBudgetExceeded`]).
    ///
    /// An upright run stands on the instance's metrics too: each advance
    /// height `vmtx`'s plus `VVAR`'s delta, or the phantom points' where the
    /// face has no `VVAR`; each vertical origin a `glyf` face's third phantom
    /// point, or `VORG`'s plus the delta `VVAR`'s origin map names; and each
    /// half advance width the instance's (`docs/design/shaping.md`, *A
    /// column's metrics*). A Graphite run's are the face's own at any
    /// coordinates.
    #[must_use]
    pub const fn with_coordinates(mut self, coordinates: &'a [i16]) -> Self {
        self.coordinates = Some(coordinates);
        self
    }

    /// The size the runs are set at, in points as a 16.16 integer — `12 <<
    /// 16` for twelve points — so that no float enters the crate.
    ///
    /// A face shaped through its AAT tables is tracked at it by its `trak`
    /// (`docs/design/shaping.md`, *AAT shaping*, *`trak`*): the normal track's
    /// value at the size, in font units, added to every glyph's advance after
    /// `kerx`. A run shaped with no size is not tracked and keeps the advances
    /// the face gives; nothing else a run gives depends on the size.
    #[must_use]
    pub const fn with_size(mut self, size: i32) -> Self {
        self.size = Some(size);
        self
    }

    /// The face's [`Plans`], which this shaper reads its lookup plans and
    /// coverage indexes from, and builds into where one is missing.
    ///
    /// A caller keeps one `Plans` per face beside the face's bytes and makes
    /// every shaper over the face with it, so a plan is resolved and an
    /// index built once however many shapers, runs and feature settings
    /// follow. The output is what the same shaper without it gives, glyph
    /// for glyph and warning for warning: a plan is a pure function of the
    /// table and what is asked of it, and an index passes only positions
    /// where a probe could do nothing.
    #[must_use]
    pub const fn with_plans(mut self, plans: &'a Plans) -> Self {
        self.plans = Some(plans);
        self
    }

    /// Features other than [`DEFAULT_GSUB_FEATURES`] and
    /// [`DEFAULT_GPOS_FEATURES`].
    ///
    /// For a caller that wants a ligature off, a stylistic set on, or — as
    /// `tests/text_rendering.rs` does — **nothing at all**, which is how the
    /// discriminating half of that suite's counts is measured: a case that
    /// produces the same answer with every feature switched off is a case that
    /// proves nothing about the features.
    ///
    /// A caller who says this is taken at their word in one further respect:
    /// the run gets **one stage**, even where its script joins. The staging of
    /// [`JOINING_GSUB_STAGES`] is a default plan, and a caller who has named
    /// their own features has replaced the plan rather than reordered it.
    ///
    /// Over a face shaped through its `morx` chain the two lists are one
    /// request: each chain's flags start at none rather than at its
    /// `defaultFlags`, and each tag named asks for its AAT feature's
    /// on-setting by `docs/design/shaping.md`'s table, so naming nothing runs
    /// no subtable, and a tag no AAT feature answers is named
    /// ([`Warning::FeatureNotInAat`]). Such a face is kerned by its `kerx`
    /// only where `kern` is among the tags named, as a `GPOS` plan runs `kern`
    /// only where it is named.
    #[must_use]
    pub const fn with_features(mut self, gsub: &'a [Tag], gpos: &'a [Tag]) -> Self {
        self.gsub_features = Some(gsub);
        self.gpos_features = Some(gpos);
        self
    }

    /// Features switched on or off **over** whatever plan the run gets:
    /// `css-fonts-4` §6.12's `font-feature-settings`, and §6.4's
    /// `font-kerning: none` as `kern` off.
    ///
    /// # Why this is not [`Shaper::with_features`]
    ///
    /// That one *replaces* the plan, and a replaced plan is one stage: a
    /// joining run that asked for `smcp` would lose the staging of
    /// [`JOINING_GSUB_STAGES`] and with it the forms its letters take. A
    /// setting is a change to the plan: a feature set to `0` is taken out of
    /// every stage it is in and out of the positioning list, and one set to
    /// anything else that the plan does not already apply is added to the
    /// plan's **last** substitution stage and to the positioning list — both,
    /// because a tag says nothing about which table its lookups are in, and a
    /// table that does not declare the feature finds no lookups for it. The
    /// stages keep their number and their order, so a staged plan's
    /// reordering pause still falls where it does.
    ///
    /// Where one tag is set twice the last setting wins, which is §6.12's
    /// rule for a list that repeats a feature. The value is an on or off and
    /// nothing more: an alternate index above one is a parameter this crate's
    /// alternate substitution does not carry (it takes the first, see
    /// `gsub.rs`), so a caller that needs one must refuse it rather than pass
    /// it here.
    ///
    /// # In a column
    ///
    /// Settings apply over a column's plans as over a line's, with two rules
    /// the OpenType feature registry states (`docs/design/shaping.md`,
    /// *Vertical shaping*). [`VRT2`] turned on takes [`VERT`]'s place in an
    /// upright run where the face carries it, the two never applied together;
    /// that is how a caller whose consumer draws every glyph upright — and so
    /// depends on the face for pre-rotated glyphs — asks for the face's own
    /// rotation. And a sideways run takes neither `vert` nor `vrt2`, whatever
    /// the settings, because its consumer turns it and a vertical form would
    /// be turned twice.
    ///
    /// # Over a face shaped through its `morx` chain
    ///
    /// A setting asks the chain for an AAT feature setting
    /// ([`Selection::from_opentype`]): a tag set above 0 its feature's
    /// on-setting, a tag set to 0 a non-exclusive feature's off-setting and
    /// nothing of an exclusive one, the chain's defaults standing where
    /// nothing asks otherwise. `kern` asks nothing of the chain: set to 0 it
    /// turns the face's `kerx` off, `css-fonts-4` §6.4's `font-kerning:
    /// none`, as it takes `kern` out of a `GPOS` plan. A tag no AAT feature
    /// answers is named ([`Warning::FeatureNotInAat`]).
    #[must_use]
    pub const fn with_settings(mut self, settings: &'a [(Tag, u32)]) -> Self {
        self.settings = settings;
        self
    }

    /// The effective setting of one tag, the last one written.
    fn setting(&self, tag: Tag) -> Option<u32> {
        self.settings
            .iter()
            .rev()
            .find(|(t, _)| *t == tag)
            .map(|(_, value)| *value)
    }

    /// The tags [`Shaper::with_settings`] turns on, each once, in the order
    /// they were first written.
    fn turned_on(&self) -> Vec<Tag> {
        let mut on: Vec<Tag> = Vec::new();
        for (tag, _) in self.settings {
            if self.setting(*tag).is_some_and(|value| value > 0) && !on.contains(tag) {
                on.push(*tag);
            }
        }
        on
    }

    /// The plan's substitution stages with the settings applied, and
    /// `excluded` kept out of every stage whatever the settings say.
    fn gsub_plan(&self, stages: Vec<Vec<Tag>>, excluded: &[Tag]) -> Vec<Vec<Tag>> {
        let planned: Vec<Tag> = stages.iter().flatten().copied().collect();
        let mut out: Vec<Vec<Tag>> = stages
            .into_iter()
            .map(|stage| {
                stage
                    .into_iter()
                    .filter(|tag| self.setting(*tag) != Some(0) && !excluded.contains(tag))
                    .collect()
            })
            .collect();
        if let Some(last) = out.last_mut() {
            for tag in self.turned_on() {
                if !planned.contains(&tag) && !excluded.contains(&tag) {
                    last.push(tag);
                }
            }
        }
        out
    }

    /// The substitution stages a run of `plan` takes standing `orientation`,
    /// before the settings: a line's as they are, an upright run's with
    /// [`VERT`] — or [`VRT2`] in its place — in its last stage, a sideways
    /// run's with [`VRTR`]. A caller who named its own features gets those
    /// and no more, in a column as along a line.
    fn oriented_stages(
        &self,
        plan: Plan,
        orientation: Orientation,
        gsub: &LayoutTable<'a>,
        script: Tag,
    ) -> Vec<Vec<Tag>> {
        let mut stages: Vec<Vec<Tag>> = plan
            .gsub_stages(self.gsub_features)
            .iter()
            .map(|stage| stage.to_vec())
            .collect();
        if plan == Plan::AsAsked {
            return stages;
        }
        let added = match orientation {
            Orientation::Horizontal => return stages,
            Orientation::Upright => self.vertical_alternates(gsub, script),
            Orientation::Sideways => VRTR,
        };
        if let Some(last) = stages.last_mut() {
            if !last.contains(&added) {
                last.push(added);
            }
        }
        stages
    }

    /// The features a sideways run never takes, whatever the settings: the
    /// two vertical alternates, since its consumer turns the run and a
    /// vertical form would be turned twice. A caller who named its own
    /// features is taken at its word.
    fn excluded(&self, plan: Plan, orientation: Orientation) -> &'static [Tag] {
        if orientation == Orientation::Sideways && plan != Plan::AsAsked {
            &[VERT, VRT2]
        } else {
            &[]
        }
    }

    /// An upright run's vertical alternates: [`VERT`], or [`VRT2`] in its
    /// place where a setting turns `vrt2` on and the face carries it for the
    /// run's script and language. See [`VRT2`].
    fn vertical_alternates(&self, gsub: &LayoutTable<'a>, script: Tag) -> Tag {
        let asked = self.setting(VRT2).is_some_and(|value| value > 0);
        if asked
            && !gsub
                .lookups_for_masked(script, self.language, &[(VRT2, Buffer::GLOBAL)])
                .is_empty()
        {
            VRT2
        } else {
            VERT
        }
    }

    /// The positioning features with the settings applied: a line's, or
    /// [`VERTICAL_GPOS_FEATURES`] with the registry's interactions for an
    /// upright run, or exactly what a caller named.
    fn gpos_plan(&self, orientation: Orientation, gpos: &LayoutTable<'a>, script: Tag) -> Vec<Tag> {
        let upright = orientation == Orientation::Upright;
        let base = match self.gpos_features {
            Some(asked) => asked,
            None if upright => VERTICAL_GPOS_FEATURES,
            None => DEFAULT_GPOS_FEATURES,
        };
        let mut out: Vec<Tag> = base
            .iter()
            .copied()
            .filter(|tag| self.setting(*tag) != Some(0))
            .collect();
        if upright && self.gpos_features.is_none() {
            self.glyph_heights(&mut out, gpos, script);
        }
        for tag in self.turned_on() {
            if !out.contains(&tag) {
                out.push(tag);
            }
        }
        out
    }

    /// The interactions the OpenType feature registry states among a
    /// column's glyph-height features, applied to an upright run's
    /// positioning list before the settings' own additions.
    ///
    /// - `valt`, `vhal`, `vpal` and `vchw` exclude one another: a caller who
    ///   turns on one of the last three has chosen it, and `valt`, which is
    ///   on only by default, is withdrawn.
    /// - Where `valt` applies — the face carries it for the run's script and
    ///   language — or `vhal` or `vchw` is on, `vkrn` and `vapk` "should be
    ///   disabled for that run": both are withdrawn, and a caller who turns
    ///   either on puts it back, as a setting does anywhere. `vpal` keeps
    ///   them, which the registry allows.
    ///
    /// Not applied: `vkrn` standing off, by default, from the glyphs a face's
    /// `vpal` covers where `vpal` is off and the face has no `vapk` — the
    /// exception `kern` has with `palt`, which a line does not apply either.
    fn glyph_heights(&self, out: &mut Vec<Tag>, gpos: &LayoutTable<'a>, script: Tag) {
        let on = |tag: Tag| self.setting(tag).is_some_and(|value| value > 0);
        if on(VHAL) || on(VPAL) || on(VCHW) {
            out.retain(|tag| *tag != VALT);
        }
        let valt = out.contains(&VALT)
            && !gpos
                .lookups_for_masked(script, self.language, &[(VALT, Buffer::GLOBAL)])
                .is_empty();
        if valt || on(VHAL) || on(VCHW) {
            out.retain(|tag| *tag != VKRN && *tag != VAPK);
        }
    }

    /// The OpenType language system to ask for, such as `TRK ` for Turkish.
    ///
    /// `None` — the default — takes the script's default language system,
    /// which is what a face's own designer wrote for everybody they did not
    /// single out.
    #[must_use]
    pub const fn with_language(mut self, language: Tag) -> Self {
        self.language = Some(language);
        self
    }

    /// Ceilings other than the ones [`Limits::for_glyphs`] would pick.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// The face's layout tables, for a caller that wants to look.
    #[must_use]
    pub const fn layout(&self) -> &Layout<'a> {
        &self.layout
    }

    /// The value each of the face's Graphite features takes for a run this
    /// shaper shapes, and what was ignored on the way; `None` where the face
    /// carries no `Silf` and so is no Graphite description.
    ///
    /// Made, each over the last, from the face's `Feat` defaults, the `Sill`
    /// settings of the language [`Shaper::with_language`] names, every
    /// feature whose id a tag of [`Shaper::with_features`] spells set to 1,
    /// and [`Shaper::with_settings`] (`docs/design/shaping.md`, *Feature
    /// values, from the shaper's settings*). A tag naming no feature the face
    /// declares, and a value the feature does not declare, is ignored and
    /// named. A face with a `Silf` and no `Feat` has no features to value; a
    /// `Feat` or `Sill` that cannot be read is answered without, and says
    /// why. Every run shaped through the face's passes carries these values
    /// on its slots.
    #[must_use]
    pub fn graphite_features(&self) -> Option<(FeatureValues, Vec<Refusal>)> {
        self.face.table(SILF)?;
        let mut refusals: Vec<Refusal> = Vec::new();
        let features = match self.face.table(graphite::FEAT.0).map(Features::parse) {
            Some(Ok(features)) => features,
            Some(Err(refusal)) => return Some((FeatureValues::default(), vec![refusal])),
            None => return Some((FeatureValues::default(), refusals)),
        };
        let languages = match self.face.table(graphite::SILL.0).map(Languages::parse) {
            Some(Ok(languages)) => Some(languages),
            Some(Err(refusal)) => {
                refusals.push(refusal);
                None
            }
            None => None,
        };
        let mut turned_on: Vec<Tag> = Vec::new();
        for tag in self
            .gsub_features
            .unwrap_or(&[])
            .iter()
            .chain(self.gpos_features.unwrap_or(&[]))
        {
            if !turned_on.contains(tag) {
                turned_on.push(*tag);
            }
        }
        let (values, ignored) = FeatureValues::resolve(
            &features,
            languages.as_ref(),
            self.language,
            &turned_on,
            self.settings,
        );
        for refusal in ignored {
            if !refusals.contains(&refusal) {
                refusals.push(refusal);
            }
        }
        Some((values, refusals))
    }

    /// Resolves a paragraph, itemizes it, and shapes every run.
    ///
    /// The whole of steps 1 to 3 of `docs/design/shaping.md`'s pipeline. The
    /// [`Paragraph`] comes back with it because the caller needs it for step 5
    /// — reordering each line after breaking — and rebuilding it there would
    /// resolve the same levels twice.
    #[must_use]
    pub fn shape_text(&self, text: &str, direction: BaseDirection) -> (Paragraph, Vec<ShapedRun>) {
        let paragraph = Paragraph::new(text, direction);
        let runs = itemize(text, &paragraph)
            .iter()
            .map(|run| self.shape(text, run))
            .collect();
        (paragraph, runs)
    }

    /// The same for a vertical paragraph: its runs cut by orientation as
    /// well ([`itemize_vertical`]), each upright run shaped top to bottom and
    /// each sideways one along a line and marked for rotation.
    ///
    /// The [`Paragraph`]'s levels are what a consumer reads a sideways run's
    /// direction from, and nothing here lays the column out: breaking it and
    /// placing a sideways run across it are layout's.
    #[must_use]
    pub fn shape_text_vertical(
        &self,
        text: &str,
        direction: BaseDirection,
    ) -> (Paragraph, Vec<ShapedRun>) {
        let paragraph = Paragraph::new(text, direction);
        let runs = itemize_vertical(text, &paragraph)
            .iter()
            .map(|run| self.shape(text, run))
            .collect();
        (paragraph, runs)
    }

    /// What `glyph` stands on in a column: the advance height and the
    /// vertical origin an upright run gives it before `GPOS` runs.
    ///
    /// The advance is `vmtx`'s, the origin's y the `vmtx` clause's
    /// ([`tinker_pdf_font::Sfnt::vertical_origin`]) and its x half the glyph's
    /// advance width, each at the shaper's instance where it has one
    /// ([`Shaper::with_coordinates`]). Where the face has none of its own the
    /// shaper synthesizes them — one em down, the origin `880/1000` of an em
    /// above the baseline, CSS Writing Modes 3 §5.1.1 requiring a layout
    /// engine to synthesize what a face lacks and leaving the heuristic open —
    /// and says so in [`VerticalMetrics::synthesized`]. A consumer that places
    /// glyphs by metrics of its own subtracts these to keep only what `GPOS`
    /// changed. Each call reads the face's metrics anew — a CFF face's `CFF `
    /// table where it has no `VORG`, an instance's variation data; shaping a
    /// run reads them once, and a caller asking for many glyphs makes one
    /// [`Shaper::column_metrics`] and asks it.
    #[must_use]
    pub fn vertical_metrics(&self, glyph: u16) -> VerticalMetrics {
        self.column_metrics().of(glyph)
    }

    /// [`Shaper::vertical_metrics`] for as many glyphs as a caller asks,
    /// through one view of the face's vertical metrics.
    ///
    /// At an instance the view reads the face's variation data under the
    /// shaper's limits ([`Shaper::with_limits`]), or a run's of as many glyphs
    /// as the face has, each of which it reads once ([`Limits::for_glyphs`]).
    /// It names nothing: what the data refuses, the run whose glyphs are asked
    /// about has named.
    #[must_use]
    pub fn column_metrics(&self) -> ColumnMetrics<'a> {
        let limits = self
            .limits
            .unwrap_or_else(|| Limits::for_glyphs(self.face.glyph_count().map_or(0, usize::from)));
        let axes = self.layout.axes_at(self.coordinates);
        ColumnMetrics {
            columns: Columns::at(self.face, self.coordinates, axes, &limits),
        }
    }

    /// Shapes one run of one script at one level.
    ///
    /// `text` is the whole paragraph and `run.text` the part to shape, so that
    /// [`ShapedGlyph::cluster`] is an offset into the text the caller has
    /// rather than into a substring it would have to add back.
    ///
    /// The run's [`Orientation`] picks the plan and the metrics: a line's
    /// along a line, the upright plan and the face's vertical metrics in a
    /// column, and a line's again for a sideways run, with `vrtr` added and
    /// `vert` and `vrt2` kept out (`docs/design/shaping.md`, *Vertical
    /// shaping*).
    ///
    /// A face carrying no readable `GSUB` or `GPOS` and a `morx` is shaped
    /// through its chain (`docs/design/shaping.md`, *AAT shaping*): the run's
    /// text mapped as typed, the chain run in the run's direction and asked
    /// for what [`Shaper::with_features`] and [`Shaper::with_settings`] say,
    /// the glyphs it deletes removed and the advances filled after it. Such a
    /// face, or one whose AAT table is a `kerx` alone, is kerned by its `kerx`
    /// where `GPOS` would run, unless `kern` is turned off, and then tracked by
    /// its `trak` where the shaper has a size ([`Shaper::with_size`]).
    ///
    /// A face carrying a `Silf` and no `morx` is shaped through its Graphite
    /// passes wherever its OpenType Layout tables declare nothing for the
    /// run's script, every run where it has neither readable
    /// ([`Shaper::takes_graphite`]): the text mapped as typed, the
    /// description's pseudo-glyphs before `cmap`, the features and language
    /// [`Shaper::graphite_features`] values, the passes run in the run's
    /// direction and the slot stream laid out into glyphs with their
    /// clusters, each refusal named once ([`Warning::Graphite`]). An upright
    /// run of such a face is shaped as one of a face with no layout tables.
    /// A face whose only layout table is AAT's and one this crate does not
    /// run — a `mort`, or a `morx` it cannot read — is shaped as though it
    /// carried none, and every run over it says so, once:
    /// [`Warning::TableNotRun`].
    #[must_use]
    pub fn shape(&self, text: &str, run: &Run) -> ShapedRun {
        self.shape_part(text, run, run.text.clone())
    }

    /// Shapes `part`, a byte range of `run`'s text drawn by itself — in a face
    /// that has the letters another lacks, or on a line that ends inside a
    /// word — as [`Shaper::shape`] shapes a run, its letters in the joining
    /// forms they have in the whole of it: a letter at either end of the part
    /// joins to the letter beyond it, "as if the word were still whole"
    /// (`css-text-3` §5.5). Nothing else crosses its ends: no ligature, no
    /// kerning, and no lookup sees what is outside it.
    ///
    /// Letters join within one level's run and not across two (UAX #9), so
    /// what is beyond the part is looked for in the run and no further.
    #[must_use]
    pub fn shape_part(&self, text: &str, run: &Run, part: Range<usize>) -> ShapedRun {
        let start = part.start.max(run.text.start);
        let part = start..part.end.min(run.text.end).max(start);
        let around = [run.text.start..part.start, part.end..run.text.end]
            .map(|range| text.get(range).unwrap_or(""));
        let run = Run {
            text: part,
            ..run.clone()
        };
        if self.takes_graphite(&run) {
            return self.shape_graphite(text, &run);
        }
        self.prepare(text, &run, around, None).finish()
    }

    /// Justifies a shaped run by its face's `JSTF` (`docs/design/shaping.md`,
    /// *The justify call*): `shaped` is the run as [`Shaper::shape`] shaped
    /// `run` of `text`, and `width` the font units it is to gain — positive to
    /// extend it, negative to shrink it. The call takes no more than `width`
    /// and says how much it took and which priority took it ([`Justified`]).
    ///
    /// The run's language system is its script's `JstfScript` — the script
    /// tag its `GSUB` resolves to, or its `GPOS` where the face has no
    /// `GSUB` — and the language [`Shaper::with_language`] names, the
    /// script's default where it names none or one the script has no
    /// record for. Each priority stands alone, as the chapter says ("its
    /// suggestions are not added to the previous levels"): it re-shapes the
    /// run from its text with its modification lists made to the plan
    /// lookup by lookup — its disabled `GSUB` and `GPOS` lookups taken out of
    /// every stage, and its enabled ones the plan runs nowhere added to the
    /// last substitution stage and to positioning, in lookup-list order,
    /// reaching every glyph — and its gain is that run's advance less
    /// `shaped`'s. Its `JstfMax` lookups then run over the re-shaped run
    /// before its attachments are resolved, each value at its full value and
    /// at the run's instance, scaled to the width left where they would
    /// take more (`jstf::scale_to`). A priority whose lookup changes alone
    /// pass `width` is not taken; the first whose changes and `JstfMax`
    /// together meet it ends the search, and with none, the one that took
    /// the most, the earlier on a tie. So a priority is re-shaped at most
    /// once, and at most [`Limits::max_jstf_priorities`] of them a call, the
    /// rest named ([`Warning::JstfPriorityBudgetExceeded`]).
    ///
    /// **Kashida** then takes what the priorities left of a positive width,
    /// in a run that joins (`docs/design/shaping.md`, *Kashida:
    /// opportunities and their ranking*): extender glyphs — the script's
    /// `JSTF` `ExtenderGlyph`s, or the face's tatweel — inserted at the joins
    /// the ranking puts first, one elongation a word and each within an em,
    /// after every glyph of the first letter's cluster, its marks included,
    /// at no join a ligature or a cursive attachment makes. Each takes its
    /// advance at the run's instance and no offset, is marked
    /// [`ShapedGlyph::inserted`] and carries the cluster of the glyph before
    /// it; [`Limits::max_glyphs`] bounds them, the first refused named
    /// ([`Warning::KashidaBudgetExceeded`]).
    ///
    /// **A run shaped through Graphite passes** is justified by its face's
    /// justification levels instead of either (`docs/design/shaping.md`,
    /// *Justification*, *Graphite's levels*): the passes run again with the
    /// width given out over the glyphs its description says can take it, by
    /// their weights and in their steps ([`graphite::justify_run`]), and the
    /// call takes what the run gained by it. A glyph those passes insert is
    /// marked as an extender is. A run whose passes make more of the width
    /// than was asked, or change it the other way, is left as it was.
    ///
    /// The run comes back as it was asked about, taking nothing, where
    /// nothing takes any — a face with no `JSTF`, or none for the run's
    /// script, and no extender, a run that does not join, a Graphite
    /// description no glyph of the run can be justified by — where `width` is
    /// zero, and for a run standing upright in a column.
    #[must_use]
    pub fn justify(&self, text: &str, run: &Run, shaped: &ShapedRun, width: i32) -> Justified {
        self.justify_within(text, run, shaped, width, run.text.clone())
    }

    /// [`Shaper::justify`] for the part of a run that stands for `within`, a
    /// byte range of `text`: the run's own text, where it was shaped with a
    /// context either side that another run draws (`docs/design/shaping.md`,
    /// *The painter, and extracted text*). Only the glyphs whose clusters
    /// fall within it are counted and changed — a priority's gain is their
    /// advance less theirs in `shaped`, a `JstfMax` lookup moves no other,
    /// and kashida joins only two of its letters — so what the call takes is
    /// what that part of the run gains. A range that covers the run is
    /// [`Shaper::justify`].
    #[must_use]
    pub fn justify_within(
        &self,
        text: &str,
        run: &Run,
        shaped: &ShapedRun,
        width: i32,
        within: Range<usize>,
    ) -> Justified {
        if self.takes_graphite(run) {
            return self.justify_graphite(text, run, shaped, width, &within, None);
        }
        let mut warnings: Vec<Warning> = Vec::new();
        let mut best: Option<(i32, usize, ShapedRun)> = None;
        let justifies = width != 0 && run.orientation != Orientation::Upright;
        if let Some(lang) = self.jstf_lang_sys(run).filter(|_| justifies) {
            let mode = if width > 0 {
                Mode::Extension
            } else {
                Mode::Shrinkage
            };
            let limits = self
                .limits
                .unwrap_or_else(|| Limits::for_glyphs(shaped.glyphs().len()));
            let ceiling = usize::try_from(limits.max_jstf_priorities).unwrap_or(usize::MAX);
            if lang.len() > ceiling {
                warnings.push(Warning::JstfPriorityBudgetExceeded);
            }
            let gsub = self.layout.gsub().map_or(0, |table| table.lookups().len());
            let gpos = self.layout.gpos().map_or(0, |table| table.lookups().len());
            let original = shaped.advance_within(&within);
            for index in 0..lang.len().min(ceiling) {
                let Some(priority) = lang.get(index) else {
                    continue;
                };
                let changes = LookupChanges::of(&priority, mode, gsub, gpos);
                let max = priority.max(mode);
                if changes.is_empty() && max.is_none() {
                    continue;
                }
                let pending = self.prepare(text, run, ["", ""], Some(&changes));
                let gain = pending.advance_within(&within).saturating_sub(original);
                if (width > 0 && gain > width) || (width < 0 && gain < width) {
                    continue;
                }
                let left = width.saturating_sub(gain);
                let moved = max
                    .filter(|_| left != 0)
                    .and_then(|max| pending.with_max(&max, index, left, &within, &mut warnings));
                let (buffer, added) = moved.unwrap_or_else(|| (pending.buffer.clone(), 0));
                let taken = gain.saturating_add(added);
                let more = best.as_ref().is_none_or(|(most, _, _)| {
                    i64::from(taken) * i64::from(width.signum())
                        > i64::from(*most) * i64::from(width.signum())
                });
                if more {
                    let justified = pending.finish_with(buffer, pending.warnings.clone());
                    best = Some((taken, index, justified));
                }
                if taken == width {
                    break;
                }
            }
        }
        let (mut justified, mut taken, priority) = match best {
            Some((taken, priority, justified))
                if i64::from(taken) * i64::from(width.signum()) > 0 =>
            {
                (justified, taken, Some(priority))
            }
            _ => (shaped.clone(), 0, None),
        };
        // Kashida takes what is left, in a run that joins, between two of
        // its letters within the range.
        let mut inserted = 0usize;
        let from = run.text.start.max(within.start);
        let own = from..run.text.end.min(within.end).max(from);
        let slice = text.get(own.clone()).unwrap_or("");
        let left = width.saturating_sub(taken);
        if justifies && width > 0 && left > 0 && arabic::joins(slice) {
            let limits = self
                .limits
                .unwrap_or_else(|| Limits::for_glyphs(shaped.glyphs().len()));
            let extenders = self.extenders(run, &limits);
            if !extenders.is_empty() {
                let opportunities =
                    kashida::opportunities(slice, own.start, &justified.glyphs, &justified.joined);
                let filled = kashida::fill(
                    &justified.glyphs,
                    &opportunities,
                    &extenders,
                    i32::from(self.face.units_per_em),
                    left,
                    limits.max_glyphs,
                );
                // A cursive pair's positions, past the glyphs inserted before
                // each: an inserted glyph never stands inside one.
                let shift = |at: u32| {
                    let before = filled
                        .inserted
                        .iter()
                        .enumerate()
                        .take_while(|(n, place)| {
                            usize::try_from(at).is_ok_and(|at| **place <= at + n)
                        })
                        .count();
                    at.saturating_add(u32::try_from(before).unwrap_or(u32::MAX))
                };
                for pair in &mut justified.joined {
                    *pair = (shift(pair.0), shift(pair.1));
                }
                if let Some((glyph, cluster)) = filled.refused {
                    warnings.push(Warning::KashidaBudgetExceeded { glyph, cluster });
                }
                inserted = filled.inserted.len();
                taken = taken.saturating_add(filled.taken);
                justified.glyphs = filled.glyphs;
            }
        }
        justified.warn_all(warnings);
        Justified {
            run: justified,
            taken,
            priority,
            inserted,
        }
    }

    /// The extender glyphs a run's kashida inserts, each with its advance at
    /// the run's instance, the longest first and the lower glyph id on a tie:
    /// the `ExtenderGlyph` table of the run's script's `JstfScript`, where it
    /// lists a glyph with an advance, and otherwise the face's glyph for
    /// U+0640 TATWEEL, which joins on both sides; none for a face with
    /// neither.
    fn extenders(&self, run: &Run, limits: &Limits) -> Vec<(u16, i32)> {
        let (placed, _) = self.layout.at(self.coordinates, limits);
        let mut advances = Advances::at(self.face, placed.coordinates(), placed.axes(), limits);
        let listed: Vec<u16> = self
            .jstf_script(run)
            .and_then(|script| script.extender_glyphs())
            .map(|glyphs| (0..glyphs.len()).filter_map(|at| glyphs.get(at)).collect())
            .unwrap_or_default();
        let mut extenders: Vec<(u16, i32)> = listed
            .into_iter()
            .filter(|glyph| *glyph != 0)
            .map(|glyph| (glyph, advances.of(glyph)))
            .filter(|(_, advance)| *advance > 0)
            .collect();
        if extenders.is_empty() {
            if let Some(tatweel) = self.face.glyph_for_char('\u{0640}').filter(|g| *g != 0) {
                let advance = advances.of(tatweel);
                if advance > 0 {
                    extenders.push((tatweel, advance));
                }
            }
        }
        crate::sort::by_key(&mut extenders, |(glyph, advance)| {
            (core::cmp::Reverse(*advance), *glyph)
        });
        extenders.dedup();
        extenders
    }

    /// The `JSTF` script a run is justified by: the tag the run's `GSUB`
    /// resolves its script to, its `GPOS`'s where the face has no `GSUB`,
    /// and where it has neither, the first of the script's tags the `JSTF`
    /// holds.
    fn jstf_script(&self, run: &Run) -> Option<jstf::JstfScript<'a>> {
        let jstf = self.layout.jstf()?;
        let tag = match self.layout.gsub().or(self.layout.gpos()) {
            Some(table) => self.script_tag(table, run.script),
            None => run
                .script
                .opentype_tags()
                .into_iter()
                .chain([run.script.opentype_tag()])
                .find(|tag| jstf.find(*tag).is_some())
                .unwrap_or(Tag::DEFAULT_SCRIPT),
        };
        jstf.find(tag)
    }

    /// The `JSTF` language system a run is justified by: its script's
    /// ([`Shaper::jstf_script`]), and within it the language
    /// [`Shaper::with_language`] names, or the default.
    fn jstf_lang_sys(&self, run: &Run) -> Option<JstfLangSys<'a>> {
        self.jstf_script(run)?.lang_sys(self.language)
    }

    /// [`Shaper::shape`] up to the end of its positioning lookups, a run
    /// not shaped through Graphite: with `changes`, a `JSTF` priority's, made
    /// to the plan's lookups (`docs/design/shaping.md`, *The justify call*).
    /// The attachments positioning recorded are left for
    /// [`Pending::finish`] to resolve, so a `JstfMax` lookup run in between
    /// moves a base with its marks. `around` is the text either side that the
    /// run's letters join to ([`Shaper::shape_part`]).
    fn prepare(
        &self,
        text: &str,
        run: &Run,
        around: [&str; 2],
        changes: Option<&LookupChanges>,
    ) -> Pending<'a> {
        #[cfg(test)]
        if changes.is_some() {
            crate::jstf::count_reshape();
        }
        let slice = text.get(run.text.clone()).unwrap_or("");
        let mut buffer = Buffer::new();
        buffer.set_direction(run.direction());
        let orientation = run.orientation;

        // Whether this run joins is asked of the text and not of the script;
        // `crate::arabic::joins` says why. A caller that asked for its own
        // feature list is taken at its word and gets one stage, because the
        // staging below is the *default* plan for a joining script and not a
        // property of the script itself.
        let plan = self.plan(slice, orientation, run.script);
        // A face shaped through its AAT chain takes its text as typed: the
        // decomposition, the joining forms and the syllables prepare the
        // OpenType plans, and the face's chain is its whole statement of how
        // its glyphs are formed. A face whose only AAT table is its `kerx`
        // has no chain, and maps its text as a face with no layout tables
        // does.
        let chain = self
            .aat
            .and_then(|aat| aat.morx.map(|morx| (morx, aat.feat)));
        let opentype = chain.is_none();
        let characters = self.characters(slice, run.text.start, opentype && plan.is_brahmic());
        let from = self.map(&characters, &mut buffer);
        if opentype && plan == Plan::Joining {
            self.mark_joining_forms(&characters, &from, around, &mut buffer);
        }
        if opentype && plan.is_brahmic() {
            self.mark_syllables(&characters, &from, &mut buffer, run.script, plan);
        }
        #[cfg(test)]
        {
            crate::trace::note(format!("plan {plan:?}"));
            crate::trace::stage("cmap", &buffer);
        }

        let limits = self
            .limits
            .unwrap_or_else(|| Limits::for_glyphs(buffer.len()));
        let mut warnings = Vec::new();
        // Ruling 3: an AAT table this crate does not run is refused by name,
        // once a run, and the run is shaped without it.
        for table in self.aat_not_run.into_iter().flatten() {
            warnings.push(Warning::TableNotRun { table });
        }
        // The layout placed at the run's position in the face's design space
        // — the default instance's, a run given no coordinates — so every
        // feature resolved from here on goes through the record the face's
        // feature variations select there, and every value positioning moves
        // takes its deltas there (`docs/design/shaping.md`, *Variation-aware
        // shaping*).
        let (layout, placing) = self.layout.at(self.coordinates, &limits);
        warnings.extend(placing);
        let this = Shaper { layout, ..*self };
        // A broken cluster's mark stands on the face's dotted circle, put in
        // before `GSUB` so the face's lookups see a base and its mark; only
        // where the published grammar cut the clusters (`docs/design/
        // shaping.md`, *The cluster grammar*) or the OpenType Indic model's
        // did, and never for a face its AAT chain shapes, which takes its
        // text as typed. See [`Shaper::insert_dotted_circles`].
        let grammar_cut = plan == Plan::Indic
            || plan == Plan::Universal && universal::takes_published_grammar(run.script);
        if opentype && grammar_cut {
            this.insert_dotted_circles(&mut buffer, limits, &mut warnings);
            #[cfg(test)]
            crate::trace::stage("dotted circles", &buffer);
        }
        // `rvrn`, the registry's required variation alternates: a stage of
        // its own before every other `GSUB` stage, and before the OpenType
        // Indic model puts its syllables in place, whose probes then see the
        // alternates; its single substitutions alone, in every plan, and
        // none for a face that does not vary (`docs/design/shaping.md`,
        // *`rvrn`*).
        if opentype && this.layout.is_variable() {
            if let Some(gsub) = this.layout.gsub() {
                let script = this.script_tag(gsub, run.script);
                let lookups = gsub.rvrn_lookups(script, this.language);
                warnings.extend(
                    this.layout
                        .substitute_kind(&mut buffer, &lookups, limits, 1),
                );
                #[cfg(test)]
                crate::trace::stage("rvrn", &buffer);
            }
        }
        // The OpenType Indic model puts each syllable in place before any
        // lookup runs: its reph and base found, each member positioned and
        // offered its positional features. See [`Shaper::place_syllables`].
        if opentype && plan == Plan::Indic {
            this.place_syllables(&mut buffer, run.script, limits);
            #[cfg(test)]
            crate::trace::stage("initial reordering", &buffer);
        }
        if let Some((morx, feat)) = chain {
            this.run_chain(&morx, feat.as_ref(), &mut buffer, &limits, &mut warnings);
        } else if let Some(gsub) = this.layout.gsub() {
            let script = this.script_tag(gsub, run.script);
            #[cfg(test)]
            crate::trace::note(format!("GSUB asked for script {script}"));
            let stages = this.gsub_plan(
                this.oriented_stages(plan, orientation, gsub, script),
                this.excluded(plan, orientation),
            );
            // The lookups the stages before this one ran, which a `JSTF`
            // priority's enabled lookups are not added again after.
            let mut planned: Vec<u16> = Vec::new();
            for (index, stage) in stages.iter().enumerate() {
                // The pair `rphf` was offered has to still be a pair. See
                // [`withdraw_broken_repha_pairs`].
                if plan.rphf_stage() == Some(index) {
                    withdraw_broken_repha_pairs(&mut buffer);
                }
                // And the pair `pref` is offered. See [`withdraw_broken_pref_pairs`].
                if plan == Plan::Indic && index == INDIC_PREF_STAGE {
                    withdraw_broken_pref_pairs(&mut buffer);
                }
                let wanted: Vec<(Tag, u32)> =
                    stage.iter().map(|tag| (*tag, plan.mask(*tag))).collect();
                let lookups = this.lookups_for(gsub, script, wanted, &limits);
                // A `JSTF` priority's changes, lookup by lookup: its disabled
                // lookups out of every stage, and its enabled ones the plan
                // runs nowhere added to the last.
                let changed = changes.map(|changes| {
                    let last = index + 1 == stages.len();
                    changes
                        .gsub
                        .apply(lookups.lookups(), lookups.covered(), last, &planned)
                });
                planned.extend(lookups.lookups().iter().map(|(lookup, _)| *lookup));
                let (run_lookups, covered) = match &changed {
                    Some((changed, covered)) => (changed.as_slice(), covered.as_slice()),
                    None => (lookups.lookups(), lookups.covered()),
                };
                // Each stage confines its rules to a cluster or lets them
                // reach across, as the feature group it runs is applied; see
                // [`Plan::confines`].
                warnings.extend(this.layout.substitute_planned(
                    &mut buffer,
                    run_lookups,
                    covered,
                    limits,
                    plan.confines(index),
                ));
                #[cfg(test)]
                crate::trace::stage(
                    &format!(
                        "GSUB {index}: {}",
                        stage
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join(" ")
                    ),
                    &buffer,
                );
                // Which syllables actually got a reph, asked here and nowhere
                // else because here is the only moment the answer is
                // unambiguous; see [`Buffer::set_repha`] and [`mark_repha`].
                if plan.rphf_stage() == Some(index) {
                    mark_repha(&mut buffer);
                }
                // Which syllables' `pref` made a pre-base reordering form,
                // asked where `mark_repha` asks of `rphf`. See [`mark_pref`].
                if plan == Plan::Indic && index == INDIC_PREF_STAGE {
                    mark_pref(&mut buffer);
                }
                // The Universal Shaping Engine's one reordering pause. It sits
                // where it does because the basic features build the conjuncts
                // and the presentation features expect them already in visual
                // order; see `crate::universal`.
                if plan == Plan::Universal && index == USE_REORDER_AFTER {
                    reorder_syllables(&mut buffer);
                    #[cfg(test)]
                    crate::trace::stage("reorder", &buffer);
                }
                // The OpenType Indic model's final reordering, after the
                // basic shaping forms and before the presentation forms.
                if plan == Plan::Indic && index == INDIC_FINAL_AFTER {
                    reorder_finally(&mut buffer, run.script);
                    #[cfg(test)]
                    crate::trace::stage("final reordering", &buffer);
                }
            }
        }

        // The default-ignorable characters leave here: after the last `GSUB`
        // stage, so that every lookup saw them, and before the advances are
        // filled, so that a face which gives `ZWNJ` an outline and a width
        // cannot spend either. See [`Buffer::set_ignorable`].
        buffer.delete_ignorable();

        // The advances are filled in **after** substitution and not before,
        // and the ordering is the whole of a bug this crate had for an
        // afternoon. A substitution replaces a glyph and leaves its position
        // alone — deliberately, because `GPOS` may already have moved it — so
        // a buffer given `hmtx` widths first carries the width of the glyph
        // that *used to be* there. text-rendering-tests GSUB-2 is what caught
        // it: an Ethiopic numeral whose medial form is 985 units wide kept the
        // 1149 of the isolated form it was substituted from, and every glyph
        // after it in the line was 164 units too far right.
        //
        // Along a line they are the instance's where the run is shaped at
        // one: `HVAR`'s, or the phantom points', as the static instance's
        // `hmtx` carries them (`docs/design/shaping.md`, *A run's advances*).
        if orientation == Orientation::Upright {
            this.stand_upright(&mut buffer, &limits, &mut warnings);
        } else {
            let mut advances = Advances::at(
                this.face,
                this.layout.coordinates(),
                this.layout.axes(),
                &limits,
            );
            for at in 0..buffer.len() {
                let Some(glyph) = buffer.glyph(at).map(|g| g.glyph) else {
                    continue;
                };
                let advance = advances.of(glyph);
                if let Some(slot) = buffer.glyph_mut(at) {
                    slot.x_advance = advance;
                }
            }
            warnings.extend(advances.take_warnings());
        }

        // A column's positioning runs on the buffer's direction: a value
        // record's advance is a height there, and a cursive join and a
        // mark's attachment are resolved down the column (`crate::gpos`'s
        // `adjust` and `join`, `Buffer::propagate_attachments`).
        let mut marks = None;
        if let Some(gpos) = this.layout.gpos() {
            let script = this.script_tag(gpos, run.script);
            let wanted: Vec<(Tag, u32)> = self
                .gpos_plan(orientation, gpos, script)
                .into_iter()
                .map(|tag| (tag, Buffer::GLOBAL))
                .collect();
            let lookups = this.lookups_for(gpos, script, wanted, &limits);
            // A `JSTF` priority's changes to the positioning list, one stage.
            let changed = changes.map(|changes| {
                changes
                    .gpos
                    .apply(lookups.lookups(), lookups.covered(), true, &[])
            });
            let (run_lookups, covered) = match &changed {
                Some((changed, covered)) => (changed.as_slice(), covered.as_slice()),
                None => (lookups.lookups(), lookups.covered()),
            };
            warnings.extend(this.layout.position_unfinished(
                &mut buffer,
                run_lookups,
                covered,
                limits,
            ));
            marks = Some(plan.mark_widths());
        } else {
            // A face shaped through its AAT tables is kerned by its `kerx`,
            // in the positioning stage where `GPOS` would run, unless the
            // caller turned kerning off (`css-fonts-4` §6.4's
            // `font-kerning: none`, `kern` set to 0) — at the run's
            // instance, where its vectors and its attachments' control
            // points vary (`docs/design/shaping.md`, *Variation vectors*).
            // A `gvar` refusal the advances named already is named once.
            if let Some(kerx) = this.aat.and_then(|aat| aat.kerx) {
                if this.kerning_on() {
                    let kerx = kerx.at(this.layout.coordinates(), this.layout.axes());
                    for warning in kerx.run(&mut buffer, &limits) {
                        if !warnings.contains(&warning) {
                            warnings.push(warning);
                        }
                    }
                }
            }
            // Tracked after `kerx`, every glyph alike, before a face with
            // `GDEF` zeroes its marks below as positioning's last act.
            if let Some(size) = this.size {
                this.track(&mut buffer, size, &mut warnings);
            }
            if plan.mark_widths() == MarkWidths::ZeroByGdef {
                // A face with no `GPOS` still has marks in it, and a combining
                // accent drawn with the advance `hmtx` gave it pushes the pen
                // along and takes the word apart. `Layout::position` does this
                // at the end of positioning; without a `GPOS` nothing would.
                //
                // Conditioned for the same reason the `GPOS` branch is: a
                // Brahmic face with no `GPOS` at all would otherwise keep the
                // behaviour this commit is removing, and its syllables would
                // stack.
                this.layout.zero_marks(&mut buffer);
            }
        }

        Pending {
            buffer,
            warnings,
            marks,
            direction: run.direction(),
            orientation,
            units_per_em: self.face.units_per_em,
            text: run.text.clone(),
            layout: this.layout,
            limits,
        }
    }

    /// Whether [`Shaper::shape`] takes `run` through the face's Graphite passes
    /// (`docs/design/shaping.md`, *Graphite design*, *Precedence*): the face
    /// is a Graphite description, the run is not upright — "Vertical scripts
    /// are currently not supported" — and neither its `GSUB` nor its `GPOS`
    /// declares the run's script or `DFLT`, so no feature of either could
    /// name a lookup for it. A run whose script either declares takes the
    /// OpenType path, as it always has.
    #[must_use]
    pub fn takes_graphite(&self, run: &Run) -> bool {
        self.graphite
            && run.orientation != Orientation::Upright
            && ![self.layout.gsub(), self.layout.gpos()]
                .into_iter()
                .flatten()
                .any(|table| declares(table, run.script))
    }

    /// `run` as the face's Graphite passes are given it: its text mapped as
    /// typed through `cmap`, its script's tags, and the feature values
    /// [`Shaper::graphite_features`] gives, with what those refused.
    fn graphite_run(&self, text: &str, run: &Run) -> GraphiteRun {
        let slice = text.get(run.text.clone()).unwrap_or("");
        let characters = self.characters(slice, run.text.start, false);
        let mut buffer = Buffer::new();
        let from = self.map(&characters, &mut buffer);
        let mapped: Vec<(u16, char, u32)> = buffer
            .glyphs()
            .iter()
            .zip(&from)
            .map(|(glyph, at)| {
                let character = characters.get(*at).map_or('\u{FFFD}', |(c, _)| *c);
                (glyph.glyph, character, glyph.cluster)
            })
            .collect();
        let limits = self
            .limits
            .unwrap_or_else(|| Limits::for_glyphs(mapped.len()));
        let (values, refusals) = self.graphite_features().unwrap_or_default();
        GraphiteRun {
            scripts: graphite_scripts(run),
            mapped,
            values,
            right_to_left: run.direction() == Direction::RightToLeft,
            limits,
            refusals,
        }
    }

    /// Shapes `run` through the face's Graphite passes: [`graphite::shape_run`]
    /// takes the run through the description for its script, and every
    /// refusal on the way is named once, as [`Warning::Graphite`].
    fn shape_graphite(&self, text: &str, run: &Run) -> ShapedRun {
        let asked = self.graphite_run(text, run);
        let (glyphs, refused) = graphite::shape_run(self.face, &asked.request());
        let mut shaped = ShapedRun {
            glyphs,
            direction: run.direction(),
            orientation: run.orientation,
            units_per_em: self.face.units_per_em,
            text: run.text.clone(),
            warnings: Vec::new(),
            joined: Vec::new(),
        };
        shaped.warn_all(asked.warnings(refused));
        shaped
    }

    /// [`Shaper::justify_within`] for a run shaped through Graphite passes:
    /// the run the passes make of it with `width` given out
    /// ([`graphite::justify_run`]) at the level of `rank`, or the first that
    /// takes it, where that is wider or narrower as asked and by no more than
    /// `width`, and the run as it was where it is not. What the call refused
    /// is among the run's warnings either way.
    fn justify_graphite(
        &self,
        text: &str,
        run: &Run,
        shaped: &ShapedRun,
        width: i32,
        within: &Range<usize>,
        rank: Option<u8>,
    ) -> Justified {
        let mut out = Justified {
            run: shaped.clone(),
            taken: 0,
            priority: None,
            inserted: 0,
        };
        if width == 0 {
            return out;
        }
        let asked = self.graphite_run(text, run);
        let asked_for = asked.request();
        let (glyphs, refused) = graphite::justify_run(self.face, &asked_for, width, within, rank);
        if let Some(glyphs) = glyphs {
            let mut justified = shaped.clone();
            justified.glyphs = glyphs;
            let taken = i64::from(justified.advance_within(within))
                - i64::from(shaped.advance_within(within));
            let as_asked = taken.signum() == i64::from(width.signum())
                && taken.abs() <= i64::from(width).abs();
            if as_asked {
                out.taken = i32::try_from(taken).unwrap_or(0);
                out.inserted = justified.glyphs.iter().filter(|g| g.inserted).count();
                out.run = justified;
            }
        }
        out.run.warn_all(asked.warnings(refused));
        out
    }

    /// [`Shaper::justify_within`] at one of the levels the run's face states,
    /// that of `rank` ([`graphite::Stretch::rank`]), and at no other: how a
    /// run of a line that several runs share is justified, at the level the
    /// line is ([`graphite::share_line`]). A run of any other kind, or of a
    /// face that states no such level, comes back as it was asked about.
    #[must_use]
    pub fn justify_at(
        &self,
        text: &str,
        run: &Run,
        shaped: &ShapedRun,
        width: i32,
        within: Range<usize>,
        rank: u8,
    ) -> Justified {
        // No width is asked of a run no level is stated for.
        let states = self.states_justification(run);
        let width = if states { width } else { 0 };
        self.justify_graphite(text, run, shaped, width, &within, Some(rank))
    }

    /// Whether `run` is one whose face states how a line of it is justified:
    /// it is shaped through Graphite passes ([`Shaper::takes_graphite`]), and
    /// the description it takes has a justification level. Such a run is
    /// asked for its part of a justified line's width whether or not it
    /// joins, since a level may say of any glyph, a space included, that it
    /// can be widened.
    #[must_use]
    pub fn states_justification(&self, run: &Run) -> bool {
        let limits = self.limits.unwrap_or_default();
        self.takes_graphite(run)
            && graphite::states_levels(self.face, &graphite_scripts(run), &limits)
    }

    /// What the glyphs of the part of `run` that stands for `within` can take
    /// of a line that is widened, as the levels of the run's face state it
    /// ([`Shaper::states_justification`]): what a line of several such runs is
    /// shared over ([`graphite::share_line`]) before each is justified by its
    /// part ([`Shaper::justify_at`]). Nothing for a run of any other kind.
    #[must_use]
    pub fn stretches(
        &self,
        text: &str,
        run: &Run,
        within: &Range<usize>,
    ) -> Vec<graphite::Stretch> {
        if !self.states_justification(run) {
            return Vec::new();
        }
        let asked = self.graphite_run(text, run);
        graphite::stretches_run(self.face, &asked.request(), within)
    }

    /// Runs the face's `morx` chain over `buffer` (`docs/design/shaping.md`,
    /// *AAT shaping*): in the buffer's direction, asked for what
    /// [`Shaper::with_features`] and [`Shaper::with_settings`] say
    /// ([`Selection::from_opentype`], the face's `feat` saying which features
    /// are exclusive), the glyphs it deletes gone from the run when it
    /// returns. What the chain and the selection refused is added to
    /// `warnings`.
    fn run_chain(
        &self,
        morx: &Morx<'a>,
        feat: Option<&Feat<'a>>,
        buffer: &mut Buffer,
        limits: &Limits,
        warnings: &mut Vec<Warning>,
    ) {
        let named = self.named_features();
        let (selection, refused) = Selection::from_opentype(named.as_deref(), self.settings, feat);
        warnings.extend(refused);
        warnings.extend(morx.run(buffer, &selection, limits));
    }

    /// Tracks `buffer` by the face's `trak` at `size` (`docs/design/shaping.md`,
    /// *AAT shaping*, *`trak`*): the normal track's value for horizontal text,
    /// in font units, added to every glyph's advance along a line, "The same
    /// adjustment is applied to all glyphs in the font". A face with no
    /// `trak`, no horizontal data or no normal track is not tracked. In an
    /// upright run, which horizontal tracking is not for, a `trak` holding
    /// vertical data is refused by name ([`Warning::VerticalTrackingNotRun`]);
    /// and a `trak` this crate cannot read is named
    /// ([`Warning::TableNotRun`]), the run not tracked.
    fn track(&self, buffer: &mut Buffer, size: i32, warnings: &mut Vec<Warning>) {
        let Some(bytes) = self.aat.and_then(|aat| aat.trak) else {
            return;
        };
        let unreadable = Warning::TableNotRun {
            table: Tag::new(b"trak"),
        };
        let Some(trak) = Trak::parse(bytes) else {
            warnings.push(unreadable);
            return;
        };
        if buffer.direction().is_vertical() {
            if trak.has_vertical() {
                warnings.push(Warning::VerticalTrackingNotRun);
            }
            return;
        }
        match trak.normal(size) {
            Ok(Some(value)) => {
                for at in 0..buffer.len() {
                    if let Some(glyph) = buffer.glyph_mut(at) {
                        glyph.x_advance = glyph.x_advance.saturating_add(value);
                    }
                }
            }
            Ok(None) => {}
            Err(_) => warnings.push(unreadable),
        }
    }

    /// Whether a face shaped through its AAT tables is kerned by its `kerx`:
    /// unless [`Shaper::with_settings`] sets `kern` to 0 — `css-fonts-4`
    /// §6.4's `font-kerning: none` — or a caller who named its own features
    /// with [`Shaper::with_features`] named no `kern`, a setting above 0
    /// turning it back on.
    fn kerning_on(&self) -> bool {
        match self.setting(KERN) {
            Some(value) => value > 0,
            None => self
                .named_features()
                .is_none_or(|named| named.contains(&KERN)),
        }
    }

    /// The tags [`Shaper::with_features`] named — both of its lists, each tag
    /// once, in the order named — or `None` where it was not called: a tag
    /// says nothing about which table its feature is in, and on the AAT path
    /// there are no two tables to tell apart.
    fn named_features(&self) -> Option<Vec<Tag>> {
        let gsub = self.gsub_features?;
        let mut named: Vec<Tag> = Vec::new();
        for tag in gsub.iter().chain(self.gpos_features.unwrap_or(&[])) {
            if !named.contains(tag) {
                named.push(*tag);
            }
        }
        Some(named)
    }

    /// Gives every glyph of an upright run its vertical metrics: the pen
    /// moves down by the advance height, and the offsets put the glyph's
    /// vertical origin at the pen (`docs/design/shaping.md`, *The
    /// convention*); at an instance the instance's, and what reading its
    /// variation data refused named (*A column's metrics*). A run any glyph of
    /// which took synthesized metrics says so, once.
    fn stand_upright(&self, buffer: &mut Buffer, limits: &Limits, warnings: &mut Vec<Warning>) {
        let mut columns = Columns::at(
            self.face,
            self.layout.coordinates(),
            self.layout.axes(),
            limits,
        );
        let mut synthesized = false;
        for at in 0..buffer.len() {
            let Some(glyph) = buffer.glyph(at).map(|g| g.glyph) else {
                continue;
            };
            let metrics = columns.of(glyph);
            synthesized |= metrics.synthesized;
            if let Some(slot) = buffer.glyph_mut(at) {
                slot.x_advance = 0;
                slot.y_advance = metrics.advance.saturating_neg();
                slot.x_offset = metrics.origin_x.saturating_neg();
                slot.y_offset = metrics.origin_y.saturating_neg();
            }
        }
        warnings.extend(columns.take_warnings());
        if synthesized {
            warnings.push(Warning::VerticalMetricsSynthesized);
        }
    }

    /// The lookups one stage of `table` runs for `wanted`, and their coverage
    /// indexes: from the face's [`Plans`] where the caller keeps one, and
    /// resolved for this run alone, with no index, where it does not.
    fn lookups_for(
        &self,
        table: &LayoutTable<'a>,
        script: Tag,
        wanted: Vec<(Tag, u32)>,
        limits: &Limits,
    ) -> Lookups {
        match self.plans {
            Some(plans) => {
                plans.lookups(&self.layout, table, script, self.language, wanted, limits)
            }
            None => Lookups::Fresh(table.lookups_for_masked(script, self.language, &wanted)),
        }
    }

    /// Which plan this run gets. See [`Plan`].
    ///
    /// A run of one of the nine scripts the OpenType Indic specifications
    /// define gets [`Plan::Indic`] where its face declares the script under
    /// either of its registry tags ([`Shaper::declares`]), whatever joiners
    /// its text holds: no letter of the nine joins, and a `ZWJ` in one of
    /// them asks for a conjunct form and not for a cursive one.
    ///
    /// An upright run never joins: CSS Writing Modes 3 §5.1.1 shapes a
    /// cursive script set upright in its isolated forms, so its text takes
    /// the default plan, or the Universal Shaping Engine's where it holds a
    /// Brahmic character.
    fn plan(&self, text: &str, orientation: Orientation, script: Script) -> Plan {
        if self.gsub_features.is_some() {
            return Plan::AsAsked;
        }
        if indic::takes(script) && self.declares(script) {
            return Plan::Indic;
        }
        if orientation != Orientation::Upright && arabic::joins(text) {
            return Plan::Joining;
        }
        if text.chars().any(universal::is_brahmic) {
            return Plan::Universal;
        }
        Plan::Default
    }

    /// Whether the face declares `script` under one of its OpenType tags in
    /// its `GSUB` or its `GPOS`: for the nine Indic scripts the version-2 tag
    /// or the original one, `knd2` or `knda` (`docs/design/shaping.md`, *The
    /// second cluster model*). A face declaring neither shapes under `DFLT`
    /// as before.
    fn declares(&self, script: Script) -> bool {
        let tags = script.opentype_tags();
        [self.layout.gsub(), self.layout.gpos()]
            .into_iter()
            .flatten()
            .any(|table| {
                let scripts = table.scripts();
                tags.iter().any(|tag| scripts.find(*tag).is_some())
            })
    }

    /// Numbers each glyph with the Brahmic cluster its character belongs to,
    /// and records what the cluster model calls it.
    ///
    /// Both are read off the **character**, here, before any lookup has run —
    /// and both then travel on the glyph. The category has to, because by the
    /// time [`reorder_syllables`] runs there may be no character left to ask:
    /// a conjunct is one glyph standing for three, and asking the text how
    /// many glyphs a syllable ought to have is what made milestone 5 skip the
    /// clusters it most needed to reorder.
    ///
    /// Which clusters there are is the plan's and the run script's question:
    /// the OpenType Indic model's syllables for [`Plan::Indic`]
    /// ([`indic::syllables`]), the published grammar's for a script the
    /// Universal Shaping Engine lists, milestone 5's for the rest
    /// ([`universal::clusters`]). Each glyph carries its cluster's type with
    /// its number, which is what [`Shaper::insert_dotted_circles`] reads.
    fn mark_syllables(
        &self,
        characters: &[(char, u32)],
        from: &[usize],
        buffer: &mut Buffer,
        script: Script,
        plan: Plan,
    ) {
        let letters: Vec<char> = characters.iter().map(|(c, _)| *c).collect();
        let clusters: Vec<(u16, universal::ClusterType)> = if plan == Plan::Indic {
            indic::syllables(&letters)
                .into_iter()
                .map(|(number, kind)| (number, kind.cluster_type()))
                .collect()
        } else {
            universal::clusters(&letters, script)
        };
        let syllables: Vec<u16> = clusters.iter().map(|(number, _)| *number).collect();
        let categories: Vec<universal::Category> =
            letters.iter().map(|c| universal::category(*c)).collect();
        // The OpenType Indic model offers `rphf` where it finds a reph, at
        // [`Shaper::place_syllables`]; the Universal Shaping Engine's offer is
        // made here, from the text.
        let rphf = if plan == Plan::Indic {
            vec![false; letters.len()]
        } else {
            repha_positions(&syllables, &categories)
        };
        // Where each syllable starts, which is where whether it starts a word
        // is read: Bengali's `init` reaches a pre-base matra there.
        let mut opens = vec![false; letters.len()];
        if plan == Plan::Indic {
            let mut first = 0usize;
            for at in 0..letters.len() {
                if at == 0 || syllables.get(at) != syllables.get(at - 1) {
                    first = at;
                }
                if let Some(slot) = opens.get_mut(at) {
                    *slot = indic::starts_word(&letters, first);
                }
            }
        }
        for (at, index) in from.iter().enumerate() {
            if let Some((syllable, kind)) = clusters.get(*index) {
                buffer.set_syllable(at, *syllable);
                buffer.set_cluster_type(at, *kind);
            }
            if let Some(category) = categories.get(*index) {
                buffer.set_category(at, *category);
            }
            if rphf.get(*index) == Some(&true) {
                buffer.set_mask(at, Buffer::GLOBAL | MASK_RPHF);
            }
            if plan == Plan::Indic {
                if let (Some(c), Some(opens)) = (letters.get(*index), opens.get(*index)) {
                    buffer.set_indic(at, indic::Place::of(*c, *opens));
                }
            }
        }
    }

    /// Stands each broken cluster's mark on the face's dotted circle:
    /// *Defective clusters* and *Handling invalid combining marks*, a mark
    /// with no base "positioned on a dotted circle" (`docs/design/shaping.md`,
    /// *Dotted circles*).
    ///
    /// The face's U+25CC glyph goes in front of the first glyph of each
    /// cluster the published grammar calls broken, as that cluster's base and
    /// before `GSUB`, so the face's lookups see a base and its mark as they
    /// would for a typed U+25CC, and the reordering pause puts a pre-base
    /// vowel in front of it. It carries the mark's cluster offset, its
    /// syllable and the cluster model's category for U+25CC, and is
    /// [`ShapedGlyph::inserted`], so the text a consumer rebuilds for the
    /// cluster is the text typed. A face that does not map U+25CC gets none,
    /// and the mark is drawn as it stands.
    ///
    /// Each circle is spent from [`Limits::max_glyphs`], the ceiling `GSUB`'s
    /// own growth is spent from, so a text of nothing but marks cannot grow a
    /// run past it: once the buffer has reached the ceiling the run's later
    /// broken clusters take none, and [`Warning::GlyphBudgetExceeded`] says
    /// so under `GSUB`, whose buffer it is.
    fn insert_dotted_circles(
        &self,
        buffer: &mut Buffer,
        limits: Limits,
        warnings: &mut Vec<Warning>,
    ) {
        let Some(circle) = self
            .face
            .glyph_for_char(DOTTED_CIRCLE)
            .filter(|glyph| *glyph != 0)
        else {
            return;
        };
        let mut room = limits.max_glyphs.saturating_sub(buffer.len());
        let mut before = Vec::new();
        for at in 0..buffer.len() {
            let props = buffer.props(at);
            let starts = props.cluster_type == universal::ClusterType::Broken
                && at
                    .checked_sub(1)
                    .is_none_or(|previous| buffer.props(previous).syllable != props.syllable);
            if !starts {
                continue;
            }
            if room == 0 {
                warnings.push(Warning::GlyphBudgetExceeded { table: Table::Gsub });
                break;
            }
            room -= 1;
            before.push(at);
        }
        buffer.insert_before(&before, circle, universal::category(DOTTED_CIRCLE));
    }

    /// The OpenType Indic model's *Reorder characters*, steps 1 to 3, over
    /// every syllable of `buffer` ([`indic::initial`]): each glyph given its
    /// position and the mask of each positional feature it is offered —
    /// [`MASK_RPHF`] at a reph, [`MASK_HALF`] before the base, [`MASK_BLWF`]
    /// and [`MASK_PSTF`] at the halant and consonant pairs after it,
    /// [`MASK_PREF`] at a pre-base reordering one, [`MASK_INIT`] at a Bengali
    /// pre-base matra opening a word — and the syllable put in order, its
    /// clusters merged where anything moved ([`Buffer::reorder`]). A typed
    /// dot reph is the syllable's reph from the start ([`Buffer::set_repha`]).
    ///
    /// Whether a consonant takes a form is the face's answer,
    /// [`Layout::would_substitute`] over the consonant and its halant with
    /// the form's feature and `locl` under the run's script tag and the
    /// shaper's language, each answer asked once a run and bounded by the
    /// run's `limits` (ruling 1). A face that declares only the original
    /// script tag, `knda` and not `knd2`, is asked of the consonant and then
    /// the halant for every form, and its pairs after the base are put in that
    /// order. A broken syllable's dotted circle is its base.
    fn place_syllables(&self, buffer: &mut Buffer, script: Script, limits: Limits) {
        for at in 0..buffer.len() {
            if buffer.glyph(at).is_some_and(|glyph| glyph.inserted) {
                buffer.set_indic(at, indic::Place::of(DOTTED_CIRCLE, false));
            }
        }
        let tag = self.layout.gsub().map(|gsub| self.script_tag(gsub, script));
        let old_model = tag.is_some() && script.opentype_tags().get(1) == tag.as_ref();
        let mut known: BTreeMap<(indic::Form, u16, u16), bool> = BTreeMap::new();
        let mut forms = |form: indic::Form, consonant: u16, halant: u16| -> bool {
            let Some(tag) = tag else {
                return false;
            };
            if let Some(answer) = known.get(&(form, consonant, halant)) {
                return *answer;
            }
            let pair = if old_model || form.consonant_first() {
                [consonant, halant]
            } else {
                [halant, consonant]
            };
            let answer = self.layout.would_substitute(
                tag,
                self.language,
                &[Tag::new(b"locl"), form.feature()],
                &pair,
                limits,
            );
            known.insert((form, consonant, halant), answer);
            answer
        };
        for range in buffer.syllable_ranges() {
            let members: Vec<(indic::Place, u16)> = range
                .clone()
                .map(|at| (buffer.props_indic(at), buffer.glyph_id(at).unwrap_or(0)))
                .collect();
            let placed = indic::initial(&members, script, old_model, &mut forms);
            for (offset, at) in range.clone().enumerate() {
                let Some((mut place, _)) = members.get(offset).copied() else {
                    continue;
                };
                place.position = placed.positions.get(offset).copied().unwrap_or_default();
                buffer.set_indic(at, place);
                let offer = placed.offered.get(offset).copied().unwrap_or_default();
                let mut mask = Buffer::GLOBAL;
                for (offered, bit) in [
                    (offer.reph, MASK_RPHF),
                    (offer.half, MASK_HALF),
                    (offer.below, MASK_BLWF),
                    (offer.post, MASK_PSTF),
                    (offer.pref, MASK_PREF),
                    (offer.initial, MASK_INIT),
                ] {
                    if offered {
                        mask |= bit;
                    }
                }
                buffer.set_mask(at, mask);
            }
            if placed.typed_reph {
                buffer.set_repha(range.start, true);
            }
            if placed.order.iter().enumerate().any(|(n, at)| n != *at) {
                buffer.reorder(range, &placed.order);
            }
        }
    }

    /// Puts each glyph in the joining form its character is in.
    ///
    /// The forms are computed over the **text**, before `cmap`, because that
    /// is where the property lives; the mask then travels with the glyph
    /// through every substitution.
    fn mark_joining_forms(
        &self,
        characters: &[(char, u32)],
        from: &[usize],
        [before, after]: [&str; 2],
        buffer: &mut Buffer,
    ) {
        let letters: String = characters.iter().map(|(c, _)| *c).collect();
        let forms = arabic::forms(before, &letters, after);
        for (at, index) in from.iter().enumerate() {
            if let Some(form) = forms.get(*index) {
                buffer.set_mask(at, Buffer::GLOBAL | form_mask(*form));
            }
        }
    }

    /// The OpenType script tag to ask this table for.
    ///
    /// The first of [`Script::opentype_tags`] the face actually declares, then
    /// the registry's default rule, then `DFLT`. Asked per table because a
    /// face may declare a script in `GSUB` and not in `GPOS`, and because the
    /// two are consulted separately anyway.
    ///
    /// This is where the version-2 Indic tags earn their place: a face that
    /// declares `knd2` is asked for `knd2`, and a face that declares only
    /// `knda` is asked for `knda`, without either being told about the other.
    fn script_tag(&self, table: &crate::LayoutTable<'a>, script: Script) -> Tag {
        let scripts = table.scripts();
        for tag in script.opentype_tags() {
            if scripts.find(tag).is_some() {
                return tag;
            }
        }
        let default = script.opentype_tag();
        if scripts.find(default).is_some() {
            return default;
        }
        Tag::DEFAULT_SCRIPT
    }

    /// `cmap`: text to glyph indices, with the cluster each one came from.
    ///
    /// # Variation selectors, and the one `cmap` subtable this crate reads
    /// itself
    ///
    /// `tinker_pdf_font::Sfnt::glyph_for_char` reads `cmap` formats 0, 4, 6
    /// and 12, which is every format a *renderer* needs: a PDF names glyphs by
    /// code and a variation sequence never reaches it. A **shaper** is where a
    /// variation selector is consumed — it selects a glyph and then vanishes,
    /// exactly like a joining form does — so format 14, the Unicode Variation
    /// Sequences subtable, is read here.
    ///
    /// That is the one place this crate parses a `cmap` subtable rather than
    /// asking the font crate, and the boundary is deliberate: the base
    /// mapping stays `Sfnt`'s, so there is still one reader of formats 0, 4, 6
    /// and 12 in this workspace.
    ///
    /// A selector the face has nothing to say about is **dropped**, not mapped
    /// to `.notdef`: `VS1`–`VS256` are `Default_Ignorable_Code_Point` and a
    /// reader that drew a box for one would put a box in the middle of a Han
    /// sentence.
    ///
    /// # Every other default-ignorable character
    ///
    /// Is pushed like anything else and marked for deletion at the end of
    /// `GSUB` ([`unicode::default_ignorable`], `DerivedCoreProperties.txt`'s
    /// `Default_Ignorable_Code_Point`): the two joiners, the soft hyphen, the
    /// word joiner, the bidirectional marks and formatting characters, the
    /// grapheme joiner, the Mongolian free variation selectors and the rest.
    /// Each has to be *in* the buffer for the whole of substitution — blocking
    /// a ligature is the whole of what a joiner is for, and a face's lookups
    /// may read any of them — and none may reach the caller, whatever glyph or
    /// advance a face gives it; see [`Buffer::set_ignorable`].
    fn map(&self, characters: &[(char, u32)], buffer: &mut Buffer) -> Vec<usize> {
        let uvs = variation_subtable(self.face);
        let mut from = Vec::with_capacity(characters.len());
        let mut at = 0usize;
        while let Some((c, cluster)) = characters.get(at).copied() {
            at += 1;
            if is_variation_selector(c) {
                // A selector with no base before it selects nothing. It is
                // still ignorable, so it is dropped rather than drawn.
                continue;
            }
            let selector = characters
                .get(at)
                .map(|(next, _)| *next)
                .filter(|next| is_variation_selector(*next));
            let mut glyph = None;
            if let Some(selector) = selector {
                at += 1;
                glyph = uvs.and_then(|data| variation_glyph(data, c, selector, self.face));
            }
            let glyph = glyph.or_else(|| self.face.glyph_for_char(c)).unwrap_or(0);
            buffer.push(glyph, cluster);
            // A default-ignorable character is pushed like anything else and
            // marked for deletion at the end of `GSUB`; see "Every other
            // default-ignorable character" above.
            if unicode::default_ignorable(c) {
                buffer.set_ignorable(buffer.len().saturating_sub(1), true);
            }
            from.push(at - 1 - usize::from(selector.is_some()));
        }
        from
    }

    /// The characters this run is shaped from, each with the cluster it stands
    /// for.
    ///
    /// Ordinarily this is just the run's own characters and their byte
    /// offsets. For a Brahmic run it is those characters **canonically
    /// decomposed**, which is the one preprocessing step the cluster model
    /// cannot do without, and then **canonically ordered**.
    ///
    /// # Why decomposition is a shaping step and not a nicety
    ///
    /// `U+1B40 BALINESE VOWEL SIGN TALING TEDUNG` is
    /// `Indic_Positional_Category` `Left_And_Right`: it is drawn on **both**
    /// sides of its consonant. As one character it has one position and one
    /// class, and `crate::universal::category` can only call the whole of it
    /// a pre-base vowel, its right half included. Its canonical decomposition
    /// — `U+1B3E` (`Left`) and `U+1B35` (`Right`) — is two characters with two
    /// positions, and the reordering pause can then move the first and leave
    /// the second: USE's *Split vowel handling*.
    ///
    /// Every part keeps the **whole** character's cluster, so a decomposition
    /// invents no offsets the caller's text does not have and `/ToUnicode`
    /// still rebuilds the original.
    ///
    /// # Canonical order, after decomposition
    ///
    /// The decomposed characters' marks are then put in canonical order
    /// ([`unicode::canonical_order`]): each run of characters whose
    /// `Canonical_Combining_Class` is not 0 sorted by class, stably, the
    /// Unicode Standard's §3.11 Canonical Ordering Algorithm. So two texts
    /// canonically equivalent — a Tai Tham class-230 mark typed before
    /// `SAKOT`, class 9, and the same two typed the other way round — reach
    /// the cluster model as one sequence, and a run the ordering changes
    /// takes its smallest cluster, as a reordered syllable does. With the
    /// decomposition before it, that is NFD, wherever the face draws every
    /// part (`docs/rulings.md`, ruling 23, H-145).
    ///
    /// # Two limits, each deliberate
    ///
    /// - Both are applied only in a run the cluster model shapes — one
    ///   holding a character of a script of its own that Unicode gives an
    ///   `Indic_Syllabic_Category` (`crate::universal::is_brahmic`), so not
    ///   for a digit or a hyphen in it. A Latin run's precomposed accents
    ///   are left alone: nothing here needs their halves, and decomposing them
    ///   would change every Latin run's glyphs for no fixture's benefit.
    /// - Decomposition is applied only when the face has a glyph for
    ///   **every** part. Decomposing into a `.notdef` would replace a
    ///   drawable character with an undrawable one, which is worse than not
    ///   decomposing.
    ///
    /// # Hangul, whatever the plan
    ///
    /// A precomposed Hangul syllable the face has no glyph for, whose
    /// conjoining jamo it has every glyph for, is those jamo, by the Unicode
    /// Standard's arithmetic ([`unicode::hangul_decomposition`]), each with
    /// the syllable's cluster, in every run whatever its plan: a face that
    /// draws a syllable from its jamo has nothing else to draw it with, and a
    /// face that covers the syllable keeps it whole.
    fn characters(&self, text: &str, base: usize, decompose: bool) -> Vec<(char, u32)> {
        let drawn = |c: char| self.face.glyph_for_char(c).is_some_and(|g| g != 0);
        let mut out = Vec::with_capacity(text.len());
        for (at, c) in text.char_indices() {
            let cluster = u32::try_from(base.saturating_add(at)).unwrap_or(u32::MAX);
            if let Some((lead, vowel, trail)) = unicode::hangul_decomposition(c) {
                if !drawn(c) && drawn(lead) && drawn(vowel) && trail.is_none_or(drawn) {
                    out.extend(
                        [lead, vowel]
                            .into_iter()
                            .chain(trail)
                            .map(|jamo| (jamo, cluster)),
                    );
                    continue;
                }
            }
            let parts = decompose
                .then(|| unicode::canonical_decomposition(c))
                .flatten()
                .filter(|parts| {
                    parts
                        .iter()
                        .all(|part| self.face.glyph_for_char(*part).is_some_and(|g| g != 0))
                });
            match parts {
                Some(parts) => out.extend(parts.iter().map(|part| (*part, cluster))),
                None => out.push((c, cluster)),
            }
        }
        if decompose {
            unicode::canonical_order(&mut out);
        }
        out
    }
}

/// Which plan a run gets.
///
/// The family is chosen from the **text** — whether it joins, whether it holds
/// a Brahmic character — for the reason `crate::arabic::joins` gives: the
/// properties cannot fall out of date the way a list of scripts would. The two
/// Brahmic models are chosen **with a list**, and that reverses this crate's
/// earlier rule that no plan is ever chosen from a transcribed list of
/// scripts (`docs/design/shaping.md`, *Two decisions this reverses*). The
/// Universal Shaping Engine cuts the published grammar's clusters for the
/// scripts its table of registered tags names (`crate::universal`), and
/// [`Plan::Indic`] takes the nine scripts the OpenType Indic specifications
/// define, where the face declares the script (`crate::indic`). Each list is
/// the specification's own, transcribed with its source beside it, because
/// the corpus shows no property separating the two engines: a Kannada matra
/// and a Tai Tham one are both `Vowel_Dependent` and `Right`, and want the
/// opposite order.
///
/// A run can satisfy both family tests — Arabic-script text with a Brahmic
/// character in it does — and joining wins, because the joining forms are
/// what a reader of that run would notice first and because no fixture in the
/// corpus mixes them. That precedence is a choice and is recorded as one. An
/// Indic run is the exception: it is one of the nine scripts, none of whose
/// letters joins, and only a joiner in it could pass the joining test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    /// One stage, [`DEFAULT_GSUB_FEATURES`]: Latin, Greek, Han, Hebrew.
    Default,
    /// [`JOINING_GSUB_STAGES`], and a form per glyph.
    Joining,
    /// [`USE_GSUB_STAGES`], syllables, and one reordering pause.
    Universal,
    /// The OpenType Indic model: its syllables ([`indic::syllables`]), each
    /// put in place before `GSUB` ([`indic::initial`]),
    /// [`INDIC_GSUB_STAGES`] with the positional features masked, and final
    /// reordering after the basic shaping forms ([`indic::final_order`]).
    Indic,
    /// A caller who named their own features, taken at their word.
    AsAsked,
}

impl Plan {
    /// Whether this plan cuts syllables: the Universal Shaping Engine's and
    /// the OpenType Indic model's.
    const fn is_brahmic(self) -> bool {
        matches!(self, Plan::Universal | Plan::Indic)
    }

    /// The stage `rphf` runs in, where the plan has one.
    const fn rphf_stage(self) -> Option<usize> {
        match self {
            Plan::Universal => Some(USE_RPHF_STAGE),
            Plan::Indic => Some(INDIC_RPHF_STAGE),
            Plan::Default | Plan::Joining | Plan::AsAsked => None,
        }
    }

    /// The mask a feature is requested under in this plan: [`feature_mask`]'s,
    /// and for the OpenType Indic model the positional features each at the
    /// positions [`Shaper::place_syllables`] offered it — `half`, `blwf`,
    /// `pstf` and `pref` reach only those glyphs, where every other plan
    /// requests them over the whole run.
    const fn mask(self, tag: Tag) -> u32 {
        match (self, tag.0) {
            (Plan::Indic, t) if t == Tag::new(b"half").0 => MASK_HALF,
            (Plan::Indic, t) if t == Tag::new(b"blwf").0 => MASK_BLWF,
            (Plan::Indic, t) if t == Tag::new(b"pstf").0 => MASK_PSTF,
            (Plan::Indic, t) if t == Tag::new(b"pref").0 => MASK_PREF,
            _ => feature_mask(tag),
        }
    }

    /// Whether this plan zeroes the advance of a glyph `GDEF` calls a mark.
    ///
    /// The two families want opposite answers and the corpus is what says so.
    ///
    /// A **joining** script's marks are drawn on top of the letter they belong
    /// to, and a face that gives one a real `hmtx` advance would push the pen
    /// along and take the word apart -- so those are zeroed. Every `GDEF` mark
    /// in `TestShapeAran` and in the three `TestGPOS` faces has an advance of
    /// zero already, which is the same statement made by the faces.
    ///
    /// A **Brahmic** script's are not marks in that sense. Thirteen of
    /// `NotoSansKannada`'s fourteen `GDEF` marks are *spacing* matras with real
    /// advances -- U+0CC2 UU is 1526 units at 2048 per em -- and
    /// text-rendering-tests SHKNDA-3's expected positions are exactly the
    /// cumulative `hmtx` sum with those advances intact. Zeroing them stacked
    /// every glyph of a syllable at one x.
    ///
    /// # What this is not conditioned on, and why
    ///
    /// `General_Category` is the obvious refinement -- zero `Mn`, keep `Mc` --
    /// and it is **wrong**. U+0CBF (advance 669) and U+0CC6 (712) are `Mn`, and
    /// the corpus counts their advances. It was tried and refuted before this
    /// was written.
    ///
    /// Nor on a list of scripts: the plan is already chosen from the text (see
    /// [`Plan`]), so conditioning on the plan inherits that and adds no list.
    const fn mark_widths(self) -> MarkWidths {
        match self {
            // 14.7's own answer for a caller who named their own features: the
            // default, because a caller asking for `liga` on Latin is not
            // asking about matras.
            Plan::Default | Plan::Joining | Plan::AsAsked => MarkWidths::ZeroByGdef,
            Plan::Universal | Plan::Indic => MarkWidths::AsSupplied,
        }
    }

    /// Whether stage `index` of this plan keeps a rule's input inside the
    /// cluster it starts in.
    ///
    /// The Universal plan answers per stage, from [`USE_STAGE_CONFINED`]: the
    /// groups the Universal Shaping Engine applies "one cluster at a time" are
    /// confined, and its standard typographic presentation group, applied
    /// "all together to the entire run", is not. A stage past the table's
    /// end is not confined, which no plan reaches. The OpenType Indic model
    /// confines every stage to its syllable, as its specifications shape one
    /// syllable at a time. Every other plan sets no clusters, so its answer
    /// restricts nothing either way; it is the buffer's own, as a caller of
    /// [`Layout::substitute_masked`] has it.
    fn confines(self, index: usize) -> bool {
        match self {
            Plan::Universal => USE_STAGE_CONFINED.get(index).copied().unwrap_or(false),
            // "All shaping operations are done on a syllable-by-syllable
            // basis", and "transformations ... do not cross syllable
            // boundaries": every stage, the presentation forms included.
            Plan::Indic => true,
            Plan::Default | Plan::Joining | Plan::AsAsked => true,
        }
    }

    /// The stages this plan runs, in order.
    fn gsub_stages(self, asked: Option<&[Tag]>) -> Vec<&[Tag]> {
        match self {
            Plan::AsAsked => vec![asked.unwrap_or(DEFAULT_GSUB_FEATURES)],
            Plan::Default => vec![DEFAULT_GSUB_FEATURES],
            Plan::Joining => JOINING_GSUB_STAGES.to_vec(),
            Plan::Universal => USE_GSUB_STAGES.to_vec(),
            Plan::Indic => INDIC_GSUB_STAGES.to_vec(),
        }
    }
}

/// The `GSUB` features a Brahmic run turns on, in stages.
///
/// The Universal Shaping Engine's own order. Each entry is a stage for the
/// same reason [`JOINING_GSUB_STAGES`]'s are: the face's `blwf` lookup is
/// written expecting `rphf` to have finished, and merging them would apply
/// whichever the compiler happened to lay out first.
///
/// # The four groups
///
/// 1. **Normalisation.** `locl`, `ccmp`, `nukt`, `akhn` — get the cluster into
///    the shape the rest of the plan expects.
/// 2. **Reordering group.** `rphf` then `pref`, each its own stage because
///    each records something the next depends on.
/// 3. **Orthographic unit shaping.** The seven that build the conjuncts:
///    `rkrf`, `abvf`, `blwf`, `half`, `pstf`, `vatu`, `cjct`. The reordering
///    pause is **after** this group, at [`USE_REORDER_AFTER`].
/// 4. **Presentation.** `abvs`, `blws`, `haln`, `pres`, `psts`, applied to a
///    cluster that is by then in the order it will be drawn in.
///
/// The topographical group — `isol`, `init`, `medi`, `fina` — is deliberately
/// **absent**. USE applies them to scripts that join, and the four masks this
/// crate has are set by `crate::arabic::forms`, which a Brahmic run does not
/// run; requesting them unmasked would apply a joining form to every glyph of
/// every syllable. No face in the vendored corpus declares them for a Brahmic
/// script, so nothing here is lost that a fixture could see, and the omission
/// is named in `docs/features/fonts.md` rather than left to be discovered.
///
/// The default features are the last two stages rather than the first, so
/// that a Brahmic face's `liga` and `calt` see the cluster after it has been
/// built: [`DEFAULT_GSUB_FEATURES`] split in two, `locl` and `ccmp`, which the
/// specification applies one cluster at a time, and then the four it applies
/// to the whole run, so that each stage is confined or not as a whole
/// ([`USE_STAGE_CONFINED`]).
pub const USE_GSUB_STAGES: &[&[Tag]] = &[
    &[
        Tag::new(b"locl"),
        Tag::new(b"ccmp"),
        Tag::new(b"nukt"),
        Tag::new(b"akhn"),
    ],
    &[Tag::new(b"rphf")],
    &[Tag::new(b"pref")],
    &[
        Tag::new(b"rkrf"),
        Tag::new(b"abvf"),
        Tag::new(b"blwf"),
        Tag::new(b"half"),
        Tag::new(b"pstf"),
        Tag::new(b"vatu"),
        Tag::new(b"cjct"),
    ],
    &[
        Tag::new(b"abvs"),
        Tag::new(b"blws"),
        Tag::new(b"haln"),
        Tag::new(b"pres"),
        Tag::new(b"psts"),
    ],
    &[Tag::new(b"locl"), Tag::new(b"ccmp")],
    &[
        Tag::new(b"rlig"),
        Tag::new(b"liga"),
        Tag::new(b"clig"),
        Tag::new(b"calt"),
    ],
];

/// Whether each of [`USE_GSUB_STAGES`] keeps a rule's input inside its
/// cluster, by the feature group it runs (`docs/design/shaping.md`, *What a
/// cluster confines*): *OpenType feature application I*'s default glyph
/// pre-processing, reordering and orthographic unit groups are applied "one
/// cluster at a time", and *II*'s standard typographic presentation group
/// "all together to the entire run".
const USE_STAGE_CONFINED: [bool; 7] = [true, true, true, true, false, true, false];

// One flag per stage, or a stage would be confined by another's answer.
const _: () = assert!(USE_STAGE_CONFINED.len() == USE_GSUB_STAGES.len());

/// The `GSUB` features a run of the OpenType Indic model turns on, in stages:
/// the specifications' *Shape glyph sequences*.
///
/// `locl`, with `ccmp`, which the feature registry applies by default to
/// every script; then each of the *basic shaping forms* "applied one at a
/// time to the cluster or a relevant portion of the cluster", in the order
/// every one of the nine documents gives the ones it lists — `nukt`, `akhn`,
/// `rphf`, `rkrf` (Devanagari's and Gujarati's), `pref`, `blwf`, `half`,
/// `pstf`, `vatu` (Devanagari's, Bengali's, Gujarati's and Gurmukhi's) and
/// `cjct` — each its own stage; final reordering after them, at
/// [`INDIC_FINAL_AFTER`]; then the *presentation forms* "applied to the entire
/// cluster simultaneously", Bengali's `init` first, with `calt`; and the
/// registry's default ligatures last. A face declares the features its
/// script uses, and a feature it does not declare names no lookup.
///
/// `rphf`, `half`, `blwf`, `pstf`, `pref` and `init` are requested under the
/// masks [`Plan::mask`] gives them, so each reaches the positions
/// [`Shaper::place_syllables`] offered it; the rest reach every glyph of the
/// syllable. Every stage is confined to its syllable ([`Plan::confines`]).
pub const INDIC_GSUB_STAGES: &[&[Tag]] = &[
    &[Tag::new(b"locl"), Tag::new(b"ccmp")],
    &[Tag::new(b"nukt")],
    &[Tag::new(b"akhn")],
    &[Tag::new(b"rphf")],
    &[Tag::new(b"rkrf")],
    &[Tag::new(b"pref")],
    &[Tag::new(b"blwf")],
    &[Tag::new(b"half")],
    &[Tag::new(b"pstf")],
    &[Tag::new(b"vatu")],
    &[Tag::new(b"cjct")],
    &[
        Tag::new(b"init"),
        Tag::new(b"pres"),
        Tag::new(b"abvs"),
        Tag::new(b"blws"),
        Tag::new(b"psts"),
        Tag::new(b"haln"),
        Tag::new(b"calt"),
    ],
    &[Tag::new(b"rlig"), Tag::new(b"liga"), Tag::new(b"clig")],
];

/// Which stage of [`INDIC_GSUB_STAGES`] is `rphf`'s.
const INDIC_RPHF_STAGE: usize = 3;

/// Which stage of [`INDIC_GSUB_STAGES`] is `pref`'s.
const INDIC_PREF_STAGE: usize = 5;

/// Which stage of [`INDIC_GSUB_STAGES`] final reordering follows: `cjct`'s,
/// the last of the basic shaping forms.
const INDIC_FINAL_AFTER: usize = 10;

/// Moves every pre-base glyph of every syllable in front of its base.
///
/// # The permutation is over glyphs, and that is the whole of the fix
///
/// This was computed over the **characters** of each syllable and applied to
/// the *glyphs* carrying that syllable's number, which is the same thing only
/// while substitution has not changed how many glyphs a character stands for.
/// Where it had — a conjunct built out of three characters, a decomposition
/// that made two glyphs out of one — the two lengths differed and the syllable
/// was **left alone**, so a face that forms its conjuncts before the
/// reordering pause got no reordering in exactly the clusters where it
/// mattered. text-rendering-tests SHKNDA-2 is where that cost the most.
///
/// The categories now travel on the glyphs ([`Buffer::set_category`]), so
/// there is no length to disagree about: whatever `GSUB` did to the syllable,
/// every glyph in it still says what the cluster model calls it, and a
/// ligature says what its first component did.
fn reorder_syllables(buffer: &mut Buffer) {
    for range in buffer.syllable_ranges() {
        let of_syllable: Vec<universal::Category> = range
            .clone()
            .filter_map(|at| buffer.props_category(at))
            .collect();
        if of_syllable.len() != range.len() {
            continue;
        }
        if let Some(order) = universal::reorder(&of_syllable) {
            buffer.reorder(range.clone(), &order);
        }
        // And then the reph, which is a different move for a different reason
        // and is therefore not `universal::reorder`'s: that function answers
        // the cluster model's question about categories, and this one is about
        // what a face's `rphf` did. See [`move_repha`].
        move_repha(buffer, range);
    }
}

/// Which stage of [`USE_GSUB_STAGES`] the reordering pause follows.
///
/// Index 3, the orthographic-unit-shaping group. Before it a pre-base vowel is
/// still where it was typed, which is what the conjunct-forming lookups are
/// written against; after it the cluster is in the order it will be drawn in,
/// which is what the presentation lookups are written against.
const USE_REORDER_AFTER: usize = 3;

/// Which stage of [`USE_GSUB_STAGES`] is `rphf`'s.
///
/// Index 1, its own stage, and [`the_stage_indices_name_the_stages_they_mean`]
/// is what stops this and [`USE_REORDER_AFTER`] drifting off the array they
/// index.
const USE_RPHF_STAGE: usize = 1;

/// U+25CC DOTTED CIRCLE, which a broken cluster's mark stands on: the base
/// *Handling invalid combining marks* puts under a mark with none of its own
/// (`Shaper::insert_dotted_circles`).
const DOTTED_CIRCLE: char = '\u{25CC}';

/// Where `rphf` may fire, as a flag per character.
///
/// # A repha is a consonant that has a base to sit on
///
/// `rphf` rewrites a syllable-initial `RA` and its halant into a reph — the
/// mark drawn above the syllable — and the *whole* of what makes it a reph
/// rather than a dead consonant is that there is something after it for the
/// syllable to be about. A word-final `RA` + halant is not a reph; it is a
/// consonant with its vowel killed, and the face's `haln` lookup is what draws
/// it.
///
/// This crate asked the face for `rphf` over every syllable, so
/// text-rendering-tests `SHKNDA-2/7` — `ಜಾ಼ಕಿರ್`, which ends U+0CB0 U+0CCD —
/// got the reph gid94 where the fixture wants the halant form gid193.
///
/// So the condition is stated here and carried as a mask: the first two
/// characters of the syllable are a base and a halant, and a base follows them
/// **inside the same syllable**. Both of the two are marked, because a
/// feature's mask is checked against every glyph of a rule's *input* and
/// `rphf` is a ligature over the pair; see [`crate::apply`]'s `Skipper::mask`.
///
/// # What this is not
///
/// It does not say which consonant `RA` is, and it must not: that is the
/// face's own `rphf` coverage table, which is the only place in the system
/// that knows what a face means by a repha. This narrows *where* the lookup is
/// offered a position, never *which* glyph it accepts. A face whose `rphf`
/// covers nothing loses nothing.
fn repha_positions(syllables: &[u16], categories: &[universal::Category]) -> Vec<bool> {
    let mut out = vec![false; syllables.len()];
    let mut at = 0usize;
    while at < syllables.len() {
        let syllable = syllables.get(at).copied().unwrap_or(0);
        let mut end = at;
        while syllables.get(end) == Some(&syllable) {
            end = end.saturating_add(1);
        }
        let after = at.saturating_add(2);
        let role = |at: usize| categories.get(at).map(|category| category.role());
        if syllable != 0
            && role(at) == Some(universal::Role::Base)
            && role(at.saturating_add(1)) == Some(universal::Role::Halant)
            && categories.get(after..end).is_some_and(|rest| {
                rest.iter()
                    .any(|category| category.role() == universal::Role::Base)
            })
        {
            for flag in out.get_mut(at..after).unwrap_or_default() {
                *flag = true;
            }
        }
        at = end.max(at.saturating_add(1));
    }
    out
}

/// Takes [`MASK_RPHF`] back from a syllable whose pair is no longer a pair.
///
/// # The normalisation stage can eat the halant, and this is what it costs
///
/// [`repha_positions`] marks two *characters*, and by the time `rphf` runs the
/// stage before it has had a turn at them. `akhn` is the one that matters:
/// KA + VIRAMA + SSA is the classic akhand ligature and every Indic face has
/// it, and the one glyph it produces keeps KA's props — including the bit.
///
/// The syllable then looks exactly like a reph that has already formed: one
/// glyph carrying the bit followed by one that does not. text-rendering-tests
/// `SHKNDA-3/31` is where that showed: `ಕ್ಷಿ` became gid282 with the bit still
/// on it, [`mark_repha`] called it a reph, and moving it to the end of the
/// syllable stopped `ಕ್ಷ` and its `I` ligating into gid285.
///
/// So the bit is withdrawn from any syllable whose first *two* glyphs do not
/// both still carry it, immediately before the stage that would use it. That
/// makes both readings of the bit exact: `rphf` is offered only a pair that is
/// still two glyphs, and one glyph carrying the bit afterwards means the
/// lookup fired.
fn withdraw_broken_repha_pairs(buffer: &mut Buffer) {
    for range in buffer.syllable_ranges() {
        let second = range.start.saturating_add(1);
        let intact = second < range.end
            && buffer.props_mask(range.start) & MASK_RPHF != 0
            && buffer.props_mask(second) & MASK_RPHF != 0;
        if intact {
            continue;
        }
        for at in range {
            let mask = buffer.props_mask(at) & !MASK_RPHF;
            buffer.set_mask(at, mask);
        }
    }
}

/// Records, per syllable, whether `rphf` actually produced a reph.
///
/// # The question the mask cannot answer on its own
///
/// [`repha_positions`] says where the lookup was *offered* a position. Whether
/// it took one is the face's answer, and the buffer is where it is written:
/// the pair went in as two glyphs both carrying [`MASK_RPHF`], and a reph
/// comes out as **one** glyph carrying it with the halant gone.
///
/// So the test is exactly that — the syllable's first glyph carries the bit
/// and its second does not — and it is asked immediately after the `rphf`
/// stage, at [`USE_RPHF_STAGE`], because that is the only moment it is
/// unambiguous. `half` in the stage after next forms the same shape out of the
/// same two characters and is not a reph; asking at the reordering pause would
/// call it one.
fn mark_repha(buffer: &mut Buffer) {
    for range in buffer.syllable_ranges() {
        let first = range.start;
        let second = first.saturating_add(1);
        let fired = buffer.props_mask(first) & MASK_RPHF != 0
            && second < range.end
            && buffer.props_mask(second) & MASK_RPHF == 0;
        if fired {
            buffer.set_repha(first, true);
        }
    }
}

/// Takes [`MASK_PREF`] back from a syllable whose pre-base reordering pair is
/// no longer a pair: a stage before `pref` — `akhn`, `rkrf` — ligated its
/// halant or its consonant into something else. As
/// [`withdraw_broken_repha_pairs`] does for `rphf`, so that one glyph carrying
/// the bit after the stage means `pref` fired.
fn withdraw_broken_pref_pairs(buffer: &mut Buffer) {
    for range in buffer.syllable_ranges() {
        let offered: Vec<usize> = range
            .clone()
            .filter(|at| buffer.props_mask(*at) & MASK_PREF != 0)
            .collect();
        let intact = offered.len() == 2
            && offered
                .first()
                .zip(offered.last())
                .is_some_and(|(first, last)| last.saturating_sub(*first) == 1);
        if intact || offered.is_empty() {
            continue;
        }
        for at in offered {
            let mask = buffer.props_mask(at) & !MASK_PREF;
            buffer.set_mask(at, mask);
        }
    }
}

/// Records, per syllable, the glyph `pref` made, which final reordering moves:
/// the pair went in as two glyphs carrying [`MASK_PREF`], and *Only reorder a
/// glyph produced by substitution during application of the 'pref' feature*
/// is one glyph carrying it after the stage.
fn mark_pref(buffer: &mut Buffer) {
    for range in buffer.syllable_ranges() {
        let mut offered = range
            .clone()
            .filter(|at| buffer.props_mask(*at) & MASK_PREF != 0);
        if let (Some(at), None) = (offered.next(), offered.next()) {
            let mut place = buffer.props_indic(at);
            place.pref = true;
            buffer.set_indic(at, place);
        }
    }
}

/// The OpenType Indic model's final reordering of every syllable of
/// `buffer` ([`indic::final_order`]): its pre-base matras, its reph and its
/// pre-base reordering form moved where the specification puts them, read
/// off the place initial reordering gave each glyph, whether `rphf` made it a
/// reph ([`mark_repha`]) and whether a basic form made it a ligature. A
/// syllable anything moves in has its clusters merged ([`Buffer::reorder`]).
fn reorder_finally(buffer: &mut Buffer, script: Script) {
    for range in buffer.syllable_ranges() {
        let glyphs: Vec<indic::Settled> = range
            .clone()
            .map(|at| {
                let props = buffer.props(at);
                indic::Settled {
                    place: props.indic,
                    repha: props.repha,
                    ligature: props.num_comps > 1,
                }
            })
            .collect();
        let order = indic::final_order(&glyphs, script);
        if order.iter().enumerate().any(|(n, at)| n != *at) {
            buffer.reorder(range, &order);
        }
    }
}

/// Moves a reph to the end of its syllable: the Universal Shaping Engine's
/// plan, whose specification gives the reph no other place. The OpenType
/// Indic model puts its reph where its script's class does
/// ([`reorder_finally`]).
///
/// # One case says this, and it says it exactly
///
/// text-rendering-tests `SHKNDA-2/12` is `ಮಾರ್ಚ್` — `MA AA RA VIRAMA CHA
/// VIRAMA` — and its second syllable reaches the reordering pause as gid94
/// (the reph `rphf` just made), gid25 (`CHA`) and gid70 (the virama). The
/// fixture expects gid172 then gid94: the reph **last**, and `haln` in the
/// stage after the pause is what turns the remaining `CHA` and virama into
/// gid172. Moving the reph to the end is what puts those two next to each
/// other for it.
///
/// # What the Universal Shaping Engine says, and what the Indic model does
///
/// *Glyph reordering* moves a reph "to the end of the syllable" where it is
/// not a pre-base one, and that is this. `SHKNDA-2/12`, the one case in
/// either vendored corpus with a reph in it, is Kannada and shaped by the
/// OpenType Indic model, whose script class for RA, `After Postscript`, puts
/// the reph at the same end there: `indic::final_order` reads the class, the
/// matras and signs after the main consonant, and the forms the face made.
fn move_repha(buffer: &mut Buffer, range: Range<usize>) {
    let Some(at) = range.clone().find(|at| buffer.props_repha(*at)) else {
        return;
    };
    if at.saturating_add(1) >= range.end {
        return;
    }
    let mut order: Vec<usize> = (0..range.len()).collect();
    let lifted = order.remove(at.saturating_sub(range.start));
    order.push(lifted);
    buffer.reorder(range, &order);
}

/// The mask bit of each joining form.
///
/// Bit 0 is [`Buffer::GLOBAL`] and is on every glyph, so these start at bit 1.
/// Four bits and no more: a glyph is in exactly one of the four forms, or in
/// none.
const MASK_ISOL: u32 = 1 << 1;
/// See [`MASK_ISOL`].
const MASK_FINA: u32 = 1 << 2;
/// See [`MASK_ISOL`].
const MASK_MEDI: u32 = 1 << 3;
/// See [`MASK_ISOL`].
const MASK_INIT: u32 = 1 << 4;

/// The mask bit of a position `half` is offered: the OpenType Indic model's
/// consonants before the base. See [`Shaper::place_syllables`].
///
/// Bits 6 to 9 are the Indic model's alone, and [`Plan::mask`] requests the
/// four features under them only in a run of that plan, so no other run's
/// glyphs are kept from them.
const MASK_HALF: u32 = 1 << 6;
/// The mask bit of a position `blwf` is offered: a halant and consonant pair
/// after the base.
const MASK_BLWF: u32 = 1 << 7;
/// The mask bit of a position `pstf` is offered: the same pairs.
const MASK_PSTF: u32 = 1 << 8;
/// The mask bit of a position `pref` is offered: a pre-base reordering
/// consonant and its halant.
const MASK_PREF: u32 = 1 << 9;

/// The mask bit of a position `rphf` is offered. See [`repha_positions`].
///
/// Bit 5, and it cannot collide with the four above: a run gets **one** plan,
/// [`Plan::Joining`] is the only one that sets a form bit and [`Plan::Universal`]
/// is the only one that sets this, so no glyph in any run carries bits from
/// both sets.
const MASK_RPHF: u32 = 1 << 5;

/// The mask a glyph in this form carries.
const fn form_mask(form: arabic::Form) -> u32 {
    match form {
        arabic::Form::Isolated => MASK_ISOL,
        arabic::Form::Final => MASK_FINA,
        arabic::Form::Medial => MASK_MEDI,
        arabic::Form::Initial => MASK_INIT,
        arabic::Form::None => 0,
    }
}

/// The mask a feature is requested under.
///
/// The four joining features are restricted to the glyphs in their form;
/// everything else is global. The match is on the tag rather than on a flag
/// beside it in [`JOINING_GSUB_STAGES`], so that a caller who names `fina` in
/// [`Shaper::with_features`] gets the same restriction the default plan would
/// have given it — one answer to "what does `fina` mean", not two.
const fn feature_mask(tag: Tag) -> u32 {
    match tag.0 {
        t if t == Tag::new(b"isol").0 => MASK_ISOL,
        t if t == Tag::new(b"fina").0 => MASK_FINA,
        t if t == Tag::new(b"medi").0 => MASK_MEDI,
        t if t == Tag::new(b"init").0 => MASK_INIT,
        // And the same restriction for `rphf`, for the same reason and by the
        // same route: the face's lookup covers every `RA` in the font and the
        // *position* is what says whether one is a repha. See
        // [`repha_positions`].
        t if t == Tag::new(b"rphf").0 => MASK_RPHF,
        _ => Buffer::GLOBAL,
    }
}

/// UAX #24 itemization: runs of one script at one embedding level.
///
/// # What the rule is
///
/// `Common` and `Inherited` characters have no script of their own — a space,
/// a full stop, a combining accent — so they take the script of what they
/// follow, and, at the start of the text, of what they precede. A run of
/// nothing else stays `Common`, which resolves to an OpenType tag no face
/// declares and therefore to `DFLT`, which is the right answer for a line of
/// mathematical symbols.
///
/// # What it is not
///
/// UAX #24's full algorithm uses `Script_Extensions` — the set of scripts a
/// character is used in, which is a different and larger property than
/// `Script` — and resolves paired brackets to a common script. Neither is
/// vendored here. The consequence is a run boundary in the wrong place for a
/// character several scripts share, such as U+0964 DEVANAGARI DANDA between
/// Devanagari and Bengali; every script that reaches is scheduled for
/// milestone 5, and none of this milestone's fixtures contains one.
///
/// Every run is [`Orientation::Horizontal`]: this is a line's itemization.
/// A column's is [`itemize_vertical`].
#[must_use]
pub fn itemize(text: &str, paragraph: &Paragraph) -> Vec<Run> {
    cut(text, paragraph, &[])
}

/// A vertical paragraph's itemization: runs of one script at one embedding
/// level, standing one way in the column.
///
/// The scripts and levels are [`itemize`]'s, and each run is cut a third way,
/// by orientation: a character stands [`Orientation::Upright`] where its UAX
/// #50 `Vertical_Orientation` is `U`, `Tu` or `Tr`, and
/// [`Orientation::Sideways`] where it is `R` — CSS Writing Modes 3 §5.1.2's
/// rule for mixed orientation (see
/// [`crate::unicode::VerticalOrientation::is_upright`] for `Tr`).
///
/// # A grapheme cluster stands as one
///
/// UAX #50 §3.2.1 orients a cluster as a whole: as its first character
/// stands, or upright where it holds an enclosing mark — a Latin letter in a
/// combining circle is a symbol set upright, whatever the letter alone would
/// be. The cluster is read from what this crate vendors: a character
/// continues the one before it when its `General_Category` is a mark (`Mn`,
/// `Mc`, `Me`) or its `Script` is `Inherited`, which takes in `ZWJ`, `ZWNJ`
/// and the variation selectors. That is a base and the marks after it; the
/// rest of UAX #29 is not computed, and `docs/features/fonts.md` names what
/// that leaves out. A mark that opens the text has nothing to continue, and
/// stands as its own value says.
#[must_use]
pub fn itemize_vertical(text: &str, paragraph: &Paragraph) -> Vec<Run> {
    cut(text, paragraph, &column_orientations(text))
}

/// How each character of a vertical paragraph stands, by its grapheme
/// cluster. See [`itemize_vertical`].
fn column_orientations(text: &str) -> Vec<Orientation> {
    let mut out: Vec<Orientation> = Vec::with_capacity(text.len());
    let mut cluster = 0usize;
    for c in text.chars() {
        let mark = unicode::mark_category(c);
        let continues =
            !out.is_empty() && (mark.is_some() || unicode::script(c) == Script::Inherited);
        if continues {
            let first = out.get(cluster).copied().unwrap_or(Orientation::Sideways);
            out.push(first);
        } else {
            cluster = out.len();
            out.push(if unicode::vertical_orientation(c).is_upright() {
                Orientation::Upright
            } else {
                Orientation::Sideways
            });
        }
        if mark == Some(unicode::MarkCategory::Me) {
            for slot in out.get_mut(cluster..).unwrap_or_default() {
                *slot = Orientation::Upright;
            }
        }
    }
    out
}

/// Runs of one script, one level and one orientation; `orientations`, one
/// per character, empty for a line, whose runs are all horizontal.
fn cut(text: &str, paragraph: &Paragraph, orientations: &[Orientation]) -> Vec<Run> {
    let mut scripts: Vec<(usize, Script)> = Vec::new();
    for (at, c) in text.char_indices() {
        scripts.push((at, unicode::script(c)));
    }
    // Forwards: a Common or Inherited character joins what precedes it.
    let mut carried = Script::Common;
    for (_, script) in &mut scripts {
        if matches!(*script, Script::Common | Script::Inherited) {
            *script = carried;
        } else {
            carried = *script;
        }
    }
    // Backwards: and the ones at the very start join what follows, since
    // there was nothing in front of them to join.
    let mut carried = Script::Common;
    for (_, script) in scripts.iter_mut().rev() {
        if matches!(*script, Script::Common | Script::Inherited) {
            *script = carried;
        } else {
            carried = *script;
        }
    }

    let levels = paragraph.levels();
    let mut runs: Vec<Run> = Vec::new();
    for (index, (at, script)) in scripts.iter().enumerate() {
        let level = levels.get(index).copied().unwrap_or(paragraph.base_level());
        let orientation = orientations.get(index).copied().unwrap_or_default();
        match runs.last_mut() {
            Some(run)
                if run.script == *script
                    && run.level == level
                    && run.orientation == orientation =>
            {
                run.text.end = *at;
            }
            _ => runs.push(Run {
                text: *at..*at,
                script: *script,
                level,
                orientation,
            }),
        }
    }
    if let Some(run) = runs.last_mut() {
        run.text.end = text.len();
    }
    // The `end` of every run but the last was set to the start of the
    // character that ended it, which is where the next run begins.
    for index in 0..runs.len().saturating_sub(1) {
        runs[index].text.end = runs[index + 1].text.start;
    }
    runs
}

/// The variation selectors: `VS1`–`VS16`, and the 240 ideographic ones.
///
/// The Mongolian free variation selectors at U+180B–U+180F are deliberately
/// not here: they are `Mn`, they take part in Mongolian shaping rather than in
/// `cmap` format 14, and treating one as a selector would swallow it.
const fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// The face's `cmap` format 14 subtable, if it has one.
fn variation_subtable<'a>(face: &Sfnt<'a>) -> Option<Bytes<'a>> {
    let cmap = Bytes::new(face.table(u32::from_be_bytes(*b"cmap"))?);
    let count = usize::from(cmap.u16(2)?);
    for n in 0..count.min(64) {
        let at = 4usize.checked_add(n.checked_mul(8)?)?;
        let sub = cmap.offset32(at.checked_add(4)?)?;
        if sub.u16(0) == Some(14) {
            return Some(sub);
        }
    }
    None
}

/// One `UnicodeValue`, the 24-bit code point a format 14 subtable stores.
fn u24(data: Bytes<'_>, at: usize) -> Option<u32> {
    Some(u32::from(data.u8(at)?) << 16 | u32::from(data.u16(at.checked_add(1)?)?))
}

/// A `(base, selector)` pair's glyph, through `cmap` format 14.
///
/// Three outcomes, and the difference between the second and the third is the
/// whole reason this subtable exists:
///
/// - the pair is a **non-default** sequence, and the subtable names the glyph;
/// - the pair is a **default** sequence, meaning "the ordinary glyph for the
///   base is already the right one", so the base `cmap` answers;
/// - the subtable has never heard of the pair, and the selector is ignored,
///   which also means the base `cmap` answers.
fn variation_glyph(data: Bytes<'_>, base: char, selector: char, face: &Sfnt<'_>) -> Option<u16> {
    let records = data.u32(6)?;
    let wanted = u32::from(selector);
    // The records are sorted by selector, and there are at most 256 of them.
    let mut found = None;
    for n in 0..records.min(1024) {
        let at = 10usize.checked_add(usize::try_from(n).ok()?.checked_mul(11)?)?;
        if u24(data, at)? == wanted {
            found = Some(at);
            break;
        }
    }
    let at = found?;
    let default_uvs = data.u32(at.checked_add(3)?)?;
    let non_default_uvs = data.u32(at.checked_add(7)?)?;
    let code = u32::from(base);

    if non_default_uvs != 0 {
        let table = data.at(usize::try_from(non_default_uvs).ok()?)?;
        let count = table.u32(0)?;
        for n in 0..count.min(0x0011_0000) {
            let entry = 4usize.checked_add(usize::try_from(n).ok()?.checked_mul(5)?)?;
            if u24(table, entry)? == code {
                return table.u16(entry.checked_add(3)?);
            }
        }
    }
    if default_uvs != 0 {
        let table = data.at(usize::try_from(default_uvs).ok()?)?;
        let count = table.u32(0)?;
        for n in 0..count.min(0x0011_0000) {
            let entry = 4usize.checked_add(usize::try_from(n).ok()?.checked_mul(4)?)?;
            let start = u24(table, entry)?;
            let extra = u32::from(table.u8(entry.checked_add(3)?)?);
            if code >= start && code <= start.saturating_add(extra) {
                // A default sequence says the base glyph is already right.
                return face.glyph_for_char(base);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{is_variation_selector, itemize, Orientation, Plan, Plans, ShapedRun, Shaper};
    use crate::bidi::{BaseDirection, Paragraph};
    use crate::buffer::ShapedGlyph;
    use crate::common::Tag;
    use crate::limits::Limits;
    use crate::unicode::Script;
    use crate::{MarkWidths, Warning};
    use tinker_pdf_font::Sfnt;

    /// The Nasta'liq test face, and Urdu in the letters it maps.
    const ARABIC_FACE: &[u8] =
        include_bytes!("../data/text-rendering-tests/fonts/TestShapeAran.ttf");
    const URDU: &str = "\u{646}\u{633}\u{62a}\u{639}\u{644}\u{6cc}\u{642} \u{62e}\u{637} \
                        \u{641}\u{646} \u{642}\u{627}\u{646}\u{648}\u{646} \u{6a9}\u{644}";

    /// The Balinese face text-rendering-tests `SHBALI` shapes against, whose
    /// `cmap` gives U+25CC gid128.
    const BALINESE_FACE: &[u8] =
        include_bytes!("../data/text-rendering-tests/fonts/NotoSansBalinese-Regular.ttf");

    /// A Kannada face, and Kannada with a reph and a conjunct.
    const KANNADA_FACE: &[u8] =
        include_bytes!("../data/text-rendering-tests/fonts/NotoSansKannada-Regular.ttf");
    /// The Kannada face `SHKNDA-1` shapes against, which declares `DFLT`
    /// beside `knd2` and `knda`.
    const KANNADA_SERIF_FACE: &[u8] =
        include_bytes!("../data/text-rendering-tests/fonts/NotoSerifKannada-Regular.ttf");
    /// The Tai Tham face `SHLANA` shapes against.
    const TAI_THAM_FACE: &[u8] =
        include_bytes!("../data/text-rendering-tests/fonts/TestShapeLana.ttf");
    const KANNADA: &str = "\u{c95}\u{cb0}\u{ccd}\u{ca8}\u{cbe}\u{c9f}\u{c95} \
                           \u{caa}\u{cc1}\u{cb8}\u{ccd}\u{ca4}\u{c95}";

    /// Each run's glyphs and warnings.
    fn output(runs: &[ShapedRun]) -> Vec<(Vec<ShapedGlyph>, Vec<Warning>)> {
        runs.iter()
            .map(|run| (run.glyphs().to_vec(), run.warnings().to_vec()))
            .collect()
    }

    /// `text` shaped through `face`, with `plans` where it is given.
    fn shaped(
        face: &Sfnt<'_>,
        text: &str,
        limits: Limits,
        plans: Option<&Plans>,
    ) -> Vec<(Vec<ShapedGlyph>, Vec<Warning>)> {
        let shaper = Shaper::new(face).with_limits(limits);
        let shaper = match plans {
            Some(plans) => shaper.with_plans(plans),
            None => shaper,
        };
        output(&shaper.shape_text(text, BaseDirection::Auto).1)
    }

    /// Past its ceiling a `Plans` keeps less or nothing, and the text shapes
    /// as it does with none, whatever the ceiling.
    #[test]
    fn a_plans_past_its_ceiling_shapes_as_one_never_kept() {
        let face = Sfnt::parse(ARABIC_FACE).expect("the face parses");
        for ceiling in [0usize, 1, 100, 300, 1_000, 4_000, 20_000, usize::MAX] {
            let limits = Limits {
                max_index_bytes: ceiling,
                ..Limits::DEFAULT
            };
            let plans = Plans::new();
            let plain = shaped(&face, URDU, limits, None);
            assert_eq!(
                shaped(&face, URDU, limits, Some(&plans)),
                plain,
                "{ceiling}"
            );
            assert_eq!(
                shaped(&face, URDU, limits, Some(&plans)),
                plain,
                "{ceiling}"
            );
            if ceiling < 64 {
                assert_eq!(
                    plans.plans_built(),
                    0,
                    "a plan no ceiling of {ceiling} pays for"
                );
                assert_eq!(plans.indexes_built(), 0);
            }
        }
        let ample = Plans::new();
        let _ = shaped(&face, URDU, Limits::DEFAULT, Some(&ample));
        assert!(ample.plans_built() > 0 && ample.indexes_built() > 0);
        assert!(ample.indexes().iter().all(|(_, has)| *has));
    }

    /// A `Plans` handed a shaper over another face starts again, so each
    /// face shapes as it would with none, and back again.
    #[test]
    fn a_plans_handed_another_face_starts_again() {
        let arabic = Sfnt::parse(ARABIC_FACE).expect("the Arabic face parses");
        let kannada = Sfnt::parse(KANNADA_FACE).expect("the Kannada face parses");
        let limits = Limits::DEFAULT;
        let plans = Plans::new();
        let urdu = shaped(&arabic, URDU, limits, None);
        let indic = shaped(&kannada, KANNADA, limits, None);

        assert_eq!(shaped(&arabic, URDU, limits, Some(&plans)), urdu);
        let first = plans.plans_built();
        assert_eq!(shaped(&kannada, KANNADA, limits, Some(&plans)), indic);
        let second = plans.plans_built();
        assert!(second > first, "the Kannada face built plans of its own");
        assert_eq!(shaped(&arabic, URDU, limits, Some(&plans)), urdu);
        assert!(plans.plans_built() > second, "and the Arabic face's again");

        // The same bytes parsed twice are the same face.
        let again = Sfnt::parse(ARABIC_FACE).expect("the Arabic face parses");
        let built = plans.plans_built();
        assert_eq!(shaped(&again, URDU, limits, Some(&plans)), urdu);
        assert_eq!(
            plans.plans_built(),
            built,
            "a second parse of one face rebuilt"
        );
    }

    #[test]
    fn a_clone_of_a_plans_starts_empty() {
        let face = Sfnt::parse(ARABIC_FACE).expect("the face parses");
        let plans = Plans::new();
        let plain = shaped(&face, URDU, Limits::DEFAULT, None);
        let _ = shaped(&face, URDU, Limits::DEFAULT, Some(&plans));
        let copy = plans.clone();
        assert_eq!((copy.plans_built(), copy.indexes_built()), (0, 0));
        assert_eq!(shaped(&face, URDU, Limits::DEFAULT, Some(&copy)), plain);
        assert!(plans.plans_built() > 0, "the original keeps its own");
    }

    /// One `Plans` serves shapers on several threads at once, each shaping
    /// as it would with none.
    #[test]
    fn one_plans_serves_shapers_on_several_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Plans>();
        shared::<Shaper<'static>>();

        let face = Sfnt::parse(KANNADA_FACE).expect("the face parses");
        let plain = shaped(&face, KANNADA, Limits::DEFAULT, None);
        let plans = Plans::new();
        std::thread::scope(|scope| {
            let handles: Vec<_> = (0..4)
                .map(|_| scope.spawn(|| shaped(&face, KANNADA, Limits::DEFAULT, Some(&plans))))
                .collect();
            for handle in handles {
                assert_eq!(handle.join().expect("a shaping thread"), plain);
            }
        });
        let built = plans.plans_built();
        let _ = shaped(&face, KANNADA, Limits::DEFAULT, Some(&plans));
        assert_eq!(plans.plans_built(), built, "every plan was kept once");
    }

    /// Two stage indices point into [`USE_GSUB_STAGES`], and this is what
    /// stops either drifting off it.
    ///
    /// Both are plain integers because the array is a `const` of slices and
    /// searching it at runtime for a tag would be work done per run for an
    /// answer that never changes. The cost of that is exactly this test.
    #[test]
    fn the_stage_indices_name_the_stages_they_mean() {
        assert_eq!(
            super::USE_GSUB_STAGES.get(super::USE_RPHF_STAGE),
            Some(&[Tag::new(b"rphf")].as_slice()),
            "USE_RPHF_STAGE no longer indexes the rphf stage"
        );
        assert!(
            super::USE_GSUB_STAGES
                .get(super::USE_REORDER_AFTER)
                .is_some_and(|stage| stage.contains(&Tag::new(b"blwf"))),
            "USE_REORDER_AFTER no longer indexes the orthographic-unit group"
        );
        const { assert!(super::USE_RPHF_STAGE < super::USE_REORDER_AFTER) };
        // And the three into the OpenType Indic model's stages.
        for (index, tag) in [
            (super::INDIC_RPHF_STAGE, b"rphf"),
            (super::INDIC_PREF_STAGE, b"pref"),
            (super::INDIC_FINAL_AFTER, b"cjct"),
        ] {
            assert_eq!(
                super::INDIC_GSUB_STAGES.get(index),
                Some(&[Tag::new(tag)].as_slice()),
                "an Indic stage index no longer names its stage"
            );
        }
    }

    /// FT-08.6: each stage is confined as the group of features it runs is
    /// applied — *OpenType feature application I*'s groups one cluster at a
    /// time, *II*'s presentation group to the whole run — and no stage mixes
    /// the two.
    #[test]
    fn each_stage_confines_as_its_group_is_applied() {
        let per_cluster = [
            "locl", "ccmp", "nukt", "akhn", "rphf", "pref", "rkrf", "abvf", "blwf", "half", "pstf",
            "vatu", "cjct",
        ];
        let whole_run = [
            "abvs", "blws", "calt", "clig", "haln", "liga", "pres", "psts", "rclt", "rlig",
        ];
        for (index, stage) in super::USE_GSUB_STAGES.iter().enumerate() {
            let confined = Plan::Universal.confines(index);
            for tag in *stage {
                let name = tag.to_string();
                let group: &[&str] = if confined { &per_cluster } else { &whole_run };
                assert!(
                    group.contains(&name.as_str()),
                    "stage {index} confined {confined} holds {name}"
                );
            }
        }
        // The two the split made, and nothing past the table.
        assert!(Plan::Universal.confines(5));
        assert!(!Plan::Universal.confines(6));
        assert!(!Plan::Universal.confines(super::USE_GSUB_STAGES.len()));
        // The plans that set no clusters keep the buffer's own answer.
        for plan in [Plan::Default, Plan::Joining, Plan::AsAsked] {
            assert!(plan.confines(0), "{plan:?}");
        }
        // The OpenType Indic model shapes one syllable at a time, every stage.
        for index in 0..super::INDIC_GSUB_STAGES.len() {
            assert!(Plan::Indic.confines(index), "Indic stage {index}");
        }
    }

    /// FT-08.7: `SHBALI-1/14` and `/15` type a pre-base vowel after a whole
    /// cluster, which the published grammar cuts as a broken cluster of its
    /// own, and their fixtures draw the vowel in front of the face's dotted
    /// circle, gid128. The circle is the run's one inserted glyph and shares
    /// the vowel's offset, so the run still stands for the text typed.
    #[test]
    fn a_broken_balinese_cluster_stands_on_the_faces_dotted_circle() {
        let face = Sfnt::parse(BALINESE_FACE).expect("the face parses");
        assert_eq!(face.glyph_for_char('\u{25CC}'), Some(128));
        for (text, expected) in [
            ("\u{1B13}\u{1B36}\u{1B3E}", [23u16, 58, 66, 128]),
            ("\u{1B13}\u{1B38}\u{1B3E}", [23, 60, 66, 128]),
        ] {
            let (_, runs) = Shaper::new(&face).shape_text(text, BaseDirection::LeftToRight);
            let glyphs: Vec<ShapedGlyph> = runs
                .iter()
                .flat_map(|run| run.glyphs().iter().copied())
                .collect();
            assert_eq!(
                glyphs.iter().map(|glyph| glyph.glyph).collect::<Vec<_>>(),
                expected,
                "{text:?}"
            );
            assert_eq!(
                glyphs.iter().map(|glyph| glyph.cluster).collect::<Vec<_>>(),
                [0, 3, 6, 6],
                "{text:?}"
            );
            assert_eq!(
                glyphs
                    .iter()
                    .map(|glyph| glyph.inserted)
                    .collect::<Vec<_>>(),
                [false, false, false, true],
                "{text:?}"
            );
        }
        // The same vowel on a base of its own takes no circle.
        let (_, runs) =
            Shaper::new(&face).shape_text("\u{1B13}\u{1B3E}", BaseDirection::LeftToRight);
        assert!(runs
            .iter()
            .flat_map(|run| run.glyphs())
            .all(|glyph| !glyph.inserted && glyph.glyph != 128));
    }

    /// FT-08.11: a run of one of the nine Indic scripts gets [`Plan::Indic`]
    /// where its face declares the script, under the version-2 tag or the
    /// original one, and a face that declares neither shapes as it did; a
    /// Tai Tham run keeps the Universal Shaping Engine's plan.
    #[test]
    fn an_indic_face_gets_the_indic_plan() {
        let kannada = Sfnt::parse(KANNADA_FACE).expect("the Kannada face parses");
        let serif = Sfnt::parse(KANNADA_SERIF_FACE).expect("the serif face parses");
        let lana = Sfnt::parse(TAI_THAM_FACE).expect("the Tai Tham face parses");
        let balinese = Sfnt::parse(BALINESE_FACE).expect("the Balinese face parses");
        let line = Orientation::Horizontal;
        // `SHKNDA-2/12`, and a conjunct with a joiner, which asks for a
        // conjunct form and not for a cursive one.
        for text in [
            "\u{0CAE}\u{0CBE}\u{0CB0}\u{0CCD}\u{0C9A}\u{0CCD}",
            "\u{0C95}\u{0CCD}\u{200D}\u{0CB7}",
        ] {
            for face in [&kannada, &serif] {
                assert_eq!(
                    Shaper::new(face).plan(text, line, Script::Kannada),
                    Plan::Indic,
                    "{text:?}"
                );
            }
        }
        // `SHLANA-2/6`, a consonant, a sakot and a consonant with a vowel.
        assert_eq!(
            Shaper::new(&lana).plan("\u{1A49}\u{1A60}\u{1A36}\u{1A66}", line, Script::TaiTham),
            Plan::Universal
        );
        // A face that declares neither `knd2` nor `knda` shapes Kannada under
        // `DFLT`, as it did.
        assert_eq!(
            Shaper::new(&balinese).plan("\u{0C95}\u{0CBF}", line, Script::Kannada),
            Plan::Universal
        );
        // A caller's own features are taken at their word.
        assert_eq!(
            Shaper::new(&kannada).with_features(&[], &[]).plan(
                "\u{0C95}\u{0CBF}",
                line,
                Script::Kannada
            ),
            Plan::AsAsked
        );
    }

    /// A character every script writes does not choose its run's plan, though
    /// `Indic_Syllabic_Category` has a value for it: beside Latin, Greek,
    /// Cyrillic, Hebrew or no letter at all it leaves the default plan, and in
    /// a Brahmic run it changes nothing. (U+200D asks its run for joining
    /// forms, which is `crate::arabic::joins`'s to say.)
    #[test]
    fn a_shared_character_leaves_a_runs_plan_as_it_was() {
        let balinese = Sfnt::parse(BALINESE_FACE).expect("the Balinese face parses");
        let shaper = Shaper::new(&balinese);
        let line = Orientation::Horizontal;
        let shared = [
            "0", "9", "-", "\u{A0}", "\u{D7}", "\u{2010}", "\u{2014}", "\u{B2}", "\u{25CC}",
            "\u{200C}",
        ];
        for shared in shared {
            for (letters, script) in [
                ("\u{E9}t\u{E9}", Script::Latin),
                ("\u{3AC}", Script::Greek),
                ("\u{439}", Script::Cyrillic),
                ("\u{5E9}\u{5C1}", Script::Hebrew),
                ("", Script::Common),
            ] {
                let text = format!("{letters}{shared}");
                assert_eq!(shaper.plan(&text, line, script), Plan::Default, "{text:?}");
            }
            let text = format!("\u{1B13}{shared}");
            assert_eq!(
                shaper.plan(&text, line, Script::Balinese),
                Plan::Universal,
                "{text:?}"
            );
        }
    }

    /// So a letter is drawn with one glyph whatever stands beside it: a line
    /// of accented letters and a number shapes as the letters and the number
    /// shape alone.
    #[test]
    fn a_number_beside_accented_letters_changes_none_of_their_glyphs() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf"
        );
        let program = std::fs::read(path).expect("the face is committed");
        let face = Sfnt::parse(&program).expect("the face parses");
        let shaper = Shaper::new(&face);
        let glyphs = |text: &str| -> Vec<(u16, i32, i32)> {
            let (_, runs) = shaper.shape_text(text, BaseDirection::Auto);
            runs.iter()
                .flat_map(|run| run.glyphs())
                .map(|g| (g.glyph, g.x_advance, g.y_offset))
                .collect()
        };
        for word in ["\u{E7}\u{E9}\u{17C}", "\u{3AC}\u{3CE}", "\u{439}\u{451}"] {
            let letters = glyphs(word);
            assert_eq!(letters.len(), word.chars().count(), "{word:?}");
            for beside in ["5", "-", "\u{2013}", "\u{A0}"] {
                let mut apart = letters.clone();
                apart.extend(glyphs(beside));
                assert_eq!(
                    glyphs(&format!("{word}{beside}")),
                    apart,
                    "{word:?} and {beside:?}"
                );
            }
        }
    }

    /// FT-08.16: a Brahmic run's marks reach the cluster model in canonical
    /// order, and no other run's are moved. `SHLANA-7/4` types a class-230
    /// mark before `SAKOT`; its characters come out exchanged, the two
    /// sharing the first one's cluster, and the text shapes as the same text
    /// typed in canonical order does, its clusters monotonic. Outside the
    /// cluster model the characters keep the order they were typed in.
    #[test]
    fn a_brahmic_runs_marks_reach_the_cluster_model_in_canonical_order() {
        let lana = Sfnt::parse(TAI_THAM_FACE).expect("the Tai Tham face parses");
        let shaper = Shaper::new(&lana);
        let typed = "\u{1A37}\u{1A76}\u{1A60}\u{1A3E}\u{1A63}";
        let ordered = "\u{1A37}\u{1A60}\u{1A76}\u{1A3E}\u{1A63}";
        assert_eq!(
            shaper.characters(typed, 6, true),
            [
                ('\u{1A37}', 6),
                ('\u{1A60}', 9),
                ('\u{1A76}', 9),
                ('\u{1A3E}', 15),
                ('\u{1A63}', 18)
            ]
        );
        // Outside the cluster model nothing is ordered.
        let as_typed: Vec<(char, u32)> = typed
            .char_indices()
            .map(|(at, c)| (c, u32::try_from(at).expect("a short text")))
            .collect();
        assert_eq!(shaper.characters(typed, 0, false), as_typed);

        let glyphs = |text: &str| -> Vec<(u16, i32, i32, i32)> {
            let (_, runs) = shaper.shape_text(text, BaseDirection::LeftToRight);
            runs.iter()
                .flat_map(|run| run.glyphs())
                .map(|g| (g.glyph, g.x_advance, g.x_offset, g.y_offset))
                .collect()
        };
        assert_eq!(glyphs(typed), glyphs(ordered));
        let (_, runs) = shaper.shape_text(typed, BaseDirection::LeftToRight);
        let clusters: Vec<u32> = runs
            .iter()
            .flat_map(|run| run.glyphs().iter().map(|glyph| glyph.cluster))
            .collect();
        assert!(
            clusters.windows(2).all(|pair| pair[0] <= pair[1]),
            "{clusters:?}"
        );
    }

    /// Where `rphf` is offered a position, over the four shapes that matter.
    ///
    /// The pair that adjudicates it is text-rendering-tests `SHKNDA-2/7`
    /// against `SHKNDA-2/12`: both end a syllable with U+0CB0 U+0CCD, and only
    /// one of them is a reph, because only one of them has a base after it.
    /// Offering the lookup at both cost the first case and got the second
    /// right for the wrong reason.
    #[test]
    fn rphf_is_offered_only_where_the_syllable_has_a_base_for_it() {
        fn offered(text: &str) -> Vec<bool> {
            let letters: Vec<char> = text.chars().collect();
            let categories: Vec<crate::universal::Category> = letters
                .iter()
                .map(|c| crate::universal::category(*c))
                .collect();
            let syllables: Vec<u16> = crate::universal::clusters(&letters, Script::Kannada)
                .into_iter()
                .map(|(number, _)| number)
                .collect();
            super::repha_positions(&syllables, &categories)
        }

        // KANNADA RA, VIRAMA, KA: a repha, and both of its two characters are
        // marked, because the mask is checked against every glyph of the
        // ligature's input.
        assert_eq!(offered("\u{0CB0}\u{0CCD}\u{0C95}"), [true, true, false]);
        // The same two characters with nothing after them: a dead consonant,
        // which `haln` draws. `SHKNDA-2/7` ends this way.
        assert_eq!(offered("\u{0CB0}\u{0CCD}"), [false, false]);
        // `SHKNDA-2/12`'s second syllable — RA VIRAMA CHA VIRAMA — is a repha
        // in front of a base that is itself dead.
        assert_eq!(
            offered("\u{0CB0}\u{0CCD}\u{0C9A}\u{0CCD}"),
            [true, true, false, false]
        );
        // A base with no halant after it offers nothing, and neither does a
        // run with no Brahmic character in it at all.
        assert_eq!(offered("\u{0CB0}\u{0C95}"), [false, false]);
        assert_eq!(offered("ab"), [false, false]);
    }

    /// A face of eight glyphs mapping `a` and seven default-ignorable
    /// characters, each to a glyph of its own with an advance of its own.
    fn ignorable_face() -> Vec<u8> {
        let mapped: [(char, u16); 8] = [
            ('a', 1),
            ('\u{00AD}', 2), // SOFT HYPHEN
            ('\u{2060}', 3), // WORD JOINER
            ('\u{200E}', 4), // LEFT-TO-RIGHT MARK
            ('\u{034F}', 5), // COMBINING GRAPHEME JOINER
            ('\u{200D}', 6), // ZERO WIDTH JOINER
            ('\u{180B}', 7), // MONGOLIAN FREE VARIATION SELECTOR ONE
            ('\u{FE00}', 7), // VARIATION SELECTOR-1
        ];
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[34..36].copy_from_slice(&8u16.to_be_bytes());
        let hmtx: Vec<u8> = (0..8u16)
            .flat_map(|glyph| [(400 + glyph).to_be_bytes(), [0, 0]].concat())
            .collect();
        let mut sorted = mapped.to_vec();
        sorted.sort_unstable();
        let groups = u32::try_from(sorted.len()).expect("eight");
        let mut cmap: Vec<u8> = [0u16, 1, 3, 10]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        cmap.extend(12u32.to_be_bytes());
        cmap.extend(12u16.to_be_bytes());
        cmap.extend(0u16.to_be_bytes());
        cmap.extend((16 + groups * 12).to_be_bytes());
        cmap.extend(0u32.to_be_bytes());
        cmap.extend(groups.to_be_bytes());
        for (c, glyph) in &sorted {
            cmap.extend(u32::from(*c).to_be_bytes());
            cmap.extend(u32::from(*c).to_be_bytes());
            cmap.extend(u32::from(*glyph).to_be_bytes());
        }
        directory(&[
            (b"cmap", &cmap),
            (b"head", &head),
            (b"hhea", &hhea),
            (b"hmtx", &hmtx),
        ])
    }

    /// The characters deleted after `GSUB` are `DerivedCoreProperties.txt`'s
    /// `Default_Ignorable_Code_Point`, and nothing else.
    ///
    /// The behavioural half of the joiners is in `tests/text_rendering.rs`
    /// and is a pair rather than a single case, because a joiner has to do
    /// two opposite things: `SHKNDA-3/31` says it must not reach the output,
    /// and `SHLANA-5/10` and `SHLANA-5/12` say it must still block a ligature
    /// on the way; `SHLANA-10/28` says the grapheme joiner changes nothing but
    /// itself. What is here is the property's reach: a soft hyphen, a word
    /// joiner, a left-to-right mark and a grapheme joiner, each mapped by the
    /// face to a glyph with an advance, leave no glyph, as the joiners do and
    /// the Mongolian free variation selectors now do; a variation selector is
    /// consumed in `map` instead; and a character that draws stays.
    #[test]
    fn the_ignorable_characters_are_the_derived_property() {
        use crate::unicode::default_ignorable;

        for c in [
            '\u{00AD}',  // SOFT HYPHEN
            '\u{034F}',  // COMBINING GRAPHEME JOINER
            '\u{061C}',  // ARABIC LETTER MARK
            '\u{180B}',  // MONGOLIAN FREE VARIATION SELECTOR ONE
            '\u{200B}',  // ZERO WIDTH SPACE
            '\u{200C}',  // ZERO WIDTH NON-JOINER
            '\u{200D}',  // ZERO WIDTH JOINER
            '\u{200E}',  // LEFT-TO-RIGHT MARK
            '\u{2060}',  // WORD JOINER
            '\u{FE00}',  // VARIATION SELECTOR-1
            '\u{FEFF}',  // ZERO WIDTH NO-BREAK SPACE
            '\u{E0001}', // LANGUAGE TAG
            '\u{E0FFF}', // the last of the reserved tags
        ] {
            assert!(default_ignorable(c), "{c:?} is default-ignorable");
        }
        for c in [
            'a', ' ', '\u{00A0}', // NO-BREAK SPACE
            '\u{0CBE}', // KANNADA VOWEL SIGN AA, which draws
            '\u{25CC}', // DOTTED CIRCLE
            '\u{2070}', // SUPERSCRIPT ZERO, past the formatting characters
        ] {
            assert!(!default_ignorable(c), "{c:?} draws");
        }

        let bytes = ignorable_face();
        let face = Sfnt::parse(&bytes).expect("the face parses");
        assert_eq!(face.glyph_for_char('\u{2060}'), Some(3));
        let text = "a\u{AD}a\u{2060}a\u{200E}a\u{34F}a\u{200D}a\u{180B}a\u{FE00}a";
        let glyphs: Vec<(u16, u32)> = Shaper::new(&face)
            .shape_text(text, BaseDirection::LeftToRight)
            .1
            .iter()
            .flat_map(|run| {
                run.glyphs()
                    .iter()
                    .map(|glyph| (glyph.glyph, glyph.cluster))
            })
            .collect();
        let letters: Vec<(u16, u32)> = text
            .char_indices()
            .filter(|(_, c)| *c == 'a')
            .map(|(at, _)| (1, u32::try_from(at).expect("short")))
            .collect();
        assert_eq!(glyphs, letters, "only the letters are drawn");
    }

    /// Every plan's mark-width answer, tabled.
    ///
    /// A table test and not a behavioural one, and the reason is a finding
    /// rather than a shortcut. **No face in either conformance corpus can tell
    /// the two answers apart for a non-Brahmic run.** `TestShapeAran` — the
    /// only Arabic face here — and the three `TestGPOS` faces have *zero*
    /// `GDEF` marks with a non-zero `hmtx` advance between them, so
    /// `ZeroByGdef` and `AsSupplied` produce identical output for every one of
    /// their cases. Setting `AsSupplied` for all four plans was injected and
    /// **failed nothing at all**.
    ///
    /// So the joining half of this condition rests on the argument in
    /// [`Plan::mark_widths`] and on nothing that runs. Real Arabic faces do
    /// give marks non-zero advances — it is why [`MarkWidths::ZeroByGdef`] is
    /// the default and what its own doc comment describes — but this
    /// repository has no such face, and saying so is worth more than a guard
    /// that looks measured and is not.
    ///
    /// What this test does buy: a future edit that flips a plan's answer fails
    /// here and has to argue with the sentence above.
    #[test]
    fn each_plan_answers_the_mark_width_question_for_its_own_reason() {
        assert_eq!(Plan::Universal.mark_widths(), MarkWidths::AsSupplied);
        assert_eq!(Plan::Indic.mark_widths(), MarkWidths::AsSupplied);
        for plan in [Plan::Default, Plan::Joining, Plan::AsAsked] {
            assert_eq!(plan.mark_widths(), MarkWidths::ZeroByGdef, "{plan:?}");
        }
    }

    fn runs(text: &str) -> Vec<(std::ops::Range<usize>, Script, u8)> {
        let paragraph = Paragraph::new(text, BaseDirection::Auto);
        itemize(text, &paragraph)
            .into_iter()
            .map(|run| (run.text, run.script, run.level.number()))
            .collect()
    }

    #[test]
    fn one_script_is_one_run() {
        assert_eq!(runs("hello"), vec![(0..5, Script::Latin, 0)]);
    }

    #[test]
    fn a_space_joins_the_word_before_it_rather_than_starting_a_run() {
        assert_eq!(runs("a a"), vec![(0..3, Script::Latin, 0)]);
    }

    #[test]
    fn a_leading_common_character_joins_what_follows() {
        // The full stop has no script of its own and there is nothing before
        // it, so it takes Ethiopic from the character after it.
        assert_eq!(runs(".\u{1208}"), vec![(0..4, Script::Ethiopic, 0)]);
    }

    #[test]
    fn two_scripts_are_two_runs() {
        let out = runs("a\u{1208}");
        assert_eq!(
            out,
            vec![(0..1, Script::Latin, 0), (1..4, Script::Ethiopic, 0)]
        );
    }

    /// A change of embedding level cuts a run even where the script does not,
    /// because a run is what one call to `GPOS` sees and two directions in one
    /// call would kern across the seam.
    #[test]
    fn a_change_of_level_cuts_a_run() {
        let out = runs("a\u{05D0}");
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!(out[0].2, 0);
        assert_eq!(out[1].2, 1);
    }

    #[test]
    fn text_with_nothing_in_it_has_no_runs() {
        assert!(runs("").is_empty());
        let paragraph = Paragraph::new("", BaseDirection::Auto);
        assert!(super::itemize_vertical("", &paragraph).is_empty());
    }

    /// A line's runs are all horizontal, whatever their characters would
    /// stand as in a column, and are cut exactly where they were before runs
    /// had an orientation: by script and level alone.
    #[test]
    fn a_line_is_itemized_horizontally() {
        let text = "\u{6F22}\u{5B57}abc\u{20DD}\u{1820}\u{1823}";
        let paragraph = Paragraph::new(text, BaseDirection::Auto);
        let runs = itemize(text, &paragraph);
        assert!(runs
            .iter()
            .all(|run| run.orientation == super::Orientation::Horizontal));
        let cuts: Vec<(std::ops::Range<usize>, Script)> =
            runs.into_iter().map(|run| (run.text, run.script)).collect();
        assert_eq!(
            cuts,
            vec![
                (0..6, Script::Han),
                (6..12, Script::Latin),
                (12..18, Script::Mongolian),
            ]
        );
    }

    #[test]
    fn the_selectors_are_the_two_blocks_and_not_the_mongolian_ones() {
        assert!(is_variation_selector('\u{FE00}'));
        assert!(is_variation_selector('\u{FE0F}'));
        assert!(is_variation_selector('\u{E0100}'));
        assert!(is_variation_selector('\u{E01EF}'));
        assert!(!is_variation_selector('\u{180B}'));
        assert!(!is_variation_selector('a'));
    }

    /// One table of a test face: its tag and its bytes.
    type Table<'a> = (&'a [u8; 4], &'a [u8]);

    /// A table directory of `tables` and nothing else, which is all
    /// `Sfnt::parse` and `Layout::parse` read.
    fn directory(tables: &[Table<'_>]) -> Vec<u8> {
        let count = u16::try_from(tables.len()).expect("a small directory");
        let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
        out.extend(count.to_be_bytes());
        out.extend([0u8; 6]);
        let mut offset = 12 + tables.len() * 16;
        let mut body = Vec::new();
        for (tag, bytes) in tables {
            out.extend_from_slice(*tag);
            out.extend(0u32.to_be_bytes());
            out.extend(u32::try_from(offset).expect("small").to_be_bytes());
            out.extend(u32::try_from(bytes.len()).expect("small").to_be_bytes());
            offset += bytes.len();
            body.extend_from_slice(bytes);
        }
        out.extend(body);
        out
    }

    /// A face is a Graphite description where it carries a `Silf` and no
    /// `morx`, whatever else it carries; and a run of it takes its passes
    /// where neither readable OpenType Layout table declares the run's
    /// script or `DFLT`, and it does not stand upright.
    #[test]
    fn a_run_takes_the_graphite_passes_where_the_precedence_gives_them() {
        let silf: &[u8] = &[0, 4, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0];
        // Version 1.0 and three absent offsets: readable, and empty.
        let layout: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        // A major version this crate does not read.
        let unreadable: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0, 0, 0];
        let gdef: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        // Version 1.0 and a script list of `deva` alone, its default
        // language system of no features; and one of `DFLT` alone.
        let script_list = |tag: &[u8; 4]| -> Vec<u8> {
            let mut out = vec![0, 1, 0, 0, 0, 10, 0, 0, 0, 0];
            out.extend([0, 1]);
            out.extend_from_slice(tag);
            out.extend([0, 8, 0, 4, 0, 0, 0, 0, 0xFF, 0xFF, 0, 0]);
            out
        };
        let deva = script_list(b"deva");
        let dflt = script_list(b"DFLT");
        let morx: &[u8] = &[0, 2, 0, 0];
        // (tables, a description, a Latin run taking the passes, a
        // Devanagari run taking them).
        let cases: Vec<(Vec<Table<'_>>, bool, bool, bool)> = vec![
            (vec![(b"Silf", silf)], true, true, true),
            (vec![(b"GDEF", gdef), (b"Silf", silf)], true, true, true),
            (
                vec![(b"GSUB", unreadable), (b"Silf", silf)],
                true,
                true,
                true,
            ),
            (vec![(b"GSUB", layout), (b"Silf", silf)], true, true, true),
            (vec![(b"GPOS", &deva), (b"Silf", silf)], true, true, false),
            (vec![(b"GSUB", &deva), (b"Silf", silf)], true, true, false),
            (vec![(b"GPOS", &dflt), (b"Silf", silf)], true, false, false),
            (vec![(b"Silf", silf), (b"morx", morx)], false, false, false),
            (vec![(b"mort", morx), (b"Silf", silf)], true, true, true),
            (
                vec![
                    (b"Glat", &[0u8, 1, 0, 0][..]),
                    (b"Gloc", &[0u8, 1, 0, 0][..]),
                ],
                false,
                false,
                false,
            ),
            (vec![], false, false, false),
        ];
        for (tables, description, latin, devanagari) in cases {
            let bytes = directory(&tables);
            let face = Sfnt::parse(&bytes).expect("a directory parses");
            let names: Vec<&[u8; 4]> = tables.iter().map(|(tag, _)| *tag).collect();
            assert_eq!(super::graphite_description(&face), description, "{names:?}");
            let shaper = super::Shaper::new(&face);
            for (script, takes) in [(Script::Latin, latin), (Script::Devanagari, devanagari)] {
                for (orientation, along) in [
                    (super::Orientation::Horizontal, true),
                    (super::Orientation::Sideways, true),
                    (super::Orientation::Upright, false),
                ] {
                    let run = super::Run {
                        text: 0..1,
                        script,
                        level: crate::bidi::Level::LTR,
                        orientation,
                    };
                    assert_eq!(
                        shaper.takes_graphite(&run),
                        takes && along,
                        "{names:?}, {script:?}, {orientation:?}"
                    );
                }
            }
        }
    }

    /// A face is shaped through its AAT tables where it has no OpenType
    /// Layout table to take instead and its `morx` or its `kerx` can be read,
    /// each read where it can be, or it carries a `trak`; a readable `GSUB` or
    /// `GPOS` beside them takes the path it always took. The `feat` beside
    /// them is read with them, and the `trak` taken, readable or not, to be
    /// read where a run is shaped at a size.
    #[test]
    fn only_a_face_whose_layout_is_aat_alone_takes_its_aat_tables() {
        let morx: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0];
        let three: &[u8] = &[0, 3, 0, 0, 0, 0, 0, 0];
        let old: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        let mort: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        let silf: &[u8] = &[0, 4, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0];
        let layout: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        let unreadable: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0, 0, 0];
        let gdef: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let feat: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let kerx: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0];
        let kerx_four: &[u8] = &[0, 4, 0, 0, 0, 0, 0, 0];
        let kerx_old: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        // (tables, a morx read, a kerx read, a feat read); a face reading
        // neither takes no AAT tables.
        let cases: Vec<(Vec<Table<'_>>, bool, bool, bool)> = vec![
            (vec![(b"morx", morx)], true, false, false),
            (vec![(b"morx", three)], true, false, false),
            (vec![(b"feat", feat), (b"morx", morx)], true, false, true),
            (vec![(b"GDEF", gdef), (b"morx", morx)], true, false, false),
            (
                vec![(b"GSUB", unreadable), (b"morx", morx)],
                true,
                false,
                false,
            ),
            (
                vec![(b"GPOS", unreadable), (b"morx", morx)],
                true,
                false,
                false,
            ),
            (vec![(b"morx", morx), (b"mort", mort)], true, false, false),
            (vec![(b"Silf", silf), (b"morx", morx)], true, false, false),
            (vec![(b"kerx", kerx), (b"morx", morx)], true, true, false),
            (vec![(b"kerx", kerx)], false, true, false),
            (vec![(b"kerx", kerx_four)], false, true, false),
            (vec![(b"feat", feat), (b"kerx", kerx)], false, true, true),
            (
                vec![(b"kerx", kerx_old), (b"morx", morx)],
                true,
                false,
                false,
            ),
            (vec![(b"kerx", kerx), (b"morx", old)], false, true, false),
            (vec![(b"morx", old)], false, false, false),
            (vec![(b"morx", &morx[..3])], false, false, false),
            (vec![(b"kerx", kerx_old)], false, false, false),
            (vec![(b"mort", mort)], false, false, false),
            (
                vec![(b"GSUB", layout), (b"morx", morx)],
                false,
                false,
                false,
            ),
            (
                vec![(b"GPOS", layout), (b"morx", morx)],
                false,
                false,
                false,
            ),
            (
                vec![(b"GSUB", layout), (b"kerx", kerx)],
                false,
                false,
                false,
            ),
            (vec![(b"feat", feat)], false, false, false),
            (vec![], false, false, false),
        ];
        for (tables, has_morx, has_kerx, has_feat) in cases {
            let bytes = directory(&tables);
            let face = Sfnt::parse(&bytes).expect("a directory parses");
            let layout = crate::Layout::parse(&face);
            let names: Vec<&[u8; 4]> = tables.iter().map(|(tag, _)| *tag).collect();
            let aat = super::aat_tables(&face, &layout);
            assert_eq!(aat.is_some(), has_morx || has_kerx, "{names:?}");
            assert_eq!(
                aat.is_some_and(|aat| aat.morx.is_some()),
                has_morx,
                "{names:?}"
            );
            assert_eq!(
                aat.is_some_and(|aat| aat.kerx.is_some()),
                has_kerx,
                "{names:?}"
            );
            assert_eq!(
                aat.is_some_and(|aat| aat.feat.is_some()),
                has_feat,
                "{names:?}"
            );
            assert!(aat.is_none_or(|aat| aat.trak.is_none()), "{names:?}");
        }
        let trak: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 12, 0, 0, 0, 0];
        // (tables, the face's AAT tables taken, its `trak` among them).
        let tracked: Vec<(Vec<Table<'_>>, bool)> = vec![
            (vec![(b"trak", trak)], true),
            (vec![(b"trak", &trak[..3])], true),
            (vec![(b"kerx", kerx), (b"trak", trak)], true),
            (vec![(b"morx", morx), (b"trak", trak)], true),
            (vec![(b"GSUB", layout), (b"trak", trak)], false),
            (vec![(b"GPOS", layout), (b"trak", trak)], false),
        ];
        for (tables, taken) in tracked {
            let bytes = directory(&tables);
            let face = Sfnt::parse(&bytes).expect("a directory parses");
            let layout = crate::Layout::parse(&face);
            let names: Vec<&[u8; 4]> = tables.iter().map(|(tag, _)| *tag).collect();
            let aat = super::aat_tables(&face, &layout);
            assert_eq!(aat.is_some(), taken, "{names:?}");
            assert_eq!(
                aat.and_then(|aat| aat.trak),
                taken
                    .then(|| face.table(u32::from_be_bytes(*b"trak")))
                    .flatten(),
                "{names:?}"
            );
        }
    }

    /// A face goes without an AAT table, named, only where it has no
    /// OpenType Layout table to take instead and the table is one this crate
    /// does not run: for substitution, a `morx` it cannot read, or a `mort`
    /// where it carries no `morx` and no Graphite description; for kerning,
    /// a `kerx` it cannot read. A readable `morx` or `kerx` is run and named
    /// for nothing, a `mort` beside a `morx` ignored as the manual says; a
    /// readable `GSUB` or `GPOS` takes the path it always took and names
    /// none of them.
    #[test]
    fn only_an_aat_table_this_crate_does_not_run_goes_without_it() {
        let morx: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0];
        let old: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        let mort: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        let silf: &[u8] = &[0, 4, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0];
        let layout: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        let unreadable: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0, 0, 0];
        let gdef: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let kerx: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0];
        let kerx_old: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        let kerx_five: &[u8] = &[0, 5, 0, 0, 0, 0, 0, 0];
        let named_morx = Some(Tag::new(b"morx"));
        let named_mort = Some(Tag::new(b"mort"));
        let named_kerx = Some(Tag::new(b"kerx"));
        let cases: Vec<(Vec<Table<'_>>, [Option<Tag>; 2])> = vec![
            (vec![(b"morx", old)], [named_morx, None]),
            (vec![(b"morx", &morx[..5])], [named_morx, None]),
            (vec![(b"GDEF", gdef), (b"morx", old)], [named_morx, None]),
            (
                vec![(b"GSUB", unreadable), (b"morx", old)],
                [named_morx, None],
            ),
            (vec![(b"morx", old), (b"mort", mort)], [named_morx, None]),
            (vec![(b"Silf", silf), (b"morx", old)], [named_morx, None]),
            (vec![(b"mort", mort)], [named_mort, None]),
            (vec![(b"GDEF", gdef), (b"mort", mort)], [named_mort, None]),
            (vec![(b"kerx", kerx_old)], [None, named_kerx]),
            (vec![(b"kerx", kerx_five)], [None, named_kerx]),
            (vec![(b"kerx", &kerx[..5])], [None, named_kerx]),
            (
                vec![(b"kerx", kerx_old), (b"morx", morx)],
                [None, named_kerx],
            ),
            (
                vec![(b"kerx", kerx_old), (b"morx", old)],
                [named_morx, named_kerx],
            ),
            (
                vec![(b"kerx", kerx_old), (b"mort", mort)],
                [named_mort, named_kerx],
            ),
            (vec![(b"morx", morx)], [None, None]),
            (vec![(b"morx", morx), (b"mort", mort)], [None, None]),
            (vec![(b"GSUB", unreadable), (b"morx", morx)], [None, None]),
            (vec![(b"kerx", kerx), (b"morx", morx)], [None, None]),
            (vec![(b"GSUB", layout), (b"morx", old)], [None, None]),
            (vec![(b"GPOS", layout), (b"morx", morx)], [None, None]),
            (vec![(b"GSUB", layout), (b"mort", mort)], [None, None]),
            (vec![(b"GPOS", layout), (b"mort", mort)], [None, None]),
            (vec![(b"GSUB", layout), (b"kerx", kerx_old)], [None, None]),
            (vec![(b"Silf", silf), (b"mort", mort)], [None, None]),
            (vec![(b"kerx", kerx)], [None, None]),
            (vec![(b"Silf", silf)], [None, None]),
            (vec![], [None, None]),
        ];
        for (tables, expected) in cases {
            let bytes = directory(&tables);
            let face = Sfnt::parse(&bytes).expect("a directory parses");
            let layout = crate::Layout::parse(&face);
            let names: Vec<&[u8; 4]> = tables.iter().map(|(tag, _)| *tag).collect();
            assert_eq!(super::aat_not_run(&face, &layout), expected, "{names:?}");
            // A face named for an AAT table is not shaped through it.
            let aat = super::aat_tables(&face, &layout);
            if expected[0].is_some() {
                assert!(aat.is_none_or(|aat| aat.morx.is_none()), "{names:?}");
            }
            if expected[1].is_some() {
                assert!(aat.is_none_or(|aat| aat.kerx.is_none()), "{names:?}");
            }
        }
    }

    /// The refusals never name a Graphite description for an AAT table: a
    /// face is a Graphite description, or AAT's, or neither, so a run over a
    /// face its passes shape carries no [`Warning::TableNotRun`], and a face
    /// with no `kerx` is named for none.
    #[test]
    fn a_face_is_named_for_one_table_at_most() {
        let silf: &[u8] = &[0, 4, 0, 0, 0, 4, 0, 2, 0, 0, 0, 0];
        let morx: &[u8] = &[0, 2, 0, 0, 0, 0, 0, 0];
        let mort: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0];
        let gdef: &[u8] = &[0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let tables: [Table<'_>; 4] = [
            (b"Silf", silf),
            (b"morx", morx),
            (b"mort", mort),
            (b"GDEF", gdef),
        ];
        // Every subset of the four tables, by bitmask.
        for mask in 0u8..16 {
            let chosen: Vec<Table<'_>> = tables
                .iter()
                .enumerate()
                .filter(|(at, _)| mask & (1 << at) != 0)
                .map(|(_, table)| *table)
                .collect();
            let bytes = directory(&chosen);
            let face = Sfnt::parse(&bytes).expect("a directory parses");
            let layout = crate::Layout::parse(&face);
            let [substitution, kerning] = super::aat_not_run(&face, &layout);
            let shaper = super::Shaper::new(&face);
            if super::graphite_description(&face) {
                assert_eq!(shaper.aat_not_run, [None, None], "mask {mask:04b}");
                assert!(shaper.aat.is_none(), "mask {mask:04b}");
            } else {
                assert_eq!(shaper.aat_not_run, [substitution, None], "mask {mask:04b}");
            }
            assert!(kerning.is_none(), "mask {mask:04b}");
        }
    }
}
