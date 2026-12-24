//! The boxes a page's lines make by meeting (`docs/design/form-detection.md`,
//! "Boxes").

use std::collections::BTreeMap;

use super::boxes::{ALIKE, COMB_CELL};
use super::ink::{Ink, Line, LINE_WIDTH};
use super::sweep::{last_holding, Rect};

/// How near the ends of two lines may come, in points and beside their widths, and
/// meet.
const REACH: f64 = 1.0;

/// How far apart, in points, two lines of a net may stand and be at one place of it.
pub(super) const PLACE: f64 = 0.5;

/// How far apart, in points, two edges that are meant to be in line may be.
pub(super) const IN_LINE: f64 = 2.0;

/// The share of a side a line has to run along to be that side.
const SIDE: f64 = 0.9;

/// The smallest side of a box, in points: a smaller one is no square to tick.
pub(super) const SMALLEST: f64 = 5.0;

/// How far past the outermost line of a net, in points, the lines it meets have to end
/// together to have a side left out there: the width of the narrowest place for text.
const LEFT_OUT: f64 = 12.0;

/// How far into a cell a line has to go to be in it, in points: one that goes less far
/// is drawn past the line it ends at.
const INTO: f64 = 2.0;

/// What bounds a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bound {
    /// Lines on its four sides.
    Lines,
    /// Its own colour.
    Ground,
    /// The character it is drawn with.
    Character,
}

/// A rectangle that something bounds on its four sides.
#[derive(Clone, Debug)]
pub(super) struct Cell {
    /// What is inside of its lines.
    pub rect: Rect,
    /// The outer edges of its lines.
    pub outer: Rect,
    pub bound: Bound,
    /// Where lines that begin on its foot or its head and end within it stand.
    pub ticks: Vec<f64>,
    /// Whether another line that meets its own is in it.
    pub crossed: bool,
    /// Whether one of its sides is not drawn: the net it is of ends there.
    pub open: bool,
}

impl Cell {
    /// A box by itself, whose lines, where it has any, take no room.
    pub fn plain(rect: Rect, bound: Bound) -> Cell {
        Cell {
            rect,
            outer: rect,
            bound,
            ticks: Vec::new(),
            crossed: false,
            open: false,
        }
    }
}

/// A line with others standing on it that part it into equal cells, open at their tops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tray {
    pub line: Line,
    /// Where the first of the cells begins and the last one ends, and how many they are.
    pub from: f64,
    pub to: f64,
    pub cells: u32,
    /// The highest any of the others reaches.
    pub top: f64,
}

/// What a line is to the cells and the trays of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    /// No part of any.
    #[default]
    Free,
    /// The line of a tray, or one that stands on it.
    Tray,
    /// In a cell, beginning or ending at its side.
    Within,
    /// A side of a cell.
    Side,
}

/// What the lines of a page make by meeting.
#[derive(Clone, Debug, Default)]
pub(super) struct Nets {
    pub cells: Vec<Cell>,
    pub trays: Vec<Tray>,
    /// What each of [`Ink::flat`] and of [`Ink::upright`] is to them.
    pub flat: Vec<Part>,
    pub upright: Vec<Part>,
    /// How long the longest upright is that each of [`Ink::flat`] meets.
    pub meets: Vec<f64>,
    /// Whether a net was passed over for having more slots than are left to read.
    pub too_large: bool,
}

/// Sets of things that are made one by one.
pub(super) struct Sets(Vec<usize>);

impl Sets {
    pub fn new(len: usize) -> Sets {
        Sets((0..len).collect())
    }

    /// The set `at` is in, by the lowest of its members.
    pub fn of(&mut self, mut at: usize) -> usize {
        while let Some(up) = self.0.get(at).copied().filter(|up| *up != at) {
            // Halve the way as it is gone, so every later one is short.
            let over = self.0.get(up).copied().unwrap_or(up);
            if let Some(slot) = self.0.get_mut(at) {
                *slot = over;
            }
            at = over;
        }
        at
    }

