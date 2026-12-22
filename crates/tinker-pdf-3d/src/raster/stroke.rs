//! Which samples of a picture a line has.
//!
//! A line is as wide as it is told to be and has round ends, so that lines that
//! meet leave no notch between them. A line whose ends are one is a dot.

use super::cover::{sample_at, Extent, Spot, PARTS};

/// How many places there are along a line, over a pixel's length, at which it is
/// asked what lies before it.
const PLACES: f64 = 4.0;

/// A line on the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Line {
    pub(super) ends: [Spot; 2],
    /// Half as wide as it is, in parts of a pixel.
    pub(super) half: i64,
}

impl Line {
    fn from(&self) -> [f64; 2] {
        self.ends[0].at.map(f64::from)
    }

    /// From the first end to the second.
    fn whole(&self) -> [f64; 2] {
        let [from, to] = self.ends.map(|end| end.at);
        [0, 1].map(|axis: usize| f64::from(to[axis]) - f64::from(from[axis]))
    }

    /// How long it is, in parts of a pixel.
    pub(super) fn length(&self) -> f64 {
        let [x, y] = self.whole();
        (x * x + y * y).sqrt()
    }

    /// The pixels it can have a sample in.
    pub(super) fn extent(&self) -> Extent {
        Extent::around(self.ends.map(|end| end.at), self.half)
    }

    /// About how many pixels its rows go over, of some.
    pub(super) fn pixels(&self, of: &Extent) -> u64 {
        let [wide, high] = self.extent().within(of).sides();
        let half = self.half / PARTS + 1;
        let Some(ends) = self.within(&of.grown(half)) else {
            return 0;
        };
        let parts = PARTS as f64;
        let long = self.length() * (ends[1] - ends[0]) / parts;
        let thick = 2.0 * self.half as f64 / parts;
        // A row takes in a pixel more either way, and a line that lies aslant
        // has more of them for its length.
        let along = (long + thick + 3.0) * (thick + 3.0) * 1.5;
        ((wide + 2) * high).min(along as u64)
    }

    /// The pixels of a row that may have a sample of it: from the first up to
    /// the second, of those from `columns[0]` up to `columns[1]`.
    pub(super) fn span(&self, row: i64, columns: [i64; 2]) -> [i64; 2] {
        // A pixel more each way takes in whatever rounding does.
        let around = self.half + PARTS;
        let box_ = [
            [i64::MIN / 4, row * PARTS - around],
            [i64::MAX / 4, (row + 1) * PARTS + around],
        ];
        let Some([one, other]) = self.through(box_) else {
            return [columns[0]; 2];
        };
        let across = [one, other].map(|share| self.from()[0] + self.whole()[0] * share);
        let least = across[0].min(across[1]) as i64 - around;
        let most = across[0].max(across[1]) as i64 + around;
        let from = least.div_euclid(PARTS).max(columns[0]);
        [from, (most.div_euclid(PARTS) + 1).min(columns[1]).max(from)]
    }

    /// What of its middle lies in a box, by its least corner and its greatest,
    /// in parts of a pixel: from which share of the way to which.
    fn through(&self, within: [[i64; 2]; 2]) -> Option<[f64; 2]> {
        let (from, whole) = (self.from(), self.whole());
        let [mut first, mut last] = [0.0f64, 1.0f64];
        for axis in 0..2 {
            let [least, most] = within.map(|corner| corner[axis] as f64 - from[axis]);
            if whole[axis] == 0.0 {
                if least > 0.0 || most < 0.0 {
                    return None;
                }
                continue;
            }
            let ends = [least / whole[axis], most / whole[axis]];
            first = first.max(ends[0].min(ends[1]));
            last = last.min(ends[0].max(ends[1]));
        }
        (first <= last).then_some([first, last])
    }

    /// What of its middle lies in some pixels, from which share of the way to
    /// which.
    pub(super) fn within(&self, extent: &Extent) -> Option<[f64; 2]> {
        let Extent { columns, rows } = extent;
        let corner = |end: usize| [columns[end], rows[end]].map(|pixel| i64::from(pixel) * PARTS);
        self.through([corner(0), corner(1)])
    }

    /// The share of the way along its middle that a sample is nearest, where the
    /// sample is in the line.
    pub(super) fn along(&self, column: i64, row: i64, sample: usize) -> Option<f64> {
        let at = sample_at(column, row, sample).map(|part| part as f64);
        let (from, whole) = (self.from(), self.whole());
        let off = [at[0] - from[0], at[1] - from[1]];
        let square = whole[0] * whole[0] + whole[1] * whole[1];
        let along = off[0] * whole[0] + off[1] * whole[1];
        let half = self.half as f64;
        let (share, off) = if along <= 0.0 {
            (0.0, off)
        } else if along >= square {
            (1.0, [off[0] - whole[0], off[1] - whole[1]])
        } else {
            let aside = off[0] * whole[1] - off[1] * whole[0];
            // By the square of the length, and not by the length.
            let inside = aside * aside <= half * half * square;
            return inside.then_some(along / square);
        };
        (off[0] * off[0] + off[1] * off[1] <= half * half).then_some(share)
    }

    /// The place a share of the way along its middle.
    fn place(&self, share: f64) -> Spot {
        let (from, whole) = (self.from(), self.whole());
        let [near, far] = self.ends.map(|end| end.near);
        Spot {
            at: [0, 1].map(|axis: usize| (from[axis] + whole[axis] * share).round() as i32),
            near: near + (far - near) * share,
        }
    }
}

/// A line to be laid down, and the places along its middle, each of which speaks
/// for the part of the line that is nearest it. None of them is at an end.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stroke {
    pub(super) line: Line,
    /// How much of the mark's second end there is in each of the line's: nought
    /// and one, but where the mark is cut.
    pub(super) along: [f64; 2],
    /// How many places there are.
    count: u32,
}

impl Stroke {
    pub(super) fn new(line: Line, along: [f64; 2]) -> Stroke {
        let count = (line.length() / PARTS as f64 * PLACES).ceil().max(1.0);
        Stroke {
            line,
            along,
            count: count as u32,
        }
    }

    /// The place that speaks for a share of the way.
    pub(super) fn nearest(&self, share: f64) -> u32 {
        ((share * f64::from(self.count)) as u32).min(self.count - 1)
    }

    /// The share of the way a place is at.
    pub(super) fn share(&self, place: u32) -> f64 {
        (f64::from(place) + 0.5) / f64::from(self.count)
    }

    /// Where a place is on the picture.
    pub(super) fn spot(&self, place: u32) -> Spot {
        self.line.place(self.share(place))
    }

    /// The places in some pixels, from the first up to the second. There may be
    /// one more at either end.
    pub(super) fn places(&self, extent: &Extent) -> Option<[u32; 2]> {
        let count = f64::from(self.count);
        let [one, other] = self.line.within(extent)?;
        let first = ((one * count).floor() - 1.0).max(0.0);
        let last = ((other * count).ceil() + 1.0).min(count);
        Some([first, last.max(first)].map(|place| place as u32))
    }
}
