//! Where a line of text begins (9.4.2) and what it shows (9.4.3).

use super::{by_decimals, spelled};
use crate::emit::{write_compact, write_string_text};
use crate::filter::{Edits, Place};
use crate::interpret::MAX_OPERANDS;
use crate::state::Matrix;
use crate::tokenizer::Token;

/// How long a string is made at the most: Annex C has a reader take this many bytes
/// of one in a content stream.
const MOST_BYTES: usize = 32_767;

/// How many strings and numbers an array is made of at the most, far from as many
/// operands as are read of one operator.
const MOST_ITEMS: usize = MAX_OPERANDS / 2;

/// An item of what `TJ` shows.
#[derive(Clone, Copy, Debug)]
pub(super) enum Item<'a> {
    String(&'a [u8]),
    Adjustment(f64),
}

impl<'a> Item<'a> {
    pub(super) fn of(token: &'a Token) -> Option<Item<'a>> {
        match token {
            Token::String(shown) => Some(Item::String(shown)),
            Token::Number(by) if by.is_finite() => Some(Item::Adjustment(*by)),
            _ => None,
        }
    }

    /// Whether it shows nothing and moves nothing.
    pub(super) fn is_nothing(&self) -> bool {
        match self {
            Item::String(shown) => shown.is_empty(),
            Item::Adjustment(by) => *by == 0.0,
        }
    }
}

/// Where the line of text begins, and what is written last of what it shows.
#[derive(Debug, Default)]
pub(super) struct Text {
    /// The text line matrix, where the stream has set it.
    line: Option<Matrix>,
    /// Whether the text matrix is that: nothing was shown since it was set.
    is_at_line: bool,
    moves: Moves,
    /// Moves before those that nothing has asked after either.
    left: Vec<Place>,
    /// The `T*` that a `'` can stand for.
    star: Option<Star>,
    shown: Option<Shown>,
}

/// The operators that moved the line since something last asked where it is, or since
/// one stood between that the next may not be made one across.
#[derive(Debug, Default)]
struct Moves {
    /// The line matrix before them, and whether the text matrix was that.
    from: Option<Matrix>,
    was_at_line: bool,
    stand: Vec<Place>,
    /// How many bytes they are, each with the one that keeps it apart.
    cost: usize,
}

/// The last move of the line, where it is to the next one.
#[derive(Debug)]
enum Star {
    Written(Place),
    /// That of the operator at hand, which is a `'`.
    Own,
}

/// What was shown last.
#[derive(Debug)]
struct Shown {
    /// All that is written for it, and what of that ends it.
    place: Place,
    end: Place,
    /// Its one string as it is written, less the parenthesis that ends it; `None`
    /// where it is an array.
    string: Option<Vec<u8>>,
    /// Whether it is shown on the next line, by a `'`.
    is_below: bool,
    line: Line,
    /// How many operators stand since.
    since: usize,
}

/// What is shown, as far as it is written.
#[derive(Debug, Default)]
struct Line {
    items: usize,
    /// Where a string is last: how long it is, and whether it is whole codes.
    last: Option<(usize, bool)>,
}

impl Line {
    /// How long the last string is with `shown` after it, where the two are read as one.
    fn with(&self, shown: &[u8]) -> Option<usize> {
        let (length, _) = self.last.filter(|(_, is_whole)| *is_whole)?;
        let length = length.saturating_add(shown.len());
        (length <= MOST_BYTES).then_some(length)
    }

    /// Writes `item` after what is there.
    fn add(&mut self, item: Item<'_>, are_whole: &dyn Fn(&[u8]) -> bool, out: &mut Vec<u8>) {
        match item {
            Item::String(shown) => {
                let length = self.with(shown).unwrap_or_else(|| {
                    out.extend_from_slice(if self.last.is_some() { b")(" } else { b"(" });
                    self.items += 1;
                    shown.len()
                });
                write_string_text(out, shown);
                self.last = Some((length, are_whole(shown)));
            }
            Item::Adjustment(by) => {
                let ended = self.last.take();
                if ended.is_some() {
                    out.push(b')');
                }
                write_compact(out, &Token::Number(by), ended.is_none() && self.items > 0);
                self.items += 1;
            }
        }
    }
}

impl Moves {
    /// The operator in the fewest bytes that moves the line to `to` from where it was
    /// before these; of no bytes, where it was there.
    fn by_one(&self, to: &Matrix, leading: Option<f64>) -> Option<Vec<u8>> {
        if !to.is_finite() {
            return None;
        }
        let stated = spelled(&[to.a, to.b, to.c, to.d, to.e, to.f], b"Tm");
        let Some(from) = self.from else {
            return Some(stated);
        };
        if self.was_at_line && from == *to {
            return Some(Vec::new());
        }
        let is_next = |leading: f64| Matrix::translate(0.0, -leading).then(&from) == *to;
        if leading.is_some_and(is_next) {
            return Some(b"T*".to_vec());
        }
        match offset(&from, to).map(|by| spelled(&by, b"Td")) {
            Some(moved) if moved.len() <= stated.len() => Some(moved),
            _ => Some(stated),
        }
    }

