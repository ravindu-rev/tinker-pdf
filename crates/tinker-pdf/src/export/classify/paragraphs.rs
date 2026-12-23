//! Which rows of a page start a paragraph.
//!
//! A page draws rows, and nothing on it says where a paragraph ends. The rest of
//! the document does ([`Measure`]), since a paragraph is told from the next by
//! white space, by its first row set in, or by nothing but that its last row stops
//! short:
//!
//! - A row with **room** left for the first word of the next, up to where the rows
//!   of its column reach, was ended there and not filled.
//! - A row that had none goes on in the next, and the **white** between most of
//!   such pairs is what is between the rows of a paragraph. A row further down than
//!   that starts one.
//! - A row **set in** from the one before it starts one, or where paragraphs hang,
//!   one set out from it. Which it is, the rows after those that had room say; and
//!   where nothing does, a paragraph that has two rows at one place has every row
//!   there, but for its first.
//!
//! What the rows say is heard with that: one that opens with a small letter after
//! one that ends no sentence goes on with it, unless the white between them leaves
//! no doubt.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use super::{lists, most, tenths, Body, Mark, MarkKind, Opens, Setting, MAX_HEADING_ROWS};
use crate::reading_order::BLOCK_SIZE_RATIO;

/// How much more white than there is between the rows of a paragraph is over a row
/// that starts one, as a share of its size, and how much over one that does
/// whatever the two rows say.
const PARTED: f64 = 0.25;
const PARTED_ANYWAY: f64 = 0.5;

/// The most white, as a share of the size, between the rows of a paragraph of a
/// document whose rows never say how much there is.
const UNSAID_WHITE: f64 = 0.5;

/// How far in a row that is set in starts, as a share of its size: as far as a block
/// of a page's text is cut at (`TextOptions`, option 9).
const SET_IN: f64 = 1.0;

/// How near each other two rows start that start at one place, as a share of the
/// size.
pub(super) const NEAR: f64 = 0.5;

/// How a row begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// It goes on with the row before it.
    Goes,
    /// It starts a paragraph.
    Paragraph,
    /// It starts an item of a list, with its mark.
    Item,
}

/// How far the rows of a column reach, those of the size that the most of them are
/// set at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Reach {
    /// Where the first of them starts.
    from: f64,
    /// Where they end: the furthest that two do, to within the size of a row, or
    /// three times as many as go past it; or where no two do, that one does.
    to: f64,
    /// How many do.
    ends: usize,
}

impl Reach {
    fn of(rows: &[&Setting]) -> Reach {
        let mut sizes: BTreeMap<u32, usize> = BTreeMap::new();
        for row in rows {
            *sizes.entry(tenths(row.size)).or_default() += 1;
        }
        let size = most(sizes.into_iter()).map_or(0.0, |size| f64::from(size) / 10.0);
        let rows = rows.iter().filter(|row| of_a_size(row.size, size));
        let from = rows.clone().map(|row| row.from);
        let mut ends: Vec<(f64, f64)> = rows.map(|row| (row.to, row.size)).collect();
        crate::sort::by(&mut ends, |a, b| b.0.total_cmp(&a.0));
        let mut there = ends.iter().enumerate().map(|(past, (to, size))| {
            let after = ends.partition_point(|(other, _)| *other >= to - size);
            (*to, past, after.saturating_sub(past))
        });
        let shared = there.find(|(_, past, there)| *there >= 2 && *there >= 3 * past);
        let alone = ends.first().map(|(to, _)| (*to, 0, 1));
        let (to, _, ends) = shared.or(alone).unwrap_or_default();
        Reach {
            from: from.fold(f64::INFINITY, f64::min),
            to,
            ends,
        }
    }

    /// Whether so many rows end there that there is where a column does.
    fn is_sure(&self) -> bool {
        self.ends > 2
    }

