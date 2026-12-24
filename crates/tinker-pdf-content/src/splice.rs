//! Rebuilding a stream with some of its spans replaced and every other byte
//! copied (`docs/design/page-objects.md`, "The splice").
//!
//! The spans come from the interpreter's reports ([`crate::Operation`]), so a
//! replacement stands between whole operations, and what is written there is
//! the token writer's ([`crate::emit`]) or bytes copied from a span. Nothing
//! here reads a token: a byte outside a replaced span is the byte that was
//! there, whatever it spells.

use core::fmt;
use core::ops::Range;
use std::borrow::Cow;

/// The most the replacements of one splice may write beyond what they stand
/// for, in bytes.
///
/// An edit puts back what it interrupts — a colour, by the bytes of the
/// operators that set it — and those are as long as a producer made them, once
/// for each edit: a colour whose operands run to a kilobyte, put back after
/// each of a page's hundred thousand paths, is a hundred megabytes from an edit
/// list of a few. Past this a splice is refused ([`SpliceError::TooLarge`])
/// rather than grown. What takes the place of as many bytes grows nothing: a
/// filter that writes a stream anew ([`crate::filter`]) may do it to one of any
/// length.
///
/// | | Bytes written |
/// | --- | --- |
/// | The most any fixture in this repository writes | 67 108 864 |
/// | A 200-page comic, whose pages draw one image, moved | 256 |
/// | A dense 200-page fixed document, 2 000 elements a page, each recoloured | 512 000 |
/// | A 300-page reflowable book, a page of 2 500 runs, each recoloured | 640 000 |
/// | **This cap** | **64 MiB** |
///
/// A quarter of a kilobyte is an object's operators set aside and put back
/// round it. The fixtures' figure is the cap itself: the test that fires it
/// writes exactly that and one byte more.
pub const MAX_REPLACED_BYTES: usize = 64 << 20;

/// Bytes to stand in place of a span of a stream.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Replacement {
    /// The span replaced. Empty to insert at its start and replace nothing.
    pub span: Range<usize>,
    /// What stands there instead. Empty to remove the span.
    pub with: Vec<u8>,
}

/// Why a list of replacements is no edit of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SpliceError {
    /// The replacement at `index` begins before the end of the one before it:
    /// the two overlap, or are out of order.
    Overlaps {
        /// Its place in the list.
        index: usize,
    },
    /// The replacement at `index` is of a span the stream does not have.
    OutOfBounds {
        /// Its place in the list.
        index: usize,
    },
    /// The replacements write more than [`MAX_REPLACED_BYTES`] beyond what they
    /// stand for.
    TooLarge {
        /// How many bytes they write beyond it.
        bytes: usize,
    },
    /// The edits tell more than [`crate::filter::MAX_PLACES`] places of the stream
    /// apart.
    TooMany,
}

impl fmt::Display for SpliceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpliceError::Overlaps { index } => write!(
                f,
                "replacement {index} begins before the one before it ends"
            ),
            SpliceError::OutOfBounds { index } => {
                write!(
                    f,
                    "replacement {index} is of a span the stream does not have"
                )
            }
            SpliceError::TooLarge { bytes } => write!(
                f,
                "the replacements add {bytes} bytes, more than {MAX_REPLACED_BYTES}"
            ),
            SpliceError::TooMany => write!(
                f,
                "the edits are of more than {} places of the stream",
                crate::filter::MAX_PLACES
            ),
        }
    }
}

impl std::error::Error for SpliceError {}

/// Checks that `replacements` are spans of a stream of `length` bytes, in
/// order and apart, and write no more than [`MAX_REPLACED_BYTES`] beyond what
/// they stand for, each counted by itself: what one leaves out makes no room
/// for another.
///
/// Two that meet are apart, and so are two insertions at one place, which
/// stand there in the list's order.
///
/// # Errors
///
/// The first of the list that is out of the stream, or that begins before the
/// one before it ends; or the bytes they write in all beyond what they stand
/// for.
pub fn check(length: usize, replacements: &[Replacement]) -> Result<(), SpliceError> {
    let mut at = 0usize;
    let mut bytes = 0usize;
    for (index, Replacement { span, with }) in replacements.iter().enumerate() {
        if span.end > length || span.start > span.end {
            return Err(SpliceError::OutOfBounds { index });
        }
        if span.start < at {
            return Err(SpliceError::Overlaps { index });
        }
        at = span.end;
        bytes = bytes.saturating_add(with.len().saturating_sub(span.len()));
    }
    if bytes > MAX_REPLACED_BYTES {
        return Err(SpliceError::TooLarge { bytes });
    }
    Ok(())
}

