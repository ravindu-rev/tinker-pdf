//! Which page of the one document is compared with which of the other
//! ([`Document::compare_visually`]).
//!
//! Pages are paired in the order they come in, so that what looks alike is together. Each page is
//! drawn small ([`Small`]), a stroke of a letter about a pixel wide, and two pages are as alike as
//! they have their ink in common ([`Small::alike`]). The pages at the beginning and at the end of
//! the two documents that look the same so are pairs. Of all ways to pair the others in their
//! order that one is taken whose pairs are the most alike, all together ([`in_order`]). A pair
//! counts a little for itself, so a page is alone only where one of the documents has more pages
//! there, or where it looks like one further on.
//!
//! Every pair that there could be is looked at for that, which is as many as the pages of the one
//! document times those of the other. No more than [`MOST_STEPS`] steps are taken for it: where
//! that would take more, only pages are paired that are about as far on in the one document as in
//! the other.

use std::collections::VecDeque;

use super::shift::nearest;
use super::{place, whole, VisualOptions};
use crate::{Document, PixelFormat};

/// A page of the old document and the page of the new one that it is compared with, or one of
/// them alone.
pub(super) type Pair = (Option<u32>, Option<u32>);

/// The most pixels the longer side of a page has where it is drawn small, a pixel a point if it
/// may be.
const LONGEST: f64 = 1024.0;

/// How many rows of that are taken together, about a line of text: what tells two pages apart is
/// how the ink lies along a line.
const BAND: u16 = 16;

/// How many parts of a pixel a page may be further to the right by: a stroke of a letter has half
/// of its ink elsewhere where it is said to be half a pixel from where it is.
const PHASES: u32 = 4;

/// What a pair counts whose pages are the same.
const SAME: u64 = 256;

/// What a pair counts whatever its pages are.
const PAIRED: u64 = 16;

/// How much of their ink two pages must have in common to be alike at all: all but one part of so
/// many. Pages of other words have a third apart, set in the same lines, and a page of small
/// letters that is a part of a pixel further on no more than a fifth.
const PARTS: u64 = 4;

/// The most steps that the pages of two documents are paired in, one for each pixel that is looked
/// at: a hundred and fifty pages of each, all with all others, take as many.
const MOST_STEPS: usize = 1 << 31;

/// The pages of the two documents, each once and in order.
pub(super) fn paired(old: &Document, new: &Document, options: &VisualOptions) -> Vec<Pair> {
    let (count, count_new) = (old.page_count(), new.page_count());
    let fewer = count.min(count_new);
    let is_same = |of_old: u32, of_new: u32| {
        Small::of(old, of_old, options) == Small::of(new, of_new, options)
    };
    let mut first = 0;
    while first < fewer && is_same(first, first) {
        first += 1;
    }
    let mut last = 0;
    while last < fewer - first && is_same(count - 1 - last, count_new - 1 - last) {
        last += 1;
    }
    let mut pairs: Vec<Pair> = (0..first).map(|page| (Some(page), Some(page))).collect();

    // What is between those: each page of the longer document with those of the other one, of
    // which as many are held as it is looked at with.
    let is_turned = count < count_new;
    let (longer, other) = if is_turned { (new, old) } else { (old, new) };
    let page = |at: usize| first.saturating_add(u32::try_from(at).unwrap_or(u32::MAX));
    let steps = [longer, other].map(|document| {
        let pages = (first..document.page_count() - last).filter_map(|at| document.page(at));
        pages.map(|page| steps(page.size(), options)).max()
    });
    let steps = steps.into_iter().flatten().fold(1, usize::max);
    let mut row_drawn: Option<(usize, Small)> = None;
    // The pages of the other document that a row is looked at with, and which the first of them
    // is.
    let mut drawn: VecDeque<Bands> = VecDeque::new();
    let mut from = 0;
    let alike = |row: usize, column: usize| {
        if row_drawn.as_ref().is_none_or(|(drawn, _)| *drawn != row) {
            row_drawn = Some((row, Small::of(longer, page(row), options)));
            // No row begins further to the left than the one before it.
            while from < column {
                drawn.pop_front();
                from += 1;
            }
        }
        while from + drawn.len() <= column {
            let next = page(from + drawn.len());
            drawn.push_back(Small::of(other, next, options).bands());
        }
        let of_other = column.checked_sub(from).and_then(|at| drawn.get(at));
        let both = row_drawn.as_ref().zip(of_other);
        both.map_or(0, |((_, page), of_other)| page.alike(of_other))
    };
    let between = [longer, other].map(|document| place(document.page_count() - first - last));
    let between = in_order(between, MOST_STEPS / steps, alike);
    pairs.extend(between.into_iter().map(|(of_longer, of_other)| {
        let (of_longer, of_other) = (of_longer.map(page), of_other.map(page));
        if is_turned {
            (of_other, of_longer)
        } else {
            (of_longer, of_other)
        }
    }));
    pairs.extend(
        (0..last)
            .rev()
            .map(|at| (Some(count - 1 - at), Some(count_new - 1 - at))),
    );
    pairs
}