    /// Has each of `few`, by its number, end where the least of the `sure` ones does
    /// that it lies in, all of it to within `near`: what a page has few rows of is as
    /// wide as the column it is in is on the others.
    fn agree(few: &mut [(usize, Reach)], mut sure: Vec<Reach>, near: f64) {
        crate::sort::by(&mut sure, |a, b| a.to.total_cmp(&b.to));
        let starts = sure.iter().map(|reach| reach.from).enumerate();
        let mut starts: Vec<(usize, f64)> = starts.collect();
        crate::sort::by(&mut starts, |a, b| a.1.total_cmp(&b.1));
        crate::sort::by(few, |a, b| a.1.from.total_cmp(&b.1.from));
        // Those that start where the last of `few` does or before it, the ones that
        // end first in front.
        let mut open: BTreeSet<usize> = BTreeSet::new();
        let mut starts = starts.into_iter().peekable();
        for (_, reach) in few {
            while let Some((rank, _)) = starts.next_if(|(_, from)| *from <= reach.from + near) {
                open.insert(rank);
            }
            let past = sure.partition_point(|other| other.to < reach.to - near);
            let other = open.range(past..).next().and_then(|rank| sure.get(*rank));
            if let Some(other) = other {
                (reach.to, reach.ends) = (other.to.max(reach.to), other.ends);
            }
        }
    }
}

/// What the rows of a document say of how its paragraphs are set.
#[derive(Clone, Debug, Default)]
pub(crate) struct Measure {
    /// How far the rows of each flow and of each edge reach, by its number, and which
    /// of those have a row that was filled, by the one under it that goes on.
    reach: BTreeMap<usize, Reach>,
    filled: BTreeSet<usize>,
    /// The white between two rows of a paragraph, as a share of their size, by
    /// that in tenths of a point, and where a size does not say.
    white: BTreeMap<u32, f64>,
    any_white: f64,
    /// How many more paragraphs have their first row set in than have the others,
    /// and how far in most such rows start, in the page's units.
    set_in: i64,
    first_in: Option<f64>,
    /// How many more items of lists have the row under their first start where their
    /// text does than have it start where their mark does.
    hung: i64,
    body: Option<Body>,
}

/// An item of a list that rows are read in.
struct Hang {
    kind: MarkKind,
    /// Where its mark starts and where its text does.
    mark: f64,
    text: f64,
    /// Whether a row under the first starts where the text does, in it or in one of
    /// its list before it.
    hangs: bool,
}

impl Measure {
    /// What `rows` say, those of a document whose text is set as `body` says, in
    /// the order they are read: each of `runs` is rows of one flow with nothing
    /// between them, and the rows of each flow of `held` may end there whatever they
    /// say, for they are in the cell of a table. The numbers among them that a list
    /// has beside each other are each the mark of an item ([`lists::pair`]).
    pub(crate) fn of(
        rows: &mut [Setting],
        runs: &[Range<usize>],
        body: Option<Body>,
        held: &BTreeMap<usize, f64>,
    ) -> Measure {
        let mut out = Measure {
            body,
            ..Measure::default()
        };
        out.reach(rows, runs, held);
        lists::pair(rows, &out);

        let runs = runs.iter().filter_map(|run| rows.get(run.clone()));
        let runs: Vec<Vec<&Setting>> = runs.map(|run| run.iter().collect()).collect();
        // How many rows that go on have each white under them, in twentieths of
        // their size.
        let mut sizes: BTreeMap<u32, BTreeMap<i64, usize>> = BTreeMap::new();
        let mut all: BTreeMap<i64, usize> = BTreeMap::new();
        let mut least = UNSAID_WHITE;
        for pair in runs.iter().flat_map(|run| run.windows(2)) {
            let [above, below] = pair else { continue };
            if !alike(above, below) {
                continue;
            }
            let white = white(above, below);
            least = least.min(white);
            if below.opens != Opens::High && !out.room(above, below, 0.0) {
                let step = (white * 20.0).round() as i64;
                let size = sizes.entry(tenths(above.size)).or_default();
                *size.entry(step).or_default() += 1;
                *all.entry(step).or_default() += 1;
            }
        }
        let usual = |counts: BTreeMap<i64, usize>| most(counts.into_iter());
        let usual = |counts| usual(counts).map(|step| step as f64 / 20.0);
        out.any_white = usual(all).unwrap_or(least);
        for (size, counts) in sizes {
            out.white.extend(usual(counts).map(|white| (size, white)));
        }

        for run in &runs {
            for (row, start) in (1..).zip(out.cut(run)) {
                let under = run.get(row).filter(|_| start.0 == Start::Item);
                let first = run.get(row - 1).filter(|_| under.is_some());
                let mark = first.and_then(|first| Some((first, first.mark.as_ref()?)));
                let (Some((first, mark)), Some(under)) = (mark, under) else {
                    continue;
                };
                if under.mark.is_none() && goes_on(first, under) && !out.parted(first, under) {
                    let hung = under.from >= mark.text - NEAR * first.size;
                    out.hung += if hung { 1 } else { -1 };
                }
            }
        }

        let mut insets: BTreeMap<i64, usize> = BTreeMap::new();
        for run in &runs {
            for stretch in stretches(&out.cut(run)) {
                let rows = run.get(stretch).unwrap_or_default();
                for (turn, row) in out.turns(rows, &out.depths(rows)) {
                    out.set_in += turn;
                    if turn > 0 {
                        *insets.entry(out.inset(row).round() as i64).or_default() += 1;
                    }
                }
            }
        }
        out.first_in = most(insets.into_iter()).map(|inset| inset as f64);
        out
    }

