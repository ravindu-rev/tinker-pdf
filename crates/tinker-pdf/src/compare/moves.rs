//! The stretches of text that one document has in one place and the other in
//! another.
//!
//! # What is in its place
//!
//! Two texts are compared in one order, so of two paragraphs that changed
//! places one is found and the other is deleted where it was and inserted
//! where it is. The words found there are not all in their place: of a
//! paragraph that went away some are found in what was written there instead,
//! and say nothing ([`Placed`]). Two sentences are one, in its place, where
//! they share [`FEWEST_MOVED`] words there and more than half of the longer
//! one's. A stretch both have is in its place where it stands in two such, and
//! where it is longer than what was changed before it or after it, any stretch
//! between that is not in its place counted with that.
//!
//! # What is looked at
//!
//! The **parts** of each document ([`Placed::parts`]) are its sentences, and
//! the blocks that have no sentence's end in them, that are none of the other
//! document's in its place. Those more than half of whose words are not in
//! their place are changed, and can say where they moved; the others can only
//! have moved with one beside them, as the end of a paragraph does that was
//! found where the next one ends.
//!
//! # Which are one text
//!
//! A word, or two words one after the other, that stand once among the
//! changed parts of each document speak for the two parts they stand in. The
//! part most speak for is the one a part may be, and where each of two is the
//! other's they are compared: they are one text where they share more than
//! half of the longer one's words. Parts beside each other in both documents
//! are one stretch, with what was changed between them in it, as far as the
//! same holds of the whole, and so are the parts beside it that are one text,
//! however often such a one stands elsewhere. Of the changed parts then left,
//! the ones that are the same in both are one, the first of several with the
//! first.
//!
//! So each part is compared with one other, and with one more on either side
//! of a stretch, and the cost is the comparison's for each word however the
//! parts lie.

use std::collections::BTreeMap;
use std::ops::Range;

use super::diff::{align, gaps, Edge, Run};
use super::read::{Flow, Lexicon, Reading};
use crate::reading_order::numeral;

/// The fewest words with a letter or a digit in them that a stretch has for
/// it to have moved, but for a whole block ([`Stretch::is_enough`]), and the
/// fewest two sentences share that are one: fewer are said twice in a text by
/// chance.
const FEWEST_MOVED: usize = 4;

/// What stands for every number where two blocks are compared but for theirs. No text has it.
const ANY_NUMBER: u32 = u32::MAX;

/// A part of a document that is none of the other's in its place.
#[derive(Clone, Debug)]
pub(super) struct Part {
    flow: Flow,
    words: Range<usize>,
    /// How many of its words are not in their place.
    left: usize,
    /// Whether the other document has nothing in its place.
    alone: bool,
}

impl Part {
    /// The words `words` of `flow`, none of them in its place, which the other
    /// document has something in the place of for all the caller knows.
    pub(super) fn of(flow: Flow, words: Range<usize>) -> Part {
        Part {
            flow,
            left: words.len(),
            words,
            alone: false,
        }
    }

    /// Whether it is changed: more than half of its words are not in their
    /// place.
    fn is_changed(&self) -> bool {
        2 * self.left > self.words.len()
    }
}

/// Two stretches of text, one of each document, that are one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stretch {
    pub(super) flows: (Flow, Flow),
    pub(super) old: Range<usize>,
    pub(super) new: Range<usize>,
    /// Whether neither document has anything in its place.
    alone: bool,
}

impl Stretch {
    /// Whether some word of the one document or of the other is in both `self` and `other`.
    pub(super) fn meets(&self, other: &Stretch) -> bool {
        let meet = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
        meet(&self.old, &other.old) || meet(&self.new, &other.new)
    }

    /// Whether there is enough of it to say that it moved: [`FEWEST_MOVED`]
    /// words, or a whole block that is the same in both documents, however
    /// short, which took the place of nothing and left its own to nothing.
    pub(super) fn is_enough(&self, old: &Reading, new: &Reading, lexicon: &Lexicon) -> bool {
        let sides = [(old, &self.old), (new, &self.new)];
        if sides
            .iter()
            .all(|(reading, words)| reading.said(words, lexicon) >= FEWEST_MOVED)
        {
            return true;
        }
        self.alone
            && sides.iter().all(|(reading, words)| reading.is_whole(words))
            && old.letters(self.old.clone(), lexicon)
            && old.keys(&self.old) == new.keys(&self.new)
    }
}

