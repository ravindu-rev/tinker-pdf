//! `MATH`, the mathematical typesetting table: the constants a formula is laid
//! out by, what each glyph adds to them, and the larger glyphs and the
//! assemblies a glyph grows by (OpenType 1.9.1, the MATH chapter).
//!
//! The table is three parts, each reached by an offset that may be zero:
//! `MathConstants`, fifty-six numbers for the whole face; `MathGlyphInfo`, the
//! italics correction, the top accent attachment, the extended shapes and the
//! corner kerning of single glyphs; and `MathVariants`, which says for a glyph
//! that can grow which ready-made glyphs are its larger sizes and which parts
//! build one of any size. What a formula does with them is a layout engine's
//! (`docs/design/mathml.md`); this reads them.
//!
//! Every value is in font design units, or a percentage where the chapter says
//! so, and is read where it stands: nothing is copied out and nothing is
//! allocated. An offset, a count or a range that leaves the table's bytes
//! reads as the value not being there (ruling 1), which is what a face that
//! never stated it says too, and each caller has a fallback for that.
//!
//! A `MathValueRecord` is a value and an offset to a device table, whose
//! corrections are for a display's pixel size — or, in a variable face, for an
//! instance. The value is what is read; no correction is applied.

use crate::sfnt::Sfnt;

/// The table's tag.
const MATH: u32 = u32::from_be_bytes(*b"MATH");

fn be16(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn signed(data: &[u8], at: usize) -> Option<i16> {
    be16(data, at).map(|value| value as i16)
}

/// The table an `Offset16` at `at` points to, from the start of `data`; `None`
/// for the null offset and for one past the end.
fn subtable(data: &[u8], at: usize) -> Option<&[u8]> {
    let offset = usize::from(be16(data, at)?);
    (offset != 0).then(|| data.get(offset..)).flatten()
}

/// A constant of the `MathConstants` table, in the table's own order and by
/// the chapter's own names.
///
/// All but three are lengths in design units. The two `…PercentScaleDown` and
/// `RadicalDegreeBottomRaisePercent` are percentages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[allow(
    missing_docs,
    reason = "each is the chapter's own name for the constant"
)]
pub enum MathConstant {
    ScriptPercentScaleDown,
    ScriptScriptPercentScaleDown,
    DelimitedSubFormulaMinHeight,
    DisplayOperatorMinHeight,
    MathLeading,
    AxisHeight,
    AccentBaseHeight,
    FlattenedAccentBaseHeight,
    SubscriptShiftDown,
    SubscriptTopMax,
    SubscriptBaselineDropMin,
    SuperscriptShiftUp,
    SuperscriptShiftUpCramped,
    SuperscriptBottomMin,
    SuperscriptBaselineDropMax,
    SubSuperscriptGapMin,
    SuperscriptBottomMaxWithSubscript,
    SpaceAfterScript,
    UpperLimitGapMin,
    UpperLimitBaselineRiseMin,
    LowerLimitGapMin,
    LowerLimitBaselineDropMin,
    StackTopShiftUp,
    StackTopDisplayStyleShiftUp,
    StackBottomShiftDown,
    StackBottomDisplayStyleShiftDown,
    StackGapMin,
    StackDisplayStyleGapMin,
    StretchStackTopShiftUp,
    StretchStackBottomShiftDown,
    StretchStackGapAboveMin,
    StretchStackGapBelowMin,
    FractionNumeratorShiftUp,
    FractionNumeratorDisplayStyleShiftUp,
    FractionDenominatorShiftDown,
    FractionDenominatorDisplayStyleShiftDown,
    FractionNumeratorGapMin,
    FractionNumDisplayStyleGapMin,
    FractionRuleThickness,
    FractionDenominatorGapMin,
    FractionDenomDisplayStyleGapMin,
    SkewedFractionHorizontalGap,
    SkewedFractionVerticalGap,
    OverbarVerticalGap,
    OverbarRuleThickness,
    OverbarExtraAscender,
    UnderbarVerticalGap,
    UnderbarRuleThickness,
    UnderbarExtraDescender,
    RadicalVerticalGap,
    RadicalDisplayStyleVerticalGap,
    RadicalRuleThickness,
    RadicalExtraAscender,
    RadicalKernBeforeDegree,
    RadicalKernAfterDegree,
    RadicalDegreeBottomRaisePercent,
}

