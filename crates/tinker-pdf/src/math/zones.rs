//! Which of a page's glyphs are mathematics, and which of them are one
//! formula (`docs/design/math-extraction.md`, "Math zones").
//!
//! A formula is glyphs that touch in the ways a formula's glyphs do. Each way
//! is a relation between two units, or between a bar and the units beside it,
//! stated in ems of the larger, and a zone is what the relations join that
//! holds a seed: a character only mathematics is written with. A word is no
//! part of one, unless a tall fence encloses it.
//!
//! The units are kept in cells of the page a seed's em wide, so a unit is
//! compared with its neighbours alone and a page costs its glyphs. A page
//! drawn so that they pile up on one another is not walked for ever: past
//! [`Zones::budget`] the whole of its mathematics is one zone, too large to
//! read.

use std::collections::BTreeMap;

use tinker_pdf_layout::math::operators::{self, entry, Form};
use tinker_pdf_layout::metrics::StretchAxis;
use tinker_pdf_layout::unicode;

use super::units::{Bar, Kind, Rect, Sheet, Unit};
use super::MAX_MATH_GLYPHS;

/// The largest a script may be, as a share of the size of its base: the scale
/// a face gives a script of a script against a script is the nearest to one.
const SCRIPT: f64 = 0.86;

/// The smallest: two levels down at once.
const SMALLEST: f64 = 0.3;

/// The widest space between an operator and an operand, in ems: a relation is
/// spaced by five eighteenths, and a word space may stand beside it.
const BY_OPERATOR: f64 = 0.55;

/// The widest between two operators, each with its own.
const BETWEEN_OPERATORS: f64 = 0.6;

/// The widest space between two operands with nothing between them, in ems: a
/// thin space is a sixth, and a word space a quarter.
const BY_OPERAND: f64 = 0.2;

/// How far right of its base a script may start, in ems of the base.
const AFTER_BASE: f64 = 0.34;

/// How far apart two units' baselines may be and both be on one row, in ems,
/// and how far a fraction's bar may be from the axis.
const ON_BASELINE: f64 = 0.07;
const ON_AXIS: f64 = 0.12;

/// The furthest a fraction's numerator or denominator stands from its bar, in
/// ems of its own size: a displayed one is shifted two thirds of an em off a
/// baseline a quarter of an em from the axis.
const FROM_BAR: f64 = 0.65;

/// How much longer than what it divides or covers a bar may be, in ems.
const OVERHANG: f64 = 1.0;

/// The widest gap between two columns after a lone brace, in ems.
const COLUMN: f64 = 2.0;

/// How near something else must stand on a formula's own lines for the
/// formula to be set in a line of text, in ems. An equation's number stands
/// further off.
const IN_LINE: f64 = 1.5;

/// How much taller than the size of the row it stands on a delimiter is, in
/// ems, where it is stretched.
const TALL: f64 = 1.2;

/// The most cells one unit, one bar or one search may cover: what is larger
/// is no part of a formula.
const MAX_CELLS: i64 = 4096;

/// The units and bars of one formula, by their places in the [`Sheet`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Found {
    pub(super) units: Vec<usize>,
    pub(super) bars: Vec<usize>,
    /// Whether it stands alone on its lines.
    pub(super) display: bool,
    /// Whether it is past the cap, and so not read.
    pub(super) refused: bool,
}

/// The page's formulas in one way its characters stand.
pub(super) fn find(sheet: &Sheet) -> Vec<Found> {
    if !sheet.units.iter().any(|unit| unit.seed) {
        return Vec::new();
    }
    let mut zones = Zones::new(sheet);
    match zones.join() {
        Ok(()) => zones.take(),
        Err(Overrun) => vec![zones.whole()],
    }
}

/// Where a unit, or a fraction by its bar, stands on its row.
#[derive(Clone, Copy, Debug)]
struct Place {
    kind: Kind,
    from: f64,
    to: f64,
    /// The smallest and the largest size its row may be set at: its own; for
    /// a fraction, whose parts may be set a size down, up to twice theirs; and
    /// for what grows, which may be drawn by setting it larger or by stacking
    /// parts of any size, from that of what it stands beside to its height.
    sizes: (f64, f64),
    /// Its baseline; `None` for a fraction, which stands on the axis.
    baseline: Option<f64>,
    /// Where its mathematical axis is.
    axis: f64,
    /// The foot and the top of its ink.
    span: (f64, f64),
    /// Whether it grows to the height of what it stands beside: a delimiter, a
    /// radical sign, a large operator. Its origin is then where its outline
    /// puts it.
    grows: bool,
    /// Whether it is a radical sign, whose foot and top are those of what is
    /// under its bar and so may stand anywhere about the axis.
    radical: bool,
    /// Whether it is of what follows it alone, as a sum or a quantifier is:
    /// an operand before it is a factor and not its other side.
    leads: bool,
}

impl Place {
    /// `beside` is the size of what the unit stands beside.
    fn of(sheet: &Sheet, unit: &Unit, beside: f64) -> Place {
        let grows = grows(unit);
        Place {
            kind: unit.kind,
            from: unit.from,
            to: unit.to,
            sizes: if grows {
                (beside, height(unit))
            } else {
                (unit.size, unit.size)
            },
            baseline: Some(unit.baseline),
            axis: axis(sheet, unit),
            span: (unit.ink.y0, unit.ink.y1),
            grows,
            radical: is_radical(unit),
            leads: is_radical(unit)
                || (unit.kind == Kind::Operator
                    && entry(&unit.text, Form::Prefix).is_some()
                    && entry(&unit.text, Form::Infix).is_none()
                    && entry(&unit.text, Form::Postfix).is_none()),
        }
    }

    /// A fraction whose parts are `size` large, by its bar.
    fn of_fraction(bar: &Bar, size: f64) -> Place {
        Place {
            kind: Kind::Symbol,
            from: bar.from,
            to: bar.to,
            sizes: (size, 2.0 * size),
            baseline: None,
            axis: bar.at,
            span: (bar.at, bar.at),
            grows: false,
            radical: false,
            leads: false,
        }
    }

    fn middle(&self) -> f64 {
        (self.from + self.to) / 2.0
    }

    fn extent(&self) -> Rect {
        Rect {
            x0: self.from,
            y0: self.span.0,
            x1: self.to,
            y1: self.span.1,
        }
    }

    /// The em its scripts and limits are placed in.
    fn em(&self) -> f64 {
        self.sizes.1.min(1.5 * self.sizes.0)
    }

    /// Whether what is `size` large may be its script: smaller than its row,
    /// and as large as the parts of a fraction a delimiter encloses, which are
    /// a script's size themselves.
    fn takes(&self, size: f64) -> bool {
        let largest = if self.kind.is_fence() { 1.05 } else { SCRIPT };
        size <= largest * self.sizes.0 && size >= SMALLEST * self.sizes.0
    }

    /// Whether it is drawn larger than the row it stands on would have it.
    fn is_tall(&self) -> bool {
        self.grows && self.sizes.1 > TALL * self.sizes.0
    }

    /// The size of the row the two may stand on.
    fn row_size(&self, other: &Place) -> f64 {
        match (self.grows, other.grows) {
            (true, false) => other.sizes.0,
            (false, true) => self.sizes.0,
            (true, true) => self.sizes.1.min(other.sizes.1),
            (false, false) => self.sizes.0.max(other.sizes.0),
        }
    }

