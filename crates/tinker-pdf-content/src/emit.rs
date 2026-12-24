//! Writing content-stream tokens, so that what is written reads back as what
//! was given (`docs/design/page-objects.md`, "The token writer").
//!
//! The tokenizer's inverse and nothing more: it knows how a token is spelled
//! (7.3) and that an operator follows its operands (7.8.2), and nothing of
//! what any operator means. Names and strings are the COS writer's own
//! ([`write_name`], [`write_literal`]); only the number rule is this module's,
//! because the COS writer keeps six decimals, and a text matrix put back
//! through six decimals moves every glyph after it.
//!
//! An operator nobody changed never passes through here. It is copied as the
//! bytes it was written in, its spelling, its white space and its comments
//! with it ([`crate::splice`]).

use std::io::Write as _;

use tinker_pdf_cos::write::{write_literal, write_name};

use crate::tokenizer::Token;

/// The first magnitude a whole number is written with a point at. Digits
/// alone are an integer (7.3.3), and Annex C lets a reader hold one in 32
/// bits; with its point the same number is a real, which every reader takes.
const INTEGER_LIMIT: f64 = 2_147_483_648.0;

/// Writes `value` as the shortest plain decimal that parses back to the same
/// `f64`, bit for bit — a negative zero as `-0` — and never with an exponent,
/// which 7.3.3 does not have and [`crate::Tokenizer`] would accept.
///
/// A value that is not finite has no spelling and is written `0`, as the
/// tokenizer reads one no digits can hold.
pub fn write_number(out: &mut Vec<u8>, value: f64) {
    if !value.is_finite() {
        out.push(b'0');
        return;
    }
    let start = out.len();
    // `Display` for a float is exactly that decimal: the shortest digits
    // that round back to it, padded with zeros where an exponent would stand.
    // Writing to a `Vec` cannot fail.
    let _ = write!(out, "{value}");
    let whole = out
        .get(start..)
        .is_some_and(|digits| !digits.contains(&b'.'));
    if whole && value.abs() >= INTEGER_LIMIT {
        out.push(b'.');
    }
}

/// Writes one token so that [`crate::Tokenizer`] reads the same token back.
///
/// An operator is written as its bytes. The tokenizer gives none that holds a
/// delimiter or white space, and a caller that makes one up answers for it.
pub fn write_token(out: &mut Vec<u8>, token: &Token) {
    match token {
        Token::Number(value) => write_number(out, *value),
        Token::String(bytes) => write_literal(out, bytes),
        Token::Name(bytes) => write_name(out, bytes),
        Token::ArrayOpen => out.push(b'['),
        Token::ArrayClose => out.push(b']'),
        Token::DictOpen => out.extend_from_slice(b"<<"),
        Token::DictClose => out.extend_from_slice(b">>"),
        Token::Bool(true) => out.extend_from_slice(b"true"),
        Token::Bool(false) => out.extend_from_slice(b"false"),
        Token::Null => out.extend_from_slice(b"null"),
        Token::Operator(bytes) => out.extend_from_slice(bytes),
    }
}

/// Writes one operation (7.8.2): its operands, its operator and a line feed.
///
/// A space stands between any two tokens but inside a bracket, which is its
/// own delimiter: `[(a) -120 (b)] TJ`. The line feed is what lets operations
/// be written one after another, and after one that was copied.
pub fn write_operation(out: &mut Vec<u8>, operands: &[Token], operator: &[u8]) {
    let mut opened = true;
    for token in operands {
        let closes = matches!(token, Token::ArrayClose | Token::DictClose);
        if !opened && !closes {
            out.push(b' ');
        }
        write_token(out, token);
        opened = matches!(token, Token::ArrayOpen | Token::DictOpen);
    }
    if !operands.is_empty() {
        out.push(b' ');
    }
    out.extend_from_slice(operator);
    out.push(b'\n');
}

