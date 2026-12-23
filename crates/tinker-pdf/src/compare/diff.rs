//! The fewest words deleted and inserted between two sequences of words.
//!
//! A word here is a number, the same for two words exactly where a comparison
//! holds them equal ([`super::read`]). [`align`] answers with the stretches
//! the two sequences share ([`Run`]), in order; what lies between two of them
//! is what was deleted from the one and inserted in the other.
//!
//! # The search
//!
//! The greedy search of Myers' *An O(ND) Difference Algorithm and Its
//! Variations*: for each number of edits in turn, how far along each diagonal
//! of the grid of the two sequences that many reach, until the far corner is
//! reached. The first path there is one of the fewest edits. It is looked for
//! through at most [`MAX_EDITS_SEARCHED`] edits, so the reaches kept to walk
//! the path back are at most half that number squared, whatever the texts.
//!
//! # Past the most it searches
//!
//! Two texts further apart than that are first cut at their **anchors**: the
//! stretches of [`ANCHOR_WORDS`] words that stand once in each, of which the
//! longest chain that keeps both texts' order is held equal. What lies between
//! two anchors is searched by itself. A stretch that is still further apart —
//! two texts that have nothing to do with each other are one such stretch —
//! is **cut** where the search had come furthest, the path to there kept, and
//! the search begun again from there: every cut is counted
//! ([`Aligned::cuts`]), since the edits are then edits between the two texts
//! still, and may be more than the fewest.
//!
//! Each search either ends the stretch or goes through its limit of edits and
//! at least that many words, and compares no two words twice, so the steps
//! taken are at most a small multiple of [`MAX_EDITS_SEARCHED`] for each word
//! ([`Aligned::steps`]).
//!
//! # Which of the fewest
//!
//! Where a word is said twice, several ways of the fewest edits are one text:
//! `very` inserted before `very` or after it. [`settle`] chooses. Two changes
//! that can be one are one; and a deletion or an insertion that can stand in
//! several places stands where its two ends are the best places to cut a text
//! ([`Edge`]), and among equals at the last.

use std::ops::Range;

use super::{ANCHOR_WORDS, MAX_EDITS_SEARCHED};

/// A stretch both sequences hold: `len` words from `old` in the one and from
/// `new` in the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub(super) old: usize,
    pub(super) new: usize,
    pub(super) len: usize,
}

/// What [`align`] found.
#[derive(Debug, Default)]
pub(super) struct Aligned {
    /// The stretches shared, in both sequences' order, none empty and no two
    /// meeting in both.
    pub(super) runs: Vec<Run>,
    /// How many times a stretch was cut where the search had come furthest.
    pub(super) cuts: usize,
    /// The steps the search took: each reach found and each two words
    /// compared.
    pub(super) steps: u64,
}

impl Aligned {
    /// Adds a stretch shared, as part of the last where it goes on from it.
    fn push(&mut self, run: Run) {
        if run.len == 0 {
            return;
        }
        match self.runs.last_mut() {
            Some(last) if last.old + last.len == run.old && last.new + last.len == run.new => {
                last.len += run.len;
            }
            _ => self.runs.push(run),
        }
    }
}

/// The stretches `old` and `new` share, the way they are read ([`settle`]);
/// `cuts` counts the times a stretch was cut ([`Aligned::cuts`]).
pub(super) fn shared(old: Side<'_>, new: Side<'_>, cuts: &mut usize) -> Vec<Run> {
    let aligned = align(old.words, new.words);
    *cuts += aligned.cuts;
    settle(aligned.runs, old, new)
}

/// What lies between the stretches `runs` that the words `old` and `new`
/// share, as the words of each.
pub(super) fn gaps(
    runs: &[Run],
    old: &Range<usize>,
    new: &Range<usize>,
) -> Vec<(Range<usize>, Range<usize>)> {
    let mut out = Vec::with_capacity(runs.len() + 1);
    let (mut a, mut b) = (old.start, new.start);
    let end = Run {
        old: old.end,
        new: new.end,
        len: 0,
    };
    for run in runs.iter().chain([&end]) {
        if a < run.old || b < run.new {
            out.push((a..run.old, b..run.new));
        }
        (a, b) = (run.old + run.len, run.new + run.len);
    }
    out
}

