//! What stands in rows between two tall delimiters of a formula, or after one
//! that opens and nothing closes: a matrix, the cases of a value, and a row over
//! another with no bar between them, as a binomial coefficient has
//! (`docs/design/math-extraction.md`, "The tree").
//!
//! The rows are the lines that what stands there settles into, and a column is
//! what stands between two spaces that go through all of them.

use std::collections::BTreeSet;

use super::element::MathElement;
use super::frames::within;
use super::tree::{Atom, Built, Hung, Line, Reader, ONE_SIZE};
use super::units::Kind;
use super::zones::{Overrun, Place, FROM_OTHER, GOES_ON, ON_AXIS, SCRIPT};
use super::MAX_MATH_GLYPHS;

/// The narrowest space between two columns, in ems of the rows: more than any
/// operator or word has beside it. And the narrowest where neither of those is
/// beside it.
const BETWEEN_COLUMNS: f64 = 0.6;
const UNEXPLAINED: f64 = 0.3;

/// How far apart the lines of a matrix's column are where nothing on them is
/// taller, in ems: as the lines of a text are, for a column that stands against
/// its delimiters, no further from them than this. The two rows of a fraction
/// with no bar stand nearer or further.
const LEADING: std::ops::RangeInclusive<f64> = 1.17..=1.27;
const AGAINST: f64 = 0.05;

/// How far past a delimiter's ends the middle of what is in its first and its
/// last row may be, in ems: a face may have none that is as tall as the rows.
const PAST_FENCE: f64 = 0.2;

/// The widest space between a delimiter and a fraction with no bar, in ems: a
/// table has one on each side of a cell.
const BESIDE_STACK: f64 = 0.3;

/// The least that is between the ink of the two rows of a fraction with no bar,
/// in ems: tall entries of a matrix touch.
const APART: f64 = 0.1;

/// How far the edges of a column's entries may be from one line for the column
/// to be aligned on it, in ems.
const ALIGNED: f64 = 0.05;

/// The same of their middles, which what leans out of an entry moves, and the
/// space before the index of a root.
const CENTRED: f64 = 0.15;

/// How far off the middle of a delimiter that nothing closes the row on its line
/// may be, in ems.
const OFF_AXIS: f64 = 0.3;