    /// Notes one more, `bytes` long.
    fn push(&mut self, place: Place, bytes: usize) {
        self.stand.push(place);
        self.cost += bytes + 1;
    }

    /// Lets go of them, wherever the line is now.
    fn go(&mut self) -> Vec<Place> {
        self.cost = 0;
        std::mem::take(&mut self.stand)
    }
}

/// What a `Td` is given to move a line from `from` to `to`, to the last bit and in few
/// decimals.
fn offset(from: &Matrix, to: &Matrix) -> Option<[f64; 2]> {
    let (e, f) = (to.e - from.e, to.f - from.f);
    let area = from.a * from.d - from.b * from.c;
    let [across, up] = [
        (e * from.d - f * from.c) / area,
        (f * from.a - e * from.b) / area,
    ];
    let reaches = |x: f64, y: f64| Matrix::translate(x, y).then(from) == *to;
    let mut both = by_decimals(across).zip(by_decimals(up));
    let (x, y) = both.find(|(x, y)| reaches(*x, *y))?;
    let x = by_decimals(across).find(|x| reaches(*x, y)).unwrap_or(x);
    let y = by_decimals(up).find(|y| reaches(x, *y)).unwrap_or(y);
    Some([x, y])
}

impl Text {
    /// The text line matrix, where it is known.
    pub(super) fn line(&self) -> Option<Matrix> {
        self.line
    }

    /// The operator at hand stands between what is shown before it and what is after.
    pub(super) fn part(&mut self) {
        self.shown = None;
    }

    /// The operator at hand does so, unless it is taken back ([`Text::goes`]).
    pub(super) fn is_followed(&mut self) {
        if let Some(shown) = &mut self.shown {
            shown.since += 1;
        }
    }

    /// `count` operators are taken back that stood since text was shown.
    pub(super) fn goes(&mut self, count: usize) {
        if let Some(shown) = &mut self.shown {
            shown.since = shown.since.saturating_sub(count);
        }
    }

    /// Something asks where text is: what moved it there stands.
    pub(super) fn is_read(&mut self) {
        self.is_left();
        self.left.clear();
    }

    /// Nothing asks yet, but what moves it from here on is not made one with what did:
    /// another reader may have the text matrices restored with the state.
    pub(super) fn is_left(&mut self) {
        self.left.append(&mut self.moves.go());
        self.star = None;
        self.moves.from = self.line;
        self.moves.was_at_line = self.is_at_line;
    }

    /// A `Q` stands, and the line was at `line` at its `q`.
    pub(super) fn is_restored(&mut self, line: Option<Matrix>) {
        self.line = self.line.filter(|now| line == Some(*now));
        self.is_at_line = false;
        self.is_left();
    }

    /// What `T*` goes by is another than it was.
    pub(super) fn leading_changes(&mut self) {
        self.star = None;
    }

    /// The line begins at `line`, by what stands.
    pub(super) fn begins_at(&mut self, line: Option<Matrix>) {
        self.line = line;
        self.is_at_line = true;
        self.is_read();
    }

    /// A `BT` sets both matrices anew (9.4.1): what moved them since something asked
    /// goes. How many operators fewer stand of those since a `q` or a `Q`.
    pub(super) fn begins(&mut self, edits: &mut Edits) -> usize {
        let gone = self.moves.stand.len();
        self.ends(edits);
        self.begins_at(Some(Matrix::IDENTITY));
        gone
    }

    /// The stream ends, and the matrices are what they were before it.
    pub(super) fn ends(&mut self, edits: &mut Edits) {
        self.is_left();
        self.left.drain(..).for_each(|place| edits.take_back(place));
    }

    /// Something was shown on the next line, by what stands.
    pub(super) fn shown_below(&mut self, leading: Option<f64>) {
        self.line = self.below(leading);
        self.is_at_line = false;
        self.is_read();
    }

    /// Where the next line begins (9.4.2).
    pub(super) fn below(&self, leading: Option<f64>) -> Option<Matrix> {
        Some(Matrix::translate(0.0, -leading?).then(&self.line?))
    }

    /// The operator at hand moves the line to `to`, where that is known, and is `own` in
    /// the fewest bytes. Writes that after the moves before it, or one for them all where
    /// that is no longer. How many more operators stand.
    pub(super) fn moves(
        &mut self,
        to: Option<Matrix>,
        own: Vec<u8>,
        leading: Option<f64>,
        edits: &mut Edits,
    ) -> isize {
        let one = to.and_then(|to| self.moves.by_one(&to, leading));
        let most = self.moves.cost + own.len() + 1;
        let one = one.filter(|one| one.is_empty() || one.len() < most);
        self.moves_by(to, one, own, edits)
    }

