//! How a registry CMap's ranges are held: as a table of its own, or as what it
//! changes in another CMap's.
//!
//! Adobe's registry states one mapping many times over. The UCS-2 CMap of a
//! collection is its UTF-32 one without what lies past the BMP, the UTF-32
//! CMaps of Adobe-Japan1 part only where an edition of the standard moved a
//! character, and an EUC CMap is its row-and-cell one with `<8080>` added to
//! every code. So `build.rs` holds a CMap by its difference from another
//! wherever that takes less than the CMap does: how much further on its codes
//! are, which of the other's ranges it has not, and the ranges it has instead.
//! The other may be held by its difference from a third, [`MOST`] of them one
//! after another and no more.
//!
//! `build.rs` includes this file and reads back what it writes, against the
//! ranges of the CMap's own text, so the ranges a lookup sees are the ones the
//! build compared.
//!
//! # The numbers
//!
//! Each is written seven bits to a byte, the least first, and one that may be
//! negative as `0, -1, 1, -2, …`. A table is how many ranges there are, then
//! each low code less the one before it, then how far each range goes, then
//! each first CID less the one before it, signed. The columns stand one after
//! another and not row by row, because the numbers of one column are like each
//! other, which is what a compressor makes little of.

/// The first code of a range, its last, and the CID of the first.
pub(crate) type Range = (u32, u32, u32);

/// The tag of a CMap held by its difference from another: the other's index
/// follows, then a Brotli stream of the difference.
pub(crate) const CHANGED: u8 = 3;

/// How many CMaps are read one after another for one that is held by its
/// difference from the next.
pub(crate) const MOST: usize = 4;

/// The ranges of a table, sorted by low code as the build wrote them. `None`
/// for one that ends early or whose numbers are past what a code or a CID is.
pub(crate) fn table(bytes: &mut &[u8]) -> Option<Vec<Range>> {
    let count = number(bytes)?;
    let mut ranges = Vec::new();
    let mut low = 0u32;
    for _ in 0..count {
        low = low.checked_add(unsigned(bytes)?)?;
        ranges.push((low, low, 0));
    }
    for (low, high, _) in &mut ranges {
        *high = low.checked_add(unsigned(bytes)?)?;
    }
    let mut first = 0u32;
    for (_, _, cid) in &mut ranges {
        first = first.checked_add_signed(signed(bytes)?)?;
        *cid = first;
    }
    Some(ranges)
}

/// The ranges of a CMap that is held by its difference from `other`: how much
/// further on its codes are, signed; how many of `other`'s ranges it has not,
/// and before each how many it has; and the table of those that are its own.
pub(crate) fn changed(other: &[Range], bytes: &mut &[u8]) -> Option<Vec<Range>> {
    let by = signed(bytes)?;
    let mut kept = Vec::with_capacity(other.len());
    let mut rest = other;
    for _ in 0..number(bytes)? {
        let (before, after) = rest.split_at_checked(usize::try_from(number(bytes)?).ok()?)?;
        kept.extend_from_slice(before);
        rest = after.get(1..)?;
    }
    kept.extend_from_slice(rest);
    let mut own = table(bytes)?.into_iter().peekable();
    let mut ranges = Vec::with_capacity(kept.len() + own.len());
    for (low, high, cid) in kept {
        let (low, high) = (low.checked_add_signed(by)?, high.checked_add_signed(by)?);
        while let Some(range) = own.next_if(|range| range.0 < low) {
            ranges.push(range);
        }
        ranges.push((low, high, cid));
    }
    ranges.extend(own);
    Some(ranges)
}

/// The next number of `bytes`.
fn number(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7F).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// The next number, of what a code or a CID has room for.
fn unsigned(bytes: &mut &[u8]) -> Option<u32> {
    u32::try_from(number(bytes)?).ok()
}

