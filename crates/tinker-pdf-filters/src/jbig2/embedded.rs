//! The pages of a JBIG2 file, each as a stream in the embedded organisation
//! (T.88 D.3) — what [`super::stand_alone`] does, the other way about, for a
//! file of any number of pages.
//!
//! ISO 32000-1 7.4.7 says what a document makes of one. The file header and
//! the end-of-page and end-of-file segments are left out; each page is an
//! image whose stream holds the segments associated with it, in the file's
//! order, that association written as 1; and the segments associated with page
//! 0, which any page may refer to, are one stream the pages share. A file in
//! D.2's random-access organisation, which keeps every header in front of all
//! the data, has each segment's data put behind its own header.
//!
//! Nothing else of a segment changes: not its number, by which another segment
//! names it, and no byte of what is coded. A segment that does not state how
//! long its data is (7.2.7) goes on not stating it, which D.3 allows.

use std::collections::BTreeMap;

use super::{kind, read_header, Reader, SegmentHeader, FILE_HEADER};
use crate::is_white;

/// The pages of a JBIG2 file, and what they share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jbig2Embedded {
    /// The segments associated with page 0, in the file's order: what a
    /// document keeps as the `/JBIG2Globals` of every page. Empty for a file
    /// that has none.
    pub globals: Vec<u8>,
    /// The pages, in the file's order.
    pub pages: Vec<Jbig2FilePage>,
}

/// One page of a [`Jbig2Embedded`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jbig2FilePage {
    /// Its width in pixels (7.4.8).
    pub width: u32,
    /// Its height: what the page says, or where it says that it does not know
    /// the rows its end-of-stripe segments close (7.4.10).
    pub height: u32,
    /// How many pixels a metre holds across the page and down it, or `None`
    /// where the page says that it does not know.
    pub per_metre: Option<(u32, u32)>,
    /// Its segments.
    pub stream: Vec<u8>,
}

/// Why a file could not be taken apart into its pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jbig2PagesError {
    /// It does not open with D.4's file header.
    NotAFile,
    /// A segment that does not read whole (7.2), so that nothing after it can
    /// be found.
    Truncated,
    /// No page information segment (7.4.8), and so no page.
    NoPage,
    /// A segment of a page that has not begun, or the page information of one
    /// that has.
    Misplaced { segment: u32 },
    /// A page that does not say how high it is, and that no end-of-stripe
    /// segment says it of.
    UnknownHeight { page: u32 },
}

impl core::fmt::Display for Jbig2PagesError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotAFile => f.write_str("no JBIG2 file header"),
            Self::Truncated => f.write_str("a JBIG2 segment that does not read whole"),
            Self::NoPage => f.write_str("a JBIG2 file with no page information segment"),
            Self::Misplaced { segment } => {
                write!(f, "JBIG2 segment {segment} is of a page that is not open")
            }
            Self::UnknownHeight { page } => {
                write!(f, "nothing says how high page {page} of the JBIG2 file is")
            }
        }
    }
}

impl std::error::Error for Jbig2PagesError {}

/// One segment of a file, its header and its data where the file has them.
struct Placed<'a> {
    number: u32,
    kind: u8,
    page: u32,
    header: &'a [u8],
    data: &'a [u8],
}

impl<'a> Placed<'a> {
    /// The segment whose header has been read, its bytes with it, and whose
    /// data is where `reader` stands.
    fn read(
        reader: &mut Reader<'a>,
        (read, header): (SegmentHeader, &'a [u8]),
    ) -> Result<Placed<'a>, Jbig2PagesError> {
        match read.take(reader, &mut Vec::new()) {
            Some((segment, true)) => Ok(Placed {
                number: segment.number,
                kind: segment.kind,
                page: segment.page,
                header,
                data: segment.data,
            }),
            _ => Err(Jbig2PagesError::Truncated),
        }
    }

    /// The segment as D.3 lays one, associated with `page`.
    fn write(&self, page: u8, out: &mut Vec<u8>) {
        // 7.2.6 and 7.2.7: a header ends in the page, a byte or four of them as
        // bit 6 of its flags says, and the four of the data's length.
        let long = self.header.get(4).is_some_and(|flags| flags & 0x40 != 0);
        let width = if long { 4 } else { 1 };
        let start = out.len();
        out.extend_from_slice(self.header);
        let end = out.len().saturating_sub(4);
        if let Some(association) = out.get_mut(end.saturating_sub(width).max(start)..end) {
            association.fill(0);
            if let Some(last) = association.last_mut() {
                *last = page;
            }
        }
        out.extend_from_slice(self.data);
    }
}

