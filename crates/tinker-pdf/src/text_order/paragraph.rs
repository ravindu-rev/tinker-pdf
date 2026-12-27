//! A right-to-left paragraph read across its lines (ruling 14;
//! `docs/design/rtl-read-back.md`, "A right-to-left paragraph read across its
//! lines").
//!
//! UAX #9 resolves a paragraph and then breaks it into lines, so a line's
//! first number, its marks and its brackets take their levels from the lines
//! round it: `25٪` opening the second line of an Arabic paragraph is drawn
//! with its sign left of its digits, since W2 reads the digits after the line
//! above as `AN`, and read alone it comes back as `٪25`. [`Paragraphs::of`]
//! finds, from where the lines of a block lie, which of them a page sets as
//! one paragraph; [`Round`] holds the paragraph's text either side of a line,
//! and [`Round::order`] the order the line is read in with it.
//!
//! # What is one paragraph
//!
//! A line continues the one above it where the page shows every one of these:
//!
//! - **One block, one column.** The line above is the nearest line of the
//!   block, above it, whose ink lies over at least half of the narrower of
//!   the two, and is the one line of its row that does: two columns drawn row
//!   by row are two chains of lines, and a row of cells is none. The lines so
//!   chained are the column, and its edges the furthest their ink reaches.
//! - **One table cell**, or none, where the page's structure tree says which
//!   each line is in.
//! - **One direction**, each line's as it is read alone, or as its page
//!   declares it. A line holding no letter of the direction it is read in,
//!   whose page does not declare it, is in no paragraph: a number has no
//!   direction, and `שלום,` is read left to right for its comma alone
//!   (ruling 14's comma tie-break), as the cells of a column of such words
//!   are.
//! - **One size and one step**: sizes within a tenth, baselines parallel, and
//!   each step down within a tenth of the paragraph's first.
//! - **The line above ended for want of room**: what is left of the column
//!   past its end is less than the first word of the line below and a word
//!   space. A heading, a paragraph's last line and a list's short item end
//!   shorter.
//! - **The line is not indented**: it starts within an em of the column's
//!   edge.
//!
//! # What it changes
//!
//! A line that its paragraph draws as it stands from the order it reads in
//! alone keeps that order. One the paragraph would draw otherwise is read again
//! in it ([`order_in_paragraph`]), and that reading is taken where the page
//! bears the paragraph out, since the lines of a list can lie as a paragraph's
//! do:
//!
//! - where no text draws the line as a paragraph of its own, always: only its
//!   paragraph does;
//! - where it mends a sign that follows a number, `٪25` read `25٪`: UAX #14
//!   has the percent signs and their like (`PO`) follow one, so a reading that
//!   sets one at a number's end is the likelier text;
//! - in a paragraph of three lines or more, wherever it breaks no such sign
//!   off: `5%` drawn so, after a break no soft wrap made, is `5%` typed in a
//!   paragraph of its own, not `%5`. The longer of two lines is its column's
//!   edge whatever ended it, so two show a paragraph no better than a list.

use tinker_pdf_content::{TextChar, TextLine, WritingMode};
use tinker_pdf_shape::bidi::{draws, logical_order, order_in_paragraph, BaseDirection, Context};
use tinker_pdf_shape::unicode::{bidi_class, bracket, BidiClass};
use tinker_pdf_unicode::unicode::{line_break_class, Class};

use super::{extent, found_baseline, is_mark, may_share, Cell, INSERTED_SPACE_GAP};

/// How many characters of its paragraph a line is read with, at either end:
/// two or three lines of a book's column, past which the text says nothing of
/// the line but where a bracket pair opened. The work of reading a paragraph
/// is linear in it, whatever its length.
const CONTEXT: usize = 256;

/// How many lines above one are looked through for the line it continues: the
/// rows of a table as many columns wide, past which it starts a paragraph.
const LOOK_BACK: usize = 32;

/// How much of a line's size a line above it stands higher by to be above it
/// and not beside it, in its row: half, the give a line's own baseline has.
const ROW: f64 = 0.5;

/// The word space a line that ended for want of room had no room for beside
/// the next line's first word, in ems: a text face's, a quarter.
const WORD_SPACE: f64 = 0.25;

/// How far two sizes, and two steps, may differ and be one: a tenth.
const GIVE: f64 = 0.1;

/// Where one line's ink lies, along its baseline and across it, and which way
/// it reads.
#[derive(Clone, Copy, Debug)]
struct Lie {
    /// The unit vector along its baseline.
    axis: (f64, f64),
    /// Where its ink starts and ends along [`Lie::axis`].
    ink: (f64, f64),
    /// Where its baseline stands across it, higher up the page the greater.
    height: f64,
    /// Its size ([`TextLine::size`]).
    size: f64,
    /// The width of the first word from the end it is read from.
    first_word: f64,
    /// The paragraph direction it is read in.
    direction: BaseDirection,
}

impl Lie {
    /// Where `line` lies, read in `direction`; `None` for a vertical line and
    /// for one that draws nothing or has no baseline, which stand in no
    /// paragraph.
    fn of(line: &TextLine, direction: BaseDirection) -> Option<Lie> {
        if line.wmode == WritingMode::Vertical {
            return None;
        }
        let axis = found_baseline(&line.chars)?;
        let inked = |c: &&TextChar| !c.text.trim().is_empty() && !is_mark(&c.text);
        let mut boxes: Vec<(f64, f64)> = Vec::with_capacity(line.chars.len());
        let mut ink = (f64::INFINITY, f64::NEG_INFINITY);
        for c in line.chars.iter().filter(inked) {
            let (lo, hi) = extent(c, axis);
            ink = (ink.0.min(lo), ink.1.max(hi));
            boxes.push((lo, hi));
        }
        if !(ink.0.is_finite() && ink.1.is_finite()) {
            return None;
        }
        // The baseline of the line's own size, so a raised mark or a note's
        // number at its start does not stand for it.
        let on = line
            .chars
            .iter()
            .filter(inked)
            .find(|c| c.size >= line.size * (1.0 - GIVE))?;
        Some(Lie {
            axis,
            ink,
            height: on.origin.1 * axis.0 - on.origin.0 * axis.1,
            size: line.size,
            first_word: first_word(boxes, direction, line.size),
            direction,
        })
    }