    /// Whether the two stand on one row: on one baseline at one size, or the
    /// one what grows, centred on the other's axis.
    fn is_on_row(&self, other: &Place) -> bool {
        let size = self.row_size(other);
        if self.sizes.1.min(other.sizes.1) < SCRIPT * size {
            return false;
        }
        let level = match (self.baseline, other.baseline) {
            (Some(a), Some(b)) => (a - b).abs() <= ON_BASELINE * size,
            _ => (self.axis - other.axis).abs() <= ON_AXIS * size,
        };
        let covers = |tall: &Place, axis: f64| {
            tall.grows
                && tall.span.0 <= axis
                && tall.span.1 >= axis
                && (tall.radical || (tall.axis - axis).abs() <= 0.4 * size)
        };
        level
            || if self.grows && other.grows {
                let shared = self.span.1.min(other.span.1) - self.span.0.max(other.span.0);
                shared >= 0.5 * (self.span.1 - self.span.0).min(other.span.1 - other.span.0)
            } else {
                covers(self, other.axis) || covers(other, self.axis)
            }
    }

    /// Whether `next`, on this one's row and `gap` after it, is of the same
    /// formula.
    fn is_beside(&self, next: &Place, gap: f64) -> bool {
        let size = self.row_size(next);
        let operator = |kind| matches!(kind, Kind::Operator | Kind::Either);
        let ends = self.kind.is_operand() || self.kind == Kind::Close;
        let starts = next.kind.is_operand() || next.kind == Kind::Open || next.leads;
        let widest = match (self.kind, next.kind) {
            (Kind::Punct, _) | (_, Kind::Punct) => BY_OPERAND,
            (a, b) if operator(a) && operator(b) => BETWEEN_OPERATORS,
            (Kind::Word, _) | (_, Kind::Word) => BY_OPERATOR,
            _ if ends && starts => BY_OPERAND,
            _ => BY_OPERATOR,
        };
        gap >= -0.35 * size && gap <= widest * size
    }
}

/// How the units stand by one another, found before what is stacked is told
/// from the lines of text it stands between.
#[derive(Default)]
struct Near {
    /// Whether each unit stands beside an operand or a fence on its row.
    level: Vec<bool>,
    /// What each unit is a script of.
    scripts: BTreeMap<usize, Vec<usize>>,
    /// Each unit that stands over or under another, with that one.
    stacked: Vec<(usize, usize)>,
}

/// The page asked for more comparisons than its glyphs account for.
struct Overrun;

/// Sets of units and bars, each with the box of all it holds.
struct Groups {
    parent: Vec<usize>,
    boxes: Vec<Rect>,
}

impl Groups {
    fn root(&mut self, mut at: usize) -> usize {
        while self.parent[at] != at {
            self.parent[at] = self.parent[self.parent[at]];
            at = self.parent[at];
        }
        at
    }

    /// Joins the sets `a` and `b` are in; whether they were two.
    fn join(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        let (first, second) = (a.min(b), a.max(b));
        if first != second {
            self.parent[second] = first;
            self.boxes[first] = self.boxes[first].union(self.boxes[second]);
        }
        first != second
    }

    fn rect(&mut self, at: usize) -> Rect {
        let root = self.root(at);
        self.boxes[root]
    }
}

/// Boxes by the cells of the page they stand in.
struct Index {
    cell: f64,
    cells: BTreeMap<(i64, i64), Vec<usize>>,
}

impl Index {
    fn cells(&self, rect: Rect) -> Option<(i64, i64, i64, i64)> {
        let cell = |v: f64| {
            let at = (v / self.cell).floor();
            (at.abs() < 1e9).then_some(at as i64)
        };
        let (x0, x1) = (cell(rect.x0)?, cell(rect.x1)?);
        let (y0, y1) = (cell(rect.y0)?, cell(rect.y1)?);
        let count = (x1 - x0 + 1).max(0).saturating_mul((y1 - y0 + 1).max(0));
        (count <= MAX_CELLS).then_some((x0, y0, x1, y1))
    }

    fn insert(&mut self, at: usize, rect: Rect) {
        if let Some((x0, y0, x1, y1)) = self.cells(rect) {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    self.cells.entry((x, y)).or_default().push(at);
                }
            }
        }
    }
}

/// The page's units and bars as they are joined. A **node** is a unit, or a
/// bar counted on after the units.
struct Zones<'a> {
    sheet: &'a Sheet,
    groups: Groups,
    /// Whether each bar is part of a frame or of a ruled table, and so the
    /// edge of what stands beside it.
    ruled: Vec<bool>,
    /// The rules across the line that such a bar meets, by their places in
    /// [`Sheet::posts`].
    posts: Index,
    /// Each node's place on its row; `None` for a word, and for a bar that is
    /// no fraction's.
    places: Vec<Option<Place>>,
    units: Index,
    bars: Index,
    /// How many more comparisons the page may ask for.
    budget: usize,
}

