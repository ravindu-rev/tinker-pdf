//! Coordinates with as few decimals as leave what is drawn within a distance on the page
//! of where it was (`docs/design/optimisation.md`, "Content").

use std::f64::consts::SQRT_2;
use std::ops::Range;

use super::{by_decimals, numbers, spelled, Codes, UNITS};
use crate::device::Operation;
use crate::filter::{Edits, Operations};
use crate::state::{GraphicsState, Matrix};
use crate::tokenizer::{Token, Tokenizer};

type Point = (f64, f64);

/// The last of the decimals that a number is rounded to at the most.
const LAST: f64 = 1.0 / UNITS[UNITS.len() - 1];

/// How a stream is drawn, as far as that says how far on the page what it draws goes with
/// its numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawn {
    scale: Scale,
    /// What the state it begins in may have that a page's content does not begin with
    /// (8.10.1): how far text is stretched along its line, how wide a line is, and whether
    /// it is dashed.
    stretch: f64,
    pen: f64,
    is_dashed: bool,
}

/// How long on the page a unit along each axis of a space is, at the most.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    across: f64,
    up: f64,
}

/// Writes coordinates — the points of paths, where a line of text begins and what adjusts
/// the places of its glyphs (8.5.2, 9.4.2, 9.4.3) — with as few decimals as leave what is
/// drawn within a distance on the page of where it was.
///
/// What is stated relative to something is written relative to where that is written, so
/// that no error adds to another along a line. A coordinate comes to one number wherever a
/// path of one space has it, so that what abuts still does, but where two points in a row
/// would come together, and where a path is stroked: a side of that shorter than the pen
/// is wide is not turned by more than leaves the corners of the pen within the distance
/// too. A mitre, whose tip is where two edges meet, goes further the sharper it is.
///
/// A matrix, a size, a spacing and a width scale what follows, and no distance bounds what
/// that does: they stay as they are. So do the points of a path that is dashed, along which
/// errors do add up; what adjusts a font that nothing is known of; and the paths, or the
/// text, of a stream that has one where 8.2 has none, whose space may be another by the
/// time it is drawn.
#[derive(Debug)]
pub struct Rounding {
    within: f64,
    drawn: Drawn,
    ahead: Ahead,
    /// The point a side of the path goes on from, and the one its subpath began with.
    last: Option<Placed>,
    first: Option<Placed>,
    line: Option<Line>,
}

/// A point, as it was stated and as it is written.
#[derive(Clone, Copy, Debug)]
struct Placed {
    was: Point,
    is: Point,
}

/// The space that a point of a path is in.
struct Space {
    scale: Scale,
    /// How wide on the page the pen is that strokes the path; nothing, where none does.
    pen: f64,
}

/// How far the line of text that is written is from the one that was stated.
#[derive(Clone, Copy, Debug)]
struct Line {
    /// Where it begins, in user space.
    off: Point,
    /// How far along it, by adjustments that are not stretched, the glyphs are from where
    /// they are due beside that, and which way that is.
    owed: f64,
    way: Way,
    /// How far on the page they are off otherwise.
    lost: f64,
}

/// Which way the glyphs of a line follow one another, and by how much stretched (9.3.4).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Way {
    is_vertical: bool,
    stretch: f64,
}

/// What has to be known of a stream before its first operator is written.
#[derive(Debug, Default)]
struct Ahead {
    /// Where the paths are that are stroked, in order, each from its own first byte, and
    /// those of them that are written across two parts of the stream.
    stroked: Vec<Range<usize>>,
    parted: Vec<Range<usize>>,
    /// Whether every path, and every text object, holds what one may hold, and nothing is
    /// drawn of one that is not in it (8.2, Figure 9); and whether what constructs a path
    /// has the operands that it takes.
    has_paths_in_place: bool,
    has_text_in_place: bool,
}

