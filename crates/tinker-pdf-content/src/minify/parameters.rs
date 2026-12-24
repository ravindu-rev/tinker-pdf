//! The parameters of the graphics state (8.4.3, 9.3) a stream has set, each as the
//! operands of the operator that sets it.

use std::rc::Rc;

use crate::tokenizer::Token;

/// The operators that set one parameter and do nothing else (Tables 56 and 103).
const PARAMETERS: [&[u8]; 14] = [
    b"w", b"J", b"j", b"M", b"d", b"ri", b"i", b"Tf", b"Tc", b"Tw", b"Tz", b"TL", b"Tr", b"Ts",
];

/// How many of them, the first, a graphics state parameter dictionary sets too
/// (Table 57).
const OF_A_DICTIONARY: usize = 8;

/// What each of [`PARAMETERS`] was last set to in the stream; `None` where that is
/// not known.
#[derive(Clone, Debug, Default)]
pub(super) struct Parameters([Option<Rc<[Token]>>; PARAMETERS.len()]);

impl Parameters {
    /// Whether `operator` sets a parameter and does nothing else.
    pub(super) fn has(operator: &[u8]) -> bool {
        PARAMETERS.contains(&operator)
    }

    /// `operator` sets its parameter to `operands`. `false` where that has the value
    /// already, and so does nothing.
    pub(super) fn set(&mut self, operator: &[u8], operands: &[Token]) -> bool {
        let at = PARAMETERS.iter().position(|named| *named == operator);
        let Some(value) = at.and_then(|at| self.0.get_mut(at)) else {
            return true;
        };
        let is_known = is_value(operator, operands);
        if is_known && value.as_deref() == Some(operands) {
            return false;
        }
        *value = is_known.then(|| Rc::from(operands));
        true
    }

    /// A graphics state parameter dictionary has set what it names.
    pub(super) fn forget_those_of_a_dictionary(&mut self) {
        self.0
            .iter_mut()
            .take(OF_A_DICTIONARY)
            .for_each(|value| *value = None);
    }

    fn value(&self, operator: &[u8]) -> Option<&[Token]> {
        let at = PARAMETERS.iter().position(|named| *named == operator)?;
        self.0.get(at)?.as_deref()
    }

    /// The number `operator` was given.
    pub(super) fn number(&self, operator: &[u8]) -> Option<f64> {
        match self.value(operator)? {
            [Token::Number(number)] => Some(*number),
            _ => None,
        }
    }

    /// The name of the text font.
    pub(super) fn font(&self) -> Option<&[u8]> {
        match self.value(b"Tf")? {
            [Token::Name(name), _] => Some(name),
            _ => None,
        }
    }
}

/// Whether `operands` are what `operator` takes.
fn is_value(operator: &[u8], operands: &[Token]) -> bool {
    let is_number = |token: &Token| matches!(token, Token::Number(number) if number.is_finite());
    match (operator, operands) {
        (b"Tf", [Token::Name(_), size]) => is_number(size),
        (b"ri", [Token::Name(_)]) => true,
        (b"d", [Token::ArrayOpen, dashes @ .., Token::ArrayClose, phase]) => {
            dashes.iter().all(is_number) && is_number(phase)
        }
        (b"Tf" | b"ri" | b"d", _) => false,
        (_, [number]) => is_number(number),
        _ => false,
    }
}