    /// Finds how far the rows of each flow and of each edge reach: `runs` and `held`
    /// are [`Measure::of`]'s.
    fn reach(&mut self, rows: &[Setting], runs: &[Range<usize>], held: &BTreeMap<usize, f64>) {
        let mut own: BTreeMap<usize, Vec<&Setting>> = BTreeMap::new();
        let mut flows: BTreeSet<usize> = BTreeSet::new();
        for row in rows {
            own.entry(row.flow).or_default().push(row);
            flows.insert(row.flow);
            if row.edge != row.flow {
                own.entry(row.edge).or_default().push(row);
            }
        }
        for (number, rows) in own {
            let mut reach = Reach::of(&rows);
            if let Some(to) = held.get(&number) {
                (reach.to, reach.ends) = (reach.to.max(*to), usize::MAX);
            }
            self.reach.insert(number, reach);
        }
        for run in runs {
            for pair in rows.get(run.clone()).unwrap_or_default().windows(2) {
                let [above, below] = pair else { continue };
                // One that opens with a letter of no case says it with another.
                let goes = match below.opens {
                    Opens::Low => true,
                    Opens::Even => self.edge(above).ends > 1,
                    Opens::High => false,
                };
                if goes && !above.ends && alike(above, below) && !self.room(above, below, 0.0) {
                    self.filled.insert(above.edge);
                }
            }
        }
        let sure = flows.iter().filter(|flow| !held.contains_key(flow));
        let sure = sure.filter_map(|flow| self.reach.get(flow));
        let sure: Vec<Reach> = sure.filter(|reach| reach.is_sure()).copied().collect();
        let few = flows.iter().filter(|flow| !self.filled.contains(flow));
        let few = few.filter_map(|flow| Some((*flow, *self.reach.get(flow)?)));
        let mut few: Vec<(usize, Reach)> = few.filter(|(_, reach)| !reach.is_sure()).collect();
        let size = self.body.map_or(0.0, |body| f64::from(body.size) / 10.0);
        Reach::agree(&mut few, sure, NEAR * size);
        self.reach.extend(few);
    }

    /// The size, in tenths of a point, of the heading each of `paragraphs` is, which
    /// are read one after another, empty where something else is: none for one that
    /// opens with a bullet, or with a number right after or right before a heading
    /// that has the one before it or the one after, for the two are items of a list.
    pub(crate) fn headings(&self, paragraphs: &[Vec<&Setting>]) -> Vec<Option<u32>> {
        let size = |rows: &Vec<&Setting>| self.body.and_then(|body| body.heading(rows));
        let sizes: Vec<Option<u32>> = paragraphs.iter().map(size).collect();
        let mark = |at: usize| {
            let first = paragraphs.get(at).and_then(|rows| rows.first())?;
            first
                .mark
                .as_ref()
                .filter(|_| sizes.get(at).copied().flatten().is_some())
        };
        let is_item = |at: usize| {
            let Some(own) = mark(at) else { return false };
            let before = at.checked_sub(1).and_then(mark);
            own.aside
                || own.kind == MarkKind::Bullet
                || before.is_some_and(|before| before.is_before(own))
                || mark(at + 1).is_some_and(|after| own.is_before(after))
        };
        let sizes = sizes.iter().enumerate();
        sizes
            .map(|(at, size)| size.filter(|_| !is_item(at)))
            .collect()
    }

