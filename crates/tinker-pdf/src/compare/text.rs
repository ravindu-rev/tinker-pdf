//! Two documents' text compared word by word, each read into words by
//! [`super::read`].
//!
//! The text and the notes run on from page to page, and [`super::diff`] finds
//! the fewest words deleted and inserted between two of them and chooses how
//! they are read; the lines that stand on the pages are compared by page, in
//! [`super::furniture`]. This module puts them together.
//!
//! # What stands somewhere else
//!
//! A flow is compared in one order, so a paragraph that changed places is
//! deleted in the one and inserted in the other. [`super::moves`] finds the
//! stretches that are one text in two places; each is taken out of its flow
//! in both documents and compared by itself, and the flows are compared again
//! without it. So a paragraph moved and edited is a move and its edits, and
//! the text it was moved past is as if nothing had been moved.
//!
//! # A block two documents read apart
//!
//! What a block is taken to be is inferred from its page and the pages round
//! it, so two versions of one document can say it differently: a title in the
//! margin of a two-page document is one no order was found for, and in a
//! three-page one it is the text's; the last lines of a page are its notes, or
//! its text. Such a block is compared by itself, and is no move: with what the
//! other document's text has in its place ([`Compared::part_margins`]), or,
//! found as one that moved is, with what stands on the page that has its page's
//! text ([`is_note_or_text`], [`Compared::part_lines`]).
//!
//! # A word set another way
//!
//! Two words that are one text are compared by how they are set too, by
//! [`super::formats`], wherever the two stand.

use std::collections::BTreeMap;
use std::ops::Range;

use super::diff::{align, gaps, longest_chain, shared, Run, Side};
use super::furniture::{Furniture, OwnLines, Spans};
use super::moves::{self, Part, Placed, Stretch};
use super::read::{Flow, Lexicon, Reading};
use super::{
    ChangeClass, ChangeRegion, ChangeSide, CompareWarning, ComparedDocument, ComparisonChange,
};

/// The flows that run on from page to page.
const FLOWS: [Flow; 2] = [Flow::Body, Flow::Notes];

/// A part of the two documents compared word by word: the words of each, by
/// their numbers in its [`Reading`], and the stretches they share, by the
/// same numbers.
struct Strand {
    old: Range<usize>,
    new: Range<usize>,
    runs: Vec<Run>,
}

/// The words of one document that a [`Strand`] compares: those at `words` but
/// for the ones `taken` holds, which are compared elsewhere.
struct Words<'a> {
    reading: &'a Reading,
    words: Range<usize>,
    taken: &'a [bool],
}

impl Words<'_> {
    fn left(&self) -> Vec<usize> {
        let left = |at: &usize| self.taken.get(*at) != Some(&true);
        self.words.clone().filter(left).collect()
    }
}

impl Strand {
    /// The words `old` and `new` compared.
    fn of(old: Words<'_>, new: Words<'_>, cuts: &mut usize) -> Strand {
        let (a, b) = (old.left(), new.left());
        let (words, edges) = old.reading.compared(&a);
        let (other_words, other_edges) = new.reading.compared(&b);
        let side = Side {
            words: &words,
            edges: &edges,
        };
        let other = Side {
            words: &other_words,
            edges: &other_edges,
        };
        // The stretches by the words' own numbers, each cut where a word that
        // is left out stands in it.
        let mut runs: Vec<Run> = Vec::new();
        for run in shared(side, other, cuts) {
            for by in 0..run.len {
                let Some((old, new)) = a.get(run.old + by).zip(b.get(run.new + by)) else {
                    continue;
                };
                let (old, new) = (*old, *new);
                match runs.last_mut() {
                    Some(last) if last.old + last.len == old && last.new + last.len == new => {
                        last.len += 1;
                    }
                    _ => runs.push(Run { old, new, len: 1 }),
                }
            }
        }
        Strand {
            old: old.words,
            new: new.words,
            runs,
        }
    }