impl Reader<'_> {
    /// The delimiters among the formula's atoms that may enclose a grid, each with
    /// the one that closes it, after how wide the two are with what they enclose:
    /// the tall ones, one that opens and nothing closes among them, and a pair of
    /// any height whose row is parted.
    pub(super) fn enclosures(&mut self) -> Result<Vec<(f64, usize, Option<usize>)>, Overrun> {
        let all: Vec<usize> = (0..self.atoms.len()).collect();
        let mut order = all.clone();
        let from = |at: usize| self.atoms[at].place.from;
        crate::sort::by(&mut order, |a, b| from(*a).total_cmp(&from(*b)));
        let mut rank = vec![0; order.len()];
        for (nth, at) in order.iter().enumerate() {
            rank[*at] = nth;
        }
        let mut found = Vec::new();
        // The pairs that are in no other of their row yet, in the order they close
        // in, which is that of the fences, by where the two are in `order`.
        let mut inner: Vec<(usize, usize)> = Vec::new();
        for (open, close) in self.fences(&all)? {
            if let Some(close) = close {
                self.closed.insert(open, close);
                self.closes.insert(close);
            }
            let Atom { place, ink, .. } = &self.atoms[open];
            let end = match close {
                Some(close) => {
                    let (first, last) = (rank[open], rank[close]);
                    let from = inner.partition_point(|(_, last)| *last < first);
                    let later = inner.split_off(from);
                    let work = later.len();
                    let on_row = |at: usize| place.is_on_row(&self.atoms[order[at]].place);
                    let (inside, others): (Vec<_>, Vec<_>) = later
                        .into_iter()
                        .partition(|(start, _)| *start > first && on_row(*start));
                    inner.extend(others);
                    inner.push((first, last));
                    if !place.is_tall() {
                        // Each of those is one thing with what it encloses.
                        let mut between: Vec<(usize, usize)> = Vec::new();
                        let mut start = first;
                        for (first, last) in inside {
                            between.extend((start..first).map(|at| (at, at)));
                            between.push((first, last));
                            start = last + 1;
                        }
                        between.extend((start..=last).map(|at| (at, at)));
                        let on_line = between
                            .iter()
                            .map(|(first, last)| (order[*first], order[*last]));
                        let parted = self.is_parted_row(on_line, place);
                        self.spend(work + between.len())?;
                        if !parted {
                            continue;
                        }
                    }
                    self.atoms[close].place.to
                }
                None if place.is_tall() && place.kind == Kind::Open => {
                    let after = self.atoms.iter().filter(|other| {
                        other.place.middle() > place.to
                            && (ink.y0..=ink.y1).contains(&other.ink.mid_y())
                    });
                    after.map(|other| other.place.to).fold(place.to, f64::max)
                }
                None => continue,
            };
            found.push((end - self.atoms[open].place.from, open, close));
            self.spend(self.atoms.len())?;
        }
        Ok(found)
    }

    /// Whether two of the things `between`, from the start of the line, that stand
    /// on the axis of the delimiter at `fence` are as far apart as two columns;
    /// each by its first atom and its last.
    fn is_parted_row(
        &self,
        mut between: impl Iterator<Item = (usize, usize)>,
        fence: &Place,
    ) -> bool {
        let em = fence.sizes.0;
        let mut end = f64::INFINITY;
        between.any(|(first, last)| {
            let place = &self.atoms[first].place;
            if !fence.is_on_row(place) {
                return false;
            }
            let parted = place.from - end >= BETWEEN_COLUMNS * em;
            let to = self.atoms[last].place.to;
            end = if end.is_finite() { end.max(to) } else { to };
            parted
        })
    }

    /// Reads what stands between the delimiters at `open` and `close`, or after
    /// the one at `open` where nothing closes it, where that is several rows or
    /// several columns.
    pub(super) fn read_grid(&mut self, open: usize, close: Option<usize>) -> Result<(), Overrun> {
        self.spend(2 * self.atoms.len())?;
        let Atom {
            place: fence, ink, ..
        } = self.atoms[open].clone();
        let end = close.map_or(f64::INFINITY, |close| self.atoms[close].place.from);
        let past = PAST_FENCE * fence.sizes.0;
        let height = ink.y0 - past..=ink.y1 + past;
        let mut ids = self.free();
        ids.retain(|at| {
            let Atom {
                place, ink: other, ..
            } = &self.atoms[*at];
            place.middle() > fence.to && place.middle() < end && height.contains(&other.mid_y())
        });
        if self.is_one_row(&ids, ink.mid_y()) {
            return Ok(());
        }
        let mut lines = self.settle_rows(&ids)?;
        let em = lines.iter().map(|line| line.size).fold(0.0, f64::max);
        if close.is_none() {
            lines = self.rows_after(lines, ink.mid_y(), em);
        }
        let as_large = |line: &Line| {
            let (low, high) = self.stand(line).1.unwrap_or((line.size, line.size));
            low <= ONE_SIZE * em && ONE_SIZE * high >= em
        };
        if !lines.iter().all(as_large) {
            return Ok(());
        }
        let spaces = self.spaces(&lines, em);
        // A row with several columns is one between two delimiters alone, and a
        // grid has no more cells than a formula has glyphs.
        let least = if close.is_some() && !spaces.is_empty() {
            1
        } else {
            2
        };
        let cells = lines.len().saturating_mul(spaces.len() + 1);
        if lines.len() < least || cells > MAX_MATH_GLYPHS {
            return Ok(());
        }
        self.spend(16 * cells)?;
        let mut place = Place {
            kind: Kind::Symbol,
            from: lines
                .iter()
                .map(|line| line.from)
                .fold(f64::INFINITY, f64::min),
            to: lines
                .iter()
                .map(|line| line.to)
                .fold(f64::NEG_INFINITY, f64::max),
            sizes: (em, em),
            baseline: None,
            axis: ink.mid_y(),
            span: lines.iter().map(|line| line.span).fold(
                (f64::INFINITY, f64::NEG_INFINITY),
                |(foot, top), (low, high)| (foot.min(low), top.max(high)),
            ),
            grows: true,
            radical: false,
            leads: false,
            limits: FROM_OTHER,
        };
        let between = Some((em, 2.0 * em));
        let mut taken: Vec<usize> = lines.iter().flat_map(|line| within(&line.row)).collect();
        let is_stack = close.is_some_and(|close| {
            let after = self.atoms[close].place.from;
            let parted = (place.from - fence.to).min(after - place.to) / em;
            spaces.is_empty() && self.is_stack(open, &lines, (em, parted))
        });
        let grid = self.atoms.len();
        let mut whole = if is_stack {
            let rows = lines.into_iter().map(|line| self.one(line.row)).collect();
            let bare = MathElement::holding("mfrac", Vec::new()).with("linethickness", "0");
            self.holding(bare, rows)
        } else {
            self.tables.insert(grid);
            self.table(lines, &spaces, em)
        };
        if close.is_none() {
            // The delimiter is as tall as its rows, whatever else is beside them.
            taken.push(open);
            let mut token = self.built(open);
            token.nested.element = token.nested.element.with("stretchy", "true");
            whole = self.holding(MathElement::holding("mrow", Vec::new()), vec![token, whole]);
            place.from = fence.from;
            place.span = (place.span.0.min(ink.y0), place.span.1.max(ink.y1));
        }
        self.replace(taken, whole, (place, between));
        Ok(())
    }

    /// Whether the atoms `ids` are plainly one row, on `axis`, with no space in
    /// it that parts two columns: a row of delimiters in one another is not
    /// settled for each of them.
    fn is_one_row(&self, ids: &[usize], axis: f64) -> bool {
        let atoms = || ids.iter().map(|at| &self.atoms[*at]);
        let own = atoms().filter(|atom| !atom.place.kind.is_fence() && !atom.place.radical);
        let largest = own.map(|atom| atom.place.sizes.0).fold(0.0, f64::max);
        let is_level = |atom: &Atom| {
            let high = atom.between.map_or(atom.place.sizes.1, |(_, high)| high);
            high < SCRIPT * largest || (atom.place.axis - axis).abs() <= ON_AXIS * largest
        };
        let mut ends: Vec<(f64, f64)> = atoms()
            .map(|atom| (atom.place.from, atom.place.to))
            .collect();
        crate::sort::by(&mut ends, |a, b| a.0.total_cmp(&b.0));
        let mut end = f64::INFINITY;
        let parted = ends.into_iter().any(|(from, to)| {
            let parts = from - end >= BETWEEN_COLUMNS * largest;
            end = if end.is_finite() { end.max(to) } else { to };
            parts
        });
        !parted && atoms().all(is_level)
    }

    /// The rows among `lines`, em `em`, after a delimiter that nothing closes:
    /// what stands past them, on the delimiter's own line, is what the formula
    /// goes on with.
    fn rows_after(&self, mut lines: Vec<Line>, axis: f64, em: f64) -> Vec<Line> {
        let on_axis = |line: &Line| (self.stand(line).0.axis - axis).abs() <= OFF_AXIS * em;
        let Some(own) = lines.iter().position(on_axis).filter(|_| lines.len() > 2) else {
            return lines;
        };
        let others = lines.iter().enumerate().filter(|(at, _)| *at != own);
        let end = others
            .map(|(_, line)| line.to)
            .fold(f64::NEG_INFINITY, f64::max);
        let row = &mut lines[own];
        let mut to = f64::NEG_INFINITY;
        let past = row.row.iter().position(|hung| {
            let past = hung.from >= end && hung.from - to >= GOES_ON * em;
            if !past {
                to = to.max(hung.to);
            }
            past
        });
        match past {
            Some(0) => {
                lines.remove(own);
            }
            Some(past) => {
                row.row.truncate(past);
                row.to = to;
            }
            None => {}
        }
        lines
    }

    /// Where the things on `line` start and end, what two delimiters enclose one
    /// with them.
    fn extents(&self, line: &Line) -> Vec<(f64, f64)> {
        let there: BTreeSet<usize> = line.row.iter().map(|hung| hung.atom).collect();
        let mut extents: Vec<(f64, f64)> = Vec::new();
        let mut until = None;
        for hung in &line.row {
            match extents.last_mut().filter(|_| until.is_some()) {
                Some((_, to)) => *to = to.max(hung.to),
                None => {
                    extents.push((hung.from, hung.to));
                    until = self.closed.get(&hung.atom).copied();
                    until = until.filter(|close| there.contains(close));
                }
            }
            until = until.filter(|close| *close != hung.atom);
        }
        extents
    }

    /// Where the middles of the spaces are that go through all of `lines`, em
    /// `em`, and part their columns.
    fn spaces(&self, lines: &[Line], em: f64) -> Vec<f64> {
        let mut ends: Vec<(f64, f64)> = lines.iter().flat_map(|line| self.extents(line)).collect();
        crate::sort::by(&mut ends, |a, b| a.0.total_cmp(&b.0));
        let mut spaces = Vec::new();
        let mut end: Option<f64> = None;
        for (from, to) in ends {
            if let Some(end) = end.filter(|end| from - end >= UNEXPLAINED * em) {
                let wide = from - end >= BETWEEN_COLUMNS * em;
                let parts = match lines {
                    // One row has a space after a comma as well, and one as wide
                    // on both sides of an operator where its line is justified.
                    [line] => wide && !self.is_explained(line, from),
                    _ => wide || self.is_unexplained(lines, from),
                };
                if parts {
                    spaces.push((end + from) / 2.0);
                }
            }
            end = Some(end.map_or(to, |end| end.max(to)));
        }
        spaces
    }

    /// What stands on each side of the space before `start` on `line`, where
    /// something does: by its place on the line, and the kind of each.
    fn about_space(&self, line: &Line, start: f64) -> Option<(usize, [Kind; 2])> {
        let next = line.row.partition_point(|hung| hung.from < start);
        let kind = |at: usize| Some(self.atoms[line.row.get(at)?.atom].place.kind);
        Some((next, [kind(next.checked_sub(1)?)?, kind(next)?]))
    }

    /// Whether the space before `start` on `line` is a comma's, or that of an
    /// operator with one about as wide on its other side or with none there, as
    /// a sum has.
    fn is_explained(&self, line: &Line, start: f64) -> bool {
        let Some((next, [left, right])) = self.about_space(line, start) else {
            return false;
        };
        let leads = |at: usize| self.atoms[line.row[at].atom].place.leads;
        let space = |before: Option<usize>| {
            let [a, b] = [before?, before? + 1].map(|at| line.row.get(at));
            Some(b?.from - a?.to)
        };
        let own = space(next.checked_sub(1));
        let is_spaced = |other: Option<f64>| other.zip(own).is_some_and(|(a, b)| a >= 0.5 * b);
        left == Kind::Punct
            || (left == Kind::Operator
                && (leads(next - 1) || is_spaced(space(next.checked_sub(2)))))
            || (right == Kind::Operator && is_spaced(space(Some(next))))
    }

    /// Whether the space before `start` in all of `lines` is one no operator and
    /// no word has beside it.
    fn is_unexplained(&self, lines: &[Line], start: f64) -> bool {
        let is_word = |kind| matches!(kind, Kind::Word | Kind::Prose);
        let mut sides = lines
            .iter()
            .filter_map(|line| Some((line, self.about_space(line, start)?.1)))
            .peekable();
        sides.peek().is_some()
            && sides.all(|(line, kinds)| {
                !kinds.into_iter().any(is_word) && !self.is_explained(line, start)
            })
    }

    /// Whether `lines`, em `em`, all that is between the delimiter at `open` and
    /// its partner and `parted` ems from the nearer, are one over the other as the
    /// parts of a fraction with no bar are, and not as two entries of a column.
    fn is_stack(&self, open: usize, lines: &[Line], (em, parted): (f64, f64)) -> bool {
        let [above, below] = lines else {
            return false;
        };
        let fence = self.unit(open).and_then(|unit| unit.only());
        let apart = (above.baseline - below.baseline) / em;
        matches!(fence, Some('(' | '[' | '{' | '\u{27E8}'))
            && parted <= BESIDE_STACK
            && !(parted <= AGAINST && LEADING.contains(&apart))
            && above.span.0 - below.span.1 >= APART * em
    }

    /// The rows `lines`, em `em`, whose columns stand between `spaces`, as an
    /// `mtable`.
    fn table(&mut self, lines: Vec<Line>, spaces: &[f64], em: f64) -> Built {
        // Where each entry of each column starts and ends.
        let mut columns: Vec<Vec<(f64, f64)>> = vec![Vec::new(); spaces.len() + 1];
        let mut rows = Vec::new();
        for line in lines {
            let mut cells: Vec<Vec<Hung>> = columns.iter().map(|_| Vec::new()).collect();
            for hung in line.row {
                cells[spaces.partition_point(|space| *space < hung.from)].push(hung);
            }
            let mut row = Vec::new();
            for (cell, column) in cells.into_iter().zip(&mut columns) {
                if let Some(first) = cell.first() {
                    let end = cell.iter().map(|hung| hung.to);
                    column.push((first.from, end.fold(first.to, f64::max)));
                }
                let cell = self.row(cell);
                row.push(self.holding(MathElement::holding("mtd", Vec::new()), cell));
            }
            rows.push(self.holding(MathElement::holding("mtr", Vec::new()), row));
        }
        let aligned: Vec<&str> = columns.iter().map(|column| aligned(column, em)).collect();
        let mut table = MathElement::holding("mtable", Vec::new());
        if aligned.iter().any(|column| *column != "center") {
            table = table.with("columnalign", &aligned.join(" "));
        }
        self.holding(table, rows)
    }
}

