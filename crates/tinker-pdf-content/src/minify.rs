//! A content stream written in fewer bytes, of which a device is told what it was
//! told (`docs/design/optimisation.md`, "Content").
//!
//! A [`Minifier`] is a [`Filter`] that has nothing of the stream run
//! ([`crate::filter::read`]). What an operator leaves that one after it can do
//! without, or can say in fewer bytes — a parameter, where the line of text begins,
//! the current point — is followed from where the stream itself says it: what draws
//! a form hands its own state on to it, and may do so differently each time.

use crate::clean::colours::Colours;
use crate::device::Operation;
use crate::emit::write_compact_operation;
use crate::filter::{Edits, Filter, Place};
use crate::interpret::MAX_SAVED_STATES;
use crate::state::{GraphicsState, Matrix};
use crate::tokenizer::{Token, Tokenizer};

mod parameters;
mod path;
mod rounding;
mod text;

use parameters::Parameters;
use path::Path;
pub use rounding::{Drawn, Rounding};
use text::{Item, Text};

/// What a [`Minifier`] is told of the fonts that text is shown in.
pub trait Codes {
    /// Whether `shown` is whole codes of the font that the stream names `font`
    /// (9.7.6.2), so that what comes after it in one string is read as it is in a
    /// string of its own. `false` where that is not known.
    fn are_whole(&self, font: &[u8], shown: &[u8]) -> bool;

    /// Whether the text shown in the font that the stream names `font` goes from the top
    /// down (9.7.4.3); `None` where that is not known.
    fn is_vertical(&self, font: &[u8]) -> Option<bool>;
}

/// Writes a content stream in fewer bytes.
///
/// A device is told what it was told of the stream, call by call and number by
/// number, but for a [`crate::Device::save_state`] with nothing before its
/// [`crate::Device::restore_state`], and for which of the operators that show text a
/// glyph is of ([`crate::Glyph::show`]), since neighbours among those are made one.
///
/// An inline image (8.9.7) stays as it is written, and so do an operator with more
/// operands than the interpreter reads, which another reader may read all of, and
/// one that is written across two of the streams a page's content is made of
/// (7.8.2). Each of those streams is made shorter by itself: another page may draw
/// it after something else.
///
/// ```
/// use tinker_pdf_content::filter::{self, Edits, Operations};
/// use tinker_pdf_content::minify::Minifier;
///
/// let content = b"q 1 0 0 1 0 0 cm 0.50 w  0 0 m 20 0 l 20 10 l 0 10 l h S % a box\n Q";
/// let mut edits = Edits::new();
/// filter::read(Operations::new(content), &mut edits, &mut Minifier::new(None));
/// assert_eq!(&*edits.stream(content)?, b"q\n.5 w\n0 0 20 10 re\nS\nQ");
/// # Ok::<(), tinker_pdf_content::splice::SpliceError>(())
/// ```
pub struct Minifier<'c> {
    codes: Option<&'c dyn Codes>,
    rounding: Option<Rounding>,
    /// Whether what the stream sets ends with it.
    is_nested: bool,
    colours: Colours,
    parameters: Parameters,
    /// The saves that are open and were made in this part of the stream, and how many
    /// are open in all.
    saves: Vec<Save>,
    open: usize,
    /// Whether more were than the interpreter holds, which then passes over a `q` and
    /// not over the `Q` it has: nothing is followed from there on.
    is_lost: bool,
    text: Text,
    path: Path,
}

/// A `q` that has not met its `Q`.
struct Save {
    place: Place,
    parameters: Parameters,
    /// The text line matrix.
    line: Option<Matrix>,
    /// How many operators stand after it, those in a save after it aside.
    stood: usize,
}

impl std::fmt::Debug for Minifier<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Minifier").finish_non_exhaustive()
    }
}