    /// Whether this line's ink lies over at least half of the narrower of the
    /// two lines'.
    fn over(&self, other: &Lie) -> bool {
        let shared = self.ink.1.min(other.ink.1) - self.ink.0.max(other.ink.0);
        let narrower = (self.ink.1 - self.ink.0).min(other.ink.1 - other.ink.0);
        shared >= narrower * 0.5
    }

    /// Whether the two run along parallel baselines, the same way.
    fn along(&self, other: &Lie) -> bool {
        self.axis.0 * other.axis.0 + self.axis.1 * other.axis.1 >= 0.999
    }

    /// Whether the two are of one size, to a tenth.
    fn sized_as(&self, other: &Lie) -> bool {
        (self.size - other.size).abs() <= GIVE * self.size.max(other.size)
    }
}

/// The width of the first word of a line whose ink is `boxes`, read in
/// `direction` at `size`: the ink from the end the line is read from to the
/// first gap a word space leaves ([`INSERTED_SPACE_GAP`]), which a drawn
/// space leaves as one the producer moved the pen over does.
fn first_word(mut boxes: Vec<(f64, f64)>, direction: BaseDirection, size: f64) -> f64 {
    if direction == BaseDirection::RightToLeft {
        // Read from the right: the line turned over, so that it is read from
        // the left as the other is.
        for ink in &mut boxes {
            *ink = (-ink.1, -ink.0);
        }
    }
    crate::sort::by(&mut boxes, |a, b| a.0.total_cmp(&b.0));
    let mut word: Option<(f64, f64)> = None;
    for (lo, hi) in boxes {
        match &mut word {
            None => word = Some((lo, hi)),
            Some((_, end)) if lo - *end > INSERTED_SPACE_GAP * size => break,
            Some((_, end)) => *end = end.max(hi),
        }
    }
    word.map_or(0.0, |(start, end)| end - start)
}

/// The lines of a block a page sets as one paragraph.
#[derive(Clone, Debug, Default)]
pub(super) struct Paragraphs {
    /// Each paragraph of two lines or more, its lines' places in the block
    /// from the first to the last.
    found: Vec<Vec<usize>>,
}

impl Paragraphs {
    /// The paragraphs of a block's `lines`, each read in the direction at its
    /// place in `directions`, or in no paragraph where that is `None`, and in
    /// the table cell at its place in `cells`, where the page says so.
    ///
    /// Sorting aside, linear in the lines: each looks through at most
    /// [`LOOK_BACK`] above it, and a column's edges are read once for all of
    /// its lines.
    pub(super) fn of(
        lines: &[TextLine],
        directions: &[Option<BaseDirection>],
        cells: &[Option<Cell>],
    ) -> Paragraphs {
        let lies: Vec<Option<Lie>> = lines
            .iter()
            .zip(directions)
            .map(|(line, direction)| Lie::of(line, (*direction)?))
            .collect();
        let mut found = Vec::new();
        for column in columns(&lies) {
            let edges = column
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |edges, (_, lie)| {
                    (edges.0.min(lie.ink.0), edges.1.max(lie.ink.1))
                });
            let mut paragraph: Vec<usize> = Vec::new();
            let mut last: Option<&Lie> = None;
            // The first step between two lines of the paragraph, and the cell
            // it is in, once a line of it says which.
            let mut step: Option<f64> = None;
            let mut cell: Option<Cell> = None;
            for (at, lie) in &column {
                let down = last.map(|above| above.height - lie.height);
                let own = cells.get(*at).copied().flatten();
                let goes_on = last.is_some_and(|above| continues(above, lie, edges))
                    && may_share(cell, own)
                    && match (step, down) {
                        (Some(step), Some(down)) => (down - step).abs() <= GIVE * step,
                        _ => true,
                    };
                if goes_on {
                    step = step.or(down);
                    cell = cell.or(own);
                } else {
                    found.push(std::mem::take(&mut paragraph));
                    step = None;
                    cell = own;
                }
                paragraph.push(*at);
                last = Some(lie);
            }
            found.push(paragraph);
        }
        found.retain(|paragraph| paragraph.len() > 1);
        Paragraphs { found }
    }

    /// The paragraphs, each its lines' places in the block, first to last.
    pub(super) fn iter(&self) -> impl Iterator<Item = &[usize]> {
        self.found.iter().map(Vec::as_slice)
    }
}

/// The block's lines chained one under another: each line after the nearest
/// above it that lies over it, where that one is the only line of its row that
/// does and this the only line of its own under it, and the two are of one
/// size on parallel baselines.
fn columns(lies: &[Option<Lie>]) -> Vec<Vec<(usize, Lie)>> {
    let mut order: Vec<(usize, Lie)> = lies
        .iter()
        .enumerate()
        .filter_map(|(at, lie)| lie.map(|lie| (at, lie)))
        .collect();
    // Down the page, a row's lines in the order the page drew them.
    crate::sort::by(&mut order, |(_, a), (_, b)| b.height.total_cmp(&a.height));
    let mut above: Vec<Option<usize>> = Vec::with_capacity(order.len());
    let mut under: Vec<usize> = vec![0; order.len()];
    for (place, (_, lie)) in order.iter().enumerate() {
        // The nearest line above it that lies over it, and any other of that
        // line's row that does.
        let mut nearest: Option<(usize, &Lie)> = None;
        let mut alone = true;
        for (at, (_, other)) in order.iter().enumerate().take(place).rev().take(LOOK_BACK) {
            if let Some((_, found)) = nearest {
                if other.height - found.height > ROW * found.size {
                    break;
                }
            }
            let higher = other.height - lie.height > ROW * lie.size;
            if higher && lie.over(other) {
                alone &= nearest.is_none();
                nearest.get_or_insert((at, other));
            }
        }
        let found = nearest
            .filter(|(_, found)| alone && found.along(lie) && found.sized_as(lie))
            .map(|(at, _)| at);
        if let Some(count) = found.and_then(|at| under.get_mut(at)) {
            *count += 1;
        }
        above.push(found);
    }
    let mut columns: Vec<Vec<(usize, Lie)>> = Vec::new();
    // The column each line of `order` is in.
    let mut of: Vec<usize> = Vec::with_capacity(order.len());
    for ((at, lie), above) in order.iter().zip(&above) {
        let column = above
            .filter(|above| under.get(*above) == Some(&1))
            .and_then(|above| of.get(above).copied());
        match column.and_then(|column| columns.get_mut(column)) {
            Some(lines) => lines.push((*at, *lie)),
            None => columns.push(vec![(*at, *lie)]),
        }
        of.push(column.unwrap_or(columns.len() - 1));
    }
    columns
}

