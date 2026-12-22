//! Which samples of a picture a triangle has.
//!
//! Its corners are rounded to a 256th of a pixel, and from there on its shape is
//! whole-number arithmetic. A pixel has sixteen samples, four by four at its odd
//! eighths, and one that lies on an edge is in the triangle that has it for a
//! top or a left edge. So triangles that share an edge share no sample and
//! leave none between them.

/// How many parts of a pixel there are across and down.
pub(super) const PARTS: i64 = 256;
/// How far a pixel's first sample is from its corner, and from the next.
pub(super) const FIRST: i64 = PARTS / 8;
pub(super) const NEXT: i64 = PARTS / 4;
/// How many samples a pixel has in a row, and in all.
pub(super) const ACROSS: usize = 4;
pub(super) const SAMPLES: usize = ACROSS * ACROSS;

/// How many pixels from the picture's corner a place may be, any way: what is
/// farther is cut off.
///
/// A place is then within 2^28 parts and a side of a triangle within 2^29, so
/// that twice an area is under 2^60 and none of what follows leaves sixty-four
/// bits.
pub(super) const REACH: f64 = 1_048_576.0;

/// Some pixels: the columns and the rows from the first of each up to the second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Extent {
    pub(super) columns: [i32; 2],
    pub(super) rows: [i32; 2],
}

impl Extent {
    /// The pixels some places are in, and those that come so near one of them:
    /// all in parts of a pixel.
    pub(super) fn around<const N: usize>(places: [[i32; 2]; N], by: i64) -> Extent {
        let [columns, rows] = [0, 1].map(|axis: usize| {
            let along = places.map(|place| i64::from(place[axis]));
            let least = along.iter().copied().min().unwrap_or(0) - by;
            let most = along.iter().copied().max().unwrap_or(0) + by;
            [least.div_euclid(PARTS), most.div_euclid(PARTS) + 1].map(|pixel| pixel as i32)
        });
        Extent { columns, rows }
    }

    /// These and so many more on every side.
    pub(super) fn grown(&self, by: i64) -> Extent {
        let grown = |[first, last]: [i32; 2]| [first - by as i32, last + by as i32];
        Extent {
            columns: grown(self.columns),
            rows: grown(self.rows),
        }
    }

    /// The pixels that are in another too.
    pub(super) fn within(&self, other: &Extent) -> Extent {
        let common = |one: [i32; 2], other: [i32; 2]| {
            let first = one[0].max(other[0]);
            [first, one[1].min(other[1]).max(first)]
        };
        Extent {
            columns: common(self.columns, other.columns),
            rows: common(self.rows, other.rows),
        }
    }

    /// The fewest that have all of these and all of another.
    pub(super) fn with(&self, other: &Extent) -> Extent {
        let both = |one: [i32; 2], other: [i32; 2]| [one[0].min(other[0]), one[1].max(other[1])];
        Extent {
            columns: both(self.columns, other.columns),
            rows: both(self.rows, other.rows),
        }
    }

    /// Whether any pixel is in both.
    pub(super) fn meets(&self, other: &Extent) -> bool {
        let meet = |one: [i32; 2], other: [i32; 2]| one[0] < other[1] && other[0] < one[1];
        meet(self.columns, other.columns) && meet(self.rows, other.rows)
    }

    /// How many columns and how many rows there are.
    pub(super) fn sides(&self) -> [u64; 2] {
        [self.columns, self.rows].map(|[first, last]| i64::from(last - first).max(0) as u64)
    }

    pub(super) fn pixels(&self) -> u64 {
        let [wide, high] = self.sides();
        wide * high
    }

    /// Where a pixel is among them, row by row from the first.
    pub(super) fn place(&self, column: i64, row: i64) -> Option<usize> {
        let [columns, rows] = [self.columns, self.rows].map(|ends| ends.map(i64::from));
        let inside = column >= columns[0] && column < columns[1] && row >= rows[0] && row < rows[1];
        inside.then(|| ((row - rows[0]) * (columns[1] - columns[0]) + column - columns[0]) as usize)
    }

    /// The halves of them, divided across the longer side.
    pub(super) fn halves(&self) -> [Extent; 2] {
        let [wide, high] = self.sides();
        let middle = |[first, last]: [i32; 2]| first + (last - first) / 2;
        let (mut one, mut other) = (*self, *self);
        if wide > high {
            one.columns[1] = middle(self.columns);
            other.columns[0] = one.columns[1];
        } else {
            one.rows[1] = middle(self.rows);
            other.rows[0] = one.rows[1];
        }
        [one, other]
    }
}

/// A corner on the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Spot {
    /// Where it is, in parts of a pixel to the right and down.
    pub(super) at: [i32; 2],
    /// How near it is. More is nearer, and it is linear across the picture.
    pub(super) near: f64,
}

