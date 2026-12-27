//! Which of a page's glyphs are mathematics, and which of them are one
//! formula (`docs/design/math-extraction.md`, "Math zones").
//!
//! A formula is glyphs that touch in the ways a formula's glyphs do. Each way
//! is a relation between two units, or between a bar and the units beside it,
//! stated in ems of the larger, and a zone is what the relations join that
//! holds a seed: a character only mathematics is written with. A word is no
//! part of one, unless a tall fence encloses it or it hangs on something as a
//! script.
//!
//! The units are kept in cells of the page a seed's em wide, so a unit is
//! compared with its neighbours alone and a page costs its glyphs. A page
//! drawn so that they pile up on one another is not walked for ever: past
//! [`Zones::budget`] the whole of its mathematics is one zone, too large to
//! read.

use std::collections::BTreeMap;

use tinker_pdf_unicode::math::operators::{self, entry, Form};
use tinker_pdf_unicode::math::StretchAxis;
use tinker_pdf_unicode::unicode;

use super::units::{Bar, Kind, Rect, Sheet, Unit};

/// The largest a script may be, as a share of the size of its base: the scale
/// a face gives a script of a script against a script is the nearest to one.
pub(super) const SCRIPT: f64 = 0.86;

/// The smallest: two levels down at once.
pub(super) const SMALLEST: f64 = 0.3;

/// The widest space between an operator and an operand, in ems: a relation is
/// spaced by five eighteenths, and a word space may stand beside it.
pub(super) const BY_OPERATOR: f64 = 0.55;

/// The same after a letter, which is spaced for its lean as well.
const AFTER_LETTER: f64 = 0.72;

/// The widest between two operators, each with its own.
const BETWEEN_OPERATORS: f64 = 0.6;

/// The widest space between two operands with nothing between them, in ems: a
/// thin space is a sixth, and a word space a quarter.
pub(super) const BY_OPERAND: f64 = 0.2;

/// The widest between an operand and an operator that is of what follows it: a
/// thin space, and those of the limit or the index that starts before it, which
/// may have an index of its own.
const BY_LEADING: f64 = 0.45;

/// How far right of its base a script may start, in ems of the base.
pub(super) const AFTER_BASE: f64 = 0.34;

/// How far over or under all of its base a script may stand for what hangs on
/// it, in ems of the base.
const BEYOND: f64 = 0.8;

/// How far over or under the ink of a row the scripts on it stand at most, in
/// ems of the row.
const RAISED: f64 = 0.6;

/// How far from the end of one index the next at the other height starts at
/// most, in ems of their own.
const STAGGERED: f64 = 0.25;

/// The widest space between two words of one script, in ems.
const WORD_SPACE: f64 = 0.4;

/// How far apart two units' baselines may be and both be on one row, in ems,
/// and how far a fraction's bar may be from the axis.
pub(super) const ON_BASELINE: f64 = 0.07;
pub(super) const ON_AXIS: f64 = 0.12;

/// How far from its row's axis the middle of what grows may be, in ems.
const OFF_AXIS: f64 = 0.3;

/// The furthest a fraction's numerator or denominator stands from its bar, in
/// ems of its own size: a displayed one is shifted two thirds of an em off a
/// baseline a quarter of an em from the axis.
pub(super) const FROM_BAR: f64 = 0.65;

/// How far over or under what it is of a limit stands at most, in ems: a large
/// operator, a named function and a brace hold theirs furthest off, an arrow and
/// an equals sign nearer, and anything else nearest.
pub(super) const FROM_OPERATOR: f64 = 0.45;
const FROM_ARROW: f64 = 0.35;
pub(super) const FROM_OTHER: f64 = 0.3;

/// How far over or under what it is of an accent stands: at most, and where
/// the two lap.
pub(super) const FROM_MARKED: f64 = 0.4;
pub(super) const LAPS_MARKED: f64 = 0.12;

/// How much longer than what it divides or covers a bar may be, in ems, and how
/// much longer or shorter at either end a mark is than all that it is drawn
/// over: a face draws it in steps.
const OVERHANG: f64 = 1.0;
pub(super) const STEP: f64 = 0.45;

/// The widest gap between two columns after a lone brace and on the row between
/// two delimiters, in ems. What stands on the brace's own line past its columns is
/// what the formula goes on with, or the sentence, at least so far from them: a
/// delimiter that is not drawn is an eighth of an em wide, and an operator has its
/// own space after that. And how far an operator may be that goes on with the
/// formula.
const COLUMN: f64 = 2.0;
pub(super) const GOES_ON: f64 = 0.35;
const AFTER_ROWS: f64 = 1.0;

/// How near something else must stand on a formula's own lines for the
/// formula to be set in a line of text, in ems. An equation's number stands
/// further off.
const IN_LINE: f64 = 1.5;

/// How much taller than the size of the row it stands on a delimiter is, in
/// ems, where it is stretched.
const TALL: f64 = 1.2;

/// How many times as large as its row a large operator is set at most: half as
/// large again, where its face has no larger form of it.
const LARGER: f64 = 1.6;

/// The most cells one unit, one bar or one search may cover: what is larger
/// is no part of a formula.
const MAX_CELLS: i64 = 4096;

/// The units and bars of one formula, by their places in the [`Sheet`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Found {
    pub(super) units: Vec<usize>,
    /// How each of the units stands, where the zone is not past the cap.
    pub(super) places: Vec<Place>,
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) kind: Kind,
    pub(super) from: f64,
    pub(super) to: f64,
    /// The smallest and the largest size its row may be set at: its own; for
    /// a fraction, whose parts may be set a size down, up to twice theirs; and
    /// for what grows, which may be drawn by setting it larger or by stacking
    /// parts of any size, from that of what it stands beside to its height.
    pub(super) sizes: (f64, f64),
    /// Its baseline; `None` for a fraction, which stands on the axis.
    pub(super) baseline: Option<f64>,
    /// Where its mathematical axis is.
    pub(super) axis: f64,
    /// The foot and the top of its ink.
    pub(super) span: (f64, f64),
    /// Whether it grows to the height of what it stands beside: a delimiter, a
    /// radical sign, a large operator. Its origin is then where its outline
    /// puts it.
    pub(super) grows: bool,
    /// Whether it is a radical sign, whose foot and top are those of what is
    /// under its bar and so may stand anywhere about the axis.
    pub(super) radical: bool,
    /// Whether it is of what follows it alone, as a sum or a quantifier is:
    /// an operand before it is a factor and not its other side.
    pub(super) leads: bool,
    /// How far over or under it a limit of it stands at most, in ems of its
    /// row; nothing for a delimiter, which has none.
    pub(super) limits: f64,
}

impl Place {
    /// `beside` is the size of what the unit stands beside.
    pub(super) fn of(sheet: &Sheet, unit: &Unit, beside: f64) -> Place {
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
            limits: limits(unit),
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
            limits: FROM_OTHER,
        }
    }

    pub(super) fn middle(&self) -> f64 {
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
    pub(super) fn em(&self) -> f64 {
        self.sizes.1.min(1.5 * self.sizes.0)
    }

    /// The baseline of its row: its own, or, for what has none or one its outline
    /// puts elsewhere, `rise` ems under its axis.
    pub(super) fn line(&self, rise: f64) -> f64 {
        match self.baseline {
            Some(baseline) if !self.grows => baseline,
            _ => self.axis - rise * self.sizes.0,
        }
    }

    /// Its foot and its top for what hangs on it: those of a letter at least,
    /// and a superscript stands on the top of what is tall where its face does
    /// not have it lower.
    pub(super) fn height(&self, rise: f64) -> (f64, f64) {
        let (em, line) = (self.em(), self.line(rise));
        (
            self.span.0.min(line - 0.2 * em),
            (self.span.1 + 0.15 * em).max(line + 0.8 * em),
        )
    }

    /// Whether what is `size` large may be its script: smaller than its row,
    /// and as large as the parts of a fraction a delimiter encloses, which are
    /// a script's size themselves.
    pub(super) fn takes(&self, size: f64) -> bool {
        let largest = if self.kind.is_fence() { 1.05 } else { SCRIPT };
        size <= largest * self.sizes.0 && size >= SMALLEST * self.sizes.0
    }

    /// Whether it is drawn larger than the row it stands on would have it.
    pub(super) fn is_tall(&self) -> bool {
        self.grows && self.sizes.1 > TALL * self.sizes.0
    }

    /// How far off its axis that of its row may be, in ems: a grid's is the
    /// middle of the delimiters about it.
    pub(super) fn off_axis(&self) -> f64 {
        if self.grows && !self.kind.is_fence() {
            OFF_AXIS
        } else {
            ON_AXIS
        }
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
    pub(super) fn is_on_row(&self, other: &Place) -> bool {
        let size = self.row_size(other);
        // A delimiter is no smaller than its row, and says how large that is.
        let fits = |fence: &Place, other: &Place| {
            !(fence.kind.is_fence() || fence.radical) || other.sizes.1 >= SCRIPT * fence.sizes.0
        };
        if self.sizes.1.min(other.sizes.1) < SCRIPT * size
            || !fits(self, other)
            || !fits(other, self)
        {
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
                && (tall.radical || (tall.axis - axis).abs() <= OFF_AXIS * size.min(tall.sizes.0))
        };
        level
            || if self.grows && other.grows {
                let shared = self.span.1.min(other.span.1) - self.span.0.max(other.span.0);
                shared >= 0.5 * (self.span.1 - self.span.0).min(other.span.1 - other.span.0)
            } else {
                covers(self, other.axis) || covers(other, self.axis)
            }
    }

    /// Whether the smaller `s` hangs on it as a script: beside it, on either
    /// side, raised or lowered. A script stands as near what follows it, so this
    /// joins it to that too.
    fn holds(&self, s: &Place, rise: f64) -> bool {
        self.is_against(s) && self.reach(s, rise) == Some(Reach::Within)
    }

    /// How far the smaller `s` is raised or lowered from its row; `None` where
    /// that is on the row, too far from it, or no script by its size.
    fn reach(&self, s: &Place, rise: f64) -> Option<Reach> {
        let em = self.em();
        let line = s.line(rise);
        // A script of a tall delimiter hangs at its foot or its top.
        let on_row = if self.is_tall() {
            (s.axis - self.axis).abs() < 0.25 * (self.span.1 - self.span.0)
        } else {
            (line - self.line(rise)).abs() < 0.08 * em
        };
        if on_row || !self.takes(s.sizes.0) {
            return None;
        }
        let (foot, top) = self.height(rise);
        let over = (line - top).max(foot - (line + 0.45 * s.sizes.0));
        if over <= 0.0 {
            Some(Reach::Within)
        } else {
            (over <= BEYOND * em).then_some(Reach::Beyond)
        }
    }

    /// Whether the box of all that `s` holds, `whole`, reaches it from where `s`
    /// is raised or lowered to.
    fn meets(&self, s: &Place, whole: Rect, rise: f64) -> bool {
        let (foot, top) = self.height(rise);
        if s.line(rise) > self.line(rise) {
            whole.y0 <= top
        } else {
            whole.y1 >= foot
        }
    }

    /// Whether `s` stands against it, as near as a script does.
    fn is_against(&self, s: &Place) -> bool {
        let em = self.em();
        if s.middle() > self.middle() {
            let gap = s.from - self.to;
            self.kind != Kind::Open && gap >= -tuck(self) * em && gap <= AFTER_BASE * em
        } else if self.kind == Kind::Close {
            false
        } else {
            let gap = self.from - s.to;
            let operand = self.kind.is_operand() || matches!(self.kind, Kind::Open | Kind::Either);
            let widest = if operand { BY_OPERAND } else { BY_OPERATOR };
            gap >= -0.25 * em && gap <= widest * em
        }
    }

    /// Whether `next`, on this one's row and `gap` after it, is of the same
    /// formula.
    pub(super) fn is_beside(&self, next: &Place, gap: f64) -> bool {
        let size = self.row_size(next);
        let operator = |kind| matches!(kind, Kind::Operator | Kind::Either);
        let ends = self.kind.is_operand() || self.kind == Kind::Close;
        let starts = next.kind.is_operand() || next.kind == Kind::Open;
        let widest = match (self.kind, next.kind) {
            (Kind::Punct, _) | (_, Kind::Punct) => BY_OPERAND,
            (a, b) if operator(a) && operator(b) => BETWEEN_OPERATORS,
            (Kind::Word, _) | (_, Kind::Word) => BY_OPERATOR,
            _ if ends && next.leads => BY_LEADING,
            _ if ends && starts => BY_OPERAND,
            (Kind::Letter, _) => AFTER_LETTER,
            _ => BY_OPERATOR,
        };
        gap >= -0.35 * size && gap <= widest * size
    }
}

/// How far from its base's row what is raised or lowered stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reach {
    /// Beside the base.
    Within,
    /// Over all of it, or under.
    Beyond,
}