    /// Makes the sets of `a` and `b` one.
    pub fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        if let Some(slot) = self.0.get_mut(a.max(b)) {
            *slot = a.min(b);
        }
    }
}

/// A line of a net, stretched to the lines it meets.
#[derive(Clone, Copy, Debug)]
struct Strand {
    line: Line,
    /// Its place among the page's lines along its axis.
    at: usize,
    from: f64,
    to: f64,
}

/// The nets of `ink`, a point being `pt` units, dividing the page into no more than
/// `slots` slots, which those they do are taken from.
pub(super) fn nets(ink: &Ink, pt: f64, slots: &mut usize) -> Nets {
    let (flat, upright) = (&ink.flat, &ink.upright);
    let reach = REACH * pt;
    let mut sets = Sets::new(flat.len() + upright.len());
    let strand = |(at, line): (usize, &Line)| Strand {
        line: *line,
        at,
        from: line.from,
        to: line.to,
    };
    let mut flats: Vec<Strand> = flat.iter().enumerate().map(strand).collect();
    let mut uprights: Vec<Strand> = upright.iter().enumerate().map(strand).collect();
    // The uprights are in the order of their left edges.
    let edges: Vec<f64> = upright.iter().map(|line| line.lo).collect();
    let mut meets = vec![0.0f64; flat.len() + upright.len()];
    for (h, along) in flats.iter_mut().enumerate() {
        let line = along.line;
        let from = edges.partition_point(|x| *x < line.from - reach - LINE_WIDTH * pt);
        let to = edges.partition_point(|x| *x <= line.to + reach);
        for v in from..to {
            let Some(across) = uprights.get_mut(v) else {
                break;
            };
            let other = across.line;
            if other.hi < line.from - reach
                || line.hi < other.from - reach
                || line.lo > other.to + reach
            {
                continue;
            }
            sets.join(h, flat.len() + v);
            for at in [h, flat.len() + v] {
                if let Some(meets) = meets.get_mut(at) {
                    *meets = meets.max(other.length());
                }
            }
            along.from = along.from.min(other.at());
            along.to = along.to.max(other.at());
            across.from = across.from.min(line.at());
            across.to = across.to.max(line.at());
        }
    }

    let mut groups: BTreeMap<usize, (Vec<Strand>, Vec<Strand>)> = BTreeMap::new();
    for at in (0..meets.len()).filter(|at| meets.get(*at).is_some_and(|m| *m > 0.0)) {
        let (flat_strands, upright_strands) = groups.entry(sets.of(at)).or_default();
        if let Some(strand) = flats.get(at) {
            flat_strands.push(*strand);
        } else if let Some(strand) = uprights.get(at - flat.len()) {
            upright_strands.push(*strand);
        }
    }
    let mut out = Nets {
        flat: vec![Part::Free; flat.len()],
        upright: vec![Part::Free; upright.len()],
        ..Nets::default()
    };
    for (_, (flats, uprights)) in groups {
        if let [only] = flats.as_slice() {
            if let Some(tray) = tray(only.line, &uprights, pt) {
                raise(&mut out.flat, only.at, Part::Tray);
                for upright in &uprights {
                    raise(&mut out.upright, upright.at, Part::Tray);
                }
                out.trays.push(tray);
            }
            continue;
        }
        Net::of(flats, uprights, pt).read(slots, pt, &mut out);
    }
    meets.truncate(flat.len());
    out.meets = meets;
    // Between the two lines of a double border there is no box.
    out.cells
        .retain(|cell| narrowest(cell.rect) >= SMALLEST * pt);
    out
}

/// Makes the line at `at` as much of a part as `part`, where it is less.
pub(super) fn raise(parts: &mut [Part], at: usize, part: Part) {
    if let Some(slot) = parts.get_mut(at) {
        *slot = part.max(*slot);
    }
}