impl<'a> Zones<'a> {
    fn new(sheet: &'a Sheet) -> Zones<'a> {
        let mut sizes: Vec<f64> = sheet
            .units
            .iter()
            .filter(|unit| unit.seed)
            .map(|unit| unit.size)
            .collect();
        crate::sort::by(&mut sizes, f64::total_cmp);
        let cell = sizes.get(sizes.len() / 2).copied().unwrap_or(1.0).max(1e-3);
        let index = || Index {
            cell,
            cells: BTreeMap::new(),
        };
        let (mut units, mut bars) = (index(), index());
        let count = sheet.units.len() + sheet.bars.len();
        let mut boxes = Vec::with_capacity(count);
        for (at, unit) in sheet.units.iter().enumerate() {
            let rect = extent(unit);
            units.insert(at, rect);
            boxes.push(rect);
        }
        for bar in &sheet.bars {
            let rect = stretch(bar);
            bars.insert(boxes.len(), rect);
            boxes.push(rect);
        }
        Zones {
            sheet,
            groups: Groups {
                parent: (0..count).collect(),
                boxes,
            },
            ruled: vec![false; sheet.bars.len()],
            posts: index(),
            places: vec![None; count],
            units,
            bars,
            budget: count
                .saturating_mul(256)
                .saturating_add(MAX_MATH_GLYPHS * MAX_MATH_GLYPHS),
        }
    }

    fn spend(&mut self, work: usize) -> Result<(), Overrun> {
        self.budget = self.budget.checked_sub(work).ok_or(Overrun)?;
        Ok(())
    }

    /// The units whose cells `rect` meets, in the page's order.
    fn units_near(&mut self, rect: Rect) -> Result<Vec<usize>, Overrun> {
        let (found, work) = near(&self.units, rect, self.budget)?;
        self.spend(work)?;
        Ok(found)
    }

    /// The bars whose cells `rect` meets, by their nodes.
    fn bars_near(&mut self, rect: Rect) -> Result<Vec<usize>, Overrun> {
        let (found, work) = near(&self.bars, rect, self.budget)?;
        self.spend(work)?;
        Ok(found)
    }

    /// The bar the node `at` is.
    fn bar(&self, at: usize) -> Bar {
        self.sheet.bars[at - self.sheet.units.len()]
    }

    fn join(&mut self) -> Result<(), Overrun> {
        self.find_walls()?;
        for (at, unit) in self.sheet.units.iter().enumerate() {
            if unit.kind != Kind::Prose {
                let beside = if unit.kind.is_fence() || is_radical(unit) {
                    self.size_beside(at)?
                } else {
                    unit.size
                };
                self.places[at] = Some(Place::of(self.sheet, unit, beside));
            }
        }
        let mut near = Near {
            level: vec![false; self.sheet.units.len()],
            ..Near::default()
        };
        for at in 0..self.sheet.units.len() {
            if let Some(place) = self.places[at] {
                self.join_neighbours(at, &place, &mut near)?;
            }
        }
        self.join_stacked(near)?;
        self.join_radicals()?;
        self.join_bars()?;
        self.join_fences()?;
        // A script or a limit stands between two units of a row, so the space
        // between them is the space between all that hangs on the one and all
        // that hangs on the other.
        while self.join_rows()? {}
        Ok(())
    }

    /// The size of what the delimiter or the radical sign at `at` encloses;
    /// its own where that is nothing.
    fn size_beside(&mut self, at: usize) -> Result<f64, Overrun> {
        let unit = &self.sheet.units[at];
        let reach = |inside: bool| if inside { height(unit) } else { 0.0 };
        let around = Rect {
            x0: unit.from - reach(matches!(unit.kind, Kind::Close | Kind::Either)),
            x1: unit.to + reach(unit.kind != Kind::Close),
            ..unit.ink
        };
        let mut found: f64 = 0.0;
        for other in self.units_near(around)? {
            let next = &self.sheet.units[other];
            if !grows(next)
                && next.to > around.x0
                && next.from < around.x1
                && (unit.ink.y0..=unit.ink.y1).contains(&next.ink.mid_y())
            {
                found = found.max(next.size);
            }
        }
        Ok(if found > 0.0 {
            found.min(height(unit))
        } else {
            unit.size
        })
    }

    /// The unit at `at` with those after it on its row and those that are its
    /// scripts. What stands over or under it goes to `near`.
    fn join_neighbours(
        &mut self,
        at: usize,
        place: &Place,
        near: &mut Near,
    ) -> Result<(), Overrun> {
        let unit = &self.sheet.units[at];
        let em = unit.size;
        let around = Rect {
            x0: unit.from - BETWEEN_OPERATORS * em,
            y0: unit.ink.y0.min(unit.baseline) - BY_OPERATOR * em,
            x1: unit.to + BETWEEN_OPERATORS * em,
            y1: unit.ink.y1.max(unit.baseline + 0.8 * em) + BY_OPERATOR * em,
        };
        for other in self.units_near(around)? {
            let Some(next) = self.places[other].filter(|_| other != at) else {
                continue;
            };
            let small = &self.sheet.units[other];
            if self.walled(unit.ink, small.ink)? {
                continue;
            }
            if next.middle() > place.middle()
                && place.is_on_row(&next)
                && place.is_beside(&next, next.from - place.to)
            {
                near.level[at] |= next.kind.is_operand() || next.kind.is_fence();
                near.level[other] |= place.kind.is_operand() || place.kind.is_fence();
                self.groups.join(at, other);
            }
            if is_script(small, unit, place) {
                near.scripts.entry(other).or_default().push(at);
                self.groups.join(at, other);
            } else if is_limit(small, unit, place) || is_accent(small, unit) {
                near.stacked.push((other, at));
            }
        }
        Ok(())
    }

    /// What stands over or under a unit as its limit or its accent. Lines of
    /// text stand over one another as well: what is a script on the one line
    /// is no limit of the other, nor is what a fraction there divides, and an
    /// arrow between two operands of the one is not drawn over the other.
    fn join_stacked(&mut self, near: Near) -> Result<(), Overrun> {
        for (at, base) in near.stacked {
            let (unit, on) = (&self.sheet.units[at], &self.sheet.units[base]);
            let on_line = near.level[at] && entry(&unit.text, Form::Infix).is_some();
            let bases = near.scripts.get(&at).map_or(&[][..], Vec::as_slice);
            self.spend(bases.len())?;
            let place = self.places[base];
            let elsewhere = bases.iter().any(|other| {
                self.places[*other]
                    .zip(place)
                    .is_some_and(|(other, place)| !other.is_on_row(&place))
            });
            if elsewhere || (on_line && unit.size >= on.size) || self.is_divided(unit, on)? {
                continue;
            }
            self.groups.join(base, at);
        }
        Ok(())
    }

    /// Whether `s`, over or under `base`, stands against the bar of a fraction
    /// on its far side, which `base` is no part of.
    fn is_divided(&mut self, s: &Unit, base: &Unit) -> Result<bool, Overrun> {
        let reach = FROM_BAR * s.size;
        let over = s.ink.mid_y() > base.ink.mid_y();
        let far = Rect {
            y0: if over { s.ink.y1 } else { s.ink.y0 - reach },
            y1: if over { s.ink.y1 + reach } else { s.ink.y0 },
            ..s.ink
        };
        let slack = 0.1 * base.size;
        Ok(self.bars_near(far)?.into_iter().any(|bar| {
            let bar = self.bar(bar);
            (far.y0..=far.y1).contains(&bar.at)
                && (bar.from..=bar.to).contains(&s.ink.mid_x())
                && (base.ink.x0 < bar.from - slack || base.ink.x1 > bar.to + slack)
        }))
    }

    /// Each radical sign with the bar its top runs into, all that stands
    /// under the bar, and its degree.
    fn join_radicals(&mut self) -> Result<(), Overrun> {
        for at in 0..self.sheet.units.len() {
            let sign = &self.sheet.units[at];
            let Some(place) = self.places[at].filter(|place| place.radical) else {
                continue;
            };
            let em = sign.size;
            let corner = Rect {
                x0: sign.ink.x1 - 0.2 * em,
                y0: sign.ink.y1 - 0.3 * em,
                x1: sign.ink.x1 + 0.2 * em,
                y1: sign.ink.y1 + 0.3 * em,
            };
            let bars = self.bars_near(corner)?;
            let Some(bar) = bars
                .into_iter()
                .find(|bar| is_overbar(sign, &self.bar(*bar)))
            else {
                continue;
            };
            self.groups.join(at, bar);
            let line = self.bar(bar);
            self.join_region(
                at,
                Rect {
                    x0: line.from,
                    y0: sign.ink.y0,
                    x1: line.to,
                    y1: line.at,
                },
                false,
            )?;
            // The degree stands in the sign's hook, left of its stem.
            let hook = Rect {
                x0: sign.ink.x0 - em,
                y0: sign.ink.mid_y(),
                x1: sign.ink.x1,
                y1: sign.ink.y1 + em,
            };
            for other in self.units_near(hook)? {
                if self.places[other].is_some()
                    && self.sheet.units[other].size <= SCRIPT * place.sizes.0
                    && is_degree(&self.sheet.units[other], sign)
                {
                    self.groups.join(at, other);
                }
            }
        }
        Ok(())
    }

    /// Everything that stands in `rect` to the node `to`: the units, words too
    /// where `words` says so, and the bars.
    fn join_region(&mut self, to: usize, rect: Rect, words: bool) -> Result<(), Overrun> {
        for other in self.units_near(rect)? {
            let ink = self.sheet.units[other].ink;
            if (words || self.places[other].is_some())
                && (rect.x0..=rect.x1).contains(&ink.mid_x())
                && (rect.y0..=rect.y1).contains(&ink.mid_y())
            {
                self.groups.join(to, other);
            }
        }
        for other in self.bars_near(rect)? {
            let bar = self.bar(other);
            let slack = 0.05 * (rect.x1 - rect.x0);
            if bar.from >= rect.x0 - slack
                && bar.to <= rect.x1 + slack
                && (rect.y0..=rect.y1).contains(&bar.at)
            {
                self.groups.join(to, other);
            }
        }
        Ok(())
    }

    /// Each bar that divides or covers mathematics, the shortest first, with
    /// what stands on it and under it and what stands beside it on its row.
    fn join_bars(&mut self) -> Result<(), Overrun> {
        let first = self.sheet.units.len();
        let mut order: Vec<usize> = (first..first + self.sheet.bars.len()).collect();
        crate::sort::by(&mut order, |a, b| {
            let length = |at: usize| self.bar(at).to - self.bar(at).from;
            length(*a).total_cmp(&length(*b))
        });
        for at in order {
            let bar = self.bar(at);
            if self.groups.root(at) != at || self.ruled[at - first] {
                continue;
            }
            let above = self.beside_bar(&bar, true)?;
            let below = self.beside_bar(&bar, false)?;
            let (Some(above), Some(below)) = (above, below) else {
                continue;
            };
            let em = above.size.max(below.size);
            let long = bar.to - bar.from;
            let content = above.length.max(below.length);
            if em == 0.0 || content < long - OVERHANG * em || bar.thick > 0.25 * em {
                continue;
            }
            // With content on one side alone it is a line over or under it,
            // and as long as it is.
            if (above.size == 0.0 || below.size == 0.0) && (content - long).abs() > 0.3 * em {
                continue;
            }
            for other in above.units.into_iter().chain(below.units) {
                self.groups.join(at, other);
            }
            self.join_beside_bar(at, em)?;
        }
        Ok(())
    }

    /// Finds the bars that are part of a frame or of a ruled table: one that
    /// meets a rule across the line, or goes on into another of its kind.
    fn find_walls(&mut self) -> Result<(), Overrun> {
        let mut posts = Index {
            cell: self.units.cell,
            cells: BTreeMap::new(),
        };
        for (at, post) in self.sheet.posts.iter().enumerate() {
            posts.insert(
                at,
                Rect {
                    x0: post.at,
                    y0: post.from,
                    x1: post.at,
                    y1: post.to,
                },
            );
        }
        let first = self.sheet.units.len();
        for (at, bar) in self.sheet.bars.iter().enumerate() {
            let near_by = bar.thick.max(0.75);
            let ends = Rect {
                x0: bar.from - 2.0 * near_by,
                y0: bar.at - near_by,
                x1: bar.to + 2.0 * near_by,
                y1: bar.at + near_by,
            };
            let (meets, work) = near(&posts, ends, self.budget)?;
            self.spend(work)?;
            let meets = meets.into_iter().any(|post| {
                let post = &self.sheet.posts[post];
                post.at >= bar.from - near_by - post.thick
                    && post.at <= bar.to + near_by + post.thick
                    && post.from <= bar.at + near_by
                    && post.to >= bar.at - near_by
            });
            let goes_on = !meets
                && self.bars_near(ends)?.into_iter().any(|other| {
                    let next = self.bar(other);
                    other != first + at
                        && (next.at - bar.at).abs() <= 0.25 * near_by
                        && ((next.from - bar.to).abs() <= near_by
                            || (bar.from - next.to).abs() <= near_by)
                });
            self.ruled[at] = meets || goes_on;
        }
        if self.ruled.contains(&true) {
            self.posts = posts;
        }
        Ok(())
    }

    /// Whether a ruled line stands between the middles of `a` and `b`.
    fn walled(&mut self, a: Rect, b: Rect) -> Result<bool, Overrun> {
        if self.posts.cells.is_empty() {
            return Ok(false);
        }
        let (a, b) = ((a.mid_x(), a.mid_y()), (b.mid_x(), b.mid_y()));
        let between = Rect {
            x0: a.0.min(b.0),
            y0: a.1.min(b.1),
            x1: a.0.max(b.0),
            y1: a.1.max(b.1),
        };
        // Where the line from the one to the other has gone `along` of its way
        // on the first axis, it stands there on the second.
        let crosses = |from: (f64, f64), to: (f64, f64), wall: &Bar| {
            let along = (wall.at - from.0) / (to.0 - from.0);
            let there = from.1 + along * (to.1 - from.1);
            (0.0..=1.0).contains(&along) && wall.from <= there && there <= wall.to
        };
        let (posts, work) = near(&self.posts, between, self.budget)?;
        self.spend(work)?;
        if posts
            .into_iter()
            .any(|post| crosses(a, b, &self.sheet.posts[post]))
        {
            return Ok(true);
        }
        let first = self.sheet.units.len();
        Ok(self
            .bars_near(between)?
            .into_iter()
            .any(|bar| self.ruled[bar - first] && crosses((a.1, a.0), (b.1, b.0), &self.bar(bar))))
    }

    /// What stands nearest a bar on one side of it. `None` where that is a
    /// word, or is spread along the bar as a table's cells are.
    fn beside_bar(&mut self, bar: &Bar, above: bool) -> Result<Option<Part>, Overrun> {
        let reach = 1.5 * self.units.cell;
        let rect = Rect {
            x0: bar.from,
            y0: if above { bar.at } else { bar.at - reach },
            x1: bar.to,
            y1: if above { bar.at + reach } else { bar.at },
        };
        let mut side = Part::default();
        let mut boxes: Vec<Rect> = Vec::new();
        for other in self.units_near(rect)? {
            let unit = &self.sheet.units[other];
            let em = self.places[other].map_or(unit.size, |place| place.sizes.0);
            let gap = if above {
                unit.ink.y0 - bar.at
            } else {
                bar.at - unit.ink.y1
            };
            let slack = 0.05 * em;
            if unit.ink.mid_x() < bar.from - slack
                || unit.ink.mid_x() > bar.to + slack
                || gap < -0.1 * em
                || gap > FROM_BAR * em
            {
                continue;
            }
            let ink = unit.ink;
            let foot = Rect {
                y0: bar.at,
                y1: bar.at,
                ..ink
            };
            if self.walled(ink, foot)? {
                continue;
            }
            if self.places[other].is_none() {
                return Ok(None);
            }
            side.size = side.size.max(em);
            side.units.push(other);
            boxes.push(self.groups.rect(other));
        }
        crate::sort::by(&mut boxes, |a, b| a.x0.total_cmp(&b.x0));
        let mut whole: Option<Rect> = None;
        for next in boxes {
            whole = Some(match whole {
                Some(whole) if next.x0 - whole.x1 > OVERHANG * side.size => return Ok(None),
                Some(whole) => whole.union(next),
                None => next,
            });
        }
        side.length = whole.map_or(0.0, |whole| whole.x1 - whole.x0);
        Ok(Some(side))
    }

    /// The fraction whose bar is at `at` and whose parts are `em` large with
    /// what stands beside it on its row, the base it is a script of and the
    /// scripts at its end.
    fn join_beside_bar(&mut self, at: usize, em: f64) -> Result<(), Overrun> {
        let bar = self.bar(at);
        let place = Place::of_fraction(&bar, em);
        self.places[at] = Some(place);
        let whole = self.groups.rect(at);
        // Its row may be set twice as large as its parts.
        let reach = 2.0 * BY_OPERATOR * em;
        let around = Rect {
            x0: bar.from - reach,
            y0: whole.y0.min(bar.at - em),
            x1: bar.to + reach,
            y1: whole.y1.max(bar.at + em),
        };
        let mut near = self.units_near(around)?;
        near.extend(self.bars_near(around)?);
        for other in near {
            let Some(next) = self.places[other].filter(|_| other != at) else {
                continue;
            };
            let before = next.middle() < place.middle();
            let (left, right) = if before {
                (&next, &place)
            } else {
                (&place, &next)
            };
            let gap = right.from - left.to;
            let extents = self.groups.boxes[other];
            if self.walled(stretch(&bar), extents)? {
                continue;
            }
            let on_row = left.is_on_row(right) && left.is_beside(right, gap);
            let script = self.sheet.units.get(other).is_some_and(|unit| {
                if before {
                    // The base stands on the row its fraction is raised or
                    // lowered from.
                    let base = next.em();
                    next.takes(em)
                        && (-tuck(&next) * base..=AFTER_BASE * base).contains(&gap)
                        && unit.kind != Kind::Open
                        && bar.at >= unit.ink.y0.min(unit.baseline) - 0.5 * base
                        && bar.at <= unit.ink.y1.max(unit.baseline + 0.8 * base) + em
                } else {
                    unit.kind.is_operand()
                        && unit.size <= em
                        && (-0.25 * em..=AFTER_BASE * em).contains(&gap)
                        && unit.baseline <= whole.y1
                        && unit.baseline >= whole.y0 - 0.5 * em
                }
            });
            if on_row || script {
                self.groups.join(at, other);
            }
        }
        Ok(())
    }

    /// Each pair of tall fences with all that stands between them, and a lone
    /// one that opens with the rows after it.
    fn join_fences(&mut self) -> Result<(), Overrun> {
        let mut fences: Vec<usize> = (0..self.sheet.units.len())
            .filter(|at| {
                self.places[*at].is_some_and(|place| place.kind.is_fence() && place.is_tall())
            })
            .collect();
        crate::sort::by(&mut fences, |a, b| {
            self.sheet.units[*a]
                .from
                .total_cmp(&self.sheet.units[*b].from)
        });
        // The ones nothing has closed yet, on every line of the page.
        let mut open: Vec<usize> = Vec::new();
        for at in fences {
            let unit = &self.sheet.units[at];
            let partner = if unit.kind == Kind::Open {
                None
            } else {
                self.spend(open.len())?;
                let pairs = |other: &&usize| is_pair(&self.sheet.units[**other], unit);
                open.iter().rfind(pairs).copied()
            };
            match partner {
                Some(partner) => {
                    let left = &self.sheet.units[partner];
                    let slack = 0.1 * unit.size;
                    let between = Rect {
                        x0: left.ink.x0,
                        y0: left.ink.y0.min(unit.ink.y0) - slack,
                        x1: unit.ink.x1,
                        y1: left.ink.y1.max(unit.ink.y1) + slack,
                    };
                    // What a fence between them opens, they close.
                    open.retain(|other| {
                        let ink = self.sheet.units[*other].ink;
                        !(between.x0..=between.x1).contains(&ink.mid_x())
                            || !(between.y0..=between.y1).contains(&ink.mid_y())
                    });
                    self.join_region(at, between, true)?;
                }
                None if unit.kind != Kind::Close => open.push(at),
                None => {}
            }
        }
        for at in open {
            if self.sheet.units[at].kind == Kind::Open {
                self.join_cases(at)?;
            }
        }
        Ok(())
    }

    /// The rows after the tall fence at `at`, which nothing closes: what
    /// stands within its height to its right, column after column.
    fn join_cases(&mut self, at: usize) -> Result<(), Overrun> {
        let fence = &self.sheet.units[at];
        let em = self.places[at].map_or(fence.size, |place| place.sizes.0);
        let sheet = self.sheet;
        // Whether a unit stands where the fence's own line goes on: rows are
        // an em apart and more.
        let on_line = |unit: &Unit| (axis(sheet, unit) - fence.ink.mid_y()).abs() <= 0.3 * em;
        let mut rows = Rect {
            x0: fence.to - 0.2 * em,
            y0: fence.ink.y0 - 0.2 * em,
            x1: fence.to,
            y1: fence.ink.y1 + 0.2 * em,
        };
        let mut taken: Vec<usize> = Vec::new();
        let mut on_middle = false;
        loop {
            let first = taken.is_empty();
            let next = Rect {
                x0: rows.x1 - 0.2 * em,
                x1: rows.x1 + if first { em } else { COLUMN * em },
                ..rows
            };
            let mut edge = rows.x1;
            for other in self.units_near(next)? {
                let unit = &self.sheet.units[other];
                if other == at
                    || unit.from < rows.x0
                    || unit.from > next.x1
                    || !(next.y0..=next.y1).contains(&unit.ink.mid_y())
                    || taken.binary_search(&other).is_ok()
                {
                    continue;
                }
                // After a formula set in a line of text the sentence goes on,
                // on the line no row of an even number of them stands on.
                if on_line(unit) && !first && !on_middle {
                    continue;
                }
                on_middle |= on_line(unit);
                taken.push(other);
                edge = edge.max(unit.to);
            }
            crate::sort::ascending(&mut taken);
            self.spend(taken.len())?;
            if edge <= rows.x1 {
                break;
            }
            rows.x1 = edge;
        }
        for other in taken {
            self.groups.join(at, other);
        }
        self.join_region(at, rows, false)
    }

    /// Joins the sets that stand beside each other on a row, the space
    /// between them measured from all that each holds; whether any were.
    fn join_rows(&mut self) -> Result<bool, Overrun> {
        let mut sets: BTreeMap<usize, Vec<Place>> = BTreeMap::new();
        let mut homes: Vec<usize> = Vec::with_capacity(self.places.len());
        for at in 0..self.places.len() {
            let root = self.groups.root(at);
            homes.push(root);
            if let Some(place) = self.places[at] {
                sets.entry(root).or_default().push(place);
            }
        }
        let mut joined = false;
        for (root, places) in &sets {
            let whole = self.groups.rect(*root);
            let em = places.iter().map(|place| place.sizes.0).fold(0.0, f64::max);
            let after = Rect {
                x0: whole.x1 - AFTER_BASE * em,
                x1: whole.x1 + 2.0 * BETWEEN_OPERATORS * em,
                ..whole
            };
            let mut near = self.units_near(after)?;
            near.extend(self.bars_near(after)?);
            for other in near {
                let (Some(next), Some(others)) = (self.places[other], sets.get(&homes[other]))
                else {
                    continue;
                };
                if self.groups.root(other) == self.groups.root(*root) {
                    continue;
                }
                self.spend(places.len() + others.len())?;
                // The last of the one on the row, and the first of the other.
                let last = places
                    .iter()
                    .filter(|place| place.middle() < next.middle() && place.is_on_row(&next))
                    .max_by(|a, b| a.to.total_cmp(&b.to));
                let first = !others
                    .iter()
                    .any(|place| place.middle() < next.middle() && place.is_on_row(&next));
                let Some(last) = last.filter(|_| first) else {
                    continue;
                };
                let own = self.groups.rect(other);
                let start = if own.x0 > last.to {
                    own.x0.min(next.from)
                } else {
                    next.from
                };
                let gap = start - whole.x1.max(last.to);
                let size = last.row_size(&next);
                let within =
                    gap >= -AFTER_BASE * em && gap <= BY_OPERATOR * size && is_open(places, last);
                if (last.is_beside(&next, gap) || within)
                    && !self.walled(last.extent(), next.extent())?
                {
                    joined |= self.groups.join(*root, other);
                }
            }
        }
        Ok(joined)
    }

    /// The sets that are formulas, in the order the page reads them.
    fn take(&mut self) -> Vec<Found> {
        let mut sets: BTreeMap<usize, Found> = BTreeMap::new();
        for at in 0..self.groups.parent.len() {
            let set = sets.entry(self.groups.root(at)).or_default();
            match at.checked_sub(self.sheet.units.len()) {
                Some(bar) => set.bars.push(bar),
                None => set.units.push(at),
            }
        }
        sets.retain(|_, set| self.is_formula(&set.units));
        let mut found: Vec<Found> = Vec::new();
        for (root, set) in &sets {
            let mut set = set.clone();
            let glyphs: usize = set
                .units
                .iter()
                .map(|at| self.sheet.units[*at].chars.len())
                .sum();
            set.refused = glyphs + set.bars.len() > MAX_MATH_GLYPHS;
            set.display = self.stands_alone(*root, &sets);
            if !set.display && !set.refused {
                self.trim(&mut set.units);
                if !self.is_formula(&set.units) {
                    continue;
                }
            }
            found.push(set);
        }
        let start = |found: &Found| {
            found
                .units
                .iter()
                .filter_map(|at| self.sheet.units[*at].chars.first())
                .min()
                .copied()
        };
        crate::sort::by(&mut found, |a, b| start(a).cmp(&start(b)));
        found
    }

    /// Everything that may be mathematics as one zone that is not read.
    fn whole(&self) -> Found {
        Found {
            units: (0..self.sheet.units.len())
                .filter(|at| self.places[*at].is_some())
                .collect(),
            refused: true,
            ..Found::default()
        }
    }

    /// Whether a set of units is a formula: it holds a seed and something the
    /// seed is said of. Numbers with their signs and their units are numbers.
    fn is_formula(&self, units: &[usize]) -> bool {
        let units = || units.iter().map(|at| &self.sheet.units[*at]);
        let start = units().map(|unit| unit.from).fold(f64::INFINITY, f64::min);
        let measure = |unit: &Unit| {
            matches!(unit.kind, Kind::Number | Kind::Punct)
                || unit.text.chars().all(char::is_numeric)
                || (unit.text == "\u{2212}" && unit.from <= start)
                || matches!(
                    unit.text.as_str(),
                    "%" | "\u{00B0}" | "\u{2032}" | "\u{2033}" | "\u{2034}"
                )
        };
        // A word is in a set for the tall fences round it.
        let operand = |unit: &Unit| unit.kind.is_operand() || unit.kind == Kind::Prose;
        units().any(|unit| unit.seed) && units().any(operand) && !units().all(measure)
    }

    /// Whether nothing but formulas, `sets`, stands near the ends of the one
    /// at `root` on the lines it stands on.
    fn stands_alone(&mut self, root: usize, sets: &BTreeMap<usize, Found>) -> bool {
        let whole = self.groups.rect(root);
        let Some(set) = sets.get(&root) else {
            return false;
        };
        let em = set
            .units
            .iter()
            .map(|at| self.sheet.units[*at].size)
            .fold(0.0, f64::max);
        let sheet = self.sheet;
        !sheet.units.iter().enumerate().any(|(at, unit)| {
            unit.to >= whole.x0 - IN_LINE * em
                && unit.from <= whole.x1 + IN_LINE * em
                && (whole.y0..=whole.y1).contains(&axis(sheet, unit))
                && !sets.contains_key(&self.groups.root(at))
        })
    }

    /// Takes off the ends of a formula set in a line of text what is the
    /// sentence's: its punctuation, a fence whose partner is prose's, and an
    /// operator with nothing on its other side.
    fn trim(&self, units: &mut Vec<usize>) {
        loop {
            let ends = [
                self.dangling(units, Form::Prefix),
                self.dangling(units, Form::Postfix),
            ];
            if ends == [None, None] {
                return;
            }
            units.retain(|at| !ends.contains(&Some(*at)));
        }
    }

    /// The first unit of a set, for [`Form::Prefix`], or the last, where the
    /// set is no formula's reason to hold it.
    fn dangling(&self, units: &[usize], form: Form) -> Option<usize> {
        let sheet = self.sheet;
        let end = units.iter().copied().min_by(|a, b| {
            let (a, b) = (&sheet.units[*a], &sheet.units[*b]);
            match form {
                Form::Prefix => a.from.total_cmp(&b.from),
                _ => b.to.total_cmp(&a.to),
            }
        })?;
        let (unit, place) = (&sheet.units[end], self.places[end]?);
        let of = |at: &usize| Some((&sheet.units[*at], self.places[*at]?));
        // What hangs on something as its script, its limit or its accent is
        // its own.
        let hangs = units
            .iter()
            .filter(|at| **at != end)
            .filter_map(of)
            .any(|(base, on)| {
                !on.is_on_row(&place)
                    && (is_script(unit, base, &on)
                        || is_limit(unit, base, &on)
                        || is_accent(unit, base))
            });
        // Its partner is on its row, on the side the formula is.
        let row = || {
            units
                .iter()
                .filter_map(of)
                .map(|(_, other)| other)
                .filter(|other| other.is_on_row(&place))
        };
        let of_kind = |kind| row().filter(|other| other.kind == kind).count();
        let dangling = match unit.kind {
            Kind::Punct => true,
            Kind::Operator => {
                entry(&unit.text, Form::Infix).is_some() && entry(&unit.text, form).is_none()
            }
            Kind::Open => form == Form::Postfix || of_kind(Kind::Open) > of_kind(Kind::Close),
            Kind::Close => form == Form::Prefix || of_kind(Kind::Close) > of_kind(Kind::Open),
            _ => false,
        };
        (dangling && !hangs && !place.is_tall()).then_some(end)
    }
}

/// What the cells `rect` meets hold, in order, and what finding it cost:
/// each thing in them once, and putting so many in order.
fn near(index: &Index, rect: Rect, budget: usize) -> Result<(Vec<usize>, usize), Overrun> {
    let mut found = Vec::new();
    let mut work = 1;
    if let Some((x0, y0, x1, y1)) = index.cells(rect) {
        for x in x0..=x1 {
            for (_, cell) in index.cells.range((x, y0)..=(x, y1)) {
                found.extend_from_slice(cell);
                let order = found.len().checked_ilog2().unwrap_or(0) as usize;
                work = 1 + found.len() * (1 + order);
                if work > budget {
                    return Err(Overrun);
                }
            }
        }
    }
    crate::sort::ascending(&mut found);
    found.dedup();
    Ok((found, work))
}

/// What stands on one side of a bar.
#[derive(Default)]
struct Part {
    units: Vec<usize>,
    /// The size of the largest; zero where there is nothing.
    size: f64,
    /// How long they are, with all that hangs on them.
    length: f64,
}

/// All of a unit: its advance and its ink.
fn extent(unit: &Unit) -> Rect {
    unit.ink.union(Rect {
        x0: unit.from,
        y0: unit.baseline,
        x1: unit.to,
        y1: unit.baseline,
    })
}

/// A bar's box.
pub(super) fn stretch(bar: &Bar) -> Rect {
    Rect {
        x0: bar.from,
        y0: bar.at - bar.thick / 2.0,
        x1: bar.to,
        y1: bar.at + bar.thick / 2.0,
    }
}

/// Whether a fence opened on the row `last` stands on is not closed by then.
fn is_open(places: &[Place], last: &Place) -> bool {
    let row = || {
        places
            .iter()
            .filter(|place| place.from <= last.from && !place.is_tall() && place.is_on_row(last))
    };
    row().filter(|place| place.kind == Kind::Open).count()
        > row().filter(|place| place.kind == Kind::Close).count()
}

fn is_radical(unit: &Unit) -> bool {
    unit.text == "\u{221A}"
}

/// Whether a unit is of a kind that is drawn as large as what it stands
/// beside.
fn grows(unit: &Unit) -> bool {
    unit.kind.is_fence()
        || is_radical(unit)
        || (unit.kind == Kind::Operator
            && [Form::Prefix, Form::Infix, Form::Postfix]
                .into_iter()
                .any(|form| entry(&unit.text, form).is_some_and(|entry| entry.largeop)))
}

/// How large a unit that grows is drawn: its size, or its height where parts
/// of a size of their own build it.
fn height(unit: &Unit) -> f64 {
    unit.size.max(unit.ink.height())
}

/// Where a unit's mathematical axis stands: over its baseline, or through the
/// middle of what grows, which is centred on it.
fn axis(sheet: &Sheet, unit: &Unit) -> f64 {
    if grows(unit) {
        unit.ink.mid_y()
    } else {
        unit.baseline + sheet.axis * unit.size
    }
}

/// How far into its base a script may start, in ems: an operator such as an
/// integral leans over its lower limit.
fn tuck(base: &Place) -> f64 {
    if base.kind == Kind::Operator || base.is_tall() {
        0.6
    } else {
        0.25
    }
}

/// Whether the smaller `s` hangs on `base`, which stands at `place`, as a
/// script: beside it, on either side, raised or lowered. A script stands as
/// near what follows it, so this joins it to that too.
fn is_script(s: &Unit, base: &Unit, place: &Place) -> bool {
    let em = place.em();
    if !place.takes(s.size) {
        return false;
    }
    if !place.is_tall() && (s.baseline - base.baseline).abs() < 0.08 * em {
        return false;
    }
    let bottom = base.ink.y0.min(base.baseline - 0.2 * em);
    let top = base.ink.y1.max(base.baseline + 0.8 * em);
    if s.baseline > top || s.baseline + 0.45 * s.size < bottom {
        return false;
    }
    if s.from + s.to > base.from + base.to {
        let gap = s.from - base.to;
        base.kind != Kind::Open && gap >= -tuck(place) * em && gap <= AFTER_BASE * em
    } else if base.kind == Kind::Close {
        false
    } else {
        let gap = base.from - s.to;
        let widest = if base.kind.is_operand() || matches!(base.kind, Kind::Open | Kind::Either) {
            BY_OPERAND
        } else {
            BY_OPERATOR
        };
        gap >= -0.25 * em && gap <= widest * em
    }
}

/// Whether the smaller `s` stands over or under `base`, which stands at
/// `place`, as a limit does. A large operator and a named function hold theirs
/// furthest off, an arrow and an equals sign nearer.
fn is_limit(s: &Unit, base: &Unit, place: &Place) -> bool {
    let em = place.em();
    if base.kind.is_fence() || !place.takes(s.size) {
        return false;
    }
    let along = base
        .only()
        .is_some_and(|c| operators::axis(c) == StretchAxis::Inline);
    let (furthest, off_centre) = if place.grows || base.kind == Kind::Function {
        (0.45, f64::INFINITY)
    } else if along {
        (0.35, f64::INFINITY)
    } else {
        (0.3, AFTER_BASE)
    };
    let gap = -s.ink.shared_y(base.ink);
    let advance = Rect {
        x0: base.from.min(base.ink.x0),
        x1: base.to.max(base.ink.x1),
        ..base.ink
    };
    (-0.1 * em..=furthest * em).contains(&gap)
        && s.ink.shared_x(advance) > 0.0
        && (s.ink.mid_x() - base.ink.mid_x()).abs() <= off_centre * em
}

/// Which side of its base a mark is drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Side {
    Over,
    Under,
    Either,
}