/// The header of the segment `reader` stands at, and the bytes it is.
fn header_at<'a>(reader: &mut Reader<'a>) -> Result<(SegmentHeader, &'a [u8]), Jbig2PagesError> {
    let start = reader.at;
    let header = read_header(reader).ok_or(Jbig2PagesError::Truncated)?;
    let bytes = reader.data.get(start..reader.at).unwrap_or_default();
    Ok((header, bytes))
}

/// The segments of a file in either of Annex D's organisations of one, each
/// read whole.
fn placed(file: &[u8]) -> Result<Vec<Placed<'_>>, Jbig2PagesError> {
    if !file.starts_with(&FILE_HEADER) {
        return Err(Jbig2PagesError::NotAFile);
    }
    let mut reader = Reader::new(file);
    let opened = reader.skip(FILE_HEADER.len()).and_then(|_| {
        // D.4.2: bit 1 says that how many pages there are is not known, and does
        // not follow.
        let flags = reader.u8()?;
        if flags & 2 == 0 {
            reader.skip(4)?;
        }
        Some(flags)
    });
    let flags = opened.ok_or(Jbig2PagesError::Truncated)?;

    let mut out = Vec::new();
    if flags & 1 != 0 {
        // What follows the end-of-file segment is none of the file's, and
        // neither is the white space at the end of a file without one.
        let end = file.iter().rposition(|byte| !is_white(*byte));
        // The kind is in the fifth byte of a segment (7.2.3). The end-of-file
        // segment holds nothing, so what it lacks past that is nothing of a
        // page: ISO 32000-1 7.4.7's own example has one a byte short.
        let ends = |rest: &[u8]| {
            let flags = rest.get(4);
            flags.is_some_and(|flags| flags & 0x3F == kind::END_OF_FILE)
        };
        while end.is_some_and(|end| reader.at <= end) && !ends(reader.rest()) {
            let header = header_at(&mut reader)?;
            out.push(Placed::read(&mut reader, header)?);
        }
        return Ok(out);
    }
    // D.2: every header, to the end-of-file segment's, and then the data of
    // each. A header is eleven bytes at the least, so the file bounds the list.
    let mut headers = Vec::new();
    loop {
        let header = header_at(&mut reader)?;
        let last = header.0.kind == kind::END_OF_FILE;
        headers.push(header);
        if last {
            break;
        }
    }
    for header in headers {
        out.push(Placed::read(&mut reader, header)?);
    }
    Ok(out)
}