/// Whether `below`, the line under `above` in a column of `edges`, goes on
/// with its paragraph: read the same way, not indented, and set there because
/// its first word had no room on the line above.
fn continues(above: &Lie, below: &Lie, edges: (f64, f64)) -> bool {
    let (room, indent) = match below.direction {
        BaseDirection::RightToLeft => (above.ink.0 - edges.0, edges.1 - below.ink.1),
        _ => (edges.1 - above.ink.1, below.ink.0 - edges.0),
    };
    above.direction == below.direction
        && room < below.first_word + WORD_SPACE * below.size
        && indent <= below.size
}

/// The text a line of a paragraph is read with: what the paragraph holds
/// before it and after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Round {
    before: String,
    after: String,
}

impl Round {
    /// The text round a line that reads as `own` by itself: the last of
    /// `before`, the paragraph's text so far as it was read ([`add_line`]),
    /// and the first of `after`, what each following line says ([`said`]) as
    /// it reads alone.
    ///
    /// W1 to W7, N1 and N2 look back to the nearest strong character and on
    /// to the next, so that much is taken either side; and N0 pairs brackets
    /// over the whole paragraph and gives a pair the direction of what stands
    /// before it, so where the line holds a bracket, or the text up to the
    /// letter either side does, [`CONTEXT`] characters are.
    pub(crate) fn of<'a>(before: &str, own: &str, after: impl Iterator<Item = &'a str>) -> Round {
        let is_bracket = |c: char| bracket(c).is_some();
        let paired = own.chars().any(is_bracket);
        let mut round = Round::default();
        let mut taken = 0usize;
        let mut bracketed = paired;
        // Whether a letter ends what is taken, and no bracket stands between
        // the line and it. A line that says nothing is looked past, no more of
        // them than characters are taken.
        let mut closed = false;
        for text in after.take(CONTEXT) {
            if taken >= CONTEXT || closed {
                break;
            }
            let last = if round.after.is_empty() {
                own
            } else {
                &round.after
            };
            let space = parted(last, text);
            round.after.push_str(space);
            taken += space.len();
            for c in text.chars() {
                if taken >= CONTEXT || closed {
                    break;
                }
                round.after.push(c);
                taken += 1;
                bracketed |= is_bracket(c);
                closed = is_strong(c) && !bracketed;
            }
        }
        let from_letter = before
            .char_indices()
            .rfind(|(_, c)| is_strong(*c))
            .and_then(|(at, _)| before.get(at..))
            .filter(|text| !paired && !text.chars().any(is_bracket));
        let before = from_letter.unwrap_or(before);
        if !before.is_empty() {
            round.before.push_str(before);
            round.before.push_str(parted(before, own));
        }
        round
    }

    /// The order a line drawn as `visual` is read in with this round it, one
    /// line of a paragraph of `lines`, where that is not `alone`, the order it
    /// reads in by itself ([the module](self), "What it changes").
    pub(crate) fn order(
        &self,
        visual: &[&str],
        alone: &[usize],
        direction: BaseDirection,
        lines: usize,
    ) -> Option<Vec<usize>> {
        let context = Context {
            before: &self.before,
            after: &self.after,
        };
        let order = order_in_paragraph(visual, alone, direction, context)?;
        let (theirs, mine) = (
            signs_before_numbers(visual, &order),
            signs_before_numbers(visual, alone),
        );
        let taken = theirs < mine
            || (theirs == mine && lines > 2)
            || !draws(visual, alone, direction, Context::default());
        taken.then_some(order)
    }

    /// The order a line drawn as `visual`, which reads in `order` with this round it, is
    /// likelier to read in: one it is drawn the same in there, or is not in `order` either,
    /// and in which fewer of its marks are parted from their words ([`adrift`]).
    ///
    /// In `שלום another,` the comma is drawn after the word where the next line goes on in
    /// Latin, and there it would be in `שלום ,another` as well. Those that open something
    /// may be of other words than those that end it.
    pub(crate) fn likelier(
        &self,
        visual: &[&str],
        order: &[usize],
        direction: BaseDirection,
    ) -> Option<Vec<usize>> {
        let parted = adrift(visual, order);
        if parted.is_empty() {
            return None;
        }
        // A soft hyphen that is drawn is a hyphen (UAX #14, 5.4), and stands where one does.
        let drawn = visual.iter().map(|unit| match *unit {
            "\u{AD}" => "-",
            unit => unit,
        });
        let visual = &drawn.collect::<Vec<&str>>()[..];
        // Taken for a letter of the words that go the other way.
        let letter = match direction {
            BaseDirection::RightToLeft => "a",
            _ => "\u{5D0}",
        };
        let context = Context {
            before: &self.before,
            after: &self.after,
        };
        let opens = |at: usize| {
            let unit = visual.get(at).copied().unwrap_or_default();
            line_break(unit) == Some(Class::OP)
        };
        let is_drawn = |order: &[usize]| draws(visual, order, direction, context);
        let is_known = is_drawn(order);
        let mut best: Option<(usize, Vec<usize>)> = None;
        for (openers, others) in [(true, true), (true, false), (false, true)] {
            let mut taken = visual.to_vec();
            for at in &parted {
                let is_letter = if opens(*at) { openers } else { others };
                if let Some(own) = taken.get_mut(*at).filter(|_| is_letter) {
                    *own = letter;
                }
            }
            let alone = logical_order(&taken, direction);
            let again = order_in_paragraph(&taken, &alone, direction, context).unwrap_or(alone);
            let (left, least) = (adrift(visual, &again).len(), best.as_ref());
            let is_fewer = left < least.map_or(parted.len(), |(least, _)| *least);
            if is_fewer && (!is_known || is_drawn(&again)) {
                best = Some((left, again));
            }
        }
        best.map(|(_, order)| order)
    }
}