/// The side `c` is drawn on where it is drawn over or under what it belongs
/// to: a mark, a brace, or what stretches along the line.
fn accent_side(c: char) -> Option<Side> {
    Some(match c {
        // The marks named "below", and the braces, brackets and lines that
        // stand under.
        '\u{005F}'
        | '\u{00B8}'
        | '\u{02CD}'
        | '\u{02DB}'
        | '\u{02F7}'
        | '\u{0316}'..='\u{0319}'
        | '\u{031C}'..='\u{0333}'
        | '\u{0339}'..='\u{033C}'
        | '\u{0347}'..='\u{0349}'
        | '\u{034D}'..='\u{034E}'
        | '\u{0353}'..='\u{0356}'
        | '\u{0359}'..='\u{035A}'
        | '\u{035C}'
        | '\u{035F}'
        | '\u{0362}'
        | '\u{20E8}'
        | '\u{20EC}'..='\u{20EF}'
        | '\u{23B5}'
        | '\u{23DD}'
        | '\u{23DF}'
        | '\u{23E1}' => Side::Under,
        '\u{005E}'
        | '\u{0060}'
        | '\u{007E}'
        | '\u{00A8}'
        | '\u{00AF}'
        | '\u{00B4}'
        | '\u{02C6}'..='\u{02DD}'
        | '\u{203E}'
        | '\u{23B4}'
        | '\u{23DC}'
        | '\u{23DE}'
        | '\u{23E0}' => Side::Over,
        c if unicode::is_mark(c) => Side::Over,
        c if operators::axis(c) == StretchAxis::Inline => Side::Either,
        _ => return None,
    })
}