    /// Two stretches of text compared by themselves.
    fn alone(
        (from, old): (&Reading, &Range<usize>),
        (to, new): (&Reading, &Range<usize>),
        cuts: &mut usize,
    ) -> Strand {
        let words = |reading, words: &Range<usize>| Words {
            reading,
            words: words.clone(),
            taken: &[],
        };
        Strand::of(words(from, old), words(to, new), cuts)
    }

    /// The words between which the word `at` of the one document stands that
    /// the other has too, the old document's where `new` does not say
    /// otherwise: from where to where the other has something else there, in
    /// the one document and in the other. Both are empty in the midst of words
    /// they share.
    fn gap(&self, at: usize, new: bool) -> (Range<usize>, Range<usize>) {
        let turned = |a: usize, b: usize| if new { (b, a) } else { (a, b) };
        let next = self
            .runs
            .partition_point(|run| turned(run.old, run.new).0 < at);
        let from = match next.checked_sub(1).and_then(|before| self.runs.get(before)) {
            Some(run) => {
                let (here, there) = turned(run.old, run.new);
                if at < here + run.len {
                    let there = there + (at - here);
                    return (at..at, there..there);
                }
                (here + run.len, there + run.len)
            }
            None => turned(self.old.start, self.new.start),
        };
        let to = match self.runs.get(next) {
            Some(run) => turned(run.old, run.new),
            None => turned(self.old.end, self.new.end),
        };
        (from.0..to.0, from.1..to.1)
    }

    /// The word of the new document that the word `at` of the old one is.
    fn there(&self, at: usize) -> Option<usize> {
        let next = self.runs.partition_point(|run| run.old <= at);
        let run = self.runs.get(next.checked_sub(1)?)?;
        let by = at - run.old;
        (by < run.len).then_some(run.new + by)
    }

    /// What of it the two documents have in its place.
    fn in_place(&self, [old, new]: [&Reading; 2]) -> Placed {
        Placed::of((old, &self.old), (new, &self.new), &self.runs)
    }

    /// Its words of the old document or of the new one, and the other's.
    fn sides(&self, new: bool) -> (&Range<usize>, &Range<usize>) {
        if new {
            (&self.new, &self.old)
        } else {
            (&self.old, &self.new)
        }
    }

    /// The words of the old document or of the new one, and where among them
    /// the ones the other has are.
    fn side(&self, new: bool) -> (Range<usize>, impl Iterator<Item = Range<usize>> + '_) {
        let (words, _) = self.sides(new);
        let kept = self.runs.iter().map(move |run| {
            let from = if new { run.new } else { run.old };
            from..from + run.len
        });
        (words.clone(), kept)
    }
}

/// [`FLOWS`] of two documents, each compared but for the words `taken`.
fn flows([old, new]: [&Reading; 2], taken: &[Vec<bool>; 2], cuts: &mut usize) -> [Strand; 2] {
    let [gone, come] = taken;
    FLOWS.map(|flow| {
        let old = Words {
            reading: old,
            words: old.flow(flow),
            taken: gone,
        };
        let new = Words {
            reading: new,
            words: new.flow(flow),
            taken: come,
        };
        Strand::of(old, new, cuts)
    })
}

/// A stretch that is one text in the two documents and stands in two places
/// or in two flows, compared by itself.
struct Apart {
    strand: Strand,
    /// Whether it stands in two places.
    moved: bool,
}

/// Two documents as far as they are compared.
struct Compared<'a> {
    lexicon: &'a Lexicon,
    /// The old document and the new one.
    readings: [&'a Reading; 2],
    /// [`FLOWS`], each compared but for the words `taken`.
    flows: [Strand; 2],
    apart: Vec<Apart>,
    /// Which words of the old document and of the new one are in `apart`.
    taken: [Vec<bool>; 2],
    /// Whether a short block that each document has once is one wherever it
    /// stands ([`moves::known`]). To say that such a one moved is too much of
    /// a title that another is in the place of; to follow what is on it is
    /// not.
    follows: bool,
    /// How many times a comparison was cut ([`super::diff::Aligned::cuts`]).
    cuts: usize,
}

