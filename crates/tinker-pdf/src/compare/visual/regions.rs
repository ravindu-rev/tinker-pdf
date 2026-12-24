//! Pixels that differ, grouped.
//!
//! Two of them are linked where they are no further apart than the **reach**, across and down,
//! and a region is all that hang together by such links. One pass over the rows finds them. It
//! keeps for each column the last differing pixel in it, with the region that is of: what is
//! further up in the column reaches no row that the last does not. The pixels of a row that are
//! linked with each other are a **stretch**, and the regions of the columns that a stretch
//! reaches are one with it. So a row costs a small multiple of its width whatever is on it, and
//! what is kept is as much as a row is wide and [`MOST`] regions.
//!
//! # More than the most
//!
//! Two pictures that have nothing in common differ in as many places as they have specks. Where
//! that is more than [`MOST`] regions the pass is given up and begun again with twice the
//! reach, until it is not: every pixel that differs is in a region then too, and the regions are
//! fewer and larger.

/// The most regions two pictures are said to differ in: more than are looked through one by one,
/// and more than a page has lines.
pub(super) const MOST: usize = 4096;

/// The rectangle round pixels that hang together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Region {
    pub(super) top: u32,
    pub(super) left: u32,
    /// The row below it, and the column to the right of it.
    pub(super) bottom: u32,
    pub(super) right: u32,
    /// How many of its pixels differ.
    pub(super) count: u64,
    /// By how much the one of them that differs most does.
    pub(super) greatest: u8,
}

impl Region {
    /// Takes `other` in.
    fn add(&mut self, other: &Region) {
        self.top = self.top.min(other.top);
        self.left = self.left.min(other.left);
        self.bottom = self.bottom.max(other.bottom);
        self.right = self.right.max(other.right);
        self.count += other.count;
        self.greatest = self.greatest.max(other.greatest);
    }
}

/// The regions of a picture of `height` rows, each of at most `width` pixels, from the top down
/// and then from the left, and the reach they are grouped by: `reach`, which is one at least, or
/// more where there would be more than [`MOST`]. `row` fills in how much each pixel of a row
/// differs, nothing where it does not, and answers whether one does.
pub(super) fn grouped(
    (width, height): (u32, u32),
    mut reach: u32,
    mut row: impl FnMut(u32, &mut Vec<u8>) -> bool,
) -> (Vec<Region>, u32) {
    let mut differing = Vec::new();
    loop {
        let mut pass = Pass::of(width, reach);
        let is_whole = (0..height).all(|y| {
            // As far as there are not too many.
            !row(y, &mut differing) || pass.row(y, &differing)
        });
        if is_whole {
            let mut regions = pass.regions();
            crate::sort::ascending(&mut regions);
            return (regions, reach);
        }
        reach = reach.saturating_mul(2);
    }
}

/// One pass over the rows of a picture.
struct Pass {
    reach: u32,
    /// For each column the row below the last pixel in it that differs, nought where there is
    /// none, and which of `regions` that pixel is of.
    last: Vec<(u32, usize)>,
    /// The regions found, those too that were found to be of another.
    regions: Vec<Region>,
    /// For each region the one it was found to be of, itself where it was not.
    joined: Vec<usize>,
    /// How many were not.
    apart: usize,
}

impl Pass {
    fn of(width: u32, reach: u32) -> Pass {
        Pass {
            reach,
            last: vec![(0, 0); usize::try_from(width).unwrap_or(0)],
            regions: Vec::new(),
            joined: Vec::new(),
            apart: 0,
        }
    }

    /// Adds the row `y`, each of whose pixels differs as much as `differing` says. Answers
    /// whether there are no more regions than [`MOST`].
    fn row(&mut self, y: u32, differing: &[u8]) -> bool {
        let pixels = (0u32..).zip(differing.iter().copied());
        let mut pixels = pixels.filter(|(_, by)| *by > 0).peekable();
        while let Some((x, by)) = pixels.next() {
            let mut stretch = Region {
                top: y,
                left: x,
                bottom: y + 1,
                right: x + 1,
                count: 1,
                greatest: by,
            };
            while let Some((x, by)) = pixels.next_if(|(x, _)| x - stretch.right < self.reach) {
                stretch.right = x + 1;
                stretch.count += 1;
                stretch.greatest = stretch.greatest.max(by);
            }
            self.stretch(&stretch, differing);
        }
        self.apart <= MOST
    }