/// Whether `mark` is an accent, an arrow or a brace drawn over or under
/// `base`.
fn is_accent(mark: &Unit, base: &Unit) -> bool {
    let em = base.size.max(mark.size);
    let narrower = (mark.ink.x1 - mark.ink.x0).min(base.ink.x1 - base.ink.x0);
    let gap = -mark.ink.shared_y(base.ink);
    let over = mark.ink.mid_y() > base.ink.mid_y();
    mark.only()
        .and_then(accent_side)
        .is_some_and(|side| side != if over { Side::Under } else { Side::Over })
        && mark.size >= SMALLEST * em
        && (-0.12 * em..=0.35 * em).contains(&gap)
        && mark.ink.shared_x(base.ink) >= 0.4 * narrower
}

/// Whether `fence` closes `open`: they stand as tall and at one height, and
/// one that may do either is the same character on both sides.
fn is_pair(open: &Unit, fence: &Unit) -> bool {
    let near = 0.15 * open.size.max(fence.size) + 0.03 * open.ink.height();
    (open.ink.y0 - fence.ink.y0).abs() <= near
        && (open.ink.y1 - fence.ink.y1).abs() <= near
        && match (open.kind, fence.kind) {
            (Kind::Either, Kind::Either) => open.text == fence.text,
            (Kind::Open | Kind::Either, Kind::Close) | (Kind::Open, Kind::Either) => true,
            _ => false,
        }
}

