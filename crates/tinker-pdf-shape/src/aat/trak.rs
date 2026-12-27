//! The tracking table, `trak`: how far a face's glyphs move apart or together
//! at a size.
//!
//! Apple's *TrueType Reference Manual*, *The 'trak' table*
//! (`docs/design/shaping.md`, *AAT shaping*, *`trak`*). "The spacing is
//! based on the font size and the track number", and "The same adjustment is
//! applied to all glyphs in the font": a value in font units added to every
//! glyph's advance.
//!
//! # The table
//!
//! A `fixed` version, `0x00010000`, a `uint16` format, "set to 0", and the
//! `uint16` offsets "from start of tracking table" of the `TrackData` for
//! horizontal text and for vertical text, "or 0 if none", then a reserved
//! word. A `TrackData` is `nTracks`, `nSizes` and a `uint32`
//! `sizeTableOffset`, "Offset from start of the tracking table to the start of
//! the size subtable", then `nTracks` track entries, each a `fixed32` track
//! value, a `uint16` `nameIndex` and a `uint16` offset "from start of tracking
//! table to per-size tracking values for this track"; the size table is
//! `nSizes` `fixed32` point sizes, and a track's values are `nSizes` `FWord`s
//! in font units, one a size, in the size table's order.
//!
//! # A track's value at a size
//!
//! "If the point size and track number required are stored, these values are
//! used. If the point size and track number required are not found in the
//! tracking table, interpolation or extrapolation is performed": at a listed
//! size the listed value; between two listed sizes the straight line through
//! their values; below the first or above the last the line through the
//! nearest two, extended; and with one size listed, its value at every size.
//! A size is a 16.16 integer, as the table's are, and the arithmetic is exact
//! in `i64`, the value rounded once, half away from zero, to a whole font
//! unit ([`Trak::value`]). The normal track, the entry whose track value is
//! 0, is the one a run is tracked by ([`Trak::normal`]); a face with no
//! horizontal data, no normal track or no size listed is not tracked.
//!
//! Every read is `read::Bytes`', so an offset past the table or a count past
//! what it holds answers nothing and never panics (ruling 1); a value read is
//! bounded by `nTracks` and `nSizes`, each sixteen bits.

use crate::common::Tag;
use crate::read::Bytes;

/// `trak`, as the face's table directory spells it.
pub const TRAK: Tag = Tag::new(b"trak");

/// The version the chapter defines: 1.0.
const VERSION: u32 = 0x0001_0000;
/// The bytes of one track entry: its track value, name index and offset.
const TRACK_ENTRY: usize = 8;
/// The bytes of a `TrackData` header before its track entries.
const TRACK_DATA_HEADER: usize = 8;

/// A `trak` table, its header read.
#[derive(Clone, Copy, Debug)]
pub struct Trak<'a> {
    /// The whole table: every offset in it is from its start.
    data: Bytes<'a>,
    /// Where the horizontal `TrackData` is, or 0 for none.
    horizontal: u16,
    /// Where the vertical `TrackData` is, or 0 for none.
    vertical: u16,
}

/// A track's value could not be read: the table names a size table, a track
/// entry or values it does not hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

impl core::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the tracking table names a part that it does not hold")
    }
}

impl std::error::Error for Unreadable {}

impl<'a> Trak<'a> {
    /// Reads a `trak` header: `None` for a version other than 1.0, a format
    /// other than 0, or a header cut short.
    #[must_use]
    pub fn parse(bytes: &'a [u8]) -> Option<Trak<'a>> {
        let data = Bytes::new(bytes);
        if data.u32(0)? != VERSION || data.u16(4)? != 0 {
            return None;
        }
        Some(Trak {
            data,
            horizontal: data.u16(6)?,
            vertical: data.u16(8)?,
        })
    }

    /// Whether the table holds tracking for horizontal text.
    #[must_use]
    pub const fn has_horizontal(&self) -> bool {
        self.horizontal != 0
    }

    /// Whether the table holds tracking for vertical text.
    #[must_use]
    pub const fn has_vertical(&self) -> bool {
        self.vertical != 0
    }

    /// The normal track's value for horizontal text at `size`, points as a
    /// 16.16 integer: [`Trak::value`] of track 0.
    ///
    /// # Errors
    ///
    /// [`Trak::value`]'s.
    pub fn normal(&self, size: i32) -> Result<Option<i32>, Unreadable> {
        self.value(0, size)
    }

    /// The value, in font units, the horizontal track whose track value is
    /// `track` gives at `size`, both 16.16 integers; see the module
    /// documentation. `None` where the table holds no horizontal data, no
    /// such track, or no size.
    ///
    /// # Errors
    ///
    /// [`Unreadable`] where the horizontal data, the track entries, the size
    /// table or the track's values run past the table.
    pub fn value(&self, track: i32, size: i32) -> Result<Option<i32>, Unreadable> {
        if self.horizontal == 0 {
            return Ok(None);
        }
        let data = self
            .data
            .at(usize::from(self.horizontal))
            .ok_or(Unreadable)?;
        let tracks = data.u16(0).ok_or(Unreadable)?;
        let sizes = usize::from(data.u16(2).ok_or(Unreadable)?);
        if sizes == 0 {
            return Ok(None);
        }
        let size_table = data
            .u32(4)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| self.data.at(offset))
            .ok_or(Unreadable)?;
        let mut values = None;
        for n in 0..usize::from(tracks) {
            let entry = n
                .checked_mul(TRACK_ENTRY)
                .and_then(|at| at.checked_add(TRACK_DATA_HEADER))
                .and_then(|at| data.at(at))
                .ok_or(Unreadable)?;
            let value = entry.u32(0).ok_or(Unreadable)?;
            if i32::from_be_bytes(value.to_be_bytes()) == track {
                let offset = entry.u16(6).ok_or(Unreadable)?;
                values = Some(self.data.at(usize::from(offset)).ok_or(Unreadable)?);
                break;
            }
        }
        let Some(values) = values else {
            return Ok(None);
        };
        let mut listed: Vec<(i64, i64)> = Vec::with_capacity(sizes);
        for n in 0..sizes {
            let at = n.checked_mul(4).ok_or(Unreadable)?;
            let listed_size = size_table.u32(at).ok_or(Unreadable)?;
            let value = values
                .i16(n.checked_mul(2).ok_or(Unreadable)?)
                .ok_or(Unreadable)?;
            listed.push((
                i64::from(i32::from_be_bytes(listed_size.to_be_bytes())),
                i64::from(value),
            ));
        }
        Ok(Some(at_size(&listed, i64::from(size))))
    }
}