/// The stretches `old` and `new` share.
pub(super) fn align(old: &[u32], new: &[u32]) -> Aligned {
    align_within(old, new, MAX_EDITS_SEARCHED)
}

/// [`align`], searching through at most `limit` edits at once.
fn align_within(old: &[u32], new: &[u32], limit: usize) -> Aligned {
    let mut out = Aligned::default();
    let mut reaches = Vec::new();
    if let Some(path) = search(old, new, limit, &mut reaches, &mut out.steps).whole() {
        path.into_iter().for_each(|run| out.push(run));
        return out;
    }
    let mut at = (0usize, 0usize);
    for anchor in anchors(old, new) {
        between(
            (old, at.0..anchor.old),
            (new, at.1..anchor.new),
            limit,
            &mut reaches,
            &mut out,
        );
        out.push(anchor);
        at = (anchor.old + anchor.len, anchor.new + anchor.len);
    }
    between(
        (old, at.0..old.len()),
        (new, at.1..new.len()),
        limit,
        &mut reaches,
        &mut out,
    );
    out
}

/// The stretches the two parts share, each part by its sequence and where it
/// is in it: searched, and cut and searched on from there as often as the
/// limit is met.
fn between(
    (old, olds): (&[u32], Range<usize>),
    (new, news): (&[u32], Range<usize>),
    limit: usize,
    reaches: &mut Vec<u32>,
    out: &mut Aligned,
) {
    let (mut a, mut b) = (olds.start, news.start);
    loop {
        let rest = (
            old.get(a..olds.end).unwrap_or_default(),
            new.get(b..news.end).unwrap_or_default(),
        );
        let found = search(rest.0, rest.1, limit, reaches, &mut out.steps);
        for run in found.path {
            out.push(Run {
                old: a + run.old,
                new: b + run.new,
                len: run.len,
            });
        }
        if found.ended {
            return;
        }
        out.cuts += 1;
        a += found.reached.0;
        b += found.reached.1;
    }
}

/// A search's answer.
struct Found {
    /// The stretches shared on the way to `reached`.
    path: Vec<Run>,
    /// How far into the two the path goes.
    reached: (usize, usize),
    /// Whether that is the end of both.
    ended: bool,
}

impl Found {
    /// The path, where it goes to the end of both.
    fn whole(self) -> Option<Vec<Run>> {
        self.ended.then_some(self.path)
    }
}

/// A reach no path of so many edits has: its diagonal leaves the grid first.
const NONE: u32 = u32::MAX;

/// The path of the fewest edits through `old` and `new` where that is at most
/// `limit`, and otherwise the one that gets furthest with `limit` of them.
///
/// `reaches` is room for the search, filled anew: for each number of edits
/// `d`, how far into `old` that many reach on each of the `d + 1` diagonals
/// they can end on, the lowest first — diagonal `k` holding the pairs whose
/// place in `old` is `k` past their place in `new`.
fn search(
    old: &[u32],
    new: &[u32],
    limit: usize,
    reaches: &mut Vec<u32>,
    steps: &mut u64,
) -> Found {
    reaches.clear();
    let (n, m) = (old.len(), new.len());
    // The furthest so far, by how many words of the two are behind it, and
    // the edits and the diagonal it was reached with.
    let mut furthest = (0usize, 0usize, 0usize);
    for d in 0..=limit {
        let before = row(d).wrapping_sub(d);
        for i in 0..=d {
            *steps += 1;
            let Some(mut x) = start(reaches, before, d, i, n, m) else {
                reaches.push(NONE);
                continue;
            };
            // Diagonal k = 2i - d, so the place in `new` is x - k.
            let mut y = x + d - 2 * i;
            while let (Some(a), Some(b)) = (old.get(x), new.get(y)) {
                *steps += 1;
                if a != b {
                    break;
                }
                x += 1;
                y += 1;
            }
            reaches.push(u32::try_from(x).unwrap_or(NONE));
            if x == n && y == m {
                return Found {
                    path: path(reaches, d, i, n, m),
                    reached: (n, m),
                    ended: true,
                };
            }
            if x + y > furthest.0 {
                furthest = (x + y, d, i);
            }
        }
    }
    // A path of the fewest edits, more than the limit, goes at least as many
    // words in with that many of them, so at least so many are behind the
    // furthest.
    let (_, d, i) = furthest;
    let x = usize::try_from(reaches.get(row(d) + i).copied().unwrap_or(0)).unwrap_or(0);
    let y = (x + d).saturating_sub(2 * i);
    Found {
        path: path(reaches, d, i, n, m),
        reached: (x, y),
        ended: false,
    }
}