/// How the units stand by one another, found before what is stacked is told
/// from the lines of text it stands between.
#[derive(Default)]
struct Near {
    /// Whether each unit stands beside an operand or a fence on its row.
    level: Vec<bool>,
    /// The units that stand beside one another on a row.
    rows: Sets,
    /// What each unit is a script of.
    scripts: BTreeMap<usize, Vec<usize>>,
    /// Each unit that stands over or under another as its limit or its accent,
    /// with that one and whether it is a mark.
    stacked: Vec<(usize, usize, bool)>,
    /// Each unit that stands beside another as its script does, over or under
    /// all of it, with that one.
    beyond: Vec<(usize, usize)>,
    /// Each unit that another as large stands after, raised or lowered from
    /// it, with that one.
    staggered: Vec<(usize, usize)>,
    /// Each unit that stands beyond a brace as its label does and is as large as
    /// what is next to the brace, with the brace.
    labels: Vec<(usize, usize)>,
}

impl Near {
    /// Whether the unit `unit` at `at` is an operator with an operand on its row
    /// beside it.
    fn is_on_line(&self, at: usize, unit: &Unit) -> bool {
        self.level[at] && entry(&unit.text, Form::Infix).is_some()
    }
}

/// What a set of units and bars holds on its rows.
struct Row {
    /// The place of each, but for the marks over and under them.
    places: Vec<Place>,
    /// The box of them.
    core: Rect,
    /// The box of each unit and each bar, the marks too, and how large the row
    /// of a unit is.
    boxes: Vec<(Rect, f64)>,
    /// The delimiters that open, no taller than their row, each with where what
    /// closes it starts.
    pairs: Vec<(Place, f64)>,
}

impl Default for Row {
    fn default() -> Row {
        Row {
            places: Vec::new(),
            core: Rect::EMPTY,
            boxes: Vec::new(),
            pairs: Vec::new(),
        }
    }
}

impl Row {
    /// Whether two delimiters of a row enclose `last`, which stands on it, and
    /// `next` after that, or `next` is the one that closes.
    fn encloses(&self, last: &Place, next: &Place) -> bool {
        let mut pairs = self.pairs.iter();
        pairs.any(|(open, close)| {
            open.from <= last.from && *close >= next.from && open.is_on_row(last)
        })
    }

    /// The size of the largest of them.
    fn size(&self) -> f64 {
        let sizes = self.places.iter().map(|place| place.sizes.0);
        sizes.fold(0.0, f64::max)
    }

    /// The largest its row may be, for the fractions on it.
    fn largest(&self) -> f64 {
        let fractions = self.places.iter().filter(|place| place.baseline.is_none());
        fractions
            .map(|place| place.sizes.1)
            .fold(self.size(), f64::max)
    }

    /// Whether the mark `mark` is drawn right over what the set holds between
    /// its ends, or right under it where not `over`, and is as long as that.
    fn is_covered(&self, mark: &Unit, over: bool) -> bool {
        let ink = mark.ink;
        let (mut there, mut size) = (Rect::EMPTY, 0.0_f64);
        for (rect, em) in &self.boxes {
            let middle = (ink.x0..=ink.x1).contains(&rect.mid_x());
            if middle && (rect.mid_y() < ink.mid_y()) == over {
                (there, size) = (there.union(*rect), size.max(*em));
            }
        }
        let gap = if over {
            ink.y0 - there.y1
        } else {
            there.y0 - ink.y1
        };
        mark.size >= SMALLEST * size
            && (there.x0 - ink.x0).abs() <= STEP * size
            && (there.x1 - ink.x1).abs() <= STEP * size
            && (-LAPS_MARKED * size..=FROM_MARKED * size).contains(&gap)
    }
}

/// The page, or a formula of it, asked for more comparisons than its glyphs
/// account for.
#[derive(Debug)]
pub(super) struct Overrun;

/// Things that are joined to one another, each by the first it is joined to.
#[derive(Default)]
struct Sets(Vec<usize>);

impl Sets {
    fn root(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }

    /// Joins the sets `a` and `b` are in; the roots they had, the one they have
    /// now first, where they were two.
    fn join(&mut self, a: usize, b: usize) -> Option<(usize, usize)> {
        let (a, b) = (self.root(a), self.root(b));
        let (first, second) = (a.min(b), a.max(b));
        self.0[second] = first;
        (first != second).then_some((first, second))
    }
}

/// Sets of units and bars, each with the box of all it holds.
struct Groups {
    sets: Sets,
    boxes: Vec<Rect>,
}

impl Groups {
    fn root(&mut self, at: usize) -> usize {
        self.sets.root(at)
    }