/// Two documents read into words, compared: their text, and the lines that stand
/// on their pages. To follow what is on the text of the old one, `own` says of
/// pages that share no text which are one.
fn compared<'a>(
    lexicon: &'a Lexicon,
    old: &'a Reading,
    new: &'a Reading,
    own: Option<&OwnLines>,
) -> (Compared<'a>, Furniture) {
    let mut compared = Compared::of(lexicon, old, new);
    compared.follows = own.is_some();
    let mut spans = compared.part_moved();
    if let Some(own) = own {
        spans = Spans::with_own(spans, own);
    }
    let mut furniture = Furniture::of(lexicon, old, new, spans);
    compared.part_margins(&furniture);
    compared.part_lines(&furniture);
    furniture.leave(&compared.taken);
    (compared, furniture)
}

/// The changes between two documents read into words, and how many times a
/// comparison of theirs was cut.
pub(super) fn changes(
    lexicon: &Lexicon,
    old: &Reading,
    new: &Reading,
) -> (Vec<ComparisonChange>, usize) {
    let (mut compared, furniture) = compared(lexicon, old, new, None);
    let mut out = compared.changes();
    out.extend(furniture.changes(lexicon, old, new, &mut compared.cuts));
    (out, compared.cuts)
}

/// Where a word of the old document is in the new one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found {
    /// Its number there.
    pub(super) word: usize,
    /// The part of the comparison that it was found in: what one part has of
    /// both documents is in one order in the two.
    pub(super) part: u32,
}

/// Words of the old document that the new one has others in the place of.
pub(super) struct Instead {
    pub(super) old: Vec<usize>,
    pub(super) new: Vec<usize>,
    /// The part of the comparison they are of.
    pub(super) part: u32,
}

/// What became of the words of the old document.
pub(super) struct Fates {
    /// For each, where the new one has it.
    pub(super) to: Vec<Option<Found>>,
    pub(super) instead: Vec<Instead>,
    /// The part that is the lines which stand on the pages. Every one before it
    /// is of the text.
    pub(super) standing: u32,
    /// What of those lines is their page's own.
    pub(super) own: OwnLines,
    /// How many times a comparison was cut.
    pub(super) cuts: usize,
}

/// What became of each word of the old one of two documents read into words, as
/// [`changes`] has it, but that a short block is known by its words
/// ([`moves::known`]), and a page without text by a line of its own
/// ([`OwnLines`]).
pub(super) fn fates(lexicon: &Lexicon, old: &Reading, new: &Reading) -> Fates {
    let own = OwnLines::of(lexicon, old, new);
    let (mut compared, furniture) = compared(lexicon, old, new, Some(&own));
    let mut out = Fates {
        to: vec![None; old.words.len()],
        instead: Vec::new(),
        standing: 0,
        own,
        cuts: 0,
    };
    let flows = compared.flows.iter().map(|strand| (strand, false));
    let apart = compared.apart.iter().map(|apart| (&apart.strand, true));
    for (strand, apart) in flows.chain(apart) {
        let part = out.standing;
        for run in &strand.runs {
            out.find((0..run.len).map(|by| (run.old + by, run.new + by)), part);
        }
        for (olds, news) in gaps(&strand.runs, &strand.old, &strand.new) {
            // Where the two share nothing, nothing is in the place of anything.
            if strand.runs.is_empty() {
                break;
            }
            let [old, new] = compared.left([&olds, &news], apart);
            out.replace(old, new, part);
        }
        out.standing += 1;
    }
    let part = out.standing;
    let (kept, instead) = furniture.fates([old, new], &mut compared.cuts);
    out.find(kept.into_iter(), part);
    for (old, new) in instead {
        out.replace(old, new, part);
    }
    out.cuts = compared.cuts;
    out
}