/// Where the reaches of `d` edits begin: after the `1 + 2 + … + d` of fewer.
fn row(d: usize) -> usize {
    d * (d + 1) / 2
}

/// How far into `old` the `i`th path of `d` edits begins its last stretch of
/// shared words: after an insertion from the diagonal above, or a deletion
/// from the one below, whichever is further, among those inside the grid.
/// `before` is where the reaches of one edit fewer begin.
fn start(reaches: &[u32], before: usize, d: usize, i: usize, n: usize, m: usize) -> Option<usize> {
    if d == 0 {
        return Some(0);
    }
    let reach = |i: usize| {
        let x = *reaches.get(before + i)?;
        (x != NONE).then(|| usize::try_from(x).ok()).flatten()
    };
    let down = (i < d)
        .then(|| reach(i))
        .flatten()
        // From diagonal k + 1, the same place in `old` and one more of `new`.
        .filter(|x| x + d - 2 * i <= m);
    let right = i
        .checked_sub(1)
        .and_then(reach)
        .map(|x| x + 1)
        .filter(|x| *x <= n);
    down.max(right)
}

/// The stretches shared on the `i`th path of `d` edits, walked back through
/// the reaches and put in order.
fn path(reaches: &[u32], mut d: usize, mut i: usize, n: usize, m: usize) -> Vec<Run> {
    let mut out = Vec::new();
    loop {
        let end = reaches
            .get(row(d) + i)
            .and_then(|x| usize::try_from(*x).ok())
            .unwrap_or(0);
        let before = row(d).wrapping_sub(d);
        let Some(begin) = start(reaches, before, d, i, n, m) else {
            break;
        };
        if end > begin {
            out.push(Run {
                old: begin,
                new: (begin + d).saturating_sub(2 * i),
                len: end - begin,
            });
        }
        if d == 0 {
            break;
        }
        // The one of the two [`start`] took: the insertion, unless the
        // deletion goes further.
        let inserted = (i < d)
            .then(|| reaches.get(before + i))
            .flatten()
            .and_then(|x| usize::try_from(*x).ok())
            == Some(begin);
        if !inserted {
            i -= 1;
        }
        d -= 1;
    }
    out.reverse();
    out
}

/// The anchors of two texts: the longest chain, in both texts' order, of the
/// stretches of [`ANCHOR_WORDS`] words that stand once in each.
fn anchors(old: &[u32], new: &[u32]) -> Vec<Run> {
    let (olds, news) = (once(old), once(new));
    // The two lists are in the order of their stretches' sums, so one walk
    // of both meets every sum they share.
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while let (Some(&(a, x)), Some(&(b, y))) = (olds.get(i), news.get(j)) {
        match a.cmp(&b) {
            core::cmp::Ordering::Less => i += 1,
            core::cmp::Ordering::Greater => j += 1,
            core::cmp::Ordering::Equal => {
                // One sum is one stretch but for a collision, which is no
                // anchor.
                if stretch(old, x).is_some_and(|words| Some(words) == stretch(new, y)) {
                    pairs.push((x, y));
                }
                i += 1;
                j += 1;
            }
        }
    }
    crate::sort::ascending(&mut pairs);
    let mut out: Vec<Run> = Vec::new();
    for (x, y) in longest_chain(&pairs) {
        let (Ok(mut old), Ok(mut new)) = (usize::try_from(x), usize::try_from(y)) else {
            continue;
        };
        let mut len = ANCHOR_WORDS;
        if let Some(last) = out.last_mut() {
            let (old_end, new_end) = (last.old + last.len, last.new + last.len);
            if last.old + new == last.new + old && old <= old_end {
                // The same diagonal, and meeting: one longer stretch.
                last.len = old + ANCHOR_WORDS - last.old;
                continue;
            }
            // Where two overlap on different diagonals the later gives way.
            let over = old_end.saturating_sub(old).max(new_end.saturating_sub(new));
            if over >= ANCHOR_WORDS {
                continue;
            }
            old += over;
            new += over;
            len -= over;
        }
        out.push(Run { old, new, len });
    }
    out
}