/// The blocks of the text and of the notes that each of two documents has once and that are one
/// but for their numbers, too short to say of themselves that they moved: titles, labels. What
/// differs from another block of its document in numbers alone is none.
pub(super) fn known([old, new]: [&Reading; 2], lexicon: &Lexicon) -> Vec<Stretch> {
    let blocks = |reading: &Reading| {
        let mut blocks: BTreeMap<Vec<u32>, Option<(Flow, Range<usize>)>> = BTreeMap::new();
        for flow in [Flow::Body, Flow::Notes] {
            let words = reading.flow(flow);
            let mut start = words.start;
            let all = reading.words.get(words).unwrap_or_default();
            for block in all.chunk_by(|a, b| a.block == b.block) {
                let words = start..start + block.len();
                start = words.end;
                if reading.said(&words, lexicon) >= FEWEST_MOVED {
                    continue;
                }
                let form = block.iter().map(|word| {
                    let text = lexicon.text(word.text);
                    let is_name = text.contains(char::is_alphabetic) && numeral(text).is_none();
                    if is_name {
                        word.key
                    } else {
                        ANY_NUMBER
                    }
                });
                let form: Vec<u32> = form.collect();
                if form.iter().any(|key| *key != ANY_NUMBER) {
                    let block = blocks.entry(form);
                    block
                        .and_modify(|one| *one = None)
                        .or_insert(Some((flow, words)));
                }
            }
        }
        blocks
    };
    let mut news = blocks(new);
    let both = blocks(old).into_iter().filter_map(|(form, one)| {
        let ((from, old), (to, new)) = one.zip(news.remove(&form).flatten())?;
        Some(Stretch {
            flows: (from, to),
            old,
            new,
            alone: false,
        })
    });
    both.collect()
}

/// The sentences of the words `words`, and the blocks of them that have no
/// sentence's end in them, one after the other, each with `false`.
fn sentences(reading: &Reading, words: &Range<usize>) -> Vec<(Range<usize>, bool)> {
    let mut out = Vec::new();
    let mut start = words.start;
    let all = reading.words.get(words.clone()).unwrap_or_default();
    for (at, word) in (words.start..).zip(all).skip(1) {
        if word.edge >= Edge::Sentence {
            out.push((start..at, false));
            start = at;
        }
    }
    if start < words.end {
        out.push((start..words.end, false));
    }
    out
}

/// What of a stretch of text two documents have in its place, as the stretches
/// a comparison of theirs shares say.
pub(super) struct Placed {
    words: [Range<usize>; 2],
    /// The stretches that are in their place, in order.
    pub(super) runs: Vec<Run>,
    /// The sentences of the old document and of the new one, each with whether
    /// it is one of the other's in its place.
    sentences: [Vec<(Range<usize>, bool)>; 2],
}

impl Placed {
    /// What the words `olds` and `news` of the two documents have in its
    /// place, `runs` being the stretches they share.
    pub(super) fn of(
        (old, olds): (&Reading, &Range<usize>),
        (new, news): (&Reading, &Range<usize>),
        runs: &[Run],
    ) -> Placed {
        let mut sentences = [sentences(old, olds), sentences(new, news)];
        let [a, b] = &mut sentences;
        // Each stretch cut where a sentence of either document ends: its
        // number, its two sentences', and how many words of it are in both.
        let mut cut: Vec<(usize, (usize, usize), usize)> = Vec::with_capacity(runs.len());
        let (mut i, mut j) = (0usize, 0usize);
        for (number, run) in runs.iter().enumerate() {
            let mut by = 0usize;
            while by < run.len {
                while a.get(i).is_some_and(|(words, _)| words.end <= run.old + by) {
                    i += 1;
                }
                while b.get(j).is_some_and(|(words, _)| words.end <= run.new + by) {
                    j += 1;
                }
                let ends = |sentence: Option<&(Range<usize>, bool)>, start: usize| {
                    sentence.map_or(run.len, |(words, _)| (words.end - start).min(run.len))
                };
                let to = ends(a.get(i), run.old).min(ends(b.get(j), run.new));
                cut.push((number, (i, j), to - by));
                by = to;
            }
        }
        let mut placed = vec![false; runs.len()];
        for shared in cut.chunk_by(|a, b| a.1 == b.1) {
            let two = shared.first().map(|(_, two, _)| *two);
            let two = two.and_then(|(i, j)| a.get_mut(i).zip(b.get_mut(j)));
            let Some(((one, first), (other, second))) = two else {
                continue;
            };
            let words: usize = shared.iter().map(|(_, _, words)| words).sum();
            if words >= FEWEST_MOVED && 2 * words > one.len().max(other.len()) {
                (*first, *second) = (true, true);
                for (number, _, _) in shared {
                    if let Some(placed) = placed.get_mut(*number) {
                        *placed = true;
                    }
                }
            }
        }

        // How many words the longer side has of what lies between two
        // stretches.
        let between = |before: Option<&(Run, bool)>, after: &Run| {
            let (old, new) = before.map_or((olds.start, news.start), |(run, _)| {
                (run.old + run.len, run.new + run.len)
            });
            (after.old - old).max(after.new - new)
        };
        let end = Run {
            old: olds.end,
            new: news.end,
            len: 0,
        };
        let mut out: Vec<(Run, bool)> = Vec::with_capacity(runs.len() + 1);
        for next in runs.iter().copied().zip(placed).chain([(end, true)]) {
            while let [before @ .., last] = out.as_slice() {
                let (run, placed) = last;
                let least = between(before.last(), run).min(between(Some(last), &next.0));
                if *placed || run.len > least {
                    break;
                }
                out.pop();
            }
            out.push(next);
        }
        out.pop();
        Placed {
            words: [olds.clone(), news.clone()],
            runs: out.into_iter().map(|(run, _)| run).collect(),
            sentences,
        }
    }