impl<'c> Minifier<'c> {
    /// Of the content of a page, which leaves its state to what is put after it.
    /// `codes` tells of the fonts it names; without it no two strings are made one.
    #[must_use]
    pub fn new(codes: Option<&'c dyn Codes>) -> Minifier<'c> {
        Minifier {
            codes,
            rounding: None,
            is_nested: false,
            colours: Colours::default(),
            parameters: Parameters::default(),
            saves: Vec::new(),
            open: 0,
            is_lost: false,
            text: Text::default(),
            path: Path::default(),
        }
    }

    /// Of a stream whose state ends with it (8.10.1): a form, the group of a soft
    /// mask, the cell of a tiling pattern, the procedure of a glyph, an appearance.
    #[must_use]
    pub fn nested(codes: Option<&'c dyn Codes>) -> Minifier<'c> {
        Minifier {
            is_nested: true,
            ..Minifier::new(codes)
        }
    }

    /// The same, which has its coordinates rounded too, where it is handed the state
    /// ([`crate::filter::run`]): a device is told of each within a distance of where it was.
    #[must_use]
    pub fn rounding(self, rounding: Rounding) -> Minifier<'c> {
        Minifier {
            rounding: Some(rounding),
            ..self
        }
    }

    /// Knows nothing more of the state, and what is written stands.
    fn forget(&mut self, edits: &mut Edits) {
        self.path.end(edits);
        self.path = Path::default();
        self.text = Text::default();
        self.parameters = Parameters::default();
        self.colours = Colours::default();
        self.saves.clear();
    }

    /// Counts how many operators more stand, or fewer.
    fn count(&mut self, change: isize) {
        if let Some(save) = self.saves.last_mut() {
            save.stood = save.stood.saturating_add_signed(change);
        }
    }

    /// Writes the operator at hand in fewer bytes.
    fn stand(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        edits.write_with(|out| {
            write_compact_operation(out, operation.operands, operation.operator);
        });
        self.count(1);
    }

    /// Has the operator at hand stand as it is written, less the white space and the
    /// comments before it.
    fn stand_as_written(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        edits.keep_from(Tokenizer::start_of_first(operation.written));
        self.count(1);
    }

    /// Has the colours follow the operator at hand, once it is written where it sets
    /// one, and what set a colour for nothing go.
    fn follow_colours(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        let gone = self.colours.follow(operation, edits);
        self.count(-isize::try_from(gone).unwrap_or(0));
        self.text.goes(gone);
    }

    /// The operator at hand stands between what is before it and what is after.
    fn part(&mut self) {
        self.text.part();
        self.path.part();
    }

    /// The operator at hand has another stream run, which begins with the current
    /// point and the text matrices as they are.
    fn enters(&mut self, edits: &mut Edits) {
        self.path.end(edits);
        self.text.is_read();
    }

    fn save(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        self.part();
        self.text.is_left();
        self.follow_colours(operation, edits);
        if self.open >= MAX_SAVED_STATES {
            self.forget(edits);
            self.is_lost = true;
            return self.stand(operation, edits);
        }
        self.open += 1;
        edits.write_with(|out| {
            write_compact_operation(out, operation.operands, operation.operator);
        });
        self.saves.push(Save {
            place: edits.place(),
            parameters: self.parameters.clone(),
            line: self.text.line(),
            stood: 0,
        });
    }

    fn restore(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        self.part();
        self.path.space_changes();
        self.follow_colours(operation, edits);
        self.open = self.open.saturating_sub(1);
        let Some(save) = self.saves.pop() else {
            self.text.is_restored(None);
            self.parameters = Parameters::default();
            return self.stand(operation, edits);
        };
        self.parameters = save.parameters;
        if save.stood == 0 {
            edits.take_back(save.place);
            return edits.remove();
        }
        self.text.is_restored(save.line);
        self.stand(operation, edits);
    }

    /// An operator that sets a parameter.
    fn parameter(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        if !self.parameters.set(operation.operator, operation.operands) {
            return edits.remove();
        }
        self.part();
        if operation.operator == b"TL" {
            self.text.leading_changes();
        }
        self.follow_colours(operation, edits);
        self.stand(operation, edits);
    }

    /// An operator that moves the line of text (9.4.2).
    fn moves(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        let (operator, operands) = (operation.operator, operation.operands);
        let leading = self.parameters.number(b"TL");
        let line = self.text.line();
        let by = |x: f64, y: f64| Some(Matrix::translate(x, y).then(&line?));
        let to: Option<Option<Matrix>> = match operator {
            b"T*" if operands.is_empty() => Some(self.text.below(leading)),
            b"Td" => numbers(operands).map(|[x, y]| by(x, y)),
            // One that sets the leading to what it is.
            b"TD" => numbers(operands)
                .filter(|[_, y]: &[f64; 2]| leading == Some(-y))
                .map(|[x, y]| by(x, y)),
            b"Tm" => numbers(operands).map(|[a, b, c, d, e, f]| Some(Matrix { a, b, c, d, e, f })),
            _ => None,
        };
        if let Some(to) = to {
            self.path.part();
            let mut own = Vec::new();
            let operator = if operator == b"TD" { b"Td" } else { operator };
            write_compact_operation(&mut own, operands, operator);
            let change = self.text.moves(to, own, leading, edits);
            return self.count(change);
        }
        self.part();
        self.stand(operation, edits);
        let by_two = numbers(operands).filter(|_| operator == b"TD");
        if operator == b"TD" {
            let leading = by_two.map(|[_, y]| Token::Number(-y));
            self.parameters.set(b"TL", leading.as_slice());
        }
        match by_two {
            Some([x, y]) => self.text.begins_at(by(x, y)),
            None => self.text = Text::default(),
        }
    }

    /// An operator that shows text (9.4.3).
    fn shows(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        self.path.part();
        // The procedure of a Type 3 glyph begins with the point that is current.
        self.path.end(edits);
        self.follow_colours(operation, edits);
        let mut shown = operation.operands;
        let mut is_on_the_next_line = operation.operator == b"'";
        if operation.operator == b"\"" {
            let one = std::slice::from_ref;
            // Of another count of operands nothing is known.
            let (words, codes, text) = match shown {
                [words, codes, text] => (one(words), one(codes), one(text)),
                _ => (&[][..], &[][..], shown),
            };
            let words = self.parameters.set(b"Tw", words);
            let codes = self.parameters.set(b"Tc", codes);
            if !words && !codes {
                (shown, is_on_the_next_line) = (text, true);
            }
        }
        let items = match (operation.operator, shown) {
            (b"Tj" | b"'" | b"\"", [text @ Token::String(_)]) => std::slice::from_ref(text),
            (b"TJ", [Token::ArrayOpen, items @ .., Token::ArrayClose]) => items,
            _ => &[Token::Null],
        };
        let Some(mut items) = items.iter().map(Item::of).collect::<Option<Vec<_>>>() else {
            return self.shows_as_it_is(operation, edits);
        };
        items.retain(|item| !item.is_nothing());
        let leading = self.parameters.number(b"TL");
        if items.is_empty() {
            if is_on_the_next_line {
                let to = self.text.below(leading);
                let change = self.text.moves(to, b"T*".to_vec(), leading, edits);
                self.count(change);
            }
            return edits.remove();
        }
        if is_on_the_next_line {
            let change = self.text.goes_on(leading, edits);
            self.count(change);
        }
        let codes = self.codes.zip(self.parameters.font());
        let are_whole =
            |shown: &[u8]| codes.is_some_and(|(codes, font)| codes.are_whole(font, shown));
        let change = self.text.shows(&items, &are_whole, edits);
        self.count(change);
    }

    /// One that stands as it is: what sets the spacing too (`"`), and what is not
    /// written as it should be.
    fn shows_as_it_is(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        self.part();
        self.text.is_read();
        self.stand(operation, edits);
        match (operation.operator, operation.operands) {
            (b"\"", [Token::Number(_), Token::Number(_), Token::String(_)]) => {
                self.text.shown_below(self.parameters.number(b"TL"));
            }
            _ => self.text = Text::default(),
        }
    }

    /// Follows of the operator at hand how many saves are open, and nothing else.
    fn passes(&mut self, operator: &[u8]) {
        match operator {
            b"q" if self.open >= MAX_SAVED_STATES => self.is_lost = true,
            b"q" => self.open += 1,
            b"Q" => self.open = self.open.saturating_sub(1),
            _ => {}
        }
    }

    /// The stream ends, and with it what it set where it is nested.
    fn ends(&mut self, operation: &Operation<'_>, edits: &mut Edits) {
        edits.remove();
        self.path.end(edits);
        if self.is_nested && !self.is_lost {
            self.follow_colours(operation, edits);
            self.text.ends(edits);
        }
    }
}

impl Filter for Minifier<'_> {
    fn begins(&mut self, content: &[u8], edits: &mut Edits) {
        edits.tighten();
        if let Some(rounding) = &mut self.rounding {
            rounding.begins(content, edits);
        }
    }

