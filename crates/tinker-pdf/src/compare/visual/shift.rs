//! How far what is on the new page is from where it is on the old one
//! ([`crate::VisualOptions::align`]), read from their pictures.
//!
//! First to the pixel. How much ink each row of a picture has says how far the rows of the one
//! are from those of the other, whatever is beside them, and the columns likewise. For each axis
//! the shifts are taken that have the ink of the two most alike ([`nearest`]), and of every pair
//! of them the one that has the pictures themselves least apart ([`Compared::apart`]).
//!
//! Then to a part of one. Two pictures of an edge that is less than a pixel further on in the one
//! are apart there by as much as the edge is steep and as it is further on, so all the edges that
//! the pages have in common say how far that is ([`residue`]). The new page is drawn again by as
//! much back, which has its edges fall on the pixels as those of the old one do, and is looked at
//! again, [`MOST_DRAWN`] times at most. What has the pictures least apart is kept.
//!
//! Every sum is of integers, and a shift is so many 256ths of a pixel.

use std::cmp::Reverse;

use super::{place, Compared, Laid, Placed, Shift};
use crate::{Bitmap, Page, PixelRegion, RenderOptions};

/// How many parts of a pixel a shift is told in.
pub(super) const PARTS: i64 = 256;

/// The most steps that the shifts of one axis are looked through in, a step for a row of either
/// picture at each shift: enough for every shift that pictures of eight thousand rows have.
const MOST_STEPS: usize = 1 << 28;

/// How many shifts are taken for each axis, beside none.
const NEAREST: usize = 3;

/// How many times a page is drawn again at most.
const MOST_DRAWN: usize = 3;

/// By how much a page may be further on, in parts of a pixel, and not be drawn again: a quarter
/// of the way from one of the places that a glyph is drawn at to the next.
const NEAR: i64 = PARTS / 64;

impl Shift {
    /// What it has over whole pixels, in parts of one.
    pub(super) fn over(self) -> [i64; 2] {
        self.0.map(|by| by.rem_euclid(PARTS))
    }

    fn length(self) -> i64 {
        let [across, down] = self.0.map(i64::abs);
        across + down
    }
}

/// The new page's picture where it is drawn again, how it lies and how far the two pictures are
/// apart then.
struct Lies {
    picture: Option<Bitmap>,
    shift: Shift,
    apart: u64,
}

