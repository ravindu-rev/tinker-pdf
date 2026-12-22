//! Cleaning a content stream: written plainly, it draws what it drew
//! (`docs/features/editing.md`, "Cleaning").
//!
//! A [`Cleaner`] is a [`Filter`] that asks nothing of the graphics state, so a
//! stream is cleaned by reading it ([`crate::filter::read`]).

use crate::device::Operation;
use crate::filter::{Edits, Filter};
use crate::state::GraphicsState;
use crate::tokenizer::Tokenizer;

/// What a cleaning does. Nothing of it changes what the stream draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cleaning {
    /// Every operator is written on a line of its own, after its operands with
    /// a space between each: a number in its shortest form, a name and a string
    /// escaped where it has to be. Comments go, and so do operands no operator
    /// takes at the stream's end.
    ///
    /// An inline image (8.9.7) is written as it stands, from its `BI` through
    /// its `EI`: it is read by where those two and its `ID` are found among its
    /// bytes, and not by its tokens. One that does not end is all that is left of
    /// the stream, and nothing is put after it. So is an operator with more operands than
    /// the interpreter reads, since another reader may read the others.
    pub normalise: bool,
}

/// The filter that cleans a stream as a [`Cleaning`] says.
#[derive(Debug)]
pub struct Cleaner {
    cleaning: Cleaning,
}

impl Cleaner {
    /// A filter for one stream.
    #[must_use]
    pub fn new(cleaning: Cleaning) -> Cleaner {
        Cleaner { cleaning }
    }

    /// Writes `operation` plainly in its own place.
    fn restate(operation: &Operation<'_>, edits: &mut Edits) {
        let written = operation.written;
        let as_it_stands = |edits: &mut Edits, from: usize| {
            edits.write_with(|out| {
                out.extend_from_slice(written.get(from..).unwrap_or_default());
                out.push(b'\n');
            });
        };
        if let Some(image) = operation.inline_image() {
            let begun = written.len().saturating_sub(image.len() + b"BI".len());
            match operation.complete {
                true => as_it_stands(edits, begun),
                // Whatever is left of the stream is of its samples.
                false => edits.keep_from(begun),
            }
        } else if operation.operator.is_empty() {
            edits.keep_from(written.len());
        } else if operation.complete {
            edits.write(operation.operands, operation.operator);
        } else {
            as_it_stands(edits, Tokenizer::start_of_first(written));
        }
    }
}

impl Filter for Cleaner {
    fn operation(
        &mut self,
        operation: &Operation<'_>,
        _: Option<&GraphicsState>,
        edits: &mut Edits,
    ) {
        if self.cleaning.normalise {
            Cleaner::restate(operation, edits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{read, Operations};
    use crate::interpret::MAX_OPERANDS;
    use proptest::prelude::*;

    const NORMALISE: Cleaning = Cleaning { normalise: true };

    /// `content` as `cleaning` leaves it.
    fn cleaned(content: &[u8], cleaning: Cleaning) -> Vec<u8> {
        let mut edits = Edits::new();
        read(
            Operations::new(content),
            &mut edits,
            &mut Cleaner::new(cleaning),
        );
        edits.stream(content).expect("not too large").into_owned()
    }

    /// The operators of `content` with their operands; an inline image's bytes.
    fn operations(content: &[u8]) -> Vec<(Vec<u8>, String)> {
        let mut operations = Operations::whole(content);
        let mut read = Vec::new();
        while let Some(operation) = operations.next_operation() {
            if !operation.operator.is_empty() {
                let image = operation.inline_image().map(<[u8]>::to_vec);
                let operands = operation.operands.to_vec();
                let operands = if image.is_some() { vec![] } else { operands };
                let operator = operation.operator.to_vec();
                read.push((operator, format!("{operands:?} {image:?}")));
            }
        }
        read
    }

    /// One operator a line, its numbers shortest and its names and strings
    /// escaped where they have to be; and written so, a stream stays as it is.
    #[test]
    fn a_stream_is_written_an_operator_a_line() {
        let content = b"% made by a producer\n q 1.000 0 0 -01.50 +3. .5 cm/P#31 gs%x\n\
            BT/F1 12.0 Tf[(a\\(b\\)c) -120.00<4142>]TJ(\\101)Tj ET\n\
            /Span<</ActualText<FEFF0041>/N null/B true>>BDC EMC \
            1 2 BI /W 1.0 /H 1 % kept\nID \x01  EI Q 9 9";
        let plain = b"q\n1 0 0 -1.5 3 0.5 cm\n/P1 gs\nBT\n/F1 12 Tf\n\
            [(a\\(b\\)c) -120 (AB)] TJ\n(A) Tj\nET\n\
            /Span <</ActualText (\xfe\xff\0A) /N null /B true>> BDC\nEMC\n\
            BI /W 1.0 /H 1 % kept\nID \x01  EI\nQ\n";
        let written = cleaned(content, NORMALISE);
        assert_eq!(
            String::from_utf8_lossy(&written),
            String::from_utf8_lossy(plain)
        );
        assert_eq!(cleaned(&written, NORMALISE), written);
        assert_eq!(cleaned(b" \n% nothing\n 1 2", NORMALISE), b"");
    }

    /// An operator with more operands than are read stays as it is written, and
    /// so does an inline image that does not end.
    #[test]
    fn what_is_not_read_whole_stays_as_it_is_written() {
        let more = b"0.0 ".repeat(2 * MAX_OPERANDS);
        let many = [b"%\n".to_vec(), more, b"m".to_vec()].concat();
        let written = cleaned(&[&many[..], b" 1.0 w"].concat(), NORMALISE);
        assert!(written == [&many[2..], b"\n1 w\n"].concat());
        let open = b"1.0 w BI /W 1 ID abc";
        let written = cleaned(open, NORMALISE);
        assert_eq!(written, b"1 w\nBI /W 1 ID abc");
        assert_eq!(cleaned(&written, NORMALISE), written);
    }

    proptest! {
        /// Whatever a stream holds, written plainly it reads as the same
        /// operators with the same operands, and written so again it is what it
        /// was.
        #[test]
        fn any_stream_reads_as_it_did(content in proptest::collection::vec(
            prop_oneof![
                Just(b"q".to_vec()), Just(b"1.50 ".to_vec()), Just(b" /N#20m".to_vec()),
                Just(b"(a\\)".to_vec()), Just(b")".to_vec()), Just(b"<4".to_vec()),
                Just(b">".to_vec()), Just(b"[".to_vec()), Just(b"]".to_vec()),
                Just(b" BI ".to_vec()), Just(b" ID ".to_vec()), Just(b" EI ".to_vec()),
                Just(b"%c\n".to_vec()), Just(b"\n".to_vec()), Just(b"{ rg}".to_vec()),
                proptest::collection::vec(any::<u8>(), 0..4),
            ],
            0..40,
        )) {
            let content = content.concat();
            let written = cleaned(&content, NORMALISE);
            prop_assert_eq!(operations(&written), operations(&content));
            prop_assert_eq!(cleaned(&written, NORMALISE), written);
        }
    }
}
