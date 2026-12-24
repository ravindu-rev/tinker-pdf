//! What a redaction covers where that is not told by rectangles: the quadrilaterals that a
//! mark states (12.5.6.23), a link (12.5.6.5), and the words that a search found.

use tinker_pdf_cos::{Dict, DocumentEditor, Rect, Resolve};

use super::Redaction;
use crate::content_filter::{bounds_of, Bounds, EVERYWHERE};

/// The corners of a quadrilateral, in whatever order.
pub(super) type Corners = [(f64, f64); 4];

/// How far the rectangles that one is taken for stand out of it, in units of user space,
/// where there may be as many of them as that takes.
const HAIR: f64 = 0.25;

/// How many rectangles one is taken for at most.
const MOST_STEPS: usize = 32;

/// How many all those of a page are, where one each is not more.
pub(super) const MOST: usize = 4096;

impl Redaction {
    /// What `quads` cover, each four corners as [`crate::Annotation::redact`] has them: the
    /// text that a search found, say. A mark is painted over all of it where `mark` asks.
    ///
    /// One whose sides are level is a rectangle. One that is turned is several, a step each,
    /// that cover all of it and hardly more, so that of a line of a page that was scanned
    /// askew the lines above it and below it stay. One with a corner that is not finite is all
    /// there is, as an area whose sides are not has no end.
    #[must_use]
    pub fn over(quads: &[[f64; 8]], mark: bool) -> Vec<Redaction> {
        let corners = |quad: &[f64; 8]| {
            let [a, b, c, d, e, f, g, h] = *quad;
            [(a, b), (c, d), (e, f), (g, h)]
        };
        let steps = most_steps(quads.len());
        let areas = quads.iter().flat_map(|quad| in_steps(corners(quad), steps));
        areas.map(|area| over(area, mark)).collect()
    }
}

/// The redaction of what is in `area`.
pub(super) fn over([x0, y0, x1, y1]: Bounds, mark: bool) -> Redaction {
    let area = Rect { x0, y0, x1, y1 };
    Redaction { area, mark }
}

/// How many rectangles each of `quads` quadrilaterals is taken for at most.
pub(super) fn most_steps(quads: usize) -> usize {
    (MOST / quads.max(1)).clamp(1, MOST_STEPS)
}

/// The quadrilaterals of `/QuadPoints` in `annotation` that there are all numbers of, and
/// whether that is all it has.
pub(super) fn quads_of(editor: &DocumentEditor, annotation: &Dict) -> (Vec<Corners>, bool) {
    let points = Resolve::resolve_key(editor, annotation, editor.intern(b"QuadPoints"));
    let is_absent = points.is_null();
    let points = points.as_array().unwrap_or_default();
    let numbers = points
        .iter()
        .map_while(|point| Resolve::resolve(editor, point).as_number());
    let numbers: Vec<f64> = numbers.collect();
    let quads = numbers.chunks_exact(8).map(|quad| {
        let corner = |at: usize| (quad[at], quad[at + 1]);
        [corner(0), corner(2), corner(4), corner(6)]
    });
    let quads: Vec<Corners> = quads.collect();
    let is_whole = quads.len() * 8 == points.len() && (is_absent || !quads.is_empty());
    (quads, is_whole)
}