    /// The parts of the old document and of the new one, `flow` being the one
    /// the words are of.
    pub(super) fn parts(&self, flow: Flow) -> [Vec<Part>; 2] {
        let [olds, news] = &self.words;
        let gaps = gaps(&self.runs, olds, news);
        let [a, b] = &self.sentences;
        [(a, false), (b, true)].map(|(sentences, turned)| {
            // This document's side of each gap, with whether the other has
            // nothing there.
            let sides = gaps
                .iter()
                .map(|(a, b)| if turned { (b, a) } else { (a, b) });
            let mut sides = sides.filter(|(here, _)| !here.is_empty()).peekable();
            let mut out = Vec::new();
            for (words, placed) in sentences {
                let (mut left, mut alone) = (0usize, false);
                while let Some((gap, there)) = sides.peek() {
                    if gap.start >= words.end {
                        break;
                    }
                    left += gap.end.min(words.end) - gap.start.max(words.start);
                    alone = there.is_empty() && gap.start <= words.start && gap.end >= words.end;
                    if gap.end > words.end {
                        break;
                    }
                    sides.next();
                }
                if !placed {
                    out.push(Part {
                        flow,
                        words: words.clone(),
                        left,
                        alone,
                    });
                }
            }
            out
        })
    }
}

/// The stretches of `olds` and `news`, the parts of the two documents, that
/// are one text, in the old document's order. Two parts are looked at only
/// where `allowed` says so of their flows.
pub(super) fn paired(
    (old, olds): (&Reading, &[Part]),
    (new, news): (&Reading, &[Part]),
    allowed: impl Fn(Flow, Flow) -> bool,
) -> Vec<Stretch> {
    let (best, best_new) = votes((old, olds), (new, news), &allowed);
    let mut pairs: Vec<Paired> = Vec::new();
    for (at, other) in best.iter().enumerate() {
        let Some(other) = *other else {
            continue;
        };
        if best_new.get(other) != Some(&Some(at)) {
            continue;
        }
        let pair = Paired {
            old: at..at + 1,
            new: other..other + 1,
            shared: 0,
        };
        let (a, b) = (words(olds, &pair.old), words(news, &pair.new));
        let shared = one_text(&old.keys(&a), &new.keys(&b));
        pairs.extend(shared.map(|shared| Paired { shared, ..pair }));
    }
    let pairs = widened(joined(pairs, olds, news), (old, olds), (new, news));
    let pairs = alike(pairs, (old, olds), (new, news), &allowed);
    let stretch = |pair: Paired| {
        let of = |parts: &[Part], numbers: &Range<usize>| {
            let words = words(parts, numbers);
            let parts = parts.get(numbers.clone()).unwrap_or_default();
            let flow = parts.first().map(|part| part.flow);
            (flow, words, parts.iter().all(|part| part.alone))
        };
        let ((from, old, left), (to, new, took)) = (of(olds, &pair.old), of(news, &pair.new));
        Some(Stretch {
            flows: (from?, to?),
            old,
            new,
            alone: left && took,
        })
    };
    let pairs = joined(pairs, olds, news);
    pairs.into_iter().filter_map(stretch).collect()
}

/// Parts of the old document, one after the other, and parts of the new one
/// that are the same text, by their numbers.
#[derive(Clone, Debug)]
struct Paired {
    old: Range<usize>,
    new: Range<usize>,
    /// How many words they share, as far as was counted.
    shared: usize,
}

