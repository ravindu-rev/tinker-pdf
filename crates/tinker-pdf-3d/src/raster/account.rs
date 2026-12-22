//! What drawing a picture takes, in samples, as worked out before any of it is
//! drawn.
//!
//! That goes by the whole picture and not by the window that is asked for, so
//! that every window of it is drawn or none. But a picture may be as large as a
//! page seen very near, of which nobody draws more than a window or two, so what
//! it has for nothing would be more than anybody can wait for if all of it could
//! be spent in one place. So the picture is divided into fields, and what a field
//! has for nothing is spent there.

use super::cover::{Extent, PARTS, SAMPLES};
use super::item::Piece;
use super::stroke::Stroke;
use super::window::{LAYERS, TILE};
use crate::surface::Surface;

/// How many fields a picture has across, and down, at the most. Each is some
/// windows wide and high.
const FIELDS: u64 = 256;

/// How many samples a face takes for each of its pixels, and one that is seen
/// through, which is held beside them and put in its place among its like.
const FACE: u64 = SAMPLES as u64;
const THROUGH: u64 = 4 * FACE;
/// How many it takes to go past one that is in none of a window's pixels, but
/// lies near one that is.
const PAST: u64 = 16;

/// How many pixels wide or high a triangle is at the most whose pixels are taken
/// to be those of the box round it, or of its area with some all round.
const SMALL: u64 = 32;

/// What is taken in each field.
struct Spread {
    /// How many pixels wide and high a field is, but at the picture's right and
    /// lower edge, and how many there are across and down.
    side: i32,
    count: [usize; 2],
    /// By how much more is taken in one than in that to the left of it, row by
    /// row, with one more at the end of each row.
    steps: Vec<f64>,
}

impl Spread {
    fn new(picture: &Extent) -> Spread {
        let sides = picture.sides();
        let windows = sides[0].max(sides[1]).div_ceil(FIELDS * TILE as u64).max(1);
        let side = windows * TILE as u64;
        let count = sides.map(|pixels| pixels.div_ceil(side).max(1) as usize);
        Spread {
            side: side as i32,
            count,
            steps: vec![0.0; (count[0] + 1) * count[1]],
        }
    }

    /// The first and the last of the fields across that some columns are in, or of
    /// those down that some rows are. What is outside of the picture counts for
    /// the field that is nearest.
    fn fields(&self, axis: usize, [first, last]: [i32; 2]) -> [usize; 2] {
        let field = |pixel: i32| (pixel.max(0) / self.side) as usize;
        [first, last - 1].map(|pixel| field(pixel).min(self.count[axis] - 1))
    }

    /// Adds what something takes that is in some pixels. For those of their rows
    /// that are in one row of fields `taken` says in which columns it is, and what
    /// it takes there; it is taken to be spread evenly over those. Answers how many
    /// more rows of fields than one it is in.
    fn add(&mut self, extent: &Extent, mut taken: impl FnMut(&Extent) -> ([i32; 2], u64)) -> u64 {
        if extent.pixels() == 0 {
            return 0;
        }
        let [first, last] = self.fields(1, extent.rows);
        for field in first..=last {
            let mut own = *extent;
            if field > first {
                own.rows[0] = field as i32 * self.side;
            }
            if field < last {
                own.rows[1] = (field as i32 + 1) * self.side;
            }
            let (columns, taken) = taken(&own);
            let [from, to] = self.fields(0, columns);
            let count = to.saturating_sub(from) + 1;
            // In whole numbers, which come to their sums without a rest.
            let each = taken.div_ceil(count as u64) as f64;
            let row = field * (self.count[0] + 1);
            for (at, more) in [(from, each), (from + count, -each)] {
                if let Some(step) = self.steps.get_mut(row + at) {
                    *step += more;
                }
            }
        }
        (last - first) as u64
    }