impl Compared<'_> {
    /// Finds how far what is on the new page is from where it is on the old one, no further than
    /// `most` pixels each way, and has the new page's picture lie so, drawn as `render` says.
    pub(super) fn align(&mut self, most: u32, render: &RenderOptions) {
        let laid = self.laid();
        let corner_to_corner = self.apart(&laid, u64::MAX);
        if corner_to_corner == 0 {
            return;
        }
        let [old_across, old_down] = self.ink(&laid, &laid.old);
        let [new_across, new_down] = self.ink(&laid, &laid.new);
        let across = nearest(&old_across, &new_across, most);
        let down = nearest(&old_down, &new_down, most);
        let pairs = across
            .iter()
            .flat_map(|x| down.iter().map(move |y| [*x, *y]));
        let mut shifts: Vec<Shift> = pairs.map(|pair| Shift(pair.map(|by| by * PARTS))).collect();
        // The least is looked at first: one that is as good and further is not taken.
        crate::sort::by_key(&mut shifts, |shift| (shift.length(), *shift));
        let mut least = Lies {
            picture: None,
            shift: Shift::default(),
            apart: corner_to_corner,
        };
        let [old, new] = &self.pictures;
        for shift in shifts {
            let apart = self.apart(&Laid::of([old, new], shift), least.apart);
            if apart < least.apart {
                (least.shift, least.apart) = (shift, apart);
            }
        }
        let least = self.closer(least, render);
        // Two pages that have nothing in common are about as far apart however they lie, and
        // the least of many shifts is a little less for no reason.
        if least.apart > corner_to_corner - corner_to_corner / 8 {
            return;
        }
        self.shift = least.shift;
        if let ([_, new], Some(picture)) = (&mut self.pictures, least.picture) {
            *new = picture;
        }
    }

    /// The new page's picture where it lies closer than `least` by a part of a pixel, drawn again
    /// as `render` says without that part; `least` where none does.
    fn closer(&self, mut least: Lies, render: &RenderOptions) -> Lies {
        let [old, new] = &self.pictures;
        let mut at = least.shift;
        let mut left = residue(&Laid::of([old, new], at));
        let mut last = [None; 2];
        for _ in 0..MOST_DRAWN {
            if left.iter().all(|by| by.abs() < NEAR) {
                break;
            }
            let [across, down] = [step(left[0], last[0]), step(left[1], last[1])];
            at = Shift([at.0[0] + across, at.0[1] + down]);
            let picture = self.drawn_back(at.over(), render);
            let laid = Laid::of([old, &picture], at);
            let before = left;
            left = residue(&laid);
            last = [
                Some((across, before[0] - left[0])),
                Some((down, before[1] - left[1])),
            ];
            let apart = self.apart(&laid, least.apart);
            if apart < least.apart {
                least = Lies {
                    picture: Some(picture),
                    shift: at,
                    apart,
                };
            }
        }
        least
    }

    /// The new page as `render` draws it, all that is on it `by` parts of a pixel further to the
    /// left and up.
    fn drawn_back(&self, by: [i64; 2], render: &RenderOptions) -> Bitmap {
        let [_, page] = self.pages;
        let [_, picture] = &self.pictures;
        let [x, y] = by.map(|by| by as f64 / PARTS as f64);
        let (from, to) = (
            page.placed_from(self.scale, (0.0, 0.0)),
            page.placed_from(self.scale, (x, y)),
        );
        let mut moved: Page = page.clone();
        moved.move_crop_box(to.0 - from.0, to.1 - from.1);
        moved.render(&RenderOptions {
            // As many pixels as before, whichever way the size is rounded.
            region: Some(PixelRegion::new(0, 0, picture.width, picture.height)),
            ..render.clone()
        })
    }

    /// How far two pictures are apart as they lie: by how much their channels differ, all
    /// together, but for what is left out. No more is added up once it is `bound`.
    fn apart(&self, laid: &Laid, bound: u64) -> u64 {
        let mut apart = 0;
        for y in 0..laid.size().1 {
            if laid.is_same(y) {
                continue;
            }
            let by = |from: usize, count: usize| -> u64 {
                let pixels = laid.old.row(y).zip(laid.new.row(y));
                let by = pixels.skip(from).take(count).map(|(old, new)| {
                    let channels = old.into_iter().zip(new);
                    channels.map(|(a, b)| u64::from(a.abs_diff(b))).sum::<u64>()
                });
                by.sum()
            };
            apart += by(0, laid.width(y));
            for left_out in self.left_out(laid, y) {
                apart -= by(left_out.start, left_out.len());
            }
            if apart >= bound {
                break;
            }
        }
        apart
    }

    /// How much ink there is in each column of one of the pictures as they lie and in each of its
    /// rows: by how much the channels of the pixels there are short of white. What is left out
    /// has none.
    fn ink(&self, laid: &Laid, of: &Placed) -> [Vec<u64>; 2] {
        let mut across = vec![0; place(of.picture.width)];
        let down = (0..of.picture.height).map(|y| {
            let ink = |pixel: [u8; 3]| pixel.map(|c| u64::from(u8::MAX - c)).iter().sum::<u64>();
            let mut row: Vec<u64> = of.row(y).map(ink).take(across.len()).collect();
            for left_out in self.left_out(laid, y) {
                let end = left_out.end.min(row.len());
                row.get_mut(left_out.start..end).unwrap_or_default().fill(0);
            }
            for (column, ink) in across.iter_mut().zip(&row) {
                *column += ink;
            }
            row.iter().sum()
        });
        let down = down.collect();
        [across, down]
    }
}

/// How far to have a page further back that is said to be `left` further on than it lies. `last`
/// is how far it was had back the time before, and by how much less it was said to be further on
/// for it.
///
/// What is said of an edge is up to twice what is so, by where in a pixel it falls, and for a
/// page of them about a third more: once a page has been drawn again, how much more is known.
fn step(left: i64, last: Option<(i64, i64)>) -> i64 {
    match last {
        Some((back, less))
            if back * less > 0
                && 4 * back.abs() <= 5 * less.abs()
                && 2 * less.abs() <= 5 * back.abs() =>
        {
            left * back / less
        }
        _ => left * 3 / 4,
    }
}