/// The words of the parts `numbers` of `parts`, and what is between them.
fn words(parts: &[Part], numbers: &Range<usize>) -> Range<usize> {
    let parts = parts.get(numbers.clone()).unwrap_or_default();
    match parts.first().zip(parts.last()) {
        Some((first, last)) => first.words.start..last.words.end,
        None => 0..0,
    }
}

/// Whether the parts `parts` from `from` to `to`, both among them, follow
/// each other in the text with nothing between two.
fn beside(parts: &[Part], from: usize, to: usize) -> bool {
    parts.get(from..=to).is_some_and(|parts| {
        parts.windows(2).all(|pair| match pair {
            [a, b] => a.flow == b.flow && a.words.end == b.words.start,
            _ => true,
        })
    })
}

/// How many words two parts share, where they are one text: more than half of
/// the longer one's.
fn one_text(one: &[u32], other: &[u32]) -> Option<usize> {
    if one == other {
        return Some(one.len());
    }
    let (short, long) = (one.len().min(other.len()), one.len().max(other.len()));
    if 2 * short <= long {
        return None;
    }
    let shared = align(one, other).runs.iter().map(|run| run.len).sum();
    (2 * shared > long).then_some(shared)
}

/// For each part of either document the part of the other most is said for:
/// how many of the words and the pairs of words that stand once among each
/// document's changed parts stand in both.
fn votes(
    (old, olds): (&Reading, &[Part]),
    (new, news): (&Reading, &[Part]),
    allowed: impl Fn(Flow, Flow) -> bool,
) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
    let (a, b) = (once(old, olds), once(new, news));
    let mut votes: Vec<(usize, usize)> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while let (Some((x, from)), Some((y, to))) = (a.get(i), b.get(j)) {
        match x.cmp(y) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                let flows = olds.get(*from).zip(news.get(*to));
                if flows.is_some_and(|(a, b)| allowed(a.flow, b.flow)) {
                    votes.push((*from, *to));
                }
                i += 1;
                j += 1;
            }
        }
    }
    crate::sort::ascending(&mut votes);
    let mut best: Vec<(usize, Option<usize>)> = vec![(0, None); olds.len()];
    let mut best_new: Vec<(usize, Option<usize>)> = vec![(0, None); news.len()];
    for same in votes.chunk_by(|a, b| a == b) {
        let Some((from, to)) = same.first().copied() else {
            continue;
        };
        for (best, at, other) in [(&mut best, from, to), (&mut best_new, to, from)] {
            if let Some(best) = best.get_mut(at).filter(|best| best.0 < same.len()) {
                *best = (same.len(), Some(other));
            }
        }
    }
    let only = |best: Vec<(usize, Option<usize>)>| best.into_iter().map(|best| best.1).collect();
    (only(best), only(best_new))
}

/// `pairs`, and each two of the changed parts no pair holds that are the same
/// in both documents: of several that are one text, the first in the one with
/// the first in the other.
fn alike(
    mut pairs: Vec<Paired>,
    (old, olds): (&Reading, &[Part]),
    (new, news): (&Reading, &[Part]),
    allowed: impl Fn(Flow, Flow) -> bool,
) -> Vec<Paired> {
    let [held, held_new] = held(&pairs, olds.len(), news.len());
    // The parts left, by a sum of their words: one text has one, whatever
    // else has it too.
    let left = |reading: &Reading, parts: &[Part], held: &[bool]| {
        let parts = parts.iter().enumerate().zip(held);
        let free = parts.filter(|((_, part), held)| part.is_changed() && !**held);
        let sum = |part: &Part| {
            let keys = reading.keys(&part.words).into_iter();
            keys.fold(0u64, |sum, key| {
                (sum ^ u64::from(key))
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    .rotate_left(23)
            })
        };
        let mut left: Vec<(u64, usize)> = free.map(|((at, part), _)| (sum(part), at)).collect();
        crate::sort::ascending(&mut left);
        left
    };
    let (a, b) = (left(old, olds, &held), left(new, news, &held_new));
    let (mut i, mut j) = (0usize, 0usize);
    while let (Some((x, from)), Some((y, to))) = (a.get(i), b.get(j)) {
        match x.cmp(y) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                let two = olds.get(*from).zip(news.get(*to));
                let one = two.filter(|(one, other)| {
                    allowed(one.flow, other.flow) && old.keys(&one.words) == new.keys(&other.words)
                });
                pairs.extend(one.map(|(one, _)| Paired {
                    old: *from..from + 1,
                    new: *to..to + 1,
                    shared: one.words.len(),
                }));
                i += 1;
                j += 1;
            }
        }
    }
    crate::sort::by_key(&mut pairs, |pair| pair.old.start);
    pairs
}