/// What stands for an operator: its operands, and which it is where that is another.
pub(super) type Rounded = (Vec<Token>, Option<&'static [u8]>);

impl Drawn {
    /// As the content of a page is, in the state that begins in (8.4.1), where a unit of
    /// its space is `unit` long: the page's `/UserUnit` (7.7.3.3).
    #[must_use]
    pub fn on_a_page(unit: f64) -> Drawn {
        Drawn {
            scale: Scale {
                across: unit,
                up: unit,
            },
            stretch: 0.0,
            pen: 0.0,
            is_dashed: false,
        }
    }

    /// As one is on such a page whose first operator is about to run in `state`.
    #[must_use]
    pub fn begun_in(state: &GraphicsState, unit: f64) -> Drawn {
        let space = &state.ctm;
        Drawn {
            scale: Scale {
                across: unit * length((space.a, space.b)),
                up: unit * length((space.c, space.d)),
            },
            stretch: state.text.horizontal_scale.abs(),
            pen: state.line_width.abs(),
            is_dashed: !state.dashes.is_empty(),
        }
    }

    /// As both are, for a stream that is drawn as either.
    #[must_use]
    pub fn or(self, other: Drawn) -> Drawn {
        Drawn {
            scale: Scale {
                across: self.scale.across.max(other.scale.across),
                up: self.scale.up.max(other.scale.up),
            },
            stretch: self.stretch.max(other.stretch),
            pen: self.pen.max(other.pen),
            is_dashed: self.is_dashed || other.is_dashed,
        }
    }
}

impl Scale {
    /// That of a space which `space` maps to this one: no smaller than it is, whichever way
    /// this one goes on to be turned.
    fn through(self, space: &Matrix) -> Scale {
        Scale {
            across: space.a.abs() * self.across + space.b.abs() * self.up,
            up: space.c.abs() * self.across + space.d.abs() * self.up,
        }
    }

    /// How far on the page, at the most, a point goes that goes `by` this in the space.
    fn distance(self, by: Point) -> f64 {
        by.0.abs() * self.across + by.1.abs() * self.up
    }

    /// Whether it says how far that is. A space that is flat on the page says of one axis
    /// nothing.
    fn is_known(self) -> bool {
        let is_known = |scale: f64| scale > 0.0 && scale.is_finite();
        is_known(self.across) && is_known(self.up)
    }
}

impl Line {
    /// One that begins `off` from where it was stated to.
    fn off(off: Point) -> Line {
        Line {
            off,
            owed: 0.0,
            way: Way::default(),
            lost: 0.0,
        }
    }
}

impl Ahead {
    fn of(content: &[u8], edits: &Edits) -> Ahead {
        let mut ahead = Ahead {
            has_paths_in_place: true,
            has_text_in_place: true,
            ..Ahead::default()
        };
        let mut operations = Operations::new(content);
        let mut path = None;
        let mut is_in_text = false;
        while let Some(operation) = operations.next_operation() {
            let begun = path.take();
            if let Some(count) = takes(operation.operator) {
                ahead.has_paths_in_place &= are_numbers(operation.operands, count);
            }
            match operation.operator {
                b"m" | b"re" => {
                    let own = Tokenizer::start_of_first(operation.written);
                    path = begun.or(Some(operation.span.start + own));
                }
                b"l" | b"c" | b"v" | b"y" | b"h" => {
                    ahead.has_paths_in_place &= begun.is_some();
                    path = begun;
                }
                b"W" | b"W*" => path = begun,
                b"f" | b"F" | b"f*" | b"n" => {}
                b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" => {
                    if let Some(path) = begun.map(|begun| begun..operation.span.end) {
                        if edits.is_parted(&path) {
                            ahead.parted.push(path.clone());
                        }
                        ahead.stroked.push(path);
                    }
                }
                _ => ahead.has_paths_in_place &= begun.is_none(),
            }
            ahead.has_text_in_place &= match operation.operator {
                b"BT" => !std::mem::replace(&mut is_in_text, true),
                b"ET" => std::mem::replace(&mut is_in_text, false),
                b"Td" | b"TD" | b"Tm" | b"T*" | b"Tj" | b"TJ" | b"'" | b"\"" => is_in_text,
                b"q" | b"Q" | b"cm" | b"Do" => !is_in_text,
                _ => true,
            };
        }
        ahead
    }
}