/// The shifts of no more than `most` that have what is in `new` most alike to what is in `old`,
/// the ink of a picture's rows or columns, and none.
pub(super) fn nearest(old: &[u64], new: &[u64], most: u32) -> Vec<i64> {
    let side = old.len().max(new.len()).max(1);
    let most = place(most).min(side).min(MOST_STEPS / side / 4);
    let most = i64::try_from(most).unwrap_or(0);
    // Two numbers are apart by what they have together less twice what they have in common,
    // and what there is past the sides of a picture has nothing in common with anything.
    let common = |shift: i64| -> u64 {
        let from = |by: i64| usize::try_from(by).unwrap_or(0);
        let pairs = old
            .iter()
            .skip(from(-shift))
            .zip(new.iter().skip(from(shift)));
        pairs.map(|(old, new)| old.min(new)).sum()
    };
    let shifts: Vec<(u64, i64)> = (-most..=most).map(|shift| (common(shift), shift)).collect();
    // Those that have something in common, and more than the shifts on either side.
    let before = std::iter::once(None).chain(shifts.iter().map(Some));
    let after = shifts.iter().skip(1).map(Some).chain(std::iter::once(None));
    let peaks = shifts.iter().zip(before).zip(after);
    let peaks = peaks.filter(|((this, before), after)| {
        this.0 > 0
            && before.is_none_or(|before| before.0 < this.0)
            && after.is_none_or(|after| after.0 <= this.0)
    });
    let mut peaks: Vec<(u64, i64)> = peaks.map(|((this, _), _)| *this).collect();
    crate::sort::by_key(&mut peaks, |(common, shift)| {
        (Reverse(*common), shift.abs(), *shift)
    });
    let mut nearest: Vec<i64> = peaks
        .iter()
        .map(|(_, shift)| *shift)
        .take(NEAREST)
        .collect();
    if !nearest.contains(&0) {
        nearest.push(0);
    }
    nearest
}

/// By how much what is in the new picture is still further on than it lies, across and down, in
/// parts of a pixel: no more than one, and what most of the edges say that both pictures have.
///
/// A pixel on an edge that is `d` pixels further on is another by `-d` times the edge's slope,
/// which half the difference of the pixels on either side is about. This is the `d` that leaves
/// the least of the squares of what is not explained by it.
fn residue(laid: &Laid) -> [i64; 2] {
    let (width, height) = laid.size();
    let [mut xx, mut yy, mut xy, mut x_by, mut y_by] = [0i64; 5];
    for y in 1..height.saturating_sub(1) {
        let pixels = slopes(&laid.old, y).zip(slopes(&laid.new, y));
        for ((old, old_slope), (new, new_slope)) in pixels.take(place(width).saturating_sub(2)) {
            // An edge that only one of the two has says nothing.
            let both = |old: i64, new: i64| if old * new > 0 { old + new } else { 0 };
            let [x, y] = [
                both(old_slope[0], new_slope[0]),
                both(old_slope[1], new_slope[1]),
            ];
            let by = new - old;
            // Neither does one that is another by more than a pixel could make it.
            if 2 * by.abs() > x.abs() + y.abs() {
                continue;
            }
            xx += x * x;
            yy += y * y;
            xy += x * y;
            x_by += x * by;
            y_by += y * by;
        }
    }
    let [xx, yy, xy, x_by, y_by] = [xx, yy, xy, x_by, y_by].map(i128::from);
    // A little is added where edges run one way alone, along which nothing says how far.
    let little = (xx + yy) / 64;
    let (xx, yy) = (xx + little, yy + little);
    let determinant = xx * yy - xy * xy;
    if determinant <= 0 {
        return [0, 0];
    }
    // The slopes are those of two pictures over two pixels: four times one.
    let most = i128::from(PARTS);
    let parts = |sum: i128| {
        let by = -4 * most * sum / determinant;
        i64::try_from(by.clamp(-most, most)).unwrap_or(0)
    };
    [parts(yy * x_by - xy * y_by), parts(xx * y_by - xy * x_by)]
}