    /// How much further along the rows of the flow `to` start than those of `from`.
    pub(super) fn turned(&self, from: usize, to: usize) -> f64 {
        let start = |flow: usize| self.reach.get(&flow).map_or(0.0, |reach| reach.from);
        start(to) - start(from)
    }

    /// How far in from the rows that start first in its flow `row` does.
    fn inset(&self, row: &Setting) -> f64 {
        row.from - self.reach.get(&row.flow).map_or(0.0, |reach| reach.from)
    }

    /// Whether `row`, which opens with `mark`, is as the first row of what somebody
    /// says is: it opens with a dash, just where the paragraphs of a document that
    /// sets their first rows in start.
    pub(super) fn is_first_of_talk(&self, row: &Setting, mark: &Mark) -> bool {
        let inset = self.inset(row);
        let there = self
            .first_in
            .is_some_and(|in_| (inset - in_).abs() <= NEAR * row.size);
        mark.kind == MarkKind::Dash && !mark.aside && self.set_in > 0 && there
    }

    fn edge(&self, row: &Setting) -> Reach {
        self.reach.get(&row.edge).copied().unwrap_or_default()
    }

    /// How each of `rows` begins, one flow's with nothing between them: the first
    /// starts a paragraph or an item.
    pub(crate) fn starts(&self, rows: &[&Setting]) -> Vec<Start> {
        let cut = self.cut(rows);
        let mut out: Vec<Start> = cut.iter().map(|(start, _)| *start).collect();
        for stretch in stretches(&cut) {
            let own = rows.get(stretch.clone()).unwrap_or_default();
            let larger = |row: &&Setting| self.body.is_some_and(|body| body.is_under(&row.letters));
            // The rows of a heading end where it reads best.
            if own.len() <= MAX_HEADING_ROWS && own.iter().all(larger) {
                continue;
            }
            let depths = self.depths(own);
            let turns = self.turns(own, &depths).into_iter();
            let first = match turns.map(|(turn, _)| turn).sum::<i64>() {
                0 => self.set_in,
                own => own,
            };
            // How many rows of the paragraph so far are set in, and how many are not.
            let (mut deep, mut flush) = (0usize, 0usize);
            let pairs = own.windows(2).zip(depths.windows(2));
            for (at, pair) in (stretch.start + 1..).zip(pairs) {
                let ([above, row], [(over, short), (under, _)]) = pair else {
                    continue;
                };
                deep += usize::from(*over);
                flush += usize::from(!over);
                let turns = match (over, under) {
                    (false, true) => first > 0 || flush > 1,
                    (true, false) => first < 0 || deep > 1,
                    // The first row of one after the only row of another.
                    (true, true) => first > 0 && deep + flush == 1 && *short == 0.0 && above.ends,
                    (false, false) => false,
                };
                let goes = goes_on(above, row) && !self.room(above, row, *short);
                if turns && !goes || self.ended(above, row, *short) {
                    (deep, flush) = (0, 0);
                    if let Some(start) = out.get_mut(at) {
                        *start = Start::Paragraph;
                    }
                }
            }
        }
        out
    }