/// Which of the `olds` parts of the old document and of the `news` of the new
/// one are some pair's.
fn held(pairs: &[Paired], olds: usize, news: usize) -> [Vec<bool>; 2] {
    let mut held = [vec![false; olds], vec![false; news]];
    for pair in pairs {
        for (held, numbers) in held.iter_mut().zip([&pair.old, &pair.new]) {
            held.get_mut(numbers.clone()).unwrap_or_default().fill(true);
        }
    }
    held
}

/// Each word and each two words one after the other in a part that stand once
/// among the changed ones of `parts`, as one number, with the part's, in the
/// order of the first.
fn once(reading: &Reading, parts: &[Part]) -> Vec<(u64, usize)> {
    let mut all: Vec<(u64, usize)> = Vec::new();
    let changed = parts.iter().enumerate();
    for (number, part) in changed.filter(|(_, part)| part.is_changed()) {
        let keys = reading.keys(&part.words);
        for (at, key) in keys.iter().enumerate() {
            // No text has the highest number.
            let alone = [Some(u32::MAX), keys.get(at + 1).copied()];
            for next in alone.into_iter().flatten() {
                all.push((u64::from(*key) << 32 | u64::from(next), number));
            }
        }
    }
    crate::sort::ascending(&mut all);
    all.chunk_by(|a, b| a.0 == b.0)
        .filter_map(|same| match same {
            [one] => Some(*one),
            _ => None,
        })
        .collect()
}

/// `pairs`, in the old document's order, those that follow each other in both
/// documents with only changed parts between them as one, where more than half
/// of the whole is shared.
fn joined(pairs: Vec<Paired>, olds: &[Part], news: &[Part]) -> Vec<Paired> {
    let [_, held] = held(&pairs, olds.len(), news.len());
    let mut out: Vec<Paired> = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let whole = |last: &Paired| -> Option<Paired> {
            let (after, before) = (last.old.end..pair.old.start, last.new.end..pair.new.start);
            let changed = |part: &Part| part.is_changed();
            let between = olds.get(after)?.iter().chain(news.get(before.clone())?);
            let held = held.get(before)?.contains(&true);
            let whole = Paired {
                old: last.old.start..pair.old.end,
                new: last.new.start..pair.new.end,
                shared: last.shared + pair.shared,
            };
            let long = words(olds, &whole.old)
                .len()
                .max(words(news, &whole.new).len());
            let one = !held
                && between.into_iter().all(changed)
                && beside(olds, last.old.end - 1, pair.old.start)
                && beside(news, last.new.end - 1, pair.new.start)
                && 2 * whole.shared > long;
            one.then_some(whole)
        };
        match out.last_mut().and_then(|last| Some((whole(last)?, last))) {
            Some((whole, last)) => *last = whole,
            None => out.push(pair),
        }
    }
    out
}

/// `pairs`, each with the parts before and after it that are one text and no
/// other pair's, one of them not in its place, or not all of it.
fn widened(
    mut pairs: Vec<Paired>,
    (old, olds): (&Reading, &[Part]),
    (new, news): (&Reading, &[Part]),
) -> Vec<Paired> {
    let [mut held_old, mut held_new] = held(&pairs, olds.len(), news.len());
    // How many words the parts `a` and `b` share, each beside the one before
    // it here, where they go with it.
    let mut goes = |(at, a): (usize, usize), (to, b): (usize, usize)| {
        let (one, other) = (olds.get(a)?, news.get(b)?);
        let free = (held_old.get_mut(a)?, held_new.get_mut(b)?);
        let left = one.left + other.left > 0
            && !*free.0
            && !*free.1
            && beside(olds, at.min(a), at.max(a))
            && beside(news, to.min(b), to.max(b));
        if !left {
            return None;
        }
        let shared = one_text(&old.keys(&one.words), &new.keys(&other.words))?;
        (*free.0, *free.1) = (true, true);
        Some(shared)
    };
    for pair in &mut pairs {
        while let Some((a, b)) = pair
            .old
            .start
            .checked_sub(1)
            .zip(pair.new.start.checked_sub(1))
        {
            let Some(shared) = goes((pair.old.start, a), (pair.new.start, b)) else {
                break;
            };
            (pair.old.start, pair.new.start) = (a, b);
            pair.shared += shared;
        }
        while let Some(shared) = goes(
            (pair.old.end - 1, pair.old.end),
            (pair.new.end - 1, pair.new.end),
        ) {
            pair.old.end += 1;
            pair.new.end += 1;
            pair.shared += shared;
        }
    }
    pairs
}