    /// Writes `one` for the moves that stand, or else `own` after them.
    fn moves_by(
        &mut self,
        to: Option<Matrix>,
        one: Option<Vec<u8>>,
        own: Vec<u8>,
        edits: &mut Edits,
    ) -> isize {
        let mut change = 0;
        let spelled = one.map_or(own, |one| {
            for place in self.moves.go() {
                edits.take_back(place);
                change -= 1;
            }
            one
        });
        self.star = None;
        if spelled.is_empty() {
            edits.remove();
        } else {
            let before = edits.place();
            edits.write_with(|out| out.extend_from_slice(&spelled));
            let place = edits.place().since(&before);
            self.star = (spelled == b"T*").then(|| Star::Written(place.clone()));
            self.moves.push(place, spelled.len());
            change += 1;
        }
        self.goes_to(to);
        change
    }

    fn goes_to(&mut self, line: Option<Matrix>) {
        self.line = line;
        self.is_at_line = true;
        self.shown = None;
    }

    /// The operator at hand is a `'`, which goes to the next line and shows something
    /// there. How many more operators stand.
    pub(super) fn goes_on(&mut self, leading: Option<f64>, edits: &mut Edits) -> isize {
        let to = self.below(leading);
        let one = to.and_then(|to| self.moves.by_one(&to, leading));
        // What goes to the next line by itself is part of the `'` again, and what is moved
        // otherwise has a `Tj` after it, which is longer by a byte.
        let is_shorter = |one: &Vec<u8>| match one.as_slice() {
            b"" | b"T*" => true,
            one => one.len() + 2 < self.moves.cost,
        };
        if let Some(one) = one.filter(|one| self.moves.cost > 0 && is_shorter(one)) {
            return self.moves_by(to, Some(one), Vec::new(), edits);
        }
        self.star = Some(Star::Own);
        self.goes_to(to);
        0
    }

    /// The operator at hand shows `items`, of which there are some. Writes them after
    /// what was shown before, where nothing stands between the two, as one operator. How
    /// many more stand.
    pub(super) fn shows(
        &mut self,
        items: &[Item<'_>],
        are_whole: &dyn Fn(&[u8]) -> bool,
        edits: &mut Edits,
    ) -> isize {
        let star = self.star.take();
        let begun = edits.place();
        let before = self.shown.take().filter(|shown| {
            let is_one = match items {
                [Item::String(more)] => shown.line.with(more).is_some(),
                _ => false,
            };
            // A `'` shows one string, and is shorter than a `T*` before an array.
            shown.since == 0
                && shown.line.items + items.len() <= MOST_ITEMS
                && (is_one || !shown.is_below)
        });
        let is_first = before.is_none();
        let mut change = isize::from(is_first);
        let mut shown = before.unwrap_or_else(|| Shown {
            place: begun.clone(),
            end: begun.clone(),
            string: None,
            is_below: false,
            line: Line::default(),
            since: 0,
        });
        let mut more = Vec::new();
        for item in items {
            shown.line.add(*item, are_whole, &mut more);
        }
        let is_a_string = shown.line.items == 1 && shown.line.last.is_some();
        if is_first {
            let starred = star.filter(|_| is_a_string);
            shown.is_below = starred.is_some();
            if let Some(Star::Written(place)) = starred {
                edits.take_back(place);
                change -= 1;
            }
            edits.write_with(|out| {
                out.extend_from_slice(if is_a_string { b"" } else { b"[" });
                out.extend_from_slice(&more);
            });
        } else if let Some(text) = shown.string.take_if(|_| !is_a_string) {
            // One string that is the first of an array now.
            edits.take_back(shown.place.clone());
            edits.write_with(|out| {
                out.push(b'[');
                out.extend_from_slice(&text);
                out.extend_from_slice(&more);
            });
        } else {
            edits.take_back(shown.end.clone());
            edits.write_on(|out| out.extend_from_slice(&more));
        }
        if is_a_string {
            shown.string.get_or_insert_default().append(&mut more);
        }
        let written = edits.place();
        edits.write_on(|out| {
            out.extend_from_slice(match (is_a_string, shown.line.last) {
                (true, _) if shown.is_below => b")'",
                (true, _) => b")Tj",
                (false, Some(_)) => b")]TJ",
                (false, None) => b"]TJ",
            });
        });
        let place = edits.place();
        shown.end = place.clone().since(&written);
        let place = place.since(&begun);
        shown.place = match is_first {
            true => place,
            false => shown.place.to(&place),
        };
        self.shown = Some(shown);
        self.is_at_line = false;
        self.is_read();
        change
    }
}