/// How many numbers an operator takes that constructs a path (8.5.2.1); `None` for any
/// other.
fn takes(operator: &[u8]) -> Option<usize> {
    match operator {
        b"h" => Some(0),
        b"m" | b"l" => Some(2),
        b"v" | b"y" | b"re" => Some(4),
        b"c" => Some(6),
        _ => None,
    }
}

/// Whether `operands` are `count` numbers and nothing else.
fn are_numbers(operands: &[Token], count: usize) -> bool {
    let is_one = |operand: &Token| matches!(operand, Token::Number(value) if value.is_finite());
    operands.len() == count && operands.iter().all(is_one)
}

/// Whether one of `spans`, which are in order and apart, holds what ends at `end`.
fn holds(spans: &[Range<usize>], end: usize) -> bool {
    let next = spans.partition_point(|span| span.end < end);
    spans.get(next).is_some_and(|span| span.start < end)
}

fn length((x, y): Point) -> f64 {
    (x * x + y * y).sqrt()
}

fn less(a: Point, b: Point) -> Point {
    (a.0 - b.0, a.1 - b.1)
}

/// `value` with the fewest decimals no further than `most` from it, by a unit that is
/// `scale` long; as it is, where it takes more than are written.
fn nearest(value: f64, scale: f64, most: f64) -> f64 {
    let is_near = |rounded: &f64| (rounded - value).abs() * scale <= most;
    by_decimals(value).find(is_near).unwrap_or(value)
}

/// `rounded`, where it takes fewer bytes than `stated` does.
fn shorter(stated: f64, rounded: f64) -> f64 {
    let bytes = |number: f64| spelled(&[number], b"").len();
    match bytes(rounded) < bytes(stated) {
        true => rounded,
        false => stated,
    }
}

/// What a `Td` is given to go `by` this in user space from a line that is `line`.
fn along(line: &Matrix, by: Point) -> Option<Point> {
    let area = line.a * line.d - line.b * line.c;
    let along = (
        (by.0 * line.d - by.1 * line.c) / area,
        (by.1 * line.a - by.0 * line.b) / area,
    );
    (along.0.is_finite() && along.1.is_finite()).then_some(along)
}

fn tokens(numbers: &[f64]) -> Vec<Token> {
    numbers.iter().copied().map(Token::Number).collect()
}

impl Rounding {
    /// Of a stream that is drawn as `drawn` says, by no more than `within`, in the unit
    /// that has the lengths of.
    #[must_use]
    pub fn new(within: f64, drawn: Drawn) -> Rounding {
        Rounding {
            within,
            drawn,
            ahead: Ahead::default(),
            last: None,
            first: None,
            line: None,
        }
    }

    /// `content` is about to be read, in the parts that `edits` has it in.
    pub(super) fn begins(&mut self, content: &[u8], edits: &Edits) {
        self.ahead = Ahead::of(content, edits);
        self.forget();
    }

    /// What comes next may follow something else than what was before it.
    pub(super) fn forget(&mut self) {
        (self.last, self.first, self.line) = (None, None, None);
    }

    /// What stands for `operation`, which is about to run in `state`; `None` where that is
    /// what it is, as it always is of one that `is_kept`.
    pub(super) fn rounded(
        &mut self,
        operation: &Operation<'_>,
        state: &GraphicsState,
        codes: Option<&dyn Codes>,
        is_kept: bool,
    ) -> Option<Rounded> {
        let scale = self.drawn.scale.through(&state.ctm);
        let is_kept = is_kept || !scale.is_known();
        match operation.operator {
            b"m" | b"l" | b"c" | b"v" | b"y" | b"re" => {
                let space = self.space(operation.span.end, state, scale);
                self.path(operation, space.filter(|_| !is_kept).as_ref())
            }
            b"h" => {
                self.last = self.first;
                None
            }
            // What is known of a point is known in the space it was in.
            b"cm" | b"Q" => {
                (self.last, self.first) = (None, None);
                None
            }
            _ if !self.ahead.has_text_in_place => None,
            b"BT" => {
                self.line = Some(Line::off((0.0, 0.0)));
                None
            }
            b"Td" | b"TD" => self.moves(operation, state.text.leading, scale, is_kept),
            b"Tm" => self.is_set(operation, scale, is_kept),
            b"T*" | b"'" | b"\"" => {
                // It goes by the leading, from where the line before it is written.
                let goes = matches!(
                    (operation.operator, operation.operands),
                    (b"T*", _)
                        | (b"'", [Token::String(_)])
                        | (
                            b"\"",
                            [Token::Number(_), Token::Number(_), Token::String(_)]
                        )
                );
                let line = self.line.filter(|_| goes);
                self.line = line.map(|line| Line::off(line.off));
                None
            }
            b"TJ" if !is_kept => self.adjusts(operation, state, codes?, scale),
            _ => None,
        }
    }

