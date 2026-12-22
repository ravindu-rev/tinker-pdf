//! Cleaning a content stream: written plainly, it draws what it drew
//! (`docs/features/editing.md`, "Cleaning").
//!
//! A [`Cleaner`] is a [`Filter`] that asks nothing of the graphics state, so a
//! stream is cleaned by reading it ([`crate::filter::read`]).

use crate::device::Operation;
use crate::filter::{Edits, Filter};
use crate::interpret::ended_inline_image;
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
    /// the stream, and nothing is put after it. So is an operator with more
    /// operands than the interpreter reads, since another reader may read the
    /// others.
    pub normalise: bool,
    /// Every `q` has its `Q` (8.4.2): one that restores nothing goes, which the
    /// interpreter passes over, and what is still saved at the stream's end is
    /// restored there, after the `n` and the `ET` that end what is open of a
    /// path and a text object, and the `EI` of an inline image.
    pub balance: bool,
}

/// What a cleaning did to a stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// The `Q`s put at its end.
    pub restores_added: usize,
    /// The `Q`s taken out that restored nothing.
    pub restores_dropped: usize,
}

/// The filter that cleans a stream as a [`Cleaning`] says.
#[derive(Debug)]
pub struct Cleaner {
    cleaning: Cleaning,
    /// Whether the page goes on after the stream.
    is_nested: bool,
    cleaned: Cleaned,
    /// How many `q`s have no `Q` yet.
    saved: usize,
    /// Whether a path or a text object is open.
    in_path: bool,
    in_text: bool,
    /// Whether the stream ends inside an inline image that is given no end, so
    /// that whatever were put after it would be read as its samples.
    is_unended: bool,
}

impl Cleaner {
    /// A filter for the content of one page.
    #[must_use]
    pub fn new(cleaning: Cleaning) -> Cleaner {
        Cleaner {
            cleaning,
            is_nested: false,
            cleaned: Cleaned::default(),
            saved: 0,
            in_path: false,
            in_text: false,
            is_unended: false,
        }
    }

    /// A filter for one stream that content draws. What such a stream leaves
    /// open besides a graphics state it leaves open to what draws it, so it is
    /// left so.
    #[must_use]
    pub fn nested(cleaning: Cleaning) -> Cleaner {
        Cleaner {
            is_nested: true,
            ..Cleaner::new(cleaning)
        }
    }

    /// What was done, once the stream was handed over.
    #[must_use]
    pub fn cleaned(&self) -> Cleaned {
        self.cleaned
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

    /// Notes what `operation` opens and closes.
    fn follow(&mut self, operator: &[u8]) {
        match operator {
            b"q" => self.saved += 1,
            b"Q" => self.saved = self.saved.saturating_sub(1),
            b"BT" => self.in_text = true,
            b"ET" => self.in_text = false,
            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => self.in_path = true,
            b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                self.in_path = false;
            }
            _ => {}
        }
    }

    /// Writes the inline image the stream ends inside with the `EI` it lacks.
    /// Whether it was: one that would be read otherwise with it stays.
    fn end_image(operation: &Operation<'_>, edits: &mut Edits) -> bool {
        let ended = operation.inline_image().and_then(ended_inline_image);
        if let Some(ended) = &ended {
            edits.write_with(|out| {
                out.extend_from_slice(b"BI");
                out.extend_from_slice(ended);
                out.push(b'\n');
            });
        }
        ended.is_some()
    }

    /// Restores at the stream's end what is saved there.
    fn close(&mut self, edits: &mut Edits) {
        if self.saved == 0 || self.is_unended {
            return;
        }
        if self.in_path && !self.is_nested {
            edits.write(&[], b"n");
        }
        if self.in_text && !self.is_nested {
            edits.write(&[], b"ET");
        }
        for _ in 0..self.saved {
            edits.write(&[], b"Q");
        }
        self.cleaned.restores_added += self.saved;
    }
}