/// The pages of `file`, a JBIG2 file in the sequential organisation or in the
/// random-access one, each a stream in the embedded one, as the module header
/// has it.
///
/// It reads the segments' headers and the pages' own information, and decodes
/// nothing.
///
/// # Errors
/// [`Jbig2PagesError`] for a file this cannot take apart.
pub fn embedded(file: &[u8]) -> Result<Jbig2Embedded, Jbig2PagesError> {
    let mut globals = Vec::new();
    let mut pages: Vec<Jbig2FilePage> = Vec::new();
    // Where in `pages` each of the file's pages is, and the rows its stripes
    // have closed.
    let mut known: BTreeMap<u32, (usize, u32)> = BTreeMap::new();
    for segment in placed(file)? {
        let misplaced = Jbig2PagesError::Misplaced {
            segment: segment.number,
        };
        if matches!(segment.kind, kind::END_OF_PAGE | kind::END_OF_FILE) {
            continue;
        }
        if segment.page == 0 {
            segment.write(0, &mut globals);
            continue;
        }
        if segment.kind == kind::PAGE_INFORMATION {
            let mut reader = Reader::new(segment.data);
            let mut next = || reader.u32().ok_or(Jbig2PagesError::Truncated);
            let (width, height, across, down) = (next()?, next()?, next()?, next()?);
            if known.insert(segment.page, (pages.len(), 0)).is_some() {
                return Err(misplaced);
            }
            pages.push(Jbig2FilePage {
                width,
                height,
                per_metre: (across != 0 && down != 0).then_some((across, down)),
                stream: Vec::new(),
            });
        }
        let (at, closed) = known.get_mut(&segment.page).ok_or(misplaced)?;
        if segment.kind == kind::END_OF_STRIPE {
            // The stripe's last row, the page's first being 0.
            let row = Reader::new(segment.data).u32();
            let rows = row.ok_or(Jbig2PagesError::Truncated)?.saturating_add(1);
            *closed = rows.max(*closed);
        }
        if let Some(page) = pages.get_mut(*at) {
            segment.write(1, &mut page.stream);
        }
    }
    if pages.is_empty() {
        return Err(Jbig2PagesError::NoPage);
    }
    for (page, (at, closed)) in known {
        if let Some(held) = pages.get_mut(at).filter(|held| held.height == u32::MAX) {
            if closed == 0 {
                return Err(Jbig2PagesError::UnknownHeight { page });
            }
            held.height = closed;
        }
    }
    Ok(Jbig2Embedded { globals, pages })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        file_header, header, page_info, parts, random_access_file, sequential, ANNEX_H,
    };
    use super::super::{decode_attributed, stand_alone, Jbig2Params, Jbig2Refusal};
    use super::*;

    /// The rows a stream draws with `globals`, and what its decode named.
    fn drawn(page: &Jbig2FilePage, globals: &[u8]) -> (Option<Vec<u8>>, Vec<Jbig2Refusal>) {
        let params = Jbig2Params {
            globals,
            width: page.width,
            height: page.height,
            work_ceiling: None,
        };
        let mut refusals = Vec::new();
        let rows = decode_attributed(&page.stream, &params, 1 << 20, &mut refusals);
        (rows.ok(), refusals)
    }

    /// **Each page of a file is a stream that draws it** (ISO 32000-1 7.4.7):
    /// T.88 Annex H.1's three, whichever way the file has its segments. No byte
    /// of a page's segments differs from the file's but the page each says it
    /// is of, which is 1; what the three share is one stream; neither end
    /// segment is in any; and a file put together again from a page is a file
    /// of that page.
    #[test]
    fn each_page_of_a_file_is_a_stream_that_draws_it() {
        let annex = parts(&ANNEX_H[13..], 0);
        let apart = embedded(&ANNEX_H).expect("the annex's file");
        for known in [false, true] {
            assert_eq!(embedded(&sequential(&annex, known)), Ok(apart.clone()));
            let (file, _) = random_access_file(&annex, known);
            assert_eq!(
                embedded(&file),
                Ok(apart.clone()),
                "the count known: {known}"
            );
        }

        // The annex's segments, by the kind and the page 7.2 lays in each.
        let kind = |header: &[u8]| header[4] & 0x3F;
        let of = |page: u32| {
            let own = annex.iter().filter(move |part| part.page == page);
            own.filter(move |part| !matches!(kind(&part.header), 49 | 51))
        };
        let shared: Vec<u8> = of(0)
            .flat_map(|part| [part.header.clone(), part.data.clone()].concat())
            .collect();
        assert_eq!(apart.globals, shared);
        assert_eq!(apart.pages.len(), 3);
        for (page, (width, height)) in (1u32..).zip([(64u32, 56u32), (64, 56), (37, 8)]) {
            let held = &apart.pages[page as usize - 1];
            assert_eq!((held.width, held.height), (width, height), "page {page}");
            assert_eq!(held.per_metre, None, "page {page}");
            let own: Vec<u8> = of(page)
                .flat_map(|part| {
                    let mut header = part.header.clone();
                    let association = header.len() - 5;
                    assert_eq!(u32::from(header[association]), page);
                    header[association] = 1;
                    [header, part.data.clone()].concat()
                })
                .collect();
            assert_eq!(held.stream, own, "page {page}");

            let (rows, refusals) = drawn(held, &apart.globals);
            assert_eq!(refusals, [], "page {page}");
            assert!(rows.is_some_and(|rows| rows.iter().any(|byte| *byte != 0)));
            let alone = stand_alone(&held.stream, &apart.globals).expect("a file of the page");
            let again = embedded(&alone).expect("the file of the page");
            assert_eq!(again.pages, std::slice::from_ref(held), "page {page}");
            assert_eq!(again.globals, apart.globals, "page {page}");
        }
    }

    /// A page whose number takes four bytes is of page 1 in four bytes, and its
    /// resolution is the one its information states.
    #[test]
    fn a_page_of_a_long_number_is_page_1() {
        let mut information = 9u32.to_be_bytes().to_vec();
        information.extend_from_slice(&[0x40 | 48, 0]);
        information.extend_from_slice(&0x0102_0304u32.to_be_bytes());
        information.extend_from_slice(&19u32.to_be_bytes());
        let mut body = [12u32, 6, 11_811, 5_906].map(u32::to_be_bytes).concat();
        body.extend_from_slice(&[0, 0, 0]);
        let file = [file_header(false, true), information, body].concat();
        let apart = embedded(&file).expect("one page");
        assert_eq!(apart.globals, []);
        let [page] = &apart.pages[..] else {
            panic!("{} pages", apart.pages.len());
        };
        assert_eq!(page.per_metre, Some((11_811, 5_906)));
        assert_eq!(page.stream[6..10], 1u32.to_be_bytes());
        assert_eq!(page.stream[..6], file[13..19]);
        assert_eq!(page.stream[10..], file[23..]);
    }

    /// A striped page that does not know its height is as high as its stripes
    /// (7.4.8.2, 7.4.10), and one with none of them is of no height.
    #[test]
    fn a_page_of_stripes_is_as_high_as_they_are() {
        let page = |segments: &[Vec<u8>]| {
            let information = header(0, kind::PAGE_INFORMATION, 1, &page_info(16, u32::MAX, 0));
            [file_header(false, true), information, segments.concat()].concat()
        };
        let stripe =
            |number: u32, row: u32| header(number, kind::END_OF_STRIPE, 1, &row.to_be_bytes());
        let apart = embedded(&page(&[stripe(1, 15), stripe(2, 39)])).expect("one page");
        assert_eq!((apart.pages[0].width, apart.pages[0].height), (16, 40));
        assert_eq!(
            embedded(&page(&[])),
            Err(Jbig2PagesError::UnknownHeight { page: 1 })
        );
    }

    /// **A file that is not whole is no file of fewer pages**: one cut anywhere
    /// inside a segment, one with a segment of a page that has not begun or
    /// with two pages of one number, and what is no JBIG2 file or has no page.
    /// The end-of-file segment is no part of a page, and one that says what it
    /// is may be cut anywhere after that.
    #[test]
    fn a_file_that_cannot_be_taken_apart_is_refused() {
        assert_eq!(embedded(b""), Err(Jbig2PagesError::NotAFile));
        assert_eq!(embedded(&ANNEX_H[13..]), Err(Jbig2PagesError::NotAFile));
        assert_eq!(embedded(&ANNEX_H[..10]), Err(Jbig2PagesError::Truncated));
        assert_eq!(embedded(&ANNEX_H[..13]), Err(Jbig2PagesError::NoPage));

        let annex = parts(&ANNEX_H[13..], 0);
        let mut ends = vec![13];
        for part in &annex {
            ends.push(ends[ends.len() - 1] + part.header.len() + part.data.len());
        }
        let last = ends[ends.len() - 2] + 5;
        assert_eq!(ANNEX_H[last - 1] & 0x3F, kind::END_OF_FILE);
        for cut in 14..ANNEX_H.len() {
            let whole = ends.contains(&cut) || cut >= last;
            let read = embedded(&ANNEX_H[..cut]);
            // A run of zeros at the cut is white space to a file with no end.
            let blank = ANNEX_H[ends.iter().rfind(|end| **end <= cut).copied().unwrap_or(13)..cut]
                .iter()
                .all(|byte| is_white(*byte));
            match read {
                Err(error) if !whole && !blank => {
                    assert_eq!(error, Jbig2PagesError::Truncated, "cut at {cut}");
                }
                Err(Jbig2PagesError::NoPage) | Ok(_) => {
                    assert!(whole || blank, "cut at {cut}");
                }
                Err(error) => panic!("cut at {cut}: {error}"),
            }
        }

        let page = |number: u32| header(number, kind::PAGE_INFORMATION, 1, &page_info(8, 8, 0));
        let stray = header(4, kind::END_OF_STRIPE, 2, &7u32.to_be_bytes());
        for (segments, segment) in [([page(3), stray], 4), ([page(3), page(5)], 5)] {
            assert_eq!(
                embedded(&[file_header(false, true), segments.concat()].concat()),
                Err(Jbig2PagesError::Misplaced { segment })
            );
        }
        for refusal in [
            Jbig2PagesError::NotAFile,
            Jbig2PagesError::Truncated,
            Jbig2PagesError::NoPage,
            Jbig2PagesError::Misplaced { segment: 3 },
            Jbig2PagesError::UnknownHeight { page: 1 },
        ] {
            assert!(!refusal.to_string().is_empty());
        }
    }
}