/// The stretch of [`ANCHOR_WORDS`] words from `at`.
fn stretch(words: &[u32], at: u32) -> Option<&[u32]> {
    let at = usize::try_from(at).ok()?;
    words.get(at..at.checked_add(ANCHOR_WORDS)?)
}

/// Every stretch of [`ANCHOR_WORDS`] words that stands once in `words`, as a
/// sum of its words and where it is, in the order of the sums.
fn once(words: &[u32]) -> Vec<(u64, u32)> {
    let mut all: Vec<(u64, u32)> = words
        .windows(ANCHOR_WORDS)
        .zip(0u32..)
        .map(|(stretch, at)| {
            let sum = stretch.iter().fold(0u64, |sum, word| {
                (sum ^ u64::from(*word))
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .rotate_left(23)
            });
            (sum, at)
        })
        .collect();
    crate::sort::ascending(&mut all);
    all.chunk_by(|a, b| a.0 == b.0)
        .filter_map(|same| match same {
            [one] => Some(*one),
            _ => None,
        })
        .collect()
}

/// The longest chain of `pairs`, which are in the order of their first
/// numbers, no two alike, whose second numbers rise too.
pub(super) fn longest_chain(pairs: &[(u32, u32)]) -> Vec<(u32, u32)> {
    // The pair each length of chain ends on lowest, and the pair before each.
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(pairs.len());
    for (at, pair) in pairs.iter().enumerate() {
        let length = ends.partition_point(|end| pairs.get(*end).is_some_and(|p| p.1 < pair.1));
        before.push(length.checked_sub(1).and_then(|l| ends.get(l).copied()));
        match ends.get_mut(length) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut out = Vec::with_capacity(ends.len());
    let mut at = ends.last().copied();
    while let Some(here) = at {
        out.extend(pairs.get(here));
        at = before.get(here).copied().flatten();
    }
    out.reverse();
    out
}

/// How good a place to cut a text is, just before a word: the worst first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Edge {
    /// Nothing sets the word apart from the one before it.
    Inside,
    /// Between two words set apart.
    Word,
    /// After the end of a sentence.
    Sentence,
    /// At the start of a block, or the end of the text.
    Block,
}

/// The furthest a change is moved, in words, to stand better.
const MAX_MOVED: usize = 1024;

/// One of the two sequences, with how good a place to cut the text it is
/// before each of its words.
#[derive(Clone, Copy)]
pub(super) struct Side<'a> {
    pub(super) words: &'a [u32],
    pub(super) edges: &'a [Edge],
}

impl Side<'_> {
    fn edge(&self, at: usize) -> Edge {
        self.edges.get(at).copied().unwrap_or(Edge::Block)
    }

    /// How many words the stretch `start..end` can be moved back, up to
    /// `most`, with the text the same: as long as the word before it is its
    /// last.
    fn back(&self, start: usize, end: usize, most: usize) -> usize {
        (0..most.min(MAX_MOVED))
            .take_while(|by| {
                let before = start.checked_sub(by + 1).and_then(|at| self.words.get(at));
                let last = end.checked_sub(by + 1).and_then(|at| self.words.get(at));
                before.is_some() && before == last
            })
            .count()
    }

    /// And on: as long as the word after it is its first.
    fn on(&self, start: usize, end: usize, most: usize) -> usize {
        (0..most.min(MAX_MOVED))
            .take_while(|by| {
                let after = self.words.get(end + by);
                after.is_some() && after == self.words.get(start + by)
            })
            .count()
    }
}