/// Writes one operation in as few bytes as say it: a number without the zero before
/// its point, a parenthesis in a string escaped only where one is without the other,
/// and a space only between two tokens that would run into one another (7.2.3). It
/// ends in its operator, so that what is written next, where it does not begin with a
/// delimiter, is to be kept apart from it.
pub fn write_compact_operation(out: &mut Vec<u8>, operands: &[Token], operator: &[u8]) {
    let mut runs_on = false;
    for token in operands {
        runs_on = write_compact(out, token, runs_on);
    }
    if runs_on {
        out.push(b' ');
    }
    out.extend_from_slice(operator);
}

/// Writes `token` in as few bytes as say it, after a space where the token before it
/// `runs_on` and this one does not begin with a delimiter. Whether this one runs on.
pub(crate) fn write_compact(out: &mut Vec<u8>, token: &Token, runs_on: bool) -> bool {
    let is_delimited = matches!(
        token,
        Token::Name(_)
            | Token::String(_)
            | Token::ArrayOpen
            | Token::ArrayClose
            | Token::DictOpen
            | Token::DictClose
    );
    if runs_on && !is_delimited {
        out.push(b' ');
    }
    match token {
        Token::Number(value) => {
            let begun = out.len();
            write_number(out, *value);
            let digits = out.get(begun..).unwrap_or_default();
            // 7.3.3 has `.5` and `-.002` as they are.
            if digits.starts_with(b"0.") {
                out.remove(begun);
            } else if digits.starts_with(b"-0.") {
                out.remove(begun + 1);
            }
        }
        Token::String(bytes) => {
            out.push(b'(');
            write_string_text(out, bytes);
            out.push(b')');
        }
        _ => write_token(out, token),
    }
    !is_delimited || matches!(token, Token::Name(_))
}