    /// Adds a stretch of a row whose pixels are `differing`.
    fn stretch(&mut self, stretch: &Region, differing: &[u8]) {
        let place = |x: u32| usize::try_from(x).unwrap_or(usize::MAX);
        let from = place(stretch.left.saturating_sub(self.reach));
        let to = place(stretch.right.saturating_add(self.reach)).min(self.last.len());
        let mut region: Option<usize> = None;
        for x in from..to {
            let Some((below, of)) = self.last.get(x).copied() else {
                break;
            };
            if below == 0 || stretch.bottom - below > self.reach {
                continue;
            }
            let of = self.root(of);
            match region {
                Some(one) if one != of => self.join(of, one),
                _ => region = Some(of),
            }
        }
        let region = match region {
            Some(region) => {
                if let Some(region) = self.regions.get_mut(region) {
                    region.add(stretch);
                }
                region
            }
            None => {
                self.regions.push(*stretch);
                self.joined.push(self.joined.len());
                self.apart += 1;
                self.regions.len() - 1
            }
        };
        let (left, right) = (place(stretch.left), place(stretch.right));
        let own = differing.get(left..right).unwrap_or_default();
        let columns = self.last.get_mut(left..right).unwrap_or_default();
        for (column, _) in columns.iter_mut().zip(own).filter(|(_, by)| **by > 0) {
            *column = (stretch.bottom, region);
        }
        // Those that were joined are forgotten once they are as many as a row is wide and more.
        if self.regions.len() > 2 * MOST + self.last.len() {
            self.forget();
        }
    }

    /// The region that `region` was found to be of in the end.
    fn root(&mut self, mut region: usize) -> usize {
        loop {
            let of = self.joined.get(region).copied().unwrap_or(region);
            if of == region {
                return region;
            }
            // What asks for it next has half as far to go.
            let further = self.joined.get(of).copied().unwrap_or(of);
            if let Some(joined) = self.joined.get_mut(region) {
                *joined = further;
            }
            region = further;
        }
    }

    /// Has the region `one`, which is of no other, be of `other`, which is not either.
    fn join(&mut self, one: usize, other: usize) {
        let taken = self.regions.get(one).copied();
        if let Some((region, taken)) = self.regions.get_mut(other).zip(taken) {
            region.add(&taken);
        }
        if let Some(joined) = self.joined.get_mut(one) {
            *joined = other;
        }
        self.apart -= 1;
    }

    /// Forgets the regions that were found to be of others.
    fn forget(&mut self) {
        let mut last = std::mem::take(&mut self.last);
        for (_, region) in &mut last {
            *region = self.root(*region);
        }
        // Where each that is left comes to be.
        let mut place = vec![0; self.regions.len()];
        let mut left = Vec::with_capacity(self.apart);
        for ((at, region), slot) in self.regions.iter().enumerate().zip(&mut place) {
            if self.joined.get(at) == Some(&at) {
                *slot = left.len();
                left.push(*region);
            }
        }
        for (_, region) in &mut last {
            *region = place.get(*region).copied().unwrap_or(0);
        }
        self.last = last;
        self.joined = (0..left.len()).collect();
        self.regions = left;
    }

