//! Which samples of a picture a line has.
//!
//! A line is as wide as it is told to be and has round ends, so that lines that
//! meet leave no notch between them. A line whose ends are one is a dot.

use super::cover::{sample_at, Spot, PARTS};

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

    /// The first and the last row of pixels it can have a sample in.
    pub(super) fn rows(&self) -> [i64; 2] {
        let [a, b] = self.ends.map(|end| i64::from(end.at[1]));
        [a.min(b) - self.half, a.max(b) + self.half].map(|down| down.div_euclid(PARTS))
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
    pub(super) fn through(&self, within: [[i64; 2]; 2]) -> Option<[f64; 2]> {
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
    pub(super) fn place(&self, share: f64) -> Spot {
        let (from, whole) = (self.from(), self.whole());
        let [near, far] = self.ends.map(|end| end.near);
        Spot {
            at: [0, 1].map(|axis: usize| (from[axis] + whole[axis] * share).round() as i32),
            near: near + (far - near) * share,
        }
    }
}