impl MathConstant {
    /// Every constant, in the table's order.
    pub const ALL: [MathConstant; 56] = [
        MathConstant::ScriptPercentScaleDown,
        MathConstant::ScriptScriptPercentScaleDown,
        MathConstant::DelimitedSubFormulaMinHeight,
        MathConstant::DisplayOperatorMinHeight,
        MathConstant::MathLeading,
        MathConstant::AxisHeight,
        MathConstant::AccentBaseHeight,
        MathConstant::FlattenedAccentBaseHeight,
        MathConstant::SubscriptShiftDown,
        MathConstant::SubscriptTopMax,
        MathConstant::SubscriptBaselineDropMin,
        MathConstant::SuperscriptShiftUp,
        MathConstant::SuperscriptShiftUpCramped,
        MathConstant::SuperscriptBottomMin,
        MathConstant::SuperscriptBaselineDropMax,
        MathConstant::SubSuperscriptGapMin,
        MathConstant::SuperscriptBottomMaxWithSubscript,
        MathConstant::SpaceAfterScript,
        MathConstant::UpperLimitGapMin,
        MathConstant::UpperLimitBaselineRiseMin,
        MathConstant::LowerLimitGapMin,
        MathConstant::LowerLimitBaselineDropMin,
        MathConstant::StackTopShiftUp,
        MathConstant::StackTopDisplayStyleShiftUp,
        MathConstant::StackBottomShiftDown,
        MathConstant::StackBottomDisplayStyleShiftDown,
        MathConstant::StackGapMin,
        MathConstant::StackDisplayStyleGapMin,
        MathConstant::StretchStackTopShiftUp,
        MathConstant::StretchStackBottomShiftDown,
        MathConstant::StretchStackGapAboveMin,
        MathConstant::StretchStackGapBelowMin,
        MathConstant::FractionNumeratorShiftUp,
        MathConstant::FractionNumeratorDisplayStyleShiftUp,
        MathConstant::FractionDenominatorShiftDown,
        MathConstant::FractionDenominatorDisplayStyleShiftDown,
        MathConstant::FractionNumeratorGapMin,
        MathConstant::FractionNumDisplayStyleGapMin,
        MathConstant::FractionRuleThickness,
        MathConstant::FractionDenominatorGapMin,
        MathConstant::FractionDenomDisplayStyleGapMin,
        MathConstant::SkewedFractionHorizontalGap,
        MathConstant::SkewedFractionVerticalGap,
        MathConstant::OverbarVerticalGap,
        MathConstant::OverbarRuleThickness,
        MathConstant::OverbarExtraAscender,
        MathConstant::UnderbarVerticalGap,
        MathConstant::UnderbarRuleThickness,
        MathConstant::UnderbarExtraDescender,
        MathConstant::RadicalVerticalGap,
        MathConstant::RadicalDisplayStyleVerticalGap,
        MathConstant::RadicalRuleThickness,
        MathConstant::RadicalExtraAscender,
        MathConstant::RadicalKernBeforeDegree,
        MathConstant::RadicalKernAfterDegree,
        MathConstant::RadicalDegreeBottomRaisePercent,
    ];

    /// Where the constant stands in the table: two percentages and two
    /// heights of two bytes each, fifty-one value records of four, and a last
    /// percentage.
    fn offset(self) -> usize {
        const RECORDS: usize = 4;
        match self as usize {
            plain @ 0..=RECORDS => plain * 2,
            record => RECORDS * 2 + (record - RECORDS) * 4,
        }
    }
}

/// The direction a glyph grows in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GrowthAxis {
    /// Taller: a fence, a radical, a summation.
    Vertical,
    /// Wider: an arrow, a brace over a row, an accent over several letters.
    Horizontal,
}

