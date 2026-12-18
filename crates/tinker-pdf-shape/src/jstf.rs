//! `JSTF`: a face's justification suggestions, read.
//!
//! ISO/IEC 14496-22's justification table, as OpenType 1.9.1 publishes its
//! `JSTF` chapter: scripts, each with its extender glyphs — the kashidas of
//! Arabic — and its language systems, each a list of **priorities**, the
//! first the least obtrusive suggestion. A priority is ten offsets: for
//! shrinkage and for extension, the `GSUB` and the `GPOS` lookups to enable
//! and to disable, as indices into those tables' `LookupList`s, and a
//! `JstfMax` of lookups of the `GPOS` form whose values are the most a glyph
//! may move. `docs/design/shaping.md`, *Justification*, says how a justify
//! call applies them; this module only reads them.
//!
//! Every structure is a view over the table's bytes, as the rest of the
//! crate's tables are (`read::Bytes`): nothing is copied, every offset is
//! measured from the table that holds it, a NULL offset is an absent table,
//! and an offset past the end, a count past its bytes or a major version
//! other than 1 answers `None` rather than reading anything (ruling 1).
//!
//! `crate::Shaper::justify` applies them, and the parts of that call that
//! read nothing but this table and a positioned buffer are here: a
//! priority's changes to a run's plan, lookup by lookup ([`LookupChanges`]),
//! and a `JstfMax`'s adjustments scaled to the width a run has left
//! ([`scale_to`]).

use std::sync::Arc;

use crate::apply::LookupIndex;
use crate::buffer::Buffer;
use crate::common::{Lookup, LookupList, Tag};
use crate::read::Bytes;
use crate::Table;

/// Shrinking a line or extending it: which half of a priority is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Making the run shorter.
    Shrinkage,
    /// Making the run longer.
    Extension,
}

/// Whether a modification list's lookups are switched on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Change {
    /// The lookups are applied, where the plan does not already.
    Enable,
    /// The lookups are taken out of the plan.
    Disable,
}

/// A face's `JSTF` table.
#[derive(Clone, Copy, Debug)]
pub struct Jstf<'a> {
    data: Bytes<'a>,
}

impl<'a> Jstf<'a> {
    /// The table, if its header is whole and its major version is 1, the
    /// only one the chapter defines.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let data = Bytes::new(bytes);
        let major = data.u16(0)?;
        data.u16(2)?;
        data.u16(4)?;
        (major == 1).then_some(Self { data })
    }

    /// The minor version.
    #[must_use]
    pub fn minor_version(&self) -> u16 {
        self.data.u16(2).unwrap_or(0)
    }

    /// How many script records the table declares.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.data.u16(4).unwrap_or(0))
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The tag of script record `index`.
    #[must_use]
    pub fn tag(&self, index: usize) -> Option<Tag> {
        if index >= self.len() {
            return None;
        }
        let at = 6usize.checked_add(index.checked_mul(6)?)?;
        Some(Tag(self.data.u32(at)?))
    }

    /// Script record `index`'s table.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<JstfScript<'a>> {
        if index >= self.len() {
            return None;
        }
        let at = 6usize.checked_add(index.checked_mul(6)?)?;
        Some(JstfScript {
            data: self.data.offset16(at.checked_add(4)?)?,
        })
    }

    /// The script with this tag: the first record carrying it.
    #[must_use]
    pub fn find(&self, tag: Tag) -> Option<JstfScript<'a>> {
        (0..self.len())
            .find(|index| self.tag(*index) == Some(tag))
            .and_then(|index| self.get(index))
    }
}

/// One script's justification data: its extender glyphs and its language
/// systems.
#[derive(Clone, Copy, Debug)]
pub struct JstfScript<'a> {
    data: Bytes<'a>,
}

