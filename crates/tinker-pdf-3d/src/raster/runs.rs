//! What there is to be laid on a picture, in an order its windows can pass over
//! most of.
//!
//! A file has the faces of a mesh in any order, and a window of the picture is to
//! cost what is in it and not all there is. So the faces and the lines that show
//! are put in runs of those that lie near one another, each run with the pixels
//! it can be in. What is drawn over what does not go by that order, but by the
//! number each of them has.

use super::account::Account;
use super::cover::{Extent, NEXT, PARTS};
use super::item::Cutting;
use super::Contents;
use crate::budget::Budget;
use crate::scene::Refused;

/// How many faces or lines there are in a run, but for the last of an item's.
const RUN: usize = 64;

/// Some faces or lines of one item.
#[derive(Clone, Copy, Debug)]
struct Run {
    item: u32,
    /// Where in [`Runs::elements`] the next begins.
    until: u32,
    /// The pixels they can be in.
    extent: Extent,
}

/// The faces or the lines there are to be laid, those of one item after those of
/// another, and of one item's those that lie near one another together.
#[derive(Debug, Default)]
pub(super) struct Runs {
    elements: Vec<u32>,
    runs: Vec<Run>,
}

/// A face or a line of an item: its [`key`] and then its number, and the pixels
/// it can be in.
type Found = (u64, Extent);

impl Runs {
    /// Puts some of an item's in order, and says how many bytes that holds.
    fn add(
        &mut self,
        item: usize,
        mut found: Vec<Found>,
        budget: &mut Budget,
    ) -> Result<u64, Refused> {
        found.sort_unstable_by_key(|(key, _)| *key);
        let runs = found.len().div_ceil(RUN);
        let held = (size_of::<u32>() * found.len() + size_of::<Run>() * runs) as u64;
        budget.hold(held)?;
        for run in found.chunks(RUN) {
            let extents = run.iter().map(|(_, extent)| *extent);
            let Some(extent) = extents.reduce(|one, other| one.with(&other)) else {
                continue;
            };
            self.elements.extend(run.iter().map(|(key, _)| *key as u32));
            self.runs.push(Run {
                item: item as u32,
                until: self.elements.len() as u32,
                extent,
            });
        }
        Ok(held)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// Those that can be in some pixels, with others that cannot: which item each
    /// is of, and which of its faces or marks it is.
    pub(super) fn within(&self, extent: Extent) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut first = 0;
        let runs = self.runs.iter().filter_map(move |run| {
            let from = std::mem::replace(&mut first, run.until as usize);
            let own = run.extent.meets(&extent);
            let own = own.then_some(from..run.until as usize)?;
            Some((run.item as usize, self.elements.get(own)?))
        });
        runs.flat_map(|(item, own)| own.iter().map(move |element| (item, *element as usize)))
    }

    /// Adds to an account what it takes to go over them.
    fn told(&self, account: &mut Account, budget: &mut Budget) -> Result<(), Refused> {
        let mut first = 0;
        for run in &self.runs {
            let count = run.until - std::mem::replace(&mut first, run.until);
            budget.sample(account.run(&run.extent, count as usize))?;
        }
        Ok(())
    }
}

/// A number that goes by how large something is and then by where: by the bits of
/// the column and of the row of its middle, taken by turns, so that most of what
/// lies near it has a number near its own.
fn key(own: &Extent, all: &Extent) -> u32 {
    /// How many bits there are for a column, and for a row.
    const BITS: u32 = 15;
    let size = |extent: &Extent| {
        let [wide, high] = extent.sides();
        wide.max(high).max(1)
    };
    let large = (size(own).ilog2() / 2).min(3);
    let coarse = (size(all).ilog2() + 1).saturating_sub(BITS);
    let part = |own: [i32; 2], all: [i32; 2]| {
        let middle = own[0] + (own[1] - own[0]) / 2 - all[0];
        let part = middle.max(0) as u32 >> coarse;
        (0..BITS).fold(0, |out, bit| out | (part >> bit & 1) << (2 * bit))
    };
    let place = part(own.columns, all.columns) | part(own.rows, all.rows) << 1;
    large << (2 * BITS) | place
}