    fn operation(
        &mut self,
        operation: &Operation<'_>,
        state: Option<&GraphicsState>,
        edits: &mut Edits,
    ) {
        let goes_on = edits.crosses_a_joint();
        if goes_on || edits.begins_a_part() || !operation.complete {
            self.forget(edits);
        }
        let rounded = self.rounding.as_mut().zip(state);
        let rounded = rounded.and_then(|(rounding, state)| {
            if edits.begins_a_part() {
                rounding.forget();
            }
            let is_kept = goes_on || !operation.complete;
            rounding.rounded(operation, state, self.codes, is_kept)
        });
        let rounded = rounded.as_ref().map(|(operands, operator)| Operation {
            span: operation.span.clone(),
            operator: operator.unwrap_or(operation.operator),
            operands,
            ..*operation
        });
        let operation = rounded.as_ref().unwrap_or(operation);
        let operator = operation.operator;
        if operator.is_empty() {
            return self.ends(operation, edits);
        }
        if goes_on || !operation.complete {
            self.passes(operator);
            // What is of two streams stands in both.
            if !goes_on {
                self.stand_as_written(operation, edits);
            }
            return;
        }
        match operator {
            b"BI" => {
                self.part();
                if !self.is_lost {
                    self.follow_colours(operation, edits);
                }
                self.stand_as_written(operation, edits);
            }
            _ if self.is_lost => self.stand(operation, edits),
            b"q" => self.save(operation, edits),
            b"Q" => self.restore(operation, edits),
            b"cm" if numbers(operation.operands) == Some([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]) => {
                edits.remove();
            }
            b"Td" | b"TD" | b"Tm" | b"T*" => self.moves(operation, edits),
            b"Tj" | b"TJ" | b"'" | b"\"" => self.shows(operation, edits),
            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => {
                self.text.part();
                let is_rounded = self.rounding.is_some();
                let change = self.path.constructs(operation, is_rounded, edits);
                self.count(change);
            }
            b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                self.text.part();
                self.follow_colours(operation, edits);
                self.path.paints(operation, edits);
                self.count(1);
            }
            b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" | b"cs" | b"CS" | b"sc" | b"SC" | b"scn"
            | b"SCN" => {
                self.path.part();
                self.stand(operation, edits);
                self.text.is_followed();
                self.follow_colours(operation, edits);
            }
            _ if Parameters::has(operator) => self.parameter(operation, edits),
            _ => {
                self.part();
                match operator {
                    b"cm" => self.path.space_changes(),
                    b"BT" => {
                        let gone = self.text.begins(edits);
                        self.count(-isize::try_from(gone).unwrap_or(0));
                    }
                    b"ET" => self.text.is_left(),
                    b"Do" => self.enters(edits),
                    b"gs" => {
                        // A soft mask's group is drawn here (11.6.5.1).
                        self.enters(edits);
                        self.parameters.forget_those_of_a_dictionary();
                    }
                    _ => {}
                }
                self.follow_colours(operation, edits);
                self.stand(operation, edits);
            }
        }
    }
}

/// `operands`, where they are as many numbers and nothing else.
fn numbers<const N: usize>(operands: &[Token]) -> Option<[f64; N]> {
    let operands: &[Token; N] = operands.try_into().ok()?;
    let mut numbers = [0.0; N];
    for (number, operand) in numbers.iter_mut().zip(operands) {
        *number = match operand {
            Token::Number(value) if value.is_finite() => *value,
            _ => return None,
        };
    }
    Some(numbers)
}

/// An operator after numbers, in the fewest bytes.
fn spelled(numbers: &[f64], operator: &[u8]) -> Vec<u8> {
    let operands: Vec<Token> = numbers.iter().copied().map(Token::Number).collect();
    let mut spelled = Vec::new();
    write_compact_operation(&mut spelled, &operands, operator);
    spelled
}

/// The powers of ten that a number that is worked out is rounded by.
const UNITS: [f64; 7] = [1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6];

/// `value` to each number of decimals in turn, none first.
fn by_decimals(value: f64) -> impl Iterator<Item = f64> {
    // A zero has no sign to write.
    UNITS
        .into_iter()
        .map(move |unit| (value * unit).round() / unit + 0.0)
}

#[cfg(test)]
mod tests;