/// How many pixels a point is where a page of a size in points is drawn small.
fn scale((width, height): (f64, f64)) -> f64 {
    let longest = width.max(height);
    if longest > LONGEST {
        LONGEST / longest
    } else {
        1.0
    }
}

/// How many pixels what is on a page may be further on where it is drawn small at `scale`.
fn most(scale: f64, options: &VisualOptions) -> u32 {
    // The cast holds what is further than any page is wide, and what is no number.
    (options.align * scale).ceil() as u32
}

/// About how many pixels are looked at to say how alike two pages of a size are.
fn steps((width, height): (f64, f64), options: &VisualOptions) -> usize {
    let scale = scale((width, height));
    // The casts hold what is too large, and there is less of either than that.
    let [width, height] = [width, height].map(|side| (side * scale).ceil() as usize);
    let shifts = match place(most(scale, options)) {
        0 => 0,
        most => 2 * most.min(width.max(height)) + 1,
    };
    2 * width * height.div_ceil(usize::from(BAND)) + shifts * (width + height)
}

/// A page drawn small.
#[derive(Default, PartialEq)]
struct Small {
    /// How many pixels a row has, and how many rows there are.
    width: usize,
    height: usize,
    /// For each row and for what comes after the last how much ink every column has above it.
    above: Vec<u32>,
    /// How much ink each column has, and each row.
    across: Vec<u64>,
    down: Vec<u64>,
    /// How many pixels what is on another page may be further on.
    most: u32,
}

/// A page that others are looked at with.
struct Bands {
    width: usize,
    /// How much ink each column has in the first [`BAND`] rows, then in the next, and so on.
    ink: Vec<u16>,
    across: Vec<u64>,
    down: Vec<u64>,
}

impl Small {
    /// The page `index` of `document`; paper alone where that is none.
    fn of(document: &Document, index: u32, options: &VisualOptions) -> Small {
        let Some(page) = document.page(index) else {
            return Small::default();
        };
        let scale = scale(page.size());
        let mut render = whole(&options.render, PixelFormat::Gray8);
        render.scale = scale;
        let picture = page.render(&render);
        let width = place(picture.width);
        let rows = picture.data.chunks(picture.stride.max(1));
        let rows = rows.map(|row| row.get(..width).unwrap_or(row));
        let paper = paper(rows.clone());
        let mut small = Small {
            width,
            most: most(scale, options),
            ..Small::default()
        };
        let mut above = vec![0; width];
        for row in rows {
            small.above.extend_from_slice(&above);
            let ink = || row.iter().map(|light| u32::from(light.abs_diff(paper)));
            for (above, ink) in above.iter_mut().zip(ink()) {
                *above += ink;
            }
            small.down.push(ink().map(u64::from).sum());
            small.height += 1;
        }
        small.above.extend_from_slice(&above);
        small.across = above.into_iter().map(u64::from).collect();
        small
    }