/// The shorter side of a rectangle.
pub(super) fn narrowest(rect: Rect) -> f64 {
    (rect.2 - rect.0).min(rect.3 - rect.1)
}

/// The tray `line` is with `uprights` standing on it, where each of them does and they
/// part it into cells that are as wide as each other and as those of a comb.
fn tray(line: Line, uprights: &[Strand], pt: f64) -> Option<Tray> {
    let stands = |u: &Strand| u.line.from >= line.lo - REACH * pt && u.line.to > line.hi;
    if !uprights.iter().all(stands) {
        return None;
    }
    let mut ends: Vec<f64> = uprights.iter().map(|u| u.line.at()).collect();
    crate::sort::by(&mut ends, f64::total_cmp);
    // The first and the last cell may be open at their sides.
    let near = |a: Option<&f64>, b: f64| a.is_some_and(|a| (a - b).abs() <= IN_LINE * pt);
    if !near(ends.first(), line.from) {
        ends.insert(0, line.from);
    }
    if !near(ends.last(), line.to) {
        ends.push(line.to);
    }
    let (from, to) = (ends.first().copied()?, ends.last().copied()?);
    let cells = ends.len().checked_sub(1).filter(|cells| *cells > 1)?;
    let pitch = (to - from) / cells as f64;
    let even = |(n, x): (usize, &f64)| (x - (from + pitch * n as f64)).abs() <= ALIKE * pitch;
    if pitch < COMB_CELL.0 * pt || pitch > COMB_CELL.1 * pt || !ends.iter().enumerate().all(even) {
        return None;
    }
    let tops = uprights.iter().map(|u| u.line.to);
    Some(Tray {
        line,
        from,
        to,
        cells: u32::try_from(cells).ok()?,
        top: tops.fold(line.hi, f64::max),
    })
}

/// A place of a net along an axis: the edges of the lines that stand at it.
#[derive(Clone, Copy, Debug)]
struct Place {
    lo: f64,
    hi: f64,
}

impl Place {
    fn at(&self) -> f64 {
        (self.lo + self.hi) / 2.0
    }
}

/// The places `lines` stand at, ascending, and which of them each line does.
fn places(lines: &[Strand], slack: f64) -> (Vec<Place>, Vec<usize>) {
    let mut order: Vec<usize> = (0..lines.len()).collect();
    let at = |i: usize| lines.get(i).map_or(0.0, |strand| strand.line.at());
    crate::sort::by(&mut order, |a, b| at(*a).total_cmp(&at(*b)));
    let mut out: Vec<Place> = Vec::new();
    let mut of = vec![0usize; lines.len()];
    let mut first = f64::NEG_INFINITY;
    for i in order {
        let Some(strand) = lines.get(i) else { continue };
        let line = strand.line;
        match out.last_mut() {
            Some(place) if line.at() - first <= slack => {
                place.lo = place.lo.min(line.lo);
                place.hi = place.hi.max(line.hi);
            }
            _ => {
                first = line.at();
                out.push(Place {
                    lo: line.lo,
                    hi: line.hi,
                });
            }
        }
        if let Some(slot) = of.get_mut(i) {
            *slot = out.len() - 1;
        }
    }
    (out, of)
}

/// Lines that meet, and the places they divide the page at.
struct Net {
    flats: Vec<Strand>,
    uprights: Vec<Strand>,
    ys: Vec<Place>,
    xs: Vec<Place>,
    /// Whether its first and its last upright place have no line drawn there.
    open: (bool, bool),
    /// Each line's place among `ys` or `xs`; a side that is left out has a line of its
    /// own at the end of `uprights`, whose place on the page is none.
    flat_at: Vec<usize>,
    upright_at: Vec<usize>,
}

/// The slot number that stands for what is outside a net.
const OUTSIDE: usize = 0;