    /// The regions that were not found to be of another.
    fn regions(self) -> Vec<Region> {
        let regions = self.regions.into_iter().enumerate().zip(self.joined);
        let left = regions.filter(|((at, _), of)| at == of);
        left.map(|((_, region), _)| region).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The regions of a picture, and the reach.
    fn of(picture: &[Vec<u8>], reach: u32) -> (Vec<Region>, u32) {
        let width = picture.iter().map(Vec::len).max().unwrap_or(0);
        let size = (width as u32, picture.len() as u32);
        grouped(size, reach, |y, row| {
            row.clone_from(&picture[y as usize]);
            row.iter().any(|by| *by > 0)
        })
    }

    /// The same as the rule has them: every two pixels looked at, and those no further apart
    /// than the reach put together until nothing changes.
    fn by_the_rule(picture: &[Vec<u8>], reach: u32) -> Vec<Region> {
        let mut pixels = Vec::new();
        for (y, row) in picture.iter().enumerate() {
            for (x, by) in row.iter().enumerate().filter(|(_, by)| **by > 0) {
                pixels.push((x as u32, y as u32, *by, pixels.len()));
            }
        }
        loop {
            let mut changed = false;
            for one in 0..pixels.len() {
                for other in 0..one {
                    let (a, b) = (pixels[one], pixels[other]);
                    let near = a.0.abs_diff(b.0) <= reach && a.1.abs_diff(b.1) <= reach;
                    if near && a.3 != b.3 {
                        let least = a.3.min(b.3);
                        (pixels[one].3, pixels[other].3) = (least, least);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut regions: std::collections::BTreeMap<usize, Region> = Default::default();
        for (x, y, by, of) in pixels {
            let pixel = Region {
                top: y,
                left: x,
                bottom: y + 1,
                right: x + 1,
                count: 1,
                greatest: by,
            };
            let region = regions.entry(of);
            region.and_modify(|r| r.add(&pixel)).or_insert(pixel);
        }
        let mut regions: Vec<Region> = regions.into_values().collect();
        regions.sort();
        regions
    }

    /// Pictures of every density, grouped by every reach, have the regions that every two of
    /// their pixels looked at one with the other have.
    #[test]
    fn regions_are_what_hangs_together() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for picture in 0..240u64 {
            let (width, height) = (1 + picture % 23, 1 + picture % 17);
            let one_in = 2 + picture % 29;
            let picture: Vec<Vec<u8>> = (0..height)
                .map(|_| {
                    let pixel = |_| {
                        let is_one = next() % one_in == 0;
                        let by = (next() % 255 + 1) as u8;
                        if is_one {
                            by
                        } else {
                            0
                        }
                    };
                    (0..width).map(pixel).collect()
                })
                .collect();
            for reach in 1..=4 {
                let (regions, by) = of(&picture, reach);
                assert_eq!(by, reach);
                assert_eq!(regions, by_the_rule(&picture, reach), "{reach} {picture:?}");
            }
        }
    }

    /// A picture with more specks than there may be regions is grouped by a larger reach, and
    /// every speck of it is in a region.
    #[test]
    fn a_picture_of_specks_has_fewer_and_larger_regions() {
        // 68 by 68 of them, each three pixels from the next.
        let row = |y: usize| {
            (0..204)
                .map(|x| u8::from(x % 3 == 0 && y % 3 == 0))
                .collect()
        };
        let specks: Vec<Vec<u8>> = (0..204).map(row).collect();
        let count = specks.iter().flatten().filter(|speck| **speck > 0).count();
        assert!(count == 68 * 68 && count > MOST);
        let (regions, reach) = of(&specks, 1);
        assert_eq!(reach, 4);
        let all = Region {
            top: 0,
            left: 0,
            bottom: 202,
            right: 202,
            count: 68 * 68,
            greatest: 1,
        };
        assert_eq!(regions, [all]);
    }

    /// Regions that begin as many and turn out to be one are not kept as many: rows of specks,
    /// each with a line under it, are a region a row however many rows there are.
    #[test]
    fn regions_that_were_joined_are_forgotten() {
        let row = |y: usize| {
            let pixel = |x: usize| match y % 3 {
                0 => u8::from(x % 2 == 0),
                1 => 1,
                _ => 0,
            };
            (0..64).map(pixel).collect::<Vec<u8>>()
        };
        let rows: Vec<Vec<u8>> = (0..1200).map(row).collect();
        let mut pass = Pass::of(64, 1);
        for (y, row) in rows.iter().enumerate() {
            assert!(pass.row(y as u32, row));
            assert!(pass.regions.len() <= 2 * MOST + 64);
        }
        let regions = pass.regions();
        assert_eq!(regions.len(), 400);
        assert_eq!(regions, of(&rows, 1).0);
        let line = |(at, region): (usize, &Region)| {
            let top = 3 * at as u32;
            (region.top, region.bottom, region.count) == (top, top + 2, 32 + 64)
        };
        assert!(regions.iter().enumerate().all(line));
    }
}