    /// How much ink each column has in the [`BAND`] rows from the row `from` on, those that there
    /// are.
    fn band(&self, from: i64) -> impl Iterator<Item = u32> + '_ {
        let above = |row: i64| {
            let start = usize::try_from(row).unwrap_or(0).min(self.height) * self.width;
            self.above
                .get(start..start + self.width)
                .unwrap_or_default()
        };
        let both = above(from).iter().zip(above(from + i64::from(BAND)));
        both.map(|(above, below)| below - above)
    }

    /// The page as others are looked at with it.
    fn bands(self) -> Bands {
        let from = (0i64..).step_by(usize::from(BAND));
        let from = from.take(self.height.div_ceil(usize::from(BAND)));
        let ink = from.flat_map(|from| self.band(from));
        Bands {
            width: self.width,
            // No pixel has more ink than 255, and no band more than sixteen of them.
            ink: ink
                .map(|ink| u16::try_from(ink).unwrap_or(u16::MAX))
                .collect(),
            across: self.across,
            down: self.down,
        }
    }

    /// How alike this page and `other` look, of [`SAME`]: by how much of their ink is where the
    /// other has some too, as they lie or where the columns and the rows of the two have the most
    /// in common.
    fn alike(&self, other: &Bands) -> u64 {
        let all = self.down.iter().chain(&other.down).sum::<u64>();
        if all == 0 {
            return SAME;
        }
        let mut common = self.common(other, 0, 0);
        if self.most > 0 {
            let first =
                |one: &[u64], other: &[u64]| nearest(one, other, self.most).first().copied();
            let across = first(&self.across, &other.across).unwrap_or(0);
            let across = parts(&self.across, &other.across, across);
            let down = first(&self.down, &other.down).unwrap_or(0);
            common = common.max(self.common(other, across, down));
        }
        let apart = all.saturating_sub(2 * common);
        SAME.saturating_sub(PARTS * SAME * apart / all)
    }

    /// How much ink both have where what is on `other` is `across` parts of a pixel further to the
    /// right and `down` pixels further down.
    fn common(&self, other: &Bands, across: i64, down: i64) -> u64 {
        let mut line = Vec::with_capacity(other.width + 1);
        let bands = other.ink.chunks(other.width.max(1));
        let bands = bands.zip((0i64..).step_by(usize::from(BAND)));
        let common = bands.map(|(band, from)| {
            let band = band.iter().map(|ink| u32::from(*ink));
            in_common(&mut line, self.band(from - down), band, across)
        });
        common.sum()
    }
}

/// How light the paper of a page is, whose pixels are in `rows`: as light as most of it, where that
/// is one light, so that the ground of a slide is no ink; and white where it is not.
fn paper<'p>(rows: impl Iterator<Item = &'p [u8]>) -> u8 {
    let mut counts = [0u64; 256];
    let mut all = 0;
    for light in rows.flatten() {
        if let Some(count) = counts.get_mut(usize::from(*light)) {
            *count += 1;
        }
        all += 1;
    }
    let mut lights = (0..=u8::MAX).zip(counts);
    let most = lights.find(|(_, count)| 2 * count > all);
    most.map_or(u8::MAX, |(light, _)| light)
}

/// How many parts of a pixel what `other` has is further on than what `one` has, `shift` pixels
/// and up to half of one more or less: where the two have the most in common.
fn parts(one: &[u64], other: &[u64], shift: i64) -> i64 {
    // A column of a page has no more ink than that.
    let ink = |all: &u64| u32::try_from(*all).unwrap_or(u32::MAX / PHASES);
    let mut line = Vec::with_capacity(other.len() + 1);
    let mut most = (0, 0);
    for by in [0, -1, 1, -2, 2] {
        let by = shift * i64::from(PHASES) + by;
        let (one, other) = (one.iter().map(ink), other.iter().map(ink));
        let common = in_common(&mut line, one, other, by);
        if common > most.0 {
            most = (common, by);
        }
    }
    most.1
}

