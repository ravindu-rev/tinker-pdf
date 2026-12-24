//! The two questions detection asks of a page's rectangles, each answered for
//! all of its askers in one sweep.
//!
//! *What is over this point?* ([`last_holding`]) and *what stands next to this
//! side?* ([`nearest`]). A page may draw thousands of rectangles and have
//! as many askers, so neither compares every pair: both sort what they are given
//! along one axis, go along it once, and keep what they have passed in a tree over
//! the other axis. Each costs `n log² n` at the most, whatever the page draws.
//!
//! Every number is one that was given: they are compared, never added to, so an
//! answer is the same on every target.

use std::collections::BTreeSet;

/// A rectangle, `(x0, y0, x1, y1)`, ordered.
pub(super) type Rect = (f64, f64, f64, f64);

/// The places the ends of a set of spans make on a line: each end is one, and so is
/// the open stretch between two of them that follow each other.
struct Places {
    ends: Vec<f64>,
}

impl Places {
    fn of(mut ends: Vec<f64>) -> Places {
        ends.retain(|v| v.is_finite());
        crate::sort::by(&mut ends, f64::total_cmp);
        // 0 and −0 are one place, though they sort as two.
        ends.dedup_by(|a, b| *a == *b);
        Places { ends }
    }

    /// How many places there are.
    fn len(&self) -> usize {
        (self.ends.len() * 2).saturating_sub(1)
    }

    /// The first place that is not before `at`.
    fn from(&self, at: f64) -> usize {
        let next = self.ends.partition_point(|end| *end < at);
        if self.ends.get(next).is_some_and(|end| *end == at) {
            next * 2
        } else {
            // In the stretch before that end; before the first end there is none.
            (next * 2).saturating_sub(1)
        }
    }

    /// The last place that is not after `at`, or `None` where `at` is before them
    /// all.
    fn to(&self, at: f64) -> Option<usize> {
        let next = self.ends.partition_point(|end| *end <= at);
        let last = next.checked_sub(1)?;
        if self.ends.get(last).is_some_and(|end| *end == at) {
            Some(last * 2)
        } else {
            Some((last * 2 + 1).min(self.len().saturating_sub(1)))
        }
    }

    /// The places from `lo` to `hi`, or `None` where the two hold none.
    fn span(&self, lo: f64, hi: f64) -> Option<(usize, usize)> {
        if self.ends.is_empty() || self.ends.last().is_some_and(|end| *end < lo) {
            return None;
        }
        let (from, to) = (self.from(lo), self.to(hi)?);
        (from <= to).then_some((from, to))
    }
}

/// The nodes of a tree of `leaves` leaves that hold the leaves `from..=to` between
/// them, each once: a node's children are `2n` and `2n + 1`, and leaf `i` is node
/// `leaves + i`.
fn holding(leaves: usize, from: usize, to: usize, mut each: impl FnMut(usize)) {
    let (mut l, mut r) = (leaves + from, leaves + to + 1);
    while l < r {
        if l % 2 == 1 {
            each(l);
            l += 1;
        }
        if r % 2 == 1 {
            r -= 1;
            each(r);
        }
        l /= 2;
        r /= 2;
    }
}