    /// Whether `row`, the first of a flow or the first after what stands between,
    /// goes on with the paragraph that was read before it, which has `first` for its
    /// first row and `rows` for its last ones: `beside` where nothing but notes is
    /// between.
    pub(crate) fn goes_over(
        &self,
        first: &Setting,
        rows: &[&Setting],
        row: &Setting,
        beside: bool,
    ) -> bool {
        let Some(above) = rows.last() else {
            return false;
        };
        let filled = !self.room(above, row, self.short(rows));
        if !(filled && alike(above, row)) || above.parts || row.mark.is_some() {
            return false;
        }
        let sure = self.edge(above).is_sure();
        if goes_on(above, row) {
            return sure || self.filled.contains(&above.edge);
        }
        // Where the rows of the paragraph start that are not its first.
        let hang = match &first.mark {
            _ if rows.len() > 1 => above.from,
            Some(mark) => mark.text,
            None => above.from - self.inset(above),
        };
        let turned = self.turned(above.flow, row.flow);
        let is_there = |from: f64| (row.from - from).abs() <= NEAR * row.size;
        let there = is_there(hang) || is_there(hang + turned);
        beside && there && sure && (!above.ends || self.set_in > 0)
    }

    /// How each of `rows` begins by the white over it, by its mark, and by how the
    /// item it stands under is set; and whether it is in no item.
    fn cut(&self, rows: &[&Setting]) -> Vec<(Start, bool)> {
        let mut out: Vec<(Start, bool)> = Vec::with_capacity(rows.len());
        // The items that are open, each in the one before it, and no more of them than
        // there are lists in one another.
        let mut items: Vec<Hang> = Vec::new();
        let mut above: Option<&Setting> = None;
        for row in rows {
            let near = NEAR * row.size;
            let last = above.replace(row).filter(|above| !self.parted(above, row));
            if let Some(mark) = &row.mark {
                let held = items.iter().rposition(|item| item.mark <= mark.from + near);
                let same = held
                    .and_then(|at| items.get(at))
                    .filter(|item| item.kind == mark.kind && (item.mark - mark.from).abs() <= near);
                let hangs = same.map(|item| item.hangs);
                let starts = |last: &Setting| self.room(last, row, 0.0);
                if mark.is_sure() || hangs.is_some() || last.is_none_or(starts) {
                    let outer = held.map_or(0, |at| at + 1) - usize::from(hangs.is_some());
                    items.truncate(outer.min(lists::MAX_DEPTH));
                    items.push(Hang {
                        kind: mark.kind,
                        mark: mark.from,
                        text: mark.text,
                        hangs: hangs.unwrap_or(false),
                    });
                    out.push((Start::Item, false));
                    continue;
                }
            }
            let back = |item: &Hang| row.from < item.text - near;
            let goes = last.is_some_and(|last| match items.last() {
                Some(item) if back(item) => {
                    let goes = goes_on(last, row) && !self.room(last, row, 0.0);
                    let hangs = item.hangs || self.hung > 0 && !goes;
                    !(hangs || self.ended(last, row, 0.0))
                }
                Some(_) => !self.ended(last, row, 0.0),
                None => true,
            });
            if !goes {
                items.truncate(items.partition_point(|item| !back(item)));
            }
            if let Some(item) = items.last_mut() {
                item.hangs |= !back(item);
            }
            let start = if goes { Start::Goes } else { Start::Paragraph };
            out.push((start, items.is_empty()));
        }
        out
    }

    /// Whether `above` has room at its end for the first word of `below` and the
    /// space before it, where the rows round it end `short` of where the rows of
    /// their flow do.
    fn room(&self, above: &Setting, below: &Setting, short: f64) -> bool {
        self.edge(above).to - short - above.to >= below.word + 0.5 * above.size
    }

    /// How far short of where the rows of their flow end `rows` do, for a quotation is
    /// set in at both sides: where none of them reaches past what they are set in by,
    /// as far as more than two of them do, or else as they are set in.
    fn short(&self, rows: &[&Setting]) -> f64 {
        let inset = rows.iter().map(|row| self.inset(row));
        let inset = inset.fold(f64::INFINITY, f64::min);
        let within = |row: &&Setting| {
            inset >= SET_IN * row.size && row.to <= self.edge(row).to - inset + NEAR * row.size
        };
        let first = rows.first().map(|row| self.edge(row).to);
        let Some(edge) = first.filter(|_| rows.iter().all(within)) else {
            return 0.0;
        };
        let own = Reach::of(rows);
        if own.is_sure() {
            edge - own.to
        } else {
            inset
        }
    }