/// How the entries of a column are aligned, each by where it starts and where it
/// ends, as MathML's `columnalign` says it: on their middles where those are not
/// told apart.
fn aligned(entries: &[(f64, f64)], em: f64) -> &'static str {
    let apart = |edge: fn(&(f64, f64)) -> f64| {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for entry in entries {
            (low, high) = (low.min(edge(entry)), high.max(edge(entry)));
        }
        high - low
    };
    if apart(|(from, to)| (from + to) / 2.0) <= CENTRED * em {
        "center"
    } else if apart(|(from, _)| *from) <= ALIGNED * em {
        "left"
    } else if apart(|(_, to)| *to) <= ALIGNED * em {
        "right"
    } else {
        "center"
    }
}

#[cfg(test)]
mod tests {
    use super::super::tree::tests::{together, unit};
    use super::super::units::{Bar, Unit};
    use super::*;

    const EM: f64 = 10.0;

    fn letter(text: &str, from: f64, baseline: f64) -> Unit {
        unit(text, Kind::Letter, from, 5.0, baseline, EM)
    }

    fn operator(text: &str, from: f64) -> Unit {
        unit(text, Kind::Operator, from, 7.0, 0.0, EM)
    }

    /// A delimiter four wide, `height` tall about the axis of a row on zero.
    fn fence(text: &str, from: f64, height: f64) -> Unit {
        let kind = match text {
            "(" | "[" | "{" => Kind::Open,
            "|" => Kind::Either,
            _ => Kind::Close,
        };
        let mut fence = unit(text, kind, from, 4.0, 0.0, EM);
        (fence.ink.y0, fence.ink.y1) = (2.5 - height / 2.0, 2.5 + height / 2.0);
        fence
    }