/// For each query `(x, y, before)`, the last of the first `before` rectangles that
/// holds the point, its edges among it: of rectangles in the order they are
/// painted, the one on top there.
pub(super) fn last_holding(rects: &[Rect], queries: &[(f64, f64, usize)]) -> Vec<Option<usize>> {
    /// What happens at one `x`, in this order: a rectangle begins, is asked for,
    /// and ends.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Step {
        Begin(usize),
        Ask(usize),
        End(usize),
    }

    let mut answers = vec![None; queries.len()];
    if rects.is_empty() || queries.is_empty() {
        return answers;
    }
    let places = Places::of(rects.iter().flat_map(|r| [r.1, r.3]).collect());
    let leaves = places.len();
    let mut nodes: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); leaves * 2];
    let mut steps: Vec<(f64, Step)> = Vec::with_capacity(rects.len() * 2 + queries.len());
    for (at, rect) in rects.iter().enumerate() {
        if [rect.0, rect.1, rect.2, rect.3]
            .iter()
            .all(|v| v.is_finite())
            && rect.0 <= rect.2
            && rect.1 <= rect.3
        {
            steps.push((rect.0, Step::Begin(at)));
            steps.push((rect.2, Step::End(at)));
        }
    }
    for (at, query) in queries.iter().enumerate() {
        if query.0.is_finite() && query.1.is_finite() {
            steps.push((query.0, Step::Ask(at)));
        }
    }
    // What begins at an `x` is there for what is asked at it, and what ends at it
    // still is.
    let rank = |step: &Step| match step {
        Step::Begin(at) => (0, *at),
        Step::Ask(at) => (1, *at),
        Step::End(at) => (2, *at),
    };
    crate::sort::by(&mut steps, |a, b| {
        let along = a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal);
        along.then_with(|| rank(&a.1).cmp(&rank(&b.1)))
    });
    for (_, step) in steps {
        match step {
            Step::Begin(at) | Step::End(at) => {
                let Some(span) = rects.get(at).and_then(|r| places.span(r.1, r.3)) else {
                    continue;
                };
                let begins = matches!(step, Step::Begin(_));
                holding(leaves, span.0, span.1, |node| {
                    if let Some(set) = nodes.get_mut(node) {
                        if begins {
                            set.insert(at);
                        } else {
                            set.remove(&at);
                        }
                    }
                });
            }
            Step::Ask(at) => {
                let Some(&(_, y, before)) = queries.get(at) else {
                    continue;
                };
                let Some((place, _)) = places.span(y, y) else {
                    continue;
                };
                let mut node = leaves + place;
                let mut last = None;
                while node > 0 {
                    let here = nodes.get(node);
                    last = last.max(here.and_then(|set| set.range(..before).next_back().copied()));
                    node /= 2;
                }
                if let Some(answer) = answers.get_mut(at) {
                    *answer = last;
                }
            }
        }
    }
    answers
}

/// A thing that may stand before an asker: where it ends along the way that is
/// looked, and the span it takes across it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Thing {
    /// Its last edge along the way.
    end: f64,
    /// Its edges across the way.
    across: (f64, f64),
}

/// An asker: where it begins along the way, and the span across it that it looks
/// back over.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asker {
    /// Where it looks back from.
    at: f64,
    /// The span it looks over, a point where both are one.
    across: (f64, f64),
}

