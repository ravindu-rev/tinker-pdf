//! A stand-alone JBIG2 file from an embedded stream and its globals — T.88
//! Annex D's sequential organisation (`docs/design/image-files.md`, FT-29).
//!
//! A stream in the embedded organisation (D.3) is a run of segments, each
//! header followed by its data (7.2), with no file header, no end-of-page
//! segment and no end-of-file segment; a page's shared segments — a symbol
//! dictionary its text regions read, usually — may be kept in a second
//! stream of globals, associated with page 0. A file is the sequential
//! organisation (D.1), which is the same run of segments with D.4's header in
//! front and the page and the file ended, so the file is assembled without
//! touching a segment:
//!
//! 1. D.4's header: the eight-byte identification string (D.4.1), the flags
//!    byte with bit 0 set — sequential — bit 1 clear — the page count is
//!    known — bit 3 set where a region is in a colour (Amendment 3) and the
//!    others clear (D.4.2), and a page count of 1 (D.4.3);
//! 2. the globals' segments, unchanged, so that every segment the page refers
//!    to comes before it;
//! 3. the stream's segments, unchanged;
//! 4. an end-of-page segment (7.4.10, type 49) for the page the stream's page
//!    information segment is associated with, and an end-of-file segment
//!    (7.4.11, type 51), each with no referred-to segment and no data,
//!    numbered one and two past the largest segment number the two hold.
//!
//! [`super::decode`] of the file with no globals reads the segments the
//! stream with its globals gives it, in the same order, and the two end
//! segments draw nothing, so the file decodes as the stream does.
//!
//! A stream that already ends its page or the file is ended once: an
//! end-of-page segment for its page in the stream stands for the one this
//! would write, and an end-of-file segment as its last does too. White space
//! after an input's last segment is the end-of-line marker a stream's length
//! may count in (`Tail::WhiteSpace`), not a segment, and is left out.
//!
//! # What is refused
//!
//! An input this cannot frame, by name ([`Jbig2FileError`]): one that opens
//! with D.4's header, which is a file rather than an embedded stream; one
//! whose segments do not read whole, since a segment cut short would read the
//! next one's header as its data; a stream with no page information segment,
//! which has no page to end; a segment a one-page file cannot hold where the
//! input has it — one associated with another page, an end segment among the
//! globals, an end-of-file segment before the stream's last; and segment
//! numbers that leave none past the largest for the end segments.

use super::{is_coloured, kind, read_segment, Reader, FILE_HEADER};
use crate::Tail;

/// Why an embedded stream and its globals could not be framed as a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jbig2FileError {
    /// An input that opens with D.4's file header: it is a file already, not
    /// a stream in the embedded organisation (D.3).
    NotEmbedded,
    /// An input whose segments do not read whole (7.2): a header the bytes
    /// end inside, or data cut short. Nothing could follow such a segment in
    /// a file without being read as part of it.
    Truncated,
    /// A stream with no page information segment (7.4.8): there is no page
    /// to end.
    NoPage,
    /// A segment a one-page file cannot hold where the input has it: one
    /// associated with a page other than the stream's and page 0, an
    /// end-of-page or end-of-file segment among the globals, or an
    /// end-of-file segment before the stream's last.
    Misplaced { segment: u32 },
    /// The largest segment number leaves no number past it for the end
    /// segments the file needs (7.2.2's field is four bytes).
    Numbering,
}

impl core::fmt::Display for Jbig2FileError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotEmbedded => {
                f.write_str("a JBIG2 file header where an embedded stream belongs")
            }
            Self::Truncated => f.write_str("a JBIG2 segment that does not read whole"),
            Self::NoPage => f.write_str("a JBIG2 stream with no page information segment"),
            Self::Misplaced { segment } => {
                write!(f, "JBIG2 segment {segment} has no place in a one-page file")
            }
            Self::Numbering => f.write_str("no JBIG2 segment number left for the end segments"),
        }
    }
}

impl std::error::Error for Jbig2FileError {}

/// One segment of an input, as the walk found it: what the framing reads off
/// its header, and where its bytes end.
struct Walked {
    number: u32,
    kind: u8,
    page: u32,
    coloured: bool,
    end: usize,
}