    /// The units together as markup; nothing where they are not read.
    fn tree(units: Vec<Unit>) -> String {
        together(units, vec![]).map_or(String::new(), |(markup, _)| markup)
    }

    fn grown(open: &str, inside: &str, close: &str) -> String {
        let [open, close] = [open, close].map(|c| format!("<mo stretchy=\"true\">{c}</mo>"));
        format!("<mrow>{open}{inside}{close}</mrow>")
    }

    /// `rows` of cells as a table's markup, its columns aligned as `columns` says
    /// where that says so.
    fn table(columns: &str, rows: &[&[&str]]) -> String {
        let cell = |cell: &&str| match *cell {
            "" => "<mtd/>".to_owned(),
            cell => format!("<mtd><mi>{cell}</mi></mtd>"),
        };
        let row =
            |row: &&[&str]| format!("<mtr>{}</mtr>", row.iter().map(cell).collect::<String>());
        let columns = match columns {
            "" => String::new(),
            columns => format!(" columnalign=\"{columns}\""),
        };
        let rows: String = rows.iter().map(row).collect();
        format!("<mtable{columns}>{rows}</mtable>")
    }

    /// What stands in rows between two tall delimiters is a table, whose columns
    /// the spaces through all of its rows part; a cell may hold nothing.
    #[test]
    fn rows_between_two_delimiters_are_a_table() {
        let up_to = |end: f64, entries: Vec<Unit>| {
            let mut units = vec![fence("(", 0.0, 24.0)];
            units.extend(entries);
            units.push(fence(")", end, 24.0));
            tree(units)
        };
        let around = |entries: Vec<Unit>| up_to(26.0, entries);
        let entries = || {
            vec![
                letter("a", 5.0, 6.0),
                letter("b", 20.0, 6.0),
                letter("c", 5.0, -6.0),
                letter("d", 20.0, -6.0),
            ]
        };
        assert_eq!(
            around(entries()),
            grown("(", &table("", &[&["a", "b"], &["c", "d"]]), ")")
        );
        // What leans out of an entry is none of its width.
        let mut leaning = entries();
        leaning[0] = unit("a", Kind::Letter, 5.0, 7.0, 6.0, EM);
        assert_eq!(around(leaning), around(entries()));
        let mut empty = entries();
        empty.remove(2);
        assert_eq!(
            around(empty),
            grown("(", &table("", &[&["a", "b"], &["", "d"]]), ")")
        );
        // The longer entries start and end where the shorter do.
        let longer = vec![
            letter("a", 4.0, 6.0),
            letter("x", 9.0, 6.0),
            letter("b", 30.0, 6.0),
            letter("c", 4.0, -6.0),
            letter("y", 25.0, -6.0),
            letter("d", 30.0, -6.0),
        ];
        let read = up_to(35.0, longer);
        assert!(read.contains("columnalign=\"left right\""), "{read}");
        assert!(
            read.contains("<mtd><mi>a</mi><mi>x</mi></mtd><mtd><mi>b</mi></mtd>"),
            "{read}"
        );
    }