/// Whether `s`, a script by its size, is the degree of the radical sign
/// `sign`: over its hook, no higher than its top by more than itself.
fn is_degree(s: &Unit, sign: &Unit) -> bool {
    s.to >= sign.ink.x0 - AFTER_BASE * sign.size
        && s.to <= sign.ink.x1 + 0.05 * sign.size
        && s.ink.y0 >= sign.ink.y0 + 0.3 * sign.ink.height()
        && s.ink.y1 <= sign.ink.y1 + s.size
}

/// Whether `bar` is the one over what the radical sign `sign` is of: it
/// starts at the sign's right end, level with its top.
fn is_overbar(sign: &Unit, bar: &Bar) -> bool {
    let em = sign.size;
    (bar.from - sign.ink.x1).abs() <= 0.2 * em
        && (bar.at + bar.thick / 2.0 - sign.ink.y1).abs() <= 0.25 * em
}

#[cfg(test)]
mod tests {
    use super::super::units::Turn;
    use super::*;
    use tinker_pdf_content::TextPosition;

    const EM: f64 = 10.0;

    /// A token `wide` long at `from`, its ink from its baseline to seven
    /// tenths of its size over it.
    fn unit(text: &str, kind: Kind, from: f64, wide: f64, baseline: f64, size: f64) -> Unit {
        Unit {
            chars: vec![TextPosition {
                block: 0,
                line: 0,
                char: 0,
            }],
            text: text.to_owned(),
            kind,
            seed: text.chars().any(|c| u32::from(c) > 0xFF),
            from,
            to: from + wide,
            ink: Rect {
                x0: from,
                y0: baseline,
                x1: from + wide,
                y1: baseline + 0.7 * size,
            },
            baseline,
            size,
        }
    }