/// A corner of a glyph, for the kerning of what is set there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KernCorner {
    /// Where a base's superscript is.
    TopRight,
    /// Where a base's superscript before it is.
    TopLeft,
    /// Where a base's subscript is.
    BottomRight,
    /// Where a base's subscript before it is.
    BottomLeft,
}

/// A face's `MATH` table.
#[derive(Clone, Copy, Debug)]
pub struct MathTable<'a> {
    data: &'a [u8],
}

impl<'a> MathTable<'a> {
    /// The table, from its bytes: a header of major version 1. A later minor
    /// version is read as this one, which the format promises it extends.
    #[must_use]
    pub fn parse(data: &'a [u8]) -> Option<MathTable<'a>> {
        // The header's five fields, the last the offset to `MathVariants`.
        (be16(data, 0)? == 1 && data.len() >= 10).then_some(MathTable { data })
    }

    /// The `MATH` table of a face, where it has one that reads.
    #[must_use]
    pub fn of(face: &Sfnt<'a>) -> Option<MathTable<'a>> {
        MathTable::parse(face.table(MATH)?)
    }

    fn constants(&self) -> Option<&'a [u8]> {
        subtable(self.data, 4)
    }

    fn glyph_info(&self) -> Option<&'a [u8]> {
        subtable(self.data, 6)
    }

    fn variants(&self) -> Option<&'a [u8]> {
        subtable(self.data, 8)
    }

    /// One constant, in design units or as a percentage (*MathConstants
    /// table*).
    #[must_use]
    pub fn constant(&self, constant: MathConstant) -> Option<i32> {
        let table = self.constants()?;
        let at = constant.offset();
        match constant {
            // `UFWORD`, where the rest are signed.
            MathConstant::DelimitedSubFormulaMinHeight | MathConstant::DisplayOperatorMinHeight => {
                be16(table, at).map(i32::from)
            }
            _ => signed(table, at).map(i32::from),
        }
    }

    /// How far a slanted glyph leans past its advance (*MathItalicsCorrectionInfo
    /// table*). `None` for a glyph the table does not cover, whose correction
    /// is zero.
    #[must_use]
    pub fn italics_correction(&self, glyph: u16) -> Option<i16> {
        covered_value(subtable(self.glyph_info()?, 0)?, glyph)
    }

    /// Where along its advance an accent over the glyph is centred
    /// (*MathTopAccentAttachment table*). `None` for a glyph the table does
    /// not cover, whose own middle is used.
    #[must_use]
    pub fn top_accent_attachment(&self, glyph: u16) -> Option<i16> {
        covered_value(subtable(self.glyph_info()?, 2)?, glyph)
    }

    /// Whether the glyph is a tall variant whose scripts are placed by its ink
    /// (*ExtendedShapeCoverage table*).
    #[must_use]
    pub fn is_extended_shape(&self, glyph: u16) -> bool {
        self.glyph_info()
            .and_then(|info| subtable(info, 4))
            .is_some_and(|coverage| coverage_index(coverage, glyph).is_some())
    }

    /// The kerning of what stands at a corner of the glyph, `height` above its
    /// baseline in design units (*MathKern table*). `None` where the face
    /// states none, which is no kerning.
    ///
    /// The heights divide the glyph into ranges, each closed below: the value
    /// is that of the first range for a height under them all and of the last
    /// for one at or over the highest.
    #[must_use]
    pub fn kern(&self, glyph: u16, corner: KernCorner, height: i32) -> Option<i16> {
        let info = subtable(self.glyph_info()?, 6)?;
        let index = coverage_index(subtable(info, 0)?, glyph)?;
        if index >= usize::from(be16(info, 2)?) {
            return None;
        }
        let corner = match corner {
            KernCorner::TopRight => 0,
            KernCorner::TopLeft => 1,
            KernCorner::BottomRight => 2,
            KernCorner::BottomLeft => 3,
        };
        let kern = subtable(info, 4 + index * 8 + corner * 2)?;
        let count = usize::from(be16(kern, 0)?);
        // Sorted from lowest to highest, so what is passed over is a prefix.
        let (mut low, mut high) = (0usize, count);
        while low < high {
            let middle = low + (high - low) / 2;
            if i32::from(signed(kern, 2 + middle * 4)?) <= height {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        signed(kern, 2 + (count + low) * 4)
    }

    /// By how much two parts of an assembly overlap at the least, in design
    /// units (*MathVariants table*).
    #[must_use]
    pub fn min_connector_overlap(&self) -> Option<u16> {
        be16(self.variants()?, 0)
    }

    /// How the glyph grows along `axis` (*MathGlyphConstruction table*).
    /// `None` for a glyph that does not.
    #[must_use]
    pub fn construction(&self, glyph: u16, axis: GrowthAxis) -> Option<GlyphConstruction<'a>> {
        let table = self.variants()?;
        let vertical = usize::from(be16(table, 6)?);
        let (coverage, count, first) = match axis {
            GrowthAxis::Vertical => (2, vertical, 10),
            GrowthAxis::Horizontal => (4, usize::from(be16(table, 8)?), 10 + vertical * 2),
        };
        let index = coverage_index(subtable(table, coverage)?, glyph)?;
        (index < count)
            .then(|| subtable(table, first + index * 2))
            .flatten()
            .map(|data| GlyphConstruction { data })
    }
}