    /// Whether `above` was ended before `below`, and not filled: there is room for
    /// more, or it is set in parts, each at its own place, or ends a sentence where the
    /// next is.
    fn ended(&self, above: &Setting, below: &Setting, short: f64) -> bool {
        let parts = above.parts || below.parts && above.ends;
        (parts || self.room(above, below, short)) && !goes_on(above, below)
    }

    /// Whether `below` is set apart from `above` by the white between them, or set
    /// otherwise than it is.
    fn parted(&self, above: &Setting, below: &Setting) -> bool {
        let usual = self
            .white
            .get(&tenths(above.size))
            .unwrap_or(&self.any_white);
        let more = white(above, below) - usual;
        let goes = || goes_on(above, below) && !self.room(above, below, 0.0);
        !alike(above, below) || more > PARTED_ANYWAY || more > PARTED && !goes()
    }

    /// Which of `rows`, one flow's with nothing between them, start further in than
    /// the ones that start first, and how far short of where the rows of the flow end
    /// those at the place of each do ([`Measure::short`]), one alone at it aside.
    fn depths(&self, rows: &[&Setting]) -> Vec<(bool, f64)> {
        let from = rows.iter().map(|row| row.from);
        let first = from.fold(f64::INFINITY, f64::min);
        let deep = |row: &Setting| row.from - first >= SET_IN * row.size;
        let mut out = Vec::with_capacity(rows.len());
        for run in rows.chunk_by(|a, b| deep(a) == deep(b)) {
            let alone = run.len() == 1 && rows.len() > 1;
            let short = if alone { 0.0 } else { self.short(run) };
            out.extend(run.iter().map(|row| (deep(row), short)));
        }
        out
    }

    /// Those of `rows`, one flow's with nothing between them, that come after one
    /// with room for more and are set in where it is not, with 1, or are not where it
    /// and those over it are, under one that is not, with -1.
    fn turns<'r>(&self, rows: &[&'r Setting], depths: &[(bool, f64)]) -> Vec<(i64, &'r Setting)> {
        let mut out = Vec::new();
        // How many rows are not set in, of those over the ones that are.
        let mut flush = 0usize;
        let mut before = false;
        for (pair, depths) in rows.windows(2).zip(depths.windows(2)) {
            let ([above, below], [(over, short), (under, _)]) = (pair, depths) else {
                continue;
            };
            if !over {
                flush = if before { 1 } else { flush + 1 };
            }
            before = *over;
            let turn = match (over, under) {
                (false, true) => 1,
                (true, false) if flush == 1 => -1,
                _ => continue,
            };
            if self.room(above, below, *short) {
                out.push((turn, *below));
            }
        }
        out
    }
}

/// The runs of rows in no item, each from one that starts a paragraph to the next
/// that starts anything.
fn stretches(cut: &[(Start, bool)]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (at, (start, free)) in cut.iter().enumerate() {
        match (start, out.last_mut()) {
            (Start::Goes, Some(last)) if *free && last.end == at => last.end = at + 1,
            (Start::Paragraph, _) if *free => out.push(at..at + 1),
            _ => {}
        }
    }
    out
}

/// Whether two rows are set as the rows of one paragraph are: one way, to some six
/// degrees, of a size, and neither a formula apart from the text.
fn alike(a: &Setting, b: &Setting) -> bool {
    let turn = a.along.0 * b.along.0 + a.along.1 * b.along.1;
    turn >= 0.995 && of_a_size(a.size, b.size) && !(a.apart || b.apart)
}

/// Whether two sizes are what the order of a page's text takes for one.
fn of_a_size(a: f64, b: f64) -> bool {
    a.min(b) >= a.max(b) * BLOCK_SIZE_RATIO
}

/// The white between two rows as a share of the size of the first; less than none
/// where they overlap.
fn white(above: &Setting, below: &Setting) -> f64 {
    let white = (above.rise.0 - below.rise.1).max(below.rise.0 - above.rise.1);
    white / above.size.max(f64::MIN_POSITIVE)
}

