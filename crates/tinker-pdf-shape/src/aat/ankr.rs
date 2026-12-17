//! The anchor point table, `ankr`: points a `kerx` attachment subtable
//! attaches glyphs by.
//!
//! Apple's *TrueType Reference Manual*, *The 'ankr' table*
//! (`docs/design/shaping.md`, *AAT shaping*, *`kerx`*): "a way to define
//! anchor points—points within the coordinate space of a given glyph
//! independent of the control points used to render the glyph. Anchor points
//! are used in conjunction with the 'kerx'."
//!
//! The header is a `uint16` version, "set to zero", a `uint16` of flags,
//! "currently unused", and two `uint32` offsets from the start of the table:
//! `lookupTableOffset`, "currently this is always 0x0000000C", and
//! `glyphDataTableOffset`. The lookup table is the shared AAT one
//! ([`Lookup`]), whose "Values are two-byte offsets from the beginning of the
//! glyph data table to the data for the given glyph. Because 0 is a valid
//! value for such an offset, glyphs without anchor points must not be included
//! in the lookup table": a glyph the lookup does not cover has none. A glyph's
//! entry is a `uint32` `numPoints` and that many points, "a two-byte signed
//! x-coordinate followed by a two-byte signed y-coordinate", in font units.
//!
//! Every read is `read::Bytes`', so an offset past the table, a count past
//! what it holds or a point past a glyph's entry answers nothing and never
//! panics (ruling 1).

use super::lookup::Lookup;
use crate::common::Tag;
use crate::read::Bytes;

/// `ankr`, as the face's table directory spells it.
pub const ANKR: Tag = Tag::new(b"ankr");

/// The bytes of one anchor point: its `x` and its `y`.
const POINT: usize = 4;

/// An `ankr` table.
#[derive(Clone, Copy, Debug)]
pub struct Ankr<'a> {
    /// The lookup from a glyph to its entry's offset in the glyph data table.
    lookup: Lookup<'a>,
    /// The glyph data table, from its start to the end of the table.
    glyphs: Bytes<'a>,
}

impl<'a> Ankr<'a> {
    /// Reads an `ankr` header and its lookup table: `None` for a version other
    /// than 0, a header that cannot be read, an offset past the table, or a
    /// lookup table that cannot be read.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<Ankr<'a>> {
        let data = Bytes::new(bytes);
        if data.u16(0)? != 0 {
            return None;
        }
        let section = |at: usize| -> Option<Bytes<'a>> {
            let offset = usize::try_from(data.u32(at)?).ok()?;
            data.at(offset)
        };
        let lookup = Lookup::parse(section(4)?.as_slice()).ok()?;
        Some(Ankr {
            lookup,
            glyphs: section(8)?,
        })
    }

    /// How many anchor points `glyph` has: `None` for a glyph the lookup does
    /// not cover, or whose entry the glyph data table does not hold.
    #[must_use]
    pub fn count(&self, glyph: u16) -> Option<u32> {
        self.entry(glyph)?.u32(0)
    }

    /// Anchor point `index` of `glyph`, in font units: `None` for a glyph
    /// with no entry, or an index at or past its `numPoints` or past what the
    /// table holds.
    #[must_use]
    pub fn point(&self, glyph: u16, index: u16) -> Option<[i32; 2]> {
        let entry = self.entry(glyph)?;
        if u32::from(index) >= entry.u32(0)? {
            return None;
        }
        let at = 4usize.checked_add(usize::from(index).checked_mul(POINT)?)?;
        let x = entry.i16(at)?;
        let y = entry.i16(at.checked_add(2)?)?;
        Some([i32::from(x), i32::from(y)])
    }

    /// The glyph data entry of `glyph`, from its `numPoints` on.
    fn entry(&self, glyph: u16) -> Option<Bytes<'a>> {
        let offset = self.lookup.value16(glyph)?;
        self.glyphs.at(usize::from(offset))
    }
}

#[cfg(test)]
mod tests {
    use super::Ankr;

    fn u16s(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// An `ankr` of two glyphs: glyph 3 with points (10, −20) and (30, 40),
    /// glyph 5 with none listed but its entry's zero count, through a format 8
    /// lookup whose glyph 4 is past the data.
    fn table() -> Vec<u8> {
        let mut out = u16s(&[0, 0, 0, 12, 0, 24]);
        // The lookup, format 8: glyphs 3, 4 and 5 at offsets 0, 400 and 12.
        out.extend(u16s(&[8, 3, 3, 0, 400, 12]));
        // The glyph data table.
        out.extend(u16s(&[0, 2]));
        out.extend(10i16.to_be_bytes());
        out.extend((-20i16).to_be_bytes());
        out.extend(30i16.to_be_bytes());
        out.extend(40i16.to_be_bytes());
        out.extend(u16s(&[0, 0]));
        out
    }

    #[test]
    fn a_glyphs_anchor_points_are_its_entrys() {
        let bytes = table();
        let ankr = Ankr::parse(&bytes).expect("readable");
        assert_eq!(ankr.count(3), Some(2));
        assert_eq!(ankr.point(3, 0), Some([10, -20]));
        assert_eq!(ankr.point(3, 1), Some([30, 40]));
        assert_eq!(ankr.point(3, 2), None, "past its count");
        assert_eq!(ankr.count(5), Some(0));
        assert_eq!(ankr.point(5, 0), None, "a glyph of no points");
        assert_eq!(ankr.point(4, 0), None, "an entry past the table");
        assert_eq!(ankr.point(9, 0), None, "a glyph the lookup leaves out");
    }

    #[test]
    fn a_header_that_cannot_be_read_is_no_table() {
        let mut other = table();
        other[1] = 1;
        assert!(Ankr::parse(&other).is_none(), "version 1");
        assert!(Ankr::parse(&table()[..10]).is_none(), "cut short");
        let mut past = table();
        past[11] = 200;
        assert!(Ankr::parse(&past).is_none(), "glyph data past the table");
        let mut odd = table();
        odd[13] = 3;
        assert!(Ankr::parse(&odd).is_none(), "a lookup of format 3");
    }

    #[test]
    fn a_count_past_the_entry_answers_only_what_it_holds() {
        let mut bytes = table();
        // Glyph 3 claims nine points and holds two.
        bytes[27] = 9;
        let ankr = Ankr::parse(&bytes).expect("readable");
        assert_eq!(ankr.point(3, 1), Some([30, 40]));
        assert_eq!(ankr.point(3, 3), None, "a point the table does not hold");
    }
}