/// How one glyph grows: by ready-made larger glyphs, and by an assembly of
/// parts past the largest of them.
#[derive(Clone, Copy, Debug)]
pub struct GlyphConstruction<'a> {
    data: &'a [u8],
}

/// A ready-made size of a glyph (*MathGlyphVariantRecord*).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphVariant {
    /// The glyph.
    pub glyph: u16,
    /// Its measure along the axis the glyph grows in, in design units.
    pub advance: u16,
}

impl<'a> GlyphConstruction<'a> {
    /// The ready-made sizes, as the face lists them: smallest first.
    pub fn variants(&self) -> impl Iterator<Item = GlyphVariant> + 'a {
        let data = self.data;
        let count = usize::from(be16(data, 2).unwrap_or(0));
        (0..count).map_while(move |at| {
            Some(GlyphVariant {
                glyph: be16(data, 4 + at * 4)?,
                advance: be16(data, 6 + at * 4)?,
            })
        })
    }

    /// The parts a glyph of any size is built from, where the face states
    /// them. Whether they build one is the caller's to check.
    #[must_use]
    pub fn assembly(&self) -> Option<GlyphAssembly<'a>> {
        let data = subtable(self.data, 0)?;
        let count = usize::from(be16(data, 4)?);
        // The records have to be there: an assembly missing its last part
        // draws another shape.
        data.get(..6 + count * 10)
            .map(|data| GlyphAssembly { data })
    }
}

/// The parts a glyph of any size is built from (*GlyphAssembly table*).
#[derive(Clone, Copy, Debug)]
pub struct GlyphAssembly<'a> {
    /// The header and the whole of the part records.
    data: &'a [u8],
}

/// One part of an assembly (*GlyphPart record*), its lengths in design units
/// along the axis the assembly grows in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphPart {
    /// The glyph.
    pub glyph: u16,
    /// How much of the part's start — its left or its bottom end — is the
    /// straight bar that overlaps the part before it.
    pub start_connector: u16,
    /// The same of its other end.
    pub end_connector: u16,
    /// The part's whole measure.
    pub full_advance: u16,
    /// Whether the part may be repeated, or left out.
    pub extender: bool,
}

impl<'a> GlyphAssembly<'a> {
    /// The italics correction of what is built, whatever its size.
    #[must_use]
    pub fn italics_correction(&self) -> i16 {
        signed(self.data, 0).unwrap_or(0)
    }

    /// The parts, from left to right or from bottom to top.
    pub fn parts(&self) -> impl ExactSizeIterator<Item = GlyphPart> + Clone + 'a {
        self.data[6..].chunks_exact(10).map(|record| {
            let field = |at: usize| u16::from_be_bytes([record[at], record[at + 1]]);
            GlyphPart {
                glyph: field(0),
                start_connector: field(2),
                end_connector: field(4),
                full_advance: field(6),
                extender: field(8) & 0x0001 != 0,
            }
        })
    }
}