/// Whether what `below` says goes on from `above`, by its first letter and by how
/// that ends.
fn goes_on(above: &Setting, below: &Setting) -> bool {
    below.opens == Opens::Low && !above.ends
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(ends: &[f64]) -> Reach {
        let rows = ends.iter().map(|to| Setting {
            to: *to,
            ..Setting::row(0, 0.0, "text")
        });
        let rows: Vec<Setting> = rows.collect();
        Reach::of(&rows.iter().collect::<Vec<_>>())
    }

    #[test]
    fn a_column_ends_where_its_rows_agree_that_it_does() {
        let at = |ends: &[f64]| (reach(ends).to, reach(ends).ends);
        assert_eq!(at(&[300.0, 296.0, 200.0, 299.0, 120.0]), (300.0, 3));
        // One that goes past the others says nothing where three do not.
        assert_eq!(at(&[360.0, 300.0, 296.0, 299.0, 120.0]), (300.0, 3));
        assert_eq!(at(&[360.0, 300.0, 296.0, 120.0]), (360.0, 1));
        assert_eq!(at(&[]), (0.0, 0));
        // Nor does one of another size.
        let title = Setting {
            to: 400.0,
            size: 20.0,
            ..Setting::row(0, 0.0, "A title")
        };
        let rows = [
            Setting::row(1, 0.0, "one row"),
            Setting::row(2, 0.0, "one row"),
        ];
        let own = Reach::of(&[&title, &rows[0], &rows[1]]);
        assert_eq!((own.to, own.ends), (42.0, 2));
    }

    #[test]
    fn a_column_of_few_rows_ends_where_the_least_it_lies_in_does() {
        let reach = |(from, to): (f64, f64)| Reach { from, to, ends: 9 };
        let sure = [(60.0, 540.0), (60.0, 290.0), (310.0, 540.0)].map(reach);
        let few = [
            (60.0, 100.0),
            (61.0, 292.0),
            (90.0, 300.0),
            (59.0, 600.0),
            (330.0, 400.0),
            (20.0, 100.0),
        ];
        let mut few = few.map(|(from, to)| (0, Reach { from, to, ends: 1 }));
        Reach::agree(&mut few, sure.to_vec(), 5.0);
        let to = few.map(|(_, reach)| (reach.from, reach.to));
        let wanted = [
            (20.0, 100.0),
            (59.0, 600.0),
            (60.0, 290.0),
            (61.0, 292.0),
            (90.0, 540.0),
            (330.0, 540.0),
        ];
        assert_eq!(to, wanted);
    }

    /// How each of `rows` begins, one under another, each with how far in it starts.
    fn starts(rows: &[(f64, &str)]) -> Vec<Start> {
        let rows = rows.iter().enumerate();
        let mut rows: Vec<Setting> = rows
            .map(|(at, (from, text))| Setting::row(at, *from, text))
            .collect();
        let whole = 0..rows.len();
        let whole = std::slice::from_ref(&whole);
        let measure = Measure::of(&mut rows, whole, None, &BTreeMap::new());
        measure.starts(&rows.iter().collect::<Vec<_>>())
    }

    #[test]
    fn a_first_row_is_set_in_or_after_one_with_room() {
        use Start::{Goes, Item, Paragraph};
        let rows = [
            (0.0, "This row is a full one, and it"),
            (0.0, "goes on, up to here."),
            (18.0, "This is set in, and as is"),
            (0.0, "said, this is no first one. It"),
            (18.0, "Is over, and so is this.!"),
            (0.0, "And so on."),
        ];
        assert_eq!(
            starts(&rows),
            [Paragraph, Goes, Paragraph, Goes, Paragraph, Goes]
        );
        // An item ends where a row starts under its mark, if its rows hang.
        let rows = [
            (0.0, "\u{2022} An item with more in it than"),
            (12.0, "a row, and"),
            (0.0, "\u{2022} another one, which ends with it"),
            (0.0, "And a text after it."),
        ];
        assert_eq!(starts(&rows), [Item, Goes, Item, Paragraph]);
        let rows = [
            (0.0, "\u{2022} An item with more in it than"),
            (0.0, "a row, and"),
            (0.0, "\u{2022} another one, which ends with a"),
            (0.0, "Capital in the row after it."),
        ];
        assert_eq!(starts(&rows), [Item, Goes, Item, Goes]);
    }
}