    /// A row over another is a fraction with no bar where the two stand nearer or
    /// further than the lines of a column do, or off their delimiters; and rows of
    /// a table where they stand as those do, far from the delimiters, and between
    /// bars.
    #[test]
    fn a_row_over_another_is_no_column() {
        let rows = |fences: [&str; 2], (above, below): (f64, f64), beside: f64| {
            let close = fence(fences[1], 9.0 + 2.0 * beside, 30.0);
            let from = 4.0 + beside;
            tree(vec![
                fence(fences[0], 0.0, 30.0),
                letter("n", from, above),
                letter("k", from, below),
                close,
            ])
        };
        let stack = "<mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac>";
        let column = table("", &[&["n"], &["k"]]);
        let parens = ["(", ")"];
        assert_eq!(rows(parens, (6.8, -6.8), 0.0), grown("(", stack, ")"));
        assert_eq!(rows(parens, (6.0, -6.0), 1.0), grown("(", stack, ")"));
        assert_eq!(rows(parens, (6.0, -6.0), 0.0), grown("(", &column, ")"));
        assert_eq!(rows(parens, (6.8, -6.8), 4.0), grown("(", &column, ")"));
        assert_eq!(rows(["|", "|"], (6.8, -6.8), 0.0), grown("|", &column, "|"));
    }