    /// What is taken in each field, row by row.
    fn each(&self) -> impl Iterator<Item = f64> + '_ {
        let rows = self.steps.chunks(self.count[0] + 1);
        rows.flat_map(|row| {
            let sums = row.iter().scan(0.0, |sum, step| {
                *sum += step;
                Some(*sum)
            });
            sums.take(row.len() - 1)
        })
    }
}

/// Which of some pixels a shape is in: from which column to which, and about how
/// many they are.
///
/// It has up to three corners, and straight sides from each to the next. `span`
/// says from which column to which it is in a row, and that goes evenly from any
/// row to the next in which it has a corner, or in which a side of it goes out of
/// the columns.
fn part(
    own: &Extent,
    corners: &[[i32; 2]],
    span: impl Fn(i64, [i64; 2]) -> [i64; 2],
) -> ([i32; 2], u64) {
    let [columns, rows] = [own.columns, own.rows].map(|ends| ends.map(i64::from));
    let row = |down: i64| down.div_euclid(PARTS).clamp(rows[0], rows[1] - 1);
    let mut ends = [i64::MAX, i64::MIN];
    let mut reach = |from: i64, to: i64| ends = [ends[0].min(from), ends[1].max(to)];
    // The first row, the last, and those of three corners and six ways out.
    let mut at = [[rows[0]; 4]; 4];
    at[3][1] = rows[1] - 1;
    let next = corners.iter().cycle().skip(1);
    for ((at, from), to) in at.iter_mut().zip(corners).zip(next) {
        let [from, to] = [from, to].map(|corner| corner.map(i64::from));
        let whole = [to[0] - from[0], to[1] - from[1]];
        let sides = [columns[0] * PARTS, columns[1] * PARTS - 1];
        let out = sides.map(|side| {
            let way = side - from[0];
            let past = (way > 0 && way < whole[0]) || (way < 0 && way > whole[0]);
            past.then(|| [side, from[1] + whole[1] * way / whole[0]])
        });
        for [across, down] in [Some(from), out[0], out[1]].into_iter().flatten() {
            let [column, row] = [across, down].map(|part| part.div_euclid(PARTS));
            if (rows[0]..rows[1]).contains(&row) && (columns[0]..columns[1]).contains(&column) {
                reach(column, column + 1);
            }
        }
        let out = out.map(|out| out.map_or(from[1], |[_, down]| down));
        // A corner that lies between two rows is in the one above or below.
        *at = [from[1] - 1, from[1], out[0], out[1]].map(row);
    }
    let mut at = at.concat();
    at.sort_unstable();

    let (mut pixels, mut before) = (0, None);
    for row in at {
        let [from, to] = span(row, columns);
        let wide = (to - from).max(0) as u64;
        if wide > 0 {
            reach(from, to);
        }
        if let Some((above, width)) = before.replace((row, wide)) {
            pixels += (row - above) as u64 * (width + wide).div_ceil(2);
        }
    }
    pixels += before.map_or(0, |(_, wide)| wide);
    // Where it is in none of them it takes what going over the rows does.
    if ends[0] >= ends[1] {
        ends = [columns[0], columns[0] + 1];
    }
    (ends.map(|column| column as i32), pixels)
}

/// How many samples a colour of a surface takes at a place.
fn colour(surface: &Surface) -> u64 {
    match surface {
        Surface::Flat { .. } => 0,
        Surface::Coated(coated) => coated.cost,
    }
}

/// How many windows some pixels of a picture are in, across and down.
fn windows(extent: &Extent) -> [u64; 2] {
    [extent.columns, extent.rows].map(|[first, last]| {
        let [first, last] = [first, last - 1].map(|pixel| pixel.div_euclid(TILE));
        i64::from(last - first + 1).max(0) as u64
    })
}

/// What laying whatever shows takes.
pub(super) struct Account {
    picture: Extent,
    /// The pixels of the picture and those that are laid round them, which are so
    /// many on every side of a window.
    round: Extent,
    margin: i64,
    /// What it takes to hold something to the planes.
    each: u64,
    /// How often a face is laid, since what is laid round a window is laid in the
    /// next one too.
    again: f64,
    laid: Spread,
    /// What is taken by the faces that are seen through, and how many pixels they
    /// have.
    through: Spread,
    layers: u64,
    /// How many runs there are, all of which are looked at for every window.
    runs: u64,
}