impl Spot {
    /// A corner so many pixels to the right and down, neither past [`REACH`].
    pub(super) fn new(at: [f64; 2], near: f64) -> Spot {
        let part = |pixels: f64| (pixels.clamp(-REACH, REACH) * PARTS as f64).round() as i32;
        Spot {
            at: at.map(part),
            near,
        }
    }
}

/// A triangle on the picture: a face, or a part of what is left of one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Triangle {
    pub(super) spots: [Spot; 3],
}

impl Triangle {
    /// The triangle of three corners, and which of them each of its own is.
    /// Three in a line have none.
    ///
    /// It is the same whichever comes first and whichever way round they go, so
    /// that of two faces that lie on one another neither is nearer.
    pub(super) fn new(corners: [Spot; 3]) -> Option<(Triangle, [u8; 3])> {
        let mut order = [0u8, 1, 2];
        let spot = |which: u8| corners[usize::from(which)];
        order.sort_by(|one, other| {
            let (one, other) = (spot(*one), spot(*other));
            let places = one.at.cmp(&other.at);
            places.then(one.near.total_cmp(&other.near))
        });
        let mut triangle = Triangle {
            spots: order.map(spot),
        };
        let area = triangle.area();
        if area == 0 {
            return None;
        }
        if area < 0 {
            triangle.spots.swap(1, 2);
            order.swap(1, 2);
        }
        Some((triangle, order))
    }

    /// Twice its area.
    fn area(&self) -> i64 {
        let [a, b, c] = self.spots.map(|spot| spot.at.map(i64::from));
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    }

    /// The pixels it can have a sample in.
    pub(super) fn extent(&self) -> Extent {
        Extent::around(self.spots.map(|spot| spot.at), 0)
    }

    /// How many pixels it has of those from its first row and column to its last,
    /// or more: no more than there are of them within an extent, nor than its
    /// area comes to with a pixel more all round.
    pub(super) fn pixels(&self, within: &Extent) -> u64 {
        let own = self.extent().within(within);
        let [wide, high] = own.sides();
        let whole = self.area().unsigned_abs() / (2 * PARTS * PARTS) as u64;
        (wide * high).min(whole + 2 * (wide + high) + 4)
    }

    pub(super) fn edges(&self) -> Edges {
        let area = self.area() as f64;
        let mut edges = Edges {
            across: [0; 3],
            down: [0; 3],
            offset: [0; 3],
            least: [0; 3],
            nears: self.spots.map(|spot| spot.near / area),
        };
        for corner in 0..3 {
            let [a, b] = [(corner + 1) % 3, (corner + 2) % 3];
            let [a, b] = [self.spots[a].at, self.spots[b].at].map(|at| at.map(i64::from));
            let across = a[1] - b[1];
            let down = b[0] - a[0];
            edges.across[corner] = across;
            edges.down[corner] = down;
            edges.offset[corner] = -(across * a[0] + down * a[1]);
            // What is on a left edge, which goes up, or on a top one, which goes
            // to the right, is in the triangle.
            let mine = across > 0 || (across == 0 && down > 0);
            edges.least[corner] = i64::from(!mine);
        }
        edges
    }
}

/// The edges of a triangle, each with the corner it lies across from.
///
/// An edge gives every place a number, nought on it and more inside. It is the
/// share of that corner in the place, in a triangle whose three shares come to
/// twice its area.
#[derive(Clone, Copy, Debug)]
pub(super) struct Edges {
    /// How much the number grows by, one part to the right and one down.
    across: [i64; 3],
    down: [i64; 3],
    /// What it is at the picture's corner.
    offset: [i64; 3],
    /// The least it is inside.
    least: [i64; 3],
    /// How near each corner is, by twice the area.
    nears: [f64; 3],
}

/// The samples a triangle has in one pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Covered {
    /// A bit for each, row by row from the top, the first of them the lowest.
    pub(super) mask: u16,
    /// The three numbers of the first.
    first: [i64; 3],
}

/// Where a pixel's sample is among them, in a row and down.
pub(super) fn place(sample: usize) -> [i64; 2] {
    [(sample % ACROSS) as i64, (sample / ACROSS) as i64]
}

/// Where a sample is on the picture, in parts of a pixel.
pub(super) fn sample_at(column: i64, row: i64, sample: usize) -> [i64; 2] {
    let [right, below] = place(sample);
    [(column, right), (row, below)].map(|(pixel, step)| pixel * PARTS + FIRST + step * NEXT)
}