    /// One row is several columns where a space in it is wider than an operator's
    /// and is none: not after a comma, nor with as wide a one on the operator's
    /// other side.
    #[test]
    fn a_row_is_parted_by_the_spaces_that_nothing_explains() {
        let around = |entries: Vec<Unit>| {
            let mut units = vec![fence("(", 0.0, 10.0)];
            units.extend(entries);
            units.push(fence(")", 40.0, 10.0));
            tree(units)
        };
        let [a, b] = [letter("a", 4.0, 0.0), letter("b", 35.0, 0.0)];
        let plain = |inside: &str| format!("<mrow><mo>(</mo>{inside}<mo>)</mo></mrow>");
        assert_eq!(
            around(vec![a.clone(), letter("x", 20.0, 0.0), b.clone()]),
            plain(&table("", &[&["a", "x", "b"]]))
        );
        assert_eq!(
            around(vec![a.clone(), operator("=", 18.5), b.clone()]),
            plain("<mi>a</mi><mo>=</mo><mi>b</mi>")
        );
        let comma = unit(",", Kind::Punct, 9.0, 3.0, 0.0, EM);
        assert_eq!(
            around(vec![a.clone(), comma, b.clone()]),
            plain("<mi>a</mi><mo>,</mo><mi>b</mi>")
        );
        // A sign that stands against its operand starts a column.
        let read = around(vec![a, operator("\u{2212}", 28.0), b]);
        assert!(
            read.contains("<mtd><mo>\u{2212}</mo><mi>b</mi></mtd>"),
            "{read}"
        );
    }