impl<'a> JstfScript<'a> {
    /// The extender glyphs a client may insert to lengthen a line — the
    /// kashidas, where the script has them. `None` for a NULL offset.
    #[must_use]
    pub fn extender_glyphs(&self) -> Option<ExtenderGlyphs<'a>> {
        let data = self.data.offset16(0)?;
        data.u16(0)?;
        Some(ExtenderGlyphs { data })
    }

    /// The language system that applies where no record names the text's
    /// language. `None` for a NULL offset.
    #[must_use]
    pub fn default_lang_sys(&self) -> Option<JstfLangSys<'a>> {
        let data = self.data.offset16(2)?;
        data.u16(0)?;
        Some(JstfLangSys { data })
    }

    /// How many language system records the script declares.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.data.u16(4).unwrap_or(0))
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The tag of language system record `index`.
    #[must_use]
    pub fn tag(&self, index: usize) -> Option<Tag> {
        if index >= self.len() {
            return None;
        }
        let at = 6usize.checked_add(index.checked_mul(6)?)?;
        Some(Tag(self.data.u32(at)?))
    }

    /// Language system record `index`'s table.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<JstfLangSys<'a>> {
        if index >= self.len() {
            return None;
        }
        let at = 6usize.checked_add(index.checked_mul(6)?)?;
        let data = self.data.offset16(at.checked_add(4)?)?;
        data.u16(0)?;
        Some(JstfLangSys { data })
    }

    /// The language system for a language: its record's where the script
    /// has one for the tag, the default where it has none or no tag is
    /// given.
    #[must_use]
    pub fn lang_sys(&self, tag: Option<Tag>) -> Option<JstfLangSys<'a>> {
        if let Some(tag) = tag {
            if let Some(index) = (0..self.len()).find(|index| self.tag(*index) == Some(tag)) {
                return self.get(index);
            }
        }
        self.default_lang_sys()
    }
}

/// A script's extender glyphs, in the order the table lists them —
/// increasing glyph id, the chapter says, which is not relied on.
#[derive(Clone, Copy, Debug)]
pub struct ExtenderGlyphs<'a> {
    data: Bytes<'a>,
}