/// The segments of an input in the embedded organisation, in order, each
/// read whole (7.2); white space after the last is not one.
fn walk(data: &[u8]) -> Result<Vec<Walked>, Jbig2FileError> {
    if data.starts_with(&FILE_HEADER) {
        return Err(Jbig2FileError::NotEmbedded);
    }
    let mut reader = Reader::new(data);
    let mut out = Vec::new();
    while !reader.done() {
        let start = reader.at;
        let mut refusals = Vec::new();
        match read_segment(&mut reader, &mut refusals) {
            Some(segment) if refusals.is_empty() && reader.at > start => out.push(Walked {
                number: segment.number,
                kind: segment.kind,
                page: segment.page,
                coloured: is_coloured(&segment),
                end: reader.at,
            }),
            _ if !Tail::WhiteSpace.garbage(data.get(start..).unwrap_or_default()) => break,
            _ => return Err(Jbig2FileError::Truncated),
        }
    }
    Ok(out)
}

/// The stand-alone file of `stream`, a JBIG2 stream in the embedded
/// organisation, and `globals`, the stream of segments it shares (or
/// nothing): Annex D's sequential organisation, as the module header lays it
/// out.
///
/// # Errors
/// [`Jbig2FileError`] for inputs this cannot frame.
pub fn stand_alone(stream: &[u8], globals: &[u8]) -> Result<Vec<u8>, Jbig2FileError> {
    let shared = walk(globals)?;
    let own = walk(stream)?;
    let page = own
        .iter()
        .find(|segment| segment.kind == kind::PAGE_INFORMATION)
        .map(|segment| segment.page)
        .ok_or(Jbig2FileError::NoPage)?;
    let ends = |segment: &Walked| matches!(segment.kind, kind::END_OF_PAGE | kind::END_OF_FILE);
    let elsewhere = |segment: &Walked| segment.page != 0 && segment.page != page;
    if let Some(segment) = shared
        .iter()
        .find(|segment| elsewhere(segment) || ends(segment))
    {
        return Err(Jbig2FileError::Misplaced {
            segment: segment.number,
        });
    }
    let last = own.len().saturating_sub(1);
    if let Some((_, segment)) = own.iter().enumerate().find(|(at, segment)| {
        elsewhere(segment) || (segment.kind == kind::END_OF_FILE && *at != last)
    }) {
        return Err(Jbig2FileError::Misplaced {
            segment: segment.number,
        });
    }

    let ends_page = own
        .iter()
        .any(|segment| segment.kind == kind::END_OF_PAGE && segment.page == page);
    let ends_file = own
        .last()
        .is_some_and(|segment| segment.kind == kind::END_OF_FILE);
    let largest = shared
        .iter()
        .chain(&own)
        .map(|segment| segment.number)
        .max()
        .unwrap_or(0);
    let needed = u32::from(!ends_page) + u32::from(!ends_file);
    if largest.checked_add(needed).is_none() {
        return Err(Jbig2FileError::Numbering);
    }

    let globals = globals
        .get(..shared.last().map_or(0, |segment| segment.end))
        .unwrap_or_default();
    let stream = stream
        .get(..own.last().map_or(0, |segment| segment.end))
        .unwrap_or_default();
    let mut out = Vec::with_capacity(13 + globals.len() + stream.len() + 2 * 14);
    out.extend_from_slice(&FILE_HEADER);
    // D.4.2: bit 0, sequential; bit 1 clear, so D.4.3's page count follows; and
    // bit 3, which "must be 1" in a file of "one or more coloured region
    // segments".
    let coloured = shared.iter().chain(&own).any(|segment| segment.coloured);
    out.push(0x01 | u8::from(coloured) << 3);
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(globals);
    out.extend_from_slice(stream);
    let mut number = largest;
    if !ends_page {
        number += 1;
        end_segment(&mut out, number, kind::END_OF_PAGE, page);
    }
    if !ends_file {
        number += 1;
        end_segment(&mut out, number, kind::END_OF_FILE, 0);
    }
    Ok(out)
}