    /// After a brace that nothing closes stand the cases, and what goes on on its
    /// own line past the end of the others is the sentence's: after two rows, with
    /// none there, and after the second of three.
    #[test]
    fn what_goes_on_past_the_cases_is_none_of_them() {
        let cases = |lines: &[f64], after: Vec<Unit>| {
            let mut units = vec![fence("{", 0.0, 40.0)];
            for (at, baseline) in lines.iter().enumerate() {
                let entry = ["a", "b", "c"][at];
                units.push(letter(entry, 5.0, *baseline));
                units.push(letter("x", 20.0, *baseline));
            }
            units.extend(after);
            tree(units)
        };
        let brace = |rows: &[&[&str]]| {
            let table = table("", rows);
            format!("<mrow><mo stretchy=\"true\">{{</mo>{table}</mrow>")
        };
        // The space of a relation after a delimiter that is not drawn.
        let after = || vec![operator("\u{2264}", 28.98), letter("y", 38.0, 0.0)];
        let goes_on = "<mo>\u{2264}</mo><mi>y</mi>";
        let two = brace(&[&["a", "x"], &["b", "x"]]);
        assert_eq!(cases(&[7.0, -7.0], vec![]), two);
        assert_eq!(cases(&[7.0, -7.0], after()), format!("{two}{goes_on}"));
        let three = brace(&[&["a", "x"], &["b", "x"], &["c", "x"]]);
        assert_eq!(cases(&[14.0, 0.0, -14.0], vec![]), three);
        // After three it is the row's own that stands on the line.
        assert_eq!(
            cases(&[14.0, 0.0, -14.0], after()),
            format!("{three}{goes_on}")
        );
        // One row is no case, and one bar among rows is not read.
        assert_eq!(
            cases(&[0.0], vec![]),
            "<mo stretchy=\"true\">{</mo><mi>a</mi><mi>x</mi>"
        );
        let bar = |lines: [f64; 2]| {
            let mut units = vec![fence("|", 0.0, 40.0)];
            units.extend(lines.map(|baseline| letter("a", 5.0, baseline)));
            tree(units)
        };
        assert_eq!(bar([7.0, -7.0]), "");
    }