/// The boxes that cover all that lies between `corners`, in whatever order those go round it:
/// one where its sides are level, and as many steps otherwise, `most` at most, as have none
/// stand out by more than [`HAIR`].
pub(super) fn in_steps(corners: Corners, most: usize) -> Vec<Bounds> {
    let mut each = corners.iter();
    let is_somewhere = each.all(|(x, y)| x.is_finite() && y.is_finite());
    let Some([x0, y0, x1, y1]) = bounds_of(corners).filter(|_| is_somewhere) else {
        return vec![EVERYWHERE];
    };
    // How far the corner of the box that is farthest from any of them is from that.
    let away = |at: (f64, f64)| {
        let far = corners.map(|corner| (corner.0 - at.0).abs().max((corner.1 - at.1).abs()));
        far.into_iter().fold(f64::INFINITY, f64::min)
    };
    let far = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(away);
    let far = far.into_iter().fold(0.0, f64::max);
    let steps = (far / HAIR).ceil().clamp(1.0, most as f64);
    let is_measured = (x1 - x0).is_finite() && (y1 - y0).is_finite();
    if steps <= 1.0 || !is_measured {
        return vec![[x0, y0, x1, y1]];
    }
    // Along its longer side.
    let is_wide = x1 - x0 >= y1 - y0;
    let along = |(x, y): (f64, f64)| if is_wide { (x, y) } else { (y, x) };
    let (low, high) = if is_wide { (x0, x1) } else { (y0, y1) };
    let corners = corners.map(along);
    // Every line from one corner to another: the outline is among them, and none of the
    // others is outside that.
    let pairs = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];
    let lines = pairs.map(|(one, other)| {
        let (one, other) = (corners[one], corners[other]);
        if one.0 <= other.0 {
            (one, other)
        } else {
            (other, one)
        }
    });
    let count = steps as usize;
    let at = |step: usize| match step == count {
        true => high,
        false => low + (high - low) * (step as f64 / steps),
    };
    let boxes = (0..count).filter_map(|step| {
        let (from, to) = (at(step), at(step + 1));
        let of_the_step = lines.iter().flat_map(|(one, other)| {
            let is_in = one.0 <= to && other.0 >= from;
            let level = |at: f64| {
                let part = (at - one.0) / (other.0 - one.0);
                one.1 + (other.1 - one.1) * part.clamp(0.0, 1.0)
            };
            let ends = match one.0 < other.0 {
                true => [level(from.max(one.0)), level(to.min(other.0))],
                false => [one.1, other.1],
            };
            ends.into_iter().filter(move |_| is_in)
        });
        let across = of_the_step.fold(None, |across: Option<(f64, f64)>, at| {
            let (low, high) = across.unwrap_or((at, at));
            Some((low.min(at), high.max(at)))
        });
        let (low, high) = across?;
        Some(match is_wide {
            true => [from, low, to, high],
            false => [low, from, high, to],
        })
    });
    boxes.collect()
}