    /// Joins the sets `a` and `b` are in; whether they were two.
    fn join(&mut self, a: usize, b: usize) -> bool {
        let joined = self.sets.join(a, b);
        if let Some((first, second)) = joined {
            self.boxes[first] = self.boxes[first].union(self.boxes[second]);
        }
        joined.is_some()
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
    /// Whether each unit is a mark drawn over or under others, which may go on
    /// past them and is no part of their row.
    marks: Vec<bool>,
    /// Where the delimiter starts that closes each that opens.
    closed: BTreeMap<usize, f64>,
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
        let glyphs = sheet.held.max_math_glyphs;
        Zones {
            sheet,
            groups: Groups {
                sets: Sets((0..count).collect()),
                boxes,
            },
            ruled: vec![false; sheet.bars.len()],
            posts: index(),
            places: vec![None; count],
            marks: vec![false; sheet.units.len()],
            closed: BTreeMap::new(),
            units,
            bars,
            budget: count
                .saturating_mul(256)
                .saturating_add(glyphs.saturating_mul(glyphs)),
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
        let fences = self.fences()?;
        let closed = |close: usize| self.sheet.units[close].from;
        let pairs = fences
            .iter()
            .filter_map(|(open, close)| Some((*open, (*close)?)));
        self.closed = pairs.map(|(open, close)| (open, closed(close))).collect();
        let enclosing = self.sizes_enclosed(&fences)?;
        for (at, unit) in self.sheet.units.iter().enumerate() {
            if unit.kind != Kind::Prose {
                let beside = match enclosing.get(&at) {
                    Some(size) => *size,
                    None if grows(unit) => self.size_beside(at)?,
                    None => unit.size,
                };
                self.places[at] = Some(Place::of(self.sheet, unit, beside));
            }
        }
        let mut near = Near {
            level: vec![false; self.sheet.units.len()],
            rows: Sets((0..self.sheet.units.len()).collect()),
            ..Near::default()
        };
        for at in 0..self.sheet.units.len() {
            if let Some(place) = self.places[at] {
                self.join_neighbours(at, &place, &mut near)?;
            }
        }
        self.join_staggered(&mut near)?;
        self.join_beyond(&mut near)?;
        self.join_parted(&mut near)?;
        self.join_beyond(&mut near)?;
        // A script or a limit stands between two units of a row, so the space
        // between them is the space between all that hangs on the one and all
        // that hangs on the other. A limit, what a bar divides and what a mark
        // is drawn over are as long as all of their row is, and the columns
        // between two tall delimiters are as far apart as any two rows may be.
        while self.join_rows()? {}
        self.join_stacked(&mut near, false)?;
        self.join_radicals()?;
        while self.join_rows()? {}
        self.join_stacked(&mut near, true)?;
        self.join_fences(&fences, false)?;
        while self.join_covered(&near)? || self.join_rows()? || self.join_labels(&mut near)? {}
        while self.join_bars()? {
            while self.join_rows()? || self.join_labels(&mut near)? {}
        }
        self.join_fences(&fences, true)?;
        self.join_beyond(&mut near)?;
        while self.join_covered(&near)? || self.join_rows()? || self.join_labels(&mut near)? {}
        Ok(())
    }

    /// The page's delimiters, on every line of it, as [`pairs`] has them.
    fn fences(&mut self) -> Result<Vec<(usize, Option<usize>)>, Overrun> {
        let units = self.sheet.units.iter().enumerate();
        pairs(units, |work| self.spend(work))
    }

    /// The size of the row that each of the two delimiters of a pair of `fences`
    /// stands on, from what is between them: a pair inside is what it stands on
    /// itself, and is not gone through again.
    fn sizes_enclosed(
        &mut self,
        fences: &[(usize, Option<usize>)],
    ) -> Result<BTreeMap<usize, f64>, Overrun> {
        let mut sizes: BTreeMap<usize, f64> = BTreeMap::new();
        // The pairs that are inside no other yet, in the order they close in,
        // which is that of `fences`.
        let mut inner: Vec<(usize, usize)> = Vec::new();
        for (open, close) in fences {
            let (open, Some(close)) = (*open, *close) else {
                continue;
            };
            let sheet = self.sheet;
            let [left, right] = [open, close].map(|at| &sheet.units[at]);
            let whole = enclosed(left, right);
            let near = inner
                .iter()
                .rposition(|(_, other)| sheet.units[*other].to < left.to);
            let from = near.map_or(0, |near| near + 1);
            self.spend(inner.len() - from)?;
            let later = inner.split_off(from).into_iter();
            let (mut inside, others): (Vec<_>, Vec<_>) = later.partition(|(open, _)| {
                let ink = sheet.units[*open].ink;
                ink.mid_x() > left.to && (whole.y0..=whole.y1).contains(&ink.mid_y())
            });
            inner.extend(others);
            inner.push((open, close));
            // What is before each of them, and after the last.
            let level = |next: &Unit| (next.size, axis(sheet, next));
            let mut there: Vec<(f64, f64)> = Vec::new();
            let mut start = left.to;
            crate::sort::by(&mut inside, |a, b| {
                sheet.units[a.0].from.total_cmp(&sheet.units[b.0].from)
            });
            for (first, last) in inside {
                let fence = &sheet.units[first];
                let before = Rect {
                    x0: start,
                    x1: fence.from,
                    ..left.ink
                };
                there.extend(self.standing_in(open, before)?.into_iter().map(level));
                let size = sizes.get(&first).copied().unwrap_or(fence.size);
                there.push((size, fence.ink.mid_y()));
                start = sheet.units[last].to;
            }
            let after = Rect {
                x0: start,
                x1: right.from,
                ..left.ink
            };
            there.extend(self.standing_in(open, after)?.into_iter().map(level));
            let size = self.size_among(open, &there);
            sizes.extend([(open, size), (close, size)]);
        }
        Ok(sizes)
    }

    /// The size of the row that the radical sign or the large operator at `at`,
    /// or a delimiter there that is one of no pair, stands on, from what stands
    /// beside it within its height. A radical sign that its face draws taller than
    /// its size is of its own.
    fn size_beside(&mut self, at: usize) -> Result<f64, Overrun> {
        let unit = &self.sheet.units[at];
        if is_radical(unit) && unit.ink.height() > TALL * unit.size {
            return Ok(unit.size);
        }
        let reach = |inside: bool| if inside { height(unit) } else { 0.0 };
        let end = match self.overbar(at)? {
            Some(bar) => self.bar(bar).to,
            None => unit.to + reach(unit.kind != Kind::Close),
        };
        let around = Rect {
            x0: unit.from - reach(matches!(unit.kind, Kind::Close | Kind::Either)),
            x1: end,
            ..unit.ink
        };
        let there = self.standing_in(at, around)?;
        let levels = there.iter().map(|next| (next.size, axis(self.sheet, next)));
        if unit.kind.is_fence() || is_radical(unit) {
            return Ok(self.size_among(at, &levels.collect::<Vec<_>>()));
        }
        // What stands beside a large operator and is not on its axis is its
        // limits, and what is far smaller hangs on one of those.
        let row = levels.filter(|(size, axis)| {
            (axis - unit.ink.mid_y()).abs() <= ON_AXIS * size && LARGER * size >= unit.size
        });
        let row = row.map(|(size, _)| size).max_by(f64::total_cmp);
        Ok(row.map_or(unit.size, |row| row.min(unit.size)))
    }

    /// What stands in `around` and is as high as the unit at `at` is, but for
    /// what grows and the marks over others, which are as large as those are wide.
    fn standing_in(&mut self, at: usize, around: Rect) -> Result<Vec<&'a Unit>, Overrun> {
        let sheet = self.sheet;
        let ink = sheet.units[at].ink;
        let near = self.units_near(around)?.into_iter();
        let there = near.map(|other| &sheet.units[other]).filter(|next| {
            !grows(next)
                && next.only().and_then(accent_side).is_none()
                && next.to > around.x0
                && next.from < around.x1
                && (ink.y0..=ink.y1).contains(&next.ink.mid_y())
        });
        Ok(there.collect())
    }

    /// The size of the row that the delimiter or the radical sign at `at` stands
    /// on with `there`, each its size and its axis: that of the largest on its
    /// own axis, its own size before any other; or, where nothing is, as round a
    /// fraction, its own if something there has it, and the largest there is if
    /// not. That is on the axis of a tall delimiter round two rows may be a script
    /// of the lower. A radical sign is not centred on the axis.
    fn size_among(&self, at: usize, there: &[(f64, f64)]) -> f64 {
        let unit = &self.sheet.units[at];
        let (mut level, mut largest): (f64, f64) = (0.0, 0.0);
        let (mut own_level, mut own) = (false, false);
        for (size, axis) in there {
            let same = (size - unit.size).abs() <= 0.02 * unit.size;
            own |= same;
            largest = largest.max(*size);
            if !is_radical(unit) && (axis - unit.ink.mid_y()).abs() <= ON_AXIS * size {
                own_level |= same;
                level = level.max(*size);
            }
        }
        if unit.kind.is_fence() && level < largest && height(unit) > TALL * largest {
            level = 0.0;
        }
        if own_level || (level == 0.0 && (own || largest == 0.0)) {
            unit.size
        } else {
            (if level > 0.0 { level } else { largest }).min(height(unit))
        }
    }

