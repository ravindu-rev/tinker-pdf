//! Cleaning a content stream: written plainly, it draws what it drew
//! (`docs/features/editing.md`, "Cleaning").
//!
//! A [`Cleaner`] is a [`Filter`] that asks nothing of the graphics state, so a
//! stream is cleaned by reading it ([`crate::filter::read`]).

use tinker_pdf_cos::NEUTRAL_OPERATORS;

use crate::device::Operation;
use crate::filter::{Edits, Filter};
use crate::interpret::{ended_inline_image, MAX_SAVED_STATES};
use crate::state::GraphicsState;
use crate::tokenizer::Tokenizer;

pub(crate) mod colours;
use colours::Colours;

/// What a cleaning does. Nothing of it changes what the stream draws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    /// A colour nothing is painted in is not set (8.6.8): one that another
    /// follows first, or the stream's end, and one that was in force already.
    pub colours: bool,
    /// A page's own content leaves nothing to what is put after it: what it sets
    /// outside every `q` is put in one with all of it, and what it leaves open is
    /// closed, a marked-content sequence among it (14.6.1). As with `balance`,
    /// which this does too.
    ///
    /// Not where it saves as deep as the interpreter follows
    /// ([`MAX_SAVED_STATES`]), which would let go of the deepest.
    pub isolate: bool,
}

/// What a cleaning did to a stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleaned {
    /// The `Q`s put at its end.
    pub restores_added: usize,
    /// The `Q`s taken out that restored nothing.
    pub restores_dropped: usize,
    /// The colour operators taken out.
    pub colours_dropped: usize,
    /// The marked-content sequences ended at its end.
    pub sequences_ended: usize,
    /// Whether the whole of it was put in a `q` and a `Q`, which are not counted
    /// among the restores.
    pub is_wrapped: bool,
}

/// The filter that cleans a stream as a [`Cleaning`] says.
#[derive(Debug)]
pub struct Cleaner {
    cleaning: Cleaning,
    /// Whether the page goes on after the stream.
    is_nested: bool,
    cleaned: Cleaned,
    colours: Colours,
    /// How many `q`s have no `Q` yet, and the most there were.
    saved: usize,
    deepest: usize,
    /// How many operators outside every `q` leave something set.
    left_set: usize,
    /// Whether a path or a text object is open.
    in_path: bool,
    in_text: bool,
    /// How many marked-content sequences are open that began outside a text
    /// object, and in the one that is open.
    marked: usize,
    marked_in_text: usize,
    /// Whether the stream ends inside an inline image that is given no end, so
    /// that whatever were put after it would be read as its samples.
    is_unended: bool,
}

impl Cleaner {
    /// A filter for the content of one page.
    #[must_use]
    pub fn new(cleaning: Cleaning) -> Cleaner {
        Cleaner {
            cleaning: Cleaning {
                balance: cleaning.balance || cleaning.isolate,
                ..cleaning
            },
            is_nested: false,
            cleaned: Cleaned::default(),
            colours: Colours::default(),
            saved: 0,
            deepest: 0,
            left_set: 0,
            in_path: false,
            in_text: false,
            marked: 0,
            marked_in_text: 0,
            is_unended: false,
        }
    }

    /// A filter for one stream that content draws. What such a stream leaves
    /// open besides a graphics state it leaves open to what draws it, so it is
    /// left so; and what it leaves set ends with it (8.10.1).
    #[must_use]
    pub fn nested(cleaning: Cleaning) -> Cleaner {
        let mut cleaner = Cleaner::new(cleaning);
        cleaner.is_nested = true;
        cleaner.cleaning.isolate = false;
        cleaner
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

    /// Notes what `operator` opens and closes, and whether it leaves anything
    /// set outside every `q`.
    fn follow(&mut self, operator: &[u8]) {
        match operator {
            b"q" => {
                self.saved += 1;
                self.deepest = self.deepest.max(self.saved);
            }
            b"Q" => self.saved = self.saved.saturating_sub(1),
            b"BT" => self.in_text = true,
            b"ET" => {
                self.in_text = false;
                self.marked += std::mem::take(&mut self.marked_in_text);
            }
            b"BMC" | b"BDC" if self.in_text => self.marked_in_text += 1,
            b"BMC" | b"BDC" => self.marked += 1,
            b"EMC" if self.marked_in_text > 0 => self.marked_in_text -= 1,
            b"EMC" => self.marked = self.marked.saturating_sub(1),
            b"BI" | b"" => {}
            _ => {
                match operator {
                    b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" => self.in_path = true,
                    b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                        self.in_path = false;
                    }
                    _ => {}
                }
                if self.saved == 0 && !NEUTRAL_OPERATORS.contains(&operator) {
                    self.left_set += 1;
                }
            }
        }
    }