impl Fates {
    /// Notes that each pair of `words` is one word of the old document and of
    /// the new, in the part `part`.
    fn find(&mut self, words: impl Iterator<Item = (usize, usize)>, part: u32) {
        for (old, word) in words {
            if let Some(slot) = self.to.get_mut(old) {
                *slot = Some(Found { word, part });
            }
        }
    }

    /// Notes that `new` are in the place of `old`, where there are any of both.
    fn replace(&mut self, old: Vec<usize>, new: Vec<usize>, part: u32) {
        if !old.is_empty() && !new.is_empty() {
            self.instead.push(Instead { old, new, part });
        }
    }
}

/// What a comparison of `old` and `new` that was cut `cuts` times could not
/// promise.
pub(super) fn warnings([old, new]: [&Reading; 2], cuts: usize) -> Vec<CompareWarning> {
    let mut warnings = Vec::new();
    if cuts > 0 {
        warnings.push(CompareWarning::NotTheFewest { cuts });
    }
    for (read, document) in [(old, ComparedDocument::Old), (new, ComparedDocument::New)] {
        let page = read.unread;
        warnings.extend(page.map(|page| CompareWarning::TooManyWords { document, page }));
    }
    warnings
}

impl<'a> Compared<'a> {
    fn of(lexicon: &'a Lexicon, old: &'a Reading, new: &'a Reading) -> Compared<'a> {
        let readings = [old, new];
        let taken = readings.map(|reading| vec![false; reading.words.len()]);
        let mut cuts = 0usize;
        Compared {
            lexicon,
            readings,
            flows: flows(readings, &taken, &mut cuts),
            apart: Vec::new(),
            taken,
            follows: false,
            cuts,
        }
    }

    /// Compares the words `words` of the two documents by themselves, apart
    /// from the flows they are in.
    fn part(&mut self, words: [&Range<usize>; 2], moved: bool) {
        for (taken, words) in self.taken.iter_mut().zip(words) {
            taken.get_mut(words.clone()).unwrap_or_default().fill(true);
        }
        let ([old, new], [olds, news]) = (self.readings, words);
        let strand = Strand::alone((old, olds), (new, news), &mut self.cuts);
        self.apart.push(Apart { strand, moved });
    }

    /// Which pages have each other's text, as the words the flows share say
    /// and, for a page that has none of those, the words compared apart.
    fn spans(&self) -> [Spans; 2] {
        let kept = self.flows.iter().flat_map(|strand| &strand.runs);
        let apart = self.apart.iter().flat_map(|apart| &apart.strand.runs);
        Spans::both(self.readings, kept, apart)
    }

    /// Compares the stretches of the flows that stand in two places, or in
    /// two flows, by themselves, and the flows again without them. Answers
    /// with which pages have each other's text.
    fn part_moved(&mut self) -> [Spans; 2] {
        let spans = self.spans();
        let stretches = self.somewhere_else(&spans);
        if stretches.is_empty() {
            return spans;
        }
        // The flows' own cuts were of a comparison that is not the last.
        self.cuts = 0;
        for stretch in &stretches {
            let moved = !is_note_or_text(self.readings, stretch, &spans);
            self.part([&stretch.old, &stretch.new], moved);
        }
        self.flows = flows(self.readings, &self.taken, &mut self.cuts);
        for (flow, strand) in FLOWS.into_iter().zip(&self.flows) {
            let placed = strand.in_place(self.readings).runs;
            still(flow, &placed, &stretches, &mut self.apart);
        }
        self.spans()
    }

    /// The stretches of the flows that are one text in two places, or that the
    /// two documents have in two flows, as far as the flows compared leave
    /// them changed.
    fn somewhere_else(&self, spans: &[Spans; 2]) -> Vec<Stretch> {
        let [old, new] = self.readings;
        let (mut olds, mut news) = (Vec::new(), Vec::new());
        for (flow, strand) in FLOWS.into_iter().zip(&self.flows) {
            let [gone, come] = strand.in_place(self.readings).parts(flow);
            olds.extend(gone);
            news.extend(come);
        }
        let mut found = moves::paired((old, &olds), (new, &news), |_, _| true);
        found.retain(|stretch| {
            is_note_or_text(self.readings, stretch, spans)
                || stretch.is_enough(old, new, self.lexicon)
        });
        if self.follows {
            let known = moves::known(self.readings, self.lexicon);
            let known = known.into_iter().filter(|one| {
                let mut found = found.iter();
                !self.has_together(one) && !found.any(|other| one.meets(other))
            });
            let known: Vec<Stretch> = known.collect();
            found.extend(known);
            crate::sort::by_key(&mut found, |stretch| stretch.old.start);
        }
        found
    }

    /// Whether the flows compared have more than half of the words of a
    /// stretch where it says that they are.
    fn has_together(&self, stretch: &Stretch) -> bool {
        let there = |at: &usize| {
            let mut strands = self.flows.iter();
            let there = strands.find_map(|strand| strand.there(*at));
            there.is_some_and(|there| stretch.new.contains(&there))
        };
        2 * stretch.old.clone().filter(there).count() > stretch.old.len()
    }

    /// The blocks that stand on one page of the old document or of the new one
    /// and on no page that has its page's text, and are compared with nothing
    /// yet.
    fn lines(&self, new: bool, furniture: &Furniture) -> Vec<Range<usize>> {
        let side = usize::from(new);
        let mut blocks = furniture.blocks(side, self.readings[side], self.lexicon);
        blocks.retain(|block| self.is_free(side, block));
        blocks
    }

    /// Whether none of the words `words` is compared apart from the flows.
    fn is_free(&self, side: usize, words: &Range<usize>) -> bool {
        let taken = self.taken[side].get(words.clone());
        taken.is_some_and(|taken| !taken.contains(&true))
    }

    /// Compares by themselves the blocks that one document reads as lines that
    /// stand on a page and the other has in its text, in the same place.
    fn part_margins(&mut self, furniture: &Furniture) {
        for new in [false, true] {
            let blocks = self.lines(new, furniture);
            // What was moved, by where the text goes on past its start and
            // its end.
            let mut beside: BTreeMap<usize, Vec<(usize, bool)>> = BTreeMap::new();
            for Apart { strand, .. } in &self.apart {
                let (here, there) = strand.sides(new);
                beside
                    .entry(here.start)
                    .or_default()
                    .push((there.start, false));
                beside.entry(here.end).or_default().push((there.end, true));
            }
            for block in blocks {
                let at = self.readings[usize::from(new)].stands_at(&block);
                let beside = beside.get(&at).map_or(&[][..], Vec::as_slice);
                let Some(words) = self.in_its_place(new, &block, at, beside) else {
                    continue;
                };
                let words = if new {
                    [&words, &block]
                } else {
                    [&block, &words]
                };
                self.part(words, false);
            }
        }
    }

    /// The words of the other document's text that are the block `block` of
    /// this one, which stands on a page where the word `at` of the text does:
    /// that stand between the same words of both, or beside what moved with
    /// it, as `beside` says, at whose end or before whose start; and more than
    /// half of whose, and of its own, the two share.
    fn in_its_place(
        &self,
        new: bool,
        block: &Range<usize>,
        at: usize,
        beside: &[(usize, bool)],
    ) -> Option<Range<usize>> {
        let (here, there) = (usize::from(new), usize::from(!new));
        let text = &self.flows[0];
        let mut places = vec![text.gap(at, new).1];
        for (at, after) in beside {
            let (gap, _) = text.gap(*at, !new);
            places.push(if *after { *at..gap.end } else { gap.start..*at });
        }
        // The words at either end of such a place, as many as the block has,
        // or all of them where they are not more than twice as many.
        let (most, taken) = (block.len(), &self.taken[there]);
        let free = |at: &usize| taken.get(*at) == Some(&false);
        let mut found: Vec<Range<usize>> = Vec::new();
        for place in places {
            let all = 2 * most;
            let first = place.clone().take(all).take_while(free).count();
            let last = place.clone().rev().take(all).take_while(free).count();
            for words in [
                place.start..place.start + first,
                place.start..place.start + first.min(most),
                place.end - last..place.end,
                place.end - last.min(most)..place.end,
            ] {
                if !words.is_empty() && !found.contains(&words) {
                    found.push(words);
                }
            }
        }
        let keys = self.readings[here].keys(block);
        let mut best: Option<(usize, Range<usize>)> = None;
        for words in found {
            let runs = align(&self.readings[there].keys(&words), &keys).runs;
            let shared = runs.iter().map(|run| run.len).sum::<usize>();
            let more = best.as_ref().is_none_or(|(most, _)| shared > *most);
            if more && 2 * shared > words.len().max(block.len()) {
                best = Some((shared, words));
            }
        }
        best.map(|(_, words)| words)
    }

    /// Compares by themselves the blocks that only one of the two documents
    /// reads as lines that stand on a page, and the ones both do that stand on
    /// another page.
    ///
    /// Such a block shares no word with the other document's flow, and is a
    /// line of one page alone: what stands on many is no block of the text.
    fn part_lines(&mut self, furniture: &Furniture) {
        let [old, new] = self.readings;
        let parts = [false, true].map(|is_new| {
            let side = usize::from(is_new);
            let mut parts: Vec<Part> = Vec::new();
            for (flow, strand) in FLOWS.into_iter().zip(&self.flows) {
                let (words, kept) = strand.side(is_new);
                let blocks = blocks_changed(self.readings[side], self.lexicon, &words, kept);
                let blocks = blocks.into_iter().filter(|block| self.is_free(side, block));
                parts.extend(blocks.map(|words| Part::of(flow, words)));
            }
            let lines = self.lines(is_new, furniture).into_iter();
            parts.extend(lines.map(|words| Part::of(Flow::Aside, words)));
            parts
        });
        let stands = |a: Flow, b: Flow| a == Flow::Aside || b == Flow::Aside;
        for stretch in moves::paired((old, &parts[0]), (new, &parts[1]), stands) {
            let words = [&stretch.old, &stretch.new];
            let pages = old.page(words[0].start).zip(new.page(words[1].start));
            let there = pages.is_none_or(|(page, other)| furniture.is_page(page, other));
            let lines = stretch.flows == (Flow::Aside, Flow::Aside);
            if lines && there {
                // Compared with the lines of the page that has its page's
                // text.
                continue;
            }
            // Two margins that the same words of the text are at.
            let (_, place) = self.flows[0].gap(old.stands_at(words[0]), false);
            let at = new.stands_at(words[1]);
            let there = there || (lines && (place.start..=place.end).contains(&at));
            if there || stretch.is_enough(old, new, self.lexicon) {
                self.part(words, !there);
            }
        }
    }

    /// The changes of the flows and of what is compared apart from them, in
    /// the new document's order.
    fn changes(&self) -> Vec<ComparisonChange> {
        let [old, new] = self.readings;
        let mut found: Vec<(At, ComparisonChange)> = Vec::new();
        for strand in &self.flows {
            self.edits(strand, false, &mut found);
            self.formats(strand, &mut found);
        }
        for Apart { strand, moved } in &self.apart {
            if *moved {
                let words = |words: &Range<usize>| words.clone().collect::<Vec<usize>>();
                let change = ComparisonChange {
                    class: ChangeClass::Move,
                    old: side(old, self.lexicon, &words(&strand.old)),
                    new: side(new, self.lexicon, &words(&strand.new)),
                };
                found.push(((strand.new.start, Stands::Around, strand.old.start), change));
            }
            self.edits(strand, true, &mut found);
            self.formats(strand, &mut found);
        }
        crate::sort::by_key(&mut found, |(at, _)| *at);
        found.into_iter().map(|(_, change)| change).collect()
    }

    /// What of the words of the two documents at `words` a strand compares: all
    /// of them in one compared `apart` from the flows, and in a flow the ones
    /// not taken.
    fn left(&self, words: [&Range<usize>; 2], apart: bool) -> [Vec<usize>; 2] {
        let left = |words: &Range<usize>, taken: &[bool]| -> Vec<usize> {
            let free = |at: &usize| apart || taken.get(*at) != Some(&true);
            words.clone().filter(free).collect()
        };
        let ([olds, news], [gone, come]) = (words, &self.taken);
        [left(olds, gone), left(news, come)]
    }

    /// Adds what was deleted, inserted and replaced in `strand`: one compared
    /// `apart` from the flows, or a flow.
    fn edits(&self, strand: &Strand, apart: bool, found: &mut Vec<(At, ComparisonChange)>) {
        let [old, new] = self.readings;
        for (olds, news) in gaps(&strand.runs, &strand.old, &strand.new) {
            let [a, b] = self.left([&olds, &news], apart);
            let (class, stands) = match (a.first(), b.first()) {
                (None, None) => continue,
                (None, Some(_)) => (ChangeClass::Insert, Stands::Here),
                (Some(_), Some(_)) => (ChangeClass::Replace, Stands::Here),
                (Some(_), None) if !apart => (ChangeClass::Delete, Stands::Before),
                (Some(_), None) if news.start == strand.new.end => {
                    (ChangeClass::Delete, Stands::Last)
                }
                (Some(_), None) => (ChangeClass::Delete, Stands::Here),
            };
            let mut change = ComparisonChange {
                class,
                old: side(old, self.lexicon, &a),
                new: side(new, self.lexicon, &b),
            };
            if a.is_empty() {
                change.old.place = place(old, &olds, &strand.old);
            }
            if b.is_empty() {
                change.new.place = place(new, &news, &strand.new);
            }
            let first = |words: &[usize], gap: &Range<usize>| *words.first().unwrap_or(&gap.start);
            found.push(((first(&b, &news), stands, first(&a, &olds)), change));
        }
    }

    /// Adds what is set another way of the words `strand` shares.
    fn formats(&self, strand: &Strand, found: &mut Vec<(At, ComparisonChange)>) {
        let [old, new] = self.readings;
        let formats = &self.lexicon.formats;
        let words = |run: &Run| {
            let (a, b) = (run.old, run.new);
            (0..run.len).map(move |by| (a + by, b + by))
        };
        let pairs = strand.runs.iter().flat_map(words);
        let pairs = pairs.filter_map(|at| {
            let (a, b) = old.words.get(at.0).zip(new.words.get(at.1))?;
            Some((at, (a.format, b.format)))
        });
        for reset in formats.reset(pairs) {
            let first = |words: &[usize]| words.first().copied().unwrap_or_default();
            let at = (first(&reset.new), Stands::Here, first(&reset.old));
            let (a, b) = (
                side(old, self.lexicon, &reset.old),
                side(new, self.lexicon, &reset.new),
            );
            found.push((at, formats.change(&reset, a, b)));
        }
    }
}

/// Where a change stands among the others: its first word in the new document,
/// or, for a deletion, the first word after it, with how it stands to that,
/// and its first word in the old document.
type At = (usize, Stands, usize);

/// How a change stands to a word of the new document, in the order of those
/// that stand to one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stands {
    /// The last of a stretch that moved, which ends just before the word.
    Last,
    /// Just before the word, and before whatever moved there.
    Before,
    /// A stretch that moved, which the word begins.
    Around,
    /// At the word, in whatever moved there.
    Here,
}