/// What a line that reads as `text` says to the lines before it: its first
/// [`CONTEXT`] characters that say anything ([`speaks`]).
pub(crate) fn said(text: &str) -> String {
    text.chars().filter(|c| speaks(*c)).take(CONTEXT).collect()
}

/// Adds `line`, a paragraph's next line as it was read, to `so_far`, the
/// text of the lines before it that the lines after it are read with: the last
/// [`CONTEXT`] characters, and where they hold no letter that says which way
/// they read, the last one before them that does.
pub(crate) fn add_line(so_far: &mut String, line: &str) {
    let parted = if so_far.is_empty() {
        ""
    } else {
        parted(so_far, line)
    };
    so_far.push_str(parted);
    so_far.extend(line.chars().filter(|c| speaks(*c)));
    let count = so_far.chars().count();
    if count <= CONTEXT {
        return;
    }
    let cut = so_far
        .char_indices()
        .nth(count - CONTEXT)
        .map_or(0, |(at, _)| at);
    let (gone, kept) = so_far.split_at(cut);
    let strong = if kept.chars().any(is_strong) {
        None
    } else {
        gone.chars().rev().find(|c| is_strong(*c))
    };
    *so_far = strong.into_iter().chain(kept.chars()).collect();
}

/// The space a line break stands for between `line` and `next` where neither
/// holds one: a line wrapped at a space draws none at its end, or draws it.
fn parted(line: &str, next: &str) -> &'static str {
    let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
    if blank(line.chars().next_back()) || blank(next.chars().next()) {
        ""
    } else {
        " "
    }
}

/// Whether `c` says anything to a line beside it: not a character rule X9
/// removes, an isolate's bounds or a paragraph separator, each of whose reach
/// ends with a line read by itself.
fn speaks(c: char) -> bool {
    let class = bidi_class(c);
    !(class.is_removed_by_x9()
        || class.is_isolate_initiator()
        || matches!(class, BidiClass::PDI | BidiClass::B))
}

/// Whether `c` is a strong character.
fn is_strong(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::L | BidiClass::R | BidiClass::AL)
}

/// Whether `text` holds a letter that reads in `direction`.
pub(crate) fn holds_letter_of(text: &str, direction: BaseDirection) -> bool {
    text.chars().any(|c| match bidi_class(c) {
        BidiClass::L => direction == BaseDirection::LeftToRight,
        BidiClass::R | BidiClass::AL => direction == BaseDirection::RightToLeft,
        _ => false,
    })
}

/// The line breaking class (UAX #14) of what `unit` begins with.
fn line_break(unit: &str) -> Option<Class> {
    unit.chars().next().map(line_break_class)
}

/// Which units of `visual`, read in `order`, are marks that stand apart from what they are
/// of, white space, an end of the line or one another between, where UAX #14 has no line
/// parted: a closing bracket, a comma, a full stop and their like from what is before them
/// (LB13, LB15d), an opening bracket from what is after it (LB14), and the hyphen of a word
/// from its letters (LB21).
fn adrift(visual: &[&str], order: &[usize]) -> Vec<usize> {
    let read = order.iter().filter_map(|at| Some((*at, *visual.get(*at)?)));
    let read: Vec<(usize, &str)> = read.collect();
    // The class of the unit at a place of what is read; `None` for white space, and for none.
    let class = |place: Option<usize>| {
        let (_, unit) = read.get(place?)?;
        line_break(unit).filter(|_| !unit.trim().is_empty())
    };
    let is_hyphen = |place: usize| {
        let unit = read.get(place).map(|(_, unit)| *unit);
        matches!(unit, Some("-" | "\u{2010}" | "\u{AD}"))
    };
    let parted = (0..read.len()).filter(|place| {
        let (before, after) = (class(place.checked_sub(1)), class(Some(place + 1)));
        match class(Some(*place)) {
            Some(Class::CL | Class::CP) => before.is_none(),
            Some(Class::EX | Class::IS) => matches!(before, None | Some(Class::OP)),
            Some(Class::OP) => matches!(after, None | Some(Class::EX | Class::IS)),
            _ if !is_hyphen(*place) => false,
            _ => before.is_none() && matches!(after, Some(Class::AL | Class::HL)),
        }
    });
    let parted = parted.filter_map(|place| Some(read.get(place)?.0));
    parted.collect()
}