impl ExtenderGlyphs<'_> {
    /// How many glyphs the table declares.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.data.u16(0).unwrap_or(0))
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Glyph `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<u16> {
        if index >= self.len() {
            return None;
        }
        self.data.u16_at(2, index)
    }
}

/// One language system's justification suggestions, in priority order.
#[derive(Clone, Copy, Debug)]
pub struct JstfLangSys<'a> {
    data: Bytes<'a>,
}

impl<'a> JstfLangSys<'a> {
    /// How many priorities the language system declares.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.data.u16(0).unwrap_or(0))
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Priority `index`, the first the least obtrusive. `None` for a NULL
    /// offset or one past the table.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<JstfPriority<'a>> {
        if index >= self.len() {
            return None;
        }
        let data = self.data.offset16_at(2, index)?;
        // The ten offsets, so that every accessor below reads inside it.
        data.u16(18)?;
        Some(JstfPriority { data })
    }
}

/// One priority: for shrinkage and for extension, the lookups to enable and
/// to disable in each of `GSUB` and `GPOS`, and the `JstfMax` lookups.
#[derive(Clone, Copy, Debug)]
pub struct JstfPriority<'a> {
    data: Bytes<'a>,
}

impl<'a> JstfPriority<'a> {
    /// Where a mode's five offsets begin: `gsubShrinkageEnableOffset` for
    /// shrinkage, `gsubExtensionEnableOffset` for extension.
    const fn base(mode: Mode) -> usize {
        match mode {
            Mode::Shrinkage => 0,
            Mode::Extension => 10,
        }
    }

    /// The modification list for one mode, table and change: the chapter's
    /// `gsubShrinkageEnable` … `gposExtensionDisable`. `None` for a NULL
    /// offset, one past the table, or a list whose count is not there.
    #[must_use]
    pub fn mod_list(&self, mode: Mode, table: Table, change: Change) -> Option<JstfModList<'a>> {
        let within = match (table, change) {
            (Table::Gsub, Change::Enable) => 0,
            (Table::Gsub, Change::Disable) => 2,
            (Table::Gpos, Change::Enable) => 4,
            (Table::Gpos, Change::Disable) => 6,
        };
        let data = self.data.offset16(Self::base(mode) + within)?;
        data.u16(0)?;
        Some(JstfModList { data })
    }

    /// The `JstfMax` for one mode: `shrinkageJstfMax` or `extensionJstfMax`.
    /// `None` for a NULL offset, one past the table, or a table whose count
    /// is not there.
    #[must_use]
    pub fn max(&self, mode: Mode) -> Option<JstfMax<'a>> {
        let data = self.data.offset16(Self::base(mode) + 8)?;
        data.u16(0)?;
        Some(JstfMax { data })
    }
}

/// A list of lookup indices into the `GSUB` or the `GPOS` `LookupList`.
#[derive(Clone, Copy, Debug)]
pub struct JstfModList<'a> {
    data: Bytes<'a>,
}

impl JstfModList<'_> {
    /// How many lookups the list declares.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.data.u16(0).unwrap_or(0))
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lookup index `index`.
    #[must_use]
    pub fn lookup(&self, index: usize) -> Option<u16> {
        if index >= self.len() {
            return None;
        }
        self.data.u16_at(2, index)
    }
}

/// A `JstfMax`: lookups of the `GPOS` form, in the `JSTF` table itself,
/// whose values are the most a glyph may be moved.
#[derive(Clone, Copy, Debug)]
pub struct JstfMax<'a> {
    data: Bytes<'a>,
}

impl<'a> JstfMax<'a> {
    /// How many lookups the table declares.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.data.u16(0).unwrap_or(0))
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lookup `index`, measured from the `JstfMax` table; `None` for a NULL
    /// offset, one past the table, or a lookup whose header is not there.
    #[must_use]
    pub fn lookup(&self, index: usize) -> Option<Lookup<'a>> {
        if index >= self.len() {
            return None;
        }
        let data = self.data.offset16_at(2, index)?;
        // `lookupType`, `lookupFlag` and `subTableCount`.
        data.u16(4)?;
        Some(Lookup::new(data))
    }

    /// The table read as the lookup list it is laid out as — a count and
    /// that many `Offset16`s, each from the table's start — so the lookup
    /// runner runs its lookups by their indices in it.
    pub(crate) const fn lookups(&self) -> LookupList<'a> {
        LookupList::new(self.data)
    }
}

/// What one `JSTF` priority changes in a run's plan, lookup by lookup
/// (`docs/design/shaping.md`, *The justify call*): for each of `GSUB` and
/// `GPOS`, the lookups its modification lists enable and those they disable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LookupChanges {
    /// `GSUB`'s.
    pub(crate) gsub: Changes,
    /// `GPOS`'s.
    pub(crate) gpos: Changes,
}

impl LookupChanges {
    /// `priority`'s changes for `mode`, its lists read against lookup lists
    /// of `gsub` and `gpos` lookups: a lookup index past its table's list
    /// changes nothing, and is dropped here.
    pub(crate) fn of(priority: &JstfPriority<'_>, mode: Mode, gsub: usize, gpos: usize) -> Self {
        Self {
            gsub: Changes::of(priority, mode, Table::Gsub, gsub),
            gpos: Changes::of(priority, mode, Table::Gpos, gpos),
        }
    }

    /// Whether the priority changes no lookup of the plan's.
    pub(crate) fn is_empty(&self) -> bool {
        self.gsub.is_empty() && self.gpos.is_empty()
    }
}

/// A stage's `(lookup, mask)` pairs and, where the stage has them, each
/// one's coverage index, in the same order.
pub(crate) type StageLookups = (Vec<(u16, u32)>, Vec<Option<Arc<LookupIndex>>>);

/// One table's half of a priority's changes: the lookups it enables and the
/// lookups it disables, each list ascending and each lookup in it once, a
/// lookup both enable and disable name disabled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Changes {
    enable: Vec<u16>,
    disable: Vec<u16>,
}

impl Changes {
    /// `priority`'s two lists of `table` for `mode`, each index under
    /// `count`, the size of the table's lookup list.
    fn of(priority: &JstfPriority<'_>, mode: Mode, table: Table, count: usize) -> Self {
        let read = |change: Change| -> Vec<u16> {
            let mut lookups: Vec<u16> = priority
                .mod_list(mode, table, change)
                .map(|list| {
                    (0..list.len())
                        .filter_map(|at| list.lookup(at))
                        .filter(|lookup| usize::from(*lookup) < count)
                        .collect()
                })
                .unwrap_or_default();
            crate::sort::ascending(&mut lookups);
            lookups.dedup();
            lookups
        };
        let disable = read(Change::Disable);
        let mut enable = read(Change::Enable);
        enable.retain(|lookup| disable.binary_search(lookup).is_err());
        Self { enable, disable }
    }

    /// Whether the half changes nothing.
    fn is_empty(&self) -> bool {
        self.enable.is_empty() && self.disable.is_empty()
    }

    /// A stage's lookups — `(lookup, mask)` pairs in lookup-list order, and
    /// each one's coverage index where the stage has them — with the changes
    /// made: every disabled lookup out, and, where the stage is the one that
    /// takes `adds`, each enabled lookup neither the stage nor the stages
    /// before it (`planned`) run put in, reaching every glyph, in its place
    /// in lookup-list order, with no index.
    pub(crate) fn apply(
        &self,
        lookups: &[(u16, u32)],
        covered: &[Option<Arc<LookupIndex>>],
        adds: bool,
        planned: &[u16],
    ) -> StageLookups {
        let indexed = covered.len() == lookups.len();
        // Each pair kept, with the place its index had in `covered`.
        let mut kept: Vec<((u16, u32), Option<usize>)> = lookups
            .iter()
            .enumerate()
            .filter(|(_, (lookup, _))| self.disable.binary_search(lookup).is_err())
            .map(|(at, pair)| (*pair, Some(at)))
            .collect();
        if adds {
            for lookup in &self.enable {
                let runs = planned.contains(lookup) || kept.iter().any(|((at, _), _)| at == lookup);
                if !runs {
                    kept.push(((*lookup, Buffer::GLOBAL), None));
                }
            }
            crate::sort::by_key(&mut kept, |((lookup, _), _)| *lookup);
        }
        let changed: Vec<(u16, u32)> = kept.iter().map(|(pair, _)| *pair).collect();
        let indexes = if indexed {
            kept.iter()
                .map(|(_, from)| from.and_then(|at| covered.get(at).cloned().flatten()))
                .collect()
        } else {
            Vec::new()
        };
        (changed, indexes)
    }
}

/// A `JstfMax`'s adjustments scaled to the width a run has left
/// (`docs/design/shaping.md`, *The justify call*, step 3): "a
/// text-processing client may choose to adjust a glyph's positioning by any
/// amount from zero to the specified maximum", so where `left` is less than
/// `maximum` — the two of one sign, `maximum` the sum of the advances
/// `counted` keeps — each glyph's four adjustments (`x_advance`,
/// `y_advance`, `x_offset`, `y_offset`) become `adjustment × left ÷
/// maximum`, rounded toward zero, and the units the rounding lost on the
/// advances `counted` keeps are given back one at a time, a unit of `left`'s
/// sign each, to the glyphs whose kept advance was adjusted, in logical
/// order. The advances counted then sum to `left` exactly: each rounding
/// loses less than a unit, so fewer units are lost than there are adjusted
/// glyphs to take them.
pub(crate) fn scale_to(adjustments: &mut [[i32; 4]], counted: &[bool], left: i32, maximum: i32) {
    if maximum == 0 {
        return;
    }
    let (left64, maximum64) = (i64::from(left), i64::from(maximum));
    // Which kept advances the maximum adjusted, read before the scaling,
    // which may round a small one to nothing.
    let adjusted: Vec<bool> = adjustments
        .iter()
        .enumerate()
        .map(|(at, adjustment)| counted.get(at).copied().unwrap_or(false) && adjustment[0] != 0)
        .collect();
    let mut sum = 0i64;
    for (at, adjustment) in adjustments.iter_mut().enumerate() {
        for value in adjustment.iter_mut() {
            // `left` is under `maximum` in size and of its sign, so the
            // quotient is under the value in size and inside `i32`.
            *value = i32::try_from(i64::from(*value) * left64 / maximum64).unwrap_or(0);
        }
        if counted.get(at).copied().unwrap_or(false) {
            sum += i64::from(adjustment[0]);
        }
    }
    let lost = left64 - sum;
    let unit = i32::try_from(lost.signum()).unwrap_or(0);
    let mut owed = lost.unsigned_abs();
    for (adjustment, adjusted) in adjustments.iter_mut().zip(&adjusted) {
        if owed == 0 {
            break;
        }
        if *adjusted {
            adjustment[0] = adjustment[0].saturating_add(unit);
            owed -= 1;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many times the running test's justify calls re-shaped a run for a
    /// priority: the guard of "at most one re-shape a priority".
    static RESHAPES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// Counts one re-shape for a priority, under `cfg(test)`.
#[cfg(test)]
pub(crate) fn count_reshape() {
    RESHAPES.with(|count| count.set(count.get().saturating_add(1)));
}

/// The re-shapes counted on this thread since it was last asked, and starts
/// the count again.
#[cfg(test)]
pub(crate) fn take_reshapes() -> usize {
    RESHAPES.with(|count| count.replace(0))
}

#[cfg(test)]
mod tests {
    use super::{scale_to, take_reshapes};
    use crate::bidi::{BaseDirection, Paragraph};
    use crate::shape::{itemize, Shaper};

    fn be(values: &[u16]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }

    /// A face of one glyph, `a`, 500 wide at 1000 units to the em, whose
    /// `GPOS` holds one lookup no feature names — `a` widened by 100 — and
    /// whose `JSTF` gives `DFLT` a default language system of `priorities`
    /// priorities, each `true` one enabling that lookup and each `false` one
    /// suggesting nothing.
    fn face(priorities: &[bool]) -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        let hmtx = be(&[500, 0, 500, 0]);
        let mut cmap = be(&[0, 1, 3, 10, 0, 12, 12, 0]);
        cmap.extend(28u32.to_be_bytes());
        cmap.extend(0u32.to_be_bytes());
        cmap.extend(1u32.to_be_bytes());
        for value in [u32::from('a'), u32::from('a'), 1] {
            cmap.extend(value.to_be_bytes());
        }
        // ScriptList at 10: `DFLT`, a default language system of no
        // features; FeatureList at 28, empty; LookupList at 30.
        let mut gpos = be(&[1, 0, 10, 28, 30]);
        gpos.extend(be(&[1]));
        gpos.extend_from_slice(b"DFLT");
        gpos.extend(be(&[8, 4, 0, 0, 0xFFFF, 0]));
        gpos.extend(be(&[0]));
        // One `SinglePosFormat1` lookup: `a`'s `XAdvance` + 100.
        gpos.extend(be(&[1, 4, 1, 0, 1, 8, 1, 8, 0x0004, 100, 1, 1, 1]));
        let count = u16::try_from(priorities.len()).expect("few");
        let mut lang = be(&[count]);
        let first = 2 + 2 * priorities.len();
        let mut bodies = Vec::new();
        for enables in priorities {
            lang.extend(be(&[u16::try_from(first + bodies.len()).expect("small")]));
            let mut priority = vec![0u16; 10];
            if *enables {
                // `gposExtensionEnableOffset`, to the list after the ten.
                priority[7] = 20;
                bodies.extend(be(&priority));
                bodies.extend(be(&[1, 0]));
            } else {
                bodies.extend(be(&priority));
            }
        }
        lang.extend(bodies);
        let mut jstf = be(&[1, 0, 1]);
        jstf.extend_from_slice(b"DFLT");
        jstf.extend(be(&[12, 0, 6, 0]));
        jstf.extend(lang);
        let tables: [(&[u8; 4], Vec<u8>); 6] = [
            (b"GPOS", gpos),
            (b"JSTF", jstf),
            (b"cmap", cmap),
            (b"head", head),
            (b"hhea", hhea),
            (b"hmtx", hmtx),
        ];
        let mut out = 0x0001_0000u32.to_be_bytes().to_vec();
        out.extend(be(&[6, 0, 0, 0]));
        let mut offset = 12 + 16 * tables.len();
        let mut body = Vec::new();
        for (tag, bytes) in &tables {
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

    /// `a` justified by `width` through `face`: what was taken, by which
    /// priority, and how many times a priority re-shaped the run.
    fn justified(face: &[u8], width: i32) -> (i32, Option<usize>, usize) {
        let sfnt = tinker_pdf_font::Sfnt::parse(face).expect("a face");
        let shaper = Shaper::new(&sfnt);
        let paragraph = Paragraph::new("a", BaseDirection::Auto);
        let runs = itemize("a", &paragraph);
        let shaped = shaper.shape("a", &runs[0]);
        take_reshapes();
        let justified = shaper.justify("a", &runs[0], &shaped, width);
        (justified.taken(), justified.priority(), take_reshapes())
    }

    /// **At most one re-shape a priority**, counted: the first priority that
    /// meets the width is the last re-shaped, a search none meets re-shapes
    /// each priority once, and a priority suggesting nothing is not
    /// re-shaped at all.
    #[test]
    fn a_priority_is_reshaped_at_most_once() {
        let three = face(&[true, true, true]);
        assert_eq!(justified(&three, 100), (100, Some(0), 1));
        // Each passes 50: all three tried, once each, none taken.
        assert_eq!(justified(&three, 50), (0, None, 3));
        // None meets 150: all three tried, the first taking the most.
        assert_eq!(justified(&three, 150), (100, Some(0), 3));
        let quiet_first = face(&[false, true, true]);
        assert_eq!(justified(&quiet_first, 150), (100, Some(1), 2));
        assert_eq!(justified(&quiet_first, 100), (100, Some(1), 1));
        for (priorities, width) in [(&three, 70), (&quiet_first, 300)] {
            let (_, _, reshapes) = justified(priorities, width);
            assert!(reshapes <= 3, "{reshapes} re-shapes for three priorities");
        }
    }

    /// The scaling's arithmetic: each adjustment `× left ÷ maximum` toward
    /// zero, the units lost on the kept advances given back one at a time in
    /// logical order — to a glyph the rounding took to nothing too — and an
    /// advance not kept neither summed nor given a unit.
    #[test]
    fn a_jstf_max_scaled_to_the_width_left_sums_to_it() {
        let mut thirds = [[1, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]];
        scale_to(&mut thirds, &[true, true, true], 2, 3);
        assert_eq!(thirds, [[1, 0, 0, 0], [1, 0, 0, 0], [0, 0, 0, 0]]);
        let mut mixed = [[200, 0, 30, 0], [90, 0, 0, 0], [360, 0, 0, -12]];
        scale_to(&mut mixed, &[true, false, true], 281, 560);
        // 200 × 281 / 560 = 100.4 and 360 × 281 / 560 = 180.6: 280, and the
        // lost unit to the first kept glyph; the uncounted one scaled alone.
        assert_eq!(mixed, [[101, 0, 15, 0], [45, 0, 0, 0], [180, 0, 0, -6]]);
        let mut shrinking = [[-100, 0, 0, 0], [-50, 0, 0, 0]];
        scale_to(&mut shrinking, &[true, true], -100, -150);
        assert_eq!(shrinking[0][0] + shrinking[1][0], -100);
        assert_eq!(shrinking, [[-67, 0, 0, 0], [-33, 0, 0, 0]]);
    }
}