    fn letter(text: &str, from: f64, baseline: f64, size: f64) -> Unit {
        unit(text, Kind::Letter, from, 0.5 * size, baseline, size)
    }

    fn sheet(units: Vec<Unit>, bars: Vec<Bar>, posts: Vec<Bar>) -> Sheet {
        Sheet {
            turn: Turn::UPRIGHT,
            units,
            bars,
            posts,
            axis: 0.25,
        }
    }

    fn bar(from: f64, to: f64, at: f64) -> Bar {
        Bar {
            from,
            to,
            at,
            thick: 0.5,
        }
    }

    /// Each zone as its units read.
    fn zones(sheet: &Sheet) -> Vec<String> {
        find(sheet)
            .iter()
            .map(|found| {
                let texts = found.units.iter().map(|at| sheet.units[*at].text.as_str());
                texts.collect::<Vec<&str>>().join(" ")
            })
            .collect()
    }

    /// A row is a formula from its seed as far as its operators and operands
    /// touch, and a word ends it.
    #[test]
    fn a_formula_stops_at_a_word() {
        let row = |gap: f64| {
            sheet(
                vec![
                    unit("Let", Kind::Prose, 0.0, 15.0, 0.0, EM),
                    letter("x", 17.5, 0.0, EM),
                    unit("\u{2264}", Kind::Operator, 22.5 + gap, 7.0, 0.0, EM),
                    letter("y", 29.5 + 2.0 * gap, 0.0, EM),
                    unit("hold", Kind::Prose, 37.0 + 2.0 * gap, 15.0, 0.0, EM),
                ],
                vec![],
                vec![],
            )
        };
        assert_eq!(zones(&row(2.8)), ["x \u{2264} y"]);
        assert!(!find(&row(2.8))[0].display);
        // An operator with nothing near it is no formula.
        assert_eq!(zones(&row(6.0)), Vec::<String>::new());
    }