/// The value a table of values by coverage gives a glyph: an offset to the
/// coverage, a count, and a value record for each covered glyph.
fn covered_value(table: &[u8], glyph: u16) -> Option<i16> {
    let index = coverage_index(subtable(table, 0)?, glyph)?;
    (index < usize::from(be16(table, 2)?))
        .then(|| signed(table, 4 + index * 4))
        .flatten()
}

/// A glyph's index in a coverage table (OpenType Layout common table formats,
/// *Coverage table*): a sorted list of glyphs, or sorted ranges of them each
/// with the index its first glyph has.
fn coverage_index(coverage: &[u8], glyph: u16) -> Option<usize> {
    let count = usize::from(be16(coverage, 2)?);
    match be16(coverage, 0)? {
        1 => search(count, |at| {
            let listed = be16(coverage, 4 + at * 2)?;
            Some(listed.cmp(&glyph))
        }),
        2 => {
            let at = search(count, |at| {
                let (first, last) = (be16(coverage, 4 + at * 6)?, be16(coverage, 6 + at * 6)?);
                Some(if last < glyph {
                    core::cmp::Ordering::Less
                } else if first > glyph {
                    core::cmp::Ordering::Greater
                } else {
                    core::cmp::Ordering::Equal
                })
            })?;
            let first = be16(coverage, 4 + at * 6)?;
            let index = be16(coverage, 8 + at * 6)?;
            Some(usize::from(index) + usize::from(glyph.checked_sub(first)?))
        }
        _ => None,
    }
}