    /// The space that a point of the path is in which has an operator that ends at `end`;
    /// `None` where its points stay as they are.
    fn space(&self, end: usize, state: &GraphicsState, scale: Scale) -> Option<Space> {
        if !self.ahead.has_paths_in_place || holds(&self.ahead.parted, end) {
            return None;
        }
        if !holds(&self.ahead.stroked, end) {
            return Some(Space { scale, pen: 0.0 });
        }
        if self.drawn.is_dashed || !state.dashes.is_empty() {
            return None;
        }
        let pen = state.line_width.abs().max(self.drawn.pen);
        Some(Space {
            scale,
            pen: pen * length((scale.across, scale.up)),
        })
    }

    /// What constructs a path (8.5.2.1), its points in `space`; where there is none they
    /// stay.
    fn path(&mut self, operation: &Operation<'_>, space: Option<&Space>) -> Option<Rounded> {
        let operands = operation.operands;
        if operation.operator == b"re" {
            (self.last, self.first) = (None, None);
            let [x, y, width, height] = numbers(operands)?;
            let mut is = [x, y, width, height];
            if let Some(Space { scale, .. }) = space {
                let (left, across) = self.side(x, width, scale.across);
                let (low, up) = self.side(y, height, scale.up);
                is = [left, low, across, up];
            }
            let corner = Placed {
                was: (x, y),
                is: (is[0], is[1]),
            };
            (self.last, self.first) = (Some(corner), Some(corner));
            return (is != [x, y, width, height]).then(|| (tokens(&is), None));
        }
        if operation.operator == b"m" {
            (self.last, self.first) = (None, None);
        }
        let mut is = Vec::with_capacity(operands.len());
        let mut was = Vec::with_capacity(operands.len());
        for [x, y] in operands.chunks_exact(2).filter_map(numbers) {
            let point = match space {
                Some(space) => self.place((x, y), space),
                None => Placed {
                    was: (x, y),
                    is: (x, y),
                },
            };
            was.extend([x, y]);
            is.extend([point.is.0, point.is.1]);
            self.last = Some(point);
        }
        if operation.operator == b"m" {
            self.first = self.last;
        }
        (is != was).then(|| (tokens(&is), None))
    }

    /// Where a point of the path that was at `was` is written.
    fn place(&self, was: Point, space: &Space) -> Placed {
        let ends = [self.last, self.first];
        if let Some(met) = ends.into_iter().flatten().find(|end| end.was == was) {
            return met;
        }
        // Half of the distance for each coordinate.
        let most = self.within / 2.0;
        let near = (
            nearest(was.0, space.scale.across, most),
            nearest(was.1, space.scale.up, most),
        );
        let is_well = |is: &Point| {
            let point = Placed { was, is: *is };
            let is_apart = self.last.is_none_or(|last| last.is != *is);
            let mut sides = ends.iter().flatten();
            is_apart
                && self.off(&point, space) <= self.within
                && sides.all(|end| self.turns(end, &point, space))
        };
        if is_well(&near) {
            return Placed { was, is: near };
        }
        let from = self.between(was);
        let finer = |point: Point| by_decimals(point.0).zip(by_decimals(point.1));
        let mut finer = finer(was).zip(finer(from));
        let is = finer.find_map(|(near, beside)| [near, beside].into_iter().find(is_well));
        Placed {
            was,
            is: is.unwrap_or(from),
        }
    }