impl Account {
    pub(super) fn new(picture: Extent, margin: i64, each: u64) -> Account {
        let round = picture.grown(margin);
        let sides = picture.sides().into_iter().zip(round.sides());
        let again = sides.zip(windows(&picture)).map(|((own, round), windows)| {
            let laid = own as f64 + (round - own) as f64 * windows as f64;
            laid / round.max(1) as f64
        });
        Account {
            picture,
            round,
            margin,
            each,
            again: again.product(),
            laid: Spread::new(&picture),
            through: Spread::new(&picture),
            layers: 0,
            runs: 0,
        }
    }

    /// The pixels in which anything is laid.
    pub(super) fn round(&self) -> &Extent {
        &self.round
    }

    /// Adds a triangle of a face, and says how many steps that took past the first.
    pub(super) fn face(&mut self, piece: &Piece, surface: &Surface) -> u64 {
        let triangle = &piece.triangle;
        let through = surface.seen_through();
        // One that is cut is cut anew for each pixel that shows it.
        let cut = if piece.is_cut() { self.each } else { 0 };
        let pixel = if through { THROUGH } else { FACE + cut };
        let pixel = pixel.saturating_add(colour(surface));

        let own = triangle.extent().within(&self.round);
        let (again, layers) = (self.again, &mut self.layers);
        let mut edges = None;
        let corners = triangle.spots.map(|spot| spot.at);
        let small = own.sides().into_iter().all(|side| side <= SMALL);
        let taken = |own_rows: &Extent| {
            let rows = own_rows.sides()[1];
            let (columns, pixels) = if small {
                (own.columns, triangle.pixels(own_rows))
            } else {
                let edges = edges.get_or_insert_with(|| triangle.edges());
                part(own_rows, &corners, |row, columns| edges.span(row, columns))
            };
            if through {
                *layers = layers.saturating_add(pixels);
            }
            let taken = pixels.saturating_mul(pixel).saturating_add(1 + rows);
            (columns, (taken as f64 * again).ceil() as u64)
        };
        let spread = if through {
            &mut self.through
        } else {
            &mut self.laid
        };
        spread.add(&own, taken)
    }

    /// Adds a line, and says as much. A line is asked at each of its places what
    /// lies before it at four samples.
    pub(super) fn line(&mut self, stroke: &Stroke, surface: &Surface) -> u64 {
        let line = &stroke.line;
        let own = line.extent().within(&self.round);
        let place = (4 * (FACE + self.each)).saturating_add(colour(surface));
        let corners = line.ends.map(|end| end.at);
        self.laid.add(&own, |own_rows| {
            let columns = if own_rows.rows == own.rows {
                own.columns
            } else {
                let span = |row, columns| line.span(row, columns);
                part(own_rows, &corners, span).0
            };
            let [begin, end] = stroke.places(own_rows).unwrap_or_default();
            let places = u64::from(end - begin).saturating_mul(place);
            let pixels = line.pixels(own_rows).saturating_mul(FACE);
            (columns, pixels.saturating_add(places))
        })
    }

    /// Adds a run of so many faces or lines that are in some pixels, all of which
    /// are gone past for every window that has one of those or is so near one, and
    /// says as much.
    pub(super) fn run(&mut self, extent: &Extent, count: usize) -> u64 {
        self.runs += 1;
        let past = (count as u64).saturating_mul(PAST * self.each);
        let own = extent.grown(self.margin).within(&self.picture);
        self.laid.add(&own, |own| {
            let [across, down] = windows(own);
            (own.columns, (across * down).saturating_mul(past))
        })
    }