/// Has the stretches of `flow` that stand in one place in both documents be no
/// moves, `placed` being what the flow has in its place without them; `apart`
/// holds each of `stretches` in their order.
///
/// A stretch stands in one place where as much of what is in its place is
/// before it in the one document as in the other, and of several of which the
/// same holds as many as are in one order.
fn still(flow: Flow, placed: &[Run], stretches: &[Stretch], apart: &mut [Apart]) {
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for stretch in stretches.iter().filter(|s| s.flows == (flow, flow)) {
        let before = placed.partition_point(|run| run.old < stretch.old.start);
        if before == placed.partition_point(|run| run.new < stretch.new.start) {
            let starts = (stretch.old.start, stretch.new.start);
            pairs.extend(
                u32::try_from(starts.0)
                    .ok()
                    .zip(u32::try_from(starts.1).ok()),
            );
        }
    }
    // In the old document's order, as `stretches` are.
    let mut kept = longest_chain(&pairs).into_iter().peekable();
    for (stretch, apart) in stretches.iter().zip(apart) {
        let start = u32::try_from(stretch.old.start).ok();
        if kept.next_if(|(old, _)| Some(*old) == start).is_some() {
            apart.moved = false;
        }
    }
}

/// Whether a stretch that is of the text in the one document and a note in the
/// other stands where it did, read two ways: it is the last of the text on its
/// page, as a note at its foot is, on pages that have each other's text.
fn is_note_or_text([old, new]: [&Reading; 2], stretch: &Stretch, spans: &[Spans; 2]) -> bool {
    let last = |reading: &Reading, words: &Range<usize>| {
        let page = words.end.checked_sub(1).and_then(|at| reading.page(at));
        let next = Some(words.end).filter(|at| *at < reading.flow(Flow::Body).end);
        page.is_some() && next.and_then(|at| reading.page(at)) != page
    };
    let foot = match stretch.flows {
        (Flow::Body, Flow::Notes) => last(old, &stretch.old),
        (Flow::Notes, Flow::Body) => last(new, &stretch.new),
        _ => false,
    };
    let pages = old.page(stretch.old.start).zip(new.page(stretch.new.start));
    foot && pages.is_some_and(|(page, other)| spans[0].holds(page, other))
}