impl Net {
    fn of(flats: Vec<Strand>, mut uprights: Vec<Strand>, pt: f64) -> Net {
        let (ys, flat_at) = places(&flats, PLACE * pt);
        let mut open = (false, false);
        // An outer side that is left out: lines that all end together, with no upright
        // there, are closed from each to the next of them.
        for right in [false, true] {
            let end = |strand: &Strand| if right { strand.to } else { strand.from };
            let ends = flats.iter().map(end);
            let outer = if right {
                ends.fold(f64::NEG_INFINITY, f64::max)
            } else {
                ends.fold(f64::INFINITY, f64::min)
            };
            let there = |u: &Strand| {
                u.line.lo - LEFT_OUT * pt <= outer && outer <= u.line.hi + LEFT_OUT * pt
            };
            if uprights.iter().any(there) {
                continue;
            }
            let reaching = flats
                .iter()
                .filter(|strand| (end(strand) - outer).abs() <= IN_LINE * pt)
                .map(|strand| strand.line.at());
            let (low, high) = reaching.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), y| {
                (a.min(y), b.max(y))
            });
            if low < high {
                if right {
                    open.1 = true;
                } else {
                    open.0 = true;
                }
                uprights.push(Strand {
                    line: Line {
                        from: low,
                        to: high,
                        lo: outer,
                        hi: outer,
                    },
                    at: usize::MAX,
                    from: low,
                    to: high,
                });
            }
        }
        let (xs, upright_at) = places(&uprights, PLACE * pt);
        Net {
            flats,
            uprights,
            ys,
            xs,
            open,
            flat_at,
            upright_at,
        }
    }

    fn rows(&self) -> usize {
        self.ys.len().saturating_sub(1)
    }

    fn columns(&self) -> usize {
        self.xs.len().saturating_sub(1)
    }

    /// The slot of a row and a column, counted from 1, and [`OUTSIDE`] for one the net
    /// does not have.
    fn slot(&self, row: Option<usize>, column: Option<usize>) -> usize {
        match (row, column) {
            (Some(r), Some(c)) if r < self.rows() && c < self.columns() => {
                r * self.columns() + c + 1
            }
            _ => OUTSIDE,
        }
    }

    /// How much of each stretch between two places of `across` the lines along an axis
    /// run along, by the place they stand at: `lines` standing at `at`, of `count`
    /// places.
    fn covered(lines: &[Strand], at: &[usize], count: usize, across: &[Place]) -> Vec<bool> {
        let stretches = across.len().saturating_sub(1);
        let mut sums = vec![0.0f64; count * stretches];
        for (strand, place) in lines.iter().zip(at) {
            let mut n = across
                .partition_point(|p| p.at() <= strand.from)
                .saturating_sub(1);
            while let (Some(a), Some(b)) = (across.get(n), across.get(n + 1)) {
                if a.at() >= strand.to {
                    break;
                }
                let run = strand.to.min(b.at()) - strand.from.max(a.at());
                if let Some(sum) = sums.get_mut(place * stretches + n) {
                    *sum += run.max(0.0);
                }
                n += 1;
            }
        }
        let long = |n: usize| match (across.get(n), across.get(n + 1)) {
            (Some(a), Some(b)) => b.at() - a.at(),
            _ => f64::INFINITY,
        };
        sums.iter()
            .enumerate()
            .map(|(i, sum)| *sum >= SIDE * long(i % stretches.max(1)))
            .collect()
    }

    /// Adds the cells of the net to `out`, where its slots are no more than `left`, which
    /// they are taken from.
    fn read(&self, left: &mut usize, pt: f64, out: &mut Nets) {
        let (rows, columns) = (self.rows(), self.columns());
        let Some(rest) = left.checked_sub(rows.saturating_mul(columns)) else {
            out.too_large = true;
            return;
        };
        *left = rest;
        if rows == 0 || columns == 0 {
            return;
        }
        let flat = Net::covered(&self.flats, &self.flat_at, self.ys.len(), &self.xs);
        let upright = Net::covered(&self.uprights, &self.upright_at, self.xs.len(), &self.ys);
        let ruled = |sides: &[bool], place: usize, stretches: usize, n: usize| {
            sides.get(place * stretches + n).copied().unwrap_or(false)
        };

        // Two slots with no line between them are one.
        let mut sets = Sets::new(rows * columns + 1);
        for c in 0..columns {
            for y in 0..=rows {
                if !ruled(&flat, y, columns, c) {
                    let under = self.slot(y.checked_sub(1), Some(c));
                    sets.join(under, self.slot(Some(y), Some(c)));
                }
            }
        }
        for r in 0..rows {
            for x in 0..=columns {
                if !ruled(&upright, x, rows, r) {
                    let before = self.slot(Some(r), x.checked_sub(1));
                    sets.join(before, self.slot(Some(r), Some(x)));
                }
            }
        }
        /// The rows and columns the slots of a cell take, and how many they are.
        #[derive(Clone, Copy)]
        struct Extent {
            rows: (usize, usize),
            columns: (usize, usize),
            slots: usize,
        }
        let mut extents: BTreeMap<usize, Extent> = BTreeMap::new();
        for r in 0..rows {
            for c in 0..columns {
                let set = sets.of(self.slot(Some(r), Some(c)));
                if set == OUTSIDE {
                    continue;
                }
                let e = extents.entry(set).or_insert(Extent {
                    rows: (r, r),
                    columns: (c, c),
                    slots: 0,
                });
                e.rows = (e.rows.0.min(r), e.rows.1.max(r));
                e.columns = (e.columns.0.min(c), e.columns.1.max(c));
                e.slots += 1;
            }
        }
        // By their sets, the cells that are rectangles, each by its place in `out`.
        let mut cells: BTreeMap<usize, usize> = BTreeMap::new();
        for (set, e) in extents {
            let full = (e.rows.1 - e.rows.0 + 1) * (e.columns.1 - e.columns.0 + 1);
            let sides = (
                self.xs.get(e.columns.0),
                self.ys.get(e.rows.0),
                self.xs.get(e.columns.1 + 1),
                self.ys.get(e.rows.1 + 1),
            );
            let (Some(x0), Some(y0), Some(x1), Some(y1)) = sides else {
                continue;
            };
            if e.slots != full || x0.hi >= x1.lo || y0.hi >= y1.lo {
                continue;
            }
            cells.insert(set, out.cells.len());
            out.cells.push(Cell {
                rect: (x0.hi, y0.hi, x1.lo, y1.lo),
                outer: (x0.lo, y0.lo, x1.hi, y1.hi),
                bound: Bound::Lines,
                ticks: Vec::new(),
                crossed: false,
                open: (self.open.0 && e.columns.0 == 0)
                    || (self.open.1 && e.columns.1 + 1 == columns),
            });
        }

        // What each line is to the slots on its two sides: a side of a cell, or a line
        // within one.
        let (reach, into) = (REACH * pt, INTO * pt);
        let within = |line: Line, lo: f64, hi: f64| line.to.min(hi) - line.from.max(lo) >= into;
        for (strand, y) in self.flats.iter().zip(&self.flat_at) {
            for c in self.stretches(strand, &self.xs) {
                let over = sets.of(self.slot(Some(*y), Some(c)));
                let under = sets.of(self.slot(y.checked_sub(1), Some(c)));
                if ruled(&flat, *y, columns, c) {
                    if cells.contains_key(&over) || cells.contains_key(&under) {
                        raise(&mut out.flat, strand.at, Part::Side);
                    }
                } else if let Some(cell) = cells.get(&over).and_then(|at| out.cells.get_mut(*at)) {
                    raise(&mut out.flat, strand.at, Part::Within);
                    cell.crossed |= within(strand.line, cell.rect.0, cell.rect.2);
                }
            }
        }
        for (strand, x) in self.uprights.iter().zip(&self.upright_at) {
            for r in self.stretches(strand, &self.ys) {
                let after = sets.of(self.slot(Some(r), Some(*x)));
                let before = sets.of(self.slot(Some(r), x.checked_sub(1)));
                if ruled(&upright, *x, rows, r) {
                    if cells.contains_key(&after) || cells.contains_key(&before) {
                        raise(&mut out.upright, strand.at, Part::Side);
                    }
                } else if let Some(cell) = cells.get(&after).and_then(|at| out.cells.get_mut(*at)) {
                    raise(&mut out.upright, strand.at, Part::Within);
                    let line = strand.line;
                    if !within(line, cell.rect.1, cell.rect.3) {
                        continue;
                    }
                    if line.from <= cell.rect.1 + reach || line.to >= cell.rect.3 - reach {
                        if cell.ticks.last() != Some(&line.at()) {
                            cell.ticks.push(line.at());
                        }
                    } else {
                        cell.crossed = true;
                    }
                }
            }
        }
        for at in cells.values() {
            if let Some(cell) = out.cells.get_mut(*at) {
                crate::sort::by(&mut cell.ticks, f64::total_cmp);
                cell.ticks.dedup_by(|a, b| *a - *b <= PLACE * pt);
            }
        }
    }

    /// The stretches between two places of `across` that `strand` runs along any of.
    fn stretches(&self, strand: &Strand, across: &[Place]) -> std::ops::Range<usize> {
        let from = across
            .partition_point(|p| p.at() <= strand.from)
            .saturating_sub(1);
        let to = across.partition_point(|p| p.at() < strand.to);
        from..to.min(across.len().saturating_sub(1)).max(from)
    }
}