/// A binary search over `count` records read in place. `None` where nothing
/// matches, and where a record is not there to read.
fn search(count: usize, compare: impl Fn(usize) -> Option<core::cmp::Ordering>) -> Option<usize> {
    let (mut low, mut high) = (0usize, count);
    while low < high {
        let middle = low + (high - low) / 2;
        match compare(middle)? {
            core::cmp::Ordering::Equal => return Some(middle),
            core::cmp::Ordering::Less => low = middle + 1,
            core::cmp::Ordering::Greater => high = middle,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(values: &[i32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| (*value as u16).to_be_bytes())
            .collect()
    }

    /// The constants stand where the chapter's field table puts them.
    #[test]
    fn each_constant_has_the_offset_its_fields_add_up_to() {
        for (index, constant) in MathConstant::ALL.into_iter().enumerate() {
            assert_eq!(constant as usize, index, "{constant:?} is out of order");
        }
        let at = |constant: MathConstant| constant.offset();
        assert_eq!(at(MathConstant::ScriptPercentScaleDown), 0);
        assert_eq!(at(MathConstant::DisplayOperatorMinHeight), 6);
        assert_eq!(at(MathConstant::MathLeading), 8);
        assert_eq!(at(MathConstant::AxisHeight), 12);
        assert_eq!(at(MathConstant::RadicalKernAfterDegree), 8 + 50 * 4);
        assert_eq!(at(MathConstant::RadicalDegreeBottomRaisePercent), 212);
    }

    /// A coverage table of each format, asked for what it holds, what lies
    /// between, and what lies outside.
    #[test]
    fn coverage_is_read_in_both_formats() {
        let listed = words(&[1, 3, 5, 9, 12]);
        for (glyph, index) in [(5, Some(0)), (9, Some(1)), (12, Some(2))] {
            assert_eq!(coverage_index(&listed, glyph), index);
        }
        for glyph in [0, 4, 6, 11, 13, u16::MAX] {
            assert_eq!(coverage_index(&listed, glyph), None, "glyph {glyph}");
        }
        let ranges = words(&[2, 2, 5, 7, 0, 20, 21, 3]);
        for (glyph, index) in [(5, 0), (7, 2), (20, 3), (21, 4)] {
            assert_eq!(coverage_index(&ranges, glyph), Some(index));
        }
        for glyph in [4, 8, 19, 22] {
            assert_eq!(coverage_index(&ranges, glyph), None, "glyph {glyph}");
        }
        assert_eq!(coverage_index(&words(&[3, 1, 5]), 5), None, "no format 3");
        assert_eq!(coverage_index(&words(&[1, 9, 5]), 9), None, "cut short");
    }

    /// A `MATH` table holding a glyph info table and nothing else, its kern
    /// info covering glyph 7 with the four corners given, each a list of
    /// heights and one value more.
    fn kerned(corners: [Option<(&[i32], &[i32])>; 4]) -> Vec<u8> {
        // Header, then MathGlyphInfo at 10, MathKernInfo 8 after it.
        let mut data = words(&[1, 0, 0, 10, 0, 0, 0, 0, 8]);
        let mut info = words(&[12, 1, 0, 0, 0, 0]);
        info.extend(words(&[1, 1, 7]));
        for (at, corner) in corners.into_iter().enumerate() {
            let Some((heights, values)) = corner else {
                continue;
            };
            assert_eq!(values.len(), heights.len() + 1);
            let offset = (info.len() as u16).to_be_bytes();
            info[4 + at * 2..6 + at * 2].copy_from_slice(&offset);
            info.extend(words(&[heights.len() as i32]));
            for value in heights.iter().chain(values) {
                info.extend(words(&[*value, 0]));
            }
        }
        data.extend(info);
        data
    }

    /// The rule of the *MathKern table*, at a boundary, between two and past
    /// either end; a corner with no table, and a glyph with none at all.
    #[test]
    fn kerning_reads_its_heights_and_values() {
        let data = kerned([
            Some((&[-100, 200], &[-5, 10, 30])),
            None,
            Some((&[], &[-40])),
            Some((&[0], &[1, 2])),
        ]);
        let table = MathTable::parse(&data).expect("version 1");
        let top_right = |height| table.kern(7, KernCorner::TopRight, height);
        assert_eq!(top_right(-101), Some(-5));
        assert_eq!(top_right(-100), Some(10), "a range is closed below");
        assert_eq!(top_right(199), Some(10));
        assert_eq!(top_right(200), Some(30));
        assert_eq!(top_right(i32::MAX), Some(30));
        assert_eq!(top_right(i32::MIN), Some(-5));
        assert_eq!(table.kern(7, KernCorner::TopLeft, 0), None);
        assert_eq!(table.kern(7, KernCorner::BottomRight, 9), Some(-40));
        assert_eq!(table.kern(7, KernCorner::BottomLeft, -1), Some(1));
        assert_eq!(table.kern(7, KernCorner::BottomLeft, 0), Some(2));
        assert_eq!(table.kern(8, KernCorner::TopRight, 0), None);

        // And every table cut out of this one reads or does not.
        for end in 0..data.len() {
            if let Some(cut) = MathTable::parse(&data[..end]) {
                for corner in [
                    KernCorner::TopRight,
                    KernCorner::TopLeft,
                    KernCorner::BottomRight,
                    KernCorner::BottomLeft,
                ] {
                    let whole = table.kern(7, corner, 0);
                    let read = cut.kern(7, corner, 0);
                    assert!(read.is_none() || read == whole, "{corner:?} at {end}");
                }
            }
        }
    }

    #[test]
    fn another_major_version_is_not_this_table() {
        assert!(MathTable::parse(&words(&[2, 0, 10, 10, 10])).is_none());
        assert!(MathTable::parse(&words(&[1, 0, 10, 10])).is_none());
        let bare = words(&[1, 1, 0, 0, 0]);
        let table = MathTable::parse(&bare).expect("minor versions extend");
        assert_eq!(table.constant(MathConstant::AxisHeight), None);
        assert_eq!(table.italics_correction(0), None);
        assert_eq!(table.top_accent_attachment(0), None);
        assert!(!table.is_extended_shape(0));
        assert_eq!(table.min_connector_overlap(), None);
        assert!(table.construction(0, GrowthAxis::Vertical).is_none());
    }
}