    /// Text at eleven points on twelve sets a script of one line within the
    /// reach of the line over it, and it is still the script of its own base.
    #[test]
    fn a_lines_script_is_no_limit_of_the_line_above() {
        let two_lines = |base: f64| {
            sheet(
                vec![
                    unit("\u{2211}", Kind::Operator, 0.0, 7.0, 0.0, EM),
                    letter("a", 9.0, 0.0, EM),
                    letter("x", -3.5, base, EM),
                    unit("2", Kind::Number, 1.6, 3.0, base + 3.5, 6.0),
                ],
                vec![],
                vec![],
            )
        };
        assert_eq!(zones(&two_lines(-11.0)), ["\u{2211} a"]);
        // With no base on another row it is the sum's limit.
        let mut limit = two_lines(-11.0);
        limit.units.remove(2);
        assert_eq!(zones(&limit), ["\u{2211} a 2"]);
    }

    /// A brace is drawn under what it is of, so the one standing between two
    /// rows belongs to the upper, and an over one to the lower.
    #[test]
    fn a_brace_belongs_to_the_side_it_is_named_for() {
        for (brace, expected) in [("\u{23DF}", "c \u{23DF}"), ("\u{23DE}", "\u{23DE} d")] {
            let mut mark = unit(brace, Kind::Operator, 0.0, 6.0, 0.0, EM);
            mark.ink.y0 = 9.0;
            mark.ink.y1 = 10.0;
            mark.baseline = 12.0;
            let rows = sheet(
                vec![letter("c", 0.0, 11.0, EM), mark, letter("d", 0.0, 1.0, EM)],
                vec![],
                vec![],
            );
            assert_eq!(zones(&rows), [expected]);
        }
    }

    /// A bar joins what it divides and what stands on its row, and the edge of
    /// a ruled table parts what stands on its two sides.
    #[test]
    fn a_bar_divides_and_a_frame_parts() {
        let units = || {
            vec![
                letter("a", 1.0, 3.5, EM),
                letter("b", 1.0, -8.0, EM),
                unit("=", Kind::Operator, 9.8, 7.0, -2.5, EM),
                letter("\u{1D465}", 19.6, -2.5, EM),
            ]
        };
        let bars = vec![bar(0.0, 7.0, 0.0)];
        assert_eq!(
            zones(&sheet(units(), bars.clone(), vec![])),
            ["a b = \u{1D465}"]
        );

        // The same with a frame round the fraction: the bar reaches its sides.
        let posts = vec![bar(-10.0, 12.0, 0.0), bar(-10.0, 12.0, 7.0)];
        assert_eq!(zones(&sheet(units(), bars, posts)), ["= \u{1D465}"]);
    }

    /// A number with its sign, its unit or its fraction is said by prose too.
    #[test]
    fn numbers_with_their_signs_are_no_formula() {
        let number = |text, from| unit(text, Kind::Number, from, 5.0, 0.0, EM);
        let minus = |from| unit("\u{2212}", Kind::Operator, from, 7.0, 0.0, EM);
        let feet = unit("\u{2032}", Kind::Operator, 5.0, 2.0, 0.0, EM);
        for prose in [
            vec![minus(0.0), number("5", 7.0)],
            vec![number("5", 0.0), feet],
        ] {
            assert_eq!(zones(&sheet(prose, vec![], vec![])), Vec::<String>::new());
        }
        let difference = vec![number("7", 0.0), minus(7.0), number("5", 16.0)];
        assert_eq!(zones(&sheet(difference, vec![], vec![])), ["7 \u{2212} 5"]);
    }

    /// A search costs what it finds and is refused past its budget.
    #[test]
    fn a_search_past_its_budget_is_refused() {
        let mut index = Index {
            cell: 1.0,
            cells: BTreeMap::new(),
        };
        let here = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 0.5,
            y1: 0.5,
        };
        (0..100).for_each(|at| index.insert(at, here));
        let found = near(&index, here, 10_000);
        assert!(matches!(found, Ok((found, work)) if found.len() == 100 && work > 100));
        assert!(near(&index, here, 100).is_err());
        // What covers more cells than any formula stands in none.
        let vast = Rect {
            x1: 1e6,
            y1: 1e6,
            ..here
        };
        index.insert(100, vast);
        assert_eq!(index.cells.values().flatten().max(), Some(&99));
    }
}