/// For each asker, the thing nearest before it: of those that end at or before where
/// it begins and whose spans meet in more than an edge, the one that ends last, and
/// of several that end there the last given.
fn nearest_before(things: &[Thing], askers: &[Asker]) -> Vec<Option<usize>> {
    let mut answers = vec![None; askers.len()];
    let places = Places::of(
        things
            .iter()
            .flat_map(|t| [t.across.0, t.across.1])
            .collect(),
    );
    let leaves = places.len();
    if leaves == 0 || askers.is_empty() {
        return answers;
    }
    let finite = |v: &(f64, f64)| v.0.is_finite() && v.1.is_finite();
    let mut order: Vec<usize> = (0..things.len())
        .filter(|at| {
            things
                .get(*at)
                .is_some_and(|t| t.end.is_finite() && finite(&t.across))
        })
        .collect();
    let end = |at: usize| things.get(at).map_or(0.0, |t| t.end);
    crate::sort::by(&mut order, |a, b| {
        let along = end(*a).partial_cmp(&end(*b));
        along.unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(b))
    });
    let mut asking: Vec<usize> = (0..askers.len())
        .filter(|at| {
            askers
                .get(*at)
                .is_some_and(|a| a.at.is_finite() && finite(&a.across))
        })
        .collect();
    let begin = |at: usize| askers.get(at).map_or(0.0, |a| a.at);
    crate::sort::by(&mut asking, |a, b| {
        let along = begin(*a).partial_cmp(&begin(*b));
        along.unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(b))
    });

    // The rank, counted from 1, of the last thing passed that covers a node whole,
    // and of the last that touches any of it.
    let mut whole = vec![0usize; leaves * 2];
    let mut any = vec![0usize; leaves * 2];
    let mut passed = 0usize;
    for at in asking {
        let Some(asker) = askers.get(at) else {
            continue;
        };
        while let Some(thing) = order.get(passed).and_then(|t| things.get(*t)) {
            if thing.end > asker.at {
                break;
            }
            passed += 1;
            let Some((from, to)) = inner(&places, thing.across) else {
                continue;
            };
            holding(leaves, from, to, |node| {
                for ranks in [&mut whole, &mut any] {
                    if let Some(rank) = ranks.get_mut(node) {
                        *rank = passed;
                    }
                }
            });
            for leaf in [from, to] {
                let mut node = (leaves + leaf) / 2;
                while node > 0 {
                    if let Some(rank) = any.get_mut(node) {
                        *rank = passed;
                    }
                    node /= 2;
                }
            }
        }
        let Some((from, to)) = inner(&places, asker.across) else {
            continue;
        };
        let mut last = 0;
        holding(leaves, from, to, |node| {
            last = last.max(any.get(node).copied().unwrap_or(0));
        });
        for leaf in [from, to] {
            let mut node = (leaves + leaf) / 2;
            while node > 0 {
                last = last.max(whole.get(node).copied().unwrap_or(0));
                node /= 2;
            }
        }
        if let Some(answer) = answers.get_mut(at) {
            *answer = last.checked_sub(1).and_then(|r| order.get(r)).copied();
        }
    }
    answers
}

/// Which way an asker looks from a rectangle in the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    /// To what is read before it on its line.
    Before,
    /// To what is read after it on its line.
    After,
    /// To what is over it.
    Over,
    /// To what is under it.
    Under,
}

impl Way {
    /// A rectangle as a thing that is looked at this way.
    fn thing(self, r: Rect) -> Thing {
        match self {
            Way::Before => Thing {
                end: r.2,
                across: (r.1, r.3),
            },
            Way::After => Thing {
                end: -r.0,
                across: (r.1, r.3),
            },
            Way::Over => Thing {
                end: -r.1,
                across: (r.0, r.2),
            },
            Way::Under => Thing {
                end: r.3,
                across: (r.0, r.2),
            },
        }
    }

    /// A rectangle as one that looks this way, from `into` within its edge.
    fn asker(self, r: Rect, into: f64) -> Asker {
        match self {
            Way::Before => Asker {
                at: r.0 + into,
                across: (r.1, r.3),
            },
            Way::After => Asker {
                at: into - r.2,
                across: (r.1, r.3),
            },
            Way::Over => Asker {
                at: into - r.3,
                across: (r.0, r.2),
            },
            Way::Under => Asker {
                at: r.1 + into,
                across: (r.0, r.2),
            },
        }
    }

    /// How far `to` is from `from` this way: less than nothing where they overlap.
    pub fn gap(self, from: Rect, to: Rect) -> f64 {
        match self {
            Way::Before => from.0 - to.2,
            Way::After => to.0 - from.2,
            Way::Over => to.1 - from.3,
            Way::Under => from.1 - to.3,
        }
    }
}

/// For each of `askers`, the nearest of `things` that way: of those that lie past its
/// edge, or no more than `into` within it, and beside it in more than an edge.
pub(super) fn nearest(way: Way, things: &[Rect], askers: &[Rect], into: f64) -> Vec<Option<usize>> {
    let things: Vec<Thing> = things.iter().map(|r| way.thing(*r)).collect();
    let askers: Vec<Asker> = askers.iter().map(|r| way.asker(*r, into)).collect();
    nearest_before(&things, &askers)
}