/// `regions` as no more than [`MOST`], those that follow one another as one where there are
/// more, which covers what stands between them too.
pub(super) fn joined(regions: Vec<(Bounds, bool)>) -> Vec<(Bounds, bool)> {
    let together = regions.len().div_ceil(MOST).max(1);
    let groups = regions.chunks(together).filter_map(|group| {
        let corners = |([x0, y0, x1, y1], _): &(Bounds, bool)| [(*x0, *y0), (*x1, *y1)];
        let whole = bounds_of(group.iter().flat_map(corners))?;
        Some((whole, group.iter().any(|(_, is_marked)| *is_marked)))
    });
    groups.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_1_SQRT_2;

    /// Whether `at` is between the corners `quad` has, in the order that goes round it.
    fn is_between(at: (f64, f64), quad: &Corners) -> bool {
        let sides = (0..4).map(|side| {
            let (from, to) = (quad[side], quad[(side + 1) % 4]);
            (to.0 - from.0) * (at.1 - from.1) - (to.1 - from.1) * (at.0 - from.0)
        });
        let sides: Vec<f64> = sides.collect();
        sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
    }

    fn has(boxes: &[Bounds], (x, y): (f64, f64)) -> bool {
        let mut boxes = boxes.iter();
        boxes.any(|[x0, y0, x1, y1]| (*x0..=*x1).contains(&x) && (*y0..=*y1).contains(&y))
    }

    /// The corners of what is `width` by `height` and turned by the angle whose cosine and
    /// sine are `turn`, from `from` on.
    fn turned(from: (f64, f64), (width, height): (f64, f64), turn: (f64, f64)) -> Corners {
        [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)].map(|(x, y)| {
            let (cos, sin) = turn;
            (from.0 + x * cos - y * sin, from.1 + x * sin + y * cos)
        })
    }

    /// A quadrilateral with level sides is its box, in whatever order its corners stand, and
    /// one that is turned by no more than a rounding is too.
    #[test]
    fn a_level_one_is_one_rectangle() {
        let level = [10.0, 20.0, 90.0, 32.0];
        let [x0, y0, x1, y1] = level;
        let corners = [(x0, y1), (x1, y1), (x0, y0), (x1, y0)];
        for order in [[0, 1, 2, 3], [2, 3, 1, 0], [3, 0, 2, 1]] {
            let corners = order.map(|at: usize| corners[at]);
            assert_eq!(in_steps(corners, 32), [level], "{order:?}");
        }
        let nearly = turned((10.0, 20.0), (80.0, 12.0), (1.0, 0.002));
        assert_eq!(in_steps(nearly, 32).len(), 1);
        let mut nowhere = corners;
        nowhere[2].1 = f64::NAN;
        assert_eq!(in_steps(nowhere, 32), [EVERYWHERE]);
        let far = [(0.0, 0.0), (f64::MAX, 9.0), (f64::MIN, 0.0), (0.0, 9.0)];
        assert_eq!(in_steps(far, 32), [[f64::MIN, 0.0, f64::MAX, 9.0]]);
    }

    /// The steps of one that is turned cover all of it, whichever way it goes and in whatever
    /// order its corners stand, and reach no further beyond it than they are said to.
    #[test]
    fn the_steps_of_a_turned_one_cover_it_and_little_more() {
        // The cosines and sines of 2 degrees, 45, 93 and 170.
        let turns = [
            (0.999_390_827, 0.034_899_497),
            (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
            (-0.052_335_956, 0.998_629_535),
            (-0.984_807_753, 0.173_648_178),
        ];
        for (turn, reach) in turns.into_iter().zip([0.5, 9.0, 0.7, 2.0]) {
            let quad = turned((300.0, 300.0), (400.0, 12.0), turn);
            for order in [[0, 1, 2, 3], [3, 2, 0, 1], [0, 2, 1, 3]] {
                let steps = in_steps(order.map(|at: usize| quad[at]), MOST_STEPS);
                assert!(steps.len() <= MOST_STEPS && steps.len() > 8, "{turn:?}");
                // A grid of places all over what it is in.
                for (x, y) in (0..200).flat_map(|x| (0..200).map(move |y| (x, y))) {
                    let at = (f64::from(x) * 4.0 - 100.0, f64::from(y) * 4.0 - 100.0);
                    if is_between(at, &quad) {
                        assert!(has(&steps, at), "{turn:?}: {at:?} is not covered");
                    }
                }
                let beside = |side: f64| {
                    // Beside the middle of it, by so much more than half its height.
                    let (cos, sin) = turn;
                    let (x, y) = (200.0, 6.0 + side * (6.0 + reach));
                    (300.0 + x * cos - y * sin, 300.0 + x * sin + y * cos)
                };
                for at in [beside(1.0), beside(-1.0)] {
                    assert!(!has(&steps, at), "{turn:?}: {at:?} is covered");
                }
            }
        }
    }

    /// Corners that cross over are what lies between them all, and a triangle is one.
    #[test]
    fn what_is_no_rectangle_is_covered_too() {
        let triangle = [(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (40.0, 40.0)];
        let steps = in_steps(triangle, 32);
        assert!(steps.len() > 8);
        for at in [(1.0, 0.5), (20.0, 19.0), (39.0, 1.0), (39.0, 38.0)] {
            assert!(has(&steps, at), "{at:?}");
        }
        assert!(!has(&steps, (4.0, 30.0)));
    }

    /// However many there are, no more rectangles are made of them than are gone through for
    /// every glyph, and each stands in one of those.
    #[test]
    fn as_many_as_there_are_come_to_no_more_than_are_looked_at() {
        assert_eq!(
            (most_steps(1), most_steps(1000), most_steps(9000)),
            (32, 4, 1)
        );
        let regions = |count: u32| -> Vec<(Bounds, bool)> {
            let at = |at: u32| [f64::from(at), 0.0, f64::from(at) + 1.0, 2.0];
            (0..count).map(|one| (at(one), one == 7)).collect()
        };
        assert_eq!(joined(regions(100)), regions(100));
        let many = joined(regions(10_000));
        assert!(many.len() <= MOST);
        assert_eq!(many[0], ([0.0, 0.0, 3.0, 2.0], false));
        assert!(many[2].1, "one of them was marked");
        for (area, _) in regions(10_000) {
            let boxes: Vec<Bounds> = many.iter().map(|(area, _)| *area).collect();
            assert!(has(&boxes, (area[0], 1.0)) && has(&boxes, (area[2], 1.0)));
        }
    }

    /// Four corners that a program read out of a document, as the redaction of all of them.
    #[test]
    fn quads_are_redacted_where_they_are() {
        let level = [10.0, 32.0, 90.0, 32.0, 10.0, 20.0, 90.0, 20.0];
        let one = Redaction::over(&[level], true);
        let [Redaction { area, mark: true }] = one[..] else {
            panic!("{one:?}");
        };
        assert_eq!(
            [area.x0, area.y0, area.x1, area.y1],
            [10.0, 20.0, 90.0, 32.0]
        );
        let askew = [10.0, 32.0, 90.0, 42.0, 10.0, 20.0, 90.0, 30.0];
        let both = Redaction::over(&[level, askew], false);
        assert!(both.len() > 8 && both.iter().all(|one| !one.mark));
        assert!(Redaction::over(&[], true).is_empty());
    }
}