    /// Whether the whole stream is put in a `q` and a `Q`.
    fn wraps(&self) -> bool {
        self.cleaning.isolate && self.left_set > 0 && self.deepest < MAX_SAVED_STATES
    }

    /// Whether something is written at the stream's end.
    fn closes(&self) -> bool {
        let is_open = self.in_path || self.in_text || self.marked > 0;
        let saves = self.cleaning.balance && self.saved > 0;
        saves || self.cleaning.isolate && is_open || self.wraps()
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

    /// Closes at the stream's end what is open there, the innermost first.
    fn close(&mut self, edits: &mut Edits) {
        let mut write = |operator: &[u8], times: usize| {
            for _ in 0..times {
                edits.write(&[], operator);
            }
        };
        if !self.is_nested {
            let (within, around) = match self.cleaning.isolate {
                true => (self.marked_in_text, self.marked),
                false => (0, 0),
            };
            write(b"n", usize::from(self.in_path));
            write(b"EMC", within);
            write(b"ET", usize::from(self.in_text));
            write(b"EMC", around);
            self.cleaned.sequences_ended += within + around;
        }
        write(b"Q", self.saved);
        self.cleaned.restores_added += self.saved;
        if self.wraps() {
            write(b"Q", 1);
            edits.write_first(&[], b"q");
            self.cleaned.is_wrapped = true;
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
        let Cleaning {
            normalise,
            balance,
            colours,
            ..
        } = self.cleaning;
        let operator = operation.operator;
        if balance && operator == b"Q" && self.saved == 0 {
            self.cleaned.restores_dropped += 1;
            edits.remove();
            return;
        }
        // The last there is, whose end is written where something follows.
        let is_unended = operator == b"BI" && !operation.complete;
        if normalise && !is_unended {
            Cleaner::restate(operation, edits);
        }
        let is_loose = self.saved == 0;
        self.follow(operator);
        if colours {
            let dropped = self.colours.follow(operation, edits);
            self.cleaned.colours_dropped += dropped;
            if is_loose {
                self.left_set = self.left_set.saturating_sub(dropped);
            }
        }
        if is_unended {
            self.is_unended = !(self.closes() && Cleaner::end_image(operation, edits));
            if normalise && self.is_unended {
                Cleaner::restate(operation, edits);
            }
        }
        if operator.is_empty() && !self.is_unended && self.closes() {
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
    use crate::state::{Matrix, RenderingIntent, Rgb};
    use proptest::prelude::*;

    const NOTHING: Cleaning = Cleaning {
        normalise: false,
        balance: false,
        colours: false,
        isolate: false,
    };
    const NORMALISE: Cleaning = Cleaning {
        normalise: true,
        ..NOTHING
    };
    const BALANCE: Cleaning = Cleaning {
        balance: true,
        ..NOTHING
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
        /// `/A` is a grey that the intent in force has a part in, and no other
        /// space is one.
        fn resolve_color(&self, space: &[u8], c: &[f64], intent: RenderingIntent) -> Option<Rgb> {
            let [grey] = *c else { return None };
            let part = if intent == RenderingIntent::Saturation {
                100
            } else {
                0
            };
            let grey = (grey * 100.0) as u8 + part;
            (space == b"A").then_some(Rgb {
                r: grey,
                g: grey,
                b: grey,
            })
        }
        fn color_components(&self, space: &[u8]) -> Option<usize> {
            (space == b"A").then_some(1)
        }
    }

    /// What a device is told of `content` through its last paint, each paint with
    /// the state it is made in.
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
        for event in &mut events {
            if let Event::ClipPath { state, .. } = event {
                *state = None;
            }
        }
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

    /// `content` as `cleaning` leaves it, a page's own or a stream's that is
    /// `nested` in one, and what was done to it.
    fn clean(content: &[u8], cleaning: Cleaning, nested: bool) -> (String, Cleaned) {
        let mut edits = Edits::new();
        let mut cleaner = match nested {
            true => Cleaner::nested(cleaning),
            false => Cleaner::new(cleaning),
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
                ..Cleaned::default()
            };
            let content = content.as_bytes();
            assert_eq!(clean(content, BALANCE, false), (page.into(), cleaned));
            assert_eq!(clean(content, BALANCE, true), (nested.into(), cleaned));
            for (written, nested) in [(page, false), (nested, true)] {
                let again = clean(written.as_bytes(), BALANCE, nested);
                assert_eq!(again, (written.into(), Cleaned::default()));
            }
        }
    }

    /// A colour that another follows, or the `Q` or the stream's end, before
    /// anything is painted is not set, and neither is one that is in force: the
    /// same operators set it, with nothing between that has them mean another.
    #[test]
    fn a_colour_nothing_is_painted_in_goes() {
        let colours = Cleaning {
            colours: true,
            ..NOTHING
        };
        let deep = |last: &str| format!("0 g f{} 0 g f{last}", " q".repeat(65));
        let deep = [deep(" 0 g f"), deep(""), "q ".repeat(64) + "0 g f 0 g f"];
        let cases: [(&str, &str, usize); 25] = [
            ("0 g 1 0 0 rg f", " 1 0 0 rg f", 1),
            ("1 0 0 rg f 1 0 0 rg f", "1 0 0 rg f f", 1),
            ("1 0 0 rg f 0 g 1 0 0 rg f", "1 0 0 rg f f", 2),
            // Each of the two paints has its own.
            (
                "1 0 0 rg 1 0 0 RG B 1 0 0 rg 0 G B",
                "1 0 0 rg 1 0 0 RG B 0 G B",
                1,
            ),
            // A space and the colour in it are one, and `cs` alone another.
            (
                "/A cs .5 sc f /A cs .5 sc f /A cs f",
                "/A cs .5 sc f f /A cs f",
                2,
            ),
            (
                "/A cs .5 sc f .5 sc f .6 sc f",
                "/A cs .5 sc f f .6 sc f",
                1,
            ),
            ("/A cs .5 sc 0 g .5 G S", " 0 g .5 G S", 2),
            // Whatever the space is, the colour is what it was.
            (".5 sc f .5 sc f", ".5 sc f f", 1),
            ("/P scn /P scn f", "/P scn f", 1),
            // The second may name nothing, and leave the first in force.
            (".5 sc /P scn f", ".5 sc /P scn f", 0),
            // What a `q` saves is there again at its `Q`.
            ("0 g f q 0 g f 1 g Q f", "0 g f q f Q f", 2),
            ("0 g f q 1 g f Q 0 g f", "0 g f q 1 g f Q f", 1),
            ("0 g q 1 g f Q f", "0 g q 1 g f Q f", 0),
            // Nothing is known of a colour after these.
            ("0 g f /G gs 0 g f", "0 g f /G gs 0 g f", 0),
            (
                "0 g f /Perceptual ri 0 g f",
                "0 g f /Perceptual ri 0 g f",
                0,
            ),
            ("0 g f 0 1 rg 0 g f", "0 g f 0 1 rg 0 g f", 0),
            ("0 g f 1 0 g 0 g f", "0 g f 1 0 g 0 g f", 0),
            ("0 g f Q 0 g f", "0 g f Q 0 g f", 0),
            ("0 g f new 0 g f", "0 g f new 0 g f", 0),
            // Everything else that paints does so in both, and what is left
            // sets no colour.
            (
                "0 g (a) Tj 0 g BI ID a EI 0 g /X Do 0 g /S sh 0 g 5 w 9 9 m 0 g W n",
                "0 g (a) Tj BI ID a EI /X Do /S sh 5 w 9 9 m W n",
                5,
            ),
            ("0 g f 5 w 0 g", "0 g f 5 w", 1),
            ("0 g 0 G", "", 2),
            // Saved deeper than the interpreter follows, nothing is known.
            (&deep[0], &deep[0], 0),
            (&deep[1], &deep[1], 0),
            (&deep[2], &deep[2][..deep[2].len() - " 0 g f".len()], 1),
        ];
        for (content, expected, colours_dropped) in cases {
            let cleaned = Cleaned {
                colours_dropped,
                ..Cleaned::default()
            };
            let mut expected = expected.to_string();
            if colours_dropped == 1 && content.starts_with("q q") {
                expected += " f";
            }
            for nested in [false, true] {
                let written = clean(content.as_bytes(), colours, nested);
                assert_eq!(written, (expected.clone(), cleaned));
                let again = clean(expected.as_bytes(), colours, nested);
                assert_eq!(again, (expected.clone(), Cleaned::default()));
            }
        }
        // Of a colour set oftener than is held, the last operator is known.
        let many: String = (0..99).map(|n| format!("{n} sc ")).collect();
        let content = format!("/A cs {many}f /A cs {many}f 98 sc f");
        let (written, cleaned) = clean(content.as_bytes(), colours, false);
        assert_eq!(cleaned.colours_dropped, 1);
        assert_eq!(written, format!("/A cs {many}f /A cs {many}f f"));
    }

    /// What a page's own content sets outside every `q` is put in one, and what
    /// it leaves open is closed; what sets nothing and leaves nothing open stays
    /// as it is, and so does all of it in a stream that is drawn.
    #[test]
    fn what_a_page_leaves_set_or_open_is_put_apart() {
        let isolate = Cleaning {
            isolate: true,
            ..NOTHING
        };
        let deep = |depth: usize| format!("1 w{}{}", " q".repeat(depth), " Q".repeat(depth));
        let (deep, deeper) = (deep(MAX_SAVED_STATES - 1), deep(MAX_SAVED_STATES));
        let wrapped = format!("q\n{deep}\nQ\n");
        // What it is, what it comes to, the sequences ended, the restores added
        // and dropped, and whether it is wrapped.
        let cases: [(&str, &str, [usize; 3], bool); 18] = [
            (
                "0 0 9 9 re f /X Do /S sh",
                "0 0 9 9 re f /X Do /S sh",
                [0; 3],
                false,
            ),
            ("q 2 w /G gs Q", "q 2 w /G gs Q", [0; 3], false),
            ("1 0 0 1 9 9 cm", "q\n1 0 0 1 9 9 cm\nQ\n", [0; 3], true),
            ("0 0 9 9 re W n", "q\n0 0 9 9 re W n\nQ\n", [0; 3], true),
            // A text matrix ends with its text object, and a font does not.
            ("BT 9 9 Td (a) Tj ET", "BT 9 9 Td (a) Tj ET", [0; 3], false),
            ("BT /F 9 Tf ET", "q\nBT /F 9 Tf ET\nQ\n", [0; 3], true),
            ("/S BMC f", "/S BMC f\nEMC\n", [1, 0, 0], false),
            (
                "/S BMC BT /T<</MCID 1>>BDC (a) Tj",
                "/S BMC BT /T<</MCID 1>>BDC (a) Tj\nEMC\nET\nEMC\n",
                [2, 0, 0],
                false,
            ),
            ("BT /S BMC ET", "BT /S BMC ET\nEMC\n", [1, 0, 0], false),
            ("BT EMC ET EMC", "BT EMC ET EMC", [0; 3], false),
            ("0 0 9 9 re", "0 0 9 9 re\nn\n", [0; 3], false),
            ("BT", "BT\nET\n", [0; 3], false),
            ("Q 1 w q BT", "q\n 1 w q BT\nET\nQ\nQ\n", [0, 1, 1], true),
            ("1 w BI ID ab", "q\n1 w\nBI ID ab\nEI\nQ\n", [0; 3], true),
            ("BI ID ab", "BI ID ab", [0; 3], false),
            // Its samples are not told from its dictionary.
            ("1 w BI /W 1", "1 w BI /W 1", [0; 3], false),
            (&deep, &wrapped, [0; 3], true),
            // One more, and its deepest `q` would save nothing.
            (&deeper, &deeper, [0; 3], false),
        ];
        for (content, expected, counted, is_wrapped) in cases {
            let [sequences_ended, restores_added, restores_dropped] = counted;
            let cleaned = Cleaned {
                sequences_ended,
                restores_added,
                restores_dropped,
                is_wrapped,
                ..Cleaned::default()
            };
            let written = clean(content.as_bytes(), isolate, false);
            assert_eq!(written, (expected.to_string(), cleaned));
            let again = clean(expected.as_bytes(), isolate, false);
            assert_eq!(again, (expected.to_string(), Cleaned::default()));
            let nested = clean(content.as_bytes(), isolate, true);
            let balanced = clean(content.as_bytes(), BALANCE, true);
            assert_eq!(nested, balanced);
        }
        // A colour that is set for nothing leaves nothing set.
        let both = Cleaning {
            colours: true,
            ..isolate
        };
        let (written, cleaned) = clean(b"q 1 w Q 0 g 9 9 m n 1 g", both, false);
        assert_eq!(written, "q 1 w Q 9 9 m n");
        assert_eq!((cleaned.colours_dropped, cleaned.is_wrapped), (2, false));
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

        /// Whatever a stream draws, it draws once it is cleaned: a device is told
        /// the same through the last paint, each call in the same state, and
        /// nothing is left to clean.
        #[test]
        fn any_stream_draws_as_it_did(
            content in proptest::collection::vec(
                prop_oneof![
                    3 => Just("q"), 3 => Just("Q"), 1 => Just("0 0 9 9 re"), 2 => Just("f"),
                    1 => Just("9 0 l S"), 1 => Just("W n"), 1 => Just("W"),
                    1 => Just("BT /F 9 Tf"), 1 => Just("7 Tr"), 1 => Just("(ab) Tj"),
                    1 => Just("ET"), 1 => Just("2 0 0 2 1 1 cm"), 1 => Just("BI /W 1 ID a EI"),
                    2 => Just("1 0 0 rg"), 2 => Just("0 g"), 1 => Just("0 G"), 1 => Just("0 rg"),
                    2 => Just("/A cs"), 2 => Just(".5 sc"), 1 => Just("1 sc"), 1 => Just("1 SC"),
                    1 => Just("/P scn"), 1 => Just("/B cs"), 1 => Just("/Saturation ri"),
                    1 => Just("3 w"), 1 => Just("% q\n"),
                ],
                0..120,
            ),
            end in prop_oneof![9 => Just(""), 1 => Just("BI /W 1 ID abcd"), 1 => Just("(ab")],
            [normalise, balance, colours, isolate] in any::<[bool; 4]>(),
            nested in any::<bool>(),
        ) {
            let content = format!("{} {end}", content.join(" "));
            let cleaning = Cleaning { normalise, balance, colours, isolate };
            let (written, cleaned) = clean(content.as_bytes(), cleaning, nested);
            let mut told = drawn(written.as_bytes());
            if cleaned.is_wrapped && !told.is_empty() {
                prop_assert_eq!(told.remove(0), Event::SaveState);
            }
            prop_assert_eq!(told, drawn(content.as_bytes()));
            let ((q, before), (saved, after)) = (
                saves(content.as_bytes()),
                saves(written.as_bytes()),
            );
            let wraps = usize::from(cleaned.is_wrapped);
            prop_assert_eq!(q + wraps, saved);
            prop_assert_eq!(
                before + cleaned.restores_added + wraps,
                after + cleaned.restores_dropped
            );
            prop_assert!(saved == after || !(balance || isolate));
            prop_assert_eq!(
                clean(written.as_bytes(), cleaning, nested),
                (written, Cleaned::default())
            );
        }
    }
}