/// What lies between two shared stretches: the words deleted and those
/// inserted.
#[derive(Clone, Copy)]
struct Gap {
    old: (usize, usize),
    new: (usize, usize),
}

impl Gap {
    fn between(before: &Run, after: &Run) -> Gap {
        Gap {
            old: (before.old + before.len, after.old),
            new: (before.new + before.len, after.new),
        }
    }

    fn is_empty(&self) -> bool {
        self.old.0 == self.old.1 && self.new.0 == self.new.1
    }

    /// The side its words are on, and where they are in it, where they are
    /// all on one: a deletion or an insertion, which may be able to move.
    fn one_sided<'a>(&self, old: Side<'a>, new: Side<'a>) -> Option<(Side<'a>, usize, usize)> {
        if self.new.0 == self.new.1 {
            Some((old, self.old.0, self.old.1))
        } else if self.old.0 == self.old.1 {
            Some((new, self.new.0, self.new.1))
        } else {
            None
        }
    }
}

/// Chooses, of the ways the same edits can be read, the one with the fewest
/// changes, each where its ends are the best edges and the last such place.
fn settle(runs: Vec<Run>, old: Side<'_>, new: Side<'_>) -> Vec<Run> {
    // An empty stretch at each end of the texts, so every change stands
    // between two stretches.
    let ends = |old: usize, new: usize| Run { old, new, len: 0 };
    let mut all = Vec::with_capacity(runs.len() + 2);
    all.push(ends(0, 0));
    all.extend(runs);
    all.push(ends(old.words.len(), new.words.len()));
    let mut settled = move_changes(join_changes(all, old, new), old, new);
    settled.retain(|run| run.len > 0);
    settled
}

/// Makes one change of every two that can meet: a deletion or an insertion
/// that can be moved over all the shared words between it and the next change
/// stands beside it.
fn join_changes(runs: Vec<Run>, old: Side<'_>, new: Side<'_>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::with_capacity(runs.len());
    for mut run in runs {
        while let [.., before, last] = out.as_mut_slice() {
            let (earlier, later) = (Gap::between(before, last), Gap::between(last, &run));
            if earlier.is_empty() || later.is_empty() {
                break;
            }
            let len = last.len;
            if later
                .one_sided(old, new)
                .is_some_and(|(side, start, end)| side.back(start, end, len) == len)
            {
                // The later change goes back over the words between, which
                // are then shared with the ones it leaves behind.
                run = Run {
                    old: run.old - len,
                    new: run.new - len,
                    len: run.len + len,
                };
            } else if earlier
                .one_sided(old, new)
                .is_some_and(|(side, start, end)| side.on(start, end, len) == len)
            {
                // Or the earlier one goes on over them.
                before.len += len;
            } else {
                break;
            }
            out.pop();
        }
        out.push(run);
    }
    out
}