    /// Where a point that was at `was` is as far off as the two are that it is between, by
    /// how near it is to each: neither side of it is turned by more than the one from the
    /// one of them to the other.
    fn between(&self, was: Point) -> Point {
        let (Some(last), Some(first)) = (self.last, self.first) else {
            return was;
        };
        let to_first = length(less(was, first.was));
        let around = to_first + length(less(was, last.was));
        let part = if around > 0.0 { to_first / around } else { 1.0 };
        let (one, other) = (less(first.is, first.was), less(last.is, last.was));
        (
            was.0 + one.0 + (other.0 - one.0) * part,
            was.1 + one.1 + (other.1 - one.1) * part,
        )
    }

    /// How far on the page `point` is from where it was.
    fn off(&self, point: &Placed, space: &Space) -> f64 {
        space.scale.distance(less(point.is, point.was))
    }

    /// Whether the corners of the pen are within the distance at both ends of the side from
    /// `one` to `other`.
    fn turns(&self, one: &Placed, other: &Placed, space: &Space) -> bool {
        if space.pen == 0.0 {
            return true;
        }
        let side = less(other.was, one.was);
        let goes = less(less(other.is, one.is), side);
        // The sine of the angle that the side turns by, at the most. The corners furthest
        // from its end are those of a cap that projects (8.4.3.3), half the width of the
        // pen times the root of two away: they go by no more than the width times the
        // sine, or times that root where it may turn to any side.
        let part = length(goes) / length(side);
        let part = if part > 1.0 { SQRT_2 * part } else { part };
        let off = self.off(one, space).max(self.off(other, space));
        off + space.pen * part <= self.within
    }

    /// Where a side of a rectangle that was at `from` and `by` long begins and how long it
    /// is, an axis one of which is `scale` long.
    fn side(&self, from: f64, by: f64, scale: f64) -> (f64, f64) {
        let most = self.within / 2.0;
        let begun = nearest(from, scale, most);
        let ends = from + by;
        let goes = |length: f64| length.partial_cmp(&0.0);
        let is_well =
            |ended: &f64| goes(ended - begun) == goes(by) && (ended - ends).abs() * scale <= most;
        // It ends where a point of any path is written that is there, unless that leaves
        // nothing of it.
        let near = Some(nearest(ends, scale, most)).filter(is_well);
        let ended = near.or_else(|| by_decimals(ends).find(is_well));
        let length = ended.and_then(|ended| {
            // All the decimals that the two have, which is no more than are written.
            let is_all = |length: &f64| (length - (ended - begun)).abs() < LAST / 2.0;
            by_decimals(ended - begun).find(is_all)
        });
        let length = length.filter(|length| is_well(&(begun + length)));
        length.map_or((from, by), |length| (begun, length))
    }

    /// `Tm`, which sets where a line of text begins (9.4.2), in a space `scale` long.
    fn is_set(
        &mut self,
        operation: &Operation<'_>,
        scale: Scale,
        is_kept: bool,
    ) -> Option<Rounded> {
        let line = self.line.take();
        let [a, b, c, d, e, f] = numbers(operation.operands)?;
        if is_kept {
            self.line = Some(Line::off((0.0, 0.0)));
            return None;
        }
        // A line that is as the one before it but for its place is moved there.
        let from = &operation.line_matrix;
        let is_alike = (from.a, from.b, from.c, from.d) == (a, b, c, d);
        let moved = line.filter(|_| is_alike).and_then(|line| {
            let by = (e - from.e - line.off.0, f - from.f - line.off.1);
            self.near(from, by, scale)
        });
        let most = self.within / 2.0;
        let is = (nearest(e, scale.across, most), nearest(f, scale.up, most));
        let stated = [a, b, c, d, is.0, is.1];
        let bytes = spelled(&stated, b"Tm").len();
        let moved = moved.filter(|(by, _)| spelled(&[by.0, by.1], b"Td").len() < bytes);
        if let Some((by, off)) = moved {
            self.line = Some(Line::off(off));
            return Some((tokens(&[by.0, by.1]), Some(b"Td")));
        }
        self.line = Some(Line::off(less(is, (e, f))));
        (is != (e, f)).then(|| (tokens(&stated), None))
    }