/// For each pixel of the row `y` from the second on, the sum of its channels, and by how much that
/// of the one to its right is more than that of the one to its left, and that of the one below it
/// than that of the one above it.
fn slopes<'p>(placed: &Placed<'p>, y: u32) -> impl Iterator<Item = (i64, [i64; 2])> + 'p {
    let sums = |y: u32| {
        let sum = |pixel: [u8; 3]| pixel.map(i64::from).iter().sum::<i64>();
        placed.row(y).map(sum)
    };
    let across = sums(y).zip(sums(y).skip(1)).zip(sums(y).skip(2));
    let down = sums(y - 1).skip(1).zip(sums(y + 1).skip(1));
    across
        .zip(down)
        .map(|(((left, on), right), (above, below))| (on, [right - left, below - above]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BitmapSpace, PixelFormat};

    /// A picture of `width` by `height` pixels, each as light as `light` says, in thousandths.
    fn picture((width, height): (u32, u32), light: impl Fn(u32, u32) -> i64) -> Bitmap {
        let mut data = Vec::new();
        for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
            data.extend([((light(x, y) * 255 + 500) / 1000) as u8; 3]);
        }
        Bitmap {
            width,
            height,
            format: PixelFormat::Rgb8,
            stride: 3 * width as usize,
            data,
            warnings: Vec::new(),
            premultiplied: false,
            stats: None,
            space: BitmapSpace::Srgb,
        }
    }

    /// How much of the pixel `at` is between `from` and `to`, all in thousandths of a pixel.
    fn covered(at: u32, from: i64, to: i64) -> i64 {
        let (start, end) = (1000 * i64::from(at), 1000 * i64::from(at) + 1000);
        (end.min(to) - start.max(from)).max(0)
    }

    /// Bars across a page and down it, so many thousandths of a pixel further to the right and
    /// down than where they are drawn.
    fn bars([right, down]: [i64; 2]) -> Bitmap {
        picture((60, 80), |x, y| {
            let upright = (0..5).map(|bar| 5_300 + 9_700 * bar + right);
            let upright = upright.map(|from| covered(x, from, from + 3_300));
            let level = (0..6).map(|bar| 6_100 + 11_300 * bar + down);
            let level = level.map(|from| covered(y, from, from + 4_350));
            1000 - upright.chain(level).max().unwrap_or(0)
        })
    }

    /// The shift that has all the ink in common is the first, whatever is on the one page alone.
    /// Where rows go over the side of a page of them, another can have more, a few rows further
    /// on among lines that are all alike: the one that is so is among the nearest. None is always
    /// among them too, and none is further than was asked for.
    #[test]
    fn the_ink_of_rows_says_how_far_they_are() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        // Lines of five rows and four between them, each with as much ink as it has letters.
        let row = |at: i64| match at.rem_euclid(9) {
            0..5 => 100 * (1 + (at.div_euclid(9) * 37).rem_euclid(90)).unsigned_abs(),
            _ => 0,
        };
        let margins = |at: i64| match (45..155).contains(&at) {
            true => row(at),
            false => 0,
        };
        for shift in [-40i64, -7, -1, 0, 1, 12, 33] {
            let mut two_of = |page: &dyn Fn(i64) -> u64| -> [Vec<u64>; 2] {
                let new = (0..200).map(|at| page(at - shift) + next() % 60);
                [(0..200).map(page).collect(), new.collect()]
            };
            let [old, new] = two_of(&margins);
            let found = nearest(&old, &new, 60);
            assert_eq!(found.first(), Some(&shift));
            let [old, new] = two_of(&row);
            let found = nearest(&old, &new, 60);
            assert!(found.contains(&shift), "{shift}: {found:?}");
            assert!(found.contains(&0) && found.len() <= NEAREST + 1);
            let found = nearest(&old, &new, 5);
            assert!(found.iter().all(|by| by.abs() <= 5), "{found:?}");
        }
        assert_eq!(nearest(&[], &[], 9), [0]);
        assert_eq!(nearest(&[3], &[], u32::MAX), [0]);
        // No more steps than may be, however long the sides are.
        let long = vec![1; 1 << 20];
        let most = (MOST_STEPS / long.len() / 4) as i64;
        let found = nearest(&long, &long, u32::MAX);
        assert!(found.iter().all(|by| by.abs() <= most), "{found:?}");
    }

    /// The edges of two pictures say which way the one is from the other and about how far, and
    /// having it back by [`step`] a few times has it there, on each axis by itself.
    #[test]
    fn edges_say_how_far_a_part_of_a_pixel_is() {
        let old = bars([0, 0]);
        for thousandths in [
            [100, 0],
            [0, -250],
            [480, 330],
            [-420, 60],
            [-30, -480],
            [0, 0],
        ] {
            let by = thousandths.map(|by: i64| by * PARTS / 1000);
            // What is left where the picture is drawn `at` parts of a pixel further back.
            let left_at = |at: [i64; 2]| {
                let back = at.map(|at| at * 1000 / PARTS);
                let new = bars([thousandths[0] - back[0], thousandths[1] - back[1]]);
                residue(&Laid::of([&old, &new], Shift::default()))
            };
            let mut at = [0, 0];
            let mut left = left_at(at);
            for (found, by) in left.into_iter().zip(by) {
                let is_about = found * by >= 0 && found.abs() <= 2 * by.abs() + 8;
                assert!(
                    is_about && 2 * found.abs() + 8 >= by.abs(),
                    "{found} for {by}"
                );
            }
            let mut last = [None; 2];
            for _ in 0..MOST_DRAWN {
                let [across, down] = [step(left[0], last[0]), step(left[1], last[1])];
                at = [at[0] + across, at[1] + down];
                let before = left;
                left = left_at(at);
                last = [
                    Some((across, before[0] - left[0])),
                    Some((down, before[1] - left[1])),
                ];
            }
            for (at, by) in at.into_iter().zip(by) {
                assert!((at - by).abs() <= NEAR, "{at} for {by} of {thousandths:?}");
            }
        }
        // Edges that run one way alone say nothing of the other.
        let line = |by: i64| picture((40, 40), |_, y| 1000 - covered(y, 9_400 + by, 14_700 + by));
        let (one, other) = (line(0), line(300));
        let [across, down] = residue(&Laid::of([&one, &other], Shift::default()));
        assert_eq!(across, 0);
        assert!((38..=154).contains(&down), "{down}");
    }
}