/// Moves each deletion and each insertion to where its two ends are the best
/// edges, the last such place where several are as good.
fn move_changes(mut runs: Vec<Run>, old: Side<'_>, new: Side<'_>) -> Vec<Run> {
    let whole = (old.words.len(), new.words.len());
    for at in 1..runs.len() {
        let Some([before, after]) = runs.get_mut(at - 1..=at) else {
            continue;
        };
        let gap = Gap::between(before, after);
        let Some((side, start, end)) = gap.one_sided(old, new).filter(|_| !gap.is_empty()) else {
            continue;
        };
        // Words stay shared between two changes, which [`join_changes`] has
        // found cannot meet; the first and the last of the texts may all be
        // passed, since no change is beyond them.
        let first = (before.old, before.new) == (0, 0);
        let last = (after.old + after.len, after.new + after.len) == whole;
        let room = |run: &Run, all: bool| run.len.saturating_sub(usize::from(!all));
        let back = side.back(start, end, room(before, first));
        let on = side.on(start, end, room(after, last));
        // How good the worse of the two ends is, and then the better.
        let score = |from: usize| {
            let (a, b) = (side.edge(from), side.edge(from + (end - start)));
            (a.min(b), a.max(b))
        };
        let mut best = (score(start - back), start - back);
        for from in start - back..=start + on {
            let here = score(from);
            if here >= best.0 {
                best = (here, from);
            }
        }
        // The words passed go from the one stretch to the other.
        let (shared, by) = (start - back, best.1 - (start - back));
        before.len = before.len + shared - start + by;
        let end_of = |run: &Run| (run.old + run.len, run.new + run.len);
        let (old_end, new_end) = end_of(after);
        after.len = after.len + back - by;
        after.old = old_end - after.len;
        after.new = new_end - after.len;
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of `text`, one letter each, as their numbers.
    fn words(text: &str) -> Vec<u32> {
        text.chars().map(u32::from).collect()
    }

    /// The edits between two texts of one-letter words, each as what is
    /// deleted and what is inserted, at every edge alike.
    fn edits(old: &str, new: &str) -> Vec<(String, String)> {
        edits_at(old, new, &[], &[])
    }

    fn edits_at(
        old: &str,
        new: &str,
        old_edges: &[Edge],
        new_edges: &[Edge],
    ) -> Vec<(String, String)> {
        let (a, b) = (words(old), words(new));
        let edges = |given: &[Edge], len: usize| {
            if given.is_empty() {
                vec![Edge::Word; len]
            } else {
                given.to_vec()
            }
        };
        let (ea, eb) = (edges(old_edges, a.len()), edges(new_edges, b.len()));
        let aligned = align(&a, &b);
        assert_eq!(aligned.cuts, 0);
        let runs = settle(
            aligned.runs,
            Side {
                words: &a,
                edges: &ea,
            },
            Side {
                words: &b,
                edges: &eb,
            },
        );
        read_back(&a, &b, &runs)
    }

    /// What lies between the shared stretches, with each held to be one.
    fn read_back(old: &[u32], new: &[u32], runs: &[Run]) -> Vec<(String, String)> {
        let text = |words: &[u32]| words.iter().filter_map(|w| char::from_u32(*w)).collect();
        let mut out: Vec<(String, String)> = Vec::new();
        let (mut a, mut b) = (0, 0);
        for run in runs {
            assert!(run.len > 0 && run.old >= a && run.new >= b, "{runs:?}");
            assert_eq!(
                old[run.old..run.old + run.len],
                new[run.new..run.new + run.len]
            );
            if run.old > a || run.new > b {
                out.push((text(&old[a..run.old]), text(&new[b..run.new])));
            } else {
                assert_eq!((a, b), (0, 0), "two stretches meet: {runs:?}");
            }
            (a, b) = (run.old + run.len, run.new + run.len);
        }
        if a < old.len() || b < new.len() {
            out.push((text(&old[a..]), text(&new[b..])));
        }
        out
    }

    fn pair(old: &str, new: &str) -> (String, String) {
        (old.to_owned(), new.to_owned())
    }

    /// A small generator of numbers, the same on every run.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, most: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from((self.0 >> 33) % u64::try_from(most).unwrap()).unwrap()
        }
    }

    /// The fewest edits between two sequences, by the table of every pair of
    /// their beginnings.
    fn fewest(old: &[u32], new: &[u32]) -> usize {
        let mut row: Vec<usize> = (0..=new.len()).collect();
        for (i, a) in old.iter().enumerate() {
            let mut corner = row[0];
            row[0] = i + 1;
            for (j, b) in new.iter().enumerate() {
                let here = if a == b {
                    corner
                } else {
                    1 + row[j].min(row[j + 1])
                };
                corner = row[j + 1];
                row[j + 1] = here;
            }
        }
        row[new.len()]
    }

    fn edited(old: &[u32], new: &[u32], runs: &[Run]) -> usize {
        old.len() + new.len() - 2 * runs.iter().map(|run| run.len).sum::<usize>()
    }

    #[test]
    fn an_insertion_a_deletion_and_a_replacement_are_what_was_done() {
        assert_eq!(edits("abcdef", "abcdef"), vec![]);
        assert_eq!(edits("", ""), vec![]);
        assert_eq!(edits("abcdef", "abcXdef"), vec![pair("", "X")]);
        assert_eq!(edits("abcdef", "abef"), vec![pair("cd", "")]);
        assert_eq!(edits("abcdef", "abXYef"), vec![pair("cd", "XY")]);
        assert_eq!(
            edits("abcdefgh", "Xbcdfgh1"),
            vec![pair("a", "X"), pair("e", ""), pair("", "1")]
        );
        assert_eq!(edits("abc", ""), vec![pair("abc", "")]);
        assert_eq!(edits("", "abc"), vec![pair("", "abc")]);
        assert_eq!(edits("abc", "xyz"), vec![pair("abc", "xyz")]);
    }

    /// The edits are the fewest there are, for sequences of few distinct
    /// words, which have many ways to be aligned.
    #[test]
    fn the_edits_are_the_fewest() {
        let mut numbers = Numbers(7);
        for round in 0..400 {
            let letters = 2 + round % 5;
            let mut draw = |most: usize| -> Vec<u32> {
                (0..numbers.below(most))
                    .map(|_| u32::try_from(numbers.below(letters)).unwrap())
                    .collect()
            };
            let (old, new) = (draw(40), draw(40));
            let aligned = align(&old, &new);
            assert_eq!(edited(&old, &new, &aligned.runs), fewest(&old, &new));
            // Settling moves changes and makes none.
            let edges = [Edge::Word; 40];
            let runs = settle(
                aligned.runs,
                Side {
                    words: &old,
                    edges: &edges[..old.len()],
                },
                Side {
                    words: &new,
                    edges: &edges[..new.len()],
                },
            );
            read_back(&old, &new, &runs);
            assert_eq!(edited(&old, &new, &runs), fewest(&old, &new));
        }
    }

    /// A word said twice, a sentence between two sentences and a block
    /// between two blocks: each is read where a text is cut, not where the
    /// search happened to pass.
    #[test]
    fn a_change_stands_where_a_text_is_cut() {
        use Edge::{Block, Inside, Sentence, Word};
        // The last of equals.
        assert_eq!(edits("abbc", "abbbc"), vec![pair("", "b")]);
        let runs = |old: &str, new: &str, edges: &[Edge]| {
            let (a, b) = (words(old), words(new));
            let olds = vec![Word; a.len()];
            settle(
                align(&a, &b).runs,
                Side {
                    words: &a,
                    edges: &olds,
                },
                Side { words: &b, edges },
            )
        };
        assert_eq!(
            runs("abbc", "abbbc", &[Word; 5]),
            vec![
                Run {
                    old: 0,
                    new: 0,
                    len: 3
                },
                Run {
                    old: 3,
                    new: 4,
                    len: 1
                }
            ]
        );
        // `a.b.` and `a.c.b.`: the sentence `c.` was added, not `.c`.
        let edges = [Block, Inside, Sentence, Inside, Sentence, Inside];
        assert_eq!(
            edits_at("a.b.", "a.c.b.", &[], &edges),
            vec![pair("", "c.")]
        );
        // And at the end of the text, where its end is an edge too.
        let edges = [Block, Inside, Sentence, Inside];
        assert_eq!(edits_at("a.", "a.c.", &[], &edges), vec![pair("", "c.")]);
        // And at its beginning.
        assert_eq!(edits_at("a.", "c.a.", &[], &edges), vec![pair("", "c.")]);
        // A whole block is one change though its last word ends the one
        // before it too.
        let edges = [Block, Inside, Block, Inside, Inside, Block, Inside];
        assert_eq!(
            edits_at("x.y.", "x.ab.y.", &[], &edges),
            vec![pair("", "ab.")]
        );
    }

    /// Two changes that can be one are one.
    #[test]
    fn changes_that_can_meet_are_one() {
        // `bab` before the last `a`, not `ab` and `ba` either side of one.
        assert_eq!(edits("paq", "pababaq").len(), 1);
        assert_eq!(edits("tczs", "tctcs"), vec![pair("z", "tc")]);
        // However the search aligned them: `12` read as put in before the
        // `12` both hold goes on over it, to stand beside the `9` deleted;
        // and one read as put in after it, with the `9` before, goes back.
        let edges = [Edge::Word; 6];
        let settled = |shared: &[(usize, usize, usize)], old: &[u32], new: &[u32]| {
            let runs = shared.iter().map(|&(old, new, len)| Run { old, new, len });
            let (olds, news) = (&edges[..old.len()], &edges[..new.len()]);
            let runs = settle(
                runs.collect(),
                Side {
                    words: old,
                    edges: olds,
                },
                Side {
                    words: new,
                    edges: news,
                },
            );
            runs.iter()
                .map(|run| (run.old, run.new, run.len))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            settled(&[(0, 2, 2), (3, 4, 1)], &[1, 2, 9, 3], &[1, 2, 1, 2, 3]),
            vec![(0, 0, 2), (3, 4, 1)]
        );
        assert_eq!(
            settled(&[(0, 0, 1), (2, 1, 2)], &[3, 9, 1, 2], &[3, 1, 2, 1, 2]),
            vec![(0, 0, 1), (2, 3, 2)]
        );
        // Shared words that do not repeat keep the changes apart.
        assert_eq!(edits("abcdz", "Xabcd"), vec![pair("", "X"), pair("z", "")]);
    }

    /// Two long texts with edits all through them, more than one search goes
    /// through: the anchors part them, and every edit is found and no other.
    #[test]
    fn a_long_text_is_parted_at_its_anchors() {
        let mut numbers = Numbers(5);
        let old: Vec<u32> = (0..40_000)
            .map(|_| u32::try_from(numbers.below(700)).unwrap())
            .collect();
        let mut new = Vec::new();
        let mut edits = 0usize;
        for (at, word) in old.iter().enumerate() {
            match at % 40 {
                7 => {
                    new.push(1_000_000 + word);
                    edits += 2;
                }
                19 => edits += 1,
                31 => {
                    new.extend([*word, 2_000_000 + word]);
                    edits += 1;
                }
                _ => new.push(*word),
            }
        }
        assert!(edits > MAX_EDITS_SEARCHED);
        let aligned = align(&old, &new);
        assert_eq!(aligned.cuts, 0);
        assert_eq!(edited(&old, &new, &aligned.runs), edits);
    }

    /// Two long texts that have nothing to do with each other: the search is
    /// cut, which is counted, and its steps stay under the bound the module
    /// states, whatever the texts' length.
    #[test]
    fn unrelated_texts_cost_no_more_than_the_bound() {
        let mut numbers = Numbers(11);
        for (words, kinds) in [(5_000usize, 300usize), (12_000, 300), (5_000, 2)] {
            let mut draw = || -> Vec<u32> {
                (0..words)
                    .map(|_| u32::try_from(numbers.below(kinds)).unwrap())
                    .collect()
            };
            let (old, new) = (draw(), draw());
            let aligned = align(&old, &new);
            assert!(aligned.cuts > 0);
            let bound = 4 * MAX_EDITS_SEARCHED * (old.len() + new.len());
            assert!(
                aligned.steps <= u64::try_from(bound).unwrap(),
                "{} steps for {words} words of {kinds}",
                aligned.steps
            );
            let sides = (old.clone(), new.clone());
            read_back(&sides.0, &sides.1, &aligned.runs);
        }
        // No word in common at all: one stretch cut through to its end.
        let old: Vec<u32> = (0..4_000).collect();
        let new: Vec<u32> = (20_000..24_000).collect();
        let aligned = align(&old, &new);
        assert!(aligned.runs.is_empty() && aligned.cuts > 0);
        assert!(aligned.steps <= u64::try_from(4 * MAX_EDITS_SEARCHED * 8_000).unwrap());
    }

    /// One repeated word, in two texts of different lengths, is one change
    /// and moves no further than the bound.
    #[test]
    fn a_text_of_one_word_settles_in_one_pass() {
        let (old, new) = (vec![1u32; 5_000], vec![1u32; 5_300]);
        let edges = vec![Edge::Word; 5_300];
        let runs = settle(
            align(&old, &new).runs,
            Side {
                words: &old,
                edges: &edges[..5_000],
            },
            Side {
                words: &new,
                edges: &edges,
            },
        );
        assert_eq!(edited(&old, &new, &runs), 300);
        assert!(runs.len() <= 2, "{runs:?}");
    }
}