/// How much the two lines have in common where `other` is `by` parts of a pixel further on than
/// `one`. A pixel of `one` that lies on two of `other` has a part of its ink in each. `line` is
/// what `one` is laid out in.
fn in_common(
    line: &mut Vec<u32>,
    one: impl Iterator<Item = u32>,
    other: impl ExactSizeIterator<Item = u32>,
    by: i64,
) -> u64 {
    let phases = i64::from(PHASES);
    let (whole, part) = (by.div_euclid(phases), by.rem_euclid(phases));
    let part = u32::try_from(part).unwrap_or(0);
    let count = |by: i64| usize::try_from(by).unwrap_or(0);
    // What is before the first pixel of `other`, and then what is on each.
    let length = other.len() + 1;
    line.clear();
    line.resize(count(whole + 1).min(length), 0);
    line.extend(one.skip(count(-whole - 1)));
    line.resize(length, 0);
    let own = line.iter().zip(line.iter().skip(1));
    let own = own.map(|(before, on)| (part * before + (PHASES - part) * on) / PHASES);
    let common = own.zip(other).map(|(one, other)| u64::from(one.min(other)));
    common.sum()
}

/// How a way through the pairs comes to where it is: with a pair, or with a thing of the one list
/// or of the other that is alone.
#[derive(Clone, Copy)]
enum Step {
    Pair,
    Row,
    Column,
}