/// `stream` with each of `replacements` in place of its span.
///
/// Borrowed is unchanged: no replacement, or none that differs from the bytes
/// it stands for, gives the stream back as it was, so a caller that would
/// write the result writes nothing.
///
/// ```
/// use std::borrow::Cow;
/// use tinker_pdf_content::splice::{splice, Replacement};
///
/// let stream = b"1 g 0 0 5 5 re f";
/// let red = Replacement { span: 0..3, with: b"1 0 0 rg".to_vec() };
/// assert_eq!(&*splice(stream, &[red])?, b"1 0 0 rg 0 0 5 5 re f");
/// assert!(matches!(splice(stream, &[])?, Cow::Borrowed(_)));
/// # Ok::<(), tinker_pdf_content::splice::SpliceError>(())
/// ```
///
/// # Errors
///
/// What [`check`] refuses, with nothing written.
pub fn splice<'s>(
    stream: &'s [u8],
    replacements: &[Replacement],
) -> Result<Cow<'s, [u8]>, SpliceError> {
    check(stream.len(), replacements)?;
    Ok(spliced(stream, replacements))
}

/// [`splice`], of replacements known to be spans of the stream, in order and
/// apart, however much they write.
pub(crate) fn spliced<'s>(stream: &'s [u8], replacements: &[Replacement]) -> Cow<'s, [u8]> {
    let changes = |r: &&Replacement| stream.get(r.span.clone()) != Some(r.with.as_slice());
    if !replacements.iter().any(|r| changes(&r)) {
        return Cow::Borrowed(stream);
    }
    let (taken, given) = replacements
        .iter()
        .fold((0usize, 0usize), |(taken, given), r| {
            (taken + r.span.len(), given + r.with.len())
        });
    let mut out = Vec::with_capacity(stream.len().saturating_sub(taken) + given);
    let mut at = 0usize;
    for Replacement { span, with } in replacements {
        out.extend_from_slice(stream.get(at..span.start).unwrap_or_default());
        out.extend_from_slice(with);
        at = span.end;
    }
    out.extend_from_slice(stream.get(at..).unwrap_or_default());
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpret::{interpret, FontSource};
    use crate::objects::ObjectDevice;
    use crate::state::Matrix;
    use proptest::prelude::*;

    fn replace(span: Range<usize>, with: &[u8]) -> Replacement {
        Replacement {
            span,
            with: with.to_vec(),
        }
    }

    /// The committed seeds of the tokenizer's fuzz target: content streams, and
    /// bytes that are nearly none.
    fn seeds() -> Vec<(String, Vec<u8>)> {
        let directory = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fuzz/corpus/content_tokenizer"
        );
        let mut seeds: Vec<(String, Vec<u8>)> = std::fs::read_dir(directory)
            .expect("the committed corpus")
            .map(|entry| entry.expect("an entry").path())
            .map(|path| {
                let bytes = std::fs::read(&path).expect("a seed");
                (path.display().to_string(), bytes)
            })
            .collect();
        seeds.sort();
        assert!(!seeds.is_empty());
        seeds
    }

    struct NoFonts;

    impl FontSource for NoFonts {
        fn decode(&self, _: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
            bytes
                .iter()
                .map(|&b| (u32::from(b), String::new(), 500.0))
                .collect()
        }
        fn vertical_metrics(&self, _: &[u8], _: u32) -> (f64, f64, f64) {
            (0.0, 880.0, -1000.0)
        }
    }

    /// Every object's spans in `stream`.
    fn spans(stream: &[u8]) -> Vec<Range<usize>> {
        let mut device = ObjectDevice::new();
        interpret(stream, Matrix::IDENTITY, &mut device, &NoFonts);
        let page = device.finish().page;
        page.objects.iter().flat_map(|o| o.spans()).collect()
    }

    /// **No replacement, or none that changes a byte, is the stream it was
    /// given**, flagged so: every committed seed, whatever it holds, with an
    /// empty list and with each object's spans replaced by their own bytes.
    #[test]
    fn no_replacement_returns_the_stream_unchanged() {
        let mut objects = 0;
        for (name, seed) in seeds() {
            let whole = splice(&seed, &[]).expect("an empty list");
            assert!(matches!(whole, Cow::Borrowed(_)), "{name}");
            assert_eq!(&*whole, seed.as_slice());

            let mut own: Vec<Replacement> = spans(&seed)
                .into_iter()
                .map(|span| replace(span.clone(), &seed[span]))
                .collect();
            // A path drawn round another object has spans on both sides of it.
            own.sort_by_key(|r| r.span.start);
            objects += own.len();
            let same = splice(&seed, &own).expect("spans in order");
            assert!(matches!(same, Cow::Borrowed(_)), "{name}");
            assert_eq!(&*same, seed.as_slice());
        }
        assert!(objects > 0, "the seeds draw something");
    }

    /// **A replacement changes its span and nothing else**: the bytes before
    /// it and after it are the stream's, whatever they are, for a span
    /// replaced, one removed and an insertion.
    #[test]
    fn a_replacement_changes_only_its_span() {
        for (name, seed) in seeds() {
            for span in spans(&seed) {
                for (what, with) in [
                    (span.clone(), b"\n0 0 1 1 re f\n".as_slice()),
                    (span.clone(), b""),
                    (span.start..span.start, b"\nq\n"),
                    (span.end..span.end, b"\nQ\n"),
                ] {
                    let out = splice(&seed, &[replace(what.clone(), with)]).expect("in bounds");
                    let expected = [&seed[..what.start], with, &seed[what.end..]].concat();
                    assert_eq!(&*out, expected.as_slice(), "{name}, {what:?}");
                    assert!(matches!(out, Cow::Owned(_)), "{name}, {what:?}");
                }
            }
        }
        // Several, meeting and at the stream's ends, two insertions at one
        // place standing in the order given.
        let out = splice(
            b"abcdef",
            &[
                replace(0..0, b"<"),
                replace(0..1, b"A"),
                replace(1..3, b""),
                replace(3..3, b"1"),
                replace(3..3, b"2"),
                replace(6..6, b">"),
            ],
        );
        assert_eq!(out.as_deref(), Ok(b"<A12def>".as_slice()));
    }

    /// Two replacements of one byte, one inside another, and two out of order
    /// have no one meaning and are refused, naming the second; so is a span
    /// the stream does not have, and more than a splice may write.
    #[test]
    fn overlapping_replacements_are_refused() {
        let refused = |list: &[Replacement]| splice(b"abcdef", list).expect_err("refused");
        assert_eq!(
            refused(&[replace(0..3, b"x"), replace(2..4, b"y")]),
            SpliceError::Overlaps { index: 1 }
        );
        assert_eq!(
            refused(&[replace(0..6, b""), replace(2..2, b"y")]),
            SpliceError::Overlaps { index: 1 },
            "an insertion inside a span replaced"
        );
        assert_eq!(
            refused(&[replace(4..5, b"x"), replace(0..1, b"y")]),
            SpliceError::Overlaps { index: 1 },
            "out of order"
        );
        assert_eq!(
            refused(&[replace(0..1, b"a"), replace(5..7, b"x")]),
            SpliceError::OutOfBounds { index: 1 }
        );
        #[allow(clippy::reversed_empty_ranges)]
        let backwards = replace(3..2, b"x");
        assert_eq!(refused(&[backwards]), SpliceError::OutOfBounds { index: 0 });

        let half = vec![b' '; MAX_REPLACED_BYTES / 2];
        let full = [replace(0..0, &half), replace(1..1, &half)];
        assert_eq!(check(6, &full), Ok(()), "as much as a splice writes");
        let past = [full.as_slice(), &[replace(2..2, b"x")]].concat();
        assert_eq!(
            refused(&past),
            SpliceError::TooLarge {
                bytes: MAX_REPLACED_BYTES + 1
            }
        );
        // What stands for as much as it writes adds nothing, and leaves no room
        // for what does.
        let anew = [full.as_slice(), &[replace(1..6, b"12345")]].concat();
        assert_eq!(check(6, &anew), Ok(()), "a span written anew");
        let shorter = [full.as_slice(), &[replace(1..5, b""), replace(5..6, b"xy")]].concat();
        assert_eq!(
            check(6, &shorter),
            Err(SpliceError::TooLarge {
                bytes: MAX_REPLACED_BYTES + 1
            })
        );
    }

    proptest! {
        /// Any list of spans apart and in order splices to the pieces between
        /// them and the replacements, in order; and is borrowed exactly when
        /// that is the stream.
        #[test]
        fn a_splice_is_its_pieces(
            stream in proptest::collection::vec(any::<u8>(), 0..64),
            cuts in proptest::collection::vec((0usize..8, 0usize..8, any::<Vec<u8>>()), 0..8),
        ) {
            let mut at = 0;
            let mut list = Vec::new();
            let mut expected = Vec::new();
            for (skip, take, with) in cuts {
                let start = at + skip;
                let end = start + take;
                if end > stream.len() {
                    break;
                }
                expected.extend_from_slice(&stream[at..start]);
                expected.extend_from_slice(&with);
                list.push(Replacement { span: start..end, with });
                at = end;
            }
            expected.extend_from_slice(&stream[at..]);
            let out = splice(&stream, &list).expect("apart and in order");
            prop_assert_eq!(&*out, expected.as_slice());
            let own = list.iter().all(|r| stream[r.span.clone()] == r.with[..]);
            prop_assert_eq!(matches!(out, Cow::Borrowed(_)), own);
        }
    }
}