/// A change's side: the words `words`.
fn side(reading: &Reading, lexicon: &Lexicon, words: &[usize]) -> ChangeSide {
    ChangeSide {
        text: reading.text(words, lexicon),
        regions: reading.regions(words),
        ..ChangeSide::default()
    }
}

/// Where words that a document has not would stand in the gap `gap` of its
/// words `all`.
fn place(reading: &Reading, gap: &Range<usize>, all: &Range<usize>) -> Option<ChangeRegion> {
    let before = gap.start.checked_sub(1).filter(|at| *at >= all.start);
    let after = Some(gap.end).filter(|at| *at < all.end);
    let before = before.and_then(|at| reading.edge(at, true));
    before.or_else(|| reading.edge(after?, false))
}

/// The blocks of `words` that hold a letter and none of the stretches `kept`,
/// which are in order: a block with no letter in it, a number, is too little
/// to know one by.
fn blocks_changed(
    reading: &Reading,
    lexicon: &Lexicon,
    words: &Range<usize>,
    kept: impl Iterator<Item = Range<usize>>,
) -> Vec<Range<usize>> {
    let mut kept = kept.peekable();
    let mut out = Vec::new();
    let mut start = words.start;
    let all = reading.words.get(words.clone()).unwrap_or_default();
    for block in all.chunk_by(|a, b| a.block == b.block) {
        let end = start + block.len();
        while kept.next_if(|run| run.end <= start).is_some() {}
        let whole = kept.peek().is_none_or(|run| run.start >= end);
        if whole && reading.letters(start..end, lexicon) {
            out.push(start..end);
        }
        start = end;
    }
    out
}