impl Edges {
    /// The pixels of a row that may have a sample of it: none before the first
    /// or from the second on, of those from `columns[0]` up to `columns[1]`.
    pub(super) fn span(&self, row: i64, columns: [i64; 2]) -> [i64; 2] {
        let [mut from, mut to] = columns;
        for corner in 0..3 {
            let (across, down) = (self.across[corner], self.down[corner]);
            let at_nought = across * FIRST + down * (row * PARTS + FIRST) + self.offset[corner];
            // At the pixel's sample that is farthest inside the edge.
            let most = at_nought + (across.max(0) + down.max(0)) * NEXT * (ACROSS as i64 - 1);
            // It has to be nought or more, and grows by this from a pixel to the
            // next.
            let wanted = -most;
            let step = across * PARTS;
            if step > 0 {
                from = from.max(-(-wanted).div_euclid(step));
            } else if step < 0 {
                to = to.min((-wanted).div_euclid(-step) + 1);
            } else if wanted > 0 {
                return [columns[0]; 2];
            }
        }
        [from, to.max(from)]
    }

    /// The samples it has in a pixel.
    pub(super) fn covered(&self, column: i64, row: i64) -> Covered {
        let [x, y] = [column, row].map(|pixel| pixel * PARTS + FIRST);
        let mut first = [0; 3];
        let mut mask = u16::MAX;
        for (corner, first) in first.iter_mut().enumerate() {
            let (across, down) = (self.across[corner], self.down[corner]);
            *first = across * x + down * y + self.offset[corner];
            let least = self.least[corner];
            // The numbers of the pixel's four outer samples say whether all of
            // it is inside or none.
            let wide = [across, down].map(|step| step * NEXT * (ACROSS as i64 - 1));
            let lowest = *first + wide[0].min(0) + wide[1].min(0);
            let highest = *first + wide[0].max(0) + wide[1].max(0);
            if lowest >= least {
                continue;
            }
            if highest < least {
                mask = 0;
                continue;
            }
            for sample in 0..SAMPLES {
                let [right, below] = place(sample);
                if *first + (across * right + down * below) * NEXT < least {
                    mask &= !(1 << sample);
                }
            }
        }
        Covered { mask, first }
    }

    /// How near it is at a sample.
    pub(super) fn near(&self, covered: &Covered, sample: usize) -> f64 {
        let [right, below] = place(sample);
        let part = |corner: usize| {
            let step = self.across[corner] * right + self.down[corner] * below;
            (covered.first[corner] + step * NEXT) as f64 * self.nears[corner]
        };
        part(0) + part(1) + part(2)
    }

    /// How near the plane it lies in is at a place, in parts of a pixel.
    pub(super) fn at(&self, place: [i32; 2]) -> f64 {
        let [x, y] = place.map(i64::from);
        let part = |corner: usize| {
            let share = self.across[corner] * x + self.down[corner] * y + self.offset[corner];
            share as f64 * self.nears[corner]
        };
        part(0) + part(1) + part(2)
    }

    /// How near it is at the first of the samples of a pixel, and how much nearer
    /// at the next in a row and at the next one down.
    pub(super) fn plane(&self, covered: &Covered) -> [f64; 3] {
        let part = |shares: &[i64; 3]| {
            let part = |corner: usize| shares[corner] as f64 * self.nears[corner];
            part(0) + part(1) + part(2)
        };
        let step = |steps: &[i64; 3]| part(&steps.map(|step| step * NEXT));
        [part(&covered.first), step(&self.across), step(&self.down)]
    }

    /// The shares of the three corners a pixel to the right of a place that has
    /// these of them, and a pixel below it.
    pub(super) fn beside(&self, shares: &[f64; 3]) -> [[f64; 3]; 2] {
        [&self.across, &self.down].map(|steps| {
            std::array::from_fn(|corner| shares[corner] + (steps[corner] * PARTS) as f64)
        })
    }

    /// How much nearer it grows at the most over a pixel to the side and one up
    /// or down.
    pub(super) fn slope(&self) -> f64 {
        let part = |steps: &[i64; 3]| {
            let part = |corner: usize| steps[corner] as f64 * self.nears[corner];
            (part(0) + part(1) + part(2)).abs()
        };
        (part(&self.across) + part(&self.down)) * PARTS as f64
    }

    /// The shares of the three corners in the middle of the samples it has in a
    /// pixel, as they are on the picture and up to a factor.
    pub(super) fn middle(&self, covered: &Covered) -> [f64; 3] {
        let mut sums = [0; 2];
        for sample in 0..SAMPLES {
            if covered.mask >> sample & 1 == 1 {
                let [right, below] = place(sample);
                sums[0] += right;
                sums[1] += below;
            }
        }
        let many = f64::from(covered.mask.count_ones());
        let [right, below] = sums.map(|sum| sum as f64 / many);
        let share = |corner: usize| {
            let [across, down] = [self.across[corner], self.down[corner]];
            let step = across as f64 * right + down as f64 * below;
            covered.first[corner] as f64 + step * NEXT as f64
        };
        [share(0), share(1), share(2)]
    }
}