impl Contents {
    /// Puts whatever shows in order, and takes from the budget what drawing all of
    /// the picture takes past what its pixels have for nothing.
    ///
    /// That is worked out for the whole of it, so whether a picture is drawn does
    /// not go by which window of it is asked for.
    pub(super) fn sort(&mut self, size: [u32; 2], budget: &mut Budget) -> Result<(), Refused> {
        let [columns, rows] = size.map(|side| [0, side as i32]);
        let picture = Extent { columns, rows };
        let lined = self.items.iter().filter(|item| !item.marks.is_empty());
        let half = lined.map(|item| item.half).max();
        let faced = self.items.iter().any(|item| !item.faces.is_empty());
        // The place of a line that speaks for a sample of it is no farther from
        // that than half of the line's width and an eighth of a pixel, and the
        // samples round the place no farther from it than one from the next.
        let margin = |half: i64| (half + 2 * NEXT).div_euclid(PARTS) + 1;
        self.margin = half.filter(|_| faced).map_or(0, margin);

        let mut account = Account::new(picture, self.margin, self.stage.cost());
        for which in 0..self.items.len() {
            let before = budget.bytes();
            let held = self.sorted(which, &picture, &mut account, budget)?;
            budget.settle(before, held);
        }
        for runs in [&self.opaque, &self.through, &self.lines] {
            runs.told(&mut account, budget)?;
        }
        budget.sample(account.over(budget.free_each()))
    }

    /// Puts what shows of one item in order, and says how many bytes that holds.
    fn sorted(
        &mut self,
        which: usize,
        picture: &Extent,
        account: &mut Account,
        budget: &mut Budget,
    ) -> Result<u64, Refused> {
        let Some(item) = self.items.get(which) else {
            return Ok(0);
        };
        let round = *account.round();
        let mut cutting = Cutting::default();
        let [mut opaque, mut through] = [Vec::new(), Vec::new()];
        let faces = if item.faces.is_empty() {
            0
        } else {
            item.mesh.len()
        };
        let each = self.stage.cost();
        budget.sample(faces as u64 * each)?;
        for face in 0..faces {
            let Some(surface) = item.surface(face) else {
                continue;
            };
            let mut all: Option<Extent> = None;
            let mut steps = 0;
            item.pieces(&self.stage, face, &round, &mut cutting, |_, piece| {
                steps += account.face(piece, surface);
                let own = piece.triangle.extent().within(&round);
                all = Some(all.map_or(own, |all| all.with(&own)));
            });
            let Some(extent) = all else { continue };
            budget.sample(steps)?;
            budget.keep::<Found>()?;
            let found = if surface.seen_through() {
                &mut through
            } else {
                &mut opaque
            };
            found.push((u64::from(key(&extent, &round)) << 32 | face as u64, extent));
        }

        let mut lines = Vec::new();
        budget.sample(item.marks.len() as u64 * each)?;
        for (at, mark) in item.marks.iter().enumerate() {
            let stroke = item.stroke(&self.stage, mark);
            let (Some(stroke), Some(ink)) = (stroke, item.ink(mark)) else {
                continue;
            };
            let extent = stroke.line.extent();
            if !extent.meets(picture) {
                continue;
            }
            budget.sample(account.line(&stroke, ink))?;
            budget.keep::<Found>()?;
            let extent = extent.within(picture);
            lines.push((u64::from(key(&extent, &round)) << 32 | at as u64, extent));
        }

        let opaque = self.opaque.add(which, opaque, budget)?;
        let through = self.through.add(which, through, budget)?;
        let lines = self.lines.add(which, lines, budget)?;
        Ok(opaque + through + lines)
    }
}