    /// The bar that the top of the radical sign at `at` runs into, by its node;
    /// `None` for any other unit.
    fn overbar(&mut self, at: usize) -> Result<Option<usize>, Overrun> {
        let sign = &self.sheet.units[at];
        if !is_radical(sign) {
            return Ok(None);
        }
        let em = sign.size;
        let corner = Rect {
            x0: sign.ink.x1 - 0.2 * em,
            y0: sign.ink.y1 - 0.3 * em,
            x1: sign.ink.x1 + 0.2 * em,
            y1: sign.ink.y1 + 0.3 * em,
        };
        let bars = self.bars_near(corner)?.into_iter();
        let bars = bars.filter_map(|bar| Some((off_sign(sign, &self.bar(bar))?, bar)));
        let nearest = bars.min_by(|a, b| a.0.total_cmp(&b.0));
        Ok(nearest.map(|(_, bar)| bar))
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
            let small = &self.sheet.units[other];
            if other == at || self.walled(unit.ink, small.ink)? {
                continue;
            }
            let Some(next) = self.places[other] else {
                let word = Place::of(self.sheet, small, small.size);
                if (unit.kind.is_operand() || unit.kind == Kind::Close)
                    && word.from > place.from
                    && place.holds(&word, self.sheet.axis)
                    && !place.is_on_row(&word)
                {
                    self.join_words(at, other)?;
                }
                continue;
            };
            if next.middle() > place.middle()
                && place.is_on_row(&next)
                && place.is_beside(&next, next.from - place.to)
            {
                near.level[at] |= next.kind.is_operand() || next.kind.is_fence();
                near.level[other] |= place.kind.is_operand() || place.kind.is_fence();
                near.rows.join(at, other);
                self.groups.join(at, other);
            }
            if is_staggered(unit, small) {
                near.staggered.push((at, other));
            }
            let mark = is_accent(small, unit);
            let stacked = mark || is_limit(small, unit, place);
            let script = place.reach(&next, self.sheet.axis);
            let script = script.filter(|_| place.is_against(&next));
            match script {
                Some(Reach::Within) => {
                    near.scripts.entry(other).or_default().push(at);
                    self.groups.join(at, other);
                }
                Some(Reach::Beyond) => near.beyond.push((other, at)),
                None => {}
            }
            // What starts where it ends, or ends where it starts, is beside it.
            let along = (unit.from..=unit.to).contains(&small.ink.mid_x());
            if stacked && (script.is_none() || along) {
                near.stacked.push((other, at, mark));
            }
        }
        Ok(())
    }

    /// The word `word`, which hangs on the unit `base` as a script, with those
    /// after it there. They have no place of their own on a row, so that no
    /// formula goes on through them.
    fn join_words(&mut self, base: usize, word: usize) -> Result<(), Overrun> {
        let mut last = Some(word);
        while let Some(at) = last.filter(|at| self.groups.join(base, *at)) {
            let unit = &self.sheet.units[at];
            let after = Rect {
                x0: unit.to,
                y0: unit.baseline,
                x1: unit.to + WORD_SPACE * unit.size,
                y1: unit.baseline + 0.5 * unit.size,
            };
            let goes_on = |next: &Unit| {
                next.from > unit.from
                    && (-0.1 * unit.size..=WORD_SPACE * unit.size).contains(&(next.from - unit.to))
                    && (next.baseline - unit.baseline).abs() <= ON_BASELINE * unit.size
                    && (next.size - unit.size).abs() <= 0.02 * unit.size
            };
            last = self
                .units_near(after)?
                .into_iter()
                .filter(|next| goes_on(&self.sheet.units[*next]))
                .min_by(|a, b| {
                    let from = |at: &usize| self.sheet.units[*at].from;
                    from(a).total_cmp(&from(b))
                });
        }
        Ok(())
    }

    /// The indices that stand after one of another base's, raised where that
    /// is lowered or lowered where it is raised, as a tensor's do: each hangs
    /// on what the one before it does.
    fn join_staggered(&mut self, near: &mut Near) -> Result<(), Overrun> {
        let sheet = self.sheet;
        crate::sort::by(&mut near.staggered, |a, b| {
            let from = |(_, at): &(usize, usize)| sheet.units[*at].from;
            from(a).total_cmp(&from(b))
        });
        for (before, at) in &near.staggered {
            let bases = near.scripts.get(before).cloned().unwrap_or_default();
            self.spend(bases.len())?;
            for base in bases {
                let places = self.places[base].zip(self.places[*at]);
                let holds = places.is_some_and(|(on, next)| {
                    next.from >= on.to && on.reach(&next, sheet.axis) == Some(Reach::Within)
                });
                if holds && self.groups.join(base, *at) {
                    near.scripts.entry(*at).or_default().push(base);
                }
            }
        }
        Ok(())
    }

    /// The units that stand beside others as their scripts do, over or under
    /// all of them, where what hangs on one of them reaches back, which may be
    /// another of them, or where the base's scripts on its other side stand on
    /// the same row.
    fn join_beyond(&mut self, near: &mut Near) -> Result<(), Overrun> {
        let mut left = usize::MAX;
        while near.beyond.len() < left {
            left = near.beyond.len();
            self.spend(left)?;
            for (at, base) in std::mem::take(&mut near.beyond) {
                let Some((place, on)) = self.places[at].zip(self.places[base]) else {
                    continue;
                };
                let whole = self.groups.rect(at);
                if on.meets(&place, whole, self.sheet.axis) || self.is_matched(at, base)? {
                    self.groups.join(at, base);
                    near.scripts.entry(at).or_default().push(base);
                } else {
                    near.beyond.push((at, base));
                }
            }
        }
        Ok(())
    }

    /// Whether something that is joined to `base` stands on its other side on the
    /// row of the script `at`, as large as that: a base's scripts are set at one
    /// height before it and after it, that of the furthest.
    fn is_matched(&mut self, at: usize, base: usize) -> Result<bool, Overrun> {
        let sheet = self.sheet;
        let (script, on) = (&sheet.units[at], &sheet.units[base]);
        let whole = self.groups.rect(base);
        let after = script.from > on.from;
        let row = Rect {
            x0: if after { whole.x0 } else { on.to },
            y0: script.baseline,
            x1: if after { on.from } else { whole.x1 },
            y1: script.baseline + 0.5 * script.size,
        };
        for other in self.units_near(row)? {
            let unit = &sheet.units[other];
            if (row.x0..=row.x1).contains(&unit.ink.mid_x())
                && (unit.baseline - script.baseline).abs() <= ON_BASELINE * script.size
                && (unit.size - script.size).abs() <= 0.02 * script.size
                && self.groups.root(other) == self.groups.root(base)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The rows that are scripts of something, where what hangs on one stands
    /// between the two: the superscript before the first letter of a subscript.
    fn join_parted(&mut self, near: &mut Near) -> Result<(), Overrun> {
        let sheet = self.sheet;
        let mut rows: BTreeMap<usize, Vec<(usize, Place)>> = BTreeMap::new();
        for at in 0..sheet.units.len() {
            if let Some(place) = self.places[at] {
                let row = rows.entry(near.rows.root(at)).or_default();
                row.push((at, place));
            }
        }
        let size = |row: &[(usize, Place)]| {
            let sizes = row.iter().map(|(_, place)| place.sizes.0);
            sizes.fold(0.0, f64::max)
        };
        let mut order: Vec<(f64, usize)> =
            rows.iter().map(|(root, row)| (size(row), *root)).collect();
        crate::sort::by(&mut order, |a, b| a.0.total_cmp(&b.0));
        // The box of each row with all that hangs on it: what does is smaller.
        let mut wholes: BTreeMap<usize, Rect> = BTreeMap::new();
        for (size, root) in order {
            let row = &rows[&root];
            let own = row
                .iter()
                .fold(Rect::EMPTY, |own, (_, place)| own.union(place.extent()));
            let whole = wholes.get(&root).map_or(own, |hung| own.union(*hung));
            let first = row.iter().min_by(|a, b| a.1.from.total_cmp(&b.1.from));
            let last = row.iter().max_by(|a, b| a.1.to.total_cmp(&b.1.to));
            for (end, starts) in [(first, true), (last, false)] {
                let Some((at, mut stands)) = end.copied() else {
                    continue;
                };
                let edge = if starts { whole.x0 } else { whole.x1 };
                let nearer = std::mem::replace(
                    if starts {
                        &mut stands.from
                    } else {
                        &mut stands.to
                    },
                    edge,
                );
                if (nearer - edge).abs() <= 0.1 * size {
                    continue;
                }
                let around = Rect {
                    x0: edge - size,
                    x1: edge + size,
                    ..whole
                };
                for other in self.units_near(around)? {
                    let Some(base) = self.places[other] else {
                        continue;
                    };
                    let holds = (base.middle() < stands.middle()) == starts
                        && base.is_against(&stands)
                        && base.reach(&stands, sheet.axis).is_some()
                        && base.meets(&stands, whole, sheet.axis);
                    if holds && !self.walled(base.extent(), stands.extent())? {
                        near.scripts.entry(at).or_default().push(other);
                        self.groups.join(at, other);
                    }
                }
            }
            for (at, _) in row {
                for base in near.scripts.get(at).into_iter().flatten() {
                    let hung = wholes.entry(near.rows.root(*base)).or_insert(Rect::EMPTY);
                    *hung = hung.union(whole);
                }
            }
        }
        Ok(())
    }

    /// What stands over or under a unit as its limit, or, for the `marks`, as
    /// its accent. Lines of text stand over one another as well: what is a
    /// script on the one line, or stands on the row of one, is no limit of the
    /// other, nor is what a fraction there divides, and an arrow between two
    /// operands of the one is not drawn over the other.
    fn join_stacked(&mut self, near: &mut Near, marks: bool) -> Result<(), Overrun> {
        let mut scripts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (at, bases) in &near.scripts {
            let row = scripts.entry(near.rows.root(*at)).or_default();
            row.extend_from_slice(bases);
        }
        // How large the largest is that each mark may be drawn over.
        let mut marked: BTreeMap<usize, f64> = BTreeMap::new();
        for (at, base, _) in near.stacked.iter().filter(|(.., mark)| *mark) {
            let size = marked.entry(*at).or_insert(0.0);
            *size = size.max(self.sheet.units[*base].size);
        }
        for (at, base, mark) in &near.stacked {
            let (at, base) = (*at, *base);
            if *mark != marks {
                continue;
            }
            let (unit, on) = (&self.sheet.units[at], &self.sheet.units[base]);
            let on_line = near.is_on_line(at, unit);
            let bases = scripts.get(&near.rows.root(at));
            let bases = bases.map_or(&[][..], Vec::as_slice);
            self.spend(bases.len())?;
            let place = self.places[base];
            // A brace's label is as near to what is before it as a script is.
            let labelled = on.only().is_some_and(is_brace);
            let elsewhere = !labelled
                && bases.iter().any(|other| {
                    self.places[*other]
                        .zip(place)
                        .is_some_and(|(other, place)| !other.is_on_row(&place))
                });
            if elsewhere
                || (on_line && unit.size >= on.size)
                || self.is_divided(unit, on)?
                || self.is_parted_by_bar(at, base)?
            {
                continue;
            }
            // And it is as small beside what the brace is of, which may be more
            // than what is next to it.
            let row = marked.get(&base).filter(|_| labelled && !marks);
            if row.is_some_and(|row| unit.size > SCRIPT * row) {
                near.labels.push((at, base));
                continue;
            }
            self.marks[at] = marks;
            self.groups.join(base, at);
        }
        Ok(())
    }

    /// Each brace with what is beyond it as its label is, where all that the
    /// brace is of is larger; whether any were two.
    fn join_labels(&mut self, near: &mut Near) -> Result<bool, Overrun> {
        if near.labels.is_empty() {
            return Ok(false);
        }
        let sets = self.rows()?;
        let sheet = self.sheet;
        let mut joined = false;
        near.labels.retain(|(at, brace)| {
            let row = sets.get(&self.groups.root(*brace));
            let small = row.is_some_and(|row| sheet.units[*at].size <= SCRIPT * row.largest());
            joined |= small && self.groups.join(*brace, *at);
            !small
        });
        Ok(joined)
    }

    /// Each mark that is as long as what a set holds between its ends with that
    /// set, right over it or under it, and each large operator, function's name
    /// and brace with the set that stands over or under it as its limit does;
    /// whether any were two. What is nearest to either may be a script's script,
    /// too far off or too small to tell.
    fn join_covered(&mut self, near: &Near) -> Result<bool, Overrun> {
        let sets = self.rows()?;
        let sheet = self.sheet;
        let mut joined = false;
        for (at, unit) in sheet.units.iter().enumerate() {
            let Some(place) = self.places[at] else {
                continue;
            };
            let side = unit.only().and_then(accent_side);
            let side = side.filter(|_| !near.is_on_line(at, unit));
            let holds = place.limits >= FROM_OPERATOR;
            if side.is_none() && !holds {
                continue;
            }
            // What a mark is over may be set twice as large.
            let em = place.em();
            let reach = (FROM_MARKED * 2.0 * em).max(place.limits * em);
            let around = Rect {
                y0: unit.ink.y0 - reach,
                y1: unit.ink.y1 + reach,
                ..unit.ink
            };
            let mut roots: Vec<usize> = Vec::new();
            for other in self.units_near(around)? {
                roots.push(self.groups.root(other));
            }
            crate::sort::ascending(&mut roots);
            roots.dedup();
            for root in roots {
                let own = self.groups.root(at);
                let (Some(set), true) = (sets.get(&root), root != own) else {
                    continue;
                };
                // One of a set that has been joined since is looked at again.
                if self.groups.root(root) != root {
                    joined = true;
                    continue;
                }
                self.spend(2 * set.boxes.len())?;
                let covers = [Side::Over, Side::Under]
                    .into_iter()
                    .filter(|over| side.is_some_and(|side| side == Side::Either || side == *over))
                    .any(|over| set.is_covered(unit, over == Side::Over));
                let whole = self.groups.rect(root);
                let gap = -whole.shared_y(unit.ink);
                // A mark under it may be as long as the row it is on is.
                let is_limit = !covers
                    && holds
                    && place.takes(set.size())
                    && (-0.1 * em..=place.limits * em).contains(&gap)
                    && (set.core.mid_x() - unit.ink.mid_x()).abs() <= AFTER_BASE * em
                    && self.is_by_itself(root, whole)?;
                if (covers || is_limit) && !self.walled(unit.ink, whole)? {
                    self.marks[at] |= covers;
                    joined |= self.groups.join(at, root);
                }
            }
        }
        Ok(joined)
    }

    /// Whether nothing stands beside the set at `root`, whose box is `whole`, on
    /// its lines, as the rest of its line of text does.
    fn is_by_itself(&mut self, root: usize, whole: Rect) -> Result<bool, Overrun> {
        let reach = BY_OPERATOR * self.units.cell;
        let around = Rect {
            x0: whole.x0 - reach,
            x1: whole.x1 + reach,
            ..whole
        };
        for other in self.units_near(around)? {
            let unit = &self.sheet.units[other];
            if unit.to >= around.x0
                && unit.from <= around.x1
                && (whole.y0..=whole.y1).contains(&axis(self.sheet, unit))
                && self.groups.root(other) != root
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether a word stands between `last` and `next`, on one row.
    fn has_words(&mut self, last: &Place, next: &Place) -> Result<bool, Overrun> {
        let between = Rect {
            x0: last.to,
            y0: last.span.0.min(next.span.0),
            x1: next.from,
            y1: last.span.1.max(next.span.1),
        };
        let near = self.units_near(between)?;
        Ok(near.into_iter().any(|at| {
            let ink = self.sheet.units[at].ink;
            self.places[at].is_none()
                && (between.x0..=between.x1).contains(&ink.mid_x())
                && (between.y0..=between.y1).contains(&ink.mid_y())
        }))
    }

    /// The sets that hold something that stands on a row, each by its root.
    fn rows(&mut self) -> Result<BTreeMap<usize, Row>, Overrun> {
        self.spend(self.places.len())?;
        let mut sets: BTreeMap<usize, Row> = BTreeMap::new();
        for at in 0..self.places.len() {
            let Some(place) = self.places[at] else {
                continue;
            };
            let row = sets.entry(self.groups.root(at)).or_default();
            let (rect, size) = match self.sheet.units.get(at) {
                Some(unit) => (extent(unit), place.sizes.0),
                None => (stretch(&self.bar(at)), 0.0),
            };
            row.boxes.push((rect, size));
            if !self.marks.get(at).is_some_and(|mark| *mark) {
                row.core = row.core.union(rect);
                row.places.push(place);
            }
            if let Some(close) = self.closed.get(&at).filter(|_| !place.is_tall()) {
                row.pairs.push((place, *close));
            }
        }
        Ok(sets)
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

    /// Whether a bar stands between the units `a` and `b`, one over the other,
    /// that goes on past all that either is joined to: a fraction's, which each is
    /// but a part of what is over it or under it.
    fn is_parted_by_bar(&mut self, a: usize, b: usize) -> Result<bool, Overrun> {
        let [ink, other] = [a, b].map(|at| self.sheet.units[at].ink);
        let between = Rect {
            x0: ink.mid_x().min(other.mid_x()),
            y0: ink.mid_y().min(other.mid_y()),
            x1: ink.mid_x().max(other.mid_x()),
            y1: ink.mid_y().max(other.mid_y()),
        };
        let wholes = [a, b].map(|at| self.groups.rect(at));
        let slack = 0.1 * self.units.cell;
        Ok(self.bars_near(between)?.into_iter().any(|bar| {
            let bar = self.bar(bar);
            (between.y0..=between.y1).contains(&bar.at)
                && bar.from <= between.x0
                && bar.to >= between.x1
                && wholes
                    .iter()
                    .all(|whole| bar.from < whole.x0 - slack || bar.to > whole.x1 + slack)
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
            let Some(bar) = self.overbar(at)? else {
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
                (false, true),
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
    /// where `words` says so, and the bars where `bars` does.
    fn join_region(
        &mut self,
        to: usize,
        rect: Rect,
        (words, bars): (bool, bool),
    ) -> Result<(), Overrun> {
        for other in self.units_near(rect)? {
            let ink = self.sheet.units[other].ink;
            if (words || self.places[other].is_some())
                && (rect.x0..=rect.x1).contains(&ink.mid_x())
                && (rect.y0..=rect.y1).contains(&ink.mid_y())
            {
                self.groups.join(to, other);
            }
        }
        if !bars {
            return Ok(());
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
    /// what stands on it and under it and what stands beside it on its row;
    /// whether there was any. One over a row that another bar is part of is as
    /// long as that row once it is joined, and is left until then.
    fn join_bars(&mut self) -> Result<bool, Overrun> {
        let first = self.sheet.units.len();
        let mut order: Vec<usize> = (first..first + self.sheet.bars.len()).collect();
        crate::sort::by(&mut order, |a, b| {
            let length = |at: usize| self.bar(at).to - self.bar(at).from;
            length(*a).total_cmp(&length(*b))
        });
        let mut joined = vec![false; order.len()];
        for at in order {
            let bar = self.bar(at);
            if self.groups.root(at) != at || self.ruled[at - first] {
                continue;
            }
            let around = self.about(&bar);
            let inside = self.bars_near(around)?.into_iter().any(|other| {
                let own = self.bar(other);
                joined[other - first]
                    && own.from < bar.to
                    && own.to > bar.from
                    && (around.y0..=around.y1).contains(&own.at)
            });
            if inside {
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
            // and as long as all of it is or as what stands there of its row.
            let one_sided = above.size == 0.0 || below.size == 0.0;
            let own = above.own.max(below.own);
            if one_sided
                && [content, own]
                    .iter()
                    .all(|side| (side - long).abs() > 0.3 * em)
            {
                continue;
            }
            for other in above.units.into_iter().chain(below.units) {
                self.groups.join(at, other);
            }
            self.join_beside_bar(at, em)?;
            joined[at - first] = true;
        }
        Ok(joined.contains(&true))
    }

    /// Where what a bar divides or covers stands.
    fn about(&self, bar: &Bar) -> Rect {
        let reach = 1.5 * self.units.cell;
        Rect {
            x0: bar.from,
            y0: bar.at - reach,
            x1: bar.to,
            y1: bar.at + reach,
        }
    }

    /// Finds the bars that are part of a frame or of a ruled table: one that
    /// meets a rule across the line, or goes on into another of its kind. The
    /// bar over what a radical sign is of may start where a fraction's in its
    /// index ends.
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
        let mut over_radicals = vec![false; self.sheet.bars.len()];
        for at in 0..first {
            if let Some(bar) = self.overbar(at)? {
                over_radicals[bar - first] = true;
            }
        }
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
            let goes_on = !(meets || over_radicals[at])
                && self.bars_near(ends)?.into_iter().any(|other| {
                    let next = self.bar(other);
                    other != first + at
                        && !over_radicals[other - first]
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
        let around = self.about(bar);
        let rect = Rect {
            y0: if above { bar.at } else { around.y0 },
            y1: if above { around.y1 } else { bar.at },
            ..around
        };
        let mut side = Part::default();
        let mut boxes: Vec<Rect> = Vec::new();
        let mut sizes: Vec<(f64, Rect)> = Vec::new();
        let others: Vec<Bar> = self
            .bars_near(rect)?
            .into_iter()
            .map(|other| self.bar(other))
            .filter(|other| other.at != bar.at)
            .collect();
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
            self.spend(others.len())?;
            // What stands past another bar is that one's.
            let past = others.iter().any(|other| {
                let between =
                    (bar.at.min(ink.mid_y())..=bar.at.max(ink.mid_y())).contains(&other.at);
                between && (other.from..=other.to).contains(&ink.mid_x())
            });
            if past || self.walled(ink, foot)? {
                continue;
            }
            if self.places[other].is_none() {
                return Ok(None);
            }
            sizes.push((em, ink));
            side.units.push(other);
            boxes.push(self.groups.rect(other));
        }
        // The largest that no other of them stands before: past those is the
        // operator one of them is a limit of, or that the whole fraction is.
        crate::sort::by(&mut sizes, |a, b| b.0.total_cmp(&a.0));
        for (em, ink) in &sizes {
            self.spend(sizes.len())?;
            let before = |other: &Rect| {
                let apart = if above {
                    ink.y0 - other.y1
                } else {
                    other.y0 - ink.y1
                };
                apart >= -0.05 * em && other.shared_x(*ink) > 0.0
            };
            if !sizes.iter().any(|(_, other)| before(other)) {
                side.size = *em;
                break;
            }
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
        let own = side.units.iter().map(|at| extent(&self.sheet.units[*at]));
        let own = own.fold(Rect::EMPTY, Rect::union);
        side.own = (own.x1 - own.x0).max(0.0);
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
    /// one that opens with the rows after it; the bars there too where `bars`
    /// says so, once each has what it divides.
    fn join_fences(
        &mut self,
        fences: &[(usize, Option<usize>)],
        bars: bool,
    ) -> Result<(), Overrun> {
        for (open, close) in fences {
            if !self.places[*open].is_some_and(|place| place.is_tall()) {
                continue;
            }
            let fence = &self.sheet.units[*open];
            match close {
                Some(close) => {
                    let between = enclosed(fence, &self.sheet.units[*close]);
                    self.join_region(*open, between, (true, bars))?;
                }
                None if fence.kind == Kind::Open => self.join_cases(*open, bars)?,
                None => {}
            }
        }
        Ok(())
    }

    /// The rows after the tall fence at `at`, which nothing closes: what
    /// stands within its height to its right, column after column. On the
    /// fence's own line the sentence goes on after them, past where they end.
    fn join_cases(&mut self, at: usize, bars: bool) -> Result<(), Overrun> {
        let sheet = self.sheet;
        let fence = &sheet.units[at];
        let em = self.places[at].map_or(fence.size, |place| place.sizes.0);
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
        // Where the rows over the line and under it end, and that on it.
        let (mut others, mut own) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut seen = fence.to;
        loop {
            let first = taken.is_empty();
            let next = Rect {
                x0: seen - 0.2 * em,
                x1: rows.x1 + if first { em } else { COLUMN * em },
                ..rows
            };
            seen = rows.x1;
            let mut near = self.units_near(next)?;
            near.retain(|other| {
                let unit = &sheet.units[*other];
                *other != at
                    && (rows.x0..=next.x1).contains(&unit.from)
                    && (next.y0..=next.y1).contains(&unit.ink.mid_y())
                    && taken.binary_search(other).is_err()
            });
            // The rows over the line and under it say how far the one on it goes
            // on.
            crate::sort::by(&mut near, |a, b| {
                let [a, b] = [a, b].map(|at| &sheet.units[*at]);
                let order = on_line(a).cmp(&on_line(b));
                order.then(a.from.total_cmp(&b.from))
            });
            let mut edge = rows.x1;
            for other in near {
                let unit = &sheet.units[other];
                if !on_line(unit) {
                    others = others.max(unit.to);
                } else if unit.from > others && unit.from - own >= GOES_ON * em {
                    if unit.kind == Kind::Operator && unit.from - edge <= AFTER_ROWS * em {
                        self.groups.join(at, other);
                    }
                    continue;
                } else {
                    own = own.max(unit.to);
                }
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
        self.join_region(at, rows, (false, bars))
    }

    /// Joins the sets that stand beside each other on a row, the space
    /// between them measured from all that each holds; whether any were.
    fn join_rows(&mut self) -> Result<bool, Overrun> {
        let sets = self.rows()?;
        let homes: Vec<usize> = (0..self.places.len())
            .map(|at| self.groups.root(at))
            .collect();
        let mut joined = false;
        for (root, set) in &sets {
            let whole = self.groups.rect(*root);
            let (places, em) = (&set.places, set.size());
            // What a pair of delimiters encloses may stand in columns.
            let goes_on = set.pairs.iter().any(|(_, close)| *close >= set.core.x1);
            let furthest = if goes_on {
                COLUMN
            } else {
                2.0 * BETWEEN_OPERATORS
            };
            let after = Rect {
                x0: whole.x1.min(set.core.x1) - AFTER_BASE * em,
                x1: whole.x1 + furthest * em,
                ..whole
            };
            let mut near = self.units_near(after)?;
            near.extend(self.bars_near(after)?);
            for other in near.iter().copied() {
                let (Some(next), Some(others)) = (self.places[other], sets.get(&homes[other]))
                else {
                    continue;
                };
                if self.groups.root(other) == self.groups.root(*root) {
                    continue;
                }
                self.spend(places.len() + others.places.len())?;
                // The last of the one on the row, and the first of the other.
                let last = places
                    .iter()
                    .filter(|place| place.middle() < next.middle() && place.is_on_row(&next))
                    .max_by(|a, b| a.to.total_cmp(&b.to));
                let first = !others
                    .places
                    .iter()
                    .any(|place| place.middle() < next.middle() && place.is_on_row(&next));
                let Some(last) = last.filter(|_| first) else {
                    continue;
                };
                self.spend(near.len())?;
                let own = self.groups.rect(other);
                let size = last.row_size(&next);
                let opened = is_open(places, last);
                // Where the other starts, which may go on elsewhere as well.
                let starts = |after: Rect| {
                    if after.x0 > last.to {
                        after.x0.min(next.from)
                    } else {
                        next.from
                    }
                };
                // A mark may go on past what it is drawn over, or end before.
                let marks = near.iter().filter(|mark| {
                    let unit = self.sheet.units.get(**mark);
                    self.marks.get(**mark) == Some(&true)
                        && homes[**mark] == homes[other]
                        && unit.is_some_and(|unit| (unit.from..=unit.to).contains(&next.from))
                });
                let marked = marks.map(|mark| self.sheet.units[*mark].from);
                let ends = [
                    (set.core.x1, starts(others.core)),
                    (whole.x1, starts(own)),
                    (whole.x1, marked.fold(next.from, f64::min)),
                ];
                let near = |(end, start): (f64, f64)| {
                    let gap = start - end.max(last.to);
                    let within = (-AFTER_BASE * em..=BY_OPERATOR * size).contains(&gap);
                    last.is_beside(&next, gap) || (within && opened)
                };
                let apart = ends[0].1 - ends[0].0.max(last.to);
                let in_columns = goes_on
                    && (0.0..=COLUMN * size).contains(&apart)
                    && set.encloses(last, &next)
                    && !self.has_words(last, &next)?;
                if (in_columns || ends.into_iter().any(near))
                    && !self.walled(last.extent(), next.extent())?
                {
                    joined |= self.groups.join(*root, other);
                }
            }
        }
        for (root, set) in &sets {
            joined |= self.join_before(*root, set, &sets, &homes)?;
        }
        Ok(joined)
    }

    /// Joins the set at `root` to what stands before it on its row in a set that
    /// goes on elsewhere, as an operator does that is in another's limit;
    /// whether that was another. The space between is measured from what hangs
    /// on it there.
    fn join_before(
        &mut self,
        root: usize,
        set: &Row,
        sets: &BTreeMap<usize, Row>,
        homes: &[usize],
    ) -> Result<bool, Overrun> {
        let (core, em) = (set.core, set.size());
        // A fraction starts where its numerator does, and an index may go on
        // far before its sign and a limit before its operator.
        let starts = |place: &&Place| place.from <= core.x0 + AFTER_BASE * em;
        let mut firsts: Vec<&Place> = set.places.iter().filter(starts).collect();
        let large = set
            .places
            .iter()
            .filter(|place| place.sizes.0 > SCRIPT * em);
        firsts.extend(large.min_by(|a, b| a.from.total_cmp(&b.from)));
        let before = Rect {
            x0: core.x0 - 2.0 * BETWEEN_OPERATORS * em,
            y0: core.y0 - RAISED * em,
            x1: core.x0 + AFTER_BASE * em,
            y1: core.y1 + RAISED * em,
        };
        // Where each set ends that reaches in there.
        let mut ends: BTreeMap<usize, f64> = BTreeMap::new();
        for other in self.units_near(before)? {
            let unit = &self.sheet.units[other];
            if homes[other] != root
                && (before.x0..=before.x1).contains(&unit.to)
                && unit.ink.shared_y(before) > 0.0
            {
                let end = ends.entry(homes[other]).or_insert(unit.to);
                *end = end.max(unit.to);
            }
        }
        let mut joined = false;
        for (other, end) in ends {
            let Some(others) = sets.get(&other) else {
                continue;
            };
            self.spend(firsts.len().saturating_mul(others.places.len()))?;
            for first in &firsts {
                let last = others
                    .places
                    .iter()
                    .filter(|place| place.middle() < first.middle() && place.is_on_row(first))
                    .max_by(|a, b| a.to.total_cmp(&b.to));
                let Some(last) = last else {
                    continue;
                };
                if last.is_beside(first, core.x0 - end.max(last.to))
                    && !self.walled(last.extent(), first.extent())?
                {
                    joined |= self.groups.join(root, other);
                }
            }
        }
        Ok(joined)
    }

    /// The sets that are formulas, in the order the page reads them.
    fn take(&mut self) -> Vec<Found> {
        let mut sets: BTreeMap<usize, Found> = BTreeMap::new();
        for at in 0..self.groups.boxes.len() {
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
            set.refused = glyphs + set.bars.len() > self.sheet.held.max_math_glyphs;
            set.display = self.stands_alone(*root, &sets);
            if !set.display && !set.refused {
                self.trim(&mut set.units);
                if !self.is_formula(&set.units) {
                    continue;
                }
            }
            if !set.refused {
                let placed = set.units.iter().map(|at| {
                    let unit = &self.sheet.units[*at];
                    // A word between two fences has no place of its own.
                    self.places[*at].unwrap_or_else(|| Place::of(self.sheet, unit, unit.size))
                });
                set.places = placed.collect();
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
        let units = self.sheet.units.iter().enumerate();
        let units = units.filter(|(_, unit)| unit.kind != Kind::Prose);
        Found {
            units: units.map(|(at, _)| at).collect(),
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
                    && (on.holds(&place, sheet.axis)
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
    /// The size of the largest that is next to it; zero where there is nothing.
    size: f64,
    /// How long they are, by themselves and with all that is joined to them.
    own: f64,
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
pub(super) fn tuck(base: &Place) -> f64 {
    if base.kind == Kind::Operator || base.is_tall() {
        0.6
    } else {
        0.25
    }
}

/// Whether `next` stands right after `s`, as large and raised or lowered from
/// it, as one index of a tensor after another does.
fn is_staggered(s: &Unit, next: &Unit) -> bool {
    let em = s.size.max(next.size);
    (s.size - next.size).abs() <= 0.05 * em
        && next.from > s.from
        && (next.from - s.to).abs() <= STAGGERED * em
        && (0.15 * em..=1.6 * em).contains(&(next.baseline - s.baseline).abs())
}

/// How far over or under `unit` a limit of it stands at most, in ems.
fn limits(unit: &Unit) -> f64 {
    let along = |c| operators::axis(c) == StretchAxis::Inline;
    if unit.kind.is_fence() {
        0.0
    } else if grows(unit) || unit.kind == Kind::Function || unit.only().is_some_and(is_brace) {
        FROM_OPERATOR
    } else if unit.only().is_some_and(along) {
        FROM_ARROW
    } else {
        FROM_OTHER
    }
}

/// Whether the smaller `s` stands over or under `base`, which stands at
/// `place`, as a limit does: the middle of the narrower within the other, and
/// near it where `base` is nothing that limits are set on. What a brace says of
/// what it is drawn over or under stands on its other side, and is as large as
/// the brace may be; and a mark of one side is no limit on the other.
fn is_limit(s: &Unit, base: &Unit, place: &Place) -> bool {
    let em = place.em();
    let over = s.ink.mid_y() > base.ink.mid_y();
    let beyond = if over { Side::Over } else { Side::Under };
    let brace = base.only().filter(|c| is_brace(*c)).and_then(accent_side);
    let fits = match brace {
        Some(side) => side == beyond && (SMALLEST * em..=1.05 * em).contains(&s.size),
        None => place.takes(s.size),
    };
    let own = s.only().and_then(accent_side);
    if base.kind.is_fence() || !fits || own.is_some_and(|own| own != Side::Either && own != beyond)
    {
        return false;
    }
    let off_centre = if place.limits > FROM_OTHER {
        f64::INFINITY
    } else {
        AFTER_BASE
    };
    let gap = -s.ink.shared_y(base.ink);
    let advance = Rect {
        x0: base.from.min(base.ink.x0),
        x1: base.to.max(base.ink.x1),
        ..base.ink
    };
    let centred = (base.from..=base.to).contains(&s.ink.mid_x())
        || (s.from..=s.to).contains(&base.ink.mid_x());
    (-0.1 * em..=place.limits * em).contains(&gap)
        && s.ink.shared_x(advance) > 0.0
        && (off_centre == f64::INFINITY
            || (centred && (s.ink.mid_x() - base.ink.mid_x()).abs() <= off_centre * em))
}

/// Which side of its base a mark is drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Side {
    Over,
    Under,
    Either,
}

/// The side `c` is drawn on where it is drawn over or under what it belongs
/// to: a mark, a brace, or what stretches along the line.
pub(super) fn accent_side(c: char) -> Option<Side> {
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

/// Whether `c` is a brace or a bracket drawn over or under a row, which what is
/// said of the row stands beyond.
pub(super) fn is_brace(c: char) -> bool {
    matches!(c, '\u{23B4}'..='\u{23B5}' | '\u{23DC}'..='\u{23E1}')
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
        && (-LAPS_MARKED * em..=FROM_MARKED * em).contains(&gap)
        && mark.ink.shared_x(base.ink) >= 0.4 * narrower
}

/// The delimiters among `units`, each a unit and its place: every one that opens
/// with the one that closes it, and one by itself with none. Those that stand
/// between two that belong together, and closed nothing, are left out.
///
/// What closes is as tall as what it closes and at its height, a bar as nearly as
/// one glyph drawn twice is. That may do either: it closes the same one where that
/// is what was opened last and something stands between the two, and opens
/// otherwise. Anything else closes its own mirror image before another, as the
/// angle bracket after a bar does.
pub(super) fn pairs<'a>(
    units: impl Iterator<Item = (usize, &'a Unit)>,
    mut spend: impl FnMut(usize) -> Result<(), Overrun>,
) -> Result<Vec<(usize, Option<usize>)>, Overrun> {
    let mut fences: Vec<(usize, &Unit)> = units.filter(|(_, unit)| unit.kind.is_fence()).collect();
    crate::sort::by(&mut fences, |a, b| a.1.from.total_cmp(&b.1.from));
    let mut pairs: Vec<(usize, Option<usize>)> = Vec::new();
    // The ones nothing has closed yet.
    let mut open: Vec<(usize, &Unit)> = Vec::new();
    for (at, unit) in fences {
        spend(open.len())?;
        let (em, height) = if unit.kind == Kind::Either {
            (0.05, 0.01)
        } else {
            (0.15, 0.03)
        };
        let as_tall = |(_, other): &(usize, &Unit)| {
            let near = em * unit.size.max(other.size) + height * other.ink.height();
            (unit.ink.y0 - other.ink.y0).abs() <= near && (unit.ink.y1 - other.ink.y1).abs() <= near
        };
        let last = open.iter().rfind(|other| as_tall(other));
        let partner = match unit.kind {
            Kind::Close => {
                let mirrored = unit.only().and_then(tinker_pdf_shape::unicode::mirrored);
                let is_own = |other: &&(usize, &Unit)| as_tall(other) && other.1.only() == mirrored;
                open.iter().rfind(is_own).or(last)
            }
            Kind::Either => last.filter(|(_, other)| {
                other.text == unit.text && unit.from - other.to > 0.1 * unit.size
            }),
            _ => None,
        };
        match partner.copied() {
            Some((partner, other)) => {
                let between = enclosed(other, unit);
                open.retain(|(_, other)| {
                    !(between.x0..=between.x1).contains(&other.ink.mid_x())
                        || !(between.y0..=between.y1).contains(&other.ink.mid_y())
                });
                pairs.push((partner, Some(at)));
            }
            None if unit.kind != Kind::Close => open.push((at, unit)),
            None => pairs.push((at, None)),
        }
    }
    pairs.extend(open.into_iter().map(|(at, _)| (at, None)));
    Ok(pairs)
}

/// The box of the delimiters `open` and `close` with all that is between them.
fn enclosed(open: &Unit, close: &Unit) -> Rect {
    let slack = 0.1 * close.size;
    Rect {
        x0: open.ink.x0,
        y0: open.ink.y0.min(close.ink.y0) - slack,
        x1: close.ink.x1,
        y1: open.ink.y1.max(close.ink.y1) + slack,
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

/// How far `bar` starts from the right end of the radical sign `sign` and from
/// its top, where it may be the one over what the sign is of.
pub(super) fn off_sign(sign: &Unit, bar: &Bar) -> Option<f64> {
    let em = sign.size;
    let along = (bar.from - sign.ink.x1).abs();
    let up = (bar.at + bar.thick / 2.0 - sign.ink.y1).abs();
    (along <= 0.2 * em && up <= 0.25 * em).then_some(along + up)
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
            style: None,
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
            held: crate::ReadingLimits::DEFAULT,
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

    /// What stands beyond a brace from what it is of is its label, where it is as
    /// small as a script of that.
    #[test]
    fn a_brace_has_its_label_beyond_it() {
        let stacked = |label: f64| {
            let mut brace = unit("\u{23DF}", Kind::Operator, 0.0, 9.0, 0.0, 6.0);
            (brace.ink.y0, brace.ink.y1) = (-3.0, -1.0);
            let units = vec![
                letter("a", 0.0, 0.0, EM),
                letter("b", 5.0, 0.0, EM),
                brace,
                letter("n", 3.0, -4.0 - 0.7 * label, label),
            ];
            zones(&sheet(units, vec![], vec![]))
        };
        assert_eq!(stacked(6.0), ["a b \u{23DF} n"]);
        assert_eq!(stacked(EM), ["a b \u{23DF}"]);
    }

    /// Each delimiter goes with the one that closes it, on its own line and as
    /// tall: a bar with the same bar, where something stands between the two,
    /// and one that nothing closes by itself.
    #[test]
    fn delimiters_are_paired_inside_out() {
        let paired = |row: &str| {
            let units: Vec<Unit> = (0_u8..)
                .zip(row.chars())
                .map(|(at, c)| {
                    let kind = match c {
                        '(' | '\u{27E8}' => Kind::Open,
                        ')' | '\u{27E9}' => Kind::Close,
                        '|' => Kind::Either,
                        _ => Kind::Letter,
                    };
                    unit(&c.to_string(), kind, 5.0 * f64::from(at), 5.0, 0.0, EM)
                })
                .collect();
            let mut found = pairs(units.iter().enumerate(), |_| Ok(())).expect("in budget");
            found.sort_unstable();
            found
        };
        assert_eq!(paired("(a(b)c)"), [(0, Some(6)), (2, Some(4))]);
        assert_eq!(paired("(|a|b)"), [(0, Some(5)), (1, Some(3))]);
        assert_eq!(paired("|a|b|c|"), [(0, Some(2)), (4, Some(6))]);
        assert_eq!(paired("(|a\u{27E9}b)"), [(0, Some(5)), (1, Some(3))]);
        assert_eq!(paired("\u{27E8}a|b\u{27E9}"), [(0, Some(4))]);
        assert_eq!(paired("a)(b"), [(1, None), (2, None)]);

        // Two on different lines, and two of different heights, are no pair.
        let two = |second: Unit| {
            let units = [unit("(", Kind::Open, 0.0, 5.0, 0.0, EM), second];
            pairs(units.iter().enumerate(), |_| Ok(())).expect("in budget")
        };
        let close = |baseline, size| unit(")", Kind::Close, 10.0, 5.0, baseline, size);
        let bars = |size| {
            let bar = |from, size| unit("|", Kind::Either, from, 2.0, 0.0, size);
            let units = [bar(0.0, EM), bar(10.0, size)];
            pairs(units.iter().enumerate(), |_| Ok(())).expect("in budget")
        };
        assert_eq!(two(close(0.0, EM)), [(0, Some(1))]);
        assert_eq!(two(close(-12.0, EM)), [(1, None), (0, None)]);
        assert_eq!(two(close(0.0, 2.0 * EM)), [(1, None), (0, None)]);
        // The bars of a pair are one glyph twice, and those of two pairs in each
        // other are nearly as tall.
        assert_eq!(two(close(0.0, 1.1 * EM)), [(0, Some(1))]);
        assert_eq!(bars(1.01 * EM), [(0, Some(1))]);
        assert_eq!(bars(1.1 * EM), [(0, None), (1, None)]);
    }

    /// The entries of a row between two delimiters stand in columns, much further
    /// from one another than an operand is from its operator; what has a word
    /// between is a sentence.
    #[test]
    fn the_columns_between_two_delimiters_are_one_formula() {
        let row = |fences: [(&str, Kind); 2], between: Option<Unit>| {
            let [open, close] = fences;
            let mut units = vec![
                unit(open.0, open.1, 0.0, 4.0, 0.0, EM),
                letter("\u{1D44E}", 4.0, 0.0, EM),
                letter("\u{1D44F}", 24.0, 0.0, EM),
                unit(close.0, close.1, 29.0, 4.0, 0.0, EM),
            ];
            units.extend(between);
            zones(&sheet(units, vec![], vec![]))
        };
        let parens = [("(", Kind::Open), (")", Kind::Close)];
        assert_eq!(row(parens, None), ["( \u{1D44E} \u{1D44F} )"]);
        let word = unit("or", Kind::Prose, 11.0, 9.0, 0.0, EM);
        assert_eq!(row(parens, Some(word)), ["\u{1D44E}", "\u{1D44F}"]);
        // Neither are two that nothing encloses.
        let commas = [(",", Kind::Punct), (",", Kind::Punct)];
        assert_eq!(row(commas, None), [", \u{1D44E}", "\u{1D44F} ,"]);
    }

    /// After a tall delimiter that nothing closes stand the cases of a value,
    /// column after column, with the words of them. On its own line the sentence
    /// goes on past them, further from the end of the others than two words are
    /// from each other.
    #[test]
    fn a_sentence_goes_on_after_the_cases() {
        let cases = |rows: &[f64], next: f64| {
            let mut brace = unit("{", Kind::Open, 0.0, 5.0, 0.0, EM);
            (brace.ink.y0, brace.ink.y1) = (-17.5, 22.5);
            let mut units = vec![brace];
            for baseline in rows {
                units.push(letter("\u{1D465}", 6.0, *baseline, EM));
                units.push(letter("y", 22.0, *baseline, EM));
            }
            units.push(unit("odd", Kind::Prose, next, 15.0, 0.0, EM));
            zones(&sheet(units, vec![], vec![]))
        };
        let two = "{ \u{1D465} y \u{1D465} y";
        let three = "{ \u{1D465} y \u{1D465} y \u{1D465} y";
        assert_eq!(cases(&[7.0, -7.0], 31.5), [two]);
        assert_eq!(cases(&[14.0, 0.0, -14.0], 31.5), [three]);
        assert_eq!(cases(&[14.0, 0.0, -14.0], 30.0), [format!("{three} odd")]);
    }

    /// Two delimiters are on the row of what stands between them, though a script
    /// inside stands as high as their middle or a larger letter before them does.
    #[test]
    fn a_pair_is_as_large_as_what_it_encloses() {
        let mut open = unit("(", Kind::Open, 0.0, 4.0, 0.0, 20.0);
        (open.ink.y0, open.ink.y1) = (-5.0, 15.0);
        let close = Unit {
            text: ")".to_owned(),
            kind: Kind::Close,
            from: 14.0,
            to: 18.0,
            ink: Rect {
                x0: 14.0,
                x1: 18.0,
                ..open.ink
            },
            ..open.clone()
        };
        let sheet = sheet(
            vec![
                open,
                letter("\u{1D465}", 4.0, 2.5, EM),
                // Its middle is where the delimiters' is.
                letter("i", 9.0, 3.5, 6.0),
                close,
            ],
            vec![],
            vec![],
        );
        let found = find(&sheet);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].places[0].sizes, (EM, 20.0));
        assert_eq!(found[0].places[3].sizes, (EM, 20.0));
    }

    /// What stands under the bar of a fraction is not joined to what stands over
    /// it, and a bar over a row that a shorter one is part of waits for all of
    /// that row.
    #[test]
    fn a_long_bar_waits_for_the_row_of_a_short_one() {
        // `a` over `b` over `c`, a factor `d` after the inner fraction a space
        // and an operator's side away.
        let units = |last: f64| {
            vec![
                letter("a", 0.75, 7.4, 7.0),
                letter("b", 0.75, -1.4, 7.0),
                unit("\u{2211}", Kind::Operator, 6.5, 7.0, 1.6, EM),
                letter("d", last, 1.6, EM),
                letter("c", 8.0, -14.0, EM),
            ]
        };
        let bars = vec![bar(0.0, 5.0, 5.0), bar(0.0, 24.0, -5.5)];
        assert_eq!(
            zones(&sheet(units(18.0), bars.clone(), vec![])),
            ["a b \u{2211} d c"]
        );
        // The same row with no such factor is not as long as the bar.
        assert_eq!(zones(&sheet(units(60.0), bars, vec![])), ["a b \u{2211}"]);
    }

    /// The bar of a fraction in the index of a radical ends where the bar over
    /// what the sign is of starts, and they are no line of a table for it.
    #[test]
    fn a_bar_in_an_index_goes_on_into_no_other() {
        let mut sign = unit("\u{221A}", Kind::Operator, 0.0, 8.0, -1.0, EM);
        (sign.ink.y0, sign.ink.y1) = (-1.5, 9.8);
        let units = |sign: Unit| {
            vec![
                sign,
                letter("y", 8.0, 0.0, EM),
                letter("a", 3.5, 10.4, 5.0),
                letter("b", 3.5, 5.4, 5.0),
            ]
        };
        let bars = vec![bar(8.0, 13.0, 9.6), bar(2.5, 7.5, 9.5)];
        assert_eq!(
            zones(&sheet(units(sign.clone()), bars.clone(), vec![])),
            ["\u{221A} y a b"]
        );
        // Without a sign they are one.
        sign.text = "\u{2211}".to_owned();
        let found = find(&sheet(units(sign), bars, vec![]));
        assert!(found.iter().all(|found| found.bars.is_empty()));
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

    /// Words set as a script are their base's, and so is what follows them on
    /// the base's row; a word on the row is the sentence's.
    #[test]
    fn words_are_a_script_and_no_operand() {
        let word = |text, from, baseline| unit(text, Kind::Prose, from, 9.0, baseline, 6.0);
        let row = |scripts: Vec<Unit>| {
            let mut units = vec![unit("\u{1D438}", Kind::Letter, 0.0, 7.0, 0.0, EM)];
            units.extend(scripts);
            units.push(unit("\u{2264}", Kind::Operator, 30.0, 7.0, 0.0, EM));
            units.push(letter("y", 40.0, 0.0, EM));
            sheet(units, vec![], vec![])
        };
        let lowered = row(vec![word("not", 7.2, -2.0), word("in", 17.7, -2.0)]);
        assert_eq!(zones(&lowered), ["\u{1D438} not in \u{2264} y"]);
        let level = row(vec![word("not", 7.2, 0.0), word("in", 17.7, 0.0)]);
        assert_eq!(zones(&level), ["\u{1D438}"]);
    }

    /// An index further from its base than a script stands is that of the base
    /// of the index before it, where it starts at that one's end on the other
    /// side of the row.
    #[test]
    fn a_staggered_index_is_of_the_first_ones_base() {
        let indices = |second: f64| {
            sheet(
                vec![
                    unit("\u{1D447}", Kind::Letter, 0.0, 7.0, 0.0, EM),
                    unit("abcd", Kind::Letter, 7.2, 12.0, 4.0, 6.0),
                    letter("e", 19.2, second, 6.0),
                ],
                vec![],
                vec![],
            )
        };
        assert_eq!(zones(&indices(-2.0)), ["\u{1D447} abcd e"]);
        // One that is on neither side is not.
        assert_eq!(zones(&indices(0.3)), ["\u{1D447} abcd"]);
    }

    /// A script that stands over all of its base is joined to it by what hangs
    /// on the script and reaches back, and by nothing else.
    #[test]
    fn a_script_over_its_base_is_joined_by_its_own() {
        let raised = |index: bool| {
            let mut units = vec![
                unit("\u{1D465}", Kind::Letter, 0.0, 5.0, 0.0, EM),
                letter("y", 5.0, 9.6, 6.0),
            ];
            if index {
                units.push(letter("j", 8.0, 7.0, 4.0));
            }
            sheet(units, vec![], vec![])
        };
        assert_eq!(zones(&raised(false)), ["\u{1D465}"]);
        assert_eq!(zones(&raised(true)), ["\u{1D465} y j"]);
    }

    /// What hangs on a script before it or after it parts it from its base, and
    /// it is measured from there.
    #[test]
    fn a_script_is_measured_from_what_hangs_on_it() {
        let nested = |index: bool| {
            let mut units = vec![
                unit("\u{1D44A}", Kind::Letter, 0.0, 9.0, 0.0, EM),
                letter("b", 15.2, -4.0, 7.0),
            ];
            if index {
                units.push(unit("a", Kind::Letter, 9.1, 6.0, -0.2, 5.0));
            }
            sheet(units, vec![], vec![])
        };
        assert_eq!(zones(&nested(false)), ["\u{1D44A}"]);
        assert_eq!(zones(&nested(true)), ["\u{1D44A} b a"]);
    }

    /// Script by script, an index comes to stand under an operator or a name
    /// that is no part of its own row: it starts where that ends.
    #[test]
    fn what_starts_where_a_name_ends_is_no_limit_of_it() {
        let after = |from: f64| {
            let units = vec![
                unit("max", Kind::Function, 0.0, 20.0, 0.0, EM),
                unit("\u{1D458}", Kind::Letter, from, 4.0, -8.0, 7.0),
            ];
            zones(&sheet(units, vec![], vec![]))
        };
        assert_eq!(after(8.0), ["max \u{1D458}"]);
        assert_eq!(after(19.99), ["\u{1D458}"]);
    }

    /// A delimiter drawn at the size of what it encloses is that large, though
    /// a larger letter beside it is centred where it is; one drawn larger is as
    /// large as what stands on its axis, and round two rows as those are, though a
    /// script of the lower, or a mark over that, is where its middle is.
    #[test]
    fn a_delimiter_is_as_large_as_its_own_row() {
        let size_of = |units: Vec<Unit>| {
            let sheet = sheet(units, vec![], vec![]);
            let size = Zones::new(&sheet).size_beside(0);
            size.expect("in budget")
        };
        let natural = vec![
            unit("(", Kind::Open, 0.0, 2.0, 0.0, 6.0),
            letter("p", 2.0, 0.0, 6.0),
            // Centred a tenth of its size from the delimiter.
            letter("\u{1D453}", 5.0, -2.0, 12.0),
        ];
        assert_eq!(size_of(natural), 6.0);
        let scaled = vec![
            unit("(", Kind::Open, 0.0, 4.0, 0.0, 20.0),
            letter("p", 4.0, 4.5, 10.0),
            letter("j", 9.0, 2.5, 7.0),
        ];
        assert_eq!(size_of(scaled), 10.0);
        for (between, baseline, size) in [("2", 5.25, 7.0), ("\u{AF}", 3.0, 16.0)] {
            let mut tall = unit("(", Kind::Open, 0.0, 4.0, 0.0, 30.0);
            (tall.ink.y0, tall.ink.y1) = (-7.0, 21.0);
            let rows = vec![
                tall,
                letter("p", 4.0, 11.0, EM),
                letter("q", 4.0, -2.0, EM),
                unit(between, Kind::Operator, 9.0, 4.0, baseline, size),
            ];
            assert_eq!(size_of(rows), EM, "{between}");
        }
    }

    /// A page past the budget is one zone of all that may be mathematics on it,
    /// whatever had been placed by then.
    #[test]
    fn a_page_that_is_refused_answers_all_of_it() {
        let units = vec![
            unit("Let", Kind::Prose, 0.0, 15.0, 0.0, EM),
            letter("\u{1D465}", 17.5, 0.0, EM),
            unit("=", Kind::Operator, 25.0, 7.0, 0.0, EM),
        ];
        let sheet = sheet(units, vec![], vec![]);
        let whole = Zones::new(&sheet).whole();
        assert!(whole.refused);
        assert_eq!(whole.units, [1, 2]);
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