/// The value the listed `(size, value)` pairs give at `size`: a listed size's
/// own value, or the straight line through the two listed sizes around it —
/// the first two below the first, the last two above the last — rounded half
/// away from zero; with one size listed, its value. A segment whose two
/// sizes are equal has no slope, and gives its first value.
fn at_size(listed: &[(i64, i64)], size: i64) -> i32 {
    let saturate = |value: i64| -> i32 {
        i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
    };
    let Some(&(_, only)) = listed.first() else {
        return 0;
    };
    if listed.len() == 1 {
        return saturate(only);
    }
    if let Some(&(_, exact)) = listed.iter().find(|(listed, _)| *listed == size) {
        return saturate(exact);
    }
    let upper = listed
        .iter()
        .position(|(listed, _)| *listed > size)
        .unwrap_or(listed.len() - 1)
        .max(1);
    let (Some(&(low_size, low_value)), Some(&(high_size, high_value))) =
        (listed.get(upper - 1), listed.get(upper))
    else {
        return saturate(only);
    };
    let span = high_size - low_size;
    if span == 0 {
        return saturate(low_value);
    }
    // `low_value + (high_value - low_value) × (size - low_size) / span`, as
    // one fraction: each term is under 2⁵⁰, so the sum cannot overflow.
    let numerator = low_value * span + (high_value - low_value) * (size - low_size);
    saturate(divide_rounding(numerator, span))
}

/// `numerator / denominator`, rounded half away from zero; the denominator is
/// not zero.
fn divide_rounding(numerator: i64, denominator: i64) -> i64 {
    let (numerator, denominator) = if denominator < 0 {
        (-numerator, -denominator)
    } else {
        (numerator, denominator)
    };
    let magnitude = (numerator.abs() * 2 + denominator) / (denominator * 2);
    if numerator < 0 {
        -magnitude
    } else {
        magnitude
    }
}

#[cfg(test)]
mod tests {
    use super::{at_size, divide_rounding};

    /// 16.16 points.
    const fn points(whole: i64) -> i64 {
        whole << 16
    }

    #[test]
    fn rounding_is_half_away_from_zero() {
        for (numerator, denominator, quotient) in [
            (5, 2, 3),
            (-5, 2, -3),
            (4, 2, 2),
            (1, 3, 0),
            (2, 3, 1),
            (-2, 3, -1),
            (5, -2, -3),
            (0, 7, 0),
        ] {
            assert_eq!(
                divide_rounding(numerator, denominator),
                quotient,
                "{numerator}/{denominator}"
            );
        }
    }

    /// A listed size gives its value; between two the line through them;
    /// past either end the line through the nearest two; one size its value
    /// everywhere; and two equal sizes no slope.
    #[test]
    fn a_value_is_read_off_the_line_through_its_listed_sizes() {
        let listed = [(points(10), 100), (points(20), 50), (points(40), 10)];
        assert_eq!(at_size(&listed, points(20)), 50);
        assert_eq!(at_size(&listed, points(15)), 75);
        assert_eq!(at_size(&listed, points(30)), 30);
        assert_eq!(at_size(&listed, points(5)), 125, "below the first");
        assert_eq!(at_size(&listed, points(60)), -30, "above the last");
        assert_eq!(at_size(&[(points(12), -7)], points(99)), -7);
        assert_eq!(at_size(&[(points(12), 4), (points(12), 9)], points(30)), 4);
        assert_eq!(at_size(&[], points(12)), 0);
    }
}