/// Writes what stands between the parentheses of a literal string (7.3.4.2) in as few
/// bytes as say it. What is written so for two strings, one after the other, is what
/// says the two as one.
pub(crate) fn write_string_text(out: &mut Vec<u8>, bytes: &[u8]) {
    let mut open = Some(0usize);
    for byte in bytes {
        open = match byte {
            b'(' => open.map(|open| open + 1),
            b')' => open.and_then(|open| open.checked_sub(1)),
            _ => open,
        };
    }
    let is_balanced = open == Some(0);
    for &byte in bytes {
        match byte {
            b'(' | b')' if is_balanced => out.push(byte),
            b'(' | b')' | b'\\' => out.extend_from_slice(&[b'\\', byte]),
            // Left as it is it reads as a line feed.
            b'\r' => out.extend_from_slice(b"\\r"),
            _ => out.push(byte),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokenizer::Tokenizer;
    use proptest::prelude::*;

    /// Every token of `src`.
    fn read(src: &[u8]) -> Vec<Token> {
        let mut tokens = Tokenizer::new(src);
        std::iter::from_fn(|| tokens.next_token()).collect()
    }

    /// Whether two tokens are the same one, a number by its bits: `-0` is not
    /// `0`, which `PartialEq` cannot say.
    fn same(a: &Token, b: &Token) -> bool {
        match (a, b) {
            (Token::Number(a), Token::Number(b)) => a.to_bits() == b.to_bits(),
            _ => a == b,
        }
    }

    #[track_caller]
    fn rereads(token: &Token) -> Vec<u8> {
        let mut out = Vec::new();
        write_token(&mut out, token);
        let back = read(&out);
        assert!(
            back.len() == 1 && same(&back[0], token),
            "{token:?} was written {:?} and read {back:?}",
            String::from_utf8_lossy(&out)
        );
        let mut compact = Vec::new();
        write_compact(&mut compact, token, false);
        let back = read(&compact);
        assert!(
            back.len() == 1 && same(&back[0], token) && compact.len() <= out.len(),
            "{token:?} was written {:?} and read {back:?}",
            String::from_utf8_lossy(&compact)
        );
        out
    }

    /// Numbers at the edges of `f64`, of a 32-bit and a 64-bit integer, of
    /// Annex C's real, and the ones an exponent or six decimals would lose.
    fn numbers() -> Vec<f64> {
        let edges = [
            0.0,
            1.0,
            0.1,
            1.0 / 3.0,
            12.0,
            0.000_000_1,
            123_456.789_012_345,
            32_767.0,
            2_147_483_647.0,
            2_147_483_648.0,
            4_294_967_296.0,
            9_007_199_254_740_993.0,
            9_223_372_036_854_775_808.0,
            1e15,
            1e16,
            1e21,
            1e300,
            3.403e38,
            1.175e-38,
            f64::EPSILON,
            f64::MIN_POSITIVE,
            // The least value above zero, and the greatest there is.
            f64::from_bits(1),
            f64::MAX,
        ];
        edges.iter().flat_map(|v| [*v, -*v]).collect()
    }

    /// 7.3.5, 7.3.4.2 and 7.3.3 read backwards: a name and a string over
    /// every byte, the carriage returns and parentheses a literal string
    /// escapes, and numbers no exponent is ever written for.
    #[test]
    fn every_token_rereads_as_itself() {
        let every: Vec<u8> = (0..=255).collect();
        for byte in 0..=255u8 {
            rereads(&Token::Name(vec![byte]));
            rereads(&Token::Name(vec![b'F', byte, b'1']));
            rereads(&Token::String(vec![byte]));
            rereads(&Token::String(vec![byte, b'0', byte]));
        }
        for bytes in [
            b"".as_slice(),
            &every,
            b"\r",
            b"\r\n",
            b"\n\r",
            b"\\\r\n",
            b"(",
            b")",
            b")(",
            b"((",
            b"\\)",
            b"\\101",
        ] {
            rereads(&Token::Name(bytes.to_vec()));
            rereads(&Token::String(bytes.to_vec()));
        }
        for value in numbers() {
            let out = rereads(&Token::Number(value));
            assert!(
                out.iter()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.')),
                "{value:e} was written {}",
                String::from_utf8_lossy(&out)
            );
            assert!(
                value.abs() < INTEGER_LIMIT || out.contains(&b'.'),
                "{value:e} was written as an integer no 32 bits hold"
            );
        }
        for token in [
            Token::ArrayOpen,
            Token::ArrayClose,
            Token::DictOpen,
            Token::DictClose,
            Token::Bool(true),
            Token::Bool(false),
            Token::Null,
            Token::Operator(b"TJ".to_vec()),
            Token::Operator(b"'".to_vec()),
            Token::Operator(b"\"".to_vec()),
            Token::Operator(b"f*".to_vec()),
        ] {
            rereads(&token);
        }
    }

    /// A number with no spelling is the `0` the tokenizer reads for one.
    #[test]
    fn a_number_that_is_not_finite_is_written_as_zero() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut out = Vec::new();
            write_number(&mut out, value);
            assert_eq!(out, b"0");
        }
    }

    /// Operations written one after another read back as their own tokens in
    /// order, whatever delimits them: an array, an inline property list, a
    /// name beside a bracket, an operator with no operand.
    #[test]
    fn an_operation_rereads_as_its_tokens() {
        let operations: Vec<(Vec<Token>, &[u8])> = vec![
            (vec![], b"q"),
            (
                [1.0, 0.0, -0.0, 0.1, 1e-7, 1e300]
                    .map(Token::Number)
                    .to_vec(),
                b"cm",
            ),
            (
                vec![Token::Name(b"F 1".to_vec()), Token::Number(12.0)],
                b"Tf",
            ),
            (
                vec![
                    Token::ArrayOpen,
                    Token::String(b"a\r(".to_vec()),
                    Token::Number(-120.5),
                    Token::String(b"\\".to_vec()),
                    Token::ArrayClose,
                ],
                b"TJ",
            ),
            (
                vec![Token::ArrayOpen, Token::ArrayClose, Token::Number(0.0)],
                b"d",
            ),
            (
                vec![
                    Token::Name(b"P".to_vec()),
                    Token::DictOpen,
                    Token::Name(b"MCID".to_vec()),
                    Token::Number(3.0),
                    Token::Name(b"K".to_vec()),
                    Token::DictOpen,
                    Token::DictClose,
                    Token::DictClose,
                ],
                b"BDC",
            ),
            (vec![Token::Bool(true), Token::Null], b"MP"),
            (vec![], b"EMC"),
        ];
        let mut out = Vec::new();
        let mut expected = Vec::new();
        for (operands, operator) in &operations {
            write_operation(&mut out, operands, operator);
            expected.extend(operands.iter().cloned());
            expected.push(Token::Operator(operator.to_vec()));
        }
        let back = read(&out);
        assert_eq!(back.len(), expected.len());
        for (back, expected) in back.iter().zip(&expected) {
            assert!(same(back, expected), "{expected:?} was read {back:?}");
        }
        assert_eq!(
            out.iter().filter(|b| **b == b'\n').count(),
            operations.len()
        );
    }

    /// Any operand a stream can hold.
    fn operand() -> impl Strategy<Value = Token> {
        let bytes = || proptest::collection::vec(any::<u8>(), 0..12);
        prop_oneof![
            any::<u64>()
                .prop_map(f64::from_bits)
                .prop_filter("a finite number", |v| v.is_finite())
                .prop_map(Token::Number),
            bytes().prop_map(Token::String),
            bytes().prop_map(Token::Name),
            Just(Token::ArrayOpen),
            Just(Token::ArrayClose),
            Just(Token::DictOpen),
            Just(Token::DictClose),
            any::<bool>().prop_map(Token::Bool),
            Just(Token::Null),
        ]
    }

    /// What is written in the fewest bytes has no zero before a point, no escape that
    /// says nothing and no space that parts nothing.
    #[test]
    fn a_compact_operation_has_no_byte_that_says_nothing() {
        let compact = |operands: &[Token], operator: &[u8]| {
            let mut out = Vec::new();
            write_compact_operation(&mut out, operands, operator);
            String::from_utf8(out).expect("ASCII")
        };
        let numbers = [0.5, -0.5, 1.0, 0.0, 10.25, -0.002].map(Token::Number);
        assert_eq!(compact(&numbers, b"cm"), ".5 -.5 1 0 10.25 -.002 cm");
        let of = |text: &[u8]| Token::String(text.to_vec());
        let shown = [
            Token::ArrayOpen,
            of(b"a(b)\\"),
            Token::Number(-1.0),
            Token::Number(2.0),
            of(b")(\r"),
            Token::ArrayClose,
        ];
        assert_eq!(compact(&shown, b"TJ"), "[(a(b)\\\\)-1 2(\\)\\(\\r)]TJ");
        let named = [Token::Name(b"F".to_vec()), Token::Number(9.0)];
        assert_eq!(compact(&named, b"Tf"), "/F 9 Tf");
        let named = [Token::Name(b"A".to_vec()), Token::Name(b"B".to_vec())];
        assert_eq!(compact(&named, b"BDC"), "/A/B BDC");
        assert_eq!(compact(&[of(b"")], b"'"), "()'");
        assert_eq!(compact(&[], b"q"), "q");
    }

    proptest! {
        /// Any operands in any order, balanced or not, read back as
        /// themselves: every pair of tokens is one the writer keeps apart.
        #[test]
        fn any_operands_reread_as_themselves(
            operands in proptest::collection::vec(operand(), 0..16)
        ) {
            let mut out = Vec::new();
            write_operation(&mut out, &operands, b"TJ");
            let mut compact = Vec::new();
            write_compact_operation(&mut compact, &operands, b"TJ");
            prop_assert!(compact.len() < out.len());
            for back in [read(&out), read(&compact)] {
                prop_assert_eq!(back.len(), operands.len() + 1);
                for (back, operand) in back.iter().zip(&operands) {
                    prop_assert!(same(back, operand), "{:?} was read {:?}", operand, back);
                }
            }
        }

        /// The text of one string goes on in that of another, and the two are one.
        #[test]
        fn the_text_of_two_strings_is_that_of_the_one(
            first in proptest::collection::vec(prop::sample::select(b"()\\\r\n1a".to_vec()), 0..8),
            second in proptest::collection::vec(prop::sample::select(b"()\\\r\n1a".to_vec()), 0..8),
        ) {
            let mut out = b"(".to_vec();
            write_string_text(&mut out, &first);
            write_string_text(&mut out, &second);
            out.push(b')');
            prop_assert_eq!(read(&out), [Token::String([first, second].concat())]);
        }
    }
}