/// An end-of-page or end-of-file segment's header (7.2), its data none: the
/// number (7.2.2), the flags with the type and bit 6 set where the page needs
/// four bytes (7.2.3), no referred-to segments and none retained (7.2.4), the
/// page association (7.2.6) and a data length of 0 (7.2.7).
fn end_segment(out: &mut Vec<u8>, number: u32, kind: u8, page: u32) {
    out.extend_from_slice(&number.to_be_bytes());
    let long = page > 255;
    out.push(kind | if long { 0x40 } else { 0 });
    out.push(0);
    if long {
        out.extend_from_slice(&page.to_be_bytes());
    } else {
        out.push(page as u8);
    }
    out.extend_from_slice(&0u32.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ANNEX_H, PAGE_1, PAGE_3};
    use super::super::{decode, Jbig2Params};
    use super::*;

    /// One segment of a JBIG2 byte run: its number, type and page, and the
    /// bytes it spans.
    #[derive(Debug)]
    struct Span {
        number: u32,
        kind: u8,
        page: u32,
        bytes: std::ops::Range<usize>,
    }

    /// Clause 7.2's headers walked here, field by field, rather than through
    /// the module's own walk, from `from` to the end of `data`, which the
    /// last segment must reach.
    fn spans(data: &[u8], from: usize) -> Vec<Span> {
        let be32 = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().expect("four bytes"));
        let mut out = Vec::new();
        let mut at = from;
        while at < data.len() {
            let start = at;
            // 7.2.2 and 7.2.3: the number, then the flags.
            let number = be32(at);
            let flags = data[at + 4];
            at += 5;
            // 7.2.4: the referred-to count in the top three bits, or in all
            // four bytes, then a retain bit each, where those three are set.
            let count = if data[at] >> 5 == 7 {
                let long = be32(at) & 0x1FFF_FFFF;
                at += 4 + (long as usize + 1).div_ceil(8);
                long as usize
            } else {
                let short = usize::from(data[at] >> 5);
                at += 1;
                short
            };
            // 7.2.5: each referred-to number as wide as this one's needs.
            at += count
                * if number <= 256 {
                    1
                } else if number <= 65536 {
                    2
                } else {
                    4
                };
            // 7.2.6: one byte of page, or four where flags bit 6 is set.
            let page = if flags & 0x40 != 0 {
                at += 4;
                be32(at - 4)
            } else {
                at += 1;
                u32::from(data[at - 1])
            };
            // 7.2.7: the data's length, then the data.
            let length = be32(at);
            assert_ne!(length, u32::MAX, "every length here is stated");
            at += 4 + length as usize;
            out.push(Span {
                number,
                kind: flags & 0x3F,
                page,
                bytes: start..at,
            });
        }
        assert_eq!(at, data.len(), "the last segment runs past the bytes");
        out
    }

    /// The bytes of the segments of Annex H.1 `keep` keeps, in file order.
    fn cut(annex: &[Span], keep: impl Fn(&Span) -> bool) -> Vec<u8> {
        annex
            .iter()
            .filter(|span| keep(span))
            .flat_map(|span| ANNEX_H[span.bytes.clone()].iter().copied())
            .collect()
    }

    /// An end-of-page or end-of-file segment as 7.2 lays one out with a
    /// one-byte page: number, type, no referred-to segment, page, no data.
    fn end(number: u32, kind: u8, page: u8) -> Vec<u8> {
        let mut out = number.to_be_bytes().to_vec();
        out.extend_from_slice(&[kind, 0, page, 0, 0, 0, 0]);
        out
    }

    /// Whether a segment ends a page or the file.
    fn ends(span: &Span) -> bool {
        matches!(span.kind, 49 | 51)
    }

    /// **A stand-alone file decodes as its embedded stream** (FT-29.4): each of
    /// T.88 Annex H.1's three pages, cut as a PDF embeds one — no file header,
    /// no end-of-page or end-of-file segment — once with the shared segments it
    /// reaches inline and once split, its own segments the stream and the
    /// shared ones its globals, is written as a file; `decode` of the file with
    /// no globals is `decode` of the stream with them, page for page and
    /// warning for warning; and the file is D.4's thirteen bytes, the globals
    /// and the stream unchanged, then the page's end-of-page and an
    /// end-of-file segment, numbered one and two past the largest segment
    /// number the two hold.
    #[test]
    fn a_stand_alone_file_decodes_as_its_embedded_stream() {
        let annex = spans(&ANNEX_H, 13);
        assert_eq!(annex.len(), 21, "Annex H.1's twenty-one segments");
        let mut cuts = 0;
        for (page, width, height) in [(1u32, 64u32, 56u32), (2, 64, 56), (3, 37, 8)] {
            let last = annex
                .iter()
                .filter(|span| span.page == page && !ends(span))
                .map(|span| span.bytes.end)
                .max()
                .expect("the page's segments");
            let whole = cut(&annex, |span| {
                !ends(span) && (span.page == page || (span.page == 0 && span.bytes.end <= last))
            });
            let own = cut(&annex, |span| !ends(span) && span.page == page);
            let shared = cut(&annex, |span| !ends(span) && span.page == 0);
            for (stream, globals) in [(whole.as_slice(), &[][..]), (&own, &shared)] {
                cuts += 1;
                let label = format!("page {page}, {} bytes of globals", globals.len());
                let file = stand_alone(stream, globals).unwrap_or_else(|e| panic!("{label}: {e}"));
                let params = Jbig2Params {
                    globals,
                    width,
                    height,
                    work_ceiling: None,
                };
                let mut stream_warnings = Vec::new();
                let embedded = decode(stream, &params, 1 << 20, &mut stream_warnings);
                assert!(embedded.is_ok(), "{label}: {stream_warnings:?}");
                let mut file_warnings = Vec::new();
                let alone = decode(
                    &file,
                    &Jbig2Params {
                        globals: &[],
                        ..params
                    },
                    1 << 20,
                    &mut file_warnings,
                );
                assert_eq!(alone, embedded, "{label}");
                assert_eq!(file_warnings, stream_warnings, "{label}");

                let at = 13 + globals.len();
                assert_eq!(&file[13..at], globals, "{label}: the globals");
                assert_eq!(&file[at..at + stream.len()], stream, "{label}: the stream");
                let largest = spans(stream, 0)
                    .iter()
                    .chain(&spans(globals, 0))
                    .map(|span| span.number)
                    .max()
                    .expect("segments");
                let mut ended = end(largest + 1, 49, page as u8);
                ended.extend(end(largest + 2, 51, 0));
                assert_eq!(&file[at + stream.len()..], ended.as_slice(), "{label}");
                assert_eq!(
                    spans(&file, 13).len(),
                    spans(stream, 0).len() + spans(globals, 0).len() + 2
                );
            }
        }
        assert_eq!(cuts, 6);
    }

    /// **A written file's header is Annex D's** (FT-29.4): D.4.1's eight-byte
    /// identification string, D.4.2's flags byte with bit 0 set — sequential —
    /// bit 1 clear — the number of pages known — and the reserved bits clear,
    /// and D.4.3's page count of 1, four bytes. The standard's own file opens
    /// with the same string and flags; and with page 1 cut as a PDF embeds it,
    /// the written file is the annex's own bytes through page 1's end — its
    /// end-of-page segment numbered as the annex numbers it — and an
    /// end-of-file segment the annex's shape. A stream that ends its page, or
    /// its page and the file, is ended once.
    #[test]
    fn a_written_file_header_is_annex_ds() {
        let annex = spans(&ANNEX_H, 13);
        let embedded = cut(&annex, |span| !ends(span) && span.bytes.end <= PAGE_1.end);
        let file = stand_alone(&embedded, &[]).expect("page 1 as a PDF embeds it");
        assert_eq!(
            file[..8],
            [0x97, 0x4A, 0x42, 0x32, 0x0D, 0x0A, 0x1A, 0x0A],
            "D.4.1"
        );
        assert_eq!(file[8] & 0x01, 0x01, "D.4.2 bit 0: sequential");
        assert_eq!(
            file[8] & 0x02,
            0,
            "D.4.2 bit 1: the number of pages is known"
        );
        assert_eq!(file[8] & 0xFC, 0, "D.4.2: the reserved bits");
        assert_eq!(file[9..13], 1u32.to_be_bytes(), "D.4.3: one page");
        assert_eq!(file[..9], ANNEX_H[..9], "the annex's own string and flags");
        assert_eq!(
            ANNEX_H[9..13],
            3u32.to_be_bytes(),
            "the annex holds three pages"
        );

        let mut expected = file[..13].to_vec();
        expected.extend_from_slice(&ANNEX_H[13..PAGE_1.end]);
        expected.extend(end(8, 51, 0));
        assert_eq!(
            file, expected,
            "the annex's bytes, then an end-of-file segment"
        );
        assert_eq!(
            ANNEX_H[ANNEX_H.len() - 7..],
            end(20, 51, 0)[4..],
            "the annex's own end-of-file segment has that shape"
        );

        // Page 1 with its end-of-page segment, and page 3 with its own and
        // the annex's end-of-file segment: each ended once.
        assert_eq!(stand_alone(&ANNEX_H[PAGE_1], &[]), Ok(expected));
        let mut whole = file[..13].to_vec();
        whole.extend_from_slice(&ANNEX_H[PAGE_3]);
        assert_eq!(stand_alone(&ANNEX_H[PAGE_3], &[]), Ok(whole));
    }

    /// **A stream a file cannot frame is refused by name**: a file where a
    /// stream belongs, a segment cut short, a stream with no page, a segment of
    /// another page, an end segment among the globals or an end-of-file
    /// segment before the stream's last, and numbers that leave none for the
    /// end segments; white space after an input's last segment is no segment.
    #[test]
    fn a_stream_a_file_cannot_frame_is_refused() {
        let annex = spans(&ANNEX_H, 13);
        let page_1 = cut(&annex, |span| !ends(span) && span.page == 1);
        let shared = cut(&annex, |span| span.number == 0);
        assert_eq!(stand_alone(&ANNEX_H, &[]), Err(Jbig2FileError::NotEmbedded));
        assert_eq!(
            stand_alone(&page_1, &ANNEX_H),
            Err(Jbig2FileError::NotEmbedded)
        );
        assert_eq!(
            stand_alone(&page_1[..page_1.len() - 1], &shared),
            Err(Jbig2FileError::Truncated)
        );
        assert_eq!(
            stand_alone(&page_1, &shared[..shared.len() - 1]),
            Err(Jbig2FileError::Truncated)
        );
        assert_eq!(stand_alone(&shared, &[]), Err(Jbig2FileError::NoPage));
        let two_pages = cut(&annex, |span| !ends(span) && matches!(span.page, 1 | 2));
        assert_eq!(
            stand_alone(&two_pages, &shared),
            Err(Jbig2FileError::Misplaced { segment: 8 }),
            "page 2's page information segment"
        );
        let page_end = cut(&annex, |span| span.number == 7);
        assert_eq!(
            stand_alone(&page_1, &[shared.clone(), page_end].concat()),
            Err(Jbig2FileError::Misplaced { segment: 7 })
        );
        let mut early = page_1.clone();
        let at = spans(&page_1, 0).last().expect("segments").bytes.start;
        early.splice(at..at, end(99, 51, 0));
        assert_eq!(
            stand_alone(&early, &shared),
            Err(Jbig2FileError::Misplaced { segment: 99 })
        );
        let information = cut(&annex, |span| span.number == 1);
        let mut last = information.clone();
        last[..4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(stand_alone(&last, &[]), Err(Jbig2FileError::Numbering));
        assert!(stand_alone(&information, &[]).is_ok());

        let padded = stand_alone(
            &[page_1.as_slice(), b"\r\n"].concat(),
            &[shared.as_slice(), b" "].concat(),
        );
        assert_eq!(
            padded,
            stand_alone(&page_1, &shared),
            "white space is no segment"
        );

        for refusal in [
            Jbig2FileError::NotEmbedded,
            Jbig2FileError::Truncated,
            Jbig2FileError::NoPage,
            Jbig2FileError::Misplaced { segment: 7 },
            Jbig2FileError::Numbering,
        ] {
            assert!(!refusal.to_string().is_empty());
        }
    }
}