/// How many signs that follow a number — UAX #14's postfix numeric class,
/// `PO`, of the terminators W5 joins to one, the percent and per mille signs
/// and the degree sign among them — the units of `visual` read in `order` set
/// against the front of a number and not against the end of one.
fn signs_before_numbers(visual: &[&str], order: &[usize]) -> usize {
    let number =
        |c: Option<char>| c.is_some_and(|c| matches!(bidi_class(c), BidiClass::EN | BidiClass::AN));
    let read: Vec<char> = order
        .iter()
        .filter_map(|at| visual.get(*at))
        .flat_map(|unit| unit.chars())
        .collect();
    read.iter()
        .enumerate()
        .filter(|(at, c)| {
            bidi_class(**c) == BidiClass::ET
                && line_break_class(**c) == Class::PO
                && number(read.get(at + 1).copied())
                && !number(at.checked_sub(1).and_then(|at| read.get(at)).copied())
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::super::{into_logical_order_noting, Cell, Declared, Readings};
    use super::{
        add_line, adrift, said, signs_before_numbers, Paragraphs, Round, CONTEXT, LOOK_BACK,
    };
    use tinker_pdf_content::{Quad, TextBlock, TextChar, TextLine, TextPage, WritingMode};
    use tinker_pdf_shape::bidi::{BaseDirection, Paragraph};
    use tinker_pdf_shape::unicode::bidi_class;
    use tinker_pdf_unicode::uax14::{opportunities, Tailoring};
    use BaseDirection::{LeftToRight, RightToLeft};

    /// **A mark that stands apart from its word is told**: what UAX #14 keeps with what is
    /// before it at a line's beginning or after a space, and an opening bracket before one
    /// or at the end; a number's sign and a dash do not.
    #[test]
    fn a_mark_apart_from_its_word() {
        let cases: [(&str, &[usize]); 11] = [
            ("one, two (three).", &[]),
            ("one ,two", &[4]),
            (".one two", &[0]),
            ("one) two( three", &[8]),
            ("one two(", &[7]),
            ("(,one)", &[0, 1]),
            ("one ), two", &[4]),
            ("-one two", &[0]),
            ("-5 one", &[]),
            ("one -two", &[4]),
            ("- one", &[]),
        ];
        for (text, apart) in cases {
            let units: Vec<String> = text.chars().map(String::from).collect();
            let units: Vec<&str> = units.iter().map(|unit| &**unit).collect();
            let order: Vec<usize> = (0..units.len()).collect();
            assert_eq!(adrift(&units, &order), apart, "{text}");
        }
    }

    /// A line drawing `units`, each a character and where it starts, `advance`
    /// wide, on a baseline at `y`.
    fn drawn(units: &[(&str, f64)], y: f64, advance: f64, size: f64) -> TextLine {
        let boxed = |left: f64, right: f64| Quad {
            ll: (left, y - 0.2 * size),
            lr: (right, y - 0.2 * size),
            ul: (left, y + 0.8 * size),
            ur: (right, y + 0.8 * size),
        };
        let chars: Vec<TextChar> = units
            .iter()
            .map(|(text, x)| TextChar {
                text: (*text).to_owned(),
                quad: boxed(*x, x + advance),
                size,
                origin: (*x, y),
                mcid: None,
                stream: 0,
                font: None,
                stated: None,
                artifact: false,
                glyph: None,
                inserted: false,
                show: None,
                flags: Default::default(),
                lang: None,
            })
            .collect();
        let lo = units.iter().map(|(_, x)| *x).fold(f64::INFINITY, f64::min);
        let hi = units
            .iter()
            .map(|(_, x)| *x)
            .fold(f64::NEG_INFINITY, f64::max);
        TextLine {
            text: chars.iter().map(|c| c.text.as_str()).collect(),
            chars,
            quad: boxed(lo, hi + advance),
            wmode: WritingMode::Horizontal,
            rtl: false,
            size,
        }
    }

    /// A line of words, each so many letters 5 wide with 2.5 between it and
    /// the next, from `start` in the way `direction` reads: a Hebrew line
    /// leftwards of it and a Latin one rightwards.
    fn row(direction: BaseDirection, start: f64, y: f64, size: f64, words: &[usize]) -> TextLine {
        let mut units = Vec::new();
        let mut pen = start;
        for letters in words {
            for _ in 0..*letters {
                units.push(match direction {
                    RightToLeft => ("\u{5D0}", pen - 5.0),
                    _ => ("a", pen),
                });
                pen += if direction == RightToLeft { -5.0 } else { 5.0 };
            }
            pen += if direction == RightToLeft { -2.5 } else { 2.5 };
        }
        drawn(&units, y, 5.0, size)
    }

    /// The paragraphs of `lines`, every one read in `direction`.
    fn found(lines: &[TextLine], direction: BaseDirection) -> Vec<Vec<usize>> {
        let directions = vec![Some(direction); lines.len()];
        Paragraphs::of(lines, &directions, &[])
            .iter()
            .map(<[usize]>::to_vec)
            .collect()
    }

    /// `lines` turned a half turn about the page's corner.
    fn turned(lines: &[TextLine]) -> Vec<TextLine> {
        let point = |(x, y): (f64, f64)| (-x, -y);
        let quad = |q: Quad| Quad {
            ll: point(q.ll),
            lr: point(q.lr),
            ul: point(q.ul),
            ur: point(q.ur),
        };
        lines
            .iter()
            .map(|line| {
                let mut line = line.clone();
                line.quad = quad(line.quad);
                for c in &mut line.chars {
                    c.quad = quad(c.quad);
                    c.origin = point(c.origin);
                }
                line
            })
            .collect()
    }

    /// A line's start in from its column's edge, its distance down the page,
    /// its size and its words ([`row`]).
    type Row = (f64, f64, f64, &'static [usize]);

    /// What a set of lines is, the lines, and the paragraphs they are.
    type Set = (&'static str, &'static [Row], &'static [&'static [usize]]);

    /// The words of a line that fills its column, 95 wide.
    const FULL: &[usize] = &[6, 6, 6];

    /// **The lines a page sets as one paragraph, and no others**, in either
    /// direction, on the page and under a half turn. Lines 95 wide of words of
    /// thirty go on with one another where each ends within a word of the
    /// column's edge, justified or ragged, and the last ends where it will; and
    /// a paragraph ends at a heading, by its size and by the room after it; at
    /// a line that ends short of its column with a word's room to spare; at an
    /// indented line; at a wider step; and at a line read the other way or no
    /// way at all.
    #[test]
    fn the_lines_of_a_paragraph_are_found_and_no_others() {
        for direction in [RightToLeft, LeftToRight] {
            let edge = if direction == RightToLeft { 200.0 } else { 0.0 };
            let into = |by: f64| if direction == RightToLeft { -by } else { by };
            let cases: [Set; 11] = [
                (
                    "justified",
                    &[
                        (0.0, 0.0, 10.0, &[6, 6, 6]),
                        (0.0, 12.0, 10.0, &[7, 5, 6]),
                        (0.0, 24.0, 10.0, &[5, 7, 6]),
                        (0.0, 36.0, 10.0, &[2]),
                    ],
                    &[&[0, 1, 2, 3]],
                ),
                (
                    "ragged",
                    &[
                        (0.0, 0.0, 10.0, &[6, 6, 6]),
                        (0.0, 12.0, 10.0, &[7, 6]),
                        (0.0, 24.0, 10.0, &[8, 6, 4]),
                        (0.0, 36.0, 10.0, &[6, 9]),
                    ],
                    &[&[0, 1, 2, 3]],
                ),
                (
                    "a heading of the text's size, with room after it",
                    &[
                        (0.0, 0.0, 10.0, &[6]),
                        (0.0, 12.0, 10.0, FULL),
                        (0.0, 24.0, 10.0, FULL),
                    ],
                    &[&[1, 2]],
                ),
                (
                    "a heading as wide as the text and larger",
                    &[
                        (0.0, 0.0, 14.0, FULL),
                        (0.0, 12.0, 10.0, FULL),
                        (0.0, 24.0, 10.0, FULL),
                    ],
                    &[&[1, 2]],
                ),
                (
                    "a last line, and the next paragraph's indented first",
                    &[
                        (0.0, 0.0, 10.0, FULL),
                        (0.0, 12.0, 10.0, FULL),
                        (12.0, 24.0, 10.0, &[6, 6, 3]),
                        (0.0, 36.0, 10.0, FULL),
                    ],
                    &[&[0, 1], &[2, 3]],
                ),
                (
                    "a line half an em in",
                    &[(0.0, 0.0, 10.0, FULL), (5.0, 12.0, 10.0, &[6, 6, 5])],
                    &[&[0, 1]],
                ),
                (
                    "a paragraph that ends short, and the next",
                    &[
                        (0.0, 0.0, 10.0, FULL),
                        (0.0, 12.0, 10.0, &[6, 3]),
                        (0.0, 24.0, 10.0, FULL),
                    ],
                    &[&[0, 1]],
                ),
                (
                    "a wider step",
                    &[
                        (0.0, 0.0, 10.0, FULL),
                        (0.0, 12.0, 10.0, FULL),
                        (0.0, 27.0, 10.0, FULL),
                        (0.0, 42.0, 10.0, FULL),
                    ],
                    &[&[0, 1], &[2, 3]],
                ),
                (
                    "two columns drawn row by row",
                    &[
                        (0.0, 0.0, 10.0, FULL),
                        (110.0, 0.0, 10.0, FULL),
                        (0.0, 12.0, 10.0, FULL),
                        (110.0, 12.0, 10.0, FULL),
                        (0.0, 24.0, 10.0, FULL),
                        (110.0, 24.0, 10.0, FULL),
                    ],
                    &[&[0, 2, 4], &[1, 3, 5]],
                ),
                (
                    "a line across two columns above them",
                    &[
                        (0.0, 0.0, 10.0, &[6, 6, 6, 6, 6, 6, 6]),
                        (0.0, 12.0, 10.0, FULL),
                        (110.0, 12.0, 10.0, FULL),
                        (0.0, 24.0, 10.0, FULL),
                        (110.0, 24.0, 10.0, FULL),
                    ],
                    &[&[1, 3], &[2, 4]],
                ),
                (
                    "a row of cells above a line across them",
                    &[
                        (0.0, 0.0, 10.0, &[6, 3]),
                        (55.0, 0.0, 10.0, &[6, 1]),
                        (0.0, 12.0, 10.0, FULL),
                    ],
                    &[],
                ),
            ];
            for (what, rows, paragraphs) in cases {
                let lines: Vec<TextLine> = rows
                    .iter()
                    .map(|(start, down, size, words)| {
                        row(direction, edge + into(*start), 500.0 - down, *size, words)
                    })
                    .collect();
                let wanted: Vec<Vec<usize>> = paragraphs.iter().map(|p| p.to_vec()).collect();
                assert_eq!(found(&lines, direction), wanted, "{what}, {direction:?}");
                assert_eq!(
                    found(&turned(&lines), direction),
                    wanted,
                    "{what}, {direction:?}, under a half turn"
                );
            }
            // Read the other way, or with no direction, a line parts the ones
            // round it.
            let lines: Vec<TextLine> = (0..5)
                .map(|at| row(direction, edge, 500.0 - 12.0 * f64::from(at), 10.0, FULL))
                .collect();
            let other = match direction {
                RightToLeft => LeftToRight,
                _ => RightToLeft,
            };
            for middle in [Some(other), None] {
                let mut directions = vec![Some(direction); 5];
                directions[2] = middle;
                let paragraphs: Vec<Vec<usize>> = Paragraphs::of(&lines, &directions, &[])
                    .iter()
                    .map(<[usize]>::to_vec)
                    .collect();
                assert_eq!(paragraphs, [vec![0, 1], vec![3, 4]], "{middle:?}");
            }
        }
    }

    /// **A cell is no rest of the one above it**: four lines that would be one
    /// paragraph are two where their page puts the first two in one cell and
    /// the others in the next, or outside the table. A line whose cell the page
    /// does not say goes on with the one above it.
    #[test]
    fn a_paragraph_is_of_one_table_cell() {
        for direction in [RightToLeft, LeftToRight] {
            let lines: Vec<TextLine> = (0..4)
                .map(|at| row(direction, 0.0, 500.0 - 12.0 * f64::from(at), 10.0, FULL))
                .collect();
            let found = |cells: &[Option<Cell>]| -> Vec<Vec<usize>> {
                Paragraphs::of(&lines, &[Some(direction); 4], cells)
                    .iter()
                    .map(<[usize]>::to_vec)
                    .collect()
            };
            let (one, next) = (Some(Some(1)), Some(Some(2)));
            for whole in [
                vec![],
                vec![one; 4],
                vec![Some(None); 4],
                vec![one, None, one, one],
            ] {
                assert_eq!(found(&whole), [[0, 1, 2, 3]], "{whole:?}");
            }
            for parted in [
                [one, one, next, next],
                [one, one, Some(None), Some(None)],
                [Some(None), None, next, next],
            ] {
                let wanted: &[Vec<usize>] = &[vec![0, 1], vec![2, 3]];
                assert_eq!(found(&parted), wanted, "{parted:?}");
            }
        }
    }

    /// **A line looks through [`LOOK_BACK`] above it and no further**: a line
    /// as many cells below another as are looked through goes on with it, and
    /// one more and it does not, so a page of a hundred thousand lines costs
    /// its sort. And a line whose boxes are no numbers is in no paragraph.
    #[test]
    fn a_line_looks_a_bounded_way_up_and_no_further() {
        let under = |cells: usize| {
            let mut lines = vec![row(LeftToRight, 0.0, 512.0, 10.0, FULL)];
            // Beside the two, and between them in height.
            lines.extend((0..cells).map(|at| {
                row(
                    LeftToRight,
                    200.0 + 50.0 * at as f64,
                    506.0 + 0.01 * at as f64,
                    10.0,
                    &[2],
                )
            }));
            lines.push(row(LeftToRight, 0.0, 500.0, 10.0, FULL));
            lines
        };
        assert_eq!(
            found(&under(LOOK_BACK - 1), LeftToRight),
            [vec![0, LOOK_BACK]]
        );
        assert!(found(&under(LOOK_BACK), LeftToRight).is_empty());

        let mut lines = vec![
            row(LeftToRight, 0.0, 512.0, 10.0, FULL),
            row(LeftToRight, 0.0, 500.0, 10.0, FULL),
        ];
        for c in &mut lines[1].chars {
            c.origin.1 = f64::NAN;
        }
        assert!(found(&lines, LeftToRight).is_empty());
        assert!(found(&[], LeftToRight).is_empty());
    }

    /// **A line is read with as much of its paragraph as its rules look at.**
    /// Up to the letter either side, a space standing for the line break where
    /// neither line holds one; [`CONTEXT`] characters where the line or what
    /// is taken holds a bracket; and nothing of a formatting character, whose
    /// reach ends with a line read by itself.
    #[test]
    fn a_line_is_read_with_what_its_rules_look_at() {
        let round = |before: &str, own: &str, after: &[&str]| {
            let after: Vec<String> = after.iter().map(|text| said(text)).collect();
            let round = Round::of(before, own, after.iter().map(String::as_str));
            (round.before, round.after)
        };
        let two = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            round("ab 12 cd 34", "5% e.", &["6 fg h"]),
            two("d 34 ", " 6 f")
        );
        assert_eq!(round("ab ", "1", &[" ", "2", "c"]), two("b ", " 2 c"));
        assert_eq!(round("", "1", &[]), two("", ""));
        // A bracket on the line, and one before the letter either side.
        assert_eq!(round("a (b", "c) 1", &["2 d e"]), two("a (b ", " 2 d e"));
        assert_eq!(round("a (b) ", "1", &["c d"]), two("a (b) ", " c"));
        assert_eq!(round("a b ", "1", &["(c) d"]), two("b ", " (c) d"));
        assert_eq!(
            round("", "1", &["\u{202B}\u{5D0}\u{202C} b"]),
            two("", " \u{5D0}")
        );
        let long = "(".repeat(2 * CONTEXT);
        let (_, after) = round("", "1", &[&long]);
        assert_eq!(after.chars().count(), CONTEXT);
        // Lines that say nothing are looked past, and only so many of them.
        let silent = vec!["\u{AD}"; CONTEXT];
        let reaching = |silent: &[&str]| {
            let lines: Vec<&str> = silent.iter().copied().chain(["a"]).collect();
            round("", "1", &lines).1
        };
        assert_eq!(reaching(&silent[1..]), " a");
        assert_eq!(reaching(&silent), "");

        let mut so_far = String::new();
        add_line(&mut so_far, "ab");
        add_line(&mut so_far, "cd ");
        add_line(&mut so_far, "\u{2067}ef\u{2069}");
        assert_eq!(so_far, "ab cd ef");
        // The last letter is kept past the characters that are.
        add_line(&mut so_far, &"1".repeat(3 * CONTEXT));
        assert_eq!(so_far.chars().count(), CONTEXT + 1);
        assert!(so_far.starts_with("f1"), "{so_far}");
    }

    /// The signs UAX #14 has follow a number, against its front.
    #[test]
    fn a_sign_that_follows_a_number_is_told_from_one_before_it() {
        let count = |text: &str| {
            let units: Vec<String> = text.chars().map(String::from).collect();
            let visual: Vec<&str> = units.iter().map(String::as_str).collect();
            let order: Vec<usize> = (0..visual.len()).collect();
            signs_before_numbers(&visual, &order)
        };
        for text in [
            "5%",
            "25\u{66A} a",
            "5% 6%",
            "5%6",
            "a % b",
            "$5",
            "+5",
            "5",
        ] {
            assert_eq!(count(text), 0, "{text}");
        }
        for text in ["%5", "\u{66A}\u{662}", "a \u{B0}5", "\u{2030}7"] {
            assert_eq!(count(text), 1, "{text}");
        }
    }

    /// Lines of one justified paragraph of `direction`, `texts` typed in it
    /// line by line, each drawn as UAX #9 draws it and its ink spread over the
    /// column, sixty wide; each line's characters in the sequence of its place.
    fn set(texts: &[&str], direction: BaseDirection) -> TextPage {
        let whole: Vec<char> = texts.iter().flat_map(|text| text.chars()).collect();
        let paragraph = Paragraph::new(&whole.iter().collect::<String>(), direction);
        let mut from = 0usize;
        let mut lines = Vec::new();
        for (at, text) in texts.iter().enumerate() {
            let count = text.chars().count();
            let units: Vec<String> = paragraph
                .line(from..from + count)
                .visual_order()
                .iter()
                .map(|k| String::from(whole[*k]))
                .collect();
            let inked = |unit: &String| !unit.trim().is_empty();
            let first = units.iter().position(inked).unwrap_or(0);
            let last = units.iter().rposition(inked).unwrap_or(first);
            let advance = 60.0 / (last - first + 1) as f64;
            let units: Vec<(&str, f64)> = units
                .iter()
                .enumerate()
                .map(|(place, unit)| (unit.as_str(), (place as f64 - first as f64) * advance))
                .collect();
            let mut line = drawn(&units, 500.0 - 12.0 * at as f64, advance, 10.0);
            for c in &mut line.chars {
                c.mcid = u32::try_from(at).ok();
            }
            lines.push(line);
            from += count;
        }
        let mut page = TextPage::default();
        page.blocks_mut().push(TextBlock {
            quad: lines[0].quad,
            lines,
            align: None,
        });
        page
    }

    /// The table of what reading a line in its paragraph changes, committed
    /// beside the tests that hold it (ruling 16).
    const FIGURES: &str = include_str!("../../tests/paragraph_lines.tsv");

    /// What reading the lines of a set of paragraphs across them changes.
    #[derive(Default)]
    struct Priced {
        lines: usize,
        otherwise: usize,
        better: usize,
        worse: usize,
        /// The first lines read worse.
        lost: Vec<String>,
    }

    impl Priced {
        /// Reads `text`, a paragraph of `direction`, broken in two at each
        /// place a line can break (UAX #14), under a line of the paragraph's
        /// own letters: each line by itself and in the paragraph, held to the
        /// text it was typed as. A paragraph with nowhere to break is one
        /// line, and is not read.
        fn read(&mut self, text: &str, direction: BaseDirection, known: &mut Readings) {
            let own = match direction {
                LeftToRight => "a",
                _ => "\u{5D0}",
            };
            for found in opportunities(text, Tailoring::default()) {
                if found.mandatory {
                    continue;
                }
                let (one, two) = text.split_at(found.at);
                let mut page = set(&[own, one, two], direction);
                let declared = Some(Declared::Every(direction));
                let turned = into_logical_order_noting(&mut page, known, declared);
                for (place, typed) in [(1u32, one), (2, two)] {
                    self.lines += 1;
                    let Some(line) = turned
                        .iter()
                        .find(|line| line.sequences.iter().all(|(_, mcid)| *mcid == place))
                    else {
                        continue;
                    };
                    self.otherwise += 1;
                    self.better += usize::from(line.read == typed && line.alone != typed);
                    if line.alone == typed && line.read != typed {
                        self.worse += 1;
                        if self.lost.len() < 12 {
                            self.lost.push(format!("{text:?} {direction:?}: {line:?}"));
                        }
                    }
                }
            }
        }

        /// Holds the counts to the table's row for `set`.
        fn held(&self, set: &str) {
            let row = format!(
                "{set}\t{}\t{}\t{}\t{}",
                self.lines, self.otherwise, self.better, self.worse
            );
            assert!(
                FIGURES.lines().any(|line| line == row),
                "the table has no row {row:?}; read worse:\n{}",
                self.lost.join("\n")
            );
        }
    }

    /// **What the rule reads of Unicode's own cases is committed**: each case
    /// of `BidiCharacterTest.txt`, in its resolved direction, and of
    /// `BidiTest.txt`, in each direction it names, a character for each of its
    /// classes, but for the cases holding a character X9 removes, whose drawn
    /// line does not hold it, or a paragraph separator, which ends one.
    #[test]
    fn the_committed_figures_are_what_the_rule_reads_of_unicodes_cases() {
        let left_out = |text: &str| {
            text.chars()
                .any(|c| c == '\u{2029}' || bidi_class(c).is_removed_by_x9())
        };
        let mut known = Readings::default();
        let mut characters = Priced::default();
        for case in include_str!("../../../tinker-pdf-shape/data/ucd/BidiCharacterTest.txt").lines()
        {
            let fields: Vec<&str> = case.split('#').next().unwrap_or("").split(';').collect();
            let [codes, _, level, ..] = fields.as_slice() else {
                continue;
            };
            let text: String = codes
                .split_whitespace()
                .map(|hex| {
                    let code = u32::from_str_radix(hex, 16).expect("a code point");
                    char::from_u32(code).expect("no surrogates")
                })
                .collect();
            if !left_out(&text) {
                let direction = match level.trim() {
                    "0" => LeftToRight,
                    _ => RightToLeft,
                };
                characters.read(&text, direction, &mut known);
            }
        }
        let mut classes = Priced::default();
        for case in include_str!("../../../tinker-pdf-shape/data/ucd/BidiTest.txt").lines() {
            let case = case.split('#').next().unwrap_or("");
            let Some((names, directions)) = case.split_once(';') else {
                continue;
            };
            let Some(text) = names
                .split_whitespace()
                .map(of_class)
                .collect::<Option<String>>()
            else {
                continue;
            };
            let directions = u8::from_str_radix(directions.trim(), 16).expect("a bit set");
            for (bit, direction) in [(2, LeftToRight), (4, RightToLeft)] {
                if directions & bit != 0 {
                    classes.read(&text, direction, &mut known);
                }
            }
        }
        characters.held("BidiCharacterTest.txt");
        classes.held("BidiTest.txt");
    }

    /// A character of the class `BidiTest.txt` calls `name`, but for a class
    /// X9 removes and the paragraph separator.
    fn of_class(name: &str) -> Option<char> {
        Some(match name {
            "L" => 'a',
            "R" => '\u{5D0}',
            "AL" => '\u{627}',
            "EN" => '1',
            "ES" => '+',
            "ET" => '#',
            "AN" => '\u{661}',
            "CS" => ',',
            "NSM" => '\u{300}',
            "S" => '\t',
            "WS" => ' ',
            "ON" => '!',
            "LRI" => '\u{2066}',
            "RLI" => '\u{2067}',
            "FSI" => '\u{2068}',
            "PDI" => '\u{2069}',
            _ => return None,
        })
    }
}