    /// What all of it takes past so many samples for each pixel.
    pub(super) fn over(&self, free: u64) -> u64 {
        // Where there is more to be seen through than there is room for at once
        // it is first counted.
        let counted = if self.layers > LAYERS as u64 {
            2.0
        } else {
            1.0
        };
        let fields = self.laid.each().zip(self.through.each()).enumerate();
        let over = fields.map(|(at, (laid, through))| {
            let [across, side] = [self.laid.count[0], self.laid.side as usize];
            let own = [(at % across, 0), (at / across, 1)].map(|(field, axis)| {
                let first = (field * side) as i32;
                let most = [self.picture.columns, self.picture.rows][axis][1];
                [first, most.min(first + self.laid.side)]
            });
            let own = Extent {
                columns: own[0],
                rows: own[1],
            };
            let [across, down] = windows(&own);
            let looked = (across * down).saturating_mul(self.runs);
            let pixels = own.pixels() as f64;
            let taken = laid + counted * through + looked as f64 + FACE as f64 * pixels;
            (taken - free as f64 * pixels).max(0.0)
        });
        over.sum::<f64>() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::super::cover::{Spot, Triangle};
    use super::super::item::Shares;
    use super::super::stroke::Line;
    use super::*;
    use crate::write::Noise;

    fn sized(columns: i32, rows: i32) -> Extent {
        Extent {
            columns: [0, columns],
            rows: [0, rows],
        }
    }

    #[test]
    fn what_something_takes_is_counted_where_it_is() {
        let picture = sized(1000, 700);
        let flat = Surface::flat([0.5; 3], 1.0);
        let mut noise = Noise(3);
        for which in 0..240 {
            // In one field or in many, and some of it outside of the picture.
            let reach = [60, 400, 3000][which % 3];
            let mut spot = |around: [f64; 2]| {
                let by = [0, 1].map(|_| f64::from(noise.under(reach)) - f64::from(reach) / 2.0);
                Spot::new([around[0] + by[0], around[1] + by[1]], 0.0)
            };
            let middle = spot([500.0, 350.0]).at.map(|part| f64::from(part) / 256.0);
            let spots = [spot(middle), spot(middle), spot(middle)];
            let mut account = Account::new(picture, 0, 1);
            // The pixels it is laid on, by their fields: eight across.
            let mut laid = [0u64; 48];
            let mut lay = |span: &dyn Fn(i64) -> [i64; 2], has: &dyn Fn(i64, i64) -> bool| {
                for row in 0..700 {
                    let [from, to] = span(row);
                    for column in (from..to).filter(|column| has(*column, row)) {
                        laid[(row / 128 * 8 + column / 128) as usize] += 1;
                    }
                }
            };
            let least = if which % 2 == 0 {
                let Some((triangle, order)) = Triangle::new(spots) else {
                    continue;
                };
                let shares = Shares::Whole(order);
                account.face(&Piece { triangle, shares }, &flat);
                let edges = triangle.edges();
                let has = |column, row| edges.covered(column, row).mask != 0;
                lay(&|row| edges.span(row, [0, 1000]), &has);
                0
            } else {
                let half = [128, 700, 16_000][which % 9 / 3];
                let ends = [spots[0], spots[1]];
                let stroke = Stroke::new(Line { ends, half }, [0.0, 1.0]);
                account.line(&stroke, &flat);
                // Going by a sample in the middle of each.
                let has = |column, row| stroke.line.along(column, row, 5).is_some();
                lay(&|row| stroke.line.span(row, [0, 1000]), &has);
                // What it takes to ask what is before it.
                stroke.places(&picture).map_or(0, |[from, to]| to - from) * 4 * 17
            };

            let taken: Vec<f64> = account.laid.each().collect();
            assert_eq!(taken.len(), laid.len());
            for (taken, laid) in taken.iter().zip(laid) {
                assert!(*taken >= laid as f64 * 4.0, "{which}: {taken}, {laid}");
            }
            let (all, laid) = (taken.iter().sum::<f64>(), laid.iter().sum::<u64>());
            let most = f64::from(least) * 1.1 + (laid as f64 * 5.0 + 60.0) * 16.0;
            assert!(all < most, "{which}: {all}, {most}");
        }
    }

    #[test]
    fn what_is_done_more_than_once_is_counted_as_often() {
        // Four windows across and two down, each a field, and a face that is in
        // all of them and beyond.
        let picture = sized(512, 256);
        const PIXELS: u64 = 512 * 256;
        let corners = [[-900.0, -900.0], [2900.0, -900.0], [-900.0, 2900.0]];
        let spots = corners.map(|at| Spot::new(at, 0.0));
        let (triangle, order) = Triangle::new(spots).expect("a triangle");
        let whole = Shares::Whole(order);
        let cut = Shares::Cut([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        // What so many of it take, past what the picture does by itself.
        let faces = |margin: i64, shares: Shares, opacity: f64, count: usize| {
            let mut account = Account::new(picture, margin, 3);
            let surface = Surface::flat([0.5; 3], opacity);
            for _ in 0..count {
                account.face(&Piece { triangle, shares }, &surface);
            }
            account.over(0) - 16 * PIXELS
        };
        let near = |own: u64, wanted: u64| {
            assert!((wanted..wanted + 5000).contains(&own), "{own}, {wanted}");
        };
        near(faces(0, whole, 1.0, 1), 16 * PIXELS);
        // One that is cut is held to three planes at each of its pixels.
        near(faces(0, cut, 1.0, 1), 19 * PIXELS);
        // Every window lays eight pixels more on each of its sides.
        near(
            faces(8, whole, 1.0, 1),
            16 * (512 + 4 * 16) * (256 + 2 * 16),
        );
        // There is room for two such faces that are seen through, and with a third
        // all of them are counted first.
        near(faces(0, whole, 0.5, 2), 2 * 64 * PIXELS);
        near(faces(0, whole, 0.5, 3), 2 * 3 * 64 * PIXELS);

        // Every window looks at a run, and those it is in or near to go past each
        // of what is in it: here two of them, and with so many pixels round a
        // window four, in two rows of fields.
        for (margin, more, windows) in [(0, 0, 2), (20, 1, 4)] {
            let mut account = Account::new(picture, margin, 3);
            let extent = Extent {
                columns: [100, 140],
                rows: [30, 110],
            };
            assert_eq!(account.run(&extent, 50), more);
            assert_eq!(account.over(16), 8 + windows * 50 * 16 * 3);
        }
    }

    #[test]
    fn a_field_has_nothing_from_the_others() {
        // The fields of a picture this large are sixteen windows wide.
        let side = 1 << 19;
        let picture = sized(side, side);
        let empty = Account::new(picture, 0, 1);
        assert_eq!((empty.laid.side, empty.laid.count), (2048, [256; 2]));
        assert_eq!((empty.over(16), empty.over(15)), (0, 1 << 38));

        // What is laid sixty-four times over one of them is more than is free
        // there, and laid over sixty-four of them it is not.
        let (shares, flat) = (Shares::Whole([0, 1, 2]), Surface::flat([0.5; 3], 1.0));
        let over = |places: &dyn Fn(u32) -> [f64; 2]| {
            let mut account = Account::new(picture, 0, 1);
            for which in 0..64 {
                let [x, y] = places(which).map(|field| field * 2048.0);
                let corners = [[8.0, 8.0], [2040.0, 8.0], [8.0, 2040.0]];
                let spots = corners.map(|[across, down]| Spot::new([x + across, y + down], 0.0));
                let (triangle, _) = Triangle::new(spots).expect("a triangle");
                account.face(&Piece { triangle, shares }, &flat);
            }
            account.over(512)
        };
        let together = over(&|_| [100.0; 2]);
        let least = 64 * 16 * (2032 * 2032 / 2) - (512 - 16) * 2048 * 2048;
        assert!(
            (least..least * 6 / 5).contains(&together),
            "{together}, {least}"
        );
        assert_eq!(over(&|which| [which % 8, which / 8].map(f64::from)), 0);
    }
}