/// `items` cut where one does not go with the first of its run.
pub(super) fn runs<T>(items: &[T], goes: impl Fn(&T, &T) -> bool) -> Vec<&[T]> {
    let mut out = Vec::new();
    let mut rest = items;
    while let Some(first) = rest.first() {
        let with = rest.iter().take_while(|item| goes(first, item)).count();
        let (run, after) = rest.split_at(with.clamp(1, rest.len()));
        out.push(run);
        rest = after;
    }
    out
}

/// For each of `rects`, which of `cells` is the smallest that holds its middle and is no
/// smaller than it.
pub(super) fn smallest_around(cells: &[Cell], points: &[(f64, f64)]) -> Vec<Option<usize>> {
    let order = by_size(cells);
    let rects: Vec<Rect> = order
        .iter()
        .filter_map(|at| cells.get(*at))
        .map(|cell| cell.rect)
        .collect();
    let queries: Vec<(f64, f64, usize)> =
        points.iter().map(|(x, y)| (*x, *y, rects.len())).collect();
    last_holding(&rects, &queries)
        .into_iter()
        .map(|at| at.and_then(|at| order.get(at)).copied())
        .collect()
}

/// The places of `cells`, the largest first.
pub(super) fn by_size(cells: &[Cell]) -> Vec<usize> {
    let area = |at: &usize| {
        cells.get(*at).map_or(0.0, |cell| {
            (cell.rect.2 - cell.rect.0) * (cell.rect.3 - cell.rect.1)
        })
    };
    let mut order: Vec<usize> = (0..cells.len()).collect();
    crate::sort::by(&mut order, |a, b| area(b).total_cmp(&area(a)));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(from: f64, to: f64, at: f64) -> Line {
        Line {
            from,
            to,
            lo: at - 0.25,
            hi: at + 0.25,
        }
    }

    fn cells(flat: &[Line], upright: &[Line]) -> Vec<Rect> {
        let ink = Ink {
            flat: flat.to_vec(),
            upright: upright.to_vec(),
            ..Ink::default()
        };
        nets(&ink, 1.0, &mut (1 << 20))
            .cells
            .iter()
            .map(|c| c.rect)
            .collect()
    }

    #[test]
    fn a_net_is_its_cells_joined_where_a_line_is_left_out() {
        // Two rows of three; the middle line of the upper row is left out.
        let flat = [
            line(0.0, 90.0, 0.0),
            line(0.0, 90.0, 20.0),
            line(0.0, 90.0, 40.0),
        ];
        let upright = [
            line(0.0, 40.0, 0.0),
            line(0.0, 20.0, 30.0),
            line(0.0, 40.0, 60.0),
            line(0.0, 40.0, 90.0),
        ];
        assert_eq!(
            cells(&flat, &upright),
            [
                (0.25, 0.25, 29.75, 19.75),
                (30.25, 0.25, 59.75, 19.75),
                (60.25, 0.25, 89.75, 19.75),
                (0.25, 20.25, 59.75, 39.75),
                (60.25, 20.25, 89.75, 39.75),
            ]
        );
        // Open at its foot, there are no cells but those that are closed.
        assert_eq!(cells(&flat[1..], &upright).len(), 2);
        // Its outer sides left out, it is closed where its lines end.
        assert_eq!(
            cells(&flat[..2], &upright[1..2]),
            [(0.0, 0.25, 29.75, 19.75), (30.25, 0.25, 90.0, 19.75)]
        );
        // Lines that only cross make none.
        let cross = [line(0.0, 90.0, 20.0)];
        assert_eq!(cells(&cross, &[line(0.0, 40.0, 30.0)]).len(), 0);
    }

    #[test]
    fn a_net_past_the_slots_that_are_left_is_passed_over() {
        let ink = Ink {
            flat: (0..11)
                .map(|n| line(0.0, 100.0, f64::from(n) * 10.0))
                .collect(),
            upright: (0..11)
                .map(|n| line(0.0, 100.0, f64::from(n) * 10.0))
                .collect(),
            ..Ink::default()
        };
        let read = nets(&ink, 1.0, &mut 100);
        assert_eq!((read.cells.len(), read.too_large), (100, false));
        let read = nets(&ink, 1.0, &mut 99);
        assert_eq!((read.cells.len(), read.too_large), (0, true));
    }

    #[test]
    fn ticks_and_trays() {
        let flat = [line(0.0, 60.0, 0.0), line(0.0, 60.0, 20.0)];
        let mut upright = vec![line(0.0, 20.0, 0.0)];
        upright.extend((1..4).map(|n| line(0.0, 6.0, f64::from(n) * 15.0)));
        upright.push(line(0.0, 20.0, 60.0));
        let ink = Ink {
            flat: flat.to_vec(),
            upright: upright.clone(),
            ..Ink::default()
        };
        let read = nets(&ink, 1.0, &mut (1 << 20));
        assert_eq!(read.cells.len(), 1);
        assert_eq!(read.cells[0].ticks, [15.0, 30.0, 45.0]);
        assert!(!read.cells[0].crossed);
        let ink = Ink {
            flat: flat[..1].to_vec(),
            upright,
            ..Ink::default()
        };
        let read = nets(&ink, 1.0, &mut (1 << 20));
        assert!(read.cells.is_empty());
        let tray = Tray {
            line: flat[0],
            from: 0.0,
            to: 60.0,
            cells: 4,
            top: 20.0,
        };
        assert_eq!(read.trays, [tray]);
        assert_eq!(
            (read.flat, read.upright),
            (vec![Part::Tray], vec![Part::Tray; 5])
        );
        // Its first and its last cell open at their sides, and one where the ticks part
        // the line into cells of any width.
        let on = |at: &[f64]| {
            let ink = Ink {
                flat: flat[..1].to_vec(),
                upright: at.iter().map(|x| line(0.0, 6.0, *x)).collect(),
                ..Ink::default()
            };
            nets(&ink, 1.0, &mut (1 << 20)).trays
        };
        let open = Tray { top: 6.0, ..tray };
        assert_eq!(on(&[15.0, 30.0, 45.0]), [open]);
        assert_eq!(on(&[10.0, 30.0, 45.0]), []);
    }
}