impl Filter for Cleaner {
    fn operation(
        &mut self,
        operation: &Operation<'_>,
        _: Option<&GraphicsState>,
        edits: &mut Edits,
    ) {
        let Cleaning { normalise, balance } = self.cleaning;
        match operation.operator {
            b"Q" if balance && self.saved == 0 => {
                self.cleaned.restores_dropped += 1;
                edits.remove();
                return;
            }
            // The last there is, whose end is written where something follows.
            b"BI" if !operation.complete => {
                let is_ended = balance && self.saved > 0 && Cleaner::end_image(operation, edits);
                self.is_unended = !is_ended;
                if is_ended {
                    return;
                }
            }
            _ => {}
        }
        if normalise {
            Cleaner::restate(operation, edits);
        }
        self.follow(operation.operator);
        if balance && operation.operator.is_empty() {
            self.close(edits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::{read, Operations};
    use crate::interpret::{interpret, FontSource, MAX_OPERANDS};
    use crate::record::{Event, EventKind, RecordingDevice};
    use crate::state::Matrix;
    use proptest::prelude::*;

    const NORMALISE: Cleaning = Cleaning {
        normalise: true,
        balance: false,
    };
    const BALANCE: Cleaning = Cleaning {
        normalise: false,
        balance: true,
    };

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

    /// Every byte is one code, half an em wide.
    struct Letters;

    impl FontSource for Letters {
        fn decode(&self, _: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            let code = |byte: &u8| (u32::from(*byte), String::new(), 500.0);
            bytes.iter().map(code).collect()
        }
        fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
    }

    /// What a device is told of `content` through its last paint, each call with
    /// the state it was made in.
    fn drawn(content: &[u8]) -> Vec<Event> {
        let mut device = RecordingDevice::new();
        interpret(content, Matrix::IDENTITY, &mut device, &Letters);
        let mut events = device.into_events();
        let paints = |event: &Event| {
            matches!(
                event.kind(),
                EventKind::FillPath
                    | EventKind::StrokePath
                    | EventKind::ShowGlyph
                    | EventKind::DrawImage
                    | EventKind::DrawShading
            )
        };
        let through = events.iter().rposition(paints);
        events.truncate(through.map_or(0, |last| last + 1));
        events
    }

    /// How many `q`s and `Q`s are in `content`.
    fn saves(content: &[u8]) -> (usize, usize) {
        let operations = operations(content);
        let count = |of: &[u8]| {
            let named = operations.iter().filter(|(operator, _)| operator == of);
            named.count()
        };
        (count(b"q"), count(b"Q"))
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

    /// What a cleaning of `content` as a page's own, or as a stream's it draws,
    /// makes of it and says of itself.
    fn balanced(content: &[u8], nested: bool) -> (String, Cleaned) {
        let mut edits = Edits::new();
        let mut cleaner = match nested {
            true => Cleaner::nested(BALANCE),
            false => Cleaner::new(BALANCE),
        };
        read(Operations::new(content), &mut edits, &mut cleaner);
        let written = edits.stream(content).expect("not too large");
        (
            String::from_utf8_lossy(&written).into_owned(),
            cleaner.cleaned(),
        )
    }

    /// Each `q` has its `Q` once the stream is cleaned: what restores nothing
    /// goes, and what is saved at the end is restored, after what a page's own
    /// content left open. Nothing else of the stream is written again.
    #[test]
    fn every_save_has_its_restore() {
        let cases: [(&str, &str, &str, usize, usize); 9] = [
            ("q  1 w Q", "q  1 w Q", "q  1 w Q", 0, 0),
            ("Q 1 w Q\nq Q Q", " 1 w\nq Q", " 1 w\nq Q", 0, 3),
            ("q q 1 w", "q q 1 w\nQ\nQ\n", "q q 1 w\nQ\nQ\n", 2, 0),
            ("Q q", " q\nQ\n", " q\nQ\n", 1, 1),
            ("q 0 0 m", "q 0 0 m\nn\nQ\n", "q 0 0 m\nQ\n", 1, 0),
            ("0 0 m BT", "0 0 m BT", "0 0 m BT", 0, 0),
            (
                "q BT 0 0 9 9 re",
                "q BT 0 0 9 9 re\nn\nET\nQ\n",
                "q BT 0 0 9 9 re\nQ\n",
                1,
                0,
            ),
            (
                "q BI /W 1 ID abcde",
                "q\nBI /W 1 ID abcde\nEI\nQ\n",
                "q\nBI /W 1 ID abcde\nEI\nQ\n",
                1,
                0,
            ),
            // Its samples are not told from its dictionary.
            ("q BI /W 1", "q BI /W 1", "q BI /W 1", 0, 0),
        ];
        for (content, page, nested, restores_added, restores_dropped) in cases {
            let cleaned = Cleaned {
                restores_added,
                restores_dropped,
            };
            let content = content.as_bytes();
            assert_eq!(balanced(content, false), (page.into(), cleaned));
            assert_eq!(balanced(content, true), (nested.into(), cleaned));
            for (written, nested) in [(page, false), (nested, true)] {
                let again = balanced(written.as_bytes(), nested);
                assert_eq!(again, (written.into(), Cleaned::default()));
            }
        }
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

        /// Whatever a stream draws, it draws once it is balanced, with every
        /// `q` given its `Q`.
        #[test]
        fn any_stream_draws_as_it_did(
            content in proptest::collection::vec(
                prop_oneof![
                    3 => Just("q"), 3 => Just("Q"), 1 => Just("0 0 9 9 re"),
                    1 => Just("f"), 1 => Just("9 0 l S"), 1 => Just("W n"), 1 => Just("W"),
                    1 => Just("BT /F 9 Tf"), 1 => Just("7 Tr"), 1 => Just("(ab) Tj"),
                    1 => Just("ET"), 1 => Just("2 0 0 2 1 1 cm"), 1 => Just("BI /W 1 ID a EI"),
                    1 => Just("1 0 0 rg"), 1 => Just("3 w"), 1 => Just("% q\n"),
                ],
                0..120,
            ),
            end in prop_oneof![9 => Just(""), 1 => Just("BI /W 1 ID abcd"), 1 => Just("(ab")],
            normalise in any::<bool>(),
            nested in any::<bool>(),
        ) {
            let content = format!("{} {end}", content.join(" "));
            let cleaning = Cleaning { normalise, ..BALANCE };
            let clean = |content: &[u8]| {
                let mut edits = Edits::new();
                let mut cleaner = match nested {
                    true => Cleaner::nested(cleaning),
                    false => Cleaner::new(cleaning),
                };
                read(Operations::new(content), &mut edits, &mut cleaner);
                let written = edits.stream(content).expect("not too large");
                (written.into_owned(), cleaner.cleaned())
            };
            let (written, cleaned) = clean(content.as_bytes());
            prop_assert_eq!(drawn(&written), drawn(content.as_bytes()));
            let (q, restores) = saves(content.as_bytes());
            prop_assert_eq!(saves(&written), (q, q));
            prop_assert_eq!(restores + cleaned.restores_added, q + cleaned.restores_dropped);
            prop_assert_eq!(clean(&written), (written, Cleaned::default()));
        }
    }
}