/// The next number of those that may be negative.
fn signed(bytes: &mut &[u8]) -> Option<i32> {
    let value = unsigned(bytes)?;
    let half = i32::try_from(value >> 1).ok()?;
    Some(if value & 1 == 0 { half } else { !half })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three ranges by their columns: `<20> <7E> 1`, `<A1> <A1> 327` and
    /// `<8140> <817E> 326`, whose CID is one less than the one before it.
    #[test]
    fn a_table_is_read_a_column_at_a_time() {
        let bytes = [
            3, // ranges
            0x20, 0x81, 0x01, 0x9F, 0x81, 0x02, // 0x20, 0x81 on, 0x809F on
            0x5E, 0x00, 0x3E, // how far each goes
            0x02, 0x8C, 0x05, 0x01, // 1, 326 on, 1 back
        ];
        let rows = [(0x20, 0x7E, 1), (0xA1, 0xA1, 327), (0x8140, 0x817E, 326)];
        let mut rest = &bytes[..];
        assert_eq!(table(&mut rest).as_deref(), Some(&rows[..]));
        assert!(rest.is_empty(), "to its end and no further");
        assert_eq!(table(&mut &[0][..]), Some(Vec::new()), "a table of none");
        for end in 0..bytes.len() {
            assert_eq!(table(&mut &bytes[..end]), None, "cut after {end} bytes");
        }
    }

    /// A difference takes away what it names of the other's ranges, moves the
    /// others and puts its own among them, in the order of the codes: before
    /// the first, between two and behind the last.
    #[test]
    fn a_difference_is_read_over_the_ranges_of_the_other() {
        let other = [(0x10, 0x1F, 5), (0x30, 0x30, 9), (0x40, 0x4F, 40)];
        let same = [0, 0, 0];
        assert_eq!(changed(&other, &mut &same[..]).as_deref(), Some(&other[..]));

        let bytes = [
            0x80, 0x02, // 0x80 further on
            1, 1, // one range is not there, and one that is stands before it
            3, 0x05, 0xAB, 0x01, 0x50, // 5, 0xB0 and 0x100
            0x00, 0x01, 0x00, // <05>, <B0> to <B1>, <100>
            0x02, 0x02, 0x02, // CIDs 1, 2 and 3
        ];
        assert_eq!(
            changed(&other, &mut &bytes[..]),
            Some(vec![
                (0x05, 0x05, 1),
                (0x90, 0x9F, 5),
                (0xB0, 0xB1, 2),
                (0xC0, 0xCF, 40),
                (0x100, 0x100, 3),
            ])
        );
        for end in 0..bytes.len() {
            assert_eq!(changed(&other, &mut &bytes[..end]), None, "cut at {end}");
        }
    }

    /// What no build wrote is nothing: a difference that takes away more than
    /// there is, one that moves a code below the first there is, and a number
    /// longer than a number is.
    #[test]
    fn a_difference_that_does_not_fit_the_other_is_nothing() {
        let other = [(0x10, 0x1F, 5)];
        assert_eq!(changed(&other, &mut &[0, 1, 1, 0][..]), None);
        assert_eq!(changed(&other, &mut &[0, 2, 0, 0, 0][..]), None);
        assert_eq!(changed(&other, &mut &[0x21, 0, 0][..]), None, "17 back");
        assert_eq!(number(&mut &[0xFF; 11][..]), None);
        assert_eq!(unsigned(&mut &[0xFF, 0xFF, 0xFF, 0xFF, 0x1F][..]), None);
    }

    /// The numbers that may be negative, to the ends of what they reach.
    #[test]
    fn a_signed_number_counts_both_ways_from_zero() {
        let read = |bytes: &[u8]| signed(&mut &bytes[..]);
        assert_eq!(
            [0, 1, 2, 3, 4].map(|byte| read(&[byte])),
            [0, -1, 1, -2, 2].map(Some)
        );
        assert_eq!(read(&[0xFE, 0xFF, 0xFF, 0xFF, 0x0F]), Some(i32::MAX));
        assert_eq!(read(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]), Some(i32::MIN));
    }
}