/// Pairs the things of two lists, `counts` of them, in their order: so that the pairs count the
/// most together, each of them [`PAIRED`] and what `alike` says of the two. A thing that is in no
/// pair is alone.
///
/// `alike` is asked for one of the first list after the other, for each of them for one of the
/// second after the other, and for each no further back than for the one before it. It is asked
/// `most` times about, and where that is not enough for all the pairs there could be, only for
/// those that are about as far on in the one list as in the other.
fn in_order(
    counts: [usize; 2],
    most: usize,
    mut alike: impl FnMut(usize, usize) -> u64,
) -> Vec<(Option<usize>, Option<usize>)> {
    let [rows, columns] = counts;
    // How far on in the second list a way may be, after so many of the first: as far as in the
    // first, and so many more or fewer. At least as far as the next row is on.
    let least = columns.div_ceil(rows.max(1)) + 1;
    let around = (most / rows.max(1) / 2).max(least);
    let on_row = |row: usize| {
        let on = row.saturating_mul(columns) / rows.max(1);
        (
            on.saturating_sub(around),
            on.saturating_add(around).min(columns),
        )
    };
    // How much the best way to each place counts, for the places of a row, and how it comes there
    // for all of them.
    let mut best: (usize, Vec<u64>) = (0, vec![0; on_row(0).1 + 1]);
    let mut steps: Vec<(usize, Vec<Step>)> = Vec::with_capacity(rows + 1);
    steps.push((0, vec![Step::Column; on_row(0).1 + 1]));
    for row in 1..=rows {
        let (from, to) = on_row(row);
        let mut line: Vec<u64> = Vec::with_capacity(to - from + 1);
        let mut line_steps: Vec<Step> = Vec::with_capacity(to - from + 1);
        for column in from..=to {
            let above = |column: usize| best.1.get(column.checked_sub(best.0)?).copied();
            let paired = column.checked_sub(1).and_then(|before| {
                // What comes before the first that is looked at is behind all rows from here on.
                let counts = above(before)?;
                Some(counts + PAIRED + alike(row - 1, before))
            });
            let ways = [
                (paired, Step::Pair),
                (above(column), Step::Row),
                (line.last().copied(), Step::Column),
            ];
            let mut way = (0, Step::Column);
            for (counts, step) in ways.into_iter().rev() {
                // Of those that count as much the first is taken.
                if let Some(counts) = counts.filter(|counts| *counts >= way.0) {
                    way = (counts, step);
                }
            }
            line.push(way.0);
            line_steps.push(way.1);
        }
        best = (from, line);
        steps.push((from, line_steps));
    }

    let (mut row, mut column) = (rows, columns);
    let mut pairs = Vec::with_capacity(rows.max(columns));
    while row > 0 || column > 0 {
        let step = steps
            .get(row)
            .and_then(|(from, steps)| steps.get(column.checked_sub(*from)?));
        let (has_row, has_column) = match step {
            _ if row == 0 => (false, true),
            _ if column == 0 => (true, false),
            Some(Step::Pair) => (true, true),
            Some(Step::Column) => (false, true),
            Some(Step::Row) | None => (true, false),
        };
        row -= usize::from(has_row);
        column -= usize::from(has_column);
        pairs.push((has_row.then_some(row), has_column.then_some(column)));
    }
    pairs.reverse();
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The most that pairs of two lists count, by every way there is to pair them.
    fn most([rows, columns]: [usize; 2], alike: &impl Fn(usize, usize) -> u64) -> u64 {
        let (Some(row), Some(column)) = (rows.checked_sub(1), columns.checked_sub(1)) else {
            return 0;
        };
        let paired = most([row, column], alike) + PAIRED + alike(row, column);
        paired
            .max(most([row, columns], alike))
            .max(most([rows, column], alike))
    }

    /// Lists of every length up to six, whatever is alike in them, are paired so that the pairs
    /// count the most, and every one of either list is there once and in its order.
    #[test]
    fn pairs_count_the_most() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for rows in 0..=6 {
            for columns in 0..=6 {
                for _ in 0..8 {
                    // Most of them are not alike at all.
                    let mut one = || {
                        if next() % 3 == 0 {
                            next() % (SAME + 1)
                        } else {
                            0
                        }
                    };
                    let table: Vec<u64> = (0..36).map(|_| one()).collect();
                    let alike = |row: usize, column: usize| table[6 * row + column];
                    let pairs = in_order([rows, columns], usize::MAX, alike);
                    let of_old: Vec<usize> = pairs.iter().filter_map(|pair| pair.0).collect();
                    let of_new: Vec<usize> = pairs.iter().filter_map(|pair| pair.1).collect();
                    assert_eq!(of_old, (0..rows).collect::<Vec<_>>());
                    assert_eq!(of_new, (0..columns).collect::<Vec<_>>());
                    assert!(pairs
                        .iter()
                        .all(|pair| pair.0.is_some() || pair.1.is_some()));
                    let both = pairs.iter().filter_map(|pair| pair.0.zip(pair.1));
                    let counts: u64 = both.map(|(a, b)| PAIRED + alike(a, b)).sum();
                    assert_eq!(counts, most([rows, columns], &alike), "{table:?}");
                }
            }
        }
    }

    /// Lists that are too long to look at every pair are paired all the same, no more pairs being
    /// looked at than was said, one of the first list after the other and none further back.
    #[test]
    fn long_lists_are_paired_near_their_middle() {
        for (counts, limit) in [
            ([3000, 3000], 60_000),
            ([3000, 3007], 60_000),
            ([5, 4000], 10),
            ([4000, 5], 10),
            ([4000, 4000], 0),
        ] {
            let mut asked = 0;
            let mut last = (0, 0);
            let mut first_of_row = 0;
            // Three things are new in the second list, one after the other in the middle.
            let new = |column: usize| {
                if column >= 1500 {
                    column.saturating_sub(3)
                } else {
                    column
                }
            };
            let pairs = in_order(counts, limit, |row, column| {
                asked += 1;
                if row == last.0 {
                    assert!(column >= last.1);
                } else {
                    assert!(row > last.0 && column >= first_of_row);
                    first_of_row = column;
                }
                last = (row, column);
                if row == new(column) {
                    SAME
                } else {
                    0
                }
            });
            let of_old = pairs.iter().filter_map(|pair| pair.0).count();
            let of_new = pairs.iter().filter_map(|pair| pair.1).count();
            assert_eq!([of_old, of_new], counts);
            let [rows, columns] = counts;
            assert!(
                asked <= limit + 2 * (columns + 4 * rows),
                "{asked} for {counts:?}"
            );
            let same = pairs.iter().filter_map(|pair| pair.0.zip(pair.1));
            let same = same.filter(|(row, column)| *row == new(*column)).count();
            if rows == 3000 {
                assert!(same + 10 >= rows, "{same} of {counts:?}");
            }
        }
    }
}