    /// What a line that is `line` is moved by to go nearly `by` in user space, and how far
    /// it is from there then.
    fn near(&self, line: &Matrix, by: Point, scale: Scale) -> Option<(Point, Point)> {
        let due = along(line, by)?;
        let unit = scale.through(line);
        let most = self.within / 2.0;
        let is = (
            nearest(due.0, unit.across, most),
            nearest(due.1, unit.up, most),
        );
        Some((is, beside(line, less(is, due))))
    }

    /// `Td` and `TD`, which move the line (9.4.2).
    fn moves(
        &mut self,
        operation: &Operation<'_>,
        leading: f64,
        scale: Scale,
        is_kept: bool,
    ) -> Option<Rounded> {
        let line = self.line.take();
        let [x, y] = numbers(operation.operands)?;
        let Line { off, .. } = line?;
        self.line = Some(Line::off(off));
        // What goes to the next line takes no numbers at all.
        if is_kept || (x, y) == (0.0, -leading) {
            return None;
        }
        let from = &operation.line_matrix;
        let stated = beside(from, (x, y));
        let ((across, up), _) = self.near(from, less(stated, off), scale)?;
        // `TD` sets the leading too.
        let is_free = operation.operator == b"Td";
        let up = if is_free { shorter(y, up) } else { y };
        let by = (shorter(x, across), up);
        // How far a number that stays leaves it as far off as it was.
        let gone = beside(from, less(by, (x, y)));
        let off = (off.0 + gone.0, off.1 + gone.1);
        let is_near = scale.distance(off) <= self.within;
        if by == (x, y) || !is_near {
            return None;
        }
        self.line = Some(Line::off(off));
        Some((tokens(&[by.0, by.1]), None))
    }

    /// What `TJ` shows (9.4.3).
    fn adjusts(
        &mut self,
        operation: &Operation<'_>,
        state: &GraphicsState,
        codes: &dyn Codes,
        scale: Scale,
    ) -> Option<Rounded> {
        let [Token::ArrayOpen, items @ .., Token::ArrayClose] = operation.operands else {
            return None;
        };
        let is_shown = |item: &Token| matches!(item, Token::String(_) | Token::Number(_));
        let line = self.line.as_mut()?;
        let text = &state.text;
        if !items.iter().all(is_shown) {
            return None;
        }
        let unit = scale.through(&operation.line_matrix);
        // How long on the page a thousandth of the size is along the line, and at the most
        // where the stream was begun in a stretch of its own.
        let one = |way: &Way| match way.is_vertical {
            true => unit.up,
            false => unit.across * way.stretch.abs().max(self.drawn.stretch),
        };
        let way = Way {
            is_vertical: codes.is_vertical(text.font.as_deref()?)?,
            stretch: text.horizontal_scale,
        };
        if line.way != way {
            // Nothing takes back along one what is owed along the other.
            line.lost += line.owed.abs() * one(&line.way);
            (line.way, line.owed) = (way, 0.0);
        }
        let by = text.size / 1000.0;
        let length = by.abs() * one(&way);
        if by == 0.0 || !length.is_finite() {
            return None;
        }
        let most = self.within - scale.distance(line.off) - line.lost;
        let mut is = operation.operands.to_vec();
        for item in &mut is {
            if let Token::Number(number) = item {
                let due = *number + line.owed / by;
                // One of nothing goes, and what it parts is one string.
                *number = match due.abs() * length <= most {
                    true => 0.0,
                    false => shorter(*number, nearest(due, length, most)),
                };
                line.owed = (due - *number) * by;
            }
        }
        (is != operation.operands).then_some((is, None))
    }
}

/// How far in user space `by` is in the space of the line that is `line`.
fn beside(line: &Matrix, by: Point) -> Point {
    (by.0 * line.a + by.1 * line.c, by.0 * line.b + by.1 * line.d)
}