/// The places strictly inside a span, so that two which only touch do not meet, and
/// a span that is a point is that point.
fn inner(places: &Places, across: (f64, f64)) -> Option<(usize, usize)> {
    let (mut from, mut to) = places.span(across.0, across.1)?;
    if across.0 < across.1 {
        // An end is a place of an even number; the stretch after it is inside.
        if places.ends.get(from / 2).is_some_and(|e| *e == across.0) && from % 2 == 0 {
            from += 1;
        }
        if places.ends.get(to / 2).is_some_and(|e| *e == across.1) && to % 2 == 0 {
            to = to.checked_sub(1)?;
        }
    }
    (from <= to && to < places.len()).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sequence of numbers that has no pattern a sweep could be right by, the
    /// same on every run.
    struct Numbers(u32);

    impl Numbers {
        fn below(&mut self, n: u32) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            f64::from(self.0 % n)
        }
    }

    #[test]
    fn the_last_rectangle_over_a_point_is_the_one_a_search_of_all_finds() {
        let mut n = Numbers(0x9E37_79B9);
        for round in 0..40 {
            // Small numbers, so that edges and points fall on each other often.
            let size = 6 + round;
            let rects: Vec<Rect> = (0..30)
                .map(|_| {
                    let (x, y) = (n.below(size), n.below(size));
                    (x, y, x + n.below(size), y + n.below(size))
                })
                .collect();
            let queries: Vec<(f64, f64, usize)> = (0..60)
                .map(|_| {
                    let half = |v: f64| v / 2.0;
                    let (x, y) = (half(n.below(4 * size)), half(n.below(4 * size)));
                    (x, y, n.below(32) as usize)
                })
                .collect();
            let expected: Vec<Option<usize>> = queries
                .iter()
                .map(|(x, y, before)| {
                    (0..rects.len().min(*before)).rev().find(|at| {
                        let r = rects[*at];
                        r.0 <= *x && *x <= r.2 && r.1 <= *y && *y <= r.3
                    })
                })
                .collect();
            assert_eq!(last_holding(&rects, &queries), expected);
        }
        assert_eq!(last_holding(&[], &[(0.0, 0.0, 1)]), [None]);
        let line = [(0.0, 5.0, 9.0, 5.0)];
        assert_eq!(last_holding(&line, &[(3.0, 5.0, 1)]), [Some(0)]);
    }

    #[test]
    fn the_nearest_thing_before_a_side_is_the_one_a_search_of_all_finds() {
        let mut n = Numbers(0x1234_5678);
        for round in 0..40 {
            let size = 6 + round;
            let things: Vec<Thing> = (0..25)
                .map(|_| {
                    let lo = n.below(size);
                    Thing {
                        end: n.below(size),
                        across: (lo, lo + 1.0 + n.below(4)),
                    }
                })
                .collect();
            let askers: Vec<Asker> = (0..50)
                .map(|_| {
                    let lo = n.below(4 * size) / 2.0;
                    Asker {
                        at: n.below(size),
                        across: (lo, lo + n.below(3) / 2.0),
                    }
                })
                .collect();
            let expected: Vec<Option<usize>> = askers
                .iter()
                .map(|asker| {
                    let (lo, hi) = asker.across;
                    (0..things.len())
                        .filter(|at| {
                            let t = things[*at];
                            let meets = if lo == hi {
                                t.across.0 < lo && lo < t.across.1
                            } else {
                                t.across.0 < hi && lo < t.across.1
                            };
                            t.end <= asker.at && meets
                        })
                        .max_by(|a, b| things[*a].end.total_cmp(&things[*b].end).then(a.cmp(b)))
                })
                .collect();
            assert_eq!(nearest_before(&things, &askers), expected);
        }
        let asker = Asker {
            at: 1.0,
            across: (0.0, 1.0),
        };
        assert_eq!(nearest_before(&[], &[asker]), [None]);
    }
}