    /// The rows of a grid are as large as one another: a fraction by itself in one
    /// is, whose parts are a size smaller; and a table is as large as its entries,
    /// so one raised beside a letter is a script of it, and one of small entries is
    /// on its row where it stands on that.
    #[test]
    fn a_fraction_and_a_table_say_how_large_their_row_is() {
        let small = |text: &str, from: f64, baseline: f64| {
            unit(text, Kind::Letter, from, 3.5, baseline, 7.0)
        };
        let bar = Bar {
            from: 8.0,
            to: 11.5,
            at: 10.5,
            thick: 0.4,
        };
        let units = vec![
            fence("(", 0.0, 40.0),
            small("n", 8.0, 12.5),
            small("k", 8.0, 3.5),
            letter("a", 7.25, -8.0),
            fence(")", 15.5, 40.0),
        ];
        let (read, _) = together(units, vec![bar]).expect("a tree");
        let cell = |inside: &str| format!("<mtr><mtd>{inside}</mtd></mtr>");
        let column = [
            cell("<mfrac><mi>n</mi><mi>k</mi></mfrac>"),
            cell("<mi>a</mi>"),
        ];
        let column = format!("<mtable>{}</mtable>", column.concat());
        assert_eq!(read, grown("(", &column, ")"));

        // A small matrix after a letter of the lower row, about `axis`.
        let after_letter = |axis: f64| {
            let raised = |text, from| {
                let mut fence = fence(text, from, 18.0);
                fence.ink.y0 += axis - 2.5;
                fence.ink.y1 += axis - 2.5;
                fence
            };
            tree(vec![
                fence("[", -3.0, 60.0),
                letter("a", 5.0, 16.0),
                letter("u", 5.0, -14.0),
                raised("(", 10.0),
                small("p", 14.0, axis - 1.75 + 4.2),
                small("q", 14.0, axis - 1.75 - 4.2),
                raised(")", 17.5),
                fence("]", 25.5, 60.0),
            ])
        };
        let matrix = grown("(", &table("", &[&["p"], &["q"]]), ")");
        let raised = after_letter(-6.0);
        assert!(
            raised.contains(&format!("<msup><mi>u</mi>{matrix}</msup>")),
            "{raised}"
        );
        let level = after_letter(-11.5);
        assert!(
            level.contains(&format!("<mtd><mi>u</mi>{matrix}</mtd>")),
            "{level}"
        );
    }

    /// Two delimiters in an entry are one thing with what they enclose: the
    /// spaces beside a matrix in them part no columns of the grid it is in.
    #[test]
    fn a_grid_in_an_entry_is_one_thing_of_its_row() {
        let lifted = |text, from| {
            let mut fence = fence(text, from, 24.0);
            fence.ink.y0 += 11.5;
            fence.ink.y1 += 11.5;
            fence
        };
        let units = vec![
            fence("[", -4.0, 60.0),
            lifted("(", 4.0),
            letter("p", 12.0, 17.5),
            letter("q", 12.0, 5.5),
            lifted(")", 21.0),
            letter("a", 12.0, -14.0),
            fence("]", 29.0, 60.0),
        ];
        let inner = grown("(", &table("", &[&["p"], &["q"]]), ")");
        let rows = format!("<mtr><mtd>{inner}</mtd></mtr><mtr><mtd><mi>a</mi></mtd></mtr>");
        let outer = grown("[", &format!("<mtable>{rows}</mtable>"), "]");
        assert_eq!(tree(units), outer);
    }
}
